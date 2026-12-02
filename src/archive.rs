use crate::fs_ops::unique_target_path;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const ARCHIVE_BUF_SIZE: usize = 256 * 1024;
const MAX_CLI_STDOUT_TAIL: usize = 4096;
const MAX_CLI_LINE_BUF: usize = 16 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct ArchiveProgress<'a> {
    pub percent: Option<u8>,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current_name: &'a str,
}

fn percent_from_bytes(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 100;
    }
    ((done.saturating_mul(100)) / total).min(100) as u8
}

fn measure_archive_sources_bytes(sources: &[String]) -> u64 {
    let mut total = 0u64;
    for s in sources {
        let p = Path::new(s);
        let Ok(meta) = fs::symlink_metadata(p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            total = total.saturating_add(meta.len().max(1));
        } else if meta.is_dir() {
            for entry in WalkDir::new(p)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if entry.file_type().is_file() {
                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    total = total.saturating_add(sz.max(1));
                }
            }
        }
    }
    total.max(1)
}

fn copy_stream_with_progress<R: Read + ?Sized, W: Write + ?Sized, F: FnMut(ArchiveProgress<'_>)>(
    reader: &mut R,
    writer: &mut W,
    buf: &mut [u8],
    done_bytes: &mut u64,
    total_bytes: u64,
    name: &str,
    on_progress: &mut F,
) -> io::Result<()> {
    let mut copied = 0u64;
    loop {
        let n = match reader.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        writer.write_all(&buf[..n])?;
        copied = copied.saturating_add(n as u64);
        *done_bytes = done_bytes.saturating_add(n as u64);
        let clamped_done = (*done_bytes).min(total_bytes);
        on_progress(ArchiveProgress {
            percent: Some(percent_from_bytes(clamped_done, total_bytes)),
            done_bytes: clamped_done,
            total_bytes,
            current_name: name,
        });
    }
    if copied == 0 {
        *done_bytes = done_bytes.saturating_add(1);
        let clamped_done = (*done_bytes).min(total_bytes);
        on_progress(ArchiveProgress {
            percent: Some(percent_from_bytes(clamped_done, total_bytes)),
            done_bytes: clamped_done,
            total_bytes,
            current_name: name,
        });
    }
    Ok(())
}

struct ProgressReader<'a, R: Read, F: FnMut(ArchiveProgress<'_>)> {
    inner: R,
    done_bytes: &'a mut u64,
    total_bytes: u64,
    name: &'a str,
    had_bytes: bool,
    on_progress: &'a mut F,
}

impl<R: Read, F: FnMut(ArchiveProgress<'_>)> Read for ProgressReader<'_, R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.had_bytes = true;
            *self.done_bytes = self.done_bytes.saturating_add(n as u64);
            let clamped_done = (*self.done_bytes).min(self.total_bytes);
            (self.on_progress)(ArchiveProgress {
                percent: Some(percent_from_bytes(clamped_done, self.total_bytes)),
                done_bytes: clamped_done,
                total_bytes: self.total_bytes,
                current_name: self.name,
            });
        } else if !self.had_bytes {
            self.had_bytes = true;
            *self.done_bytes = self.done_bytes.saturating_add(1);
            let clamped_done = (*self.done_bytes).min(self.total_bytes);
            (self.on_progress)(ArchiveProgress {
                percent: Some(percent_from_bytes(clamped_done, self.total_bytes)),
                done_bytes: clamped_done,
                total_bytes: self.total_bytes,
                current_name: self.name,
            });
        }
        Ok(n)
    }
}

fn parse_pct_token(tok: &str) -> Option<u8> {
    let digits = tok.strip_suffix('%')?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val: u32 = digits.parse().ok()?;
    if val <= 100 { Some(val as u8) } else { None }
}

/// Parses a CLI progress percentage (0..=100) from 7-Zip `-bsp1` or Rar/UnRAR output.
/// Only accepts leading progress tokens (` 42% 3 + path`) or trailing standalone `%` on
/// known Rar/UnRAR action lines (`Adding file.bin  73%`), ignoring `%` inside filenames
/// and rejecting error/warning diagnostic lines.
pub fn parse_cli_percent(chunk: &str) -> Option<u8> {
    let trimmed = chunk.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut tokens = trimmed.split_whitespace();
    let first = tokens.next()?;
    let head_lc = first.to_lowercase();

    if head_lc.starts_with("error")
        || head_lc.starts_with("warning")
        || head_lc.starts_with("cannot")
        || head_lc.starts_with("fail")
        || head_lc.starts_with("system")
        || head_lc.starts_with("ошибка")
    {
        return None;
    }

    // Case 1: Leading `NN%` (7-Zip `-bsp1`: ` 42% 3 + dir/sale_99%.png`,
    // or consecutive bare percentages: ` 0%  15% 100%`).
    if let Some(first_pct) = parse_pct_token(first) {
        let mut latest = first_pct;
        for tok in tokens {
            if let Some(p) = parse_pct_token(tok) {
                latest = p;
            } else {
                break;
            }
        }
        return Some(latest);
    }

    // Case 2: Console Rar/UnRAR action lines (`Adding <file>  73%`, `Extracting ... 42%`,
    // plus localized Russian WinRAR verbs and continuation `...`) with trailing standalone `NN%`.
    if matches!(
        head_lc.as_str(),
        "adding"
            | "extracting"
            | "updating"
            | "creating"
            | "testing"
            | "compressing"
            | "deleting"
            | "добавление"
            | "извлечение"
            | "обновление"
            | "создание"
            | "тестирование"
            | "..."
    ) && let Some(last) = tokens.last()
    {
        return parse_pct_token(last);
    }

    None
}

fn push_stdout_tail(acc: &mut String, line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    if !acc.is_empty() {
        acc.push('\n');
    }
    acc.push_str(trimmed);
    if acc.len() > MAX_CLI_STDOUT_TAIL {
        let mut cut = acc.len() - MAX_CLI_STDOUT_TAIL;
        while cut < acc.len() && !acc.is_char_boundary(cut) {
            cut += 1;
        }
        if let Some(nl) = acc[cut..].find('\n') {
            cut += nl + 1;
        }
        acc.drain(..cut);
    }
}

fn handle_cli_segment<F: FnMut(ArchiveProgress<'_>)>(
    seg_bytes: &[u8],
    fallback_name: &str,
    last_pct: &mut Option<u8>,
    stdout_acc: &mut String,
    on_progress: &mut F,
) {
    if seg_bytes.is_empty() {
        return;
    }
    let seg = String::from_utf8_lossy(seg_bytes);
    if let Some(pct) = parse_cli_percent(&seg) {
        if *last_pct != Some(pct) {
            *last_pct = Some(pct);
            on_progress(ArchiveProgress {
                percent: Some(pct),
                done_bytes: 0,
                total_bytes: 0,
                current_name: fallback_name,
            });
        }
    } else {
        push_stdout_tail(stdout_acc, &seg);
    }
}

fn run_cli_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    cmd: &mut Command,
    fallback_name: &str,
    on_progress: &mut F,
) -> Result<(bool, String, String), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Не удалось запустить архиватор: {e}"))?;

    let stderr_handle = child.stderr.take().map(|mut err_pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err_pipe.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let mut stdout_acc = String::new();
    let mut last_pct: Option<u8> = None;
    if let Some(mut out_pipe) = child.stdout.take() {
        let mut raw = [0u8; 512];
        let mut line_buf = Vec::<u8>::with_capacity(256);
        loop {
            match out_pipe.read(&mut raw) {
                Ok(0) => {
                    // Flush final unterminated segment at EOF so trailing ERROR lines aren't lost
                    handle_cli_segment(
                        &line_buf,
                        fallback_name,
                        &mut last_pct,
                        &mut stdout_acc,
                        on_progress,
                    );
                    line_buf.clear();
                    break;
                }
                Ok(n) => {
                    for &b in &raw[..n] {
                        if b == b'\r' || b == b'\n' || b == 0x08 {
                            handle_cli_segment(
                                &line_buf,
                                fallback_name,
                                &mut last_pct,
                                &mut stdout_acc,
                                on_progress,
                            );
                            line_buf.clear();
                        } else {
                            line_buf.push(b);
                            if line_buf.len() >= MAX_CLI_LINE_BUF {
                                handle_cli_segment(
                                    &line_buf,
                                    fallback_name,
                                    &mut last_pct,
                                    &mut stdout_acc,
                                    on_progress,
                                );
                                line_buf.clear();
                            }
                        }
                    }
                    // Also check partial buffer for immediate `NN%` updates without trailing CR
                    if !line_buf.is_empty() {
                        let seg = String::from_utf8_lossy(&line_buf);
                        if let Some(pct) = parse_cli_percent(&seg)
                            && last_pct != Some(pct)
                        {
                            last_pct = Some(pct);
                            on_progress(ArchiveProgress {
                                percent: Some(pct),
                                done_bytes: 0,
                                total_bytes: 0,
                                current_name: fallback_name,
                            });
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    handle_cli_segment(
                        &line_buf,
                        fallback_name,
                        &mut last_pct,
                        &mut stdout_acc,
                        on_progress,
                    );
                    line_buf.clear();
                    break;
                }
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Ошибка ожидания архиватора: {e}"))?;
    let stderr_str = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    Ok((status.success(), stdout_acc, stderr_str))
}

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
    extract_zip_safe_with_progress(zip_path, dest_dir, |_| {})
}

pub fn extract_zip_safe_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    zip_path: &Path,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest_canon = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
    let f = File::open(zip_path).map_err(|e| format!("Не удалось открыть ZIP: {e}"))?;
    let mut archive = ZipArchive::new(f).map_err(|e| format!("Битый ZIP архив: {e}"))?;

    let mut total_bytes = 0u64;
    for i in 0..archive.len() {
        if let Ok(item) = archive.by_index_raw(i)
            && !item.is_dir()
        {
            total_bytes = total_bytes.saturating_add(item.size().max(1));
        }
    }
    let total_bytes = total_bytes.max(1);
    let mut done_bytes = 0u64;
    let mut copy_buf = vec![0u8; ARCHIVE_BUF_SIZE];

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
            let display_name = out_file
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| raw_name.clone());
            let write_res = (|| -> io::Result<()> {
                let mut writer = File::create(&out_file)?;
                copy_stream_with_progress(
                    &mut item,
                    &mut writer,
                    &mut copy_buf,
                    &mut done_bytes,
                    total_bytes,
                    &display_name,
                    &mut on_progress,
                )?;
                writer.flush()
            })();
            if let Err(e) = write_res {
                let _ = fs::remove_file(&out_file);
                return Err(e.to_string());
            }
        }
    }
    Ok(())
}

#[allow(dead_code)]
pub fn extract_7z_rust_safe(arc_path: &Path, dest_dir: &Path) -> Result<(), String> {
    extract_7z_rust_safe_with_progress(arc_path, dest_dir, |_| {})
}

pub fn extract_7z_rust_safe_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    arc_path: &Path,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest_canon = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;

    let mut file = File::open(arc_path).map_err(|e| format!("Не удалось открыть 7Z архив: {e}"))?;
    let len = file
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("Не удалось прочитать размер 7Z архива: {e}"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("Не удалось прочитать 7Z архив: {e}"))?;

    let mut seven = sevenz_rust::SevenZReader::new(file, len, sevenz_rust::Password::empty())
        .map_err(|e| format!("Не удалось открыть 7Z архив: {e}"))?;
    let total_bytes: u64 = seven
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_directory())
        .map(|e| e.size().max(1))
        .sum::<u64>()
        .max(1);
    let mut done_bytes = 0u64;
    let mut copy_buf = vec![0u8; ARCHIVE_BUF_SIZE];

    seven
        .for_each_entries(|entry, reader| {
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
                let display_name = out_path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| raw_name.to_string());
                let write_res = (|| -> io::Result<()> {
                    let mut writer = File::create(&out_path)?;
                    copy_stream_with_progress(
                        reader,
                        &mut writer,
                        &mut copy_buf,
                        &mut done_bytes,
                        total_bytes,
                        &display_name,
                        &mut on_progress,
                    )?;
                    writer.flush()
                })();
                if let Err(e) = write_res {
                    let _ = fs::remove_file(&out_path);
                    return Err(sevenz_rust::Error::io(e));
                }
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

#[allow(dead_code)]
pub fn compress_zip(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    compress_zip_with_progress(sources, target_dir_str, |_| {})
}

pub fn compress_zip_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    sources: &[String],
    target_dir_str: &str,
    mut on_progress: F,
) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_path = unique_target_path(target_dir, &format!("{base}.zip"));
    let total_bytes = measure_archive_sources_bytes(sources);
    let mut done_bytes = 0u64;
    let mut copy_buf = vec![0u8; ARCHIVE_BUF_SIZE];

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
                        let display_name = p
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| rel.clone());
                        zip.start_file(rel, opts)
                            .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                        let mut f = File::open(p).map_err(|e| e.to_string())?;
                        copy_stream_with_progress(
                            &mut f,
                            &mut zip,
                            &mut copy_buf,
                            &mut done_bytes,
                            total_bytes,
                            &display_name,
                            &mut on_progress,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
            } else if meta.is_file() {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                zip.start_file(name.clone(), opts)
                    .map_err(|e| format!("Ошибка ZIP: {e}"))?;
                let mut f = File::open(src).map_err(|e| e.to_string())?;
                copy_stream_with_progress(
                    &mut f,
                    &mut zip,
                    &mut copy_buf,
                    &mut done_bytes,
                    total_bytes,
                    &name,
                    &mut on_progress,
                )
                .map_err(|e| e.to_string())?;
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

#[allow(dead_code)]
pub fn compress_7z(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    compress_7z_with_progress(sources, target_dir_str, |_| {})
}

pub fn compress_7z_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    sources: &[String],
    target_dir_str: &str,
    mut on_progress: F,
) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_name = format!("{base}.7z");
    let out_path = unique_target_path(target_dir, &out_name);
    let actual_out_name = out_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or(out_name);

    // Prefer native 7z.exe if installed (fastest multithreaded LZMA2, live -bsp1 progress)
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
            .args(["a", "-t7z", "-mx=5", "-y", "-bsp1", "--"])
            .arg(&canon_out);
        for s in &canon_sources {
            cmd.arg(s);
        }
        let (ok, stdout, stderr) =
            run_cli_with_progress(&mut cmd, &actual_out_name, &mut on_progress)?;
        if ok {
            return Ok(out_path.to_string_lossy().into_owned());
        }
        let _ = fs::remove_file(&out_path);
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
    let total_bytes = measure_archive_sources_bytes(sources);
    let mut done_bytes = 0u64;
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
                    let sz_entry = sevenz_rust::SevenZArchiveEntry::from_path(p, rel.clone());
                    if ft.is_dir() {
                        writer
                            .push_archive_entry::<File>(sz_entry, None)
                            .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                    } else if ft.is_file() {
                        let f = File::open(p).map_err(|e| e.to_string())?;
                        let display_name = p
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or(rel);
                        let pr = ProgressReader {
                            inner: f,
                            done_bytes: &mut done_bytes,
                            total_bytes,
                            name: &display_name,
                            had_bytes: false,
                            on_progress: &mut on_progress,
                        };
                        writer
                            .push_archive_entry(sz_entry, Some(pr))
                            .map_err(|e| format!("Ошибка 7Z: {e}"))?;
                    }
                }
            } else if meta.is_file() {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                let sz_entry = sevenz_rust::SevenZArchiveEntry::from_path(src, name.clone());
                let f = File::open(src).map_err(|e| e.to_string())?;
                let pr = ProgressReader {
                    inner: f,
                    done_bytes: &mut done_bytes,
                    total_bytes,
                    name: &name,
                    had_bytes: false,
                    on_progress: &mut on_progress,
                };
                writer
                    .push_archive_entry(sz_entry, Some(pr))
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

#[allow(dead_code)]
pub fn compress_rar(sources: &[String], target_dir_str: &str) -> Result<String, String> {
    compress_rar_with_progress(sources, target_dir_str, |_| {})
}

pub fn compress_rar_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    sources: &[String],
    target_dir_str: &str,
    mut on_progress: F,
) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Не выбраны файлы для архивации".into());
    }
    let rar_exe = find_winrar_tool(&["Rar.exe", "WinRAR.exe"])
        .ok_or("WinRAR не найден (ожидается C:\\Program Files\\WinRAR\\Rar.exe)")?;

    let target_dir = Path::new(target_dir_str);
    let base = archive_base_name(sources, target_dir);
    let out_name = format!("{base}.rar");
    let out_path = unique_target_path(target_dir, &out_name);
    let actual_out_name = out_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or(out_name);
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

    let is_console_rar = rar_exe
        .file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case("rar.exe"))
        .unwrap_or(false);

    let mut cmd = Command::new(&rar_exe);
    cmd.creation_flags(CREATE_NO_WINDOW).current_dir(target_dir);
    if is_console_rar {
        cmd.args(["a", "-@", "-ep1", "-r", "-m3", "-idc", "-y", "--"]);
    } else {
        on_progress(ArchiveProgress {
            percent: None,
            done_bytes: 0,
            total_bytes: 0,
            current_name: &actual_out_name,
        });
        cmd.args(["a", "-@", "-ep1", "-r", "-m3", "-idq", "-ibck", "-y", "--"]);
    }
    cmd.arg(&canon_out);
    for s in &canon_sources {
        cmd.arg(s);
    }

    let (ok, stdout, stderr) =
        run_cli_with_progress(&mut cmd, &actual_out_name, &mut on_progress)?;
    if !ok {
        let _ = fs::remove_file(&out_path);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(if detail.is_empty() {
            "WinRAR завершил упаковку с ошибкой".into()
        } else {
            format!("WinRAR вернул ошибку: {detail}")
        });
    }

    Ok(out_path.to_string_lossy().into_owned())
}

fn run_7z_extract<F: FnMut(ArchiveProgress<'_>)>(
    sevenz_exe: &Path,
    arc_canon: &Path,
    dest_canon: &Path,
    on_progress: &mut F,
) -> Result<(), String> {
    let out_arg = format!("-o{}", dest_canon.to_string_lossy());
    let arc_name = arc_canon
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "архив".into());
    let mut cmd = Command::new(sevenz_exe);
    cmd.creation_flags(CREATE_NO_WINDOW)
        .args(["x", "-y", "-bsp1", &out_arg, "--"])
        .arg(arc_canon);
    let (ok, stdout, stderr) = run_cli_with_progress(&mut cmd, &arc_name, on_progress)?;
    if ok {
        return Ok(());
    }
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

fn run_unrar_extract<F: FnMut(ArchiveProgress<'_>)>(
    tool: &Path,
    arc_canon: &Path,
    dest_canon: &Path,
    on_progress: &mut F,
) -> Result<(), String> {
    let mut dest_arg = dest_canon.to_string_lossy().into_owned();
    if !dest_arg.ends_with('\\') {
        dest_arg.push('\\');
    }
    let arc_name = arc_canon
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "архив".into());
    let is_console_unrar = tool
        .file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case("unrar.exe"))
        .unwrap_or(false);

    let mut cmd = Command::new(tool);
    cmd.creation_flags(CREATE_NO_WINDOW);
    if is_console_unrar {
        cmd.args(["x", "-@", "-o+", "-idc", "-y", "--"]);
    } else {
        on_progress(ArchiveProgress {
            percent: None,
            done_bytes: 0,
            total_bytes: 0,
            current_name: &arc_name,
        });
        cmd.args(["x", "-@", "-o+", "-idq", "-ibck", "-y", "--"]);
    }
    cmd.arg(arc_canon).arg(&dest_arg);
    let (ok, stdout, stderr) = run_cli_with_progress(&mut cmd, &arc_name, on_progress)?;
    if ok {
        return Ok(());
    }
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    Err(if detail.is_empty() {
        "WinRAR / UnRAR не смог распаковать архив".into()
    } else {
        format!("Ошибка UnRAR: {detail}")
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

#[allow(dead_code)]
pub fn extract_archive(archive_path_str: &str, into_subfolder: bool) -> Result<String, String> {
    extract_archive_with_progress(archive_path_str, into_subfolder, |_| {})
}

pub fn extract_archive_with_progress<F: FnMut(ArchiveProgress<'_>)>(
    archive_path_str: &str,
    into_subfolder: bool,
    mut on_progress: F,
) -> Result<String, String> {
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
        "zip" => extract_zip_safe_with_progress(arc_path, &dest_dir, &mut on_progress),
        "7z" => {
            if let Some(sevenz_exe) = find_7zip_exe() {
                let arc_canon = canonical_cli_path(arc_path)?;
                let dest_canon = canonical_cli_path(&dest_dir)?;
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon, &mut on_progress)
            } else {
                extract_7z_rust_safe_with_progress(arc_path, &dest_dir, &mut on_progress)
            }
        }
        "rar" => {
            let arc_canon = canonical_cli_path(arc_path)?;
            let dest_canon = canonical_cli_path(&dest_dir)?;
            if let Some(tool) = find_winrar_tool(&["UnRAR.exe", "WinRAR.exe"]) {
                run_unrar_extract(&tool, &arc_canon, &dest_canon, &mut on_progress)
            } else if let Some(sevenz_exe) = find_7zip_exe() {
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon, &mut on_progress)
            } else {
                Err("Для распаковки .rar требуется WinRAR или 7-Zip".into())
            }
        }
        "tar" | "gz" | "tgz" | "xz" | "bz2" | "iso" | "cab" => {
            if let Some(sevenz_exe) = find_7zip_exe() {
                let arc_canon = canonical_cli_path(arc_path)?;
                let dest_canon = canonical_cli_path(&dest_dir)?;
                run_7z_extract(&sevenz_exe, &arc_canon, &dest_canon, &mut on_progress)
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

    #[test]
    fn test_cli_percent_parser_and_zip_progress() {
        assert_eq!(parse_cli_percent("  42% 3 + folder/file.txt"), Some(42));
        assert_eq!(parse_cli_percent("  12% 3 + dir/sale_99%.png"), Some(12));
        assert_eq!(parse_cli_percent("  12% 3 + dir/report 99% final.txt"), Some(12));
        assert_eq!(parse_cli_percent(" 0%  15% 100%"), Some(100));
        assert_eq!(parse_cli_percent("Adding file.bin   73%"), Some(73));
        assert_eq!(parse_cli_percent("Adding dir/sale_99%.png   42%"), Some(42));
        assert_eq!(parse_cli_percent("Добавление archive.bin   64%"), Some(64));
        assert_eq!(parse_cli_percent("ERROR: Cannot open file 50%"), None);
        assert_eq!(parse_cli_percent("WARNING: disk 100% full"), None);
        assert_eq!(parse_cli_percent("no percent here 105%"), None);

        // Verify stdout tail buffer keeps the latest lines (where ERROR messages appear)
        let mut tail = String::new();
        for i in 0..300 {
            push_stdout_tail(&mut tail, &format!("+ file_{i:04}_with_some_padding_name.bin"));
        }
        push_stdout_tail(&mut tail, "ERROR: Access is denied.");
        assert!(tail.len() <= MAX_CLI_STDOUT_TAIL);
        assert!(tail.ends_with("ERROR: Access is denied."));

        let tmp = std::env::temp_dir().join(format!("rika_arc_prog_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let src_file = tmp.join("data.bin");
        fs::write(&src_file, vec![0x5Au8; 400 * 1024]).unwrap();

        let mut comp_pcts = Vec::new();
        let zip_path = compress_zip_with_progress(
            &[src_file.to_string_lossy().into_owned()],
            &tmp.to_string_lossy(),
            |ap| {
                if let Some(p) = ap.percent {
                    comp_pcts.push(p);
                }
            },
        )
        .unwrap();
        assert!(!comp_pcts.is_empty());
        assert_eq!(*comp_pcts.last().unwrap(), 100);

        let mut ext_pcts = Vec::new();
        let extracted = extract_archive_with_progress(&zip_path, true, |ap| {
            if let Some(p) = ap.percent {
                ext_pcts.push(p);
            }
        })
        .unwrap();
        assert!(Path::new(&extracted).join("data.bin").exists());
        assert!(!ext_pcts.is_empty());
        assert_eq!(*ext_pcts.last().unwrap(), 100);

        let _ = fs::remove_dir_all(&tmp);
    }
}
