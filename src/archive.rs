use crate::fs_ops::unique_target_path;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Safe PATH scanner that NEVER executes `where.exe` and explicitly skips empty / `.` entries
/// to prevent CWD binary hijacking.
pub fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let s = dir.to_string_lossy();
        let trimmed = s.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".\\" || trimmed == "./" {
            continue;
        }
        if !dir.is_absolute() {
            continue;
        }
        let cand = dir.join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn find_winrar_tool(names: &[&str]) -> Option<PathBuf> {
    let dirs = [
        r"C:\Program Files\WinRAR",
        r"C:\Program Files (x86)\WinRAR",
    ];
    for dir in dirs {
        for name in names {
            let cand = Path::new(dir).join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for name in names {
        if let Some(p) = find_in_path(name) {
            return Some(p);
        }
    }
    None
}

pub fn find_7zip_exe() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
        r"C:\Program Files\7-Zip\7za.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    find_in_path("7z.exe").or_else(|| find_in_path("7za.exe"))
}

pub fn has_7zip_cli() -> bool {
    find_7zip_exe().is_some()
}

/// Converts a path into a canonical absolute Windows path suitable for external CLI tools
/// (stripping `\\?\` verbatim prefix when safe so 7-Zip/WinRAR accept it cleanly, and
/// guaranteeing the resulting argument never starts with `@` or `-`).
fn canonical_cli_path(path: &Path) -> Result<PathBuf, String> {
    let canon = fs::canonicalize(path)
        .map_err(|e| format!("Не удалось разрешить путь «{}»: {e}", path.display()))?;
    let s = canon.to_string_lossy();
    let cleaned = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    };
    if cleaned.starts_with('@') || cleaned.starts_with('-') {
        return Err(format!("Небезопасный путь для архиватора: {cleaned}"));
    }
    Ok(PathBuf::from(cleaned))
}

fn canonical_cli_output_path(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Некорректная целевая папка архива".to_string())?;
    let fname = path
        .file_name()
        .ok_or_else(|| "Некорректное имя архива".to_string())?;
    let canon_parent = canonical_cli_path(parent)?;
    Ok(canon_parent.join(fname))
}

/// Validates an archive member path strictly against Zip-Slip (traversal, absolute/drive paths,
/// NUL bytes, ADS `:`, and symlink escape outside `dest_canon`).
pub fn safe_extract_target(dest_canon: &Path, raw_name: &str) -> Result<PathBuf, String> {
    if raw_name.is_empty() || raw_name.contains('\0') {
        return Err("Архив содержит некорректное пустое имя файла".into());
    }
    if raw_name.starts_with('/') || raw_name.starts_with('\\') {
        return Err(format!("Отклонён небезопасный абсолютный путь в архиве: {raw_name}"));
    }
    // Normalize both separators into components
    let normalized = raw_name.replace('\\', "/");
    let mut rel = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return Err(format!("Отклонён небезопасный путь в архиве (Zip-Slip): {raw_name}"));
        }
        rel.push(seg);
    }
    if rel.as_os_str().is_empty() {
        return Err(format!("Отклонён пустой путь в архиве: {raw_name}"));
    }
    // Double-check via std::path::Path components
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) | Component::CurDir => {
                return Err(format!("Отклонён небезопасный путь в архиве (Zip-Slip): {raw_name}"));
            }
        }
    }
    let candidate = dest_canon.join(&rel);
    if !candidate.starts_with(dest_canon) {
        return Err(format!("Попытка распаковки за пределы целевой папки: {raw_name}"));
    }
    Ok(candidate)
}

fn verify_parent_within(dest_canon: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let canon_parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
        if !canon_parent.starts_with(dest_canon) {
            return Err("Попытка распаковки по символической ссылке за пределы папки".into());
        }
    }
    Ok(())
}

pub fn extract_zip_safe(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest_canon = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
    let f = File::open(zip_path).map_err(|e| format!("Не удалось открыть ZIP: {e}"))?;
    let mut archive = ZipArchive::new(f).map_err(|e| format!("Битый ZIP архив: {e}"))?;

    for i in 0..archive.len() {
        let mut item = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw_name = item.name().to_string();
        if raw_name.trim_end_matches(['/', '\\']).is_empty() {
            continue;
        }
        let out_file = safe_extract_target(&dest_canon, &raw_name)?;
        if item.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\') {
            fs::create_dir_all(&out_file).map_err(|e| e.to_string())?;
            let canon_dir = fs::canonicalize(&out_file).map_err(|e| e.to_string())?;
            if !canon_dir.starts_with(&dest_canon) {
                return Err("Отклонена небезопасная папка в ZIP архиве".into());
            }
        } else {
            verify_parent_within(&dest_canon, &out_file)?;
            let mut writer = File::create(&out_file).map_err(|e| e.to_string())?;
            io::copy(&mut item, &mut writer).map_err(|e| e.to_string())?;
            let _ = writer.flush();
        }
    }
    Ok(())
}

pub fn extract_7z_rust_safe(arc_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest_canon = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;

    sevenz_rust::decompress_file_with_extract_fn(arc_path, &dest_canon, |entry, reader, _| {
        let raw_name = entry.name();
        if raw_name.trim_end_matches(['/', '\\']).is_empty() {
            return Ok(true);
        }
        let out_path = safe_extract_target(&dest_canon, raw_name)
            .map_err(sevenz_rust::Error::other)?;
        if entry.is_directory() {
            fs::create_dir_all(&out_path).map_err(sevenz_rust::Error::io)?;
            let canon_dir = fs::canonicalize(&out_path).map_err(sevenz_rust::Error::io)?;
            if !canon_dir.starts_with(&dest_canon) {
                return Err(sevenz_rust::Error::other(
                    "Отклонена небезопасная папка в 7Z архиве",
                ));
            }
        } else {
            verify_parent_within(&dest_canon, &out_path).map_err(sevenz_rust::Error::other)?;
            let mut writer = File::create(&out_path).map_err(sevenz_rust::Error::io)?;
            io::copy(reader, &mut writer).map_err(sevenz_rust::Error::io)?;
            let _ = writer.flush();
        }
        Ok(true)
    })
    .map_err(|e| format!("Не удалось распаковать 7Z архив: {e}"))
}

fn archive_base_name(sources: &[String], target_dir: &Path) -> String {
    if sources.len() == 1 {
        let p = Path::new(&sources[0]);
        p.file_stem()
            .or_else(|| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".into())
    } else {
        target_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".into())
    }
}

/// Computes a safe relative archive entry path even when archiving a drive root (`E:\`).
fn relative_archive_path(src: &Path, entry_path: &Path) -> Option<String> {
    let base = match src.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => src, // Drive root: strip root prefix so entries stay strictly relative
    };
    let rel = entry_path.strip_prefix(base).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        if let Component::Normal(seg) = comp {
            parts.push(seg.to_string_lossy().into_owned());
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

pub fn compress_zip(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_path = unique_target_path(target_dir, &format!("{base}.zip"));

    let res = (|| -> Result<(), String> {
        let file = File::create(&out_path).map_err(|e| format!("Не удалось создать ZIP: {e}"))?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);

        for src_str in sources {
            let src = Path::new(src_str);
            let Ok(meta) = fs::symlink_metadata(src) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                for entry in WalkDir::new(src)
                    .follow_links(false)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    let ft = entry.file_type();
                    if ft.is_symlink() {
                        continue;
                    }
                    let p = entry.path();
                    let Some(rel) = relative_archive_path(src, p) else {
                        continue;
                    };
                    if ft.is_dir() {
                        let dir_name = format!("{rel}/");
                        zip.add_directory(dir_name, opts)
                            .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                    } else if ft.is_file() {
                        zip.start_file(rel, opts)
                            .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                        let mut f = File::open(p).map_err(|e| e.to_string())?;
                        io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
                    }
                }
            } else if meta.is_file() {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                zip.start_file(name, opts)
                    .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                let mut f = File::open(src).map_err(|e| e.to_string())?;
                io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
            }
        }

        zip.finish()
            .map_err(|e| format!("Ошибка финализации ZIP: {e}"))?;
        Ok(())
    })();

    if let Err(e) = res {
        let _ = fs::remove_file(&out_path);
        return Err(e);
    }
    Ok(out_path.to_string_lossy().into_owned())
}

pub fn compress_7z(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_path = unique_target_path(target_dir, &format!("{base}.7z"));

    // Prefer native 7z.exe if installed (fastest multithreaded LZMA2)
    if let Some(sevenz_exe) = find_7zip_exe() {
        let canon_out = canonical_cli_output_path(&out_path)?;
        let mut canon_sources = Vec::with_capacity(sources.len());
        for s in sources {
            let p = Path::new(s);
            if p.exists() {
                canon_sources.push(canonical_cli_path(p)?);
            }
        }
        if canon_sources.is_empty() {
            return Err("Не найдены файлы для архивации".into());
        }
        let mut cmd = Command::new(&sevenz_exe);
        cmd.creation_flags(CREATE_NO_WINDOW)
            .current_dir(target_dir)
            .args(["a", "-t7z", "-mx=5", "-y", "--"])
            .arg(&canon_out);
        for s in &canon_sources {
            cmd.arg(s);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Не удалось запустить 7-Zip: {e}"))?;
        if output.status.success() {
            return Ok(out_path.to_string_lossy().into_owned());
        }
        let _ = fs::remove_file(&out_path);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(if detail.is_empty() {
            "7-Zip завершил упаковку с ошибкой".into()
        } else {
            format!("Ошибка 7-Zip: {detail}")
        });
    }

    // Pure-Rust fallback using sevenz-rust (works when 7-Zip is not installed)
    let res = (|| -> Result<(), String> {
        let mut writer = sevenz_rust::SevenZWriter::create(&out_path)
            .map_err(|e| format!("Не удалось создать 7Z архив: {e}"))?;

        for src_str in sources {
            let src = Path::new(src_str);
            let Ok(meta) = fs::symlink_metadata(src) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                for entry in WalkDir::new(src)
                    .follow_links(false)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    let ft = entry.file_type();
                    if ft.is_symlink() {
                        continue;
                    }
                    let p = entry.path();
                    let Some(rel) = relative_archive_path(src, p) else {
                        continue;
                    };
                    let sz_entry = sevenz_rust::SevenZArchiveEntry::from_path(p, rel);
                    if ft.is_dir() {
                        writer
                            .push_archive_entry::<File>(sz_entry, None)
                            .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                    } else if ft.is_file() {
                        let f = File::open(p).map_err(|e| e.to_string())?;
                        writer
                            .push_archive_entry(sz_entry, Some(f))
                            .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                    }
                }
            } else if meta.is_file() {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                let sz_entry = sevenz_rust::SevenZArchiveEntry::from_path(src, name);
                let f = File::open(src).map_err(|e| e.to_string())?;
                writer
                    .push_archive_entry(sz_entry, Some(f))
                    .map_err(|e| format!("Ошибка 7Z: {e}"))?;
            }
        }

        writer
            .finish()
            .map_err(|e| format!("Ошибка финализации 7Z: {e}"))?;
        Ok(())
    })();

    if let Err(e) = res {
        let _ = fs::remove_file(&out_path);
        return Err(e);
    }
    Ok(out_path.to_string_lossy().into_owned())
}

pub fn compress_rar(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let rar_exe = find_winrar_tool(&["Rar.exe", "WinRAR.exe"])
        .ok_or("WinRAR не найден (ожидается C:\\Program Files\\WinRAR\\Rar.exe)")?;

    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_path = unique_target_path(target_dir, &format!("{base}.rar"));
    let canon_out = canonical_cli_output_path(&out_path)?;

    let mut canon_sources = Vec::with_capacity(sources.len());
    for s in sources {
        let p = Path::new(s);
        if p.exists() {
            canon_sources.push(canonical_cli_path(p)?);
        }
    }
    if canon_sources.is_empty() {
        return Err("Не найдены файлы для архивации".into());
    }

    let mut cmd = Command::new(&rar_exe);
    cmd.creation_flags(CREATE_NO_WINDOW)
        .current_dir(target_dir)
        .args(["a", "-@", "-ep1", "-r", "-m3", "-idq", "--"])
        .arg(&canon_out);

    for s in &canon_sources {
        cmd.arg(s);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Не удалось запустить WinRAR: {e}"))?;

    if !output.status.success() {
        let _ = fs::remove_file(&out_path);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("WinRAR вернул ошибку: {}", stderr.trim()));
    }

    Ok(out_path.to_string_lossy().into_owned())
}

fn run_7z_extract(sevenz_exe: &Path, arc_canon: &Path, dest_canon: &Path) -> Result<(), String> {
    let out_arg = format!("-o{}", dest_canon.to_string_lossy());
    let output = Command::new(sevenz_exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["x", "-y", &out_arg, "--"])
        .arg(arc_canon)
        .output()
        .map_err(|e| format!("Ошибка запуска 7-Zip: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let msg = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    Err(if msg.is_empty() {
        "7-Zip не смог распаковать архив".into()
    } else {
        format!("Ошибка 7-Zip: {msg}")
    })
}

fn run_unrar_extract(tool: &Path, arc_canon: &Path, dest_canon: &Path) -> Result<(), String> {
    let mut dest_arg = dest_canon.to_string_lossy().into_owned();
    if !dest_arg.ends_with('\\') {
        dest_arg.push('\\');
    }
    let output = Command::new(tool)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["x", "-@", "-o+", "-idq", "--"])
        .arg(arc_canon)
        .arg(&dest_arg)
        .output()
        .map_err(|e| format!("Ошибка запуска UnRAR: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(if stderr.trim().is_empty() {
        "WinRAR / UnRAR не смог распаковать архив".into()
    } else {
        format!("Ошибка UnRAR: {}", stderr.trim())
    })
}

fn cleanup_empty_dest(dest_dir: &Path, created_subfolder: bool) {
    if !created_subfolder {
        return;
    }
    if let Ok(mut entries) = fs::read_dir(dest_dir)
        && entries.next().is_none()
    {
        let _ = fs::remove_dir(dest_dir);
    }
}

pub fn extract_archive(archive_path_str: &str, into_subfolder: bool) -> Result<String, String> {
    let arc_path = Path::new(archive_path_str);
    if !arc_path.is_file() {
        return Err("Архив не найден".into());
    }
    let parent = arc_path.parent().ok_or("Некорректный путь архива")?;
    let stem = arc_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "extracted".into());

    let dest_dir = if into_subfolder {
        let d = unique_target_path(parent, &stem);
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        d
    } else {
        parent.to_path_buf()
    };

    let ext = arc_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let result: Result<(), String> = match ext.as_str() {
        "zip" => extract_zip_safe(arc_path, &dest_dir),
        "7z" => {
            if let Some(sevenz_exe) = find_7zip_exe() {
                let arc_canon = canonical_cli_path(arc_path)?;
                let dest_canon = canonical_cli_path(&dest_dir)?;
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon)
            } else {
                extract_7z_rust_safe(arc_path, &dest_dir)
            }
        }
        "rar" => {
            let arc_canon = canonical_cli_path(arc_path)?;
            let dest_canon = canonical_cli_path(&dest_dir)?;
            if let Some(tool) = find_winrar_tool(&["UnRAR.exe", "WinRAR.exe"]) {
                run_unrar_extract(&tool, &arc_canon, &dest_canon)
            } else if let Some(sevenz_exe) = find_7zip_exe() {
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon)
            } else {
                Err("Для распаковки .rar требуется WinRAR или 7-Zip".into())
            }
        }
        "tar" | "gz" | "tgz" | "xz" | "bz2" | "iso" | "cab" => {
            if let Some(sevenz_exe) = find_7zip_exe() {
                let arc_canon = canonical_cli_path(arc_path)?;
                let dest_canon = canonical_cli_path(&dest_dir)?;
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon)
            } else {
                Err(format!("Для распаковки .{ext} требуется 7-Zip"))
            }
        }
        _ => Err(format!(
            "Формат .{ext} пока не поддерживается для распаковки"
        )),
    };

    if let Err(err) = result {
        cleanup_empty_dest(&dest_dir, into_subfolder);
        return Err(err);
    }

    Ok(dest_dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analytics, fs_ops, preview};

    #[test]
    fn test_fs_preview_analytics_and_zip_7z_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("rika_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let tmp_str = tmp.to_string_lossy().into_owned();

        let sub = fs_ops::create_folder(&tmp_str, "docs").unwrap();
        let f1 = fs_ops::create_file(
            &sub,
            "hello.rs",
            "fn main() {\n    println!(\"Rika\");\n}\n",
        )
        .unwrap();
        let _f2 = fs_ops::create_file(&tmp_str, "bin.dat", "\0\0\x01\x02").unwrap();

        let listing = fs_ops::read_directory(&tmp_str, false).unwrap();
        assert_eq!(listing.entries.len(), 2);

        let p_txt = preview::read_file_preview(&f1).unwrap();
        assert_eq!(p_txt.mode, "text");
        assert_eq!(p_txt.lines, 3);

        let p_bin = preview::read_file_preview(&tmp.join("bin.dat").to_string_lossy()).unwrap();
        assert_eq!(p_bin.mode, "binary");

        let props = analytics::analyze_properties(&tmp_str, false).unwrap();
        assert_eq!(props.file_count, 2);
        assert_eq!(props.dir_count, 1);
        assert!(!props.categories.is_empty());

        // ZIP roundtrip
        let zip_path = compress_zip(&[sub.clone()], &tmp_str).unwrap();
        assert!(Path::new(&zip_path).exists());
        let extracted = extract_archive(&zip_path, true).unwrap();
        assert!(Path::new(&extracted).join("docs").join("hello.rs").exists());

        // 7Z roundtrip
        let sz_path = compress_7z(&[sub.clone()], &tmp_str).unwrap();
        assert!(Path::new(&sz_path).exists());
        let extracted_7z = extract_archive(&sz_path, true).unwrap();
        assert!(Path::new(&extracted_7z).join("docs").join("hello.rs").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_zip_slip_rejection_zip_and_7z() {
        let tmp = std::env::temp_dir().join(format!("rika_zipslip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let dest = tmp.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let dest_canon = fs::canonicalize(&dest).unwrap();

        // Direct path validator checks
        assert!(safe_extract_target(&dest_canon, "../evil.txt").is_err());
        assert!(safe_extract_target(&dest_canon, r"..\evil.txt").is_err());
        assert!(safe_extract_target(&dest_canon, r"sub\..\..\evil.txt").is_err());
        assert!(safe_extract_target(&dest_canon, r"C:\Windows\evil.txt").is_err());
        assert!(safe_extract_target(&dest_canon, "/etc/passwd").is_err());
        assert!(safe_extract_target(&dest_canon, r"\evil.txt").is_err());
        assert!(safe_extract_target(&dest_canon, "safe/nested/file.txt").is_ok());

        // Craft malicious ZIP with ../escaped.txt
        let bad_zip = tmp.join("evil.zip");
        {
            let f = File::create(&bad_zip).unwrap();
            let mut zw = ZipWriter::new(f);
            zw.start_file("../escaped_zip.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"pwned").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip_safe(&bad_zip, &dest).is_err());
        assert!(!tmp.join("escaped_zip.txt").exists());

        // Craft malicious 7Z with ../escaped_7z.txt
        let bad_7z = tmp.join("evil.7z");
        let payload = tmp.join("payload.txt");
        fs::write(&payload, b"pwned").unwrap();
        {
            let mut w = sevenz_rust::SevenZWriter::create(&bad_7z).unwrap();
            let entry =
                sevenz_rust::SevenZArchiveEntry::from_path(&payload, "../escaped_7z.txt".into());
            w.push_archive_entry(entry, Some(File::open(&payload).unwrap()))
                .unwrap();
            w.finish().unwrap();
        }
        assert!(extract_7z_rust_safe(&bad_7z, &dest).is_err());
        assert!(!tmp.join("escaped_7z.txt").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
