use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkShortcut {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudDriveConfig {
    pub id: String,
    pub provider: String, // "gdrive" | "onedrive" | "dropbox" | "yandex" | "custom"
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FolderViewPref {
    pub view_mode: Option<String>,
    pub sort_by: Option<String>,
    pub sort_asc: Option<bool>,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RikaConfig {
    // Theme & Appearance
    pub theme: String,                // "dark" | "light" | "dark_gray" | "system"
    pub accent_preset: String,        // "purple" | "orange" | ... | "custom"
    pub hue: u16,
    pub custom_hex: Option<String>,
    pub sidebar_theme: String,        // "default" | "obsidian" | "tinted" | "glass" | "graphite" | "ocean" | "emerald" | "warm" | "custom"
    pub sidebar_hue: u16,
    pub sidebar_bg_photo_path: Option<String>,
    pub sidebar_bg_blur: u8,
    pub sidebar_bg_dim: u8,
    pub sidebar_opacity: u8,
    pub sidebar_style: String,        // "modern" | "classic"
    pub sidebar_width: u16,
    pub sidebar_collapsed: bool,
    pub font_family: String,          // "default" | "segoe" | "system" | "unbounded" | "mono"
    pub ui_scale: u8,                 // 90 | 100 | 110 | 120
    pub list_density: String,         // "compact" | "standard" | "comfortable"
    pub language: String,             // "ru" | "system"

    // Background photo
    pub bg_photo_path: Option<String>,
    pub bg_blur: u8,
    pub bg_dim: u8,
    pub surface_opacity: u8,

    // Tabs & Navigation
    pub one_tab_per_folder: bool,
    pub ctrl_t_mode: String,          // "current" | "pc" | "home"
    pub last_tab_action: String,      // "close" | "pc"
    pub show_recycle_bin: bool,
    pub expand_this_pc_current: bool,
    pub startup_mode: String,         // "last" | "pc" | "home"

    // Sorting & View
    pub view_mode: String,            // "list" | "grid" | "compact"
    pub sort_by: String,              // "name" | "modified" | "size" | "type"
    pub sort_asc: bool,
    pub folders_placement: String,    // "before" | "mixed" | "after"
    pub smart_folder_split: bool,
    pub group_by_date: bool,
    pub remember_folder_views: bool,
    pub visible_columns: Vec<String>, // ["modified", "created", "type", "size", "ext", "attrs"]
    pub date_format: String,          // "full" | "iso" | "short"
    pub size_units: String,           // "binary" | "si"
    pub right_mode: String,           // "preview" | "dual" | "hidden"

    // Files & Folders
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub show_thumbnails: bool,
    pub single_click_open: bool,
    pub confirm_delete: bool,

    // Search
    pub search_live: bool,
    pub search_subfolders: bool,
    pub search_case_sensitive: bool,

    // Context Menu
    pub ctx_show_terminal: bool,
    pub ctx_show_7z: bool,
    pub ctx_show_rar: bool,
    pub ctx_show_sha: bool,
    pub ctx_show_explorer: bool,

    // Pinned, Network, Cloud & Per-Folder State
    pub pinned_paths: Vec<String>,
    pub network_shortcuts: Vec<NetworkShortcut>,
    pub cloud_drives: Vec<CloudDriveConfig>,
    pub hidden_clouds: Vec<String>,
    pub show_onedrive: bool,
    pub gdrive_auth: GDriveAuthConfig,
    pub folder_views: HashMap<String, FolderViewPref>,
    pub last_path: Option<String>,
}

impl Default for RikaConfig {
    fn default() -> Self {
        let mut pinned = Vec::new();
        if let Some(desk) = dirs::desktop_dir() {
            pinned.push(desk.to_string_lossy().into_owned());
        }
        if let Some(dl) = dirs::download_dir() {
            pinned.push(dl.to_string_lossy().into_owned());
        }
        if let Some(doc) = dirs::document_dir() {
            pinned.push(doc.to_string_lossy().into_owned());
        }
        if PathBuf::from(r"E:\Projects").exists() {
            pinned.push(r"E:\Projects".to_string());
        }

        Self {
            theme: "dark".to_string(),
            accent_preset: "purple".to_string(),
            hue: 272,
            custom_hex: Some("#8E4EC6".to_string()),
            sidebar_theme: "default".to_string(),
            sidebar_hue: 272,
            sidebar_bg_photo_path: None,
            sidebar_bg_blur: 14,
            sidebar_bg_dim: 42,
            sidebar_opacity: 84,
            sidebar_style: "modern".to_string(),
            sidebar_width: 252,
            sidebar_collapsed: false,
            font_family: "default".to_string(),
            ui_scale: 100,
            list_density: "standard".to_string(),
            language: "ru".to_string(),

            bg_photo_path: None,
            bg_blur: 14,
            bg_dim: 42,
            surface_opacity: 84,

            one_tab_per_folder: false,
            ctrl_t_mode: "pc".to_string(),
            last_tab_action: "close".to_string(),
            show_recycle_bin: true,
            expand_this_pc_current: false,
            startup_mode: "last".to_string(),

            view_mode: "list".to_string(),
            sort_by: "name".to_string(),
            sort_asc: true,
            folders_placement: "before".to_string(),
            smart_folder_split: false,
            group_by_date: false,
            remember_folder_views: true,
            visible_columns: vec![
                "modified".to_string(),
                "type".to_string(),
                "size".to_string(),
            ],
            date_format: "full".to_string(),
            size_units: "binary".to_string(),
            right_mode: "preview".to_string(),

            show_hidden: false,
            show_extensions: true,
            show_thumbnails: true,
            single_click_open: false,
            confirm_delete: false,

            search_live: true,
            search_subfolders: false,
            search_case_sensitive: false,

            ctx_show_terminal: true,
            ctx_show_7z: true,
            ctx_show_rar: true,
            ctx_show_sha: true,
            ctx_show_explorer: true,

            pinned_paths: pinned,
            network_shortcuts: Vec::new(),
            cloud_drives: Vec::new(),
            hidden_clouds: Vec::new(),
            show_onedrive: true,
            gdrive_auth: GDriveAuthConfig::default(),
            folder_views: HashMap::new(),
            last_path: None,
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Rika").join("config.json")
}

pub fn load_config() -> RikaConfig {
    let path = config_path();
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => {
            let cfg = RikaConfig::default();
            let _ = save_config(&cfg);
            cfg
        }
    }
}

pub fn save_config(cfg: &RikaConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())
}

pub fn export_config_to_file(cfg: &RikaConfig) -> Result<Option<String>, String> {
    let picked = rfd::FileDialog::new()
        .set_title("Экспорт настроек Rika")
        .set_file_name("rika-settings.json")
        .add_filter("JSON", &["json"])
        .save_file();
    let Some(path) = picked else {
        return Ok(None);
    };
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Не удалось сохранить файл: {e}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

pub fn import_config_from_file() -> Result<Option<RikaConfig>, String> {
    let picked = rfd::FileDialog::new()
        .set_title("Импорт настроек Rika")
        .add_filter("JSON", &["json"])
        .pick_file();
    let Some(path) = picked else {
        return Ok(None);
    };
    let raw = fs::read_to_string(&path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let cfg: RikaConfig =
        serde_json::from_str(&raw).map_err(|e| format!("Некорректный JSON настроек: {e}"))?;
    save_config(&cfg)?;
    Ok(Some(cfg))
}
