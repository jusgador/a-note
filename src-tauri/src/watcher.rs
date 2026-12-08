#[cfg(any(target_os = "android", target_os = "ios"))]
use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager};

use crate::background;
use crate::commands::AppState;
use crate::models::{NoteUpdatedEvent, VaultNotesReloadedEvent};
use crate::sticky;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
    use tauri::AppHandle;

    use super::{report_refused_copies, trigger_external_merge};

    pub struct VaultWatcherManager {
        watchers: Mutex<HashMap<String, RecommendedWatcher>>,
    }

    impl Default for VaultWatcherManager {
        fn default() -> Self {
            Self {
                watchers: Mutex::new(HashMap::new()),
            }
        }
    }

    impl VaultWatcherManager {
        pub fn watch_vault(&self, app: AppHandle, vault_id: String, vault_dir: PathBuf) {
            if !vault_dir.exists() {
                return;
            }
            let debounce_seq = Arc::new(AtomicU64::new(0));
            let merge_pending = Arc::new(AtomicBool::new(false));
            let refused_seen: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
            let vid = vault_id.clone();
            let app_for_cb = app.clone();
            let seq_for_cb = Arc::clone(&debounce_seq);

            let watcher_res =
                notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                    let Ok(event) = res else {
                        return;
                    };
                    let relevant_kind = matches!(
                        event.kind,
                        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Any
                    );
                    let removed = matches!(event.kind, EventKind::Remove(_));
                    if !relevant_kind && !removed {
                        return;
                    }
                    let touches_snote = event.paths.iter().any(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|ext| ext.eq_ignore_ascii_case("snote"))
                            .unwrap_or(false)
                    });
                    // Also `vault.snote.rejected-*`, whose removal ends the warning about it
                    let touches_vault_file = event.paths.iter().any(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase().contains(".snote"))
                    });
                    if !touches_vault_file {
                        return;
                    }
                    if relevant_kind && touches_snote {
                        merge_pending.store(true, Ordering::SeqCst);
                    }

                    let ticket = seq_for_cb.fetch_add(1, Ordering::SeqCst) + 1;
                    let seq_clone = Arc::clone(&seq_for_cb);
                    let merge_clone = Arc::clone(&merge_pending);
                    let refused_clone = Arc::clone(&refused_seen);
                    let app_clone = app_for_cb.clone();
                    let vid_clone = vid.clone();

                    std::thread::spawn(move || {
                        // Debounce rapid multi-event bursts from OneDrive / Google Drive Desktop
                        std::thread::sleep(Duration::from_millis(450));
                        if seq_clone.load(Ordering::SeqCst) != ticket {
                            return;
                        }
                        if merge_clone.swap(false, Ordering::SeqCst) {
                            trigger_external_merge(&app_clone, &vid_clone);
                        }
                        report_refused_copies(&app_clone, &vid_clone, &refused_clone);
                    });
                });

            if let Ok(mut watcher) = watcher_res {
                if watcher.watch(&vault_dir, RecursiveMode::NonRecursive).is_ok() {
                    if let Ok(mut guard) = self.watchers.lock() {
                        guard.insert(vault_id, watcher);
                    }
                }
            }
        }

        pub fn unwatch_vault(&self, vault_id: &str) {
            if let Ok(mut guard) = self.watchers.lock() {
                guard.remove(vault_id);
            }
        }

        pub fn unwatch_vaults(&self, vault_ids: &[String]) {
            if let Ok(mut guard) = self.watchers.lock() {
                for id in vault_ids {
                    guard.remove(id);
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use desktop::VaultWatcherManager;

#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Default)]
pub struct VaultWatcherManager;

#[cfg(any(target_os = "android", target_os = "ios"))]
impl VaultWatcherManager {
    pub fn watch_vault(&self, _app: AppHandle, _vault_id: String, _vault_dir: PathBuf) {}
    pub fn unwatch_vault(&self, _vault_id: &str) {}
    pub fn unwatch_vaults(&self, _vault_ids: &[String]) {}
}

#[allow(dead_code)]
/// Tells the page when the copies of the vault the app refused (`VaultSummary::refused_copies`)
/// change, so that the warning about them appears or goes away without waiting for a reload.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn report_refused_copies(
    app: &AppHandle,
    vault_id: &str,
    seen: &std::sync::Mutex<Option<Vec<String>>>,
) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let now = match state.manager.lock() {
        Ok(mgr) => mgr.refused_copies(vault_id),
        Err(_) => return,
    };
    let Ok(mut last) = seen.lock() else {
        return;
    };
    if last.as_ref() != Some(&now) {
        *last = Some(now);
        let _ = app.emit("vault:refused-copies", vault_id.to_string());
    }
}

pub fn trigger_external_merge(app: &AppHandle, vault_id: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    let (report_opt, updated_sticky_notes) = {
        let Ok(mut mgr) = state.manager.lock() else {
            return;
        };
        let was_unlocked = mgr.unlocked.contains_key(vault_id);
        let report_opt = mgr.sync_external_disk_change(vault_id).unwrap_or_default();
        if was_unlocked && !mgr.unlocked.contains_key(vault_id) {
            drop(mgr);
            background::notify_vault_locked_by_sync(app, vault_id);
            return;
        }
        if report_opt.is_none() {
            return;
        }
        let open_ids = sticky::list_currently_open_sticky_ids(app);
        let mut sticky_notes = Vec::new();
        for note_id in open_ids {
            if let Ok(n) = mgr.get_note(vault_id, &note_id) {
                sticky_notes.push(n);
            }
        }
        (report_opt, sticky_notes)
    };

    if let Some(report) = report_opt {
        background::notify_removed_notes(app, vault_id, &report.removed_note_ids);
        background::notify_vault_retired(app, vault_id, &report);
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: report.vault_id,
                source: report.source,
                notes_added: report.notes_added,
                notes_updated: report.notes_updated,
                notes_removed: report.removed_note_ids.len(),
                conflicts_created: report.conflicts_created,
            },
        );
        for note in updated_sticky_notes {
            let _ = app.emit(
                "note:updated",
                NoteUpdatedEvent {
                    vault_id: vault_id.to_string(),
                    note,
                },
            );
        }
    }
}
