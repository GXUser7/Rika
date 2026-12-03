use crate::config::config_dir;
use crate::fs_ops::{classify_kind, unique_target_path};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB,
    CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const DPAPI_ENTROPY: &[u8] = b"Rika.GDrive.Credentials.v1";
const MAX_LIST_ITEMS: usize = 2000;
const RESUMABLE_CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB (multiple of 256 KiB)

/// Internal credential store — persisted ONLY in DPAPI-encrypted `%APPDATA%\Rika\gdrive.dpapi`.
/// Never serialized into `config.json`, never exported, never sent to WebView JS.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GDriveAuthConfig {
    pub connected: bool,
    pub email: String,
    pub client_id: String,
    pub client_secret: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub used_bytes: u64,
    pub limit_bytes: u64,
}

/// Sanitized public status safe to send over IPC to the WebView frontend.
#[derive(Debug, Clone, Serialize, Default)]
pub struct GDrivePublicStatus {
    pub connected: bool,
    pub email: String,
    pub used_bytes: u64,
    pub limit_bytes: u64,
    pub has_client_id: bool,
}

impl GDriveAuthConfig {
    pub fn to_public_status(&self) -> GDrivePublicStatus {
        GDrivePublicStatus {
            connected: self.connected && !self.access_token.is_empty(),
            email: self.email.clone(),
            used_bytes: self.used_bytes,
            limit_bytes: self.limit_bytes,
            has_client_id: !self.client_id.trim().is_empty(),
        }
    }

    pub fn has_any_secret(&self) -> bool {
        self.connected
            || !self.access_token.is_empty()
            || !self.refresh_token.is_empty()
            || !self.client_id.is_empty()
            || !self.client_secret.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GDriveEntry {
    pub id: String,
    pub name: String,
    pub path: String, // "__GDRIVE__/<id>"
    pub is_dir: bool,
    pub ext: String,
    pub kind: String,
    pub size: u64,
    pub modified_ms: i64,
    pub modified_str: String,
    pub created_ms: i64,
    pub created_str: String,
    pub attributes_str: String,
    pub is_hidden: bool,
    pub readonly: bool,
    pub mime_type: String,
    pub web_view_link: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GDriveListing {
    pub folder_id: String,
    pub entries: Vec<GDriveEntry>,
    pub used_bytes: u64,
    pub limit_bytes: u64,
    pub email: String,
}

fn credentials_path() -> PathBuf {
    config_dir().join("gdrive.dpapi")
}

fn dpapi_encrypt(plain: &[u8]) -> Result<Vec<u8>, String> {
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).map_err(|_| "Данные слишком велики".to_string())?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            &entropy_blob,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return Err("Не удалось зашифровать учётные данные через Windows DPAPI".into());
    }
    let encrypted =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec() };
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Ok(encrypted)
}

fn dpapi_decrypt(cipher: &[u8]) -> Result<Vec<u8>, String> {
    if cipher.is_empty() {
        return Err("Пустой файл учётных данных".into());
    }
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(cipher.len()).map_err(|_| "Файл слишком велик".to_string())?,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            &entropy_blob,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return Err("Не удалось расшифровать учётные данные через Windows DPAPI".into());
    }
    let decrypted =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec() };
    unsafe {
        // Best-effort zero plaintext in Win32 buffer before freeing
        std::ptr::write_bytes(out_blob.pbData, 0, out_blob.cbData as usize);
        LocalFree(out_blob.pbData as _);
    }
    Ok(decrypted)
}

pub fn save_credentials(auth: &GDriveAuthConfig) -> Result<(), String> {
    let path = credentials_path();
    if !auth.has_any_secret() {
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json_bytes = serde_json::to_vec(auth).map_err(|e| e.to_string())?;
    let cipher = dpapi_encrypt(&json_bytes)?;
    let tmp = path.with_extension("dpapi.tmp");
    {
        let mut f = File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(&cipher).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        let _ = f.sync_all();
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Не удалось сохранить зашифрованный токен: {e}")
        })?;
    }
    Ok(())
}

pub fn load_credentials() -> GDriveAuthConfig {
    let path = credentials_path();
    let Ok(cipher) = fs::read(&path) else {
        return GDriveAuthConfig::default();
    };
    let Ok(plain) = dpapi_decrypt(&cipher) else {
        return GDriveAuthConfig::default();
    };
    serde_json::from_slice(&plain).unwrap_or_default()
}

pub fn clear_credentials() -> Result<(), String> {
    let path = credentials_path();
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Migrates legacy plaintext `gdrive_auth` JSON from old `config.json` into DPAPI store
/// if DPAPI store does not already hold credentials.
pub fn migrate_legacy_credentials(legacy_val: Value) -> GDriveAuthConfig {
    let existing = load_credentials();
    if existing.has_any_secret() {
        return existing;
    }
    if let Ok(legacy) = serde_json::from_value::<GDriveAuthConfig>(legacy_val)
        && legacy.has_any_secret()
    {
        let _ = save_credentials(&legacy);
        return legacy;
    }
    existing
}

fn fill_random_bytes(buf: &mut [u8]) -> Result<(), String> {
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("BCryptGenRandom failed (status 0x{status:08x})"));
    }
    Ok(())
}

fn base64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
        i += 3;
    }
    out
}

fn generate_random_token(byte_len: usize) -> Result<String, String> {
    let mut bytes = vec![0u8; byte_len];
    fill_random_bytes(&mut bytes)?;
    Ok(base64url_encode(&bytes))
}

fn pkce_challenge_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url_encode(&digest)
}

pub fn validate_file_id(id: &str) -> Result<&str, String> {
    let trimmed = id.trim();
    if trimmed == "root" {
        return Ok("root");
    }
    if trimmed.is_empty()
        || trimmed.len() > 256
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Некорректный идентификатор файла Google Drive".into());
    }
    Ok(trimmed)
}

/// Sanitizes an arbitrary Google Drive filename into a single safe Windows basename.
pub fn sanitize_filename(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if (ch as u32) < 0x20 || ch == '\x7f' {
            continue;
        }
        match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => cleaned.push('_'),
            _ => cleaned.push(ch),
        }
    }
    // Neutralize any `..` sequences
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let mut safe = if trimmed.is_empty() || trimmed.chars().all(|c| c == '.' || c == '_') {
        "file".to_string()
    } else {
        trimmed.to_string()
    };

    // Guard against Windows reserved device names (CON, PRN, AUX, NUL, COM1..9, LPT1..9)
    let stem = safe
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let is_reserved = matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        safe = format!("_{safe}");
    }
    safe
}

fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .user_agent(concat!("Rika/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn build_upload_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(120))
        .timeout_write(Duration::from_secs(120))
        .user_agent(concat!("Rika/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// Parses Google Drive resumable upload `Range` header (e.g. `bytes=0-4194303`)
/// and returns the next byte offset to send (`last_received + 1`).
fn parse_resumable_range_next_offset(range_header: &str) -> Option<u64> {
    let trimmed = range_header.trim();
    let (unit, range) = trimmed.split_once('=')?;
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (_, end_str) = range.split_once('-')?;
    let end = end_str.trim().parse::<u64>().ok()?;
    end.checked_add(1)
}

fn parse_upload_completed_id(resp: ureq::Response, name: &str) -> Result<String, String> {
    let body = resp
        .into_string()
        .map_err(|e| format!("Ошибка чтения ответа Google Drive при загрузке «{name}»: {e}"))?;
    if body.trim().is_empty() {
        return Ok(String::new());
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("Некорректный JSON-ответ Google Drive при загрузке «{name}»: {e}"))?;
    Ok(v["id"].as_str().unwrap_or("").to_string())
}

fn call_with_retry<F>(mut f: F) -> Result<ureq::Response, ureq::Error>
where
    F: FnMut() -> Result<ureq::Response, ureq::Error>,
{
    let delays_ms = [500u64, 1500, 3500];
    let mut attempt = 0usize;
    loop {
        match f() {
            Ok(resp) => return Ok(resp),
            Err(ureq::Error::Status(code, resp))
                if (code == 429 || code == 503) && attempt < delays_ms.len() =>
            {
                let _ = resp;
                thread::sleep(Duration::from_millis(delays_ms[attempt]));
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_rfc3339_ms(raw: &str) -> (i64, String) {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        let local: DateTime<Local> = dt.into();
        (
            local.timestamp_millis(),
            local.format("%d.%m.%Y %H:%M").to_string(),
        )
    } else {
        (0, String::new())
    }
}

fn url_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn format_ureq_err(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            if let Ok(v) = serde_json::from_str::<Value>(&body)
                && let Some(msg) = v["error"]["message"]
                    .as_str()
                    .or_else(|| v["error_description"].as_str())
            {
                return format!("Google Drive ({code}): {msg}");
            }
            format!("Ошибка Google Drive (HTTP {code})")
        }
        ureq::Error::Transport(t) => format!("Сетевая ошибка Google Drive: {t}"),
    }
}

pub fn ensure_valid_token(auth: &mut GDriveAuthConfig) -> Result<String, String> {
    if !auth.connected || auth.access_token.is_empty() {
        return Err("Google Диск не подключён".into());
    }
    if auth.expires_at > 0
        && now_unix() >= auth.expires_at - 60
        && !auth.refresh_token.is_empty()
        && !auth.client_id.is_empty()
    {
        let agent = build_agent();
        let mut form: Vec<(&str, &str)> = vec![
            ("client_id", auth.client_id.as_str()),
            ("refresh_token", auth.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ];
        if !auth.client_secret.is_empty() {
            form.push(("client_secret", auth.client_secret.as_str()));
        }
        let resp = call_with_retry(|| {
            agent
                .post("https://oauth2.googleapis.com/token")
                .send_form(&form)
        })
        .map_err(format_ureq_err)?;
        let v: Value = resp
            .into_json()
            .map_err(|e| format!("Ошибка обновления токена: {e}"))?;
        let tok = v["access_token"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "Google не вернул новый access_token при обновлении сессии".to_string()
            })?;
        auth.access_token = tok.to_string();
        let exp_in = v["expires_in"].as_i64().unwrap_or(3500);
        auth.expires_at = now_unix() + exp_in;
    }
    Ok(auth.access_token.clone())
}

pub fn fetch_about(auth: &mut GDriveAuthConfig) -> Result<(), String> {
    let token = ensure_valid_token(auth)?;
    let agent = build_agent();
    let resp = call_with_retry(|| {
        agent
            .get("https://www.googleapis.com/drive/v3/about?fields=user(emailAddress,displayName),storageQuota(usage,limit)")
            .set("Authorization", &format!("Bearer {token}"))
            .call()
    })
    .map_err(format_ureq_err)?;
    let v: Value = resp
        .into_json()
        .map_err(|e| format!("Некорректный ответ Google Drive: {e}"))?;

    auth.email = v["user"]["emailAddress"]
        .as_str()
        .or_else(|| v["user"]["displayName"].as_str())
        .unwrap_or("Google Диск")
        .to_string();
    auth.used_bytes = v["storageQuota"]["usage"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    auth.limit_bytes = v["storageQuota"]["limit"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(15 * 1024 * 1024 * 1024);
    Ok(())
}

pub fn connect_with_access_token(token: &str) -> Result<GDriveAuthConfig, String> {
    let clean = token.trim().trim_start_matches("Bearer ").trim();
    if clean.is_empty() {
        return Err("Введите Access Token".into());
    }
    let mut auth = GDriveAuthConfig {
        connected: true,
        access_token: clean.to_string(),
        expires_at: 0,
        ..Default::default()
    };
    fetch_about(&mut auth)?;
    Ok(auth)
}

fn read_http_request_head(stream: &mut std::net::TcpStream) -> String {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let max_bytes = 16 * 1024;
    while buf.len() < max_bytes {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub fn connect_with_oauth(client_id: &str, client_secret: &str) -> Result<GDriveAuthConfig, String> {
    let cid = client_id.trim();
    let csec = client_secret.trim();
    if cid.is_empty() {
        return Err("Укажите Google OAuth Client ID".into());
    }

    let state_nonce = generate_random_token(32)?;
    let code_verifier = generate_random_token(32)?;
    let code_challenge = pkce_challenge_s256(&code_verifier);

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Не удалось открыть локальный порт для OAuth: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/");

    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&state={}&code_challenge={}&code_challenge_method=S256",
        url_encode(cid),
        url_encode(&redirect_uri),
        url_encode("https://www.googleapis.com/auth/drive"),
        url_encode(&state_nonce),
        url_encode(&code_challenge)
    );

    crate::win_shell::open_url(&auth_url)?;

    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Ошибка сокета OAuth: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut code = String::new();

    loop {
        if Instant::now() >= deadline {
            return Err("Время ожидания входа в Google истекло (3 мин)".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let req_str = read_http_request_head(&mut stream);
                let first_line = req_str.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("");
                let (req_path, req_query) = match target.split_once('?') {
                    Some((p, q)) => (p, Some(q)),
                    None => (target, None),
                };

                if req_path != "/" {
                    let body = "Not Found";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.flush();
                    continue;
                }

                let mut returned_state = String::new();
                let mut returned_error = String::new();
                if let Some(q) = req_query {
                    for kv in q.split('&') {
                        if let Some(val) = kv.strip_prefix("code=") {
                            code = percent_encoding::percent_decode_str(val)
                                .decode_utf8_lossy()
                                .into_owned();
                        } else if let Some(val) = kv.strip_prefix("state=") {
                            returned_state = percent_encoding::percent_decode_str(val)
                                .decode_utf8_lossy()
                                .into_owned();
                        } else if let Some(err) = kv.strip_prefix("error=") {
                            returned_error = percent_encoding::percent_decode_str(err)
                                .decode_utf8_lossy()
                                .into_owned();
                        }
                    }
                }

                if !returned_error.is_empty() {
                    let body = "<html><meta charset='utf-8'><body style='font-family:sans-serif;background:#141418;color:#fff;padding:40px'><h2>Вход отменён</h2><p>Можно закрыть эту вкладку.</p></body></html>";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.flush();
                    return Err(format!("Авторизация Google отклонена: {returned_error}"));
                }

                if returned_state != state_nonce {
                    let body = "Invalid OAuth state";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.flush();
                    return Err("Ошибка безопасности OAuth: несовпадение параметра state".into());
                }

                if !code.is_empty() {
                    let body = "<html><meta charset='utf-8'><body style='font-family:sans-serif;background:#141418;color:#e4e4e7;display:grid;place-items:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#a855f7'>Google Диск подключён к Rika!</h2><p>Вы можете закрыть эту вкладку браузера и вернуться в Rika.</p></div></body></html>";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.flush();
                    break;
                }
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(format!("Ошибка приёма OAuth-ответа: {e}"));
            }
        }
    }

    if code.is_empty() {
        return Err("Не получен код авторизации Google".into());
    }

    let mut form: Vec<(&str, &str)> = vec![
        ("code", code.as_str()),
        ("client_id", cid),
        ("redirect_uri", redirect_uri.as_str()),
        ("grant_type", "authorization_code"),
        ("code_verifier", code_verifier.as_str()),
    ];
    if !csec.is_empty() {
        form.push(("client_secret", csec));
    }

    let agent = build_agent();
    let resp = call_with_retry(|| {
        agent
            .post("https://oauth2.googleapis.com/token")
            .send_form(&form)
    })
    .map_err(format_ureq_err)?;
    let v: Value = resp
        .into_json()
        .map_err(|e| format!("Ошибка обмена кода Google OAuth: {e}"))?;

    let access_token = v["access_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Google не вернул access_token")?
        .to_string();
    let refresh_token = v["refresh_token"].as_str().unwrap_or("").to_string();
    let expires_in = v["expires_in"].as_i64().unwrap_or(3500);

    let mut auth = GDriveAuthConfig {
        connected: true,
        email: String::new(),
        client_id: cid.to_string(),
        client_secret: csec.to_string(),
        access_token,
        refresh_token,
        expires_at: now_unix() + expires_in,
        used_bytes: 0,
        limit_bytes: 0,
    };
    fetch_about(&mut auth)?;
    Ok(auth)
}

pub fn list_folder(
    auth: &mut GDriveAuthConfig,
    folder_id: &str,
    search_query: Option<&str>,
) -> Result<GDriveListing, String> {
    let token = ensure_valid_token(auth)?;
    let fid = if folder_id.trim().is_empty() {
        "root"
    } else {
        validate_file_id(folder_id)?
    };

    let q_expr = if let Some(sq) = search_query
        && !sq.trim().is_empty()
    {
        let escaped = sq.trim().replace('\\', "\\\\").replace('\'', "\\'");
        format!("trashed = false and name contains '{escaped}'")
    } else {
        format!("trashed = false and '{fid}' in parents")
    };

    let agent = build_agent();
    let mut entries = Vec::new();
    let mut page_token: Option<String> = None;

    while entries.len() < MAX_LIST_ITEMS {
        let mut url = format!(
            "https://www.googleapis.com/drive/v3/files?q={}&pageSize=250&orderBy=folder,name&fields=nextPageToken,files(id,name,mimeType,size,modifiedTime,createdTime,webViewLink)",
            url_encode(&q_expr)
        );
        if let Some(ref pt) = page_token {
            url.push_str("&pageToken=");
            url.push_str(&url_encode(pt));
        }

        let resp = call_with_retry(|| {
            agent
                .get(&url)
                .set("Authorization", &format!("Bearer {token}"))
                .call()
        })
        .map_err(format_ureq_err)?;
        let v: Value = resp
            .into_json()
            .map_err(|e| format!("Ошибка разбора списка Google Drive: {e}"))?;

        if let Some(arr) = v["files"].as_array() {
            for item in arr {
                if entries.len() >= MAX_LIST_ITEMS {
                    break;
                }
                let id = item["id"].as_str().unwrap_or("").to_string();
                let name = item["name"].as_str().unwrap_or("Без имени").to_string();
                let mime = item["mimeType"].as_str().unwrap_or("").to_string();
                let is_dir = mime == FOLDER_MIME;
                let size = item["size"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let ext = if is_dir {
                    String::new()
                } else {
                    Path::new(&name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_lowercase()
                };
                let kind = if is_dir {
                    "folder".to_string()
                } else {
                    classify_kind(&ext).to_string()
                };
                let (modified_ms, modified_str) =
                    parse_rfc3339_ms(item["modifiedTime"].as_str().unwrap_or(""));
                let (created_ms, created_str) =
                    parse_rfc3339_ms(item["createdTime"].as_str().unwrap_or(""));
                let web_view_link = item["webViewLink"].as_str().unwrap_or("").to_string();

                entries.push(GDriveEntry {
                    id: id.clone(),
                    name,
                    path: format!("__GDRIVE__/{id}"),
                    is_dir,
                    ext,
                    kind,
                    size,
                    modified_ms,
                    modified_str,
                    created_ms,
                    created_str,
                    attributes_str: "CLOUD".to_string(),
                    is_hidden: false,
                    readonly: false,
                    mime_type: mime,
                    web_view_link,
                });
            }
        }

        match v["nextPageToken"].as_str().filter(|s| !s.is_empty()) {
            Some(next) => page_token = Some(next.to_string()),
            None => break,
        }
    }

    Ok(GDriveListing {
        folder_id: fid.to_string(),
        entries,
        used_bytes: auth.used_bytes,
        limit_bytes: auth.limit_bytes,
        email: auth.email.clone(),
    })
}

pub fn create_folder(
    auth: &mut GDriveAuthConfig,
    parent_id: &str,
    name: &str,
) -> Result<String, String> {
    let token = ensure_valid_token(auth)?;
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Имя папки не может быть пустым".into());
    }
    let pid = if parent_id.trim().is_empty() {
        "root"
    } else {
        validate_file_id(parent_id)?
    };
    let body = json!({
        "name": clean,
        "mimeType": FOLDER_MIME,
        "parents": [pid]
    });
    let agent = build_agent();
    let resp = call_with_retry(|| {
        agent
            .post("https://www.googleapis.com/drive/v3/files?fields=id")
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(body.clone())
    })
    .map_err(format_ureq_err)?;
    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    Ok(v["id"].as_str().unwrap_or("").to_string())
}

fn upload_reader_to_resumable_url<R: Read + Seek>(
    upload_agent: &ureq::Agent,
    upload_url: &str,
    reader: &mut R,
    total_size: u64,
    chunk_size: usize,
    name: &str,
) -> Result<String, String> {
    // Empty file case
    if total_size == 0 {
        let resp = call_with_retry(|| {
            upload_agent
                .put(upload_url)
                .set("Content-Type", "application/octet-stream")
                .set("Content-Length", "0")
                .send_bytes(&[])
        })
        .map_err(format_ureq_err)?;
        let status = resp.status();
        if status == 200 || status == 201 {
            return parse_upload_completed_id(resp, name);
        }
        return Err(format!(
            "Неожиданный ответ Google Drive при загрузке «{name}» (HTTP {status})"
        ));
    }

    // Stream file in chunks (4 MiB in production, multiple of 256 KiB)
    let mut buf = vec![0u8; chunk_size.max(1)];
    let mut offset: u64 = 0;

    while offset < total_size {
        let max_chunk = (buf.len() as u64).min(total_size - offset) as usize;
        let mut filled = 0usize;
        while filled < max_chunk {
            let n = reader
                .read(&mut buf[filled..max_chunk])
                .map_err(|e| format!("Ошибка чтения файла «{name}»: {e}"))?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }

        let end = offset + (filled as u64) - 1;
        let content_range = format!("bytes {offset}-{end}/{total_size}");
        let chunk = &buf[..filled];

        let mut attempt = 0usize;
        let delays_ms = [500u64, 1500, 3500];
        let next_offset: u64 = loop {
            let res = upload_agent
                .put(upload_url)
                .set("Content-Type", "application/octet-stream")
                .set("Content-Range", &content_range)
                .send_bytes(chunk);
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status == 308 {
                        // In ureq 2.x, HTTP 308 Resume Incomplete is returned as Ok(resp) with an empty body.
                        let confirmed_next = resp
                            .header("Range")
                            .and_then(parse_resumable_range_next_offset)
                            .unwrap_or(end + 1);
                        if confirmed_next <= offset {
                            return Err(format!(
                                "Google Drive не подтвердил прогресс загрузки «{name}» (HTTP 308)"
                            ));
                        }
                        break confirmed_next.min(total_size);
                    }
                    if status == 200 || status == 201 {
                        return parse_upload_completed_id(resp, name);
                    }
                    return Err(format!(
                        "Неожиданный ответ Google Drive при загрузке «{name}» (HTTP {status})"
                    ));
                }
                Err(ureq::Error::Status(308, resp)) => {
                    let confirmed_next = resp
                        .header("Range")
                        .and_then(parse_resumable_range_next_offset)
                        .unwrap_or(end + 1);
                    if confirmed_next <= offset {
                        return Err(format!(
                            "Google Drive не подтвердил прогресс загрузки «{name}» (HTTP 308)"
                        ));
                    }
                    break confirmed_next.min(total_size);
                }
                Err(ureq::Error::Status(code, _))
                    if matches!(code, 429 | 500 | 502 | 503 | 504) && attempt < delays_ms.len() =>
                {
                    thread::sleep(Duration::from_millis(delays_ms[attempt]));
                    attempt += 1;
                }
                Err(e) => return Err(format_ureq_err(e)),
            }
        };

        let expected_next = offset + (filled as u64);
        if next_offset != expected_next {
            reader
                .seek(SeekFrom::Start(next_offset))
                .map_err(|e| format!("Ошибка позиционирования в файле «{name}»: {e}"))?;
        }
        offset = next_offset;
    }

    Err("Неожиданное завершение загрузки файла на Google Drive".into())
}

/// Streams a local file to Google Drive via Resumable Upload (`uploadType=resumable`),
/// avoiding 2x RAM buffering and lifting the 5 MB multipart limit.
fn upload_single_file(
    auth: &mut GDriveAuthConfig,
    file_path: &Path,
    parent_id: &str,
) -> Result<String, String> {
    let token = ensure_valid_token(auth)?;
    let pid = if parent_id.trim().is_empty() {
        "root"
    } else {
        validate_file_id(parent_id)?
    };
    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let mut file = File::open(file_path)
        .map_err(|e| format!("Не удалось открыть файл «{name}»: {e}"))?;
    let total_size = file
        .metadata()
        .map_err(|e| format!("Не удалось прочитать размер «{name}»: {e}"))?
        .len();

    let agent = build_agent();
    let meta_body = json!({
        "name": name,
        "parents": [pid]
    });

    // Step 1: Initiate resumable upload session
    let init_resp = call_with_retry(|| {
        agent
            .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id")
            .set("Authorization", &format!("Bearer {token}"))
            .set("X-Upload-Content-Type", "application/octet-stream")
            .set("X-Upload-Content-Length", &total_size.to_string())
            .send_json(meta_body.clone())
    })
    .map_err(format_ureq_err)?;

    let upload_url = init_resp
        .header("Location")
        .ok_or_else(|| "Google Drive не вернул URL загрузки (Location)".to_string())?
        .to_string();

    // Step 2: Stream file in 4 MiB chunks with HTTP 308 Resume Incomplete handling
    let upload_agent = build_upload_agent();
    upload_reader_to_resumable_url(
        &upload_agent,
        &upload_url,
        &mut file,
        total_size,
        RESUMABLE_CHUNK_SIZE,
        &name,
    )
}

fn upload_dir_recursive(
    auth: &mut GDriveAuthConfig,
    dir_path: &Path,
    parent_id: &str,
    count: &mut usize,
) -> Result<(), String> {
    let dir_name = dir_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Папка".into());
    let cloud_dir_id = create_folder(auth, parent_id, &dir_name)?;
    *count += 1;

    for entry in fs::read_dir(dir_path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // Skip symlinks & NTFS junctions to prevent infinite loops
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            upload_dir_recursive(auth, &p, &cloud_dir_id, count)?;
        } else if ft.is_file() {
            upload_single_file(auth, &p, &cloud_dir_id)?;
            *count += 1;
        }
    }
    Ok(())
}

pub fn upload_items(
    auth: &mut GDriveAuthConfig,
    local_paths: &[String],
    parent_id: &str,
) -> Result<usize, String> {
    let _ = ensure_valid_token(auth)?;
    let pid = if parent_id.trim().is_empty() {
        "root"
    } else {
        validate_file_id(parent_id)?
    };
    let mut uploaded = 0usize;
    for raw in local_paths {
        let p = Path::new(raw);
        let Ok(meta) = fs::symlink_metadata(p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            upload_dir_recursive(auth, p, pid, &mut uploaded)?;
        } else if meta.is_file() {
            upload_single_file(auth, p, pid)?;
            uploaded += 1;
        }
    }
    let _ = fetch_about(auth);
    Ok(uploaded)
}

pub fn download_file(
    auth: &mut GDriveAuthConfig,
    file_id: &str,
    file_name: &str,
    mime_type: &str,
    dest_dir: Option<&str>,
) -> Result<Option<String>, String> {
    let fid = validate_file_id(file_id)?;
    let token = ensure_valid_token(auth)?;
    let safe_base = sanitize_filename(file_name);
    let fid_enc = url_encode(fid);

    let (url, suggested_name) = match mime_type {
        FOLDER_MIME => {
            return Err("Скачивание целой папки Google Drive напрямую не поддерживается".into());
        }
        "application/vnd.google-apps.shortcut" => {
            return Err("Нельзя скачать ярлык Google Drive напрямую".into());
        }
        "application/vnd.google-apps.form" => {
            return Err("Google Формы нельзя скачать как файл — откройте в браузере".into());
        }
        "application/vnd.google-apps.document" => (
            format!(
                "https://www.googleapis.com/drive/v3/files/{fid_enc}/export?mimeType=application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            ),
            format!("{safe_base}.docx"),
        ),
        "application/vnd.google-apps.spreadsheet" => (
            format!(
                "https://www.googleapis.com/drive/v3/files/{fid_enc}/export?mimeType=application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            ),
            format!("{safe_base}.xlsx"),
        ),
        "application/vnd.google-apps.presentation" => (
            format!(
                "https://www.googleapis.com/drive/v3/files/{fid_enc}/export?mimeType=application/vnd.openxmlformats-officedocument.presentationml.presentation"
            ),
            format!("{safe_base}.pptx"),
        ),
        "application/vnd.google-apps.drawing" => (
            format!("https://www.googleapis.com/drive/v3/files/{fid_enc}/export?mimeType=image/png"),
            format!("{safe_base}.png"),
        ),
        _ => (
            format!("https://www.googleapis.com/drive/v3/files/{fid_enc}?alt=media"),
            safe_base,
        ),
    };

    let target_path: PathBuf = if let Some(dir) = dest_dir
        && !dir.trim().is_empty()
    {
        let dir_path = Path::new(dir);
        if !dir_path.is_dir() {
            return Err("Целевая папка для скачивания не найдена".into());
        }
        unique_target_path(dir_path, &suggested_name)
    } else {
        let picked = rfd::FileDialog::new()
            .set_title("Скачать с Google Диска")
            .set_file_name(&suggested_name)
            .save_file();
        let Some(p) = picked else {
            return Ok(None);
        };
        p
    };

    let agent = build_agent();
    let resp = call_with_retry(|| {
        agent
            .get(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .call()
    })
    .map_err(format_ureq_err)?;

    let part_path = PathBuf::from(format!("{}.part", target_path.display()));
    let copy_res = (|| -> Result<(), String> {
        let mut reader = resp.into_reader();
        let mut out = File::create(&part_path)
            .map_err(|e| format!("Не удалось создать файл для скачивания: {e}"))?;
        io::copy(&mut reader, &mut out)
            .map_err(|e| format!("Ошибка скачивания файла: {e}"))?;
        out.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = copy_res {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&part_path, &target_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("Не удалось завершить сохранение файла: {e}"));
    }

    Ok(Some(target_path.to_string_lossy().into_owned()))
}

pub fn rename_item(
    auth: &mut GDriveAuthConfig,
    file_id: &str,
    new_name: &str,
) -> Result<(), String> {
    let fid = validate_file_id(file_id)?;
    let token = ensure_valid_token(auth)?;
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("Имя не может быть пустым".into());
    }
    let agent = build_agent();
    let url = format!(
        "https://www.googleapis.com/drive/v3/files/{}",
        url_encode(fid)
    );
    call_with_retry(|| {
        agent
            .patch(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(json!({ "name": clean }))
    })
    .map_err(format_ureq_err)?;
    Ok(())
}

pub fn move_file(
    auth: &mut GDriveAuthConfig,
    file_id: &str,
    target_folder_id: &str,
) -> Result<(), String> {
    let fid = validate_file_id(file_id)?;
    let dst = if target_folder_id.trim().is_empty() {
        "root"
    } else {
        validate_file_id(target_folder_id)?
    };
    if fid == dst {
        return Err("Нельзя переместить папку внутрь самой себя".into());
    }
    let token = ensure_valid_token(auth)?;
    let agent = build_agent();
    let fid_enc = url_encode(fid);

    // Fetch current parents
    let meta_url = format!(
        "https://www.googleapis.com/drive/v3/files/{fid_enc}?fields=parents"
    );
    let meta_resp = call_with_retry(|| {
        agent
            .get(&meta_url)
            .set("Authorization", &format!("Bearer {token}"))
            .call()
    })
    .map_err(format_ureq_err)?;
    let meta_json: Value = meta_resp
        .into_json()
        .map_err(|e| format!("Не удалось получить родительские папки: {e}"))?;

    let prev_parents: Vec<String> = meta_json["parents"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if prev_parents.iter().any(|p| p == dst) && prev_parents.len() == 1 {
        return Ok(()); // Already in target folder
    }

    let mut patch_url = format!(
        "https://www.googleapis.com/drive/v3/files/{fid_enc}?addParents={}&fields=id,parents",
        url_encode(dst)
    );
    if !prev_parents.is_empty() {
        let joined = prev_parents.join(",");
        patch_url.push_str("&removeParents=");
        patch_url.push_str(&url_encode(&joined));
    }

    call_with_retry(|| {
        agent
            .patch(&patch_url)
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(json!({}))
    })
    .map_err(format_ureq_err)?;
    Ok(())
}

pub fn delete_items(auth: &mut GDriveAuthConfig, file_ids: &[String]) -> Result<usize, String> {
    let token = ensure_valid_token(auth)?;
    let agent = build_agent();
    let mut count = 0usize;
    for raw_fid in file_ids {
        let fid = validate_file_id(raw_fid)?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}",
            url_encode(fid)
        );
        call_with_retry(|| {
            agent
                .patch(&url)
                .set("Authorization", &format!("Bearer {token}"))
                .send_json(json!({ "trashed": true }))
        })
        .map_err(format_ureq_err)?;
        count += 1;
    }
    let _ = fetch_about(auth);
    Ok(count)
}

pub fn pick_files_to_upload() -> Vec<String> {
    rfd::FileDialog::new()
        .set_title("Выберите файлы для загрузки на Google Диск")
        .pick_files()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gdrive_filename_sanitization() {
        assert_eq!(sanitize_filename("../evil.txt"), "__evil.txt");
        assert_eq!(sanitize_filename(r"Q1/Q2\Report:2026?.pdf"), "Q1_Q2_Report_2026_.pdf");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("com1.log"), "_com1.log");
        assert_eq!(sanitize_filename("   ...   "), "file");
        assert_eq!(sanitize_filename("file\x00name\r\n.txt"), "filename.txt");
    }

    #[test]
    fn test_gdrive_file_id_validation() {
        assert!(validate_file_id("root").is_ok());
        assert!(validate_file_id("1AbCdEf_09-xyz").is_ok());
        assert!(validate_file_id("").is_err());
        assert!(validate_file_id("abc' or '1'='1").is_err());
        assert!(validate_file_id("../other").is_err());
        assert!(validate_file_id("id?fields=all").is_err());
    }

    #[test]
    fn test_dpapi_roundtrip_and_pkce() {
        let secret = b"{\"access_token\":\"ya29.test_token\"}";
        let enc = dpapi_encrypt(secret).unwrap();
        assert_ne!(enc.as_slice(), secret.as_slice());
        let dec = dpapi_decrypt(&enc).unwrap();
        assert_eq!(dec.as_slice(), secret.as_slice());

        // RFC 7636 Appendix B test vector for S256
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge_s256(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn test_parse_resumable_range_next_offset() {
        assert_eq!(
            parse_resumable_range_next_offset("bytes=0-4194303"),
            Some(4_194_304)
        );
        assert_eq!(parse_resumable_range_next_offset("BYTES=0-0"), Some(1));
        assert_eq!(parse_resumable_range_next_offset("bytes=0-99"), Some(100));
        assert_eq!(parse_resumable_range_next_offset("items=0-99"), None);
        assert_eq!(parse_resumable_range_next_offset(""), None);
    }

    #[test]
    fn test_resumable_upload_handles_http_308_and_partial_range() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let mut received = vec![0u8; 10];
            let mut steps = 0usize;

            for (expected_range, resp_status, resp_headers, resp_body, accept_len) in [
                (
                    "bytes 0-3/10",
                    "308 Resume Incomplete",
                    "Range: bytes=0-3\r\n",
                    "",
                    4usize,
                ),
                (
                    "bytes 4-7/10",
                    "308 Resume Incomplete",
                    "Range: bytes=0-5\r\n",
                    "",
                    2usize,
                ),
                (
                    "bytes 6-9/10",
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    "{\"id\":\"file_308_ok\"}",
                    4usize,
                ),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut tmp = [0u8; 1024];
                let header_end = loop {
                    let n = stream.read(&mut tmp).unwrap();
                    assert!(n > 0, "unexpected EOF reading headers");
                    raw.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };

                let head_str = String::from_utf8_lossy(&raw[..header_end]).into_owned();
                let mut content_len = 0usize;
                let mut content_range = String::new();
                for line in head_str.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("Content-Length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        } else if k.trim().eq_ignore_ascii_case("Content-Range") {
                            content_range = v.trim().to_string();
                        }
                    }
                }
                assert_eq!(content_range, expected_range);

                let mut body = raw[header_end..].to_vec();
                while body.len() < content_len {
                    let n = stream.read(&mut tmp).unwrap();
                    assert!(n > 0, "unexpected EOF reading body");
                    body.extend_from_slice(&tmp[..n]);
                }
                body.truncate(content_len);

                let start_offset: usize = expected_range
                    .strip_prefix("bytes ")
                    .unwrap()
                    .split('-')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                received[start_offset..start_offset + accept_len]
                    .copy_from_slice(&body[..accept_len]);

                let reply = format!(
                    "HTTP/1.1 {resp_status}\r\n{resp_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
                stream.flush().unwrap();
                steps += 1;
            }
            assert_eq!(steps, 3);
            received
        });

        let payload = b"0123456789".to_vec();
        let mut cursor = io::Cursor::new(payload.clone());
        let upload_agent = build_upload_agent();
        let url = format!("http://{addr}/upload");
        let file_id =
            upload_reader_to_resumable_url(&upload_agent, &url, &mut cursor, 10, 4, "sample.bin")
                .expect("resumable upload should succeed across HTTP 308 chunks");
        assert_eq!(file_id, "file_308_ok");
        assert_eq!(server.join().unwrap(), payload);
    }
}
