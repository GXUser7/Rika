#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analytics;
mod archive;
mod config;
mod fs_ops;
mod gdrive;
mod network;
mod preview;
mod win_shell;

use notify::{Config as NotifyConfig, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, WindowBuilder};
use wry::{DragDropEvent, WebContext, WebViewBuilder};
use wry::http::{Request, Response, StatusCode, header};

const INDEX_HTML: &[u8] = include_bytes!("../ui/index.html");
const STYLES_CSS: &[u8] = include_bytes!("../ui/styles.css");
const APP_JS: &[u8] = include_bytes!("../ui/app.js");
const FONT_UNBOUNDED: &[u8] = include_bytes!("../assets/fonts/unbounded.ttf");
const FONT_ONEST: &[u8] = include_bytes!("../assets/fonts/onest.ttf");
const ICON_PNG: &[u8] = include_bytes!("../assets/rika.png");
const RICO_EASTER_JPG: &[u8] = include_bytes!("../assets/rico_easter.jpg");

#[derive(Debug)]
enum UserEvent {
    RpcRequest(String),
    RpcResponse {
        id: u64,
        ok: bool,
        payload: Value,
    },
    FsChanged(String),
    WindowAction(String),
    OsDragDrop {
        kind: String,
        paths: Vec<String>,
        x: i32,
        y: i32,
    },
}

#[derive(Debug, Deserialize)]
struct RpcIncoming {
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Serialize)]
struct BootstrapPayload {
    config: config::RikaConfig,
    config_path: String,
    drives: Vec<fs_ops::DriveInfo>,
    system_folders: Vec<fs_ops::SystemFolder>,
    user_home: Option<fs_ops::UserHomeInfo>,
    installed_apps: Vec<win_shell::InstalledApp>,
    has_winrar: bool,
    has_7zip_cli: bool,
    network_drives: Vec<network::MappedNetworkDrive>,
    available_letters: Vec<String>,
    cloud_env: network::CloudEnvironment,
    win_light_theme: bool,
    win_accent_hue: Option<u16>,
    initial_path: String,
}

struct DirWatchState {
    watcher: Option<RecommendedWatcher>,
    watched_path: String,
    last_emit: Instant,
}

fn load_window_icon() -> Option<Icon> {
    let decoder = png::Decoder::new(ICON_PNG);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in buf[..info.buffer_size()].chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn handle_custom_protocol(req: Request<Vec<u8>>) -> Response<std::borrow::Cow<'static, [u8]>> {
    let uri = req.uri();
    let path = uri.path();

    let (status, mime, body): (StatusCode, &str, std::borrow::Cow<'static, [u8]>) = match path {
        "/" | "/index.html" => (StatusCode::OK, "text/html; charset=utf-8", INDEX_HTML.into()),
        "/styles.css" => (StatusCode::OK, "text/css; charset=utf-8", STYLES_CSS.into()),
        "/app.js" => (
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            APP_JS.into(),
        ),
        "/fonts/unbounded.ttf" => (StatusCode::OK, "font/ttf", FONT_UNBOUNDED.into()),
        "/fonts/onest.ttf" => (StatusCode::OK, "font/ttf", FONT_ONEST.into()),
        "/assets/rico.jpg" => (StatusCode::OK, "image/jpeg", RICO_EASTER_JPG.into()),
        "/local-file" => {
            let query = uri.query().unwrap_or("");
            let file_path = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("path="))
                .map(|raw| {
                    percent_encoding::percent_decode_str(raw)
                        .decode_utf8_lossy()
                        .into_owned()
                })
                .unwrap_or_default();

            let p = Path::new(&file_path);
            if !file_path.is_empty() && p.is_file() {
                match std::fs::read(p) {
                    Ok(bytes) => (StatusCode::OK, guess_mime(p), bytes.into()),
                    Err(_) => (StatusCode::NOT_FOUND, "text/plain", b"Not found".as_slice().into()),
                }
            } else {
                (StatusCode::NOT_FOUND, "text/plain", b"Not found".as_slice().into())
            }
        }
        _ => (StatusCode::NOT_FOUND, "text/plain", b"404".as_slice().into()),
    };

    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap()
}

fn resolve_initial_path(cfg: &config::RikaConfig) -> String {
    if let Some(arg) = std::env::args().nth(1) {
        let p = PathBuf::from(&arg);
        if p.is_dir() {
            return arg;
        }
        if let Some(parent) = p.parent()
            && parent.is_dir()
        {
            return parent.to_string_lossy().into_owned();
        }
    }
    if cfg.startup_mode == "pc" {
        return "__PC__".to_string();
    }
    if cfg.startup_mode == "home"
        && let Some(h) = dirs::home_dir()
    {
        return h.to_string_lossy().into_owned();
    }
    if let Some(last) = &cfg.last_path
        && (last == "__PC__" || Path::new(last).is_dir())
    {
        return last.clone();
    }
    if Path::new(r"E:\Projects").is_dir() {
        return r"E:\Projects".to_string();
    }
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| r"C:\".to_string())
}

fn update_watcher(
    watch_state: &Arc<Mutex<DirWatchState>>,
    proxy: &EventLoopProxy<UserEvent>,
    new_path: &str,
) {
    let mut guard = match watch_state.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.watched_path == new_path {
        return;
    }
    guard.watcher = None;
    guard.watched_path.clear();

    if new_path == "__PC__" || !Path::new(new_path).is_dir() {
        return;
    }

    let watched_owned = new_path.to_string();
    let proxy_clone = proxy.clone();
    let ws_clone = Arc::clone(watch_state);

    let watcher = RecommendedWatcher::new(
        move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                if let Ok(mut st) = ws_clone.lock() {
                    if st.last_emit.elapsed() >= Duration::from_millis(260) {
                        st.last_emit = Instant::now();
                        let _ = proxy_clone.send_event(UserEvent::FsChanged(watched_owned.clone()));
                    }
                }
            }
        },
        NotifyConfig::default(),
    );

    if let Ok(mut w) = watcher
        && w.watch(Path::new(new_path), RecursiveMode::NonRecursive).is_ok()
    {
        guard.watcher = Some(w);
        guard.watched_path = new_path.to_string();
    }
}

fn dispatch_rpc(
    req: RpcIncoming,
    proxy: EventLoopProxy<UserEvent>,
    cfg_state: Arc<Mutex<config::RikaConfig>>,
    watch_state: Arc<Mutex<DirWatchState>>,
) {
    // Fast window controls on main thread
    if matches!(
        req.method.as_str(),
        "win_drag" | "win_minimize" | "win_maximize" | "win_close"
    ) {
        let _ = proxy.send_event(UserEvent::WindowAction(req.method));
        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok: true,
            payload: json!(null),
        });
        return;
    }

    thread::spawn(move || {
        let result: Result<Value, String> = match req.method.as_str() {
            "bootstrap" => {
                let cfg = cfg_state.lock().map(|g| g.clone()).unwrap_or_default();
                let initial_path = resolve_initial_path(&cfg);
                let payload = BootstrapPayload {
                    config: cfg,
                    config_path: config::config_path().to_string_lossy().into_owned(),
                    drives: fs_ops::list_drives(),
                    system_folders: fs_ops::list_system_folders(),
                    user_home: fs_ops::get_user_home(),
                    installed_apps: win_shell::detect_installed_apps(),
                    has_winrar: win_shell::has_winrar(),
                    has_7zip_cli: archive::has_7zip_cli(),
                    network_drives: network::list_mapped_network_drives(),
                    available_letters: network::available_drive_letters(),
                    cloud_env: network::detect_cloud_environment(),
                    win_light_theme: network::detect_windows_light_theme(),
                    win_accent_hue: network::detect_windows_accent_hue(),
                    initial_path,
                };
                serde_json::to_value(payload).map_err(|e| e.to_string())
            }
            "list_drives" => serde_json::to_value(fs_ops::list_drives()).map_err(|e| e.to_string()),
            "list_network_and_cloud" => {
                let payload = json!({
                    "drives": fs_ops::list_drives(),
                    "network_drives": network::list_mapped_network_drives(),
                    "available_letters": network::available_drive_letters(),
                    "cloud_env": network::detect_cloud_environment(),
                });
                Ok(payload)
            }
            "map_network_drive" => {
                let letter = req.params["letter"].as_str().unwrap_or("AUTO");
                let remote = req.params["remote"].as_str().unwrap_or("");
                let username = req.params["username"].as_str().unwrap_or("");
                let password = req.params["password"].as_str().unwrap_or("");
                let persistent = req.params["persistent"].as_bool().unwrap_or(true);
                network::map_network_drive(letter, remote, username, password, persistent)
                    .map(|p| json!({ "path": p }))
            }
            "disconnect_network_drive" => {
                let letter = req.params["letter"].as_str().unwrap_or("");
                network::disconnect_network_drive(letter).map(|_| json!(null))
            }
            "pick_folder" => {
                let title = req.params["title"].as_str().unwrap_or("Выберите папку");
                Ok(json!({ "path": network::pick_folder(title) }))
            }
            "launch_gdrive_desktop" => network::launch_gdrive_desktop().map(|_| json!(null)),
            "rclone_mount_drive" => {
                let remote = req.params["remote"].as_str().unwrap_or("");
                let letter = req.params["letter"].as_str().unwrap_or("G:");
                network::rclone_mount_drive(remote, letter).map(|p| json!({ "path": p }))
            }
            "open_recycle_bin" => network::open_recycle_bin().map(|_| json!(null)),
            "open_url" => {
                let url = req.params["url"].as_str().unwrap_or("");
                win_shell::open_url(url).map(|_| json!(null))
            }
            "search_dir" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let query = req.params["query"].as_str().unwrap_or("");
                let show_hidden = req.params["show_hidden"].as_bool().unwrap_or(false);
                let case_sensitive = req.params["case_sensitive"].as_bool().unwrap_or(false);
                fs_ops::search_directory(path, query, show_hidden, case_sensitive)
                    .and_then(|res| serde_json::to_value(res).map_err(|e| e.to_string()))
            }
            "export_config" => {
                let cfg = cfg_state.lock().map(|g| g.clone()).unwrap_or_default();
                config::export_config_to_file(&cfg).map(|p| json!({ "path": p }))
            }
            "import_config" => config::import_config_from_file().and_then(|opt| match opt {
                Some(new_cfg) => {
                    if let Ok(mut g) = cfg_state.lock() {
                        *g = new_cfg.clone();
                    }
                    serde_json::to_value(new_cfg).map_err(|e| e.to_string())
                }
                None => Ok(json!(null)),
            }),
            "reset_config" => {
                let def = config::RikaConfig::default();
                if let Ok(mut g) = cfg_state.lock() {
                    *g = def.clone();
                }
                config::save_config(&def)
                    .and_then(|_| serde_json::to_value(def).map_err(|e| e.to_string()))
            }
            "read_dir" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let show_hidden = req.params["show_hidden"].as_bool().unwrap_or(false);
                let watch = req.params["watch"].as_bool().unwrap_or(true);
                if watch {
                    update_watcher(&watch_state, &proxy, path);
                }
                fs_ops::read_directory(path, show_hidden)
                    .and_then(|d| serde_json::to_value(d).map_err(|e| e.to_string()))
            }
            "read_preview" => {
                let path = req.params["path"].as_str().unwrap_or("");
                preview::read_file_preview(path)
                    .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
            }
            "analyze_properties" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let sha = req.params["sha256"].as_bool().unwrap_or(false);
                analytics::analyze_properties(path, sha)
                    .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
            }
            "compute_sha256" => {
                let path = req.params["path"].as_str().unwrap_or("");
                analytics::compute_sha256(Path::new(path)).map(|h| json!({ "sha256": h }))
            }
            "create_folder" => {
                let parent = req.params["parent"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("Новая папка");
                fs_ops::create_folder(parent, name).map(|p| json!({ "path": p }))
            }
            "create_file" => {
                let parent = req.params["parent"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("Новый файл.txt");
                let content = req.params["content"].as_str().unwrap_or("");
                fs_ops::create_file(parent, name, content).map(|p| json!({ "path": p }))
            }
            "rename_item" => {
                let old_path = req.params["path"].as_str().unwrap_or("");
                let new_name = req.params["new_name"].as_str().unwrap_or("");
                fs_ops::rename_item(old_path, new_name).map(|p| json!({ "path": p }))
            }
            "delete_items" => {
                let paths: Vec<String> = serde_json::from_value(req.params["paths"].clone())
                    .unwrap_or_default();
                fs_ops::delete_to_trash(&paths).map(|n| json!({ "count": n }))
            }
            "copy_or_move" => {
                let sources: Vec<String> = serde_json::from_value(req.params["sources"].clone())
                    .unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                let is_move = req.params["is_move"].as_bool().unwrap_or(false);
                fs_ops::copy_or_move_items(&sources, target_dir, is_move)
                    .map(|created| json!({ "created": created }))
            }
            "duplicate_items" => {
                let paths: Vec<String> = serde_json::from_value(req.params["paths"].clone())
                    .unwrap_or_default();
                fs_ops::duplicate_items(&paths).map(|created| json!({ "created": created }))
            }
            "move_to_new_folder" => {
                let paths: Vec<String> = serde_json::from_value(req.params["paths"].clone())
                    .unwrap_or_default();
                let parent = req.params["parent"].as_str().unwrap_or("");
                fs_ops::move_to_new_folder(&paths, parent).map(|folder| json!({ "folder": folder }))
            }
            "compress_zip" => {
                let sources: Vec<String> = serde_json::from_value(req.params["sources"].clone())
                    .unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                archive::compress_zip(&sources, target_dir).map(|p| json!({ "path": p }))
            }
            "compress_7z" => {
                let sources: Vec<String> = serde_json::from_value(req.params["sources"].clone())
                    .unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                archive::compress_7z(&sources, target_dir).map(|p| json!({ "path": p }))
            }
            "compress_rar" => {
                let sources: Vec<String> = serde_json::from_value(req.params["sources"].clone())
                    .unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                archive::compress_rar(&sources, target_dir).map(|p| json!({ "path": p }))
            }
            "extract_archive" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let into_subfolder = req.params["into_subfolder"].as_bool().unwrap_or(true);
                archive::extract_archive(path, into_subfolder).map(|p| json!({ "path": p }))
            }
            "open_item" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_item(path).map(|_| json!(null))
            }
            "open_with_dialog" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_with_dialog(path).map(|_| json!(null))
            }
            "open_with_app" => {
                let exe = req.params["exe"].as_str().unwrap_or("");
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_with_app(exe, path).map(|_| json!(null))
            }
            "open_in_terminal" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_in_terminal(path).map(|_| json!(null))
            }
            "show_in_explorer" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::show_in_explorer(path).map(|_| json!(null))
            }
            "show_win_properties" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::show_win_properties(path).map(|_| json!(null))
            }
            "open_new_window" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_new_window(path).map(|_| json!(null))
            }
            "clipboard_set_text" => {
                let text = req.params["text"].as_str().unwrap_or("");
                win_shell::clipboard_set_text(text).map(|_| json!(null))
            }
            "clipboard_set_files" => {
                let paths: Vec<String> = serde_json::from_value(req.params["paths"].clone())
                    .unwrap_or_default();
                let is_cut = req.params["is_cut"].as_bool().unwrap_or(false);
                win_shell::clipboard_set_files(&paths, is_cut).map(|_| json!(null))
            }
            "clipboard_get_files" => win_shell::clipboard_get_files()
                .and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
            "pick_bg_photo" => Ok(json!({ "path": win_shell::pick_background_photo() })),
            "gdrive_connect_token" => {
                let token = req.params["token"].as_str().unwrap_or("");
                gdrive::connect_with_access_token(token).and_then(|auth| {
                    if let Ok(mut g) = cfg_state.lock() {
                        g.gdrive_auth = auth.clone();
                        let _ = config::save_config(&g);
                    }
                    serde_json::to_value(auth).map_err(|e| e.to_string())
                })
            }
            "gdrive_connect_oauth" => {
                let cid = req.params["client_id"].as_str().unwrap_or("");
                let csec = req.params["client_secret"].as_str().unwrap_or("");
                gdrive::connect_with_oauth(cid, csec).and_then(|auth| {
                    if let Ok(mut g) = cfg_state.lock() {
                        g.gdrive_auth = auth.clone();
                        let _ = config::save_config(&g);
                    }
                    serde_json::to_value(auth).map_err(|e| e.to_string())
                })
            }
            "gdrive_disconnect" => {
                let def = config::GDriveAuthConfig::default();
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = def.clone();
                    let _ = config::save_config(&g);
                }
                Ok(json!(null))
            }
            "gdrive_list" => {
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let search_q = req.params["query"].as_str();
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::list_folder(&mut auth, folder_id, search_q);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.and_then(|l| serde_json::to_value(l).map_err(|e| e.to_string()))
            }
            "gdrive_upload" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::upload_items(&mut auth, &paths, folder_id);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.map(|count| json!({ "count": count }))
            }
            "gdrive_pick_and_upload" => {
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let paths = gdrive::pick_files_to_upload();
                if paths.is_empty() {
                    Ok(json!({ "count": 0 }))
                } else {
                    let mut auth = cfg_state
                        .lock()
                        .map(|g| g.gdrive_auth.clone())
                        .unwrap_or_default();
                    let res = gdrive::upload_items(&mut auth, &paths, folder_id);
                    if let Ok(mut g) = cfg_state.lock() {
                        g.gdrive_auth = auth;
                        let _ = config::save_config(&g);
                    }
                    res.map(|count| json!({ "count": count }))
                }
            }
            "gdrive_download" => {
                let file_id = req.params["file_id"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("file");
                let mime_type = req.params["mime_type"].as_str().unwrap_or("");
                let dest_dir = req.params["dest_dir"].as_str();
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::download_file(&mut auth, file_id, name, mime_type, dest_dir);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.map(|p| json!({ "path": p }))
            }
            "gdrive_create_folder" => {
                let parent_id = req.params["parent_id"].as_str().unwrap_or("root");
                let name = req.params["name"].as_str().unwrap_or("Новая папка");
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::create_folder(&mut auth, parent_id, name);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.map(|id| json!({ "id": id }))
            }
            "gdrive_rename" => {
                let file_id = req.params["file_id"].as_str().unwrap_or("");
                let new_name = req.params["new_name"].as_str().unwrap_or("");
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::rename_item(&mut auth, file_id, new_name);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.map(|_| json!(null))
            }
            "gdrive_delete" => {
                let ids: Vec<String> =
                    serde_json::from_value(req.params["ids"].clone()).unwrap_or_default();
                let mut auth = cfg_state
                    .lock()
                    .map(|g| g.gdrive_auth.clone())
                    .unwrap_or_default();
                let res = gdrive::delete_items(&mut auth, &ids);
                if let Ok(mut g) = cfg_state.lock() {
                    g.gdrive_auth = auth;
                    let _ = config::save_config(&g);
                }
                res.map(|count| json!({ "count": count }))
            }
            "save_config" => {
                match serde_json::from_value::<config::RikaConfig>(req.params) {
                    Ok(new_cfg) => {
                        if let Ok(mut g) = cfg_state.lock() {
                            *g = new_cfg.clone();
                        }
                        config::save_config(&new_cfg).map(|_| json!(null))
                    }
                    Err(e) => Err(format!("Некорректный конфиг: {e}")),
                }
            }
            other => Err(format!("Неизвестная команда: {other}")),
        };

        let (ok, payload) = match result {
            Ok(v) => (true, v),
            Err(e) => (false, json!(e)),
        };

        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok,
            payload,
        });
    });
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let cfg_state = Arc::new(Mutex::new(config::load_config()));
    let watch_state = Arc::new(Mutex::new(DirWatchState {
        watcher: None,
        watched_path: String::new(),
        last_emit: Instant::now() - Duration::from_secs(5),
    }));

    let mut win_builder = WindowBuilder::new()
        .with_title("Rika")
        .with_inner_size(LogicalSize::new(1320.0, 820.0))
        .with_min_inner_size(LogicalSize::new(920.0, 580.0))
        .with_decorations(false);

    if let Some(icon) = load_window_icon() {
        win_builder = win_builder.with_window_icon(Some(icon));
    }

    let window = win_builder.build(&event_loop).expect("Failed to create window");

    let wv_data_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rika")
        .join("WebView2");
    let _ = std::fs::create_dir_all(&wv_data_dir);
    let mut web_context = WebContext::new(Some(wv_data_dir));

    let ipc_proxy = proxy.clone();
    let dnd_proxy = proxy.clone();
    let webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_background_color((20, 19, 26, 255))
        .with_custom_protocol("rika".into(), move |_id, request| {
            handle_custom_protocol(request)
        })
        .with_ipc_handler(move |msg| {
            let _ = ipc_proxy.send_event(UserEvent::RpcRequest(msg.body().to_string()));
        })
        .with_drag_drop_handler(move |ev| {
            match ev {
                DragDropEvent::Enter { paths, position } => {
                    let ps = paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                        kind: "enter".into(),
                        paths: ps,
                        x: position.0,
                        y: position.1,
                    });
                }
                DragDropEvent::Over { position } => {
                    let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                        kind: "over".into(),
                        paths: Vec::new(),
                        x: position.0,
                        y: position.1,
                    });
                }
                DragDropEvent::Drop { paths, position } => {
                    let ps = paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                        kind: "drop".into(),
                        paths: ps,
                        x: position.0,
                        y: position.1,
                    });
                }
                DragDropEvent::Leave => {
                    let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                        kind: "leave".into(),
                        paths: Vec::new(),
                        x: 0,
                        y: 0,
                    });
                }
                _ => {}
            }
            true
        })
        .with_url("http://rika.localhost/")
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::RpcRequest(raw)) => {
                if let Ok(req) = serde_json::from_str::<RpcIncoming>(&raw) {
                    dispatch_rpc(
                        req,
                        proxy.clone(),
                        Arc::clone(&cfg_state),
                        Arc::clone(&watch_state),
                    );
                }
            }
            Event::UserEvent(UserEvent::RpcResponse { id, ok, payload }) => {
                let msg = json!({ "id": id, "ok": ok, "data": payload }).to_string();
                let script = format!("window.__rikaResolve && window.__rikaResolve({msg});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::FsChanged(path)) => {
                let p_json = serde_json::to_string(&path).unwrap_or_else(|_| "\"\"".into());
                let script = format!("window.__rikaFsChanged && window.__rikaFsChanged({p_json});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::OsDragDrop { kind, paths, x, y }) => {
                let payload = json!({ "kind": kind, "paths": paths, "x": x, "y": y }).to_string();
                let script = format!("window.__rikaOsDrop && window.__rikaOsDrop({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::WindowAction(act)) => match act.as_str() {
                "win_drag" => {
                    let _ = window.drag_window();
                }
                "win_minimize" => window.set_minimized(true),
                "win_maximize" => window.set_maximized(!window.is_maximized()),
                "win_close" => *control_flow = ControlFlow::Exit,
                _ => {}
            },
            _ => {}
        }
    });
}
