use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkShortcut {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RikaConfig {
    // Theme & Appearance
    pub theme: String,             // "system" | "dark" | "light"
    pub surface_tone: String,      // "tonal" | "neutral"
    pub accent_mode: String,       // "preset" | "custom" | "windows"
    pub accent_preset: String,     // "indigo" | "blue" | "teal" | "green" | "amber" | "coral" | "rose" | "purple" | "graphite"
    pub hue: f32,                  // 0.0..360.0 (OKLCH hue)
    pub custom_hex: String,        // ^#[0-9a-fA-F]{6}$
    pub sidebar_tone: String,      // "match" | "tinted" | "contrast"
    pub sidebar_style: String,     // "modern" | "classic"
    pub sidebar_width: u32,        // 200..=420
    pub sidebar_collapsed: bool,
    pub sidebar_pinned_open: bool,
    pub sidebar_system_open: bool,
    pub sidebar_cloud_open: bool,
    pub sidebar_tags_open: bool,
    pub sidebar_drives_open: bool,
    pub sidebar_network_open: bool,

    // Background photo & glass
    pub bg_photo_path: Option<String>,
    pub bg_scope: String,          // "window" | "canvas" | "sidebar"
    pub bg_blur: u32,              // 0..=48
    pub bg_dim: u32,               // 0..=85
    pub surface_opacity: u32,      // 35..=100

    // Typography & Layout
    pub font_family: String,       // "rika" | "system" | "mono"
    pub ui_scale: u32,             // 85..=125
    pub list_density: String,      // "compact" | "normal" | "comfortable"

    // Auto-Updater
    pub auto_check_updates: bool,
    pub auto_download_updates: bool,

    // Tabs & Navigation
    pub one_tab_per_folder: bool,
    pub ctrl_t_mode: String,       // "current" | "pc" | "home"
    pub last_tab_action: String,   // "close" | "pc"
    pub show_recycle_bin: bool,
    pub startup_mode: String,      // "last" | "pc" | "home"

    // Sorting & View
    pub view_mode: String,         // "list" | "grid" | "compact"
    pub sort_by: String,           // "name" | "modified" | "size" | "type"
    pub sort_asc: bool,
    pub folders_placement: String, // "before" | "mixed" | "after"
    pub smart_folder_split: bool,
    pub group_by_date: bool,
    pub remember_folder_views: bool,
    pub visible_columns: Vec<String>,
    pub date_format: String,       // "full" | "iso" | "short"
    pub size_units: String,        // "binary" | "si"
    pub right_mode: String,        // "preview" | "dual" | "hidden"

    // Files & Folders
    pub show_hidden: bool,
    pub show_extensions: bool,
    pub show_thumbnails: bool,
    pub show_folder_sizes: bool,
    pub builtin_image_viewer: bool,
    pub single_click_open: bool,
    pub confirm_delete: bool,
    pub tray_on_close_while_busy: bool,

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

        Self {
            theme: "dark".to_string(),
            surface_tone: "tonal".to_string(),
            accent_mode: "preset".to_string(),
            accent_preset: "indigo".to_string(),
            hue: 272.0,
            custom_hex: "#7C8CF8".to_string(),
            sidebar_tone: "match".to_string(),
            sidebar_style: "modern".to_string(),
            sidebar_width: 256,
            sidebar_collapsed: false,
            sidebar_pinned_open: true,
            sidebar_system_open: true,
            sidebar_cloud_open: true,
            sidebar_tags_open: false,
            sidebar_drives_open: true,
            sidebar_network_open: true,

            bg_photo_path: None,
            bg_scope: "window".to_string(),
            bg_blur: 16,
            bg_dim: 32,
            surface_opacity: 82,

            font_family: "rika".to_string(),
            ui_scale: 100,
            list_density: "normal".to_string(),

            auto_check_updates: true,
            auto_download_updates: false,

            one_tab_per_folder: false,
            ctrl_t_mode: "pc".to_string(),
            last_tab_action: "close".to_string(),
            show_recycle_bin: true,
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
            show_folder_sizes: true,
            builtin_image_viewer: true,
            single_click_open: false,
            confirm_delete: false,
            tray_on_close_while_busy: true,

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
            folder_views: HashMap::new(),
            last_path: None,
        }
    }
}

pub fn is_valid_hex_color(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

impl RikaConfig {
    pub fn sanitize(&mut self) {
        self.theme = match self.theme.as_str() {
            "system" | "dark" | "light" => self.theme.clone(),
            _ => "dark".to_string(),
        };
        self.surface_tone = match self.surface_tone.as_str() {
            "tonal" | "neutral" => self.surface_tone.clone(),
            _ => "tonal".to_string(),
        };
        self.accent_mode = match self.accent_mode.as_str() {
            "preset" | "custom" | "windows" => self.accent_mode.clone(),
            _ => "preset".to_string(),
        };
        self.accent_preset = match self.accent_preset.as_str() {
            "indigo" | "blue" | "teal" | "green" | "amber" | "coral" | "rose" | "purple"
            | "graphite" => self.accent_preset.clone(),
            _ => "indigo".to_string(),
        };

        if !self.hue.is_finite() {
            self.hue = 272.0;
        } else {
            self.hue = self.hue.clamp(0.0, 360.0);
            if self.hue >= 360.0 {
                self.hue = 0.0;
            }
        }

        let hex_trimmed = self.custom_hex.trim();
        if is_valid_hex_color(hex_trimmed) {
            self.custom_hex = hex_trimmed.to_uppercase();
        } else {
            self.custom_hex = "#7C8CF8".to_string();
        }

        self.sidebar_tone = match self.sidebar_tone.as_str() {
            "match" | "tinted" | "contrast" => self.sidebar_tone.clone(),
            _ => "match".to_string(),
        };
        self.sidebar_style = match self.sidebar_style.as_str() {
            "modern" | "classic" => self.sidebar_style.clone(),
            _ => "modern".to_string(),
        };
        self.sidebar_width = self.sidebar_width.clamp(200, 420);

        if let Some(ref p) = self.bg_photo_path
            && p.trim().is_empty()
        {
            self.bg_photo_path = None;
        }
        self.bg_scope = match self.bg_scope.as_str() {
            "window" | "canvas" | "sidebar" => self.bg_scope.clone(),
            _ => "window".to_string(),
        };
        self.bg_blur = self.bg_blur.clamp(0, 48);
        self.bg_dim = self.bg_dim.clamp(0, 85);
        self.surface_opacity = self.surface_opacity.clamp(35, 100);

        self.font_family = match self.font_family.as_str() {
            "rika" | "system" | "mono" => self.font_family.clone(),
            _ => "rika".to_string(),
        };
        self.ui_scale = self.ui_scale.clamp(85, 125);
        self.list_density = match self.list_density.as_str() {
            "compact" | "normal" | "comfortable" => self.list_density.clone(),
            _ => "normal".to_string(),
        };

        self.ctrl_t_mode = match self.ctrl_t_mode.as_str() {
            "current" | "pc" | "home" => self.ctrl_t_mode.clone(),
            _ => "pc".to_string(),
        };
        self.last_tab_action = match self.last_tab_action.as_str() {
            "close" | "pc" => self.last_tab_action.clone(),
            _ => "close".to_string(),
        };
        self.startup_mode = match self.startup_mode.as_str() {
            "last" | "pc" | "home" => self.startup_mode.clone(),
            _ => "last".to_string(),
        };
        self.view_mode = match self.view_mode.as_str() {
            "list" | "grid" | "compact" => self.view_mode.clone(),
            _ => "list".to_string(),
        };
        self.sort_by = match self.sort_by.as_str() {
            "name" | "modified" | "size" | "type" => self.sort_by.clone(),
            _ => "name".to_string(),
        };
        self.folders_placement = match self.folders_placement.as_str() {
            "before" | "mixed" | "after" => self.folders_placement.clone(),
            _ => "before".to_string(),
        };
        self.date_format = match self.date_format.as_str() {
            "full" | "iso" | "short" => self.date_format.clone(),
            _ => "full".to_string(),
        };
        self.size_units = match self.size_units.as_str() {
            "binary" | "si" => self.size_units.clone(),
            _ => "binary".to_string(),
        };
        self.right_mode = match self.right_mode.as_str() {
            "preview" | "dual" | "hidden" => self.right_mode.clone(),
            _ => "preview".to_string(),
        };

        // Deduplicate hidden_clouds cleanly
        let mut deduped = Vec::with_capacity(self.hidden_clouds.len());
        for item in &self.hidden_clouds {
            let clean = item.trim().to_lowercase();
            if !clean.is_empty() && !deduped.contains(&clean) {
                deduped.push(clean);
            }
        }
        self.hidden_clouds = deduped;
    }
}

const CHROMATIC_PRESETS: [(&str, f32, &str); 8] = [
    ("indigo", 272.0, "#7C8CF8"),
    ("blue", 242.0, "#5CA4FA"),
    ("teal", 190.0, "#2CC5B8"),
    ("green", 148.0, "#4DC47E"),
    ("amber", 72.0, "#E6A832"),
    ("coral", 38.0, "#EC7B52"),
    ("rose", 350.0, "#EC6492"),
    ("purple", 304.0, "#B874F4"),
];

fn hue_circular_distance(a: f32, b: f32) -> f32 {
    let diff = (a - b).abs() % 360.0;
    if diff > 180.0 { 360.0 - diff } else { diff }
}

fn linear_to_srgb_u8(c: f64) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let s = if clamped <= 0.0031308 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn oklch_hue_to_hex(hue_deg: f32) -> String {
    let rad = (hue_deg as f64).to_radians();
    let l_ok = 0.72_f64;
    let c_ok = 0.145_f64;
    let a = c_ok * rad.cos();
    let b = c_ok * rad.sin();

    let l_ = l_ok + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l_ok - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l_ok - 0.0894841775 * a - 1.2914855480 * b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let lr = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let lg = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let lb = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;

    format!(
        "#{:02X}{:02X}{:02X}",
        linear_to_srgb_u8(lr),
        linear_to_srgb_u8(lg),
        linear_to_srgb_u8(lb)
    )
}

pub struct MigratedConfig {
    pub config: RikaConfig,
    pub legacy_gdrive_auth: Option<Value>,
    pub migrated: bool,
}

/// Migrates legacy `main` and PR #1 JSON structures into the clean `RikaConfig` schema
/// before deserializing, extracting any legacy plaintext `gdrive_auth` for DPAPI migration.
pub fn parse_and_migrate_value(mut val: Value) -> Result<MigratedConfig, String> {
    let original_val = val.clone();
    let mut legacy_gdrive_auth: Option<Value> = None;
    let mut migrated = false;

    if let Some(obj) = val.as_object_mut() {
        // 0. Legacy `main` config detection: had `hue` but neither `accent_mode` nor `accent_preset`
        if !obj.contains_key("accent_mode")
            && !obj.contains_key("accent_preset")
            && let Some(raw_hue) = obj.get("hue").and_then(Value::as_f64)
            && raw_hue.is_finite()
        {
            let mut norm_h = (raw_hue as f32).rem_euclid(360.0);
            if norm_h >= 360.0 {
                norm_h = 0.0;
            }
            if let Some(&(preset_id, _preset_h, preset_hex)) = CHROMATIC_PRESETS
                .iter()
                .find(|&&(_, ph, _)| hue_circular_distance(norm_h, ph) <= 2.0)
            {
                obj.insert(
                    "accent_mode".to_string(),
                    Value::String("preset".to_string()),
                );
                obj.insert(
                    "accent_preset".to_string(),
                    Value::String(preset_id.to_string()),
                );
                if !obj.contains_key("custom_hex") {
                    obj.insert(
                        "custom_hex".to_string(),
                        Value::String(preset_hex.to_string()),
                    );
                }
            } else {
                obj.insert(
                    "accent_mode".to_string(),
                    Value::String("custom".to_string()),
                );
                if !obj.contains_key("custom_hex") {
                    obj.insert(
                        "custom_hex".to_string(),
                        Value::String(oklch_hue_to_hex(norm_h)),
                    );
                }
            }
            obj.insert("hue".to_string(), Value::from(norm_h));
            migrated = true;
        }

        // 1. Extract & strip legacy plaintext gdrive_auth secrets
        if let Some(gd) = obj.remove("gdrive_auth") {
            migrated = true;
            if gd.is_object() {
                legacy_gdrive_auth = Some(gd);
            }
        }

        // 2. Migrate show_onedrive == false -> hidden_clouds contains "onedrive"
        if let Some(show_od) = obj.remove("show_onedrive") {
            migrated = true;
            if show_od.as_bool() == Some(false) {
                let entry = obj
                    .entry("hidden_clouds".to_string())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(arr) = entry.as_array_mut() {
                    let has_od = arr
                        .iter()
                        .any(|v| v.as_str().map(|s| s.eq_ignore_ascii_case("onedrive")).unwrap_or(false));
                    if !has_od {
                        arr.push(Value::String("onedrive".to_string()));
                    }
                }
            }
        }

        // 3. Migrate legacy theme == "dark_gray" -> theme = "dark", surface_tone = "neutral"
        if obj.get("theme").and_then(Value::as_str) == Some("dark_gray") {
            obj.insert("theme".to_string(), Value::String("dark".to_string()));
            if !obj.contains_key("surface_tone") {
                obj.insert(
                    "surface_tone".to_string(),
                    Value::String("neutral".to_string()),
                );
            }
            migrated = true;
        }

        // 4. Migrate legacy accent_preset ("windows" | "custom" | "orange" | "pink" | "red")
        if let Some(preset) = obj.get("accent_preset").and_then(Value::as_str).map(str::to_string) {
            match preset.as_str() {
                "windows" => {
                    if !obj.contains_key("accent_mode") {
                        obj.insert("accent_mode".to_string(), Value::String("windows".to_string()));
                    }
                    obj.insert("accent_preset".to_string(), Value::String("indigo".to_string()));
                    migrated = true;
                }
                "custom" => {
                    if !obj.contains_key("accent_mode") {
                        obj.insert("accent_mode".to_string(), Value::String("custom".to_string()));
                    }
                    obj.insert("accent_preset".to_string(), Value::String("indigo".to_string()));
                    migrated = true;
                }
                "orange" => {
                    obj.insert("accent_preset".to_string(), Value::String("coral".to_string()));
                    migrated = true;
                }
                "pink" | "red" => {
                    obj.insert("accent_preset".to_string(), Value::String("rose".to_string()));
                    migrated = true;
                }
                _ => {}
            }
        }

        // 5. Migrate legacy sidebar_theme -> sidebar_tone
        if let Some(sb_theme) = obj.remove("sidebar_theme") {
            migrated = true;
            if !obj.contains_key("sidebar_tone")
                && let Some(s) = sb_theme.as_str()
            {
                let tone = match s {
                    "accent" | "tinted" => "tinted",
                    "obsidian" | "graphite" => "contrast",
                    _ => "match",
                };
                obj.insert("sidebar_tone".to_string(), Value::String(tone.to_string()));
            }
        }

        // 6. Migrate legacy sidebar_bg_photo_path -> bg_photo_path + bg_scope = "sidebar"
        let legacy_sb_photo = obj.remove("sidebar_bg_photo_path");
        let legacy_sb_blur = obj.remove("sidebar_bg_blur");
        let legacy_sb_dim = obj.remove("sidebar_bg_dim");
        let legacy_sb_opacity = obj.remove("sidebar_opacity");
        if obj.remove("sidebar_hue").is_some()
            || legacy_sb_photo.is_some()
            || legacy_sb_blur.is_some()
            || legacy_sb_dim.is_some()
            || legacy_sb_opacity.is_some()
        {
            migrated = true;
        }
        if let Some(Value::String(sb_path)) = legacy_sb_photo
            && !sb_path.trim().is_empty()
        {
            let main_photo_missing = match obj.get("bg_photo_path") {
                None | Some(Value::Null) => true,
                Some(Value::String(s)) => s.trim().is_empty(),
                _ => false,
            };
            if main_photo_missing {
                obj.insert("bg_photo_path".to_string(), Value::String(sb_path));
                obj.insert("bg_scope".to_string(), Value::String("sidebar".to_string()));
                if let Some(b) = legacy_sb_blur {
                    obj.insert("bg_blur".to_string(), b);
                }
                if let Some(d) = legacy_sb_dim {
                    obj.insert("bg_dim".to_string(), d);
                }
                if let Some(o) = legacy_sb_opacity {
                    obj.insert("surface_opacity".to_string(), o);
                }
            }
        }

        // 7. Migrate legacy font_family & list_density
        if let Some(ff) = obj.get("font_family").and_then(Value::as_str).map(str::to_string) {
            match ff.as_str() {
                "unbounded" | "default" => {
                    obj.insert("font_family".to_string(), Value::String("rika".to_string()));
                    migrated = true;
                }
                "segoe" => {
                    obj.insert("font_family".to_string(), Value::String("system".to_string()));
                    migrated = true;
                }
                _ => {}
            }
        }
        if obj.get("list_density").and_then(Value::as_str) == Some("standard") {
            obj.insert("list_density".to_string(), Value::String("normal".to_string()));
            migrated = true;
        }

        // 8. Handle legacy custom_hex: null safely (new field is String)
        if matches!(obj.get("custom_hex"), Some(Value::Null)) {
            obj.remove("custom_hex");
            migrated = true;
        }

        // 9. Remove dead fields
        if obj.remove("language").is_some() {
            migrated = true;
        }
        if obj.remove("expand_this_pc_current").is_some() {
            migrated = true;
        }
    }

    let mut cfg: RikaConfig =
        serde_json::from_value(val).map_err(|e| format!("Некорректный JSON настроек: {e}"))?;
    cfg.sanitize();
    if !migrated && serde_json::to_value(&cfg).ok().as_ref() != Some(&original_val) {
        migrated = true;
    }
    Ok(MigratedConfig {
        config: cfg,
        legacy_gdrive_auth,
        migrated,
    })
}

pub fn parse_and_migrate_str(raw: &str) -> Result<MigratedConfig, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("Некорректный JSON настроек: {e}"))?;
    parse_and_migrate_value(val)
}

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Rika")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn save_config_to_path(cfg: &RikaConfig, path: &Path) -> Result<(), String> {
    let mut sanitized = cfg.clone();
    sanitized.sanitize();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&sanitized).map_err(|e| e.to_string())?;
    let tmp_path = path.with_extension("json.tmp");
    {
        let mut f = File::create(&tmp_path).map_err(|e| e.to_string())?;
        f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        let _ = f.sync_all();
    }
    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        // Fallback if destination filesystem doesn't support overwrite rename
        if path.exists() {
            let _ = fs::remove_file(path);
            if let Err(e2) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Не удалось сохранить конфиг: {e2} ({rename_err})"));
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Не удалось сохранить конфиг: {rename_err}"));
        }
    }
    Ok(())
}

pub fn load_config_from_path(path: &Path) -> (RikaConfig, Option<Value>) {
    match fs::read_to_string(path) {
        Ok(raw) => match parse_and_migrate_str(&raw) {
            Ok(res) => {
                if res.migrated {
                    let _ = save_config_to_path(&res.config, path);
                }
                (res.config, res.legacy_gdrive_auth)
            }
            Err(_) => {
                // Back up corrupt config file before falling back to defaults
                let bak_path = path.with_extension("json.bak");
                let _ = fs::copy(path, &bak_path);
                let def = RikaConfig::default();
                let _ = save_config_to_path(&def, path);
                (def, None)
            }
        },
        Err(_) => {
            let def = RikaConfig::default();
            let _ = save_config_to_path(&def, path);
            (def, None)
        }
    }
}

pub fn load_config() -> (RikaConfig, Option<Value>) {
    load_config_from_path(&config_path())
}

pub fn save_config(cfg: &RikaConfig) -> Result<(), String> {
    save_config_to_path(cfg, &config_path())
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
    let mut sanitized = cfg.clone();
    sanitized.sanitize();
    let json = serde_json::to_string_pretty(&sanitized).map_err(|e| e.to_string())?;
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
    let migrated = parse_and_migrate_str(&raw)?;
    // Explicitly ignore any legacy_gdrive_auth inside imported files for security
    Ok(Some(migrated.config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_size_scans_default_on_and_can_be_disabled() {
        let legacy = parse_and_migrate_str("{}").unwrap().config;
        assert!(legacy.show_folder_sizes);
        assert!(legacy.builtin_image_viewer);
        assert!(legacy.tray_on_close_while_busy);
        assert!(legacy.sidebar_pinned_open);
        assert!(legacy.sidebar_system_open);
        assert!(legacy.sidebar_cloud_open);
        assert!(!legacy.sidebar_tags_open);
        assert!(legacy.sidebar_drives_open);
        assert!(legacy.sidebar_network_open);
        let disabled = parse_and_migrate_str(r#"{"show_folder_sizes":false,"sidebar_tags_open":true,"sidebar_cloud_open":false,"sidebar_pinned_open":false,"sidebar_system_open":false,"sidebar_drives_open":false}"#).unwrap().config;
        assert!(!disabled.show_folder_sizes);
        assert!(disabled.sidebar_tags_open);
        assert!(!disabled.sidebar_cloud_open);
        assert!(!disabled.sidebar_pinned_open);
        assert!(!disabled.sidebar_system_open);
        assert!(!disabled.sidebar_drives_open);
    }

    #[test]
    fn test_migrate_legacy_main_config() {
        // Legacy `main` config with custom hue 200° (not within 2° of any preset) -> accent_mode = "custom"
        let raw_custom = r#"{
            "theme": "dark",
            "hue": 200,
            "view_mode": "grid",
            "sort_by": "size",
            "sort_asc": false,
            "smart_folder_split": false,
            "group_by_date": false,
            "right_mode": "hidden",
            "pinned_paths": ["C:\\Users"],
            "bg_photo_path": null,
            "bg_blur": 14,
            "bg_dim": 42,
            "surface_opacity": 84,
            "show_hidden": true,
            "last_path": "C:\\"
        }"#;
        let res = parse_and_migrate_str(raw_custom).unwrap();
        assert!(res.migrated);
        assert_eq!(res.config.theme, "dark");
        assert_eq!(res.config.surface_tone, "tonal");
        assert_eq!(res.config.accent_mode, "custom");
        assert_eq!(res.config.hue, 200.0);
        assert!(is_valid_hex_color(&res.config.custom_hex));
        assert_eq!(res.config.bg_scope, "window");
        assert!(res.config.auto_check_updates);
        assert!(!res.config.auto_download_updates);
        assert!(!res.config.smart_folder_split);
        assert!(!res.config.group_by_date);
        assert!(res.legacy_gdrive_auth.is_none());

        // Legacy `main` config with hue near known preset (272° -> indigo, 243° -> blue) -> accent_mode = "preset"
        let raw_indigo = r#"{"theme": "dark", "hue": 272}"#;
        let res_indigo = parse_and_migrate_str(raw_indigo).unwrap();
        assert!(res_indigo.migrated);
        assert_eq!(res_indigo.config.accent_mode, "preset");
        assert_eq!(res_indigo.config.accent_preset, "indigo");

        let raw_blue = r#"{"theme": "dark", "hue": 243}"#;
        let res_blue = parse_and_migrate_str(raw_blue).unwrap();
        assert!(res_blue.migrated);
        assert_eq!(res_blue.config.accent_mode, "preset");
        assert_eq!(res_blue.config.accent_preset, "blue");

        // Legacy `main` config with hue 360 -> normalized to 0.0 + accent_mode = "custom"
        let raw_360 = r#"{"theme": "dark", "hue": 360}"#;
        let res_360 = parse_and_migrate_str(raw_360).unwrap();
        assert!(res_360.migrated);
        assert_eq!(res_360.config.hue, 0.0);
        assert_eq!(res_360.config.accent_mode, "custom");
    }

    #[test]
    fn test_legacy_main_config_persisted_on_disk_and_idempotent() {
        let tmp = std::env::temp_dir().join(format!("rika_cfg_upgrade_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let cfg_file = tmp.join("config.json");

        // Write a minimal 15-field legacy main config with out-of-range hue: 360
        fs::write(
            &cfg_file,
            r#"{"theme":"dark","hue":360,"view_mode":"list","sort_by":"name","sort_asc":true}"#,
        )
        .unwrap();

        let (loaded, _) = load_config_from_path(&cfg_file);
        assert_eq!(loaded.hue, 0.0);
        assert_eq!(loaded.accent_mode, "custom");

        // Disk file MUST now contain the upgraded full schema (surface_tone, accent_mode, auto_check_updates, etc.)
        let disk_raw = fs::read_to_string(&cfg_file).unwrap();
        assert!(disk_raw.contains("\"surface_tone\""));
        assert!(disk_raw.contains("\"accent_mode\""));
        assert!(disk_raw.contains("\"auto_check_updates\""));
        assert!(!disk_raw.contains("gdrive_auth"));

        // Re-parsing the already-upgraded file must be idempotent (migrated == false)
        let reparsed = parse_and_migrate_str(&disk_raw).unwrap();
        assert!(!reparsed.migrated);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_migrate_pr1_fields_and_extract_gdrive_auth() {
        let raw = r#"{
            "theme": "dark_gray",
            "accent_preset": "orange",
            "custom_hex": null,
            "sidebar_theme": "obsidian",
            "sidebar_bg_photo_path": "C:\\wall\\rico.jpg",
            "sidebar_bg_blur": 20,
            "sidebar_bg_dim": 50,
            "sidebar_opacity": 75,
            "font_family": "unbounded",
            "list_density": "standard",
            "show_onedrive": false,
            "language": "ru",
            "expand_this_pc_current": true,
            "gdrive_auth": {
                "connected": true,
                "email": "test@example.com",
                "access_token": "ya29.secret"
            }
        }"#;
        let res = parse_and_migrate_str(raw).unwrap();
        assert!(res.migrated);
        assert_eq!(res.config.theme, "dark");
        assert_eq!(res.config.surface_tone, "neutral");
        assert_eq!(res.config.accent_preset, "coral");
        assert_eq!(res.config.custom_hex, "#7C8CF8");
        assert_eq!(res.config.sidebar_tone, "contrast");
        assert_eq!(res.config.bg_photo_path.as_deref(), Some(r"C:\wall\rico.jpg"));
        assert_eq!(res.config.bg_scope, "sidebar");
        assert_eq!(res.config.bg_blur, 20);
        assert_eq!(res.config.bg_dim, 50);
        assert_eq!(res.config.surface_opacity, 75);
        assert_eq!(res.config.font_family, "rika");
        assert_eq!(res.config.list_density, "normal");
        assert!(res.config.hidden_clouds.contains(&"onedrive".to_string()));
        assert!(res.legacy_gdrive_auth.is_some());

        // Serialized RikaConfig MUST NOT contain gdrive_auth or removed keys
        let out = serde_json::to_string(&res.config).unwrap();
        assert!(!out.contains("gdrive_auth"));
        assert!(!out.contains("access_token"));
        assert!(!out.contains("show_onedrive"));
        assert!(!out.contains("sidebar_theme"));
        assert!(!out.contains("expand_this_pc_current"));
        assert!(!out.contains("\"language\""));
    }

    #[test]
    fn test_migrate_accent_modes_and_bounds_clamping() {
        let raw_win = r#"{"accent_preset": "windows", "sidebar_theme": "accent"}"#;
        let res_win = parse_and_migrate_str(raw_win).unwrap();
        assert_eq!(res_win.config.accent_mode, "windows");
        assert_eq!(res_win.config.accent_preset, "indigo");
        assert_eq!(res_win.config.sidebar_tone, "tinted");

        let raw_custom = r#"{
            "accent_preset": "pink",
            "hue": 999.0,
            "custom_hex": "javascript:alert(1)",
            "sidebar_width": 9999,
            "bg_blur": 200,
            "bg_dim": 150,
            "surface_opacity": 5,
            "ui_scale": 250,
            "theme": "invalid"
        }"#;
        let res = parse_and_migrate_str(raw_custom).unwrap();
        assert_eq!(res.config.accent_preset, "rose");
        assert_eq!(res.config.hue, 0.0);
        assert_eq!(res.config.custom_hex, "#7C8CF8");
        assert_eq!(res.config.sidebar_width, 420);
        assert_eq!(res.config.bg_blur, 48);
        assert_eq!(res.config.bg_dim, 85);
        assert_eq!(res.config.surface_opacity, 35);
        assert_eq!(res.config.ui_scale, 125);
        assert_eq!(res.config.theme, "dark");
    }

    #[test]
    fn test_corrupt_config_backup_and_atomic_save() {
        let tmp = std::env::temp_dir().join(format!("rika_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let cfg_file = tmp.join("config.json");
        fs::write(&cfg_file, "{ broken json !!!").unwrap();

        let (loaded, legacy) = load_config_from_path(&cfg_file);
        assert!(legacy.is_none());
        assert_eq!(loaded.theme, "dark");
        let bak = tmp.join("config.json.bak");
        assert!(bak.exists());
        assert_eq!(fs::read_to_string(&bak).unwrap(), "{ broken json !!!");

        // Atomic overwrite test
        let mut updated = loaded.clone();
        updated.sidebar_width = 300;
        save_config_to_path(&updated, &cfg_file).unwrap();
        let (reloaded, _) = load_config_from_path(&cfg_file);
        assert_eq!(reloaded.sidebar_width, 300);
        assert!(!tmp.join("config.json.tmp").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
