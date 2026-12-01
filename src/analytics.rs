use crate::fs_ops::classify_kind;
use chrono::{DateTime, Local};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;
use std::time::{Instant, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct CategoryStat {
    pub key: String,
    pub label: String,
    pub bytes: u64,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeavyFile {
    pub name: String,
    pub rel_path: String,
    pub full_path: String,
    pub kind: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemProperties {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub ext: String,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub modified_str: String,
    pub created_str: String,
    pub readonly: bool,
    pub scan_ms: u64,
    pub categories: Vec<CategoryStat>,
    pub top_heavy: Vec<HeavyFile>,
    pub sha256: Option<String>,
}

fn fmt_time(t: std::io::Result<std::time::SystemTime>) -> String {
    t.ok()
        .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|dur| {
            let dt: DateTime<Local> = DateTime::from_timestamp_millis(dur.as_millis() as i64)
                .unwrap_or_default()
                .into();
            dt.format("%d.%m.%Y %H:%M").to_string()
        })
        .unwrap_or_else(|| "—".to_string())
}

fn cat_bucket(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "image" | "media" => ("media", "Медиа и картинки"),
        "archive" => ("archive", "Архивы (ZIP/7Z/RAR)"),
        "bin" => ("bin", "Бинарники и шрифты"),
        "code" | "script" => ("code", "Код и скрипты"),
        _ => ("doc", "Документы и конфиги"),
    }
}

pub fn analyze_properties(path_str: &str, include_sha256: bool) -> Result<ItemProperties, String> {
    let started = Instant::now();
    let root = Path::new(path_str);
    let meta = fs::metadata(root).map_err(|e| format!("Нет доступа к свойствам: {e}"))?;
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_str.to_string());
    let modified_str = fmt_time(meta.modified());
    let created_str = fmt_time(meta.created());
    let readonly = meta.permissions().readonly();

    if !meta.is_dir() {
        let ext = root
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let sha = if include_sha256 && meta.len() <= 256 * 1024 * 1024 {
            compute_sha256(root).ok()
        } else {
            None
        };
        return Ok(ItemProperties {
            name,
            path: path_str.to_string(),
            is_dir: false,
            ext,
            total_bytes: meta.len(),
            file_count: 1,
            dir_count: 0,
            modified_str,
            created_str,
            readonly,
            scan_ms: started.elapsed().as_millis() as u64,
            categories: Vec::new(),
            top_heavy: Vec::new(),
            sha256: sha,
        });
    }

    // Collect entries with walkdir (bounded safely at 150k entries so C:\ doesn't stall forever)
    let raw: Vec<walkdir::DirEntry> = WalkDir::new(root)
        .min_depth(1)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .take(150_000)
        .collect();

    struct FileMeta {
        rel: String,
        full: String,
        name: String,
        kind: &'static str,
        cat_key: &'static str,
        size: u64,
    }

    let mut dir_count = 0usize;
    let file_metas: Vec<FileMeta> = raw
        .par_iter()
        .filter_map(|de| {
            let ft = de.file_type();
            if ft.is_dir() {
                return None;
            }
            let m = de.metadata().ok()?;
            let size = m.len();
            let p = de.path();
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let kind = classify_kind(&ext);
            let (cat_key, _) = cat_bucket(kind);
            let rel = p
                .strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned();
            let fname = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            Some(FileMeta {
                rel,
                full: p.to_string_lossy().into_owned(),
                name: fname,
                kind,
                cat_key,
                size,
            })
        })
        .collect();

    for de in &raw {
        if de.file_type().is_dir() {
            dir_count += 1;
        }
    }

    let mut totals = [
        ("media", "Медиа и картинки", 0u64, 0usize),
        ("archive", "Архивы (ZIP/7Z/RAR)", 0u64, 0usize),
        ("bin", "Бинарники и шрифты", 0u64, 0usize),
        ("doc", "Документы и конфиги", 0u64, 0usize),
        ("code", "Код и скрипты", 0u64, 0usize),
    ];

    let mut total_bytes = 0u64;
    for f in &file_metas {
        total_bytes = total_bytes.saturating_add(f.size);
        for slot in &mut totals {
            if slot.0 == f.cat_key {
                slot.2 = slot.2.saturating_add(f.size);
                slot.3 += 1;
                break;
            }
        }
    }

    let mut categories: Vec<CategoryStat> = totals
        .into_iter()
        .filter(|t| t.3 > 0)
        .map(|(key, label, bytes, count)| CategoryStat {
            key: key.to_string(),
            label: label.to_string(),
            bytes,
            count,
        })
        .collect();
    categories.sort_by(|a, b| b.bytes.cmp(&a.bytes));

    let mut heavy_idx: Vec<usize> = (0..file_metas.len()).collect();
    heavy_idx.sort_by(|&a, &b| file_metas[b].size.cmp(&file_metas[a].size));
    let top_heavy: Vec<HeavyFile> = heavy_idx
        .into_iter()
        .take(5)
        .map(|i| {
            let f = &file_metas[i];
            HeavyFile {
                name: f.name.clone(),
                rel_path: f.rel.clone(),
                full_path: f.full.clone(),
                kind: f.kind.to_string(),
                size: f.size,
            }
        })
        .collect();

    Ok(ItemProperties {
        name,
        path: path_str.to_string(),
        is_dir: true,
        ext: String::new(),
        total_bytes,
        file_count: file_metas.len(),
        dir_count,
        modified_str,
        created_str,
        readonly,
        scan_ms: started.elapsed().as_millis() as u64,
        categories,
        top_heavy,
        sha256: None,
    })
}

pub fn compute_sha256(path: &Path) -> Result<String, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(f);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}
