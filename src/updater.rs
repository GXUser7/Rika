use crate::archive::extract_zip_safe;
use crate::gdrive::sanitize_filename;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/GXUser7/Rika/releases/latest";
const MAX_REDIRECTS: usize = 6;
const ALLOWED_HOSTS: [&str; 4] = [
    "api.github.com",
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

#[derive(Debug, Clone, Serialize)]
pub struct UpdaterState {
    pub status: String, // "idle"|"checking"|"current"|"available"|"downloading"|"ready"|"failed"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
    pub asset_name: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub error: Option<String>,
    pub can_self_update: bool,
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default)]
struct InternalReleaseInfo {
    download_url: Option<String>,
    checksum_url: Option<String>,
    downloaded_path: Option<PathBuf>,
    expected_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    // Ignore +build metadata
    let without_build = trimmed.split('+').next().unwrap_or("");
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
        Some((c, _)) => (c, None),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u64 = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        prerelease: pre,
    })
}

fn compare_prerelease(a: &Option<String>, b: &Option<String>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater, // release > prerelease
        (Some(_), None) => Ordering::Less,
        (Some(pa), Some(pb)) => {
            let mut ia = pa.split('.');
            let mut ib = pb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(sa), Some(sb)) => {
                        let cmp = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                            (Ok(na), Ok(nb)) => na.cmp(&nb),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => sa.cmp(sb),
                        };
                        if cmp != Ordering::Equal {
                            return cmp;
                        }
                    }
                }
            }
        }
    }
}

pub fn compare_semver(a: &str, b: &str) -> Option<Ordering> {
    let va = parse_semver(a)?;
    let vb = parse_semver(b)?;
    Some(
        va.major
            .cmp(&vb.major)
            .then_with(|| va.minor.cmp(&vb.minor))
            .then_with(|| va.patch.cmp(&vb.patch))
            .then_with(|| compare_prerelease(&va.prerelease, &vb.prerelease)),
    )
}

/// Returns `true` if `candidate` is strictly newer than `current`.
/// Ignores prerelease candidates unless `current` is itself a prerelease.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let (Some(cur), Some(cand)) = (parse_semver(current), parse_semver(candidate)) else {
        return false;
    };
    if cand.prerelease.is_some() && cur.prerelease.is_none() {
        return false;
    }
    compare_semver(candidate, current) == Some(Ordering::Greater)
}

/// Validates that an update URL uses strict HTTPS, has no whitespace/control chars/userinfo,
/// and targets one of the exact allowlisted GitHub hosts.
pub fn validate_update_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || (c as u32) < 0x20 || c == '\x7f')
    {
        return Err("Некорректный URL обновления".into());
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err("Разрешены только защищённые HTTPS-ссылки обновлений".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return Err("Недопустимый хост URL обновления".into());
    }
    // Strip optional :443 port (reject non-443 ports)
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return Err("Недопустимый порт URL обновления".into()),
        None => authority,
    };
    let host_lc = host.to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host_lc.as_str()) {
        return Err(format!("Хост «{host}» не входит в белый список обновлений"));
    }
    Ok(trimmed.to_string())
}

fn resolve_redirect_url(current_url: &str, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return validate_update_url(loc);
    }
    if loc.starts_with("//") {
        return validate_update_url(&format!("https:{loc}"));
    }
    if loc.starts_with('/') {
        let rest = current_url
            .strip_prefix("https://")
            .ok_or_else(|| "Некорректный базовый URL".to_string())?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        return validate_update_url(&format!("https://{authority}{loc}"));
    }
    Err("Неподдерживаемый относительный редирект обновления".into())
}

fn build_updater_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30))
        .user_agent(concat!("Rika/", env!("CARGO_PKG_VERSION")))
        .build()
}

enum FetchError {
    Status(u16),
    Other(String),
}

fn get_allowlisted_with_redirects(
    initial_url: &str,
    accept_header: Option<&str>,
) -> Result<ureq::Response, FetchError> {
    let agent = build_updater_agent();
    let mut current = validate_update_url(initial_url).map_err(FetchError::Other)?;

    for _hop in 0..=MAX_REDIRECTS {
        let mut req = agent.get(&current);
        if let Some(acc) = accept_header {
            req = req.set("Accept", acc);
        }
        match req.call() {
            Ok(resp) => {
                let code = resp.status();
                if matches!(code, 301 | 302 | 303 | 307 | 308) {
                    let loc = resp.header("Location").unwrap_or("");
                    current = resolve_redirect_url(&current, loc).map_err(FetchError::Other)?;
                    continue;
                }
                return Ok(resp);
            }
            Err(ureq::Error::Status(code, resp))
                if matches!(code, 301 | 302 | 303 | 307 | 308) =>
            {
                let loc = resp.header("Location").unwrap_or("");
                current = resolve_redirect_url(&current, loc).map_err(FetchError::Other)?;
                continue;
            }
            Err(ureq::Error::Status(code, _)) => return Err(FetchError::Status(code)),
            Err(ureq::Error::Transport(t)) => return Err(FetchError::Other(t.to_string())),
        }
    }

    Err(FetchError::Other(
        "Слишком много перенаправлений при загрузке обновления".to_string(),
    ))
}

fn is_non_win_x64_asset(name_lc: &str) -> bool {
    let blocked_tokens = [
        "linux", "macos", "darwin", "osx", "arm64", "aarch64", "x86.", "i686", "32bit",
    ];
    let blocked_exts = [".sha256", ".sha512", ".sig", ".asc", ".txt", ".deb", ".rpm", ".dmg", ".appimage", ".tar.gz"];
    blocked_tokens.iter().any(|t| name_lc.contains(t))
        || blocked_exts.iter().any(|ext| name_lc.ends_with(ext))
}

fn is_installer_name(name_lc: &str) -> bool {
    name_lc.ends_with(".exe") && (name_lc.contains("setup") || name_lc.contains("installer"))
}

/// Selects the preferred Windows x64 update asset and optional companion SHA-256 checksum asset.
/// Priority: `*setup*.exe` -> `rika*.zip` -> `*.zip` -> `rika*.exe` -> `*.exe`.
pub fn select_release_asset(
    assets: &[ReleaseAsset],
) -> Option<(ReleaseAsset, Option<ReleaseAsset>)> {
    let candidates: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| !is_non_win_x64_asset(&a.name.to_ascii_lowercase()))
        .collect();

    let chosen = candidates
        .iter()
        .find(|a| is_installer_name(&a.name.to_ascii_lowercase()))
        .or_else(|| {
            candidates.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.starts_with("rika") && n.ends_with(".zip")
            })
        })
        .or_else(|| {
            candidates
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        })
        .or_else(|| {
            candidates.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.starts_with("rika") && n.ends_with(".exe")
            })
        })
        .or_else(|| {
            candidates
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })?;

    let exact_sha_name = format!("{}.sha256", chosen.name.to_ascii_lowercase());
    let checksum = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase() == exact_sha_name)
        .or_else(|| {
            assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n == "sha256sums.txt" || n == "sha256sums" || n == "checksums.txt" || n.ends_with(".sha256")
            })
        })
        .cloned();

    Some(((*chosen).clone(), checksum))
}

pub fn parse_sha256_for_asset(content: &str, asset_name: &str) -> Option<String> {
    let target_lc = asset_name.to_ascii_lowercase();
    let mut single_hash: Option<String> = None;
    let mut valid_lines = 0usize;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        valid_lines += 1;
        let hash_lc = hash.to_ascii_lowercase();
        if let Some(fname_raw) = parts.next() {
            let fname = fname_raw.trim_start_matches('*').to_ascii_lowercase();
            let base = Path::new(&fname)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&fname);
            if base == target_lc {
                return Some(hash_lc);
            }
        } else {
            single_hash = Some(hash_lc);
        }
    }

    if valid_lines == 1 {
        single_hash
    } else {
        None
    }
}

pub fn detect_can_self_update() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let norm = exe.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    !norm.contains(r"\target\debug\") && !norm.contains(r"\target\release\")
}

fn updates_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rika")
        .join("updates")
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

pub struct UpdaterManager {
    state: Mutex<UpdaterState>,
    internal: Mutex<InternalReleaseInfo>,
    cancel_flag: Arc<AtomicBool>,
    busy_flag: Arc<AtomicBool>,
    on_change: Arc<dyn Fn(&UpdaterState) + Send + Sync>,
}

impl UpdaterManager {
    pub fn new(on_change: Arc<dyn Fn(&UpdaterState) + Send + Sync>) -> Self {
        let initial = UpdaterState {
            status: "idle".to_string(),
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            latest_version: None,
            release_notes: None,
            release_url: None,
            asset_name: None,
            downloaded_bytes: 0,
            total_bytes: 0,
            percent: 0,
            error: None,
            can_self_update: detect_can_self_update(),
            checked_at: None,
        };
        Self {
            state: Mutex::new(initial),
            internal: Mutex::new(InternalReleaseInfo::default()),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            busy_flag: Arc::new(AtomicBool::new(false)),
            on_change,
        }
    }

    pub fn get_state(&self) -> UpdaterState {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| UpdaterState {
                status: "idle".into(),
                current_version: env!("CARGO_PKG_VERSION").into(),
                latest_version: None,
                release_notes: None,
                release_url: None,
                asset_name: None,
                downloaded_bytes: 0,
                total_bytes: 0,
                percent: 0,
                error: None,
                can_self_update: detect_can_self_update(),
                checked_at: None,
            })
    }

    fn update_and_emit<F>(&self, f: F) -> UpdaterState
    where
        F: FnOnce(&mut UpdaterState),
    {
        let snapshot = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard);
            guard.clone()
        };
        (self.on_change)(&snapshot);
        snapshot
    }

    pub fn check_for_updates(&self, manual: bool) -> Result<UpdaterState, String> {
        if self
            .busy_flag
            .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
            .is_err()
        {
            return Ok(self.get_state());
        }

        let prev_state = self.get_state();
        if manual {
            self.update_and_emit(|s| {
                s.status = "checking".to_string();
                s.error = None;
            });
        }

        let res = self.check_inner(manual, &prev_state);
        self.busy_flag.store(false, AtomicOrdering::SeqCst);
        res
    }

    fn check_inner(&self, manual: bool, prev_state: &UpdaterState) -> Result<UpdaterState, String> {
        let resp = match get_allowlisted_with_redirects(
            LATEST_RELEASE_URL,
            Some("application/vnd.github+json"),
        ) {
            Ok(r) => r,
            Err(FetchError::Status(404)) => {
                // No GitHub Releases published yet -> treat cleanly as up-to-date
                let st = self.update_and_emit(|s| {
                    s.status = "current".to_string();
                    s.latest_version = Some(s.current_version.clone());
                    s.error = None;
                    s.checked_at = Some(now_unix_secs());
                });
                return Ok(st);
            }
            Err(e) => {
                let msg = match e {
                    FetchError::Status(403) => {
                        "Достигнут лимит запросов GitHub API — повторите позже".to_string()
                    }
                    FetchError::Status(code) => {
                        format!("GitHub вернул ошибку HTTP {code}")
                    }
                    FetchError::Other(_) => {
                        "Не удалось связаться с GitHub — проверьте интернет".to_string()
                    }
                };
                if manual {
                    let st = self.update_and_emit(|s| {
                        s.status = "failed".to_string();
                        s.error = Some(msg.clone());
                        s.checked_at = Some(now_unix_secs());
                    });
                    return Ok(st);
                } else {
                    // Silent background check: keep previous non-error state quietly
                    return Ok(prev_state.clone());
                }
            }
        };

        let body: Value = match resp.into_json() {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Некорректный ответ GitHub Releases: {e}");
                if manual {
                    let st = self.update_and_emit(|s| {
                        s.status = "failed".to_string();
                        s.error = Some(msg);
                        s.checked_at = Some(now_unix_secs());
                    });
                    return Ok(st);
                }
                return Ok(prev_state.clone());
            }
        };

        let tag_raw = body["tag_name"].as_str().unwrap_or("").trim();
        let latest_clean = tag_raw.trim_start_matches(['v', 'V']).to_string();
        let release_notes = body["body"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let release_url = body["html_url"]
            .as_str()
            .and_then(|u| validate_update_url(u).ok())
            .or_else(|| Some("https://github.com/GXUser7/Rika/releases/latest".to_string()));

        let assets: Vec<ReleaseAsset> = body["assets"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| {
                        let name = a["name"].as_str()?.to_string();
                        let url = a["browser_download_url"].as_str()?.to_string();
                        let size = a["size"].as_u64().unwrap_or(0);
                        validate_update_url(&url).ok()?;
                        Some(ReleaseAsset {
                            name,
                            download_url: url,
                            size,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let current_ver = env!("CARGO_PKG_VERSION");
        if !is_newer_version(current_ver, &latest_clean) {
            let st = self.update_and_emit(|s| {
                s.status = "current".to_string();
                s.latest_version = if latest_clean.is_empty() {
                    Some(s.current_version.clone())
                } else {
                    Some(latest_clean)
                };
                s.release_notes = release_notes;
                s.release_url = release_url;
                s.asset_name = None;
                s.downloaded_bytes = 0;
                s.total_bytes = 0;
                s.percent = 0;
                s.error = None;
                s.checked_at = Some(now_unix_secs());
            });
            return Ok(st);
        }

        let selected = select_release_asset(&assets);
        let (asset_name, download_url, checksum_url, asset_size) = match selected {
            Some((asset, sha_asset)) => (
                Some(asset.name),
                Some(asset.download_url),
                sha_asset.map(|a| a.download_url),
                asset.size,
            ),
            None => (None, None, None, 0),
        };

        // Check if this exact asset was already downloaded previously
        let already_ready_path = asset_name.as_ref().and_then(|name| {
            let candidate = updates_dir().join(sanitize_filename(name));
            if candidate.is_file() && (asset_size == 0 || fs::metadata(&candidate).map(|m| m.len()).unwrap_or(0) == asset_size) {
                Some(candidate)
            } else {
                None
            }
        });

        if let Ok(mut info) = self.internal.lock() {
            info.download_url = download_url;
            info.checksum_url = checksum_url;
            info.expected_size = asset_size;
            info.downloaded_path = already_ready_path.clone();
        }

        let has_ready = already_ready_path.is_some();
        let st = self.update_and_emit(|s| {
            s.status = if has_ready {
                "ready".to_string()
            } else {
                "available".to_string()
            };
            s.latest_version = Some(latest_clean);
            s.release_notes = release_notes;
            s.release_url = release_url;
            s.asset_name = asset_name;
            s.total_bytes = asset_size;
            s.downloaded_bytes = if has_ready { asset_size } else { 0 };
            s.percent = if has_ready { 100 } else { 0 };
            s.error = None;
            s.checked_at = Some(now_unix_secs());
        });

        Ok(st)
    }

    pub fn cancel_download(&self) -> UpdaterState {
        self.cancel_flag.store(true, AtomicOrdering::SeqCst);
        self.get_state()
    }

    pub fn download_update(&self) -> Result<UpdaterState, String> {
        if self
            .busy_flag
            .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
            .is_err()
        {
            return Ok(self.get_state());
        }
        self.cancel_flag.store(false, AtomicOrdering::SeqCst);
        let res = self.download_inner();
        self.busy_flag.store(false, AtomicOrdering::SeqCst);
        res
    }

    fn download_inner(&self) -> Result<UpdaterState, String> {
        let (download_url, checksum_url, expected_size) = {
            let info = self.internal.lock().unwrap_or_else(|e| e.into_inner());
            (
                info.download_url.clone(),
                info.checksum_url.clone(),
                info.expected_size,
            )
        };
        let asset_name = self.get_state().asset_name;

        let (Some(url), Some(name)) = (download_url, asset_name) else {
            return Err("Для этого релиза не найден установочный файл Windows x64".into());
        };

        let dir = updates_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("Не удалось создать папку updates: {e}"))?;
        let safe_name = sanitize_filename(&name);
        let final_path = dir.join(&safe_name);
        let part_path = dir.join(format!("{safe_name}.part"));

        self.update_and_emit(|s| {
            s.status = "downloading".to_string();
            s.downloaded_bytes = 0;
            s.total_bytes = expected_size;
            s.percent = 0;
            s.error = None;
        });

        let resp = match get_allowlisted_with_redirects(&url, Some("application/octet-stream")) {
            Ok(r) => r,
            Err(e) => {
                let msg = match e {
                    FetchError::Status(code) => {
                        format!("Ошибка скачивания обновления (HTTP {code})")
                    }
                    FetchError::Other(s) => format!("Ошибка скачивания обновления: {s}"),
                };
                let st = self.update_and_emit(|s| {
                    s.status = "failed".to_string();
                    s.error = Some(msg.clone());
                });
                return Ok(st);
            }
        };

        let header_len = resp
            .header("Content-Length")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(expected_size);

        let mut reader = resp.into_reader();
        let mut out = match File::create(&part_path) {
            Ok(f) => f,
            Err(e) => {
                let msg = format!("Не удалось создать временный файл обновления: {e}");
                let st = self.update_and_emit(|s| {
                    s.status = "failed".to_string();
                    s.error = Some(msg);
                });
                return Ok(st);
            }
        };

        let mut downloaded: u64 = 0;
        let mut last_emit = Instant::now();
        let mut last_pct: u8 = 0;
        let mut buf = [0u8; 64 * 1024];

        loop {
            if self.cancel_flag.load(AtomicOrdering::SeqCst) {
                drop(out);
                let _ = fs::remove_file(&part_path);
                let st = self.update_and_emit(|s| {
                    s.status = "available".to_string();
                    s.downloaded_bytes = 0;
                    s.percent = 0;
                    s.error = None;
                });
                return Ok(st);
            }

            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = out.write_all(&buf[..n]) {
                        drop(out);
                        let _ = fs::remove_file(&part_path);
                        let msg = format!("Ошибка записи обновления на диск: {e}");
                        let st = self.update_and_emit(|s| {
                            s.status = "failed".to_string();
                            s.error = Some(msg);
                        });
                        return Ok(st);
                    }
                    downloaded += n as u64;
                    let pct = if header_len > 0 {
                        ((downloaded as f64 / header_len as f64) * 100.0)
                            .round()
                            .clamp(0.0, 100.0) as u8
                    } else {
                        0
                    };
                    if pct != last_pct && last_emit.elapsed() >= Duration::from_millis(100) {
                        last_pct = pct;
                        last_emit = Instant::now();
                        self.update_and_emit(|s| {
                            s.downloaded_bytes = downloaded;
                            s.total_bytes = header_len;
                            s.percent = pct;
                        });
                    }
                }
                Err(e) => {
                    drop(out);
                    let _ = fs::remove_file(&part_path);
                    let msg = format!("Сбой загрузки обновления: {e}");
                    let st = self.update_and_emit(|s| {
                        s.status = "failed".to_string();
                        s.error = Some(msg);
                    });
                    return Ok(st);
                }
            }
        }

        if let Err(e) = out.flush() {
            drop(out);
            let _ = fs::remove_file(&part_path);
            let st = self.update_and_emit(|s| {
                s.status = "failed".to_string();
                s.error = Some(format!("Ошибка завершения файла: {e}"));
            });
            return Ok(st);
        }
        drop(out);

        // Verify SHA-256 checksum if the release includes a checksum file
        if let Some(sha_url) = checksum_url {
            match get_allowlisted_with_redirects(&sha_url, Some("text/plain")) {
                Ok(sha_resp) => {
                    if let Ok(text) = sha_resp.into_string()
                        && let Some(expected_hash) = parse_sha256_for_asset(&text, &name)
                    {
                        match compute_file_sha256(&part_path) {
                            Ok(actual_hash) if actual_hash.eq_ignore_ascii_case(&expected_hash) => {}
                            Ok(_) => {
                                let _ = fs::remove_file(&part_path);
                                let st = self.update_and_emit(|s| {
                                    s.status = "failed".to_string();
                                    s.error = Some(
                                        "Контрольная сумма SHA-256 обновления не совпала — файл удалён"
                                            .to_string(),
                                    );
                                    s.downloaded_bytes = 0;
                                    s.percent = 0;
                                });
                                return Ok(st);
                            }
                            Err(e) => {
                                let _ = fs::remove_file(&part_path);
                                let st = self.update_and_emit(|s| {
                                    s.status = "failed".to_string();
                                    s.error = Some(format!("Не удалось проверить SHA-256: {e}"));
                                });
                                return Ok(st);
                            }
                        }
                    }
                }
                Err(_) => {
                    // Companion checksum download failed — proceed only if no checksum file was required,
                    // or fail safely when checksum asset was explicitly published.
                    let _ = fs::remove_file(&part_path);
                    let st = self.update_and_emit(|s| {
                        s.status = "failed".to_string();
                        s.error = Some("Не удалось загрузить файл контрольной суммы SHA-256".into());
                    });
                    return Ok(st);
                }
            }
        }

        // Atomic rename `.part` -> final
        if let Err(e) = fs::rename(&part_path, &final_path) {
            if final_path.exists() {
                let _ = fs::remove_file(&final_path);
                if let Err(e2) = fs::rename(&part_path, &final_path) {
                    let _ = fs::remove_file(&part_path);
                    let st = self.update_and_emit(|s| {
                        s.status = "failed".to_string();
                        s.error = Some(format!("Не удалось сохранить обновление: {e2}"));
                    });
                    return Ok(st);
                }
            } else {
                let _ = fs::remove_file(&part_path);
                let st = self.update_and_emit(|s| {
                    s.status = "failed".to_string();
                    s.error = Some(format!("Не удалось сохранить обновление: {e}"));
                });
                return Ok(st);
            }
        }

        if let Ok(mut info) = self.internal.lock() {
            info.downloaded_path = Some(final_path);
        }

        let st = self.update_and_emit(|s| {
            s.status = "ready".to_string();
            s.downloaded_bytes = downloaded;
            s.total_bytes = downloaded.max(header_len);
            s.percent = 100;
            s.error = None;
        });
        Ok(st)
    }

    /// Launches the downloaded installer or stages a portable self-update batch script.
    /// Returns `Ok(true)` when Rika should exit immediately so the update can apply.
    pub fn install_update(&self) -> Result<bool, String> {
        let state = self.get_state();
        if !state.can_self_update {
            return Err(
                "Автоустановка отключена для dev-сборки — откройте страницу релиза на GitHub"
                    .into(),
            );
        }
        let downloaded_path = self
            .internal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .downloaded_path
            .clone()
            .ok_or_else(|| "Обновление ещё не загружено".to_string())?;

        if !downloaded_path.is_file() {
            return Err("Скачанный файл обновления не найден — загрузите повторно".into());
        }

        let fname_lc = downloaded_path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        // Case 1: Dedicated Windows installer (*setup*.exe / *installer*.exe)
        if is_installer_name(&fname_lc) {
            Command::new(&downloaded_path)
                .spawn()
                .map_err(|e| format!("Не удалось запустить установщик: {e}"))?;
            return Ok(true);
        }

        // Case 2: Portable .zip or standalone .exe -> stage & swap via apply_update.cmd
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Не удалось определить путь rika.exe: {e}"))?;
        let app_dir = current_exe
            .parent()
            .ok_or_else(|| "Некорректная папка приложения".to_string())?;

        let staged_dir = updates_dir().join("staged");
        let _ = fs::remove_dir_all(&staged_dir);
        fs::create_dir_all(&staged_dir)
            .map_err(|e| format!("Не удалось создать папку staging: {e}"))?;

        if fname_lc.ends_with(".zip") {
            extract_zip_safe(&downloaded_path, &staged_dir)?;
        } else if fname_lc.ends_with(".exe") {
            fs::copy(&downloaded_path, staged_dir.join("rika.exe"))
                .map_err(|e| format!("Не удалось подготовить rika.exe: {e}"))?;
        } else {
            return Err(format!("Неподдерживаемый формат пакета обновления: {fname_lc}"));
        }

        let staged_exe = find_file_in_staged(&staged_dir, "rika.exe")
            .ok_or_else(|| "В архиве обновления не найден rika.exe".to_string())?;
        let staged_dll = find_file_in_staged(&staged_dir, "WebView2Loader.dll");

        let pid = std::process::id();
        let mut bak_exe = current_exe.as_os_str().to_os_string();
        bak_exe.push(".bak");
        let dst_dll = app_dir.join("WebView2Loader.dll");

        let script_path = updates_dir().join("apply_update.cmd");
        let script = build_apply_update_script();

        fs::write(&script_path, script.as_bytes())
            .map_err(|e| format!("Не удалось записать скрипт обновления: {e}"))?;

        let cmd_exe = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
        let mut cmd = Command::new(cmd_exe);
        cmd.creation_flags(CREATE_NO_WINDOW)
            .arg("/C")
            .arg(&script_path)
            .env("RIKA_UPD_PID", pid.to_string())
            .env("RIKA_UPD_CUR", &current_exe)
            .env("RIKA_UPD_BAK", &bak_exe)
            .env("RIKA_UPD_NEW", &staged_exe)
            .env("RIKA_UPD_STAGED", &staged_dir);
        if let Some(dll) = staged_dll {
            cmd.env("RIKA_UPD_DLL_SRC", dll)
                .env("RIKA_UPD_DLL_DST", &dst_dll);
        } else {
            cmd.env_remove("RIKA_UPD_DLL_SRC")
                .env_remove("RIKA_UPD_DLL_DST");
        }
        cmd.spawn()
            .map_err(|e| format!("Не удалось запустить скрипт обновления: {e}"))?;

        Ok(true)
    }
}

/// Pure-ASCII batch script so `cmd.exe` never corrupts Cyrillic/Unicode paths
/// regardless of OEM codepage (CP866/CP1251/etc.) and never breaks re-opening
/// the batch file when `%LOCALAPPDATA%` itself contains Cyrillic characters.
/// All paths arrive as native UTF-16 Windows environment variables (`RIKA_UPD_*`).
fn build_apply_update_script() -> &'static str {
    concat!(
        "@echo off\r\n",
        "setlocal EnableExtensions\r\n",
        "set /a TRIES=0\r\n",
        ":waitloop\r\n",
        "\"%SystemRoot%\\System32\\tasklist.exe\" /FI \"PID eq %RIKA_UPD_PID%\" /FO CSV /NH 2>nul | \"%SystemRoot%\\System32\\findstr.exe\" /C:\"\\\"%RIKA_UPD_PID%\\\"\" >nul\r\n",
        "if errorlevel 1 goto apply\r\n",
        "set /a TRIES+=1\r\n",
        "if %TRIES% GEQ 30 goto apply\r\n",
        "\"%SystemRoot%\\System32\\ping.exe\" -n 2 127.0.0.1 >nul\r\n",
        "goto waitloop\r\n",
        ":apply\r\n",
        "set /a SWAP_TRIES=0\r\n",
        ":swaploop\r\n",
        "if exist \"%RIKA_UPD_BAK%\" del /F /Q \"%RIKA_UPD_BAK%\" >nul 2>&1\r\n",
        "move /Y \"%RIKA_UPD_CUR%\" \"%RIKA_UPD_BAK%\" >nul 2>&1\r\n",
        "copy /Y \"%RIKA_UPD_NEW%\" \"%RIKA_UPD_CUR%\" >nul 2>&1\r\n",
        "if not errorlevel 1 goto swapped\r\n",
        "if exist \"%RIKA_UPD_BAK%\" if not exist \"%RIKA_UPD_CUR%\" move /Y \"%RIKA_UPD_BAK%\" \"%RIKA_UPD_CUR%\" >nul 2>&1\r\n",
        "set /a SWAP_TRIES+=1\r\n",
        "if %SWAP_TRIES% GEQ 10 exit /b 1\r\n",
        "\"%SystemRoot%\\System32\\ping.exe\" -n 2 127.0.0.1 >nul\r\n",
        "goto swaploop\r\n",
        ":swapped\r\n",
        "if defined RIKA_UPD_DLL_SRC copy /Y \"%RIKA_UPD_DLL_SRC%\" \"%RIKA_UPD_DLL_DST%\" >nul 2>&1\r\n",
        "if not defined RIKA_UPD_NO_LAUNCH if exist \"%SystemRoot%\\System32\\ie4uinit.exe\" \"%SystemRoot%\\System32\\ie4uinit.exe\" -show >nul 2>&1\r\n",
        "if not defined RIKA_UPD_NO_LAUNCH start \"\" \"%RIKA_UPD_CUR%\"\r\n",
        "if not defined RIKA_UPD_NO_LAUNCH \"%SystemRoot%\\System32\\ping.exe\" -n 3 127.0.0.1 >nul\r\n",
        "if exist \"%RIKA_UPD_BAK%\" del /F /Q \"%RIKA_UPD_BAK%\" >nul 2>&1\r\n",
        "rmdir /S /Q \"%RIKA_UPD_STAGED%\" >nul 2>&1\r\n",
        "(goto) 2>nul & del /F /Q \"%~f0\" >nul 2>&1\r\n",
    )
}

fn find_file_in_staged(staged_dir: &Path, target_name: &str) -> Option<PathBuf> {
    let direct = staged_dir.join(target_name);
    if direct.is_file() {
        return Some(direct);
    }
    // Search up to 2 levels deep (in case ZIP has a top-level folder like `Rika-0.2.0/rika.exe`)
    for entry in walkdir::WalkDir::new(staged_dir)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        {
            return Some(entry.into_path());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison_and_prerelease_rules() {
        assert_eq!(compare_semver("0.2.0", "0.1.0"), Some(Ordering::Greater));
        assert_eq!(compare_semver("v1.0.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_semver("v0.10.0", "v0.2.9"), Some(Ordering::Greater));
        assert_eq!(
            compare_semver("1.0.0-beta.1", "1.0.0"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_semver("1.0.0-beta.10", "1.0.0-beta.2"),
            Some(Ordering::Greater)
        );

        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        // Prerelease ignored for stable builds
        assert!(!is_newer_version("0.1.0", "v0.2.0-beta.1"));
        // Prerelease accepted when current is prerelease
        assert!(is_newer_version("0.2.0-alpha.1", "v0.2.0-beta.1"));
        assert!(is_newer_version("0.2.0-beta.1", "v0.2.0"));
    }

    #[test]
    fn test_update_host_allowlist() {
        assert!(
            validate_update_url("https://api.github.com/repos/GXUser7/Rika/releases/latest")
                .is_ok()
        );
        assert!(
            validate_update_url("https://github.com/GXUser7/Rika/releases/download/v0.2.0/rika.zip")
                .is_ok()
        );
        assert!(
            validate_update_url("https://objects.githubusercontent.com/github-production-release-asset/123")
                .is_ok()
        );
        assert!(
            validate_update_url("https://release-assets.githubusercontent.com/a/b")
                .is_ok()
        );

        // Security rejections
        assert!(validate_update_url("http://github.com/GXUser7/Rika").is_err());
        assert!(validate_update_url("https://evil.com/rika.exe").is_err());
        assert!(validate_update_url("https://github.com.evil.com/rika.exe").is_err());
        assert!(validate_update_url("https://github.com@evil.com/rika.exe").is_err());
        assert!(validate_update_url("https://github.com:8443/rika.exe").is_err());
        assert!(validate_update_url("https://github.com/bad url").is_err());
    }

    #[test]
    fn test_select_release_asset_priority_and_sha256_parsing() {
        let mk = |name: &str| ReleaseAsset {
            name: name.to_string(),
            download_url: format!("https://github.com/GXUser7/Rika/releases/download/v0.2.0/{name}"),
            size: 1024,
        };

        let assets = vec![
            mk("rika-linux-x64.tar.gz"),
            mk("rika-0.2.0-x64.exe"),
            mk("rika-0.2.0-windows-x64.zip"),
            mk("Rika-0.2.0-Setup.exe"),
            mk("SHA256SUMS.txt"),
        ];
        let (chosen, sha) = select_release_asset(&assets).unwrap();
        assert_eq!(chosen.name, "Rika-0.2.0-Setup.exe");
        assert_eq!(sha.unwrap().name, "SHA256SUMS.txt");

        let portable_assets = vec![
            mk("rika-arm64.zip"),
            mk("rika-0.2.0-x64.exe"),
            mk("rika-0.2.0-portable.zip"),
            mk("rika-0.2.0-portable.zip.sha256"),
        ];
        let (chosen2, sha2) = select_release_asset(&portable_assets).unwrap();
        assert_eq!(chosen2.name, "rika-0.2.0-portable.zip");
        assert_eq!(sha2.unwrap().name, "rika-0.2.0-portable.zip.sha256");

        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  other.zip\n\
                    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *Rika-0.2.0-Setup.exe\n";
        assert_eq!(
            parse_sha256_for_asset(sums, "Rika-0.2.0-Setup.exe").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        let single = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\n";
        assert_eq!(
            parse_sha256_for_asset(single, "rika.zip").as_deref(),
            Some("cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc")
        );
    }

    #[test]
    fn test_apply_update_script_handles_cyrillic_and_special_paths() {
        let base = std::env::temp_dir().join(format!(
            "rika_upd_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let app_dir = base.join("Новая папка & тест (100%)");
        let staged_dir = base.join("обновления").join("staged");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&staged_dir).unwrap();

        let cur_exe = app_dir.join("rika.exe");
        let bak_exe = app_dir.join("rika.exe.bak");
        let staged_exe = staged_dir.join("rika.exe");
        let script_path = base.join("обновления").join("apply_update.cmd");

        fs::write(&cur_exe, b"old-rika-1.1.0").unwrap();
        fs::write(&staged_exe, b"new-rika-1.2.1").unwrap();
        let script = build_apply_update_script();
        assert!(script.is_ascii(), "apply_update.cmd must be pure ASCII");
        fs::write(&script_path, script.as_bytes()).unwrap();

        let cmd_exe = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
        let status = Command::new(cmd_exe)
            .creation_flags(CREATE_NO_WINDOW)
            .arg("/C")
            .arg(&script_path)
            .env("RIKA_UPD_PID", "99999999")
            .env("RIKA_UPD_CUR", &cur_exe)
            .env("RIKA_UPD_BAK", &bak_exe)
            .env("RIKA_UPD_NEW", &staged_exe)
            .env("RIKA_UPD_STAGED", &staged_dir)
            .env("RIKA_UPD_NO_LAUNCH", "1")
            .status()
            .expect("spawn cmd.exe for apply_update.cmd");

        assert!(status.success(), "apply_update.cmd exited with {status:?}");
        assert_eq!(fs::read(&cur_exe).unwrap(), b"new-rika-1.2.1");
        assert!(!bak_exe.exists(), "backup file should be deleted");
        assert!(!staged_dir.exists(), "staged dir should be removed");
        assert!(!script_path.exists(), "apply_update.cmd should self-delete");

        let _ = fs::remove_dir_all(&base);
    }
}
