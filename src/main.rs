#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analytics;
mod archive;
mod background;
mod config;
mod delete_ops;
mod folder_size;
mod fs_ops;
mod gdrive;
mod network;
mod preview;
mod shell_actions;
mod tags;
mod tray;
mod undo;
mod updater;
mod video_thumb;
mod win_shell;

use notify::{Config as NotifyConfig, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, WindowBuilder};
use wry::http::{Request, Response, StatusCode, header};
use wry::{DragDropEvent, WebContext, WebViewBuilder};

const INDEX_HTML: &[u8] = include_bytes!("../ui/index.html");
const STYLES_CSS: &[u8] = include_bytes!("../ui/styles.css");
const APP_JS: &[u8] = include_bytes!("../ui/app.js");
const ICONS_DOCS_MEDIA_JS: &[u8] = include_bytes!("../ui/icons_docs_media.js");
const ICONS_CODE_SYS_JS: &[u8] = include_bytes!("../ui/icons_code_sys.js");
const DND_SPRING_JS: &[u8] = include_bytes!("../ui/dnd_spring.js");
const FONT_UNBOUNDED: &[u8] = include_bytes!("../assets/fonts/unbounded.ttf");
const FONT_ONEST: &[u8] = include_bytes!("../assets/fonts/onest.ttf");
const ICON_PNG: &[u8] = include_bytes!("../assets/rika.png");
const RICO_EASTER_JPG: &[u8] = include_bytes!("../assets/rico_easter.jpg");

const MAX_LOCAL_IMAGE_BYTES: u64 = 32 * 1024 * 1024; // 32 MB
const APP_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'none'; object-src 'none'; base-uri 'none'";
const SVG_SANDBOX_CSP: &str = "default-src 'none'; sandbox";

#[derive(Debug)]
enum UserEvent {
    RpcRequest(RpcIncoming, Option<background::Operation>),
    Tray(tray::Action),
    BackgroundOpsChanged(usize),
    BackgroundIdleCheck(u64),
    TagsState(Value),
    UndoState(Option<String>),
    RpcResponse {
        id: u64,
        ok: bool,
        payload: Value,
    },
    FsChanged(String),
    UpdaterState(Value),
    OpProgress(Value),
    WindowAction(String),
    ArmExternalDrag {
        paths: Vec<String>,
    },
    DisarmExternalDrag,
    StartNativeDrag {
        req_id: Option<u64>,
        paths: Vec<String>,
    },
    OsDragDrop {
        kind: String,
        paths: Vec<String>,
        x: i32,
        y: i32,
    },
    ExitApp,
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
    has_rar: bool,
    has_7z: bool,
    has_rclone: bool,
    network_drives: Vec<network::MappedNetworkDrive>,
    available_letters: Vec<String>,
    cloud_env: network::CloudEnvironment,
    win_light_theme: bool,
    win_accent_hue: Option<f32>,
    initial_path: String,
    gdrive_status: gdrive::GDrivePublicStatus,
    updater_state: updater::UpdaterState,
    default_fm_status: win_shell::DefaultFileManagerStatus,
    app_version: String,
    tags_state: tags::TagsPublicState,
    undo_label: Option<String>,
}

struct DirWatchState {
    watcher: Option<RecommendedWatcher>,
    watched_path: String,
    generation: Arc<AtomicU64>,
}

struct SharedState {
    cfg: Arc<Mutex<config::RikaConfig>>,
    gdrive: Arc<Mutex<gdrive::GDriveAuthConfig>>,
    tags: Arc<Mutex<tags::TagsStore>>,
    undo: Arc<Mutex<undo::UndoStack>>,
    watch: Arc<Mutex<DirWatchState>>,
    active_dirs: Arc<Mutex<Vec<PathBuf>>>,
    updater: Arc<updater::UpdaterManager>,
    search_gen: Arc<AtomicU64>,
    props_modal_gen: Arc<AtomicU64>,
    props_preview_gen: Arc<AtomicU64>,
    folder_size_gen: Arc<AtomicU64>,
    media_gen: Arc<AtomicU64>,
    folder_size_pool: Arc<rayon::ThreadPool>,
    hwnd: Arc<AtomicIsize>,
}

impl Clone for SharedState {
    fn clone(&self) -> Self {
        Self {
            cfg: Arc::clone(&self.cfg),
            gdrive: Arc::clone(&self.gdrive),
            tags: Arc::clone(&self.tags),
            undo: Arc::clone(&self.undo),
            watch: Arc::clone(&self.watch),
            active_dirs: Arc::clone(&self.active_dirs),
            updater: Arc::clone(&self.updater),
            search_gen: Arc::clone(&self.search_gen),
            props_modal_gen: Arc::clone(&self.props_modal_gen),
            props_preview_gen: Arc::clone(&self.props_preview_gen),
            folder_size_gen: Arc::clone(&self.folder_size_gen),
            media_gen: Arc::clone(&self.media_gen),
            folder_size_pool: Arc::clone(&self.folder_size_pool),
            hwnd: Arc::clone(&self.hwnd),
        }
    }
}

fn load_window_icon_from_png() -> Option<Icon> {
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

fn load_window_icons() -> (Option<Icon>, Option<Icon>) {
    #[cfg(target_os = "windows")]
    {
        use tao::dpi::PhysicalSize;
        use tao::platform::windows::IconExtWindows;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
        };

        let (sm_w, sm_h, big_w, big_h) = unsafe {
            (
                GetSystemMetrics(SM_CXSMICON).max(16) as u32,
                GetSystemMetrics(SM_CYSMICON).max(16) as u32,
                GetSystemMetrics(SM_CXICON).max(32) as u32,
                GetSystemMetrics(SM_CYICON).max(32) as u32,
            )
        };
        let res_small = Icon::from_resource(1, Some(PhysicalSize::new(sm_w, sm_h)))
            .or_else(|_| Icon::from_resource(1, None))
            .ok();
        let res_big = Icon::from_resource(1, Some(PhysicalSize::new(big_w, big_h)))
            .or_else(|_| Icon::from_resource(1, None))
            .ok();

        if res_small.is_some() || res_big.is_some() {
            let fallback = if res_small.is_none() || res_big.is_none() {
                load_window_icon_from_png()
            } else {
                None
            };
            return (
                res_small.or_else(|| fallback.clone()),
                res_big.or(fallback),
            );
        }
    }

    let png_icon = load_window_icon_from_png();
    (png_icon.clone(), png_icon)
}

fn allowed_image_mime(path: &Path) -> Option<(&'static str, bool)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(("image/png", false)),
        "jpg" | "jpeg" => Some(("image/jpeg", false)),
        "webp" => Some(("image/webp", false)),
        "gif" => Some(("image/gif", false)),
        "bmp" => Some(("image/bmp", false)),
        "ico" => Some(("image/x-icon", false)),
        "avif" => Some(("image/avif", false)),
        "svg" => Some(("image/svg+xml", true)),
        _ => None,
    }
}

fn record_active_dir(active_dirs: &Arc<Mutex<Vec<PathBuf>>>, dir: &str) {
    if dir.is_empty() || dir.starts_with("__") {
        return;
    }
    if let Ok(canon) = std::fs::canonicalize(dir)
        && let Ok(mut list) = active_dirs.lock()
    {
        list.retain(|p| p != &canon);
        list.push(canon);
        if list.len() > 16 {
            let excess = list.len() - 16;
            list.drain(0..excess);
        }
    }
}

fn is_local_drive_path(canon: &Path) -> bool {
    let s = canon.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = stripped.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

fn is_allowed_local_image(
    canon_file: &Path,
    cfg_state: &Arc<Mutex<config::RikaConfig>>,
    active_dirs: &Arc<Mutex<Vec<PathBuf>>>,
) -> bool {
    // Explicit match against configured wallpaper path
    let configured_bg = cfg_state
        .lock()
        .ok()
        .and_then(|g| g.bg_photo_path.clone())
        .and_then(|p| std::fs::canonicalize(p).ok());
    if let Some(ref bg) = configured_bg
        && bg == canon_file
    {
        return true;
    }

    // Never serve anything from Rika's config directory (config.json / gdrive.dpapi / backups)
    if let Ok(cfg_dir_canon) = std::fs::canonicalize(config::config_dir())
        && canon_file.starts_with(&cfg_dir_canon)
    {
        return false;
    }

    // Allow images inside actively browsed directories (including UNC/network folders the user opened)
    if let Ok(dirs) = active_dirs.lock()
        && dirs.iter().any(|d| canon_file.starts_with(d))
    {
        return true;
    }

    // Allow images on local user drives (never arbitrary UNC paths that weren't opened)
    is_local_drive_path(canon_file)
}

fn build_response(
    status: StatusCode,
    mime: &str,
    body: Cow<'static, [u8]>,
    csp: Option<&str>,
    nosniff: bool,
) -> Response<Cow<'static, [u8]>> {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-cache");
    if let Some(policy) = csp {
        builder = builder.header("Content-Security-Policy", policy);
    }
    if nosniff {
        builder = builder.header("X-Content-Type-Options", "nosniff");
    }
    builder
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"Response build error".as_slice())))
}

// WebView2 enters this callback on the window thread. Keep embedded resources
// immediate, but defer disk access, Shell/COM calls and PNG encoding to workers.
// Cancel stale per-folder /video-thumb and /file-icon requests when navigation moves on.
fn dispatch_custom_protocol(
    media_pool: &rayon::ThreadPool,
    req: Request<Vec<u8>>,
    cfg_state: &Arc<Mutex<config::RikaConfig>>,
    active_dirs: &Arc<Mutex<Vec<PathBuf>>>,
    media_gen: &Arc<AtomicU64>,
    reply: impl FnOnce(Response<Cow<'static, [u8]>>) + Send + 'static,
) {
    match req.uri().path() {
        "/file-icon" | "/video-thumb" => {
            let cfg = Arc::clone(cfg_state);
            let dirs = Arc::clone(active_dirs);
            let gen_ref = Arc::clone(media_gen);
            let expected_gen = gen_ref.load(Ordering::Relaxed);
            media_pool.spawn_fifo(move || {
                if gen_ref.load(Ordering::Relaxed) != expected_gen {
                    reply(build_response(
                        StatusCode::NOT_FOUND,
                        "text/plain",
                        b"Cancelled".as_slice().into(),
                        None,
                        true,
                    ));
                    return;
                }
                reply(handle_custom_protocol(req, &cfg, &dirs));
            });
        }
        "/app-icon" | "/local-file" => {
            let cfg = Arc::clone(cfg_state);
            let dirs = Arc::clone(active_dirs);
            media_pool.spawn_fifo(move || reply(handle_custom_protocol(req, &cfg, &dirs)));
        }
        _ => reply(handle_custom_protocol(req, cfg_state, active_dirs)),
    }
}

fn handle_custom_protocol(
    req: Request<Vec<u8>>,
    cfg_state: &Arc<Mutex<config::RikaConfig>>,
    active_dirs: &Arc<Mutex<Vec<PathBuf>>>,
) -> Response<Cow<'static, [u8]>> {
    let uri = req.uri();
    let path = uri.path();

    match path {
        "/" | "/index.html" => build_response(
            StatusCode::OK,
            "text/html; charset=utf-8",
            INDEX_HTML.into(),
            Some(APP_CSP),
            true,
        ),
        "/styles.css" => build_response(
            StatusCode::OK,
            "text/css; charset=utf-8",
            STYLES_CSS.into(),
            None,
            true,
        ),
        "/app.js" => build_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            APP_JS.into(),
            None,
            true,
        ),
        "/icons_docs_media.js" => build_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            ICONS_DOCS_MEDIA_JS.into(),
            None,
            true,
        ),
        "/icons_code_sys.js" => build_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            ICONS_CODE_SYS_JS.into(),
            None,
            true,
        ),
        "/dnd_spring.js" => build_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            DND_SPRING_JS.into(),
            None,
            true,
        ),
        "/app-icon" => {
            let query = uri.query().unwrap_or("");
            let src = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("src="))
                .map(|raw| {
                    percent_encoding::percent_decode_str(raw)
                        .decode_utf8_lossy()
                        .into_owned()
                })
                .unwrap_or_default();

            if src.is_empty() || src.contains('\0') {
                return build_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain",
                    b"Bad icon source".as_slice().into(),
                    None,
                    true,
                );
            }

            if !shell_actions::is_safe_icon_source(&src) {
                return build_response(
                    StatusCode::FORBIDDEN,
                    "text/plain",
                    b"Unsafe icon source".as_slice().into(),
                    None,
                    true,
                );
            }

            match shell_actions::get_app_icon_png(&src) {
                Some(bytes) => Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .header(header::CACHE_CONTROL, "public, max-age=3600")
                    .header("X-Content-Type-Options", "nosniff")
                    .body(bytes.into())
                    .unwrap_or_else(|_| {
                        Response::new(Cow::Borrowed(b"Response build error".as_slice()))
                    }),
                None => build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Icon not found".as_slice().into(),
                    None,
                    true,
                ),
            }
        }
        "/file-icon" => {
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
            let size: u32 = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("size="))
                .and_then(|raw| raw.parse::<u32>().ok())
                .unwrap_or(64);

            if file_path.is_empty() || file_path.contains('\0') {
                return build_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain",
                    b"Bad file icon path".as_slice().into(),
                    None,
                    true,
                );
            }

            if !shell_actions::is_safe_embedded_icon_file(&file_path) {
                return build_response(
                    StatusCode::FORBIDDEN,
                    "text/plain",
                    b"Unsupported file icon path".as_slice().into(),
                    None,
                    true,
                );
            }

            match shell_actions::get_embedded_file_icon_png(&file_path, size) {
                Some(bytes) => Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .header(header::CACHE_CONTROL, "public, max-age=3600")
                    .header("X-Content-Type-Options", "nosniff")
                    .body(bytes.into())
                    .unwrap_or_else(|_| {
                        Response::new(Cow::Borrowed(b"Response build error".as_slice()))
                    }),
                None => build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Embedded icon not found".as_slice().into(),
                    None,
                    true,
                ),
            }
        }
        "/video-thumb" => {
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
            let raw_size: u32 = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("size="))
                .and_then(|raw| raw.parse::<u32>().ok())
                .unwrap_or(video_thumb::DEFAULT_THUMB_SIZE);
            let size = video_thumb::clamp_thumb_size(raw_size);

            if file_path.is_empty() || file_path.contains('\0') {
                return build_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain",
                    b"Bad video thumbnail path".as_slice().into(),
                    None,
                    true,
                );
            }

            let dirs_snapshot = active_dirs.lock().ok().map(|g| g.clone());
            let canon = match video_thumb::validate_video_thumb_path(
                &file_path,
                dirs_snapshot.as_deref(),
            ) {
                Ok(p) => p,
                Err(video_thumb::ThumbPathError::BadRequest) => {
                    return build_response(
                        StatusCode::BAD_REQUEST,
                        "text/plain",
                        b"Bad video thumbnail path".as_slice().into(),
                        None,
                        true,
                    );
                }
                Err(video_thumb::ThumbPathError::Forbidden) => {
                    return build_response(
                        StatusCode::FORBIDDEN,
                        "text/plain",
                        b"Unsupported video thumbnail path".as_slice().into(),
                        None,
                        true,
                    );
                }
                Err(video_thumb::ThumbPathError::NotFound) => {
                    return build_response(
                        StatusCode::NOT_FOUND,
                        "text/plain",
                        b"Video file not found".as_slice().into(),
                        None,
                        true,
                    );
                }
            };

            match video_thumb::get_video_thumb_png_canonical(&canon, size) {
                Some(bytes) => Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .header(header::CACHE_CONTROL, "public, max-age=3600")
                    .header("X-Content-Type-Options", "nosniff")
                    .body(bytes.into())
                    .unwrap_or_else(|_| {
                        Response::new(Cow::Borrowed(b"Response build error".as_slice()))
                    }),
                None => build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Video thumbnail not available".as_slice().into(),
                    None,
                    true,
                ),
            }
        }
        "/fonts/unbounded.ttf" => {
            build_response(StatusCode::OK, "font/ttf", FONT_UNBOUNDED.into(), None, true)
        }
        "/fonts/onest.ttf" => {
            build_response(StatusCode::OK, "font/ttf", FONT_ONEST.into(), None, true)
        }
        "/assets/rico.jpg" => build_response(
            StatusCode::OK,
            "image/jpeg",
            RICO_EASTER_JPG.into(),
            None,
            true,
        ),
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

            if file_path.is_empty() || file_path.contains('\0') {
                return build_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain",
                    b"Bad path".as_slice().into(),
                    None,
                    true,
                );
            }

            let p = Path::new(&file_path);
            let Some((mime, is_svg)) = allowed_image_mime(p) else {
                return build_response(
                    StatusCode::FORBIDDEN,
                    "text/plain",
                    b"Unsupported file type".as_slice().into(),
                    None,
                    true,
                );
            };

            let Ok(canon) = std::fs::canonicalize(p) else {
                return build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Not found".as_slice().into(),
                    None,
                    true,
                );
            };

            if !is_allowed_local_image(&canon, cfg_state, active_dirs) {
                return build_response(
                    StatusCode::FORBIDDEN,
                    "text/plain",
                    b"Access denied".as_slice().into(),
                    None,
                    true,
                );
            }

            let Ok(meta) = std::fs::metadata(&canon) else {
                return build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Not found".as_slice().into(),
                    None,
                    true,
                );
            };
            if !meta.is_file() {
                return build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Not a file".as_slice().into(),
                    None,
                    true,
                );
            }
            if meta.len() > MAX_LOCAL_IMAGE_BYTES {
                return build_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "text/plain",
                    b"Image too large (>32 MB)".as_slice().into(),
                    None,
                    true,
                );
            }

            let has_version = query.split('&').any(|kv| kv.starts_with("v="));
            match std::fs::read(&canon) {
                Ok(bytes) => {
                    let mut builder = Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, mime)
                        .header(
                            header::CACHE_CONTROL,
                            if has_version {
                                "public, max-age=3600"
                            } else {
                                "no-cache"
                            },
                        )
                        .header("X-Content-Type-Options", "nosniff");
                    if is_svg {
                        builder = builder.header("Content-Security-Policy", SVG_SANDBOX_CSP);
                    }
                    builder
                        .body(bytes.into())
                        .unwrap_or_else(|_| {
                            Response::new(Cow::Borrowed(b"Response build error".as_slice()))
                        })
                }
                Err(_) => build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"Read error".as_slice().into(),
                    None,
                    true,
                ),
            }
        }
        _ => build_response(
            StatusCode::NOT_FOUND,
            "text/plain",
            b"404".as_slice().into(),
            None,
            true,
        ),
    }
}

fn normalize_cli_path_arg(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    // Windows Explorer "This PC" / "Recycle Bin" shell CLSIDs
    if trimmed.eq_ignore_ascii_case("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
        || trimmed.eq_ignore_ascii_case("shell:MyComputerFolder")
    {
        return Some("__PC__".to_string());
    }
    if trimmed.eq_ignore_ascii_case("::{645FF040-5081-101B-9F08-00AA002F954E}")
        || trimmed.eq_ignore_ascii_case("shell:RecycleBinFolder")
    {
        return Some("__TRASH__".to_string());
    }
    // Handle Windows "%1" quoting edge case on drive roots like `C:"` -> `C:\`
    let cleaned = if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    };
    let p = PathBuf::from(&cleaned);
    if p.is_dir() {
        return Some(cleaned);
    }
    if let Some(parent) = p.parent()
        && parent.is_dir()
    {
        return Some(parent.to_string_lossy().into_owned());
    }
    None
}

fn resolve_initial_path(cfg: &config::RikaConfig, gdrive_connected: bool) -> String {
    if let Some(arg) = std::env::args().nth(1)
        && let Some(resolved) = normalize_cli_path_arg(&arg)
    {
        return resolved;
    }
    if cfg.startup_mode == "pc" {
        return "__PC__".to_string();
    }
    if cfg.startup_mode == "home"
        && let Some(h) = dirs::home_dir()
    {
        return h.to_string_lossy().into_owned();
    }
    if let Some(last) = &cfg.last_path {
        if last == "__PC__" {
            return last.clone();
        }
        if (last == "__GDRIVE__" || last.starts_with("__GDRIVE__/")) && gdrive_connected {
            return last.clone();
        }
        if !last.starts_with("__") && Path::new(last).is_dir() {
            return last.clone();
        }
    }
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| r"C:\".to_string())
}

fn is_virtual_path(path: &str) -> bool {
    path.is_empty()
        || path == "__PC__"
        || path == "__TRASH__"
        || path.starts_with("__TRASH__::")
        || path == "__SETTINGS__"
        || path == "__GDRIVE__"
        || path.starts_with("__GDRIVE__/")
}

fn stop_watcher(watch_state: &Arc<Mutex<DirWatchState>>) {
    let old = {
        let Ok(mut guard) = watch_state.lock() else {
            return;
        };
        guard.watched_path.clear();
        guard.generation.fetch_add(1, Ordering::SeqCst);
        guard.watcher.take()
    };
    // Drop watcher strictly OUTSIDE mutex to eliminate AB-BA deadlock
    drop(old);
}

fn update_watcher(
    watch_state: &Arc<Mutex<DirWatchState>>,
    proxy: &EventLoopProxy<UserEvent>,
    new_path: &str,
) {
    if is_virtual_path(new_path) || !Path::new(new_path).is_dir() {
        stop_watcher(watch_state);
        return;
    }

    let (old_watcher, gen_arc, my_gen) = {
        let Ok(mut guard) = watch_state.lock() else {
            return;
        };
        if guard.watched_path == new_path {
            return;
        }
        guard.watched_path.clear();
        let next_gen = guard.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let old = guard.watcher.take();
        (old, Arc::clone(&guard.generation), next_gen)
    };
    // Drop previous watcher OUTSIDE the mutex!
    drop(old_watcher);

    let watched_owned = new_path.to_string();
    let proxy_clone = proxy.clone();
    let debounce_pending = Arc::new(AtomicBool::new(false));

    let watcher = RecommendedWatcher::new(
        move |res: notify::Result<notify::Event>| {
            if res.is_err() || gen_arc.load(Ordering::SeqCst) != my_gen {
                return;
            }
            // Trailing-edge debounce: coalesces rapid bursts and guarantees final refresh
            if debounce_pending
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let flag = Arc::clone(&debounce_pending);
                let g = Arc::clone(&gen_arc);
                let p = proxy_clone.clone();
                let path_emit = watched_owned.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(240));
                    flag.store(false, Ordering::SeqCst);
                    if g.load(Ordering::SeqCst) == my_gen {
                        let _ = p.send_event(UserEvent::FsChanged(path_emit));
                    }
                });
            }
        },
        NotifyConfig::default(),
    );

    if let Ok(mut w) = watcher
        && w.watch(Path::new(new_path), RecursiveMode::NonRecursive).is_ok()
    {
        let Ok(mut guard) = watch_state.lock() else {
            return;
        };
        // Only install if no newer navigation superseded us while starting watcher
        if guard.generation.load(Ordering::SeqCst) == my_gen {
            guard.watcher = Some(w);
            guard.watched_path = new_path.to_string();
        }
    }
}

fn prepare_for_delete(state: &SharedState, paths: &[String]) -> Option<String> {
    // 1. Cancel active preview/modal analytics & recursive search scans immediately so
    //    Rayon FindFirstFileExW / read_dir handles inside target folders close ASAP.
    state.props_preview_gen.fetch_add(1, Ordering::SeqCst);
    state.props_modal_gen.fetch_add(1, Ordering::SeqCst);
    state.folder_size_gen.fetch_add(1, Ordering::SeqCst);
    state.search_gen.fetch_add(1, Ordering::SeqCst);

    // 2. Save current watched_path and pause DirWatchState so notify's FILE_LIST_DIRECTORY
    //    handle cannot block deletion or trigger mid-delete refresh storms.
    let prev_watched = state
        .watch
        .lock()
        .ok()
        .map(|g| g.watched_path.clone())
        .filter(|p| !p.is_empty());
    stop_watcher(&state.watch);

    // 3. Detach process CWD if it equals or lies inside any folder being deleted.
    if let Ok(cwd) = std::env::current_dir()
        && delete_ops::path_overlaps_targets(&cwd.to_string_lossy(), paths)
    {
        let fallback = cwd
            .ancestors()
            .skip(1)
            .find(|anc| {
                anc.is_dir() && !delete_ops::path_overlaps_targets(&anc.to_string_lossy(), paths)
            })
            .map(Path::to_path_buf)
            .or_else(|| {
                let tmp = std::env::temp_dir();
                (tmp.is_dir() && !delete_ops::path_overlaps_targets(&tmp.to_string_lossy(), paths))
                    .then_some(tmp)
            })
            .or_else(|| {
                dirs::home_dir().filter(|h| {
                    h.is_dir() && !delete_ops::path_overlaps_targets(&h.to_string_lossy(), paths)
                })
            })
            .unwrap_or_else(|| PathBuf::from(r"C:\"));
        let _ = std::env::set_current_dir(fallback);
    }

    // 4. Briefly let cancelling Rayon scan threads / watcher teardown close directory handles.
    if !paths.is_empty() {
        thread::sleep(Duration::from_millis(30));
    }

    prev_watched
}

fn resume_after_delete(
    state: &SharedState,
    proxy: &EventLoopProxy<UserEvent>,
    prev_watched: Option<String>,
    deleted_paths: &[String],
) {
    let Some(prev) = prev_watched else {
        return;
    };
    // Do not clobber a newer watched path if the user navigated during deletion.
    if let Ok(guard) = state.watch.lock()
        && !guard.watched_path.is_empty()
    {
        return;
    }
    if !delete_ops::path_overlaps_targets(&prev, deleted_paths) && Path::new(&prev).is_dir() {
        update_watcher(&state.watch, proxy, &prev);
    }
}

fn commit_gdrive_update(
    gdrive_state: &Arc<Mutex<gdrive::GDriveAuthConfig>>,
    updated: gdrive::GDriveAuthConfig,
) {
    if let Ok(mut guard) = gdrive_state.lock()
        && guard.connected
    {
        *guard = updated;
        let _ = gdrive::save_credentials(&guard);
    }
}

static OP_PROGRESS_SEQ: AtomicU64 = AtomicU64::new(0);

struct OpProgressGate {
    last_sent: Option<Instant>,
    last_percent: Option<Option<u8>>,
}

impl OpProgressGate {
    fn new(initial_percent: Option<u8>, now: Instant) -> Self {
        Self {
            last_sent: Some(now),
            last_percent: Some(initial_percent),
        }
    }

    fn should_emit(
        &mut self,
        percent: Option<u8>,
        done_bytes: u64,
        total_bytes: u64,
        now: Instant,
    ) -> Option<(u64, u64)> {
        let mode_changed = match self.last_percent {
            Some(prev) => prev.is_none() != percent.is_none(),
            None => true,
        };
        let first_100 = percent == Some(100) && self.last_percent != Some(Some(100));
        let elapsed_ok = self
            .last_sent
            .map(|t| now.duration_since(t) >= Duration::from_millis(45))
            .unwrap_or(true);
        if !mode_changed && !first_100 && !elapsed_ok {
            return None;
        }
        self.last_sent = Some(now);
        self.last_percent = Some(percent);
        let clamped_done = if total_bytes > 0 {
            done_bytes.min(total_bytes)
        } else {
            done_bytes
        };
        Some((clamped_done, total_bytes))
    }
}

struct OpProgressEmitter {
    proxy: EventLoopProxy<UserEvent>,
    id: String,
    kind: &'static str,
    title: String,
    gate: OpProgressGate,
    finished: bool,
}

impl OpProgressEmitter {
    fn start(
        proxy: EventLoopProxy<UserEvent>,
        kind: &'static str,
        title: impl Into<String>,
        detail: &str,
        initial_percent: Option<u8>,
    ) -> Self {
        let seq = OP_PROGRESS_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let emitter = Self {
            proxy,
            id: format!("op-{seq}"),
            kind,
            title: title.into(),
            gate: OpProgressGate::new(initial_percent, Instant::now()),
            finished: false,
        };
        emitter.send_raw("running", initial_percent, 0, 0, detail, None);
        emitter
    }

    fn update(&mut self, percent: Option<u8>, done_bytes: u64, total_bytes: u64, detail: &str) {
        if let Some((clamped_done, clamped_total)) =
            self.gate
                .should_emit(percent, done_bytes, total_bytes, Instant::now())
        {
            self.send_raw("running", percent, clamped_done, clamped_total, detail, None);
        }
    }

    fn update_transfer(&mut self, tp: fs_ops::TransferProgress<'_>) {
        let pct = ((tp.done_bytes.saturating_mul(100)) / tp.total_bytes.max(1)).min(100) as u8;
        self.update(Some(pct), tp.done_bytes, tp.total_bytes, tp.current_name);
    }

    fn update_archive(&mut self, ap: archive::ArchiveProgress<'_>) {
        self.update(ap.percent, ap.done_bytes, ap.total_bytes, ap.current_name);
    }

    fn finish_ok(&mut self, detail: &str) {
        if !self.finished {
            self.finished = true;
            self.send_raw("done", Some(100), 0, 0, detail, None);
        }
    }

    fn finish_err(&mut self, err: &str) {
        if !self.finished {
            self.finished = true;
            self.send_raw("error", None, 0, 0, err, Some(err));
        }
    }

    fn finish_path_result(&mut self, res: &Result<String, String>) {
        match res {
            Ok(p) => {
                let name = Path::new(p)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Готово".into());
                self.finish_ok(&name);
            }
            Err(e) => self.finish_err(e),
        }
    }

    fn send_raw(
        &self,
        status: &str,
        percent: Option<u8>,
        done_bytes: u64,
        total_bytes: u64,
        detail: &str,
        error: Option<&str>,
    ) {
        let payload = json!({
            "id": self.id,
            "kind": self.kind,
            "title": self.title,
            "detail": detail,
            "percent": percent,
            "done_bytes": done_bytes,
            "total_bytes": total_bytes,
            "status": status,
            "error": error,
        });
        let _ = self.proxy.send_event(UserEvent::OpProgress(payload));
    }
}

impl Drop for OpProgressEmitter {
    fn drop(&mut self) {
        if !self.finished {
            self.finish_err("Операция прервана");
        }
    }
}

fn first_item_label(paths: &[String]) -> String {
    if paths.len() == 1 {
        Path::new(&paths[0])
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else if !paths.is_empty() {
        format!("Элементов: {}", paths.len())
    } else {
        String::new()
    }
}

fn dispatch_rpc(
    req: RpcIncoming,
    proxy: EventLoopProxy<UserEvent>,
    state: SharedState,
    operation: Option<background::Operation>,
) {
    // Fast window controls on main thread
    if matches!(
        req.method.as_str(),
        "win_drag" | "win_minimize" | "win_maximize" | "win_close" | "win_to_tray"
    ) {
        let _ = proxy.send_event(UserEvent::WindowAction(req.method));
        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok: true,
            payload: json!(null),
        });
        return;
    }

    if req.method == "drag_arm_external" {
        let paths: Vec<String> =
            serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
        let _ = proxy.send_event(UserEvent::ArmExternalDrag { paths });
        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok: true,
            payload: json!(null),
        });
        return;
    }

    if req.method == "drag_disarm_external" {
        let _ = proxy.send_event(UserEvent::DisarmExternalDrag);
        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok: true,
            payload: json!(null),
        });
        return;
    }

    if req.method == "start_native_drag" {
        let paths: Vec<String> =
            serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
        let _ = proxy.send_event(UserEvent::StartNativeDrag {
            req_id: Some(req.id),
            paths,
        });
        return;
    }

    // Cancel active folder-size scans only when explicitly requested (e.g. navigation / F5 / toggle off).
    // Individual `folder_size` queries share the current generation so up to 3 folders can scan concurrently
    // without a single huge folder (like C:\Windows) starving small siblings.
    if req.method == "cancel_folder_size" {
        state.folder_size_gen.fetch_add(1, Ordering::SeqCst);
        let _ = proxy.send_event(UserEvent::RpcResponse {
            id: req.id,
            ok: true,
            payload: json!(null),
        });
        return;
    }

    if req.method == "folder_size" {
        let path = req.params["path"].as_str().unwrap_or("").to_string();
        let bypass_cache = req.params["bypass_cache"].as_bool().unwrap_or(false);
        let expected_gen = state.folder_size_gen.load(Ordering::SeqCst);
        let gen_ref = Arc::clone(&state.folder_size_gen);
        let req_id = req.id;
        state.folder_size_pool.spawn(move || {
            let res: Result<Value, String> = if is_virtual_path(&path)
                || !Path::new(&path).is_absolute()
                || path.starts_with(['\\', '/'])
            {
                Err("Размер недоступен для этой папки".into())
            } else {
                folder_size::measure_cached(Path::new(&path), bypass_cache, || {
                    gen_ref.load(Ordering::Relaxed) != expected_gen
                })
                .and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
            };
            let (ok, payload) = match res {
                Ok(v) => (true, v),
                Err(e) => (false, json!(e)),
            };
            let _ = proxy.send_event(UserEvent::RpcResponse {
                id: req_id,
                ok,
                payload,
            });
        });
        return;
    }

    let push_undo_and_notify = |state: &SharedState, proxy: &EventLoopProxy<UserEvent>, entry: undo::UndoEntry| {
        if let Ok(mut guard) = state.undo.lock() {
            guard.push(entry);
            let label = guard.peek_label().map(str::to_string);
            let _ = proxy.send_event(UserEvent::UndoState(label));
        }
    };

    let remap_tags_and_notify = |state: &SharedState, proxy: &EventLoopProxy<UserEvent>, pairs: &[(String, String)]| {
        if pairs.is_empty() {
            return;
        }
        if let Ok(mut guard) = state.tags.lock()
            && guard.remap_paths(pairs)
        {
            let _ = tags::save_tags(&guard);
            if let Ok(val) = serde_json::to_value(guard.to_public_state()) {
                let _ = proxy.send_event(UserEvent::TagsState(val));
            }
        }
    };

    let prune_tags_and_notify = |state: &SharedState, proxy: &EventLoopProxy<UserEvent>, paths: &[String]| {
        if paths.is_empty() {
            return;
        }
        if let Ok(mut guard) = state.tags.lock()
            && guard.prune_deleted_paths(paths)
        {
            let _ = tags::save_tags(&guard);
            if let Ok(val) = serde_json::to_value(guard.to_public_state()) {
                let _ = proxy.send_event(UserEvent::TagsState(val));
            }
        }
    };

    thread::spawn(move || {
        let _operation = operation;
        let result: Result<Value, String> = match req.method.as_str() {
            "bootstrap" => {
                let cfg = state.cfg.lock().map(|g| g.clone()).unwrap_or_default();
                let gd_status = state
                    .gdrive
                    .lock()
                    .map(|g| g.to_public_status())
                    .unwrap_or_default();
                let initial_path = resolve_initial_path(&cfg, gd_status.connected);
                record_active_dir(&state.active_dirs, &initial_path);

                let has_winrar = win_shell::has_winrar();
                let has_7zip_cli = archive::has_7zip_cli();
                let cloud_env = network::detect_cloud_environment_fast();
                let has_rclone = cloud_env.has_rclone;

                let payload = BootstrapPayload {
                    config: cfg,
                    config_path: config::config_path().to_string_lossy().into_owned(),
                    drives: fs_ops::list_drives_fast(),
                    system_folders: fs_ops::list_system_folders(),
                    user_home: fs_ops::get_user_home(),
                    installed_apps: win_shell::detect_installed_apps(),
                    has_winrar,
                    has_7zip_cli,
                    has_rar: has_winrar,
                    has_7z: has_7zip_cli,
                    has_rclone,
                    network_drives: Vec::new(), // loaded asynchronously by list_network_and_cloud
                    available_letters: network::available_drive_letters(),
                    cloud_env,
                    win_light_theme: network::detect_windows_light_theme(),
                    win_accent_hue: network::detect_windows_accent_hue(),
                    initial_path,
                    gdrive_status: gd_status,
                    updater_state: state.updater.get_state(),
                    default_fm_status: win_shell::get_default_file_manager_status(),
                    app_version: env!("CARGO_PKG_VERSION").to_string(),
                    tags_state: state
                        .tags
                        .lock()
                        .map(|g| g.to_public_state())
                        .unwrap_or_else(|_| tags::TagsStore::default().to_public_state()),
                    undo_label: state
                        .undo
                        .lock()
                        .ok()
                        .and_then(|g| g.peek_label().map(str::to_string)),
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
            "trash_list" => {
                stop_watcher(&state.watch);
                fs_ops::list_recycle_bin()
                    .and_then(|entries| serde_json::to_value(entries).map_err(|e| e.to_string()))
            }
            "trash_restore" => {
                let ids: Vec<String> = req.params["ids"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                fs_ops::restore_recycle_bin(&ids).map(|restored| json!({ "restored": restored }))
            }
            "trash_purge" => {
                let ids: Vec<String> = req.params["ids"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                fs_ops::purge_recycle_bin(&ids).map(|purged| json!({ "purged": purged }))
            }
            "trash_empty" => fs_ops::empty_recycle_bin().map(|purged| json!({ "purged": purged })),
            "open_url" => {
                let url = req.params["url"].as_str().unwrap_or("");
                win_shell::open_url(url).map(|_| json!(null))
            }
            "default_fm_status" => serde_json::to_value(win_shell::get_default_file_manager_status())
                .map_err(|e| e.to_string()),
            "set_default_file_manager" => {
                let enable = req.params["enable"].as_bool().unwrap_or(false);
                win_shell::set_default_file_manager(enable)
                    .and_then(|st| serde_json::to_value(st).map_err(|e| e.to_string()))
            }
            "search_dir" => {
                let path = req.params["path"].as_str().unwrap_or("");
                if path != "__PC__" && is_virtual_path(path) {
                    Ok(json!([]))
                } else {
                    let query = req.params["query"].as_str().unwrap_or("");
                    let show_hidden = req.params["show_hidden"].as_bool().unwrap_or(false);
                    let case_sensitive = req.params["case_sensitive"].as_bool().unwrap_or(false);
                    let my_gen = state.search_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    fs_ops::search_directory_cancelable(
                        path,
                        query,
                        show_hidden,
                        case_sensitive,
                        &state.search_gen,
                        my_gen,
                    )
                    .and_then(|res| serde_json::to_value(res).map_err(|e| e.to_string()))
                }
            }
            "export_config" => {
                let cfg = state.cfg.lock().map(|g| g.clone()).unwrap_or_default();
                config::export_config_to_file(&cfg).map(|p| json!({ "path": p }))
            }
            "import_config" => config::import_config_from_file().and_then(|opt| match opt {
                Some(new_cfg) => {
                    if let Ok(mut g) = state.cfg.lock() {
                        *g = new_cfg.clone();
                        config::save_config(&g)?;
                    }
                    serde_json::to_value(new_cfg).map_err(|e| e.to_string())
                }
                None => Ok(json!(null)),
            }),
            "reset_config" => {
                let def = config::RikaConfig::default();
                match state.cfg.lock() {
                    Ok(mut g) => {
                        *g = def.clone();
                        config::save_config(&g)
                            .and_then(|_| serde_json::to_value(def).map_err(|e| e.to_string()))
                    }
                    Err(_) => Err("Ошибка блокировки конфига".to_string()),
                }
            }
            "save_config" => match config::parse_and_migrate_value(req.params) {
                Ok(migrated) => match state.cfg.lock() {
                    Ok(mut g) => {
                        *g = migrated.config;
                        config::save_config(&g).map(|_| json!(null))
                    }
                    Err(_) => Err("Ошибка блокировки конфига".to_string()),
                },
                Err(e) => Err(format!("Некорректный конфиг: {e}")),
            },
            "unwatch" => {
                stop_watcher(&state.watch);
                Ok(json!(null))
            }
            "read_dir" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let show_hidden = req.params["show_hidden"].as_bool().unwrap_or(false);
                let watch = req.params["watch"].as_bool().unwrap_or(true);
                let force_refresh = req.params["force_refresh"].as_bool().unwrap_or(false);
                if force_refresh {
                    folder_size::clear_cache();
                }
                if let Some(tag_id) = path.strip_prefix(tags::TAG_PREFIX) {
                    if watch {
                        stop_watcher(&state.watch);
                        state.media_gen.fetch_add(1, Ordering::Relaxed);
                        state.folder_size_gen.fetch_add(1, Ordering::SeqCst);
                    }
                    let listing = state
                        .tags
                        .lock()
                        .map_err(|_| "Ошибка блокировки тегов".to_string())
                        .and_then(|g| g.list_entries_for_tag(tag_id));
                    listing.and_then(|d| serde_json::to_value(d).map_err(|e| e.to_string()))
                } else {
                    if watch {
                        update_watcher(&state.watch, &proxy, path);
                        state.media_gen.fetch_add(1, Ordering::Relaxed);
                        state.folder_size_gen.fetch_add(1, Ordering::SeqCst);
                    }
                    record_active_dir(&state.active_dirs, path);
                    fs_ops::read_directory(path, show_hidden)
                        .and_then(|d| serde_json::to_value(d).map_err(|e| e.to_string()))
                }
            }
            "read_preview" => {
                let path = req.params["path"].as_str().unwrap_or("");
                if is_virtual_path(path) {
                    Err("Предпросмотр недоступен для виртуальных путей".into())
                } else {
                    preview::read_file_preview(path)
                        .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
                }
            }
            "tags_get_state" => state
                .tags
                .lock()
                .map_err(|_| "Ошибка блокировки тегов".to_string())
                .and_then(|g| serde_json::to_value(g.to_public_state()).map_err(|e| e.to_string())),
            "tags_create" => (|| -> Result<Value, String> {
                let name = req.params["name"].as_str().unwrap_or("");
                let color = req.params["color"].as_str().unwrap_or("blue");
                let mut guard = state
                    .tags
                    .lock()
                    .map_err(|_| "Ошибка блокировки тегов".to_string())?;
                let tag = guard.create_tag(name, color)?;
                tags::save_tags(&guard)?;
                let pub_state = guard.to_public_state();
                if let Ok(v) = serde_json::to_value(&pub_state) {
                    let _ = proxy.send_event(UserEvent::TagsState(v));
                }
                Ok(json!({ "tag": tag, "state": pub_state }))
            })(),
            "tags_update" => (|| -> Result<Value, String> {
                let id = req.params["id"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("");
                let color = req.params["color"].as_str().unwrap_or("blue");
                let mut guard = state
                    .tags
                    .lock()
                    .map_err(|_| "Ошибка блокировки тегов".to_string())?;
                let tag = guard.update_tag(id, name, color)?;
                tags::save_tags(&guard)?;
                let pub_state = guard.to_public_state();
                if let Ok(v) = serde_json::to_value(&pub_state) {
                    let _ = proxy.send_event(UserEvent::TagsState(v));
                }
                Ok(json!({ "tag": tag, "state": pub_state }))
            })(),
            "tags_delete" => (|| -> Result<Value, String> {
                let id = req.params["id"].as_str().unwrap_or("");
                let mut guard = state
                    .tags
                    .lock()
                    .map_err(|_| "Ошибка блокировки тегов".to_string())?;
                guard.delete_tag(id)?;
                tags::save_tags(&guard)?;
                let pub_state = guard.to_public_state();
                if let Ok(v) = serde_json::to_value(&pub_state) {
                    let _ = proxy.send_event(UserEvent::TagsState(v));
                }
                Ok(json!({ "state": pub_state }))
            })(),
            "tags_set_items" => (|| -> Result<Value, String> {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let tag_id = req.params["tag_id"].as_str().unwrap_or("");
                let assign = req.params["assign"].as_bool().unwrap_or(true);
                let mut guard = state
                    .tags
                    .lock()
                    .map_err(|_| "Ошибка блокировки тегов".to_string())?;
                let changed = guard.set_items_tag(&paths, tag_id, assign)?;
                tags::save_tags(&guard)?;
                let pub_state = guard.to_public_state();
                if let Ok(v) = serde_json::to_value(&pub_state) {
                    let _ = proxy.send_event(UserEvent::TagsState(v));
                }
                Ok(json!({ "changed": changed, "state": pub_state }))
            })(),
            "undo_status" => {
                let (len, label) = state
                    .undo
                    .lock()
                    .map(|g| (g.len(), g.peek_label().map(str::to_string)))
                    .unwrap_or((0, None));
                Ok(json!({ "count": len, "label": label }))
            }
            "undo_last_action" => (|| -> Result<Value, String> {
                let entry = state
                    .undo
                    .lock()
                    .map_err(|_| "Ошибка блокировки истории отмены".to_string())?
                    .pop();
                let Some(entry) = entry else {
                    return Err("Нечего отменять".into());
                };
                let next_label = state
                    .undo
                    .lock()
                    .ok()
                    .and_then(|g| g.peek_label().map(str::to_string));
                let _ = proxy.send_event(UserEvent::UndoState(next_label.clone()));

                let outcome = undo::execute_undo(entry)?;
                folder_size::invalidate_paths(&outcome.affected_paths);
                remap_tags_and_notify(&state, &proxy, &outcome.tag_remaps);
                Ok(json!({
                    "label": outcome.label,
                    "restored_paths": outcome.restored_paths,
                    "affected_paths": outcome.affected_paths,
                    "next_undo_label": next_label,
                }))
            })(),
            "analyze_properties" => {
                let path = req.params["path"].as_str().unwrap_or("");
                if is_virtual_path(path) {
                    Err("Анализ свойств недоступен для виртуальных путей".into())
                } else {
                    let sha = req.params["sha256"].as_bool().unwrap_or(false);
                    let scope = req.params["scope"].as_str().unwrap_or("modal");
                    let scan_gen = if scope == "preview" {
                        &state.props_preview_gen
                    } else {
                        &state.props_modal_gen
                    };
                    let my_gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    analytics::analyze_properties_cancelable(path, sha, Some((scan_gen, my_gen)))
                        .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
                }
            }
            "cancel_properties_scan" => {
                let scope = req.params["scope"].as_str().unwrap_or("all");
                if scope == "preview" || scope == "all" {
                    state.props_preview_gen.fetch_add(1, Ordering::SeqCst);
                }
                if scope == "modal" || scope == "all" {
                    state.props_modal_gen.fetch_add(1, Ordering::SeqCst);
                }
                Ok(json!(null))
            }
            "compute_sha256" => {
                let path = req.params["path"].as_str().unwrap_or("");
                analytics::compute_sha256(Path::new(path)).map(|h| json!({ "sha256": h }))
            }
            "create_folder" => {
                let parent = req.params["parent"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("Новая папка");
                let res = fs_ops::create_folder(parent, name);
                if let Ok(ref created) = res {
                    folder_size::invalidate_paths(&[created.clone()]);
                    push_undo_and_notify(
                        &state,
                        &proxy,
                        undo::UndoEntry::Created {
                            path: created.clone(),
                            is_dir: true,
                            label: format!("Создание папки «{}»", first_item_label(std::slice::from_ref(created))),
                        },
                    );
                }
                res.map(|p| json!({ "path": p }))
            }
            "create_file" => {
                let parent = req.params["parent"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("Новый файл.txt");
                let content = req.params["content"].as_str().unwrap_or("");
                let res = fs_ops::create_file(parent, name, content);
                if let Ok(ref created) = res {
                    folder_size::invalidate_paths(&[created.clone()]);
                    push_undo_and_notify(
                        &state,
                        &proxy,
                        undo::UndoEntry::Created {
                            path: created.clone(),
                            is_dir: false,
                            label: format!("Создание файла «{}»", first_item_label(std::slice::from_ref(created))),
                        },
                    );
                }
                res.map(|p| json!({ "path": p }))
            }
            "rename_item" => {
                let old_path = req.params["path"].as_str().unwrap_or("");
                let new_name = req.params["new_name"].as_str().unwrap_or("");
                let res = fs_ops::rename_item(old_path, new_name);
                if let Ok(ref new_path) = res {
                    let pair = vec![(old_path.to_string(), new_path.clone())];
                    folder_size::invalidate_paths(&[old_path.to_string(), new_path.clone()]);
                    remap_tags_and_notify(&state, &proxy, &pair);
                    push_undo_and_notify(
                        &state,
                        &proxy,
                        undo::UndoEntry::Renamed {
                            pairs: pair,
                            label: format!("Переименование «{new_name}»"),
                        },
                    );
                }
                res.map(|p| json!({ "path": p }))
            }
            "rename_batch" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let base = req.params["base"].as_str().unwrap_or("");
                let res = fs_ops::rename_batch(&paths, base);
                if let Ok(ref new_paths) = res {
                    let pairs: Vec<(String, String)> = paths
                        .iter()
                        .zip(new_paths.iter())
                        .map(|(old_p, new_p)| (old_p.clone(), new_p.to_string_lossy().into_owned()))
                        .collect();
                    let mut inv: Vec<String> = paths.clone();
                    inv.extend(pairs.iter().map(|(_, n)| n.clone()));
                    folder_size::invalidate_paths(&inv);
                    remap_tags_and_notify(&state, &proxy, &pairs);
                    push_undo_and_notify(
                        &state,
                        &proxy,
                        undo::UndoEntry::Renamed {
                            pairs,
                            label: format!("Массовое переименование ({})", new_paths.len()),
                        },
                    );
                }
                res.map(|paths| json!({ "paths": paths }))
            }
            "delete_items" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let deleted_at_sec = chrono::Utc::now().timestamp();
                let prev_watched = prepare_for_delete(&state, &paths);
                let res = delete_ops::delete_to_trash_checked(&paths);
                resume_after_delete(&state, &proxy, prev_watched, &paths);
                if let Ok(ref del_res) = res {
                    folder_size::invalidate_paths(&paths);
                    if del_res.deleted > 0 {
                        let failed_set: std::collections::HashSet<String> = del_res
                            .failed
                            .iter()
                            .map(|f| fs_ops::normalize_path_key_raw(Path::new(&f.path)))
                            .chain(
                                del_res
                                    .needs_permanent_confirm
                                    .iter()
                                    .map(|p| fs_ops::normalize_path_key_raw(Path::new(p))),
                            )
                            .collect();
                        let trashed_paths: Vec<String> = paths
                            .iter()
                            .filter(|p| !failed_set.contains(&fs_ops::normalize_path_key_raw(Path::new(p))))
                            .cloned()
                            .collect();
                        if !trashed_paths.is_empty() {
                            let label = if trashed_paths.len() == 1 {
                                format!("Удаление «{}»", first_item_label(&trashed_paths))
                            } else {
                                format!("Удаление ({})", trashed_paths.len())
                            };
                            push_undo_and_notify(
                                &state,
                                &proxy,
                                undo::UndoEntry::Trashed {
                                    paths: trashed_paths,
                                    deleted_at_sec,
                                    label,
                                },
                            );
                        }
                    }
                }
                res.and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
            }
            "delete_items_permanent" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let prev_watched = prepare_for_delete(&state, &paths);
                let res = delete_ops::delete_permanently(&paths);
                resume_after_delete(&state, &proxy, prev_watched, &paths);
                if let Ok(ref del_res) = res
                    && del_res.deleted > 0
                {
                    folder_size::invalidate_paths(&paths);
                    let failed_set: std::collections::HashSet<String> = del_res
                        .failed
                        .iter()
                        .map(|f| fs_ops::normalize_path_key_raw(Path::new(&f.path)))
                        .collect();
                    let removed: Vec<String> = paths
                        .iter()
                        .filter(|p| !failed_set.contains(&fs_ops::normalize_path_key_raw(Path::new(p))))
                        .cloned()
                        .collect();
                    prune_tags_and_notify(&state, &proxy, &removed);
                }
                res.and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
            }
            "check_transfer_conflicts" => {
                let sources: Vec<String> =
                    serde_json::from_value(req.params["sources"].clone()).unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                let is_move = req.params["is_move"].as_bool().unwrap_or(false);
                fs_ops::check_transfer_conflicts(&sources, target_dir, is_move)
                    .and_then(|list| serde_json::to_value(list).map_err(|e| e.to_string()))
            }
            "copy_or_move" => {
                let sources: Vec<String> =
                    serde_json::from_value(req.params["sources"].clone()).unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                let is_move = req.params["is_move"].as_bool().unwrap_or(false);
                let conflict_resolutions: std::collections::HashMap<String, fs_ops::ConflictPolicy> =
                    serde_json::from_value(req.params["conflict_resolutions"].clone())
                        .unwrap_or_default();
                let default_policy: fs_ops::ConflictPolicy =
                    serde_json::from_value(req.params["default_policy"].clone())
                        .unwrap_or(fs_ops::ConflictPolicy::KeepBoth);
                let title = if is_move { "Перемещение" } else { "Копирование" };
                let kind = if is_move { "move" } else { "copy" };
                let initial_detail = first_item_label(&sources);
                let mut em = OpProgressEmitter::start(
                    proxy.clone(),
                    kind,
                    title,
                    &initial_detail,
                    Some(0),
                );
                let res = fs_ops::copy_or_move_items_with_policy(
                    &sources,
                    target_dir,
                    is_move,
                    &conflict_resolutions,
                    default_policy,
                    |tp| em.update_transfer(tp),
                );
                match &res {
                    Ok(outcome) => {
                        let done_txt = if outcome.created.is_empty() && outcome.skipped > 0 {
                            format!("Пропущено: {}", outcome.skipped)
                        } else if outcome.created.len() == 1 {
                            Path::new(&outcome.created[0])
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "Готово".into())
                        } else {
                            format!("Готово · {} эл.", outcome.created.len())
                        };
                        em.finish_ok(&done_txt);

                        let mut inv = sources.clone();
                        inv.push(target_dir.to_string());
                        inv.extend(outcome.created.iter().cloned());
                        folder_size::invalidate_paths(&inv);

                        if is_move && !outcome.moved_pairs.is_empty() {
                            remap_tags_and_notify(&state, &proxy, &outcome.moved_pairs);
                            let label = if outcome.moved_pairs.len() == 1 {
                                format!("Перемещение «{}»", first_item_label(&outcome.created))
                            } else {
                                format!("Перемещение ({})", outcome.moved_pairs.len())
                            };
                            push_undo_and_notify(
                                &state,
                                &proxy,
                                undo::UndoEntry::Moved {
                                    pairs: outcome.moved_pairs.clone(),
                                    label,
                                },
                            );
                        } else if !is_move && !outcome.created.is_empty() && outcome.replaced_count == 0 {
                            let label = if outcome.created.len() == 1 {
                                format!("Копирование «{}»", first_item_label(&outcome.created))
                            } else {
                                format!("Копирование ({})", outcome.created.len())
                            };
                            push_undo_and_notify(
                                &state,
                                &proxy,
                                undo::UndoEntry::Copied {
                                    paths: outcome.created.clone(),
                                    label,
                                },
                            );
                        }
                    }
                    Err(e) => em.finish_err(e),
                }
                res.map(|outcome| {
                    json!({
                        "created": outcome.created,
                        "skipped": outcome.skipped,
                        "replaced_count": outcome.replaced_count,
                    })
                })
            }
            "duplicate_items" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let initial_detail = first_item_label(&paths);
                let mut em = OpProgressEmitter::start(
                    proxy.clone(),
                    "copy",
                    "Дублирование",
                    &initial_detail,
                    Some(0),
                );
                let res = fs_ops::duplicate_items_with_progress(&paths, |tp| {
                    em.update_transfer(tp);
                });
                match &res {
                    Ok(created) => {
                        em.finish_ok(&format!("Создано копий: {}", created.len()));
                        folder_size::invalidate_paths(created);
                        if !created.is_empty() {
                            push_undo_and_notify(
                                &state,
                                &proxy,
                                undo::UndoEntry::Copied {
                                    paths: created.clone(),
                                    label: format!("Дублирование ({})", created.len()),
                                },
                            );
                        }
                    }
                    Err(e) => em.finish_err(e),
                }
                res.map(|created| json!({ "created": created }))
            }
            "move_to_new_folder" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let parent = req.params["parent"].as_str().unwrap_or("");
                let initial_detail = first_item_label(&paths);
                let mut em = OpProgressEmitter::start(
                    proxy.clone(),
                    "move",
                    "Перемещение в папку",
                    &initial_detail,
                    Some(0),
                );
                let res = fs_ops::move_to_new_folder_with_progress(&paths, parent, |tp| {
                    em.update_transfer(tp);
                });
                let folder_res = res.as_ref().map(|(f, _)| f.clone()).map_err(Clone::clone);
                em.finish_path_result(&folder_res);
                if let Ok((ref folder, ref moved_pairs)) = res {
                    let mut inv = paths.clone();
                    inv.push(folder.clone());
                    folder_size::invalidate_paths(&inv);
                    remap_tags_and_notify(&state, &proxy, moved_pairs);
                    if !moved_pairs.is_empty() {
                        push_undo_and_notify(
                            &state,
                            &proxy,
                            undo::UndoEntry::MovedToNewFolder {
                                folder: folder.clone(),
                                pairs: moved_pairs.clone(),
                                label: format!(
                                    "Перемещение в «{}»",
                                    first_item_label(std::slice::from_ref(folder))
                                ),
                            },
                        );
                    }
                }
                res.map(|(folder, _)| json!({ "folder": folder }))
            }
            "compress_zip" | "compress_7z" | "compress_rar" => {
                let sources: Vec<String> =
                    serde_json::from_value(req.params["sources"].clone()).unwrap_or_default();
                let target_dir = req.params["target_dir"].as_str().unwrap_or("");
                let title = match req.method.as_str() {
                    "compress_zip" => "Упаковка в ZIP",
                    "compress_7z" => "Упаковка в 7Z",
                    _ => "Упаковка в RAR",
                };
                let initial_detail = first_item_label(&sources);
                let mut em = OpProgressEmitter::start(
                    proxy.clone(),
                    "compress",
                    title,
                    &initial_detail,
                    Some(0),
                );
                let res = match req.method.as_str() {
                    "compress_zip" => {
                        archive::compress_zip_with_progress(&sources, target_dir, |ap| {
                            em.update_archive(ap);
                        })
                    }
                    "compress_7z" => {
                        archive::compress_7z_with_progress(&sources, target_dir, |ap| {
                            em.update_archive(ap);
                        })
                    }
                    _ => archive::compress_rar_with_progress(&sources, target_dir, |ap| {
                        em.update_archive(ap);
                    }),
                };
                em.finish_path_result(&res);
                res.map(|p| json!({ "path": p }))
            }
            "extract_archive" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let into_subfolder = req.params["into_subfolder"].as_bool().unwrap_or(true);
                let arc_name = Path::new(path)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut em = OpProgressEmitter::start(
                    proxy.clone(),
                    "extract",
                    "Распаковка архива",
                    &arc_name,
                    Some(0),
                );
                let res = archive::extract_archive_with_progress(path, into_subfolder, |ap| {
                    em.update_archive(ap);
                });
                em.finish_path_result(&res);
                if let Ok(ref extracted) = res {
                    folder_size::invalidate_paths(&[extracted.clone(), path.to_string()]);
                }
                res.map(|p| json!({ "path": p }))
            }
            "open_item" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let siblings: Option<Vec<String>> = req
                    .params
                    .get("sibling_paths")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                win_shell::open_item_with_siblings(path, siblings.as_deref()).map(|_| json!(null))
            }
            "list_open_with" => {
                let path = req.params["path"].as_str().unwrap_or("");
                shell_actions::list_open_with_apps(path)
                    .and_then(|apps| serde_json::to_value(apps).map_err(|e| e.to_string()))
            }
            "launch_open_with" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let exe_path = req.params["exe_path"]
                    .as_str()
                    .or_else(|| req.params["exe"].as_str())
                    .unwrap_or("");
                let command = req.params["command"].as_str().unwrap_or("");
                shell_actions::launch_open_with_app(path, exe_path, command).map(|_| json!(null))
            }
            "open_with_dialog" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let hwnd = state.hwnd.load(Ordering::SeqCst);
                shell_actions::open_with_system_dialog(hwnd, path).map(|_| json!(null))
            }
            "open_with_app" => {
                let exe = req.params["exe"]
                    .as_str()
                    .or_else(|| req.params["exe_path"].as_str())
                    .unwrap_or("");
                let path = req.params["path"].as_str().unwrap_or("");
                let command = req.params["command"].as_str().unwrap_or("");
                shell_actions::launch_open_with_app(path, exe, command).map(|_| json!(null))
            }
            "run_as_admin" => {
                let path = req.params["path"].as_str().unwrap_or("");
                shell_actions::run_as_admin(path).map(|_| json!(null))
            }
            "open_in_terminal" => {
                let path = req.params["path"].as_str().unwrap_or("");
                win_shell::open_in_terminal(path).map(|_| json!(null))
            }
            "open_terminal_as_admin" => {
                let path = req.params["path"].as_str().unwrap_or("");
                shell_actions::open_terminal_as_admin(path).map(|_| json!(null))
            }
            "run_quick_command" => {
                let command = req.params["command"].as_str().unwrap_or("");
                let dir = req.params["dir"].as_str().unwrap_or("");
                win_shell::run_quick_command(command, dir)
                    .and_then(|res| serde_json::to_value(res).map_err(|e| e.to_string()))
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
                shell_actions::open_new_rika_window(path).map(|_| json!(null))
            }
            "show_drive_properties" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let hwnd = state.hwnd.load(Ordering::SeqCst);
                shell_actions::show_drive_properties(hwnd, path).map(|_| json!(null))
            }
            "format_drive_dialog" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let hwnd = state.hwnd.load(Ordering::SeqCst);
                shell_actions::open_format_drive_dialog(hwnd, path).map(|_| json!(null))
            }
            "rename_volume_label" => {
                let path = req.params["path"].as_str().unwrap_or("");
                let label = req.params["label"].as_str().unwrap_or("");
                shell_actions::rename_volume_label(path, label).map(|_| json!(null))
            }
            "eject_drive" => {
                let path = req.params["path"].as_str().unwrap_or("");
                shell_actions::eject_drive(path).map(|_| json!(null))
            }
            "clipboard_set_text" => {
                let text = req.params["text"].as_str().unwrap_or("");
                win_shell::clipboard_set_text(text).map(|_| json!(null))
            }
            "clipboard_set_files" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let is_cut = req.params["is_cut"].as_bool().unwrap_or(false);
                win_shell::clipboard_set_files(&paths, is_cut).map(|_| json!(null))
            }
            "clipboard_get_files" => win_shell::clipboard_get_files()
                .and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
            "clipboard_clear" => win_shell::clipboard_clear().map(|_| json!(null)),
            "pick_bg_photo" => Ok(json!({ "path": win_shell::pick_background_photo() })),

            // Google Drive IPC (DPAPI encrypted, returns sanitized GDrivePublicStatus only)
            "gdrive_status" => {
                let status = state
                    .gdrive
                    .lock()
                    .map(|g| g.to_public_status())
                    .unwrap_or_default();
                serde_json::to_value(status).map_err(|e| e.to_string())
            }
            "gdrive_connect_token" => {
                let token = req.params["token"].as_str().unwrap_or("");
                gdrive::connect_with_access_token(token).and_then(|auth| {
                    let public = auth.to_public_status();
                    if let Ok(mut g) = state.gdrive.lock() {
                        *g = auth;
                        gdrive::save_credentials(&g)?;
                    }
                    serde_json::to_value(public).map_err(|e| e.to_string())
                })
            }
            "gdrive_connect_oauth" => {
                let cid = req.params["client_id"].as_str().unwrap_or("");
                let csec = req.params["client_secret"].as_str().unwrap_or("");
                gdrive::connect_with_oauth(cid, csec).and_then(|auth| {
                    let public = auth.to_public_status();
                    if let Ok(mut g) = state.gdrive.lock() {
                        *g = auth;
                        gdrive::save_credentials(&g)?;
                    }
                    serde_json::to_value(public).map_err(|e| e.to_string())
                })
            }
            "gdrive_disconnect" => {
                let def = gdrive::GDriveAuthConfig::default();
                let public = def.to_public_status();
                if let Ok(mut g) = state.gdrive.lock() {
                    *g = def;
                    let _ = gdrive::clear_credentials();
                }
                serde_json::to_value(public).map_err(|e| e.to_string())
            }
            "gdrive_list" => {
                stop_watcher(&state.watch);
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let search_q = req.params["query"].as_str();
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::list_folder(&mut auth, folder_id, search_q);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.and_then(|l| serde_json::to_value(l).map_err(|e| e.to_string()))
            }
            "gdrive_upload" => {
                let paths: Vec<String> =
                    serde_json::from_value(req.params["paths"].clone()).unwrap_or_default();
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::upload_items(&mut auth, &paths, folder_id);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|count| json!({ "count": count }))
            }
            "gdrive_pick_and_upload" => {
                let folder_id = req.params["folder_id"].as_str().unwrap_or("root");
                let paths = gdrive::pick_files_to_upload();
                if paths.is_empty() {
                    Ok(json!({ "count": 0 }))
                } else {
                    let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                    let res = gdrive::upload_items(&mut auth, &paths, folder_id);
                    if res.is_ok() {
                        commit_gdrive_update(&state.gdrive, auth);
                    }
                    res.map(|count| json!({ "count": count }))
                }
            }
            "gdrive_download" => {
                let file_id = req.params["file_id"].as_str().unwrap_or("");
                let name = req.params["name"].as_str().unwrap_or("file");
                let mime_type = req.params["mime_type"].as_str().unwrap_or("");
                let dest_dir = req.params["dest_dir"].as_str();
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::download_file(&mut auth, file_id, name, mime_type, dest_dir);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|p| json!({ "path": p }))
            }
            "gdrive_create_folder" => {
                let parent_id = req.params["parent_id"].as_str().unwrap_or("root");
                let name = req.params["name"].as_str().unwrap_or("Новая папка");
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::create_folder(&mut auth, parent_id, name);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|id| json!({ "id": id }))
            }
            "gdrive_rename" => {
                let file_id = req.params["file_id"].as_str().unwrap_or("");
                let new_name = req.params["new_name"].as_str().unwrap_or("");
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::rename_item(&mut auth, file_id, new_name);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|_| json!(null))
            }
            "gdrive_move" => {
                let file_id = req.params["file_id"].as_str().unwrap_or("");
                let target_folder_id = req.params["target_folder_id"].as_str().unwrap_or("root");
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::move_file(&mut auth, file_id, target_folder_id);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|_| json!(null))
            }
            "gdrive_delete" => {
                let ids: Vec<String> =
                    serde_json::from_value(req.params["ids"].clone()).unwrap_or_default();
                let mut auth = state.gdrive.lock().map(|g| g.clone()).unwrap_or_default();
                let res = gdrive::delete_items(&mut auth, &ids);
                if res.is_ok() {
                    commit_gdrive_update(&state.gdrive, auth);
                }
                res.map(|count| json!({ "count": count }))
            }

            // GitHub Releases Auto-Updater IPC
            "updater_get_state" => {
                serde_json::to_value(state.updater.get_state()).map_err(|e| e.to_string())
            }
            "updater_check" => {
                let manual = req.params["manual"].as_bool().unwrap_or(true);
                state
                    .updater
                    .check_for_updates(manual)
                    .and_then(|st| serde_json::to_value(st).map_err(|e| e.to_string()))
            }
            "updater_download" => state
                .updater
                .download_update()
                .and_then(|st| serde_json::to_value(st).map_err(|e| e.to_string())),
            "updater_cancel" => {
                serde_json::to_value(state.updater.cancel_download()).map_err(|e| e.to_string())
            }
            "updater_install" => state.updater.install_update().map(|should_exit| {
                if should_exit {
                    let exit_proxy = proxy.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(150));
                        let _ = exit_proxy.send_event(UserEvent::ExitApp);
                    });
                }
                json!({ "restarting": should_exit })
            }),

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

fn spawn_update_scheduler(
    cfg_state: Arc<Mutex<config::RikaConfig>>,
    updater_mgr: Arc<updater::UpdaterManager>,
) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(12));
        loop {
            let (auto_check, auto_download) = cfg_state
                .lock()
                .map(|g| (g.auto_check_updates, g.auto_download_updates))
                .unwrap_or((true, false));

            if auto_check
                && let Ok(st) = updater_mgr.check_for_updates(false)
                && st.status == "available"
                && auto_download
                && st.can_self_update
            {
                let _ = updater_mgr.download_update();
            }

            thread::sleep(Duration::from_secs(4 * 60 * 60));
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
enum CloseAction {
    Background,
    Exit,
}

fn close_action(
    event: &Event<'_, UserEvent>,
    busy: bool,
    tray_on_busy: bool,
) -> Option<CloseAction> {
    match event {
        // Explicit shutdown (e.g. updater restart or tray Exit when idle) is not a request to hide.
        Event::UserEvent(UserEvent::ExitApp) => return Some(CloseAction::Exit),
        Event::UserEvent(UserEvent::Tray(tray::Action::ForceExit)) => {
            return Some(if busy {
                CloseAction::Background
            } else {
                CloseAction::Exit
            });
        }
        Event::UserEvent(UserEvent::WindowAction(action)) if action == "win_to_tray" => {
            return Some(CloseAction::Background);
        }
        Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } => {}
        Event::UserEvent(UserEvent::WindowAction(action)) if action == "win_close" => {}
        _ => return None,
    }
    Some(if busy && tray_on_busy {
        CloseAction::Background
    } else {
        CloseAction::Exit
    })
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let (loaded_cfg, legacy_gdrive_json) = config::load_config();
    let loaded_gdrive = match legacy_gdrive_json {
        Some(v) => gdrive::migrate_legacy_credentials(v),
        None => gdrive::load_credentials(),
    };

    let cfg_state = Arc::new(Mutex::new(loaded_cfg));
    let gdrive_state = Arc::new(Mutex::new(loaded_gdrive));
    let tags_state = Arc::new(Mutex::new(tags::load_tags()));
    let undo_state = Arc::new(Mutex::new(undo::UndoStack::default()));
    let watch_state = Arc::new(Mutex::new(DirWatchState {
        watcher: None,
        watched_path: String::new(),
        generation: Arc::new(AtomicU64::new(0)),
    }));
    let active_dirs = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let folder_size_pool = Arc::new(
        rayon::ThreadPoolBuilder::new()
            .num_threads(3)
            .thread_name(|i| format!("rika-fsize-{i}"))
            .build()
            .map_err(std::io::Error::other)?,
    );

    let updater_proxy = proxy.clone();
    let updater_mgr = Arc::new(updater::UpdaterManager::new(Arc::new(move |st| {
        if let Ok(val) = serde_json::to_value(st) {
            let _ = updater_proxy.send_event(UserEvent::UpdaterState(val));
        }
    })));

    spawn_update_scheduler(Arc::clone(&cfg_state), Arc::clone(&updater_mgr));

    let shared_state = SharedState {
        cfg: Arc::clone(&cfg_state),
        gdrive: Arc::clone(&gdrive_state),
        tags: Arc::clone(&tags_state),
        undo: Arc::clone(&undo_state),
        watch: Arc::clone(&watch_state),
        active_dirs: Arc::clone(&active_dirs),
        updater: Arc::clone(&updater_mgr),
        search_gen: Arc::new(AtomicU64::new(0)),
        props_modal_gen: Arc::new(AtomicU64::new(0)),
        props_preview_gen: Arc::new(AtomicU64::new(0)),
        folder_size_gen: Arc::new(AtomicU64::new(0)),
        media_gen: Arc::new(AtomicU64::new(0)),
        folder_size_pool,
        hwnd: Arc::new(AtomicIsize::new(0)),
    };

    let mut win_builder = WindowBuilder::new()
        .with_title("Rika")
        .with_inner_size(LogicalSize::new(1320.0, 820.0))
        .with_min_inner_size(LogicalSize::new(920.0, 580.0))
        .with_decorations(false);

    let (small_icon, taskbar_icon) = load_window_icons();
    if let Some(icon) = small_icon {
        win_builder = win_builder.with_window_icon(Some(icon));
    }
    #[cfg(target_os = "windows")]
    if let Some(icon) = taskbar_icon {
        use tao::platform::windows::WindowBuilderExtWindows;
        win_builder = win_builder.with_taskbar_icon(Some(icon));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = taskbar_icon;

    let window = win_builder.build(&event_loop).expect("Failed to create window");
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        let hwnd = window.hwnd();
        shared_state.hwnd.store(hwnd, Ordering::SeqCst);
        win_shell::set_clipboard_owner_hwnd(hwnd);
    }

    let wv_data_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rika")
        .join("WebView2");
    let _ = std::fs::create_dir_all(&wv_data_dir);
    let mut web_context = WebContext::new(Some(wv_data_dir));

    let proto_cfg = Arc::clone(&cfg_state);
    let proto_dirs = Arc::clone(&active_dirs);
    let proto_media_gen = Arc::clone(&shared_state.media_gen);
    let ops_proxy = proxy.clone();
    let operations = background::Operations::with_observer(move |active_count| {
        let _ = ops_proxy.send_event(UserEvent::BackgroundOpsChanged(active_count));
    });
    let ipc_operations = operations.clone();
    let ipc_proxy = proxy.clone();
    let dnd_proxy = proxy.clone();
    let last_dnd_over = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));
    let native_drag_active = Arc::new(AtomicBool::new(false));
    let drag_watch_gen = Arc::new(AtomicU64::new(0));
    let dnd_self_flag = Arc::clone(&native_drag_active);

    let mut webview_builder = WebViewBuilder::with_web_context(&mut web_context)
        .with_background_color((20, 19, 26, 255));
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        webview_builder = webview_builder.with_browser_accelerator_keys(false);
    }
    // Bound concurrent extractions without competing with Rayon directory scans.
    let media_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .thread_name(|i| format!("rika-media-{i}"))
        .build()
        .map_err(std::io::Error::other)?;
    let webview = webview_builder
        .with_asynchronous_custom_protocol("rika".into(), move |_id, request, responder| {
            dispatch_custom_protocol(
                &media_pool,
                request,
                &proto_cfg,
                &proto_dirs,
                &proto_media_gen,
                move |resp| {
                    responder.respond(resp);
                },
            );
        })
        .with_ipc_handler(move |msg| {
            if let Ok(req) = serde_json::from_str::<RpcIncoming>(msg.body()) {
                // Register before queueing: Alt+F4 can beat the worker's first progress event.
                let operation = ipc_operations.track(&req.method);
                let _ = ipc_proxy.send_event(UserEvent::RpcRequest(req, operation));
            }
        })
        .with_drag_drop_handler(move |ev| {
            // Suppress self-drop overlay while dragging files OUT of Rika via Windows OLE
            if dnd_self_flag.load(Ordering::SeqCst) {
                return true;
            }
            match ev {
                DragDropEvent::Enter { paths, position } => {
                    let ps = paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                        kind: "enter".into(),
                        paths: ps,
                        x: position.0,
                        y: position.1,
                    });
                }
                DragDropEvent::Over { position } => {
                    // Throttle Over events to <= 10 Hz so WebView isn't flooded per mouse pixel
                    let should_emit = last_dnd_over
                        .lock()
                        .map(|mut t| {
                            if t.elapsed() >= Duration::from_millis(100) {
                                *t = Instant::now();
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if should_emit {
                        let _ = dnd_proxy.send_event(UserEvent::OsDragDrop {
                            kind: "over".into(),
                            paths: Vec::new(),
                            x: position.0,
                            y: position.1,
                        });
                    }
                }
                DragDropEvent::Drop { paths, position } => {
                    let ps = paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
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
        .with_back_forward_navigation_gestures(false)
        .with_navigation_handler(|url| {
            url.starts_with("http://rika.localhost/") || url.starts_with("rika://")
        })
        .with_url("http://rika.localhost/")
        .build(&window)?;

    let mut tray_icon: Option<tray::Icon> = None;
    let mut exit_when_done = false;
    let mut bg_idle_gen: u64 = 0;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let tray_on_busy = shared_state
            .cfg
            .lock()
            .map(|g| g.tray_on_close_while_busy)
            .unwrap_or(true);
        let active_ops = operations.count();

        match close_action(&event, active_ops > 0, tray_on_busy) {
            Some(CloseAction::Background) => {
                if tray_icon.is_none() {
                    let mut icon = tray::Icon::add(&window, &proxy, active_ops);
                    if let Some(ref mut ic) = icon {
                        window.set_visible(false);
                        if active_ops > 0 {
                            ic.show_balloon(
                                "Rika работает в фоне",
                                "Операции продолжаются. Нажмите на иконку в трее, чтобы вернуть окно.",
                                false,
                            );
                        } else {
                            ic.show_balloon(
                                "Rika свёрнута в трей",
                                "Нажмите на иконку в трее, чтобы снова открыть окно.",
                                false,
                            );
                        }
                        tray_icon = icon;
                    } else {
                        // Explorer or the notification area may not be available.
                        window.set_minimized(true);
                    }
                }
                return;
            }
            Some(CloseAction::Exit) => {
                drop(tray_icon.take());
                stop_watcher(&shared_state.watch);
                network::cleanup_rclone_mounts();
                *control_flow = ControlFlow::Exit;
                return;
            }
            None => {}
        }

        match event {
            Event::UserEvent(UserEvent::Tray(tray::Action::Restore)) => {
                exit_when_done = false;
                if tray_icon.take().is_some() {
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.set_focus();
                    let _ = webview.focus();
                }
            }
            Event::UserEvent(UserEvent::Tray(tray::Action::ToggleExitWhenDone)) => {
                exit_when_done = !exit_when_done;
                if let Some(ref mut icon) = tray_icon {
                    let msg = if exit_when_done {
                        "Rika автоматически закроется после завершения текущих операций."
                    } else {
                        "Автоматический выход после операций отменён."
                    };
                    icon.show_balloon("Rika — фоновый режим", msg, false);
                }
            }
            Event::UserEvent(UserEvent::Tray(tray::Action::Menu)) => {
                if let Some(icon) = &tray_icon
                    && let Some(action) = icon.menu(operations.busy(), exit_when_done)
                {
                    let _ = proxy.send_event(action);
                }
            }
            Event::UserEvent(UserEvent::BackgroundOpsChanged(count)) => {
                if let Some(ref mut icon) = tray_icon {
                    if count > 0 {
                        bg_idle_gen = bg_idle_gen.wrapping_add(1);
                        icon.set_tooltip(&format!("Rika — выполняется в фоне ({count})"));
                    } else {
                        icon.set_tooltip("Rika — операции завершены");
                        bg_idle_gen = bg_idle_gen.wrapping_add(1);
                        let ticket = bg_idle_gen;
                        let idle_proxy = proxy.clone();
                        // Debounce 1.2s so sequential batch operations (e.g. multi-archive extract)
                        // do not trigger premature idle notifications or auto-exit between items.
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(1200));
                            let _ = idle_proxy.send_event(UserEvent::BackgroundIdleCheck(ticket));
                        });
                    }
                }
            }
            Event::UserEvent(UserEvent::BackgroundIdleCheck(ticket)) => {
                if ticket == bg_idle_gen && !operations.busy() && tray_icon.is_some() {
                    if exit_when_done {
                        drop(tray_icon.take());
                        stop_watcher(&shared_state.watch);
                        network::cleanup_rclone_mounts();
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                    if let Some(ref mut icon) = tray_icon {
                        icon.show_balloon(
                            "Rika — готово",
                            "Все фоновые операции завершены. Нажмите на иконку, чтобы открыть окно.",
                            false,
                        );
                    }
                }
            }
            Event::UserEvent(UserEvent::TagsState(val)) => {
                let payload = val.to_string();
                let script = format!("window.__rikaTagsUpdated && window.__rikaTagsUpdated({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::UndoState(label)) => {
                let payload = json!({ "label": label }).to_string();
                let script = format!("window.__rikaUndoUpdated && window.__rikaUndoUpdated({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::RpcRequest(req, operation)) => {
                dispatch_rpc(req, proxy.clone(), shared_state.clone(), operation);
            }
            Event::UserEvent(UserEvent::RpcResponse { id, ok, payload }) => {
                let msg = json!({ "id": id, "ok": ok, "data": payload }).to_string();
                let script = format!("window.__rikaResolve && window.__rikaResolve({msg});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::FsChanged(path)) => {
                let p_json = serde_json::to_string(&path).unwrap_or_else(|_| "\"\"".into());
                let script =
                    format!("window.__rikaFsChanged && window.__rikaFsChanged({p_json});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::UpdaterState(val)) => {
                let detail = val.to_string();
                let script = format!(
                    "window.dispatchEvent(new CustomEvent('rika:update', {{ detail: {detail} }}));"
                );
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::OpProgress(val)) => {
                let payload = val.to_string();
                let script =
                    format!("window.__rikaOpProgress && window.__rikaOpProgress({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::OsDragDrop { kind, paths, x, y }) => {
                let payload = json!({ "kind": kind, "paths": paths, "x": x, "y": y }).to_string();
                let script = format!("window.__rikaOsDrop && window.__rikaOsDrop({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::ArmExternalDrag { paths }) => {
                let my_gen = drag_watch_gen.fetch_add(1, Ordering::SeqCst) + 1;
                if !paths.is_empty() {
                    #[cfg(target_os = "windows")]
                    {
                        use tao::platform::windows::WindowExtWindows;
                        let rika_hwnd = window.hwnd();
                        let watch_gen = Arc::clone(&drag_watch_gen);
                        let watch_proxy = proxy.clone();
                        thread::spawn(move || {
                            let started = Instant::now();
                            while watch_gen.load(Ordering::SeqCst) == my_gen
                                && started.elapsed() < Duration::from_secs(30)
                            {
                                match win_shell::is_cursor_outside_window(rika_hwnd) {
                                    None => break,
                                    Some(true) => {
                                        // Disarm watcher and trigger native Windows OLE drag immediately!
                                        if watch_gen
                                            .compare_exchange(
                                                my_gen,
                                                my_gen + 1,
                                                Ordering::SeqCst,
                                                Ordering::SeqCst,
                                            )
                                            .is_ok()
                                        {
                                            let _ = watch_proxy.send_event(
                                                UserEvent::StartNativeDrag {
                                                    req_id: None,
                                                    paths,
                                                },
                                            );
                                        }
                                        break;
                                    }
                                    Some(false) => {
                                        thread::sleep(Duration::from_millis(16));
                                    }
                                }
                            }
                        });
                    }
                }
            }
            Event::UserEvent(UserEvent::DisarmExternalDrag) => {
                drag_watch_gen.fetch_add(1, Ordering::SeqCst);
            }
            Event::UserEvent(UserEvent::StartNativeDrag { req_id, paths }) => {
                drag_watch_gen.fetch_add(1, Ordering::SeqCst);
                let _ = webview.evaluate_script(
                    "window.__rikaOnNativeDragStart && window.__rikaOnNativeDragStart();",
                );
                #[cfg(target_os = "windows")]
                let result = {
                    use tao::platform::windows::WindowExtWindows;
                    let hwnd = window.hwnd();
                    native_drag_active.store(true, Ordering::SeqCst);
                    let res = win_shell::start_native_file_drag(hwnd, &paths);
                    native_drag_active.store(false, Ordering::SeqCst);
                    res
                };
                #[cfg(not(target_os = "windows"))]
                let result: Result<win_shell::NativeDragResult, String> =
                    Err("Native OLE drag is Windows-only".to_string());

                let (ok, payload) = match result {
                    Ok(v) => (true, json!(v)),
                    Err(e) => (false, json!(e)),
                };
                let end_script = format!(
                    "window.__rikaOnNativeDragEnd && window.__rikaOnNativeDragEnd({payload});"
                );
                let _ = webview.evaluate_script(&end_script);
                if let Some(id) = req_id {
                    let msg = json!({ "id": id, "ok": ok, "data": payload }).to_string();
                    let script = format!("window.__rikaResolve && window.__rikaResolve({msg});");
                    let _ = webview.evaluate_script(&script);
                }
            }
            Event::UserEvent(UserEvent::WindowAction(act)) => match act.as_str() {
                "win_drag" => {
                    let _ = window.drag_window();
                }
                "win_minimize" => window.set_minimized(true),
                "win_maximize" => window.set_maximized(!window.is_maximized()),
                _ => {}
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_close_and_updater_exit_have_different_policies() {
        let button = Event::UserEvent(UserEvent::WindowAction("win_close".into()));
        assert_eq!(close_action(&button, true, true), Some(CloseAction::Background));
        assert_eq!(close_action(&button, true, false), Some(CloseAction::Exit));
        assert_eq!(close_action(&button, false, true), Some(CloseAction::Exit));
        let to_tray = Event::UserEvent(UserEvent::WindowAction("win_to_tray".into()));
        assert_eq!(close_action(&to_tray, false, true), Some(CloseAction::Background));
        let exit = Event::UserEvent(UserEvent::ExitApp);
        assert_eq!(close_action(&exit, true, true), Some(CloseAction::Exit));
        let minimize = Event::UserEvent(UserEvent::WindowAction("win_minimize".into()));
        assert_eq!(close_action(&minimize, true, true), None);
    }

    #[test]
    fn test_local_file_mime_allowlist_and_svg_sandbox() {
        assert_eq!(allowed_image_mime(Path::new("photo.png")), Some(("image/png", false)));
        assert_eq!(allowed_image_mime(Path::new("pic.WEBP")), Some(("image/webp", false)));
        assert_eq!(allowed_image_mime(Path::new("icon.svg")), Some(("image/svg+xml", true)));

        // Non-image / sensitive files MUST be rejected
        assert_eq!(allowed_image_mime(Path::new("config.json")), None);
        assert_eq!(allowed_image_mime(Path::new("gdrive.dpapi")), None);
        assert_eq!(allowed_image_mime(Path::new("id_rsa")), None);
        assert_eq!(allowed_image_mime(Path::new("payload.html")), None);
        assert_eq!(allowed_image_mime(Path::new("app.exe")), None);
    }

    #[test]
    fn test_resolve_initial_path_respects_gdrive_and_avoids_hardcoded_projects() {
        let mut cfg = config::RikaConfig::default();
        cfg.startup_mode = "last".to_string();
        cfg.last_path = Some("__GDRIVE__/root".to_string());
        assert_eq!(resolve_initial_path(&cfg, true), "__GDRIVE__/root");
        // If disconnected, should not open __GDRIVE__
        assert_ne!(resolve_initial_path(&cfg, false), "__GDRIVE__/root");

        cfg.startup_mode = "pc".to_string();
        assert_eq!(resolve_initial_path(&cfg, false), "__PC__");
    }

    #[test]
    fn test_op_progress_gate_transitions_and_clamp() {
        let t0 = Instant::now();
        let mut gate = OpProgressGate::new(Some(0), t0);

        // Mode switch Some(0) -> None (GUI WinRAR indeterminate) MUST bypass 45ms throttle
        assert_eq!(
            gate.should_emit(None, 0, 0, t0 + Duration::from_millis(1)),
            Some((0, 0))
        );
        // Repeated indeterminate tick within 45ms is throttled
        assert_eq!(
            gate.should_emit(None, 0, 0, t0 + Duration::from_millis(5)),
            None
        );
        // Mode switch None -> Some(50) bypasses throttle
        assert_eq!(
            gate.should_emit(Some(50), 500, 1000, t0 + Duration::from_millis(10)),
            Some((500, 1000))
        );
        // Ordinary tick within 45ms is throttled, >=45ms emits
        assert_eq!(
            gate.should_emit(Some(60), 600, 1000, t0 + Duration::from_millis(20)),
            None
        );
        assert_eq!(
            gate.should_emit(Some(80), 800, 1000, t0 + Duration::from_millis(60)),
            Some((800, 1000))
        );
        // First arrival at Some(100) bypasses throttle AND clamps done_bytes <= total_bytes
        assert_eq!(
            gate.should_emit(Some(100), 2500, 1000, t0 + Duration::from_millis(65)),
            Some((1000, 1000))
        );
        // Subsequent Some(100) within 45ms MUST be throttled to prevent IPC flooding
        assert_eq!(
            gate.should_emit(Some(100), 3000, 1000, t0 + Duration::from_millis(66)),
            None
        );
        // After 45ms, clamped update is permitted again
        assert_eq!(
            gate.should_emit(Some(100), 3500, 1000, t0 + Duration::from_millis(120)),
            Some((1000, 1000))
        );
    }

    #[test]
    fn media_protocol_leaves_the_window_thread_and_static_assets_do_not_wait() {
        let cfg = Arc::new(Mutex::new(config::RikaConfig::default()));
        let dirs = Arc::new(Mutex::new(Vec::new()));
        let media_gen = Arc::new(AtomicU64::new(1));
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let caller = thread::current().id();
        let request = |route: &str| {
            let (send, receive) = std::sync::mpsc::channel();
            let req = Request::builder()
                .uri(format!("http://rika.localhost{route}"))
                .body(Vec::new())
                .unwrap();
            dispatch_custom_protocol(&pool, req, &cfg, &dirs, &media_gen, move |resp| {
                send.send((thread::current().id(), resp.status())).unwrap();
            });
            receive
        };
        // Stall the sole worker to exercise the exact event-loop boundary.
        let (resume, wait) = std::sync::mpsc::channel();
        pool.spawn_fifo(move || {
            let _ = wait.recv_timeout(Duration::from_secs(5));
        });
        let pending = ["/file-icon", "/app-icon", "/video-thumb", "/local-file"].map(request);
        assert_eq!(
            request("/app.js").try_recv().unwrap(),
            (caller, StatusCode::OK)
        );
        resume.send(()).unwrap();
        for response in pending {
            let (worker, status) = response.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_ne!(worker, caller);
            assert_eq!(status, StatusCode::BAD_REQUEST); // no path/src supplied
        }
    }

    #[test]
    fn test_custom_protocol_new_assets_and_app_icon_route() {
        let cfg = Arc::new(Mutex::new(config::RikaConfig::default()));
        let active_dirs = Arc::new(Mutex::new(Vec::<PathBuf>::new()));

        for route in [
            "/icons_docs_media.js",
            "/icons_code_sys.js",
            "/dnd_spring.js",
        ] {
            let req = Request::builder()
                .uri(format!("http://rika.localhost{route}"))
                .body(Vec::new())
                .unwrap();
            let resp = handle_custom_protocol(req, &cfg, &active_dirs);
            assert_eq!(resp.status(), StatusCode::OK, "route {route} should be 200");
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some("application/javascript; charset=utf-8")
            );
            assert!(!resp.body().is_empty(), "route {route} should not be empty");
        }

        // Empty src -> 400
        let bad_req = Request::builder()
            .uri("http://rika.localhost/app-icon?src=")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            handle_custom_protocol(bad_req, &cfg, &active_dirs).status(),
            StatusCode::BAD_REQUEST
        );

        // Unsafe UNC path -> 403
        let unc_req = Request::builder()
            .uri("http://rika.localhost/app-icon?src=%5C%5Cevil%5Cshare%5Capp.exe")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            handle_custom_protocol(unc_req, &cfg, &active_dirs).status(),
            StatusCode::FORBIDDEN
        );

        // Non-icon extension -> 403
        let txt_req = Request::builder()
            .uri("http://rika.localhost/app-icon?src=C%3A%5CWindows%5Cwin.ini")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            handle_custom_protocol(txt_req, &cfg, &active_dirs).status(),
            StatusCode::FORBIDDEN
        );

        // Valid system executable -> 200 image/png with PNG header + Cache-Control
        let notepad = r"C:\Windows\System32\notepad.exe";
        if Path::new(notepad).is_file() {
            let ok_req = Request::builder()
                .uri("http://rika.localhost/app-icon?src=C%3A%5CWindows%5CSystem32%5Cnotepad.exe")
                .body(Vec::new())
                .unwrap();
            let resp = handle_custom_protocol(ok_req, &cfg, &active_dirs);
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some("image/png")
            );
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("public, max-age=3600")
            );
            assert!(resp.body().starts_with(&[0x89, b'P', b'N', b'G']));
        }
    }

    #[test]
    fn test_prepare_for_delete_bumps_scan_gens_and_stops_watcher() {
        let watch = Arc::new(Mutex::new(DirWatchState {
            watcher: None,
            watched_path: r"C:\Temp\watching".to_string(),
            generation: Arc::new(AtomicU64::new(3)),
        }));
        let state = SharedState {
            cfg: Arc::new(Mutex::new(config::RikaConfig::default())),
            gdrive: Arc::new(Mutex::new(gdrive::GDriveAuthConfig::default())),
            tags: Arc::new(Mutex::new(tags::TagsStore::default())),
            undo: Arc::new(Mutex::new(undo::UndoStack::default())),
            watch: Arc::clone(&watch),
            active_dirs: Arc::new(Mutex::new(Vec::new())),
            updater: Arc::new(updater::UpdaterManager::new(Arc::new(|_| {}))),
            search_gen: Arc::new(AtomicU64::new(10)),
            props_modal_gen: Arc::new(AtomicU64::new(20)),
            props_preview_gen: Arc::new(AtomicU64::new(30)),
            folder_size_gen: Arc::new(AtomicU64::new(40)),
            media_gen: Arc::new(AtomicU64::new(50)),
            folder_size_pool: Arc::new(
                rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap(),
            ),
            hwnd: Arc::new(AtomicIsize::new(0)),
        };

        let prev = prepare_for_delete(&state, &[r"C:\Temp\watching\victim".to_string()]);
        assert_eq!(prev.as_deref(), Some(r"C:\Temp\watching"));
        assert_eq!(state.search_gen.load(Ordering::SeqCst), 11);
        assert_eq!(state.props_modal_gen.load(Ordering::SeqCst), 21);
        assert_eq!(state.props_preview_gen.load(Ordering::SeqCst), 31);
        assert_eq!(state.folder_size_gen.load(Ordering::SeqCst), 41);
        let g = watch.lock().unwrap();
        assert!(g.watched_path.is_empty());
        assert_eq!(g.generation.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn test_video_thumb_route_validation() {
        let cfg = Arc::new(Mutex::new(config::RikaConfig::default()));
        let active_dirs = Arc::new(Mutex::new(Vec::<PathBuf>::new()));

        // Empty / missing / whitespace / NUL path -> 400
        for bad_uri in [
            "http://rika.localhost/video-thumb",
            "http://rika.localhost/video-thumb?path=",
            "http://rika.localhost/video-thumb?path=%20%20",
            "http://rika.localhost/video-thumb?path=C%3A%5Cclip%00.mp4",
        ] {
            let req = Request::builder().uri(bad_uri).body(Vec::new()).unwrap();
            assert_eq!(
                handle_custom_protocol(req, &cfg, &active_dirs).status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for {bad_uri}"
            );
        }

        // UNC, verbatim UNC, traversal, and non-video extensions -> 403
        for forbidden_uri in [
            "http://rika.localhost/video-thumb?path=%5C%5Cevil%5Cshare%5Cclip.mp4&size=256",
            "http://rika.localhost/video-thumb?path=%5C%5C%3F%5CUNC%5Cevil%5Cshare%5Cclip.mp4",
            "http://rika.localhost/video-thumb?path=C%3A%5CVideos%5C..%5Cclip.mp4",
            "http://rika.localhost/video-thumb?path=C%3A%5CWindows%5Cwin.ini",
            "http://rika.localhost/video-thumb?path=C%3A%5CWindows%5CSystem32%5Cnotepad.exe",
        ] {
            let req = Request::builder()
                .uri(forbidden_uri)
                .body(Vec::new())
                .unwrap();
            assert_eq!(
                handle_custom_protocol(req, &cfg, &active_dirs).status(),
                StatusCode::FORBIDDEN,
                "expected 403 for {forbidden_uri}"
            );
        }

        // Non-existent local .mp4 -> 404 (also exercises size clamping >512)
        let missing_req = Request::builder()
            .uri("http://rika.localhost/video-thumb?path=C%3A%5Cnonexistent_rika_dir_99999%5Cghost.mp4&size=2048")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            handle_custom_protocol(missing_req, &cfg, &active_dirs).status(),
            StatusCode::NOT_FOUND
        );
    }
}
