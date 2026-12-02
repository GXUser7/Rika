use crate::fs_ops::classify_kind;
use chrono::{DateTime, Local};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, UNIX_EPOCH};

const TOP_HEAVY_LIMIT: usize = 5;
const PARALLEL_MAX_DEPTH: usize = 64;
const CAT_SLOTS: [(&str, &str); 5] = [
    ("media", "Медиа и картинки"),
    ("archive", "Архивы (ZIP/7Z/RAR)"),
    ("bin", "Бинарники и шрифты"),
    ("doc", "Документы и конфиги"),
    ("code", "Код и скрипты"),
];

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

fn cat_index(kind: &str) -> usize {
    match kind {
        "image" | "media" => 0,
        "archive" => 1,
        "bin" => 2,
        "code" | "script" => 4,
        _ => 3,
    }
}

#[derive(Default)]
struct ScanAcc {
    total_bytes: u64,
    file_count: usize,
    dir_count: usize,
    cat_bytes: [u64; CAT_SLOTS.len()],
    cat_counts: [usize; CAT_SLOTS.len()],
    top_heavy: Vec<HeavyFile>,
}

impl ScanAcc {
    #[inline]
    fn record_file<F>(&mut self, size: u64, kind: &'static str, build_heavy: F)
    where
        F: FnOnce() -> HeavyFile,
    {
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.file_count += 1;
        let idx = cat_index(kind);
        self.cat_bytes[idx] = self.cat_bytes[idx].saturating_add(size);
        self.cat_counts[idx] += 1;

        if self.top_heavy.len() < TOP_HEAVY_LIMIT
            || size > self.top_heavy[TOP_HEAVY_LIMIT - 1].size
        {
            self.top_heavy.push(build_heavy());
            self.top_heavy.sort_by(|a, b| b.size.cmp(&a.size));
            if self.top_heavy.len() > TOP_HEAVY_LIMIT {
                self.top_heavy.truncate(TOP_HEAVY_LIMIT);
            }
        }
    }

    fn merge(mut self, other: Self) -> Self {
        self.total_bytes = self.total_bytes.saturating_add(other.total_bytes);
        self.file_count += other.file_count;
        self.dir_count += other.dir_count;
        for i in 0..CAT_SLOTS.len() {
            self.cat_bytes[i] = self.cat_bytes[i].saturating_add(other.cat_bytes[i]);
            self.cat_counts[i] += other.cat_counts[i];
        }
        if !other.top_heavy.is_empty() {
            self.top_heavy.extend(other.top_heavy);
            self.top_heavy.sort_by(|a, b| b.size.cmp(&a.size));
            if self.top_heavy.len() > TOP_HEAVY_LIMIT {
                self.top_heavy.truncate(TOP_HEAVY_LIMIT);
            }
        }
        self
    }
}

#[inline]
fn is_cancelled(cancel: Option<(&AtomicU64, u64)>) -> bool {
    match cancel {
        Some((scan_gen, my_gen)) => scan_gen.load(Ordering::Relaxed) != my_gen,
        None => false,
    }
}

#[cfg(target_os = "windows")]
mod win_scan {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_PARAMETER, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        GetFullPathNameW, WIN32_FIND_DATAW,
    };

    /// Official Win32 `IsReparseTagNameSurrogate(tag)` bit: true for symlinks, NTFS junctions,
    /// volume mount points, and WSL symlinks; false for OneDrive / cloud sync folders.
    const REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;

    struct FindHandleGuard(HANDLE);

    impl Drop for FindHandleGuard {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                unsafe {
                    FindClose(self.0);
                }
            }
        }
    }

    fn utf16_slice_until_nul(buf: &[u16]) -> &[u16] {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        &buf[..len]
    }

    #[inline]
    fn is_dot_or_dotdot(name: &[u16]) -> bool {
        (name.len() == 1 && name[0] == b'.' as u16)
            || (name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16)
    }

    #[inline]
    fn extract_ascii_ext_lower<'a>(name: &[u16], buf: &'a mut [u8; 16]) -> &'a str {
        let mut dot_pos = None;
        for (i, &ch) in name.iter().enumerate().rev() {
            if ch == b'.' as u16 {
                if i > 0 {
                    dot_pos = Some(i);
                }
                break;
            }
        }
        let Some(dot) = dot_pos else {
            return "";
        };
        let ext = &name[dot + 1..];
        if ext.is_empty() || ext.len() > buf.len() {
            return "";
        }
        for (dst, &ch) in buf.iter_mut().zip(ext.iter()) {
            if ch > 0x7f {
                return "";
            }
            *dst = (ch as u8).to_ascii_lowercase();
        }
        std::str::from_utf8(&buf[..ext.len()]).unwrap_or("")
    }

    fn starts_with_ascii(slice: &[u16], prefix: &[u8]) -> bool {
        slice.len() >= prefix.len()
            && slice
                .iter()
                .zip(prefix.iter())
                .all(|(&w, &b)| w == b as u16)
    }

    fn starts_with_ascii_ci(slice: &[u16], prefix: &[u8]) -> bool {
        slice.len() >= prefix.len()
            && slice.iter().zip(prefix.iter()).all(|(&w, &b)| {
                w <= 0x7f && (w as u8).to_ascii_uppercase() == b.to_ascii_uppercase()
            })
    }

    /// Resolves `root` into an extended-length (`\\?\` or `\\?\UNC\`) UTF-16 directory prefix
    /// ending with a single `\`. Allows scanning paths > 260 chars without silent truncation.
    pub(super) fn to_extended_dir_wide(root: &Path) -> Vec<u16> {
        let input_wide: Vec<u16> = root
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let full = if starts_with_ascii(&input_wide, br"\\?\")
            || starts_with_ascii(&input_wide, br"\\.\")
        {
            input_wide[..input_wide.len().saturating_sub(1)].to_vec()
        } else {
            let mut buf = vec![0u16; 512];
            let needed = unsafe {
                GetFullPathNameW(
                    input_wide.as_ptr(),
                    buf.len() as u32,
                    buf.as_mut_ptr(),
                    std::ptr::null_mut(),
                )
            } as usize;
            let resolved = if needed == 0 {
                input_wide[..input_wide.len().saturating_sub(1)].to_vec()
            } else if needed < buf.len() {
                buf[..needed].to_vec()
            } else {
                buf.resize(needed + 1, 0);
                let n2 = unsafe {
                    GetFullPathNameW(
                        input_wide.as_ptr(),
                        buf.len() as u32,
                        buf.as_mut_ptr(),
                        std::ptr::null_mut(),
                    )
                } as usize;
                if n2 > 0 && n2 < buf.len() {
                    buf[..n2].to_vec()
                } else {
                    input_wide[..input_wide.len().saturating_sub(1)].to_vec()
                }
            };

            if starts_with_ascii(&resolved, br"\\?\") || starts_with_ascii(&resolved, br"\\.\") {
                resolved
            } else if starts_with_ascii(&resolved, br"\\") {
                let mut out = Vec::with_capacity(resolved.len() + 8);
                for &b in br"\\?\UNC\" {
                    out.push(b as u16);
                }
                out.extend_from_slice(&resolved[2..]);
                out
            } else {
                let mut out = Vec::with_capacity(resolved.len() + 6);
                for &b in br"\\?\" {
                    out.push(b as u16);
                }
                out.extend_from_slice(&resolved);
                out
            }
        };

        let mut out = full;
        if out.last().copied() != Some(b'\\' as u16) {
            out.push(b'\\' as u16);
        }
        out
    }

    fn strip_extended_prefix(wide: &[u16]) -> String {
        if starts_with_ascii_ci(wide, br"\\?\UNC\") {
            let mut s = String::from(r"\\");
            s.push_str(&String::from_utf16_lossy(&wide[8..]));
            s
        } else if starts_with_ascii(wide, br"\\?\") {
            String::from_utf16_lossy(&wide[4..])
        } else {
            String::from_utf16_lossy(wide)
        }
    }

    fn build_heavy_file(
        root_wide_len: usize,
        dir_wide_with_sep: &[u16],
        name_u16: &[u16],
        kind: &'static str,
        size: u64,
    ) -> HeavyFile {
        let name = String::from_utf16_lossy(name_u16);
        let rel_dir = dir_wide_with_sep
            .get(root_wide_len..)
            .unwrap_or(&[]);
        let mut rel_path = String::from_utf16_lossy(rel_dir);
        rel_path.push_str(&name);

        let mut full_path = strip_extended_prefix(dir_wide_with_sep);
        full_path.push_str(&name);

        HeavyFile {
            name,
            rel_path,
            full_path,
            kind: kind.to_string(),
            size,
        }
    }

    fn enumerate_single_dir(
        root_wide_len: usize,
        dir_wide_with_sep: &[u16],
        acc: &mut ScanAcc,
        subdirs: &mut Vec<Vec<u16>>,
        cancel: Option<(&AtomicU64, u64)>,
    ) {
        if is_cancelled(cancel) {
            return;
        }

        let mut pattern = Vec::with_capacity(dir_wide_with_sep.len() + 2);
        pattern.extend_from_slice(dir_wide_with_sep);
        pattern.push(b'*' as u16);
        pattern.push(0);

        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let mut handle = unsafe {
            FindFirstFileExW(
                pattern.as_ptr(),
                FindExInfoBasic,
                &mut data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                FindExSearchNameMatch,
                std::ptr::null(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        // Older network/SMB shares may reject FIND_FIRST_EX_LARGE_FETCH with ERROR_INVALID_PARAMETER.
        if handle == INVALID_HANDLE_VALUE && unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
            handle = unsafe {
                FindFirstFileExW(
                    pattern.as_ptr(),
                    FindExInfoBasic,
                    &mut data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                    FindExSearchNameMatch,
                    std::ptr::null(),
                    0,
                )
            };
        }
        if handle == INVALID_HANDLE_VALUE {
            return;
        }
        let _guard = FindHandleGuard(handle);

        let mut ext_buf = [0u8; 16];
        let mut ticks: u32 = 0;

        loop {
            ticks = ticks.wrapping_add(1);
            if (ticks & 0x3FF) == 0 && is_cancelled(cancel) {
                return;
            }

            let name_u16 = utf16_slice_until_nul(&data.cFileName);
            if !name_u16.is_empty() && !is_dot_or_dotdot(name_u16) {
                let attrs = data.dwFileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                let is_name_surrogate =
                    is_reparse && (data.dwReserved0 & REPARSE_TAG_NAME_SURROGATE_BIT) != 0;

                if is_dir {
                    acc.dir_count += 1;
                    // Never recurse into symlinks / NTFS junctions / volume mount points to prevent
                    // infinite loops and double-counting, while still recursing into OneDrive cloud dirs.
                    if !is_name_surrogate {
                        let mut child = Vec::with_capacity(dir_wide_with_sep.len() + name_u16.len() + 1);
                        child.extend_from_slice(dir_wide_with_sep);
                        child.extend_from_slice(name_u16);
                        child.push(b'\\' as u16);
                        subdirs.push(child);
                    }
                } else {
                    let size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
                    let ext = extract_ascii_ext_lower(name_u16, &mut ext_buf);
                    let kind = classify_kind(ext);
                    acc.record_file(size, kind, || {
                        build_heavy_file(root_wide_len, dir_wide_with_sep, name_u16, kind, size)
                    });
                }
            }

            let ok = unsafe { FindNextFileW(handle, &mut data) };
            if ok == 0 {
                break;
            }
        }
    }

    fn scan_iterative(
        root_wide_len: usize,
        initial: Vec<u16>,
        cancel: Option<(&AtomicU64, u64)>,
    ) -> ScanAcc {
        let mut acc = ScanAcc::default();
        let mut stack = vec![initial];
        while let Some(dir) = stack.pop() {
            if is_cancelled(cancel) {
                break;
            }
            enumerate_single_dir(root_wide_len, &dir, &mut acc, &mut stack, cancel);
        }
        acc
    }

    fn scan_dir_par(
        root_wide_len: usize,
        dir_wide_with_sep: Vec<u16>,
        depth: usize,
        cancel: Option<(&AtomicU64, u64)>,
    ) -> ScanAcc {
        if is_cancelled(cancel) {
            return ScanAcc::default();
        }
        if depth >= PARALLEL_MAX_DEPTH {
            return scan_iterative(root_wide_len, dir_wide_with_sep, cancel);
        }

        let mut acc = ScanAcc::default();
        let mut subdirs = Vec::new();
        // Close the FindFirstFileExW handle BEFORE descending so we never keep ancestor handles open.
        enumerate_single_dir(root_wide_len, &dir_wide_with_sep, &mut acc, &mut subdirs, cancel);

        if is_cancelled(cancel) || subdirs.is_empty() {
            return acc;
        }

        if subdirs.len() == 1 {
            let sub = subdirs.pop().unwrap();
            let child_acc = scan_dir_par(root_wide_len, sub, depth + 1, cancel);
            return acc.merge(child_acc);
        }

        let sub_acc = subdirs
            .into_par_iter()
            .map(|sub| scan_dir_par(root_wide_len, sub, depth + 1, cancel))
            .reduce(ScanAcc::default, ScanAcc::merge);
        acc.merge(sub_acc)
    }

    pub(super) fn scan_tree(root: &Path, cancel: Option<(&AtomicU64, u64)>) -> ScanAcc {
        let root_wide = to_extended_dir_wide(root);
        let root_len = root_wide.len();
        scan_dir_par(root_len, root_wide, 0, cancel)
    }
}

#[cfg(not(target_os = "windows"))]
mod unix_scan {
    use super::*;
    use walkdir::WalkDir;

    pub(super) fn scan_tree(root: &Path, cancel: Option<(&AtomicU64, u64)>) -> ScanAcc {
        let mut acc = ScanAcc::default();
        for de in WalkDir::new(root)
            .min_depth(1)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if is_cancelled(cancel) {
                break;
            }
            let ft = de.file_type();
            if ft.is_dir() {
                acc.dir_count += 1;
                continue;
            }
            if let Ok(m) = de.metadata() {
                let size = m.len();
                let p = de.path();
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let kind = classify_kind(&ext);
                acc.record_file(size, kind, || HeavyFile {
                    name: p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    rel_path: p
                        .strip_prefix(root)
                        .unwrap_or(p)
                        .to_string_lossy()
                        .into_owned(),
                    full_path: p.to_string_lossy().into_owned(),
                    kind: kind.to_string(),
                    size,
                });
            }
        }
        acc
    }
}

#[allow(dead_code)]
pub fn analyze_properties(path_str: &str, include_sha256: bool) -> Result<ItemProperties, String> {
    analyze_properties_cancelable(path_str, include_sha256, None)
}

pub fn analyze_properties_cancelable(
    path_str: &str,
    include_sha256: bool,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<ItemProperties, String> {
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

    #[cfg(target_os = "windows")]
    let acc = win_scan::scan_tree(root, cancel);
    #[cfg(not(target_os = "windows"))]
    let acc = unix_scan::scan_tree(root, cancel);

    if is_cancelled(cancel) {
        return Err("cancelled".to_string());
    }

    let mut categories: Vec<CategoryStat> = CAT_SLOTS
        .iter()
        .enumerate()
        .filter(|(i, _)| acc.cat_counts[*i] > 0)
        .map(|(i, (key, label))| CategoryStat {
            key: (*key).to_string(),
            label: (*label).to_string(),
            bytes: acc.cat_bytes[i],
            count: acc.cat_counts[i],
        })
        .collect();
    categories.sort_by(|a, b| b.bytes.cmp(&a.bytes));

    Ok(ItemProperties {
        name,
        path: path_str.to_string(),
        is_dir: true,
        ext: String::new(),
        total_bytes: acc.total_bytes,
        file_count: acc.file_count,
        dir_count: acc.dir_count,
        modified_str,
        created_str,
        readonly,
        scan_ms: started.elapsed().as_millis() as u64,
        categories,
        top_heavy: acc.top_heavy,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn make_temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "rika_analytics_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn test_analyze_properties_counts_all_files_dirs_categories_and_top_heavy() {
        let root = make_temp_dir("counts");
        let sub_a = root.join("sub_a");
        let sub_b = root.join("sub_b").join("nested");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();

        fs::write(root.join("big.zip"), vec![1u8; 4096]).unwrap();
        fs::write(sub_a.join("photo.PNG"), vec![2u8; 2048]).unwrap();
        fs::write(sub_a.join("main.rs"), vec![3u8; 512]).unwrap();
        fs::write(sub_b.join("notes.txt"), vec![4u8; 1024]).unwrap();
        fs::write(sub_b.join(".hidden"), vec![5u8; 128]).unwrap();
        fs::write(sub_b.join("zero.bin"), Vec::<u8>::new()).unwrap();

        let props = analyze_properties(root.to_str().unwrap(), false).unwrap();
        assert!(props.is_dir);
        assert_eq!(props.file_count, 6);
        assert_eq!(props.dir_count, 3);
        assert_eq!(props.total_bytes, 4096 + 2048 + 512 + 1024 + 128);

        assert_eq!(props.top_heavy.len(), 5);
        assert_eq!(props.top_heavy[0].name, "big.zip");
        assert_eq!(props.top_heavy[0].rel_path, "big.zip");
        assert_eq!(props.top_heavy[0].size, 4096);
        assert!(!props.top_heavy[0].full_path.starts_with(r"\\?\"));
        assert_eq!(props.top_heavy[1].name, "photo.PNG");
        assert_eq!(props.top_heavy[1].rel_path, r"sub_a\photo.PNG");
        assert_eq!(props.top_heavy[2].rel_path, r"sub_b\nested\notes.txt");

        let cat_sum: u64 = props.categories.iter().map(|c| c.bytes).sum();
        let cat_cnt: usize = props.categories.iter().map(|c| c.count).sum();
        assert_eq!(cat_sum, props.total_bytes);
        assert_eq!(cat_cnt, props.file_count);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_analyze_properties_cancelable_stops_immediately() {
        let root = make_temp_dir("cancel");
        fs::write(root.join("a.txt"), b"hello").unwrap();

        let scan_gen = AtomicU64::new(2);
        let res =
            analyze_properties_cancelable(root.to_str().unwrap(), false, Some((&scan_gen, 1)));
        assert_eq!(res.unwrap_err(), "cancelled");

        let ok =
            analyze_properties_cancelable(root.to_str().unwrap(), false, Some((&scan_gen, 2)))
                .unwrap();
        assert_eq!(ok.file_count, 1);
        assert_eq!(ok.total_bytes, 5);

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_analyze_properties_does_not_double_count_directory_junctions() {
        let root = make_temp_dir("junction");
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("payload.bin"), vec![7u8; 8192]).unwrap();

        let link_dir = root.join("link_to_real");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link_dir)
            .arg(&real_dir)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");

        let props = analyze_properties(root.to_str().unwrap(), false).unwrap();
        assert_eq!(props.file_count, 1, "junction target must not be double-counted");
        assert_eq!(props.total_bytes, 8192);
        assert_eq!(props.dir_count, 2);

        let _ = fs::remove_dir(&link_dir);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_analyze_properties_handles_long_paths_over_260_chars() {
        let root = make_temp_dir("longpath");
        let mut deep = PathBuf::from(format!(r"\\?\{}", root.display()));
        for i in 0..8 {
            deep.push(format!("segment_{i:02}_aaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        }
        fs::create_dir_all(&deep).unwrap();
        let file = deep.join("deep_file.dat");
        assert!(file.to_string_lossy().len() > 280);
        fs::write(&file, vec![9u8; 3333]).unwrap();

        let props = analyze_properties(root.to_str().unwrap(), false).unwrap();
        assert_eq!(props.file_count, 1);
        assert_eq!(props.dir_count, 8);
        assert_eq!(props.total_bytes, 3333);

        let _ = fs::remove_dir_all(format!(r"\\?\{}", root.display()));
    }

    #[test]
    #[ignore = "Manual release benchmark: set RIKA_BENCH_PATH"]
    fn bench_analyze_env_path() {
        let target = std::env::var("RIKA_BENCH_PATH").unwrap_or_else(|_| r"E:\".to_string());
        let p = analyze_properties(&target, false).unwrap();
        let gib = p.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        println!(
            "PATH={} | total_bytes={} ({:.2} GiB) | files={} | dirs={} | scan_ms={}",
            target, p.total_bytes, gib, p.file_count, p.dir_count, p.scan_ms
        );
        for c in &p.categories {
            let cgib = c.bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            println!("  CAT {:8} ({}): {} files, {:.2} GiB", c.key, c.label, c.count, cgib);
        }
        for h in &p.top_heavy {
            let hgib = h.size as f64 / (1024.0 * 1024.0 * 1024.0);
            println!("  HEAVY {:.2} GiB | {}", hgib, h.rel_path);
        }
    }
}
