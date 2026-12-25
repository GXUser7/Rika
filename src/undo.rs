//! Safe local Undo stack (`Ctrl+Z`) for Rika file operations.
//!
//! Safety invariants:
//! - Never overwrites an unrelated file that appeared at the original path after the action.
//! - Reversing copy/duplicate/non-empty creation sends items to the Windows Recycle Bin
//!   instead of permanently destroying user data.
//! - Reversing batch renames uses the same two-phase staging move as `rename_batch`,
//!   so cyclic swaps roll back cleanly.

use crate::delete_ops;
use crate::fs_ops;
use serde::Serialize;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

const MAX_UNDO_HISTORY: usize = 40;

#[derive(Debug, Clone)]
pub enum UndoEntry {
    /// Moving items from `src` -> `dst`; undo moves `dst` -> `src` without replacing.
    Moved {
        pairs: Vec<(String, String)>,
        label: String,
    },
    /// Copying or duplicating created `paths`; undo moves them to Recycle Bin.
    Copied {
        paths: Vec<String>,
        label: String,
    },
    /// Newly created empty folder or file; undo removes if untouched, or sends to Recycle Bin.
    Created {
        path: String,
        is_dir: bool,
        label: String,
    },
    /// Single or batch rename `(old_path, new_path)`; undo renames `new_path` -> `old_path`.
    Renamed {
        pairs: Vec<(String, String)>,
        label: String,
    },
    /// Moved items into a newly created folder; undo moves them back and removes folder if empty.
    MovedToNewFolder {
        folder: String,
        pairs: Vec<(String, String)>,
        label: String,
    },
    /// Soft-deleted to Windows Recycle Bin; undo restores matching recent items by original path.
    Trashed {
        paths: Vec<String>,
        deleted_at_sec: i64,
        label: String,
    },
}

impl UndoEntry {
    pub fn label(&self) -> &str {
        match self {
            Self::Moved { label, .. }
            | Self::Copied { label, .. }
            | Self::Created { label, .. }
            | Self::Renamed { label, .. }
            | Self::MovedToNewFolder { label, .. }
            | Self::Trashed { label, .. } => label,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UndoOutcome {
    pub label: String,
    pub restored_paths: Vec<String>,
    pub affected_paths: Vec<String>,
    #[serde(skip)]
    pub tag_remaps: Vec<(String, String)>,
}

#[derive(Default)]
pub struct UndoStack {
    entries: VecDeque<UndoEntry>,
}

impl UndoStack {
    pub fn push(&mut self, entry: UndoEntry) {
        if self.entries.len() >= MAX_UNDO_HISTORY {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.entries.back().map(UndoEntry::label)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn pop(&mut self) -> Option<UndoEntry> {
        self.entries.pop_back()
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

fn move_single_back_no_replace(from: &Path, to: &Path) -> Result<(), String> {
    if !from.exists() {
        return Err(format!(
            "Элемент «{}» уже перемещён или удалён",
            from.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| from.display().to_string())
        ));
    }
    let Some(parent) = to.parent() else {
        return Err("Некорректный исходный путь".into());
    };
    if !parent.is_dir() {
        return Err(format!("Исходная папка «{}» больше не существует", parent.display()));
    }
    if to.exists() {
        return Err(format!(
            "Невозможно отменить: «{}» уже существует в исходной папке",
            to.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| to.display().to_string())
        ));
    }

    // Fast same-volume move without replacing existing targets.
    if fs_ops::move_item_no_replace(from, to).is_ok() {
        return Ok(());
    }

    // Cross-volume fallback: copy to destination (already verified non-existent) then remove source.
    fs_ops::copy_path_to_exact(from, to)?;
    if from.is_dir() {
        fs::remove_dir_all(from)
            .map_err(|e| format!("Скопировано обратно, но не удалось удалить «{}»: {e}", from.display()))?;
    } else {
        fs::remove_file(from)
            .map_err(|e| format!("Скопировано обратно, но не удалось удалить «{}»: {e}", from.display()))?;
    }
    Ok(())
}

pub fn execute_undo(entry: UndoEntry) -> Result<UndoOutcome, String> {
    match entry {
        UndoEntry::Moved { pairs, label } => {
            if pairs.is_empty() {
                return Err("Нет элементов для отмены перемещения".into());
            }
            let mut restored = Vec::with_capacity(pairs.len());
            let mut affected = Vec::with_capacity(pairs.len() * 2);
            let mut tag_remaps = Vec::with_capacity(pairs.len());

            // Pre-check destinations before moving so partial failures are rare.
            for (orig, current) in &pairs {
                let from = Path::new(current);
                let to = Path::new(orig);
                if !from.exists() {
                    return Err(format!(
                        "Не удалось отменить: «{}» не найден",
                        from.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| current.clone())
                    ));
                }
                if to.exists() {
                    return Err(format!(
                        "Не удалось отменить: путь «{}» уже занят",
                        to.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| orig.clone())
                    ));
                }
            }

            for (orig, current) in pairs {
                move_single_back_no_replace(Path::new(&current), Path::new(&orig))?;
                affected.push(current.clone());
                affected.push(orig.clone());
                tag_remaps.push((current, orig.clone()));
                restored.push(orig);
            }

            Ok(UndoOutcome {
                label,
                restored_paths: restored,
                affected_paths: affected,
                tag_remaps,
            })
        }

        UndoEntry::Copied { paths, label } => {
            let existing: Vec<String> = paths
                .into_iter()
                .filter(|p| Path::new(p).exists())
                .collect();
            if existing.is_empty() {
                return Err("Скопированные элементы уже удалены или перемещены".into());
            }
            let del = delete_ops::delete_to_trash_checked(&existing)?;
            if !del.failed.is_empty() {
                return Err(del.failed[0].message.clone());
            }
            if !del.needs_permanent_confirm.is_empty() && del.deleted == 0 {
                return Err(
                    "Не удалось отправить копии в Корзину (Корзина недоступна на этом диске)"
                        .into(),
                );
            }
            Ok(UndoOutcome {
                label,
                restored_paths: Vec::new(),
                affected_paths: existing,
                tag_remaps: Vec::new(),
            })
        }

        UndoEntry::Created {
            path,
            is_dir,
            label,
        } => {
            let p = Path::new(&path);
            if !p.exists() {
                return Err("Созданный элемент уже удалён или перемещён".into());
            }
            if is_dir {
                // Only remove directly if completely empty; otherwise move to Recycle Bin safely.
                let is_empty = fs::read_dir(p)
                    .map(|mut rd| rd.next().is_none())
                    .unwrap_or(false);
                if is_empty {
                    fs::remove_dir(p).map_err(|e| format!("Не удалось удалить папку: {e}"))?;
                } else {
                    let del = delete_ops::delete_to_trash_checked(std::slice::from_ref(&path))?;
                    if !del.failed.is_empty() {
                        return Err(del.failed[0].message.clone());
                    }
                    if del.deleted == 0 {
                        return Err("Папка не пуста и не может быть перемещена в Корзину".into());
                    }
                }
            } else {
                let is_empty = fs::metadata(p).map(|m| m.len() == 0).unwrap_or(false);
                if is_empty {
                    fs::remove_file(p).map_err(|e| format!("Не удалось удалить файл: {e}"))?;
                } else {
                    let del = delete_ops::delete_to_trash_checked(std::slice::from_ref(&path))?;
                    if !del.failed.is_empty() {
                        return Err(del.failed[0].message.clone());
                    }
                    if del.deleted == 0 {
                        return Err("Файл был изменён и не может быть перемещён в Корзину".into());
                    }
                }
            }
            Ok(UndoOutcome {
                label,
                restored_paths: Vec::new(),
                affected_paths: vec![path],
                tag_remaps: Vec::new(),
            })
        }

        UndoEntry::Renamed { pairs, label } => {
            if pairs.is_empty() {
                return Err("Нет переименованных элементов для отмены".into());
            }
            let reverse_pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(old_p, new_p)| (new_p.clone(), old_p.clone()))
                .collect();
            let restored_bufs = fs_ops::rename_pairs(&reverse_pairs)?;
            let restored: Vec<String> = restored_bufs
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let mut affected = Vec::with_capacity(pairs.len() * 2);
            for (old_p, new_p) in &pairs {
                affected.push(new_p.clone());
                affected.push(old_p.clone());
            }
            Ok(UndoOutcome {
                label,
                restored_paths: restored,
                affected_paths: affected,
                tag_remaps: reverse_pairs,
            })
        }

        UndoEntry::MovedToNewFolder {
            folder,
            pairs,
            label,
        } => {
            let mut restored = Vec::with_capacity(pairs.len());
            let mut affected = vec![folder.clone()];
            let mut tag_remaps = Vec::with_capacity(pairs.len());

            for (orig, current) in &pairs {
                if Path::new(orig).exists() {
                    return Err(format!(
                        "Не удалось отменить: путь «{}» уже занят",
                        Path::new(orig)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| orig.clone())
                    ));
                }
                if !Path::new(current).exists() {
                    return Err(format!(
                        "Не удалось отменить: «{}» больше не в папке",
                        Path::new(current)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| current.clone())
                    ));
                }
            }

            for (orig, current) in pairs {
                move_single_back_no_replace(Path::new(&current), Path::new(&orig))?;
                affected.push(current.clone());
                affected.push(orig.clone());
                tag_remaps.push((current, orig.clone()));
                restored.push(orig);
            }

            // Remove the container folder only if it is now completely empty.
            let folder_p = Path::new(&folder);
            if folder_p.is_dir()
                && fs::read_dir(folder_p)
                    .map(|mut rd| rd.next().is_none())
                    .unwrap_or(false)
            {
                let _ = fs::remove_dir(folder_p);
            }

            Ok(UndoOutcome {
                label,
                restored_paths: restored,
                affected_paths: affected,
                tag_remaps,
            })
        }

        UndoEntry::Trashed {
            paths,
            deleted_at_sec,
            label,
        } => {
            let restored = fs_ops::restore_recent_trash_by_paths(&paths, deleted_at_sec)?;
            Ok(UndoOutcome {
                label,
                affected_paths: restored.clone(),
                restored_paths: restored,
                tag_remaps: Vec::new(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rika_undo_{name}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn undo_move_rename_and_create_respect_conflicts() {
        let root = make_tmp("ops");
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();

        // 1. Move + Undo Move
        let src = root.join("hello.txt");
        let dst = sub.join("hello.txt");
        fs::write(&src, b"payload").unwrap();
        fs::rename(&src, &dst).unwrap();

        let moved_entry = UndoEntry::Moved {
            pairs: vec![(
                src.to_string_lossy().into_owned(),
                dst.to_string_lossy().into_owned(),
            )],
            label: "Перемещение".into(),
        };

        // Conflict guard: if an unrelated file now occupies `src`, undo refuses instead of overwriting.
        fs::write(&src, b"new_data").unwrap();
        assert!(execute_undo(moved_entry.clone()).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"new_data");
        fs::remove_file(&src).unwrap();

        let out = execute_undo(moved_entry).unwrap();
        assert_eq!(out.restored_paths.len(), 1);
        assert_eq!(fs::read(&src).unwrap(), b"payload");
        assert!(!dst.exists());

        // 2. Batch swap rename + Undo Rename
        let a = root.join("Photo (1).jpg");
        let b = root.join("Photo (2).jpg");
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        let renamed = fs_ops::rename_batch(
            &[
                b.to_string_lossy().into_owned(),
                a.to_string_lossy().into_owned(),
            ],
            "Photo",
        )
        .unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"B");
        assert_eq!(fs::read(&b).unwrap(), b"A");

        let undo_batch = UndoEntry::Renamed {
            pairs: vec![
                (
                    b.to_string_lossy().into_owned(),
                    renamed[0].to_string_lossy().into_owned(),
                ),
                (
                    a.to_string_lossy().into_owned(),
                    renamed[1].to_string_lossy().into_owned(),
                ),
            ],
            label: "Массовое переименование".into(),
        };
        execute_undo(undo_batch).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"A");
        assert_eq!(fs::read(&b).unwrap(), b"B");

        // 3. Create empty folder + Undo
        let fresh = root.join("EmptyDir");
        fs::create_dir(&fresh).unwrap();
        execute_undo(UndoEntry::Created {
            path: fresh.to_string_lossy().into_owned(),
            is_dir: true,
            label: "Создание папки".into(),
        })
        .unwrap();
        assert!(!fresh.exists());

        fs::remove_dir_all(root).unwrap();
    }
}
