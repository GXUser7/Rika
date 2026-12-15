//! Keep file operations alive from IPC acceptance through the worker's return.
//! A progress card can be dismissed or appear late and is not a lifetime signal.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Default)]
pub struct Operations(Arc<AtomicUsize>);

#[derive(Debug)]
pub struct Operation(Arc<AtomicUsize>);

impl Operations {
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
                | "gdrive_upload"
                | "gdrive_pick_and_upload"
                | "gdrive_download"
                | "gdrive_move"
                | "gdrive_delete"
        ) {
            return None;
        }
        self.0.fetch_add(1, Ordering::SeqCst);
        Some(Operation(Arc::clone(&self.0)))
    }

    pub fn busy(&self) -> bool {
        self.0.load(Ordering::SeqCst) != 0
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_and_overlapping_writes_keep_the_process_alive() {
        let ops = Operations::default();
        let receiver = ops.clone();
        let queued = receiver.track("extract_archive").unwrap();
        assert!(ops.busy()); // even before the worker starts
        let moving = receiver.track("copy_or_move").unwrap();
        std::thread::spawn(move || drop(queued)).join().unwrap();
        assert!(ops.busy());
        drop(moving);
        assert!(!ops.busy());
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
        assert!(!ops.busy());
    }

    #[test]
    fn closing_does_not_wait_for_background_reads_or_the_close_rpc_itself() {
        let ops = Operations::default();
        for method in [
            "win_close",
            "read_dir",
            "read_preview",
            "analyze_properties",
            "updater_check",
        ] {
            assert!(ops.track(method).is_none());
        }
        assert!(!ops.busy());
    }
}
