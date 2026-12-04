use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::cloud;
use crate::commands::AppState;
use crate::models::{
    CloudProvider, CloudSyncReport, NoteDeletedEvent, NoteUpdatedEvent, SyncMergeReport,
    VaultNotesReloadedEvent,
};
use crate::shortcuts;
use crate::sticky;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PendingMainAction {
    OpenNote {
        #[serde(rename = "vaultId")]
        vault_id: String,
        #[serde(rename = "noteId")]
        note_id: String,
    },
    NeedUnlockToast,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncStatusEvent {
    pub vault_id: String,
    pub syncing: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct MainWindowGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

pub struct BackgroundServices {
    last_activity: Mutex<Instant>,
    cloud_sync_in_flight: Mutex<HashSet<String>>,
    last_cloud_sync_attempt: Mutex<HashMap<String, Instant>>,
    sync_on_save_deadlines: Mutex<HashMap<String, Instant>>,
}

impl Default for BackgroundServices {
    fn default() -> Self {
        Self {
            last_activity: Mutex::new(Instant::now()),
            cloud_sync_in_flight: Mutex::new(HashSet::new()),
            last_cloud_sync_attempt: Mutex::new(HashMap::new()),
            sync_on_save_deadlines: Mutex::new(HashMap::new()),
        }
    }
}

impl BackgroundServices {
    pub fn touch_activity(&self) {
        if let Ok(mut guard) = self.last_activity.lock() {
            *guard = Instant::now();
        }
    }

    pub fn idle_duration(&self) -> Duration {
        self.last_activity
            .lock()
            .map(|t| t.elapsed())
            .unwrap_or_default()
    }

    pub fn schedule_sync_on_save(&self, vault_id: &str) {
        if let Ok(mut map) = self.sync_on_save_deadlines.lock() {
            map.insert(vault_id.to_string(), Instant::now() + Duration::from_secs(3));
        }
    }

    pub fn clear_vault_timers(&self, vault_id: &str) {
        if let Ok(mut map) = self.last_cloud_sync_attempt.lock() {
            map.remove(vault_id);
        }
        if let Ok(mut map) = self.sync_on_save_deadlines.lock() {
            map.remove(vault_id);
        }
    }

    pub fn clear_vaults_timers(&self, vault_ids: &[String]) {
        if let Ok(mut map) = self.last_cloud_sync_attempt.lock() {
            for vid in vault_ids {
                map.remove(vid);
            }
        }
        if let Ok(mut map) = self.sync_on_save_deadlines.lock() {
            for vid in vault_ids {
                map.remove(vid);
            }
        }
    }

    pub fn mark_cloud_sync_attempt(&self, vault_id: &str) {
        if let Ok(mut map) = self.last_cloud_sync_attempt.lock() {
            map.insert(vault_id.to_string(), Instant::now());
        }
    }

    pub fn is_sync_in_flight(&self, vault_id: &str) -> bool {
        self.cloud_sync_in_flight
            .lock()
            .map(|set| set.contains(vault_id))
            .unwrap_or(false)
    }

    fn try_acquire_sync_lock(&self, vault_id: &str) -> bool {
        if let Ok(mut set) = self.cloud_sync_in_flight.lock() {
            set.insert(vault_id.to_string())
        } else {
            false
        }
    }

    fn release_sync_lock(&self, vault_id: &str) {
        if let Ok(mut set) = self.cloud_sync_in_flight.lock() {
            set.remove(vault_id);
        }
    }

    fn take_due_sync_on_save(&self, now: Instant) -> Vec<String> {
        let Ok(mut map) = self.sync_on_save_deadlines.lock() else {
            return vec![];
        };
        let due: Vec<String> = map
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(vid, _)| vid.clone())
            .collect();
        for vid in &due {
            map.remove(vid);
        }
        due
    }

    fn collect_due_periodic_syncs(&self, candidates: Vec<(String, u32)>, now: Instant) -> Vec<String> {
        let Ok(mut map) = self.last_cloud_sync_attempt.lock() else {
            return vec![];
        };
        let in_flight = self
            .cloud_sync_in_flight
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();

        // Prune vaults that are no longer unlocked/configured
        let active_ids: HashSet<&str> = candidates.iter().map(|(id, _)| id.as_str()).collect();
        map.retain(|k, _| active_ids.contains(k.as_str()));

        let mut due = Vec::new();
        for (vid, interval_secs) in candidates {
            let interval = Duration::from_secs(interval_secs.max(10) as u64);
            match map.get(&vid).copied() {
                None => {
                    // Seed first interval from unlock/startup so we don't fire immediately
                    map.insert(vid, now);
                }
                Some(last) => {
                    if !in_flight.contains(&vid) && now.saturating_duration_since(last) >= interval {
                        map.insert(vid.clone(), now);
                        due.push(vid);
                    }
                }
            }
        }
        due
    }
}

struct SyncFlightGuard {
    app: AppHandle,
    vault_id: String,
}

impl Drop for SyncFlightGuard {
    fn drop(&mut self) {
        if let Some(state) = self.app.try_state::<AppState>() {
            state.background.release_sync_lock(&self.vault_id);
            state.background.mark_cloud_sync_attempt(&self.vault_id);
        }
        let _ = self.app.emit(
            "cloud:sync-status",
            CloudSyncStatusEvent {
                vault_id: self.vault_id.clone(),
                syncing: false,
            },
        );
    }
}

pub fn schedule_cloud_sync_on_save_if_enabled(app: &AppHandle, vault_id: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let should_schedule = state
        .manager
        .lock()
        .ok()
        .map(|mgr| {
            mgr.unlocked.contains_key(vault_id)
                && mgr
                    .registry
                    .vaults
                    .iter()
                    .find(|v| v.id == vault_id)
                    .and_then(|v| v.cloud_sync.as_ref())
                    .map(|cfg| cfg.sync_on_save)
                    .unwrap_or(false)
        })
        .unwrap_or(false);

    if should_schedule {
        state.background.schedule_sync_on_save(vault_id);
    }
}

/// Core bidirectional cloud sync used by both manual IPC calls and the background scheduler.
/// Safe to invoke whether the `main` WebView2 window is open, hidden, or hibernated.
pub async fn run_cloud_sync_for_vault(
    app: &AppHandle,
    vault_id: &str,
) -> Result<CloudSyncReport, String> {
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| "Estado da aplicação indisponível.".to_string())?;

    if !state.background.try_acquire_sync_lock(vault_id) {
        return Err(crate::i18n::tr(
            "Sincronização já está em andamento para este cofre.",
            "Sync is already in progress for this vault.",
        )
        .to_string());
    }

    let _guard = SyncFlightGuard {
        app: app.clone(),
        vault_id: vault_id.to_string(),
    };

    let _ = app.emit(
        "cloud:sync-status",
        CloudSyncStatusEvent {
            vault_id: vault_id.to_string(),
            syncing: true,
        },
    );

    let (cfg, oauth, local_dir, is_unlocked) = {
        let mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let entry = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| "Cofre não encontrado.".to_string())?;
        let cfg = entry.cloud_sync.clone().ok_or_else(|| {
            "Este cofre não está vinculado ao Google Drive nem ao OneDrive.".to_string()
        })?;
        let oauth = mgr.registry.settings.oauth.clone();
        let dir = PathBuf::from(&entry.path);
        let unlocked = mgr.unlocked.contains_key(vault_id);
        (cfg, oauth, dir, unlocked)
    };

    if !is_unlocked {
        return Err(
            "Destrave o cofre primeiro para executar o merge seguro nota-por-nota com a nuvem."
                .into(),
        );
    }

    // 1. Download remote vault.snote snapshot (if exists)
    let snap = cloud::download_remote_vault_snapshot(&cfg, &oauth).await?;
    let source_label = match cfg.provider {
        CloudProvider::GoogleDrive => "google-drive",
        CloudProvider::OneDrive => "onedrive",
    };

    // 2. Note-by-note merge in VaultManager if remote vault.snote existed
    let (report, should_upload, replace_remote, policy, updated_sticky_notes) = {
        let mut mgr = state.manager.lock().map_err(|e| e.to_string())?;
        if !mgr.unlocked.contains_key(vault_id) {
            return Err("Cofre foi trancado durante a sincronização.".into());
        }
        let (report, should_upload, replace_remote) = match snap.remote_vault_bytes {
            Some(ref remote_bytes) => {
                let outcome = mgr
                    .merge_remote_envelope_bytes(vault_id, remote_bytes, source_label)
                    .map_err(|e| e.to_string())?;
                (outcome.report, outcome.should_upload, outcome.replace_remote)
            }
            // Remote doesn't have vault.snote yet -> upload our local vault
            None => (SyncMergeReport::default(), true, false),
        };
        let policy = mgr.blob_sync_policy(vault_id).map_err(|e| e.to_string())?;

        let mut sticky_notes = Vec::new();
        if report.notes_added > 0 || report.notes_updated > 0 || report.conflicts_created > 0 {
            let open_ids = sticky::list_currently_open_sticky_ids(app);
            for nid in open_ids {
                if let Ok(n) = mgr.get_note(vault_id, &nid) {
                    sticky_notes.push(n);
                }
            }
        }
        (report, should_upload, replace_remote, policy, sticky_notes)
    };
    let (merge_added, merge_updated, conflicts) = (
        report.notes_added,
        report.notes_updated,
        report.conflicts_created,
    );
    // Before any network step: even if the upload fails, these notes are already gone locally
    notify_removed_notes(app, vault_id, &report.removed_note_ids);

    // 3. Upload merged vault.snote (if needed)
    let final_file_id = if should_upload {
        Some(
            cloud::upload_vault_file(
                &cfg,
                &snap.token,
                &local_dir,
                snap.remote_vault_file_id.as_deref(),
                replace_remote,
                policy.encrypted,
            )
            .await?,
        )
    } else {
        snap.remote_vault_file_id.clone()
    };

    // From this point the cloud holds an encrypted vault.snote (ours, or one we could decrypt).
    // Stop accepting unencrypted copies right now, not after the attachments: a failure there
    // would otherwise leave the vault open to forged copies for as long as it lasted.
    let policy = {
        let mut mgr = state.manager.lock().map_err(|e| e.to_string())?;
        if policy.encrypted {
            mgr.clear_accept_open_remote(vault_id)
                .map_err(|e| e.to_string())?;
        }
        let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
            c.remote_vault_file_id = final_file_id.clone();
        });
        // The network steps above took time. Decide about attachments with what the vault is
        // now: rules taken while it was still open would store attachments unencrypted.
        let fresh = mgr.blob_sync_policy(vault_id).map_err(|_| {
            crate::i18n::tr(
                "Cofre foi trancado durante a sincronização.",
                "The vault was locked during the sync.",
            )
            .to_string()
        })?;
        if fresh.encrypted != policy.encrypted {
            return Err(crate::i18n::tr(
                "A criptografia do cofre mudou durante a sincronização. Sincronize de novo.",
                "The vault's encryption changed during the sync. Sync again.",
            )
            .into());
        }
        fresh
    };

    // 4. Incremental blobs/*.sblob sync
    let (blobs_uploaded, blobs_downloaded) =
        cloud::sync_blobs(&cfg, &snap.token, &local_dir, &policy).await?;

    let synced_at = Utc::now().to_rfc3339();
    let msg = format!(
        "Sincronizado (+{} novas, {} atualizadas, {} conflitos, {} anexos enviados, {} baixados)",
        merge_added, merge_updated, conflicts, blobs_uploaded, blobs_downloaded
    );

    // 5. Persist sync timestamp & status in registry
    {
        let mut mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
            c.last_synced_at = Some(synced_at.clone());
            c.last_sync_status = Some(msg.clone());
        });
    }

    // 6. Notify main board (if awake) & floating stickies if anything changed
    let removed = report.removed_note_ids.len();
    if merge_added > 0 || merge_updated > 0 || removed > 0 || conflicts > 0 || blobs_downloaded > 0 {
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: vault_id.to_string(),
                source: source_label.to_string(),
                notes_added: merge_added,
                notes_updated: merge_updated,
                notes_removed: removed,
                conflicts_created: conflicts,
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

    Ok(CloudSyncReport {
        vault_id: vault_id.to_string(),
        provider: cfg.provider,
        merged_notes_added: merge_added,
        merged_notes_updated: merge_updated,
        conflicts_created: conflicts,
        blobs_uploaded,
        blobs_downloaded,
        uploaded_vault: should_upload,
        synced_at,
        message: msg,
    })
}

fn spawn_silent_cloud_sync(app: AppHandle, vault_id: String) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = run_cloud_sync_for_vault(&app, &vault_id).await {
            // Nobody is waiting for this result: leave the reason visible in the cloud settings,
            // otherwise a blocked sync (e.g. tampered cloud copy) would go unnoticed.
            if let Some(state) = app.try_state::<AppState>() {
                if let Ok(mut mgr) = state.manager.lock() {
                    let cfg = mgr.get_vault_entry(&vault_id).and_then(|v| v.cloud_sync);
                    if let Some(mut cfg) = cfg {
                        cfg.last_sync_status = Some(e);
                        let _ = mgr.set_cloud_sync(&vault_id, Some(cfg));
                    }
                }
            }
        }
    });
}

/// Closes everything that still shows notes permanently deleted on another device.
pub fn notify_removed_notes(app: &AppHandle, vault_id: &str, note_ids: &[String]) {
    if note_ids.is_empty() {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut mgr) = state.manager.lock() {
            for id in note_ids {
                let _ = mgr.remove_sticky_state(id);
            }
        }
    }
    for id in note_ids {
        let _ = sticky::close_sticky_window(app, id, false);
        let _ = app.emit(
            "note:deleted",
            NoteDeletedEvent {
                vault_id: vault_id.to_string(),
                note_id: id.clone(),
            },
        );
    }
}

/// Reacts to a vault that stopped being unlocked during a merge because another device encrypted it.
pub fn notify_vault_locked_by_sync(app: &AppHandle, vault_id: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        state.watcher.unwatch_vault(vault_id);
        state.background.clear_vault_timers(vault_id);
    }
    sticky::hide_stickies_for_vaults(app, &[vault_id.to_string()]);
    let _ = app.emit("vault:locked", vault_id);
}

/// Starts the single Rust background loop that handles:
/// 1) Auto-lock after `auto_lock_minutes` of inactivity (works even when WebView2 is hibernated)
/// 2) Debounced cloud sync on note save/edit/delete
/// 3) Periodic cloud sync for all unlocked cloud-linked vaults
pub fn start_background_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tick: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tick = tick.wrapping_add(1);

            let Some(state) = app.try_state::<AppState>() else {
                continue;
            };
            let now = Instant::now();

            // 1. Debounced sync-on-save (checked every second for responsiveness)
            let due_on_save = state.background.take_due_sync_on_save(now);
            for vid in due_on_save {
                spawn_silent_cloud_sync(app.clone(), vid);
            }

            // 2. Auto-lock & periodic cloud sync (checked every 5 seconds)
            if tick % 5 != 0 {
                continue;
            }

            let (auto_lock_minutes, has_unlocked_encrypted, periodic_candidates) = {
                let Ok(mgr) = state.manager.lock() else {
                    continue;
                };
                let minutes = mgr.registry.settings.auto_lock_minutes;
                let has_enc = mgr
                    .registry
                    .vaults
                    .iter()
                    .any(|v| v.encrypted && mgr.unlocked.contains_key(&v.id));

                let candidates: Vec<(String, u32)> = mgr
                    .registry
                    .vaults
                    .iter()
                    .filter(|v| mgr.unlocked.contains_key(&v.id))
                    .filter_map(|v| {
                        let cfg = v.cloud_sync.as_ref()?;
                        let secs = if cfg.sync_interval_seconds == 0 {
                            0
                        } else if cfg.auto_sync {
                            cfg.sync_interval_seconds
                        } else {
                            0
                        };
                        if secs > 0 {
                            Some((v.id.clone(), secs))
                        } else {
                            None
                        }
                    })
                    .collect();

                (minutes, has_enc, candidates)
            };

            // Auto-lock by inactivity
            if auto_lock_minutes > 0 && has_unlocked_encrypted {
                let limit = Duration::from_secs(auto_lock_minutes as u64 * 60);
                if state.background.idle_duration() >= limit {
                    state.background.touch_activity();
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        shortcuts::trigger_lock_all_vaults(&handle);
                    });
                    continue;
                }
            }

            // Periodic cloud sync for unlocked linked vaults
            let due_periodic = state
                .background
                .collect_due_periodic_syncs(periodic_candidates, now);
            for vid in due_periodic {
                spawn_silent_cloud_sync(app.clone(), vid);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounced_sync_on_save_fires_after_deadline() {
        let bg = BackgroundServices::default();
        bg.schedule_sync_on_save("v1");
        let early = bg.take_due_sync_on_save(Instant::now());
        assert!(early.is_empty());

        let later = bg.take_due_sync_on_save(Instant::now() + Duration::from_secs(4));
        assert_eq!(later, vec!["v1".to_string()]);

        // Consumed once fired
        let again = bg.take_due_sync_on_save(Instant::now() + Duration::from_secs(10));
        assert!(again.is_empty());
    }

    #[test]
    fn periodic_sync_seeds_first_then_fires_after_interval() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        let due0 = bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], t0);
        assert!(due0.is_empty());

        let due1 = bg.collect_due_periodic_syncs(
            vec![("v1".into(), 60)],
            t0 + Duration::from_secs(30),
        );
        assert!(due1.is_empty());

        let due2 = bg.collect_due_periodic_syncs(
            vec![("v1".into(), 60)],
            t0 + Duration::from_secs(61),
        );
        assert_eq!(due2, vec!["v1".to_string()]);
    }

    #[test]
    fn running_sync_is_visible_until_it_ends() {
        let bg = BackgroundServices::default();
        assert!(!bg.is_sync_in_flight("v1"));
        assert!(bg.try_acquire_sync_lock("v1"));
        assert!(bg.is_sync_in_flight("v1"));
        assert!(!bg.is_sync_in_flight("v2"));
        bg.release_sync_lock("v1");
        assert!(!bg.is_sync_in_flight("v1"));
    }

    #[test]
    fn clear_vault_timers_resets_tracking() {
        let bg = BackgroundServices::default();
        bg.schedule_sync_on_save("v1");
        bg.mark_cloud_sync_attempt("v1");
        bg.clear_vault_timers("v1");
        let due = bg.take_due_sync_on_save(Instant::now() + Duration::from_secs(10));
        assert!(due.is_empty());
    }
}
