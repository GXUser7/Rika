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

    zip.finish().map_err(|e| format!("Ошибка финализации ZIP: {e}"))?;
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
    let parent = arc_path
        .parent()
        .ok_or("Некорректный путь архива")?;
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

    if ext == "rar" || ext == "7z" {
        let tool = find_winrar_tool(&["UnRAR.exe", "WinRAR.exe"])
            .ok_or("WinRAR / UnRAR не найден для распаковки")?;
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
        if !output.status.success() {
            return Err("Не удалось распаковать архив через WinRAR".into());
        }
        return Ok(dest_dir.to_string_lossy().into_owned());
    }

    Err(format!("Формат .{ext} пока не поддерживается для распаковки"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analytics, fs_ops, preview};

    #[test]
    fn test_fs_preview_analytics_and_zip_roundtrip() {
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

        let zip_path = compress_zip(&[sub.clone()], &tmp_str).unwrap();
        assert!(Path::new(&zip_path).exists());

        let extracted = extract_archive(&zip_path, true).unwrap();
        assert!(Path::new(&extracted).join("docs").join("hello.rs").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}

