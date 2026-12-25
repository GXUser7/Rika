//! Keep file operations alive from IPC acceptance through the worker's return.
//! A progress card can be dismissed or appear late and is not a lifetime signal.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type ChangeObserver = Arc<dyn Fn(usize) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Operations {
    count: Arc<AtomicUsize>,
    on_change: Option<ChangeObserver>,
}

pub struct Operation {
    count: Arc<AtomicUsize>,
    on_change: Option<ChangeObserver>,
}

impl std::fmt::Debug for Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Operation")
            .field("active_count", &self.count.load(Ordering::Relaxed))
            .finish()
    }
}

impl Operations {
    pub fn with_observer(observer: impl Fn(usize) + Send + Sync + 'static) -> Self {
        Self {
            count: Arc::new(AtomicUsize::new(0)),
            on_change: Some(Arc::new(observer)),
        }
    }

    pub fn track(&self, method: &str) -> Option<Operation> {
        if !matches!(
            method,
            "copy_or_move"
                | "duplicate_items"
                | "move_to_new_folder"
                | "compress_zip"
                | "compress_7z"
                | "compress_rar"
                | "extract_archive"
                | "rename_batch"
                | "delete_items"
                | "delete_items_permanent"
                | "trash_restore"
                | "trash_purge"
                | "trash_empty"
                | "undo_last_action"
                | "gdrive_upload"
                | "gdrive_pick_and_upload"
                | "gdrive_download"
                | "gdrive_move"
                | "gdrive_delete"
        ) {
            return None;
        }
        let next = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(obs) = &self.on_change {
            obs(next);
        }
        Some(Operation {
            count: Arc::clone(&self.count),
            on_change: self.on_change.clone(),
        })
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    pub fn busy(&self) -> bool {
        self.count() != 0
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        let prev = self.count.fetch_sub(1, Ordering::SeqCst);
        let next = prev.saturating_sub(1);
        if let Some(obs) = &self.on_change {
            obs(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn queued_and_overlapping_writes_keep_the_process_alive() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        let ops = Operations::with_observer(move |n| {
            seen_clone.lock().unwrap().push(n);
        });
        let receiver = ops.clone();
        let queued = receiver.track("extract_archive").unwrap();
        assert!(ops.busy()); // even before the worker starts
        assert_eq!(ops.count(), 1);
        let moving = receiver.track("copy_or_move").unwrap();
        assert_eq!(ops.count(), 2);
        std::thread::spawn(move || drop(queued)).join().unwrap();
        assert!(ops.busy());
        assert_eq!(ops.count(), 1);
        drop(moving);
        assert!(!ops.busy());
        assert_eq!(ops.count(), 0);
        assert_eq!(*seen.lock().unwrap(), vec![1, 2, 1, 0]);
    }

    #[test]
    fn worker_error_and_dropped_request_release_their_guards() {
        let ops = Operations::default();
        let fail = || -> Result<(), ()> {
            let _guard = ops.track("compress_7z").unwrap();
            Err(())
        };
        assert!(fail().is_err());
        assert!(!ops.busy());
        drop(ops.track("duplicate_items"));
        drop(ops.track("undo_last_action"));
        assert!(!ops.busy());
    }

    #[test]
    fn closing_does_not_wait_for_background_reads_or_the_close_rpc_itself() {
        let ops = Operations::default();
        for method in [
            "win_close",
            "win_to_tray",
            "read_dir",
            "read_preview",
            "analyze_properties",
            "updater_check",
            "check_transfer_conflicts",
        ] {
            assert!(ops.track(method).is_none());
        }
        assert!(!ops.busy());
    }
}
