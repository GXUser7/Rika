use serde::Serialize;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

const MAX_PREVIEW_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct FilePreview {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub mode: String, // "text" | "image" | "binary"
    pub size: u64,
    pub encoding: String,
    pub lines: usize,
    pub truncated: bool,
    pub content: String,
}

pub fn read_file_preview(path_str: &str) -> Result<FilePreview, String> {
    let path = Path::new(path_str);
    let meta = std::fs::metadata(path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let size = meta.len();

    if matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" | "avif"
    ) {
        return Ok(FilePreview {
            path: path_str.to_string(),
            name,
            ext,
            mode: "image".to_string(),
            size,
            encoding: "IMAGE".to_string(),
            lines: 0,
            truncated: false,
            content: String::new(),
        });
    }

    let file = File::open(path).map_err(|e| format!("Нет доступа к файлу: {e}"))?;
    let mut buf = Vec::with_capacity(size.min(MAX_PREVIEW_BYTES as u64) as usize);
    BufReader::new(file)
        .take((MAX_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Ошибка чтения: {e}"))?;

    let truncated = buf.len() > MAX_PREVIEW_BYTES;
    if truncated {
        buf.truncate(MAX_PREVIEW_BYTES);
    }

    // Check UTF-16 BOM first
    if buf.starts_with(&[0xFF, 0xFE]) {
        let (text, _, _) = encoding_rs::UTF_16LE.decode(&buf[2..]);
        let content = text.into_owned();
        let lines = content.lines().count();
        return Ok(FilePreview {
            path: path_str.to_string(),
            name,
            ext,
            mode: "text".to_string(),
            size,
            encoding: "UTF-16 LE".to_string(),
            lines,
            truncated,
            content,
        });
    }

    // Binary check (null byte in first 8 KB)
    let sample_len = buf.len().min(8192);
    if buf[..sample_len].contains(&0) {
        return Ok(FilePreview {
            path: path_str.to_string(),
            name,
            ext,
            mode: "binary".to_string(),
            size,
            encoding: "BINARY".to_string(),
            lines: 0,
            truncated: false,
            content: String::new(),
        });
    }

    let (content, encoding) = match std::str::from_utf8(&buf) {
        Ok(s) => (s.strip_prefix('\u{feff}').unwrap_or(s).to_string(), "UTF-8".to_string()),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::WINDOWS_1251.decode(&buf);
            (decoded.into_owned(), "Windows-1251".to_string())
        }
    };

    let lines = content.lines().count();
    Ok(FilePreview {
        path: path_str.to_string(),
        name,
        ext,
        mode: "text".to_string(),
        size,
        encoding,
        lines,
        truncated,
        content,
    })
}
