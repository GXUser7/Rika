use crate::config::GDriveAuthConfig;
use crate::fs_ops::{classify_kind, unique_target_path};
use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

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
                && let Some(msg) = v["error"]["message"].as_str().or_else(|| v["error_description"].as_str())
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
    // Refresh if expired or expiring in <60s and we have a refresh_token
    if auth.expires_at > 0
        && now_unix() >= auth.expires_at - 60
        && !auth.refresh_token.is_empty()
        && !auth.client_id.is_empty()
    {
        let mut form: Vec<(&str, &str)> = vec![
            ("client_id", auth.client_id.as_str()),
            ("refresh_token", auth.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ];
        if !auth.client_secret.is_empty() {
            form.push(("client_secret", auth.client_secret.as_str()));
        }
        let resp = ureq::post("https://oauth2.googleapis.com/token")
            .send_form(&form)
            .map_err(format_ureq_err)?;
        let v: Value = resp
            .into_json()
            .map_err(|e| format!("Ошибка обновления токена: {e}"))?;
        if let Some(tok) = v["access_token"].as_str() {
            auth.access_token = tok.to_string();
            let exp_in = v["expires_in"].as_i64().unwrap_or(3500);
            auth.expires_at = now_unix() + exp_in;
        }
    }
    Ok(auth.access_token.clone())
}

pub fn fetch_about(auth: &mut GDriveAuthConfig) -> Result<(), String> {
    let token = ensure_valid_token(auth)?;
    let resp = ureq::get("https://www.googleapis.com/drive/v3/about?fields=user(emailAddress,displayName),storageQuota(usage,limit)")
        .set("Authorization", &format!("Bearer {token}"))
        .call()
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

pub fn connect_with_oauth(client_id: &str, client_secret: &str) -> Result<GDriveAuthConfig, String> {
    let cid = client_id.trim();
    let csec = client_secret.trim();
    if cid.is_empty() {
        return Err("Укажите Google OAuth Client ID".into());
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Не удалось открыть локальный порт для OAuth: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
        url_encode(cid),
        url_encode(&redirect_uri),
        url_encode("https://www.googleapis.com/auth/drive")
    );

    crate::win_shell::open_url(&auth_url)?;

    listener.set_nonblocking(false).ok();
    let deadline = SystemTime::now() + Duration::from_secs(180);
    let mut code = String::new();

    for stream_res in listener.incoming() {
        if SystemTime::now() > deadline {
            return Err("Время ожидания входа в Google истекло (3 мин)".into());
        }
        let Ok(mut stream) = stream_res else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req_str = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_str.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("");
        if let Some(q) = target.split('?').nth(1) {
            for kv in q.split('&') {
                if let Some(val) = kv.strip_prefix("code=") {
                    code = percent_encoding::percent_decode_str(val)
                        .decode_utf8_lossy()
                        .into_owned();
                } else if let Some(err) = kv.strip_prefix("error=") {
                    let body = "<html><meta charset='utf-8'><body style='font-family:sans-serif;background:#141418;color:#fff;padding:40px'><h2>Вход отменён</h2><p>Можно закрыть эту вкладку.</p></body></html>";
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                    return Err(format!("Авторизация Google отклонена: {err}"));
                }
            }
        }
        if !code.is_empty() {
            let body = "<html><meta charset='utf-8'><body style='font-family:sans-serif;background:#141418;color:#e4e4e7;display:grid;place-items:center;height:100vh;margin:0'><div style='text-align:center'><h2 style='color:#a855f7'>Google Диск подключён к Rika!</h2><p>Вы можете закрыть эту вкладку браузера и вернуться в Rika.</p></div></body></html>";
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
            let _ = stream.flush();
            break;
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
    ];
    if !csec.is_empty() {
        form.push(("client_secret", csec));
    }

    let resp = ureq::post("https://oauth2.googleapis.com/token")
        .send_form(&form)
        .map_err(format_ureq_err)?;
    let v: Value = resp
        .into_json()
        .map_err(|e| format!("Ошибка обмена кода Google OAuth: {e}"))?;

    let access_token = v["access_token"]
        .as_str()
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
        folder_id.trim()
    };

    let q_expr = if let Some(sq) = search_query
        && !sq.trim().is_empty()
    {
        let escaped = sq.trim().replace('\\', "\\\\").replace('\'', "\\'");
        format!("trashed = false and name contains '{escaped}'")
    } else {
        format!("trashed = false and '{fid}' in parents")
    };

    let url = format!(
        "https://www.googleapis.com/drive/v3/files?q={}&pageSize=300&orderBy=folder,name&fields=files(id,name,mimeType,size,modifiedTime,createdTime,webViewLink)",
        url_encode(&q_expr)
    );

    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(format_ureq_err)?;
    let v: Value = resp
        .into_json()
        .map_err(|e| format!("Ошибка разбора списка Google Drive: {e}"))?;

    let mut entries = Vec::new();
    if let Some(arr) = v["files"].as_array() {
        for item in arr {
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
    let pid = if parent_id.is_empty() { "root" } else { parent_id };
    let body = json!({
        "name": clean,
        "mimeType": FOLDER_MIME,
        "parents": [pid]
    });
    let resp = ureq::post("https://www.googleapis.com/drive/v3/files?fields=id")
        .set("Authorization", &format!("Bearer {token}"))
        .send_json(body)
        .map_err(format_ureq_err)?;
    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    Ok(v["id"].as_str().unwrap_or("").to_string())
}

fn upload_single_file(token: &str, file_path: &Path, parent_id: &str) -> Result<String, String> {
    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let data = std::fs::read(file_path)
        .map_err(|e| format!("Не удалось прочитать файл «{name}»: {e}"))?;

    let boundary = format!("rika_boundary_{}", now_unix());
    let meta_json = json!({
        "name": name,
        "parents": [if parent_id.is_empty() { "root" } else { parent_id }]
    })
    .to_string();

    let mut body = Vec::with_capacity(meta_json.len() + data.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(meta_json.as_bytes());
    body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(&data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let resp = ureq::post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&fields=id")
        .set("Authorization", &format!("Bearer {token}"))
        .set(
            "Content-Type",
            &format!("multipart/related; boundary={boundary}"),
        )
        .send_bytes(&body)
        .map_err(format_ureq_err)?;

    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    Ok(v["id"].as_str().unwrap_or("").to_string())
}

fn upload_dir_recursive(
    auth: &mut GDriveAuthConfig,
    token: &str,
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

    for entry in std::fs::read_dir(dir_path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        if p.is_dir() {
            upload_dir_recursive(auth, token, &p, &cloud_dir_id, count)?;
        } else {
            upload_single_file(token, &p, &cloud_dir_id)?;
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
    let token = ensure_valid_token(auth)?;
    let pid = if parent_id.is_empty() { "root" } else { parent_id };
    let mut uploaded = 0usize;
    for raw in local_paths {
        let p = Path::new(raw);
        if !p.exists() {
            continue;
        }
        if p.is_dir() {
            upload_dir_recursive(auth, &token, p, pid, &mut uploaded)?;
        } else {
            upload_single_file(&token, p, pid)?;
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
    let token = ensure_valid_token(auth)?;

    let (url, suggested_name) = match mime_type {
        "application/vnd.google-apps.document" => (
            format!("https://www.googleapis.com/drive/v3/files/{file_id}/export?mimeType=application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            format!("{file_name}.docx"),
        ),
        "application/vnd.google-apps.spreadsheet" => (
            format!("https://www.googleapis.com/drive/v3/files/{file_id}/export?mimeType=application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            format!("{file_name}.xlsx"),
        ),
        "application/vnd.google-apps.presentation" => (
            format!("https://www.googleapis.com/drive/v3/files/{file_id}/export?mimeType=application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            format!("{file_name}.pptx"),
        ),
        _ => (
            format!("https://www.googleapis.com/drive/v3/files/{file_id}?alt=media"),
            file_name.to_string(),
        ),
    };

    let target_path: PathBuf = if let Some(dir) = dest_dir
        && !dir.trim().is_empty()
    {
        unique_target_path(Path::new(dir), &suggested_name)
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

    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(format_ureq_err)?;

    let mut reader = resp.into_reader();
    let mut out = File::create(&target_path)
        .map_err(|e| format!("Не удалось создать файл для скачивания: {e}"))?;
    io::copy(&mut reader, &mut out)
        .map_err(|e| format!("Ошибка скачивания файла: {e}"))?;
    let _ = out.flush();

    Ok(Some(target_path.to_string_lossy().into_owned()))
}

pub fn rename_item(
    auth: &mut GDriveAuthConfig,
    file_id: &str,
    new_name: &str,
) -> Result<(), String> {
    let token = ensure_valid_token(auth)?;
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("Имя не может быть пустым".into());
    }
    ureq::patch(&format!("https://www.googleapis.com/drive/v3/files/{file_id}"))
        .set("Authorization", &format!("Bearer {token}"))
        .send_json(json!({ "name": clean }))
        .map_err(format_ureq_err)?;
    Ok(())
}

pub fn delete_items(auth: &mut GDriveAuthConfig, file_ids: &[String]) -> Result<usize, String> {
    let token = ensure_valid_token(auth)?;
    let mut count = 0usize;
    for fid in file_ids {
        ureq::patch(&format!("https://www.googleapis.com/drive/v3/files/{fid}"))
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(json!({ "trashed": true }))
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
