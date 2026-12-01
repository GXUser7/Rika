use crate::fs_ops::unique_target_path;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CREATE_NO_WINDOW: u32 = 0x08000000;

fn find_winrar_tool(names: &[&str]) -> Option<PathBuf> {
    let dirs = [
        r"C:\Program Files\WinRAR",
        r"C:\Program Files (x86)\WinRAR",
    ];
    for dir in dirs {
        for name in names {
            let cand = Path::new(dir).join(name);
            if cand.exists() {
                return Some(cand);
            }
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
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(out) = Command::new("where")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("7z.exe")
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = stdout.lines().next() {
            let p = PathBuf::from(first.trim());
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

pub fn has_7zip_cli() -> bool {
    find_7zip_exe().is_some()
}

fn archive_base_name(sources: &[String], target_dir: &Path) -> String {
    if sources.len() == 1 {
        let p = Path::new(&sources[0]);
        p.file_stem()
            .or_else(|| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "archive".into())
    } else {
        target_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".into())
    }
}

pub fn compress_zip(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_path = unique_target_path(target_dir, &format!("{base}.zip"));

    let file = File::create(&out_path).map_err(|e| format!("Не удалось создать ZIP: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    for src_str in sources {
        let src = Path::new(src_str);
        if !src.exists() {
            continue;
        }
        let parent = src.parent().unwrap_or(target_dir);
        if src.is_dir() {
            for entry in WalkDir::new(src).into_iter().filter_map(Result::ok) {
                let p = entry.path();
                let rel = p
                    .strip_prefix(parent)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.is_empty() {
                    continue;
                }
                if p.is_dir() {
                    let dir_name = if rel.ends_with('/') {
                        rel
                    } else {
                        format!("{rel}/")
                    };
                    zip.add_directory(dir_name, opts)
                        .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                } else {
                    zip.start_file(rel, opts)
                        .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                    let mut f = File::open(p).map_err(|e| e.to_string())?;
                    io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
                }
            }
        } else {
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
        let mut cmd = Command::new(&sevenz_exe);
        cmd.creation_flags(CREATE_NO_WINDOW)
            .current_dir(target_dir)
            .args(["a", "-t7z", "-mx=5", "-y", "--"])
            .arg(&out_path);
        for s in sources {
            cmd.arg(s);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Не удалось запустить 7-Zip: {e}"))?;
        if output.status.success() {
            return Ok(out_path.to_string_lossy().into_owned());
        }
    }

    // Pure-Rust fallback using sevenz-rust (works even without 7-Zip installed!)
    let mut writer = sevenz_rust::SevenZWriter::create(&out_path)
        .map_err(|e| format!("Не удалось создать 7Z архив: {e}"))?;

    for src_str in sources {
        let src = Path::new(src_str);
        if !src.exists() {
            continue;
        }
        let parent = src.parent().unwrap_or(target_dir);
        if src.is_dir() {
            for entry in WalkDir::new(src).into_iter().filter_map(Result::ok) {
                let p = entry.path();
                let rel = p
                    .strip_prefix(parent)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.is_empty() {
                    continue;
                }
                let sz_entry = sevenz_rust::SevenZArchiveEntry::from_path(p, rel);
                if p.is_dir() {
                    writer
                        .push_archive_entry::<File>(sz_entry, None)
                        .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                } else {
                    let f = File::open(p).map_err(|e| e.to_string())?;
                    writer
                        .push_archive_entry(sz_entry, Some(f))
                        .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                }
            }
        } else {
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

    let mut cmd = Command::new(&rar_exe);
    cmd.creation_flags(CREATE_NO_WINDOW)
        .current_dir(target_dir)
        .args(["a", "-ep1", "-r", "-m3", "-idq", "--"])
        .arg(&out_path);

    for s in sources {
        cmd.arg(s);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Не удалось запустить WinRAR: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("WinRAR вернул ошибку: {}", stderr.trim()));
    }

    Ok(out_path.to_string_lossy().into_owned())
}

pub fn extract_archive(archive_path_str: &str, into_subfolder: bool) -> Result<String, String> {
    let arc_path = Path::new(archive_path_str);
    let parent = arc_path.parent().ok_or("Некорректный путь архива")?;
    let stem = arc_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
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

    if ext == "zip" {
        let f = File::open(arc_path).map_err(|e| format!("Не удалось открыть ZIP: {e}"))?;
        let mut archive = ZipArchive::new(f).map_err(|e| format!("Битый ZIP архив: {e}"))?;
        for i in 0..archive.len() {
            let mut item = archive.by_index(i).map_err(|e| e.to_string())?;
            let Some(enclosed) = item.enclosed_name().map(PathBuf::from) else {
                continue;
            };
            let out_file = dest_dir.join(enclosed);
            if item.is_dir() {
                fs::create_dir_all(&out_file).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = out_file.parent() {
                    fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let mut writer = File::create(&out_file).map_err(|e| e.to_string())?;
                io::copy(&mut item, &mut writer).map_err(|e| e.to_string())?;
                let _ = writer.flush();
            }
        }
        return Ok(dest_dir.to_string_lossy().into_owned());
    }

    if ext == "7z" {
        if let Some(sevenz_exe) = find_7zip_exe() {
            let out_arg = format!("-o{}", dest_dir.to_string_lossy());
            let output = Command::new(sevenz_exe)
                .creation_flags(CREATE_NO_WINDOW)
                .args(["x", "-y", &out_arg, "--"])
                .arg(arc_path)
                .output();
            if let Ok(o) = output
                && o.status.success()
            {
                return Ok(dest_dir.to_string_lossy().into_owned());
            }
        }
        // Pure-Rust fallback
        sevenz_rust::decompress_file(arc_path, &dest_dir)
            .map_err(|e| format!("Не удалось распаковать 7Z архив: {e}"))?;
        return Ok(dest_dir.to_string_lossy().into_owned());
    }

    if matches!(
        ext.as_str(),
        "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "iso" | "cab"
    ) {
        // Try 7-Zip first for non-RAR (or as fallback for RAR)
        if ext != "rar"
            && let Some(sevenz_exe) = find_7zip_exe()
        {
            let out_arg = format!("-o{}", dest_dir.to_string_lossy());
            let output = Command::new(sevenz_exe)
                .creation_flags(CREATE_NO_WINDOW)
                .args(["x", "-y", &out_arg, "--"])
                .arg(arc_path)
                .output()
                .map_err(|e| format!("Ошибка запуска 7-Zip: {e}"))?;
            if output.status.success() {
                return Ok(dest_dir.to_string_lossy().into_owned());
            }
        }

        if let Some(tool) = find_winrar_tool(&["UnRAR.exe", "WinRAR.exe"]) {
            let mut dest_arg = dest_dir.to_string_lossy().into_owned();
            if !dest_arg.ends_with('\\') {
                dest_arg.push('\\');
            }
            let output = Command::new(tool)
                .creation_flags(CREATE_NO_WINDOW)
                .args(["x", "-o+", "-idq", "--"])
                .arg(arc_path)
                .arg(&dest_arg)
                .output()
                .map_err(|e| format!("Ошибка запуска UnRAR: {e}"))?;
            if output.status.success() {
                return Ok(dest_dir.to_string_lossy().into_owned());
            }
        }

        if let Some(sevenz_exe) = find_7zip_exe() {
            let out_arg = format!("-o{}", dest_dir.to_string_lossy());
            let output = Command::new(sevenz_exe)
                .creation_flags(CREATE_NO_WINDOW)
                .args(["x", "-y", &out_arg, "--"])
                .arg(arc_path)
                .output()
                .map_err(|e| format!("Ошибка запуска 7-Zip: {e}"))?;
            if output.status.success() {
                return Ok(dest_dir.to_string_lossy().into_owned());
            }
        }

        return Err(format!(
            "Для распаковки .{ext} требуется 7-Zip или WinRAR"
        ));
    }

    Err(format!(
        "Формат .{ext} пока не поддерживается для распаковки"
    ))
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
        let f1 = fs_ops::create_file(&sub, "hello.rs", "fn main() {\n    println!(\"Rika\");\n}\n").unwrap();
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
}
