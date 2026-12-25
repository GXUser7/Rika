//! Persistent file and folder tags for Rika (`%APPDATA%\Rika\tags.json`).
//!
//! - Stores user-defined color tags and path-to-tag assignments atomically.
//! - Automatically remaps tags on rename, batch rename, move, and `Ctrl+Z` undo
//!   (including descendants of moved/renamed folders).
//! - Builds virtual `__TAG__::<id>` listings compatible with Rika's standard file views.

use crate::config;
use crate::fs_ops::{self, DirListing, FsEntry};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const TAG_PREFIX: &str = "__TAG__::";

pub const ALLOWED_TAG_COLORS: &[&str] = &[
    "coral", "blue", "green", "purple", "amber", "teal", "rose", "indigo", "slate",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagDef {
    pub id: String,
    pub name: String,
    pub color: String, // preset name from ALLOWED_TAG_COLORS or #RRGGBB
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct TagAssignmentRecord {
    display_path: String,
    tag_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TagsStore {
    pub tags: Vec<TagDef>,
    /// Keyed by normalized lowercase Windows path (without trailing slash except drive root).
    assignments: HashMap<String, TagAssignmentRecord>,
}

impl Default for TagsStore {
    fn default() -> Self {
        Self {
            tags: default_tags(),
            assignments: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TagDefWithCount {
    pub id: String,
    pub name: String,
    pub color: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TagsPublicState {
    pub tags: Vec<TagDefWithCount>,
    /// Map of normalized lowercase path -> list of tag IDs (for instant UI lookups).
    pub by_path: HashMap<String, Vec<String>>,
}

fn default_tags() -> Vec<TagDef> {
    vec![
        TagDef {
            id: "important".into(),
            name: "Важное".into(),
            color: "coral".into(),
        },
        TagDef {
            id: "work".into(),
            name: "Работа".into(),
            color: "blue".into(),
        },
        TagDef {
            id: "personal".into(),
            name: "Личное".into(),
            color: "green".into(),
        },
        TagDef {
            id: "study".into(),
            name: "Учёба".into(),
            color: "purple".into(),
        },
        TagDef {
            id: "archive".into(),
            name: "Архив".into(),
            color: "amber".into(),
        },
        TagDef {
            id: "ideas".into(),
            name: "Идеи".into(),
            color: "teal".into(),
        },
    ]
}

pub fn tags_file_path() -> PathBuf {
    config::config_dir().join("tags.json")
}

pub fn normalize_tag_path_key(raw: &str) -> String {
    let norm = raw.trim().replace('/', "\\");
    let stripped = if let Some(rest) = norm.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = norm.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        norm
    };
    let lower = stripped.to_lowercase();
    if lower.len() > 3 {
        lower.trim_end_matches('\\').to_string()
    } else {
        lower
    }
}

fn normalize_display_path(raw: &str) -> String {
    let norm = raw.trim().replace('/', "\\");
    if norm.len() > 3 {
        norm.trim_end_matches('\\').to_string()
    } else {
        norm
    }
}

fn sanitize_color(color: &str) -> String {
    let c = color.trim();
    if ALLOWED_TAG_COLORS.iter().any(|&p| p.eq_ignore_ascii_case(c)) {
        return c.to_ascii_lowercase();
    }
    if config::is_valid_hex_color(c) {
        return c.to_uppercase();
    }
    "blue".to_string()
}

fn validate_tag_name(name: &str) -> Result<String, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Введите название тега".into());
    }
    if clean.chars().count() > 40 {
        return Err("Название тега не должно превышать 40 символов".into());
    }
    if clean.chars().any(|c| (c as u32) < 0x20 || c == '\x7f') {
        return Err("Название тега содержит недопустимые символы".into());
    }
    Ok(clean.to_string())
}

pub fn load_tags() -> TagsStore {
    let path = tags_file_path();
    if !path.is_file() {
        return TagsStore::default();
    }
    match fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<TagsStore>(&raw).ok())
    {
        Some(mut store) => {
            store.sanitize();
            store
        }
        None => TagsStore::default(),
    }
}

pub fn save_tags(store: &TagsStore) -> Result<(), String> {
    save_tags_to_path(&tags_file_path(), store)
}

fn save_tags_to_path(path: &Path, store: &TagsStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Не удалось создать папку для тегов: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("Ошибка сериализации тегов: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = File::create(&tmp)
            .map_err(|e| format!("Не удалось создать временный файл тегов: {e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Ошибка записи тегов: {e}"))?;
        let _ = f.sync_all();
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e2| {
            let _ = fs::remove_file(&tmp);
            format!("Не удалось сохранить tags.json: {e} / {e2}")
        })?;
    }
    Ok(())
}

impl TagsStore {
    pub fn sanitize(&mut self) {
        let mut seen_ids = HashSet::new();
        self.tags.retain(|t| {
            let id_ok = !t.id.trim().is_empty() && seen_ids.insert(t.id.clone());
            id_ok && !t.name.trim().is_empty()
        });
        for t in &mut self.tags {
            t.name = t.name.trim().to_string();
            t.color = sanitize_color(&t.color);
        }
        let valid_ids: HashSet<String> = self.tags.iter().map(|t| t.id.clone()).collect();
        self.assignments.retain(|k, rec| {
            if k.is_empty() || rec.display_path.trim().is_empty() {
                return false;
            }
            let mut dedup = HashSet::new();
            rec.tag_ids
                .retain(|id| valid_ids.contains(id) && dedup.insert(id.clone()));
            !rec.tag_ids.is_empty()
        });
    }

    pub fn to_public_state(&self) -> TagsPublicState {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut by_path: HashMap<String, Vec<String>> = HashMap::with_capacity(self.assignments.len());
        for (key, rec) in &self.assignments {
            if rec.tag_ids.is_empty() {
                continue;
            }
            for tid in &rec.tag_ids {
                *counts.entry(tid.as_str()).or_insert(0) += 1;
            }
            by_path.insert(key.clone(), rec.tag_ids.clone());
        }
        let tags = self
            .tags
            .iter()
            .map(|t| TagDefWithCount {
                id: t.id.clone(),
                name: t.name.clone(),
                color: t.color.clone(),
                count: counts.get(t.id.as_str()).copied().unwrap_or(0),
            })
            .collect();
        TagsPublicState { tags, by_path }
    }

    pub fn create_tag(&mut self, name: &str, color: &str) -> Result<TagDef, String> {
        let clean_name = validate_tag_name(name)?;
        if self
            .tags
            .iter()
            .any(|t| t.name.to_lowercase() == clean_name.to_lowercase())
        {
            return Err(format!("Тег «{clean_name}» уже существует"));
        }
        if self.tags.len() >= 64 {
            return Err("Достигнут лимит тегов (64)".into());
        }
        let mut seq = self.tags.len() + 1;
        let id = loop {
            let cand = format!("tag_{seq}");
            if !self.tags.iter().any(|t| t.id == cand) {
                break cand;
            }
            seq += 1;
        };
        let def = TagDef {
            id,
            name: clean_name,
            color: sanitize_color(color),
        };
        self.tags.push(def.clone());
        Ok(def)
    }

    pub fn update_tag(&mut self, id: &str, name: &str, color: &str) -> Result<TagDef, String> {
        let clean_name = validate_tag_name(name)?;
        if self
            .tags
            .iter()
            .any(|t| t.id != id && t.name.to_lowercase() == clean_name.to_lowercase())
        {
            return Err(format!("Тег «{clean_name}» уже существует"));
        }
        let tag = self
            .tags
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| "Тег не найден".to_string())?;
        tag.name = clean_name;
        tag.color = sanitize_color(color);
        Ok(tag.clone())
    }

    pub fn delete_tag(&mut self, id: &str) -> Result<(), String> {
        let before = self.tags.len();
        self.tags.retain(|t| t.id != id);
        if self.tags.len() == before {
            return Err("Тег не найден".into());
        }
        self.assignments.retain(|_, rec| {
            rec.tag_ids.retain(|tid| tid != id);
            !rec.tag_ids.is_empty()
        });
        Ok(())
    }

    pub fn set_items_tag(&mut self, paths: &[String], tag_id: &str, assign: bool) -> Result<usize, String> {
        if !self.tags.iter().any(|t| t.id == tag_id) {
            return Err("Тег не найден".into());
        }
        let mut changed = 0usize;
        for raw in paths {
            if raw.trim().is_empty() || raw.starts_with("__") {
                continue;
            }
            let key = normalize_tag_path_key(raw);
            if key.is_empty() {
                continue;
            }
            if assign {
                let rec = self.assignments.entry(key).or_insert_with(|| TagAssignmentRecord {
                    display_path: normalize_display_path(raw),
                    tag_ids: Vec::new(),
                });
                rec.display_path = normalize_display_path(raw);
                if !rec.tag_ids.iter().any(|t| t == tag_id) {
                    rec.tag_ids.push(tag_id.to_string());
                    changed += 1;
                }
            } else if let Some(rec) = self.assignments.get_mut(&key) {
                let before = rec.tag_ids.len();
                rec.tag_ids.retain(|t| t != tag_id);
                if rec.tag_ids.len() != before {
                    changed += 1;
                }
                if rec.tag_ids.is_empty() {
                    self.assignments.remove(&key);
                }
            }
        }
        Ok(changed)
    }

    /// Remap tagged paths after rename/move/undo (including descendants of moved folders).
    /// Returns `true` if any assignment changed.
    pub fn remap_paths(&mut self, pairs: &[(String, String)]) -> bool {
        if pairs.is_empty() || self.assignments.is_empty() {
            return false;
        }
        let mut changed = false;
        for (old_raw, new_raw) in pairs {
            let old_key = normalize_tag_path_key(old_raw);
            let new_key = normalize_tag_path_key(new_raw);
            let new_disp = normalize_display_path(new_raw);
            if old_key.is_empty() || new_key.is_empty() || old_key == new_key {
                // Even for case-only rename, update display_path if present.
                if !old_key.is_empty()
                    && let Some(rec) = self.assignments.get_mut(&old_key)
                    && rec.display_path != new_disp
                {
                    rec.display_path = new_disp;
                    changed = true;
                }
                continue;
            }
            let old_prefix = if old_key.ends_with('\\') {
                old_key.clone()
            } else {
                format!("{old_key}\\")
            };
            let matching: Vec<String> = self
                .assignments
                .keys()
                .filter(|k| *k == &old_key || k.starts_with(&old_prefix))
                .cloned()
                .collect();

            for key in matching {
                let Some(mut rec) = self.assignments.remove(&key) else {
                    continue;
                };
                let (mapped_key, mapped_disp) = if key == old_key {
                    (new_key.clone(), new_disp.clone())
                } else {
                    // Preserve original casing of the relative suffix after old_raw
                    let suffix_len = key.len() - old_key.len();
                    let disp_norm = normalize_display_path(&rec.display_path);
                    let suffix = if disp_norm.len() >= suffix_len {
                        &disp_norm[disp_norm.len() - suffix_len..]
                    } else {
                        &key[old_key.len()..]
                    };
                    let joined_disp = format!("{}{suffix}", new_disp.trim_end_matches('\\'));
                    (normalize_tag_path_key(&joined_disp), joined_disp)
                };
                rec.display_path = mapped_disp;
                if let Some(existing) = self.assignments.get_mut(&mapped_key) {
                    existing.display_path = rec.display_path;
                    for tid in rec.tag_ids {
                        if !existing.tag_ids.contains(&tid) {
                            existing.tag_ids.push(tid);
                        }
                    }
                } else {
                    self.assignments.insert(mapped_key, rec);
                }
                changed = true;
            }
        }
        changed
    }

    /// Remove assignments for permanently deleted paths (and their descendants).
    pub fn prune_deleted_paths(&mut self, paths: &[String]) -> bool {
        if paths.is_empty() || self.assignments.is_empty() {
            return false;
        }
        let keys: Vec<String> = paths
            .iter()
            .map(|p| normalize_tag_path_key(p))
            .filter(|k| !k.is_empty())
            .collect();
        let before = self.assignments.len();
        self.assignments.retain(|k, _| {
            !keys.iter().any(|del| {
                k == del
                    || (k.len() > del.len()
                        && k.starts_with(del.as_str())
                        && k.as_bytes().get(del.len()) == Some(&b'\\'))
            })
        });
        self.assignments.len() != before
    }

    /// List live filesystem entries currently carrying `tag_id`.
    pub fn list_entries_for_tag(&self, tag_id: &str) -> Result<DirListing, String> {
        let tag = self
            .tags
            .iter()
            .find(|t| t.id == tag_id)
            .ok_or_else(|| "Тег не найден".to_string())?;
        let mut entries: Vec<FsEntry> = Vec::new();
        for rec in self.assignments.values() {
            if !rec.tag_ids.iter().any(|tid| tid == tag_id) {
                continue;
            }
            if let Some(entry) = fs_ops::read_entry_metadata(Path::new(&rec.display_path)) {
                entries.push(entry);
            }
        }
        Ok(DirListing {
            path: format!("{TAG_PREFIX}{tag_id}"),
            name: format!("Тег: {}", tag.name),
            parent: Some("__PC__".to_string()),
            entries,
            drive_free_bytes: None,
            drive_letter: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn tags_crud_remap_and_persistence_roundtrip() {
        let mut store = TagsStore::default();
        assert!(store.tags.len() >= 6);

        let custom = store.create_tag("Срочно", "#FF4488").unwrap();
        assert_eq!(custom.color, "#FF4488");
        assert!(store.create_tag("срочно", "blue").is_err());

        let folder = r"C:\Work\Alpha";
        let nested = r"C:\Work\Alpha\doc.txt";
        store
            .set_items_tag(&[folder.into(), nested.into()], &custom.id, true)
            .unwrap();
        assert_eq!(
            store.to_public_state().tags.iter().find(|t| t.id == custom.id).unwrap().count,
            2
        );

        // Moving folder remaps both the folder and its nested file.
        assert!(store.remap_paths(&[(folder.into(), r"D:\Archive\Alpha".into())]));
        let pub_state = store.to_public_state();
        assert!(pub_state.by_path.contains_key(r"d:\archive\alpha"));
        assert!(pub_state.by_path.contains_key(r"d:\archive\alpha\doc.txt"));
        assert!(!pub_state.by_path.contains_key(r"c:\work\alpha"));

        // Save and reload roundtrip
        let tmp = std::env::temp_dir().join(format!(
            "rika_tags_test_{}_{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        save_tags_to_path(&tmp, &store).unwrap();
        let raw = fs::read_to_string(&tmp).unwrap();
        let reloaded: TagsStore = serde_json::from_str(&raw).unwrap();
        assert_eq!(reloaded.tags.len(), store.tags.len());
        assert!(reloaded.to_public_state().by_path.contains_key(r"d:\archive\alpha\doc.txt"));
        let _ = fs::remove_file(tmp);

        // Deleting tag cleans all assignments
        store.delete_tag(&custom.id).unwrap();
        assert!(store.to_public_state().by_path.is_empty());
    }
}
