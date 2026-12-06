use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::cloud;
use crate::commands::AppState;
use crate::i18n::{is_pt, tr};
use crate::models::{
    CloudProvider, CloudSyncConfig, CloudSyncReport, NoteDeletedEvent, NoteUpdatedEvent,
    OAuthClientSettings, VaultNotesReloadedEvent,
};
use crate::shortcuts;
use crate::sticky;
use crate::sync;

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

/// First retry after a failed sync; each further failure doubles the wait, up to `RETRY_MAX`.
const RETRY_FIRST: Duration = Duration::from_secs(15);
const RETRY_MAX: Duration = Duration::from_secs(300);
/// Coming back to the app syncs a vault whose last attempt is at least this old.
const RESUME_MIN_GAP: Duration = Duration::from_secs(60);
/// Delay before the sync started by coming back to the app, so the network is up again.
const RESUME_DELAY: Duration = Duration::from_secs(1);
/// Wait after a save before the sync it starts, so a burst of edits goes in one sync.
const SAVE_DEBOUNCE: Duration = Duration::from_secs(3);

pub struct BackgroundServices {
    last_activity: Mutex<Instant>,
    cloud_sync_in_flight: Mutex<HashSet<String>>,
    last_cloud_sync_attempt: Mutex<HashMap<String, Instant>>,
    /// Syncs waiting to start: after a save (debounced), a failure (retry) or a return to the app.
    sync_on_save_deadlines: Mutex<HashMap<String, Instant>>,
    /// Failed syncs in a row, per vault, for the retry backoff.
    sync_failures: Mutex<HashMap<String, u32>>,
    /// Local changes counted per vault, so a sync knows whether one came in while it ran.
    change_counts: Mutex<HashMap<String, u64>>,
    /// The app is out of sight (Android `onPause`). Android soon cuts the network of an app in
    /// the background, so a save made now syncs at once instead of after `SAVE_DEBOUNCE`.
    in_background: AtomicBool,
}

impl Default for BackgroundServices {
    fn default() -> Self {
        Self {
            last_activity: Mutex::new(Instant::now()),
            cloud_sync_in_flight: Mutex::new(HashSet::new()),
            last_cloud_sync_attempt: Mutex::new(HashMap::new()),
            sync_on_save_deadlines: Mutex::new(HashMap::new()),
            sync_failures: Mutex::new(HashMap::new()),
            change_counts: Mutex::new(HashMap::new()),
            in_background: AtomicBool::new(false),
        }
    }
}

/// Wait before the retry that follows `failures` failed syncs in a row (1 = the first failure).
fn retry_delay(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    RETRY_FIRST.saturating_mul(1u32 << doublings).min(RETRY_MAX)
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
        let now = Instant::now();
        let deadline = if self.is_in_background() {
            now
        } else {
            now + SAVE_DEBOUNCE
        };
        if let Ok(mut map) = self.sync_on_save_deadlines.lock() {
            map.insert(vault_id.to_string(), deadline);
        }
    }

    pub fn set_in_background(&self, value: bool) {
        self.in_background.store(value, Ordering::SeqCst);
    }

    pub fn is_in_background(&self) -> bool {
        self.in_background.load(Ordering::SeqCst)
    }

    /// Counts a local change to the vault and returns the new count.
    pub fn count_change(&self, vault_id: &str) -> u64 {
        self.change_counts
            .lock()
            .map(|mut map| {
                let count = map.entry(vault_id.to_string()).or_insert(0);
                *count = count.wrapping_add(1);
                *count
            })
            .unwrap_or(0)
    }

    pub fn change_count(&self, vault_id: &str) -> u64 {
        self.change_counts
            .lock()
            .map(|map| map.get(vault_id).copied().unwrap_or(0))
            .unwrap_or(0)
    }

    /// Leaving the app (Android `onPause`): sync now each vault in `vaults` that has changes not
    /// sent yet, while Android still lets the app use the network.
    pub fn schedule_syncs_on_suspend(&self, vaults: &[String], now: Instant) {
        for vid in vaults {
            self.schedule_sync_by(vid, now);
        }
    }

    /// Starts a sync for the vault at `deadline`, unless one is already due sooner.
    fn schedule_sync_by(&self, vault_id: &str, deadline: Instant) {
        if let Ok(mut map) = self.sync_on_save_deadlines.lock() {
            let entry = map.entry(vault_id.to_string()).or_insert(deadline);
            if deadline < *entry {
                *entry = deadline;
            }
        }
    }

    /// Records a failed sync and schedules the retry. Without it, a sync that failed (no network
    /// with the app in the background, for example) would wait for the next periodic sync, and an
    /// edit made just before leaving the app would stay on this device.
    pub fn schedule_retry_after_failure(&self, vault_id: &str, now: Instant) -> Duration {
        let failures = self
            .sync_failures
            .lock()
            .map(|mut map| {
                let count = map.entry(vault_id.to_string()).or_insert(0);
                *count = count.saturating_add(1);
                *count
            })
            .unwrap_or(1);
        let delay = retry_delay(failures);
        self.schedule_sync_by(vault_id, now + delay);
        delay
    }

    pub fn clear_sync_failures(&self, vault_id: &str) {
        if let Ok(mut map) = self.sync_failures.lock() {
            map.remove(vault_id);
        }
    }

    /// Back in the app (Android `onResume`): sync each vault whose last sync failed or whose
    /// last attempt is old enough to have missed changes. `vaults` holds the unlocked vaults with
    /// automatic sync and whether their last sync failed.
    pub fn schedule_syncs_on_resume(&self, vaults: &[(String, bool)], now: Instant) -> Vec<String> {
        let last_attempts = self
            .last_cloud_sync_attempt
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default();
        let mut scheduled = Vec::new();
        for (vid, last_failed) in vaults {
            let stale = last_attempts
                .get(vid)
                .is_none_or(|last| now.saturating_duration_since(*last) >= RESUME_MIN_GAP);
            if *last_failed || stale {
                self.schedule_sync_by(vid, now + RESUME_DELAY);
                scheduled.push(vid.clone());
            }
        }
        scheduled
    }

    pub fn clear_vault_timers(&self, vault_id: &str) {
        self.clear_vaults_timers(&[vault_id.to_string()]);
    }

    pub fn clear_vaults_timers(&self, vault_ids: &[String]) {
        for map in [&self.last_cloud_sync_attempt, &self.sync_on_save_deadlines] {
            if let Ok(mut map) = map.lock() {
                for vid in vault_ids {
                    map.remove(vid);
                }
            }
        }
        if let Ok(mut map) = self.sync_failures.lock() {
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

pub struct SyncFlightGuard {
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

/// Reserves the vault's cloud link until the returned guard is dropped: one sync at a time, and
/// none while the link is being changed.
pub fn hold_cloud_sync(app: &AppHandle, vault_id: &str) -> Result<SyncFlightGuard, String> {
    let acquired = app
        .try_state::<AppState>()
        .is_some_and(|state| state.background.try_acquire_sync_lock(vault_id));
    if !acquired {
        return Err(tr(
            "Há uma sincronização com a nuvem em andamento. Aguarde terminar e tente de novo.",
            "A cloud sync is in progress. Wait for it to finish and try again.",
        )
        .into());
    }
    Ok(SyncFlightGuard {
        app: app.clone(),
        vault_id: vault_id.to_string(),
    })
}

/// Called after every local change to a vault: marks a cloud-linked vault as having unsent
/// changes and, when it syncs on save, schedules that sync.
pub fn schedule_cloud_sync_on_save_if_enabled(app: &AppHandle, vault_id: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let (sync_on_save, newly_unsent) = {
        let Ok(mut mgr) = state.manager.lock() else {
            return;
        };
        if !mgr.unlocked.contains_key(vault_id) {
            return;
        }
        let Some(cfg) = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .and_then(|v| v.cloud_sync.clone())
        else {
            return;
        };
        state.background.count_change(vault_id);
        let newly_unsent = !cfg.has_unsent_changes;
        if newly_unsent {
            let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
                c.has_unsent_changes = true;
            });
        }
        (cfg.sync_on_save, newly_unsent)
    };

    if sync_on_save {
        state.background.schedule_sync_on_save(vault_id);
    }
    if newly_unsent {
        let _ = app.emit("cloud:unsent-changes", vault_id.to_string());
    }
}

/// Whether the vault syncs without being asked: on a timer or after each save.
fn syncs_automatically(cfg: &CloudSyncConfig) -> bool {
    (cfg.auto_sync && cfg.sync_interval_seconds > 0) || cfg.sync_on_save
}

/// A vault was just unlocked (or created, opened, imported). If it still has changes that no
/// sync sent, the app was closed before sending them: send them now.
pub fn sync_unsent_changes_after_unlock(app: &AppHandle, vault_id: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let pending = state.manager.lock().ok().is_some_and(|mgr| {
        mgr.unlocked.contains_key(vault_id)
            && mgr
                .registry
                .vaults
                .iter()
                .find(|v| v.id == vault_id)
                .and_then(|v| v.cloud_sync.as_ref())
                .is_some_and(|cfg| cfg.has_unsent_changes && syncs_automatically(cfg))
    });
    if pending {
        state.background.schedule_sync_by(vault_id, Instant::now());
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
    let _guard = hold_cloud_sync(app, vault_id)?;

    let _ = app.emit(
        "cloud:sync-status",
        CloudSyncStatusEvent {
            vault_id: vault_id.to_string(),
            syncing: true,
        },
    );

    let (cfg, oauth, is_unlocked) = {
        let mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let entry = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| "Cofre não encontrado.".to_string())?;
        let cfg = entry.cloud_sync.clone().ok_or_else(|| {
            tr(
                "Este cofre está só neste aparelho. Escolha uma nuvem para ele em Nuvem & Backup.",
                "This vault is only on this device. Choose a cloud for it under Cloud & Backup.",
            )
            .to_string()
        })?;
        let oauth = mgr.registry.settings.oauth.clone();
        let unlocked = mgr.unlocked.contains_key(vault_id);
        (cfg, oauth, unlocked)
    };

    if !is_unlocked {
        return Err(tr(
            "Destrave o cofre para sincronizar.",
            "Unlock the vault to sync.",
        )
        .into());
    }

    let changes_at_start = state.background.change_count(vault_id);
    let result = sync_linked_vault(app, &state, vault_id, &cfg, &oauth, changes_at_start).await;
    match &result {
        Ok(_) => state.background.clear_sync_failures(vault_id),
        Err(e) => {
            // Often nobody is waiting for this result (background sync): leave the reason visible
            // in the cloud settings, otherwise a blocked sync would go unnoticed.
            if let Ok(mut mgr) = state.manager.lock() {
                let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
                    c.last_sync_status = Some(e.clone());
                    c.last_sync_failed = true;
                });
            }
            state
                .background
                .schedule_retry_after_failure(vault_id, Instant::now());
        }
    }
    result
}

async fn sync_linked_vault(
    app: &AppHandle,
    state: &AppState,
    vault_id: &str,
    cfg: &CloudSyncConfig,
    oauth: &OAuthClientSettings,
    changes_at_start: u64,
) -> Result<CloudSyncReport, String> {
    let source_label = match cfg.provider {
        CloudProvider::GoogleDrive => "google-drive",
        CloudProvider::OneDrive => "onedrive",
    };
    let files = cloud::CloudFiles::connect(&cfg.provider, oauth).await?;

    // 1. Download the cloud vault.snote (if any) and merge it note by note. The rules live in
    //    `sync.rs`, where they are tested against an in-memory provider.
    let merged = sync::merge_phase(
        &state.manager,
        vault_id,
        &cfg.remote_folder_id,
        &files,
        source_label,
    )
    .await?;
    let report = &merged.report;
    let (merge_added, merge_updated, conflicts) = (
        report.notes_added,
        report.notes_updated,
        report.conflicts_created,
    );
    let mut updated_sticky_notes = Vec::new();
    if merge_added > 0 || merge_updated > 0 || conflicts > 0 {
        let mgr = state.manager.lock().map_err(|e| e.to_string())?;
        for nid in sticky::list_currently_open_sticky_ids(app) {
            if let Ok(n) = mgr.get_note(vault_id, &nid) {
                updated_sticky_notes.push(n);
            }
        }
    }
    // Before any network step: even if the upload fails, these notes are already gone locally
    notify_removed_notes(app, vault_id, &report.removed_note_ids);

    // 2. Upload the merged vault.snote (if needed), then incremental blobs/*.sblob sync
    let transfer = sync::transfer_phase(
        &state.manager,
        vault_id,
        &cfg.remote_folder_id,
        &files,
        &merged,
    )
    .await?;
    let (blobs_uploaded, blobs_downloaded) = (transfer.blobs_uploaded, transfer.blobs_downloaded);
    let should_upload = merged.should_upload;

    let synced_at = Utc::now().to_rfc3339();
    let msg = if is_pt() {
        format!(
            "Sincronizado (+{} novas, {} atualizadas, {} conflitos, {} anexos enviados, {} baixados)",
            merge_added, merge_updated, conflicts, blobs_uploaded, blobs_downloaded
        )
    } else {
        format!(
            "Synced (+{} new, {} updated, {} conflicts, {} attachments sent, {} downloaded)",
            merge_added, merge_updated, conflicts, blobs_uploaded, blobs_downloaded
        )
    };

    // 3. Persist sync timestamp & status in registry. A change saved after this sync started
    //    may have missed it, so it keeps the vault marked as having unsent changes.
    {
        let mut mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let all_sent = state.background.change_count(vault_id) == changes_at_start;
        let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
            c.last_synced_at = Some(synced_at.clone());
            c.last_sync_status = Some(msg.clone());
            c.last_sync_failed = false;
            if all_sent {
                c.has_unsent_changes = false;
            }
        });
    }

    // 4. Notify main board (if awake) & floating stickies if anything changed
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
        provider: cfg.provider.clone(),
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
        let _ = run_cloud_sync_for_vault(&app, &vault_id).await;
    });
}

/// The app came back to the foreground (Android `onResume`). In the background Android cuts the
/// app's network, so syncs that ran there failed; this one sends what is still only on the device
/// and brings in what changed elsewhere meanwhile.
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
pub fn on_app_resumed(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let vaults: Vec<(String, bool)> = {
        let Ok(mgr) = state.manager.lock() else {
            return;
        };
        mgr.registry
            .vaults
            .iter()
            .filter(|v| mgr.unlocked.contains_key(&v.id))
            .filter_map(|v| {
                let cfg = v.cloud_sync.as_ref()?;
                syncs_automatically(cfg)
                    .then(|| (v.id.clone(), cfg.last_sync_failed || cfg.has_unsent_changes))
            })
            .collect()
    };
    state.background.set_in_background(false);
    state
        .background
        .schedule_syncs_on_resume(&vaults, Instant::now());
}

/// The app left the screen (Android `onPause`). Android cuts the network of an app in the
/// background within seconds, and an edit saved just before would wait on this device for the
/// next time the app is opened. Sync now the vaults with unsent changes, and from here on sync
/// right after each save instead of waiting.
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
pub fn on_app_suspended(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    state.background.set_in_background(true);
    let vaults: Vec<String> = {
        let Ok(mgr) = state.manager.lock() else {
            return;
        };
        mgr.registry
            .vaults
            .iter()
            .filter(|v| mgr.unlocked.contains_key(&v.id))
            .filter(|v| {
                v.cloud_sync
                    .as_ref()
                    .is_some_and(|cfg| cfg.has_unsent_changes && syncs_automatically(cfg))
            })
            .map(|v| v.id.clone())
            .collect()
    };
    state
        .background
        .schedule_syncs_on_suspend(&vaults, Instant::now());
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
    fn retry_waits_double_after_each_failure_up_to_five_minutes() {
        let secs: Vec<u64> = (1..=7).map(|n| retry_delay(n).as_secs()).collect();
        assert_eq!(secs, vec![15, 30, 60, 120, 240, 300, 300]);
        assert_eq!(retry_delay(u32::MAX), RETRY_MAX);
    }

    #[test]
    fn failed_sync_is_retried_and_success_resets_the_backoff() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        assert_eq!(bg.schedule_retry_after_failure("v1", t0), Duration::from_secs(15));
        assert!(bg.take_due_sync_on_save(t0 + Duration::from_secs(14)).is_empty());
        assert_eq!(bg.take_due_sync_on_save(t0 + Duration::from_secs(15)), vec!["v1".to_string()]);

        assert_eq!(bg.schedule_retry_after_failure("v1", t0), Duration::from_secs(30));
        bg.clear_sync_failures("v1");
        assert_eq!(bg.schedule_retry_after_failure("v1", t0), Duration::from_secs(15));
    }

    #[test]
    fn retry_does_not_postpone_a_sooner_sync() {
        let bg = BackgroundServices::default();
        bg.schedule_sync_on_save("v1");
        bg.schedule_retry_after_failure("v1", Instant::now());
        let due = bg.take_due_sync_on_save(Instant::now() + Duration::from_secs(4));
        assert_eq!(due, vec!["v1".to_string()]);
    }

    #[test]
    fn resume_syncs_failed_and_stale_vaults_only() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.mark_cloud_sync_attempt("recent");
        bg.mark_cloud_sync_attempt("failed");
        let vaults = vec![
            ("recent".to_string(), false),
            ("failed".to_string(), true),
            ("never".to_string(), false),
        ];
        let mut now_due = bg.schedule_syncs_on_resume(&vaults, t0);
        now_due.sort();
        assert_eq!(now_due, vec!["failed".to_string(), "never".to_string()]);

        let mut fired = bg.take_due_sync_on_save(t0 + RESUME_DELAY);
        fired.sort();
        assert_eq!(fired, vec!["failed".to_string(), "never".to_string()]);

        let later = bg.schedule_syncs_on_resume(&vaults, t0 + RESUME_MIN_GAP + Duration::from_secs(1));
        assert!(later.contains(&"recent".to_string()));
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

    #[test]
    fn save_in_background_syncs_at_once() {
        let bg = BackgroundServices::default();
        bg.set_in_background(true);
        bg.schedule_sync_on_save("v1");
        assert_eq!(
            bg.take_due_sync_on_save(Instant::now()),
            vec!["v1".to_string()]
        );

        bg.set_in_background(false);
        bg.schedule_sync_on_save("v1");
        assert!(bg.take_due_sync_on_save(Instant::now()).is_empty());
    }

    #[test]
    fn suspend_brings_a_waiting_sync_forward() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.schedule_sync_on_save("v1");
        bg.schedule_retry_after_failure("v2", t0);
        bg.schedule_syncs_on_suspend(&["v1".to_string(), "v2".to_string()], t0);
        let mut due = bg.take_due_sync_on_save(t0);
        due.sort();
        assert_eq!(due, vec!["v1".to_string(), "v2".to_string()]);
    }

    #[test]
    fn change_count_tells_a_sync_about_changes_made_while_it_ran() {
        let bg = BackgroundServices::default();
        assert_eq!(bg.change_count("v1"), 0);
        let at_start = bg.change_count("v1");
        bg.count_change("v1");
        assert_ne!(bg.change_count("v1"), at_start);
        assert_eq!(bg.change_count("v2"), 0);
    }
}
