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
    pub mode: String, // "text" | "image" | "video" | "binary"
    pub size: u64,
    pub encoding: String,
    pub lines: usize,
    pub truncated: bool,
    pub content: String,
}

fn looks_like_mpeg_ts(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 564];
    let mut total = 0usize;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(_) => return false,
        }
    }
    if total == 0 {
        return false;
    }
    let slice = &buf[..total];
    // Real MPEG-TS streams carry NUL bytes or periodic 0x47 sync bytes (188-byte TS / 192-byte BDAV)
    if slice.contains(&0) {
        return true;
    }
    if total >= 189 && slice[0] == 0x47 && slice[188] == 0x47 {
        return true;
    }
    if total >= 197 && slice[4] == 0x47 && slice[196] == 0x47 {
        return true;
    }
    false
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

    let is_video = if ext == "ts" {
        looks_like_mpeg_ts(path)
    } else {
        crate::video_thumb::is_video_extension(&ext)
    };
    if is_video {
        return Ok(FilePreview {
            path: path_str.to_string(),
            name,
            ext,
            mode: "video".to_string(),
            size,
            encoding: "VIDEO".to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_video_preview_returns_immediately_without_reading_content() {
        let base = std::env::temp_dir().join(format!("rika_preview_video_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        for filename in ["movie.mp4", "CLIP.MKV", "demo.webm", "cam.m2ts", "old.vob"] {
            let p = base.join(filename);
            // Write binary payload with NUL bytes to prove it returns "video", never "binary"
            let payload = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom";
            std::fs::write(&p, payload).unwrap();

            let prev = read_file_preview(&p.to_string_lossy()).expect("video preview should succeed");
            assert_eq!(prev.mode, "video", "expected video mode for {filename}");
            assert_eq!(prev.encoding, "VIDEO");
            assert_eq!(prev.name, filename);
            assert_eq!(prev.size, payload.len() as u64);
            assert_eq!(prev.lines, 0);
            assert!(!prev.truncated);
            assert!(prev.content.is_empty());
        }

        // Plain text file still returns text preview
        let txt = base.join("notes.txt");
        std::fs::write(&txt, "hello\nworld").unwrap();
        let txt_prev = read_file_preview(&txt.to_string_lossy()).unwrap();
        assert_eq!(txt_prev.mode, "text");
        assert_eq!(txt_prev.lines, 2);

        // TypeScript `.ts` / `.d.ts` source files MUST stay text preview (NOT misclassified as video)
        for (ts_name, ts_body) in [
            ("app.ts", "export const greeting: string = 'hello';\nconsole.log(greeting);\n"),
            ("types.d.ts", "export interface Item { id: number; name: string; }\n"),
        ] {
            let ts_path = base.join(ts_name);
            std::fs::write(&ts_path, ts_body).unwrap();
            let ts_prev = read_file_preview(&ts_path.to_string_lossy()).unwrap();
            assert_eq!(ts_prev.mode, "text", "TypeScript file {ts_name} should stay text");
            assert_eq!(ts_prev.encoding, "UTF-8");
            assert!(ts_prev.content.contains("export "));
        }

        // Real MPEG-TS `.ts` binary stream (0x47 sync bytes at 0 and 188) MUST return mode: "video"
        let mut mpeg_ts = vec![0xFFu8; 376];
        mpeg_ts[0] = 0x47;
        mpeg_ts[188] = 0x47;
        let mpeg_path = base.join("broadcast.ts");
        std::fs::write(&mpeg_path, &mpeg_ts).unwrap();
        let mpeg_prev = read_file_preview(&mpeg_path.to_string_lossy()).unwrap();
        assert_eq!(mpeg_prev.mode, "video");
        assert_eq!(mpeg_prev.encoding, "VIDEO");
        assert!(mpeg_prev.content.is_empty());

        // MPEG-TS with NUL bytes also returns mode: "video"
        let mpeg_nul_path = base.join("stream_nul.ts");
        std::fs::write(&mpeg_nul_path, b"\x47\x40\x00\x10\x00\x00\xb0\x0d").unwrap();
        let mpeg_nul_prev = read_file_preview(&mpeg_nul_path.to_string_lossy()).unwrap();
        assert_eq!(mpeg_nul_prev.mode, "video");
        assert_eq!(mpeg_nul_prev.encoding, "VIDEO");

        let _ = std::fs::remove_dir_all(&base);
    }
}
