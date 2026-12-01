use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RikaConfig {
    pub theme: String,
    pub hue: u16,
    pub view_mode: String,
    pub sort_by: String,
    pub sort_asc: bool,
    pub smart_folder_split: bool,
    pub group_by_date: bool,
    pub right_mode: String,
    pub pinned_paths: Vec<String>,
    pub bg_photo_path: Option<String>,
    pub bg_blur: u8,
    pub bg_dim: u8,
    pub surface_opacity: u8,
    pub show_hidden: bool,
    pub last_path: Option<String>,
}

impl Default for RikaConfig {
    fn default() -> Self {
        let mut pinned = Vec::new();
        if PathBuf::from(r"E:\Projects").exists() {
            pinned.push(r"E:\Projects".to_string());
        }
        if let Some(dl) = dirs::download_dir() {
            pinned.push(dl.to_string_lossy().into_owned());
        }
        if let Some(desk) = dirs::desktop_dir() {
            pinned.push(desk.to_string_lossy().into_owned());
        }

        Self {
            theme: "dark".to_string(),
            hue: 272,
            view_mode: "list".to_string(),
            sort_by: "name".to_string(),
            sort_asc: true,
            smart_folder_split: false,
            group_by_date: false,
            right_mode: "preview".to_string(),
            pinned_paths: pinned,
            bg_photo_path: None,
            bg_blur: 14,
            bg_dim: 42,
            surface_opacity: 84,
            show_hidden: false,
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
