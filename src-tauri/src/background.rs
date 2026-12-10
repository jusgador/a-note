use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::cloud::{self, RemoteFiles};
use crate::commands::AppState;
use crate::i18n::{is_pt, tr};
use crate::lan::{self, client::LanError};
use crate::models::{
    CloudProvider, CloudSyncConfig, CloudSyncReport, LanSyncConfig, Note, NoteDeletedEvent,
    NoteUpdatedEvent, OAuthClientSettings, SyncMergeReport, VaultNotesReloadedEvent,
};
use crate::shortcuts;
use crate::sticky;
use crate::sync;
use crate::vault::SyncLink;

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
/// How long the cloud sync waits for the paired computer to answer. On the same network it
/// answers well within this and syncs first; away from it the cloud is not held back (leaving
/// the app, Android gives a sync only a few seconds of network).
const LAN_HEAD_START: Duration = Duration::from_millis(700);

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

/// How a sync of a vault ended, for what comes after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncEnd {
    /// Every place the vault syncs with got what this device had for it.
    Done,
    /// The cloud did its part, but the paired computer was not on this network and still lacks
    /// changes made here. Not a failure to report; but with nothing to try again, the computer
    /// would wait for the next edit or a return to the app, even after the device is back home.
    ComputerStillWaiting,
    Failed,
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

    /// Starts a sync for the vault within a second.
    pub fn request_sync_now(&self, vault_id: &str) {
        self.schedule_sync_by(vault_id, Instant::now());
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

    /// What follows a sync that ended in `end`: nothing when it did everything, otherwise a
    /// retry (returned), each one waiting longer.
    pub fn after_sync(&self, vault_id: &str, end: SyncEnd, now: Instant) -> Option<Duration> {
        match end {
            SyncEnd::Done => {
                self.clear_sync_failures(vault_id);
                None
            }
            SyncEnd::ComputerStillWaiting | SyncEnd::Failed => {
                Some(self.schedule_retry_after_failure(vault_id, now))
            }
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

    /// A sync of the vault ended (well or not): frees its link and records the attempt, so the
    /// periodic sync and the return to the app count from now.
    fn end_sync(&self, vault_id: &str) {
        self.release_sync_lock(vault_id);
        self.mark_cloud_sync_attempt(vault_id);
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
            state.background.end_sync(&self.vault_id);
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

/// Like `hold_cloud_sync`, but a sync already running (an automatic one, say) is waited for,
/// up to a minute, instead of refusing: changing the link is something the user asked for.
pub async fn hold_cloud_sync_waiting(
    app: &AppHandle,
    vault_id: &str,
) -> Result<SyncFlightGuard, String> {
    for _ in 0..120 {
        if let Ok(guard) = hold_cloud_sync(app, vault_id) {
            return Ok(guard);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    hold_cloud_sync(app, vault_id)
}

/// Called after every local change to a vault: marks a vault that syncs (with a cloud, with a
/// computer on the local network, or both) as having unsent changes and, when it syncs on save,
/// schedules that sync.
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
        let Some(entry) = mgr
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .filter(|v| v.has_sync_link())
        else {
            return;
        };
        state.background.count_change(vault_id);
        let mut newly_unsent = false;
        if let Some(cfg) = entry.cloud_sync.as_mut().filter(|c| !c.has_unsent_changes) {
            cfg.has_unsent_changes = true;
            newly_unsent = true;
        }
        if let Some(cfg) = entry.lan_sync.as_mut().filter(|c| !c.has_unsent_changes) {
            cfg.has_unsent_changes = true;
            newly_unsent = true;
        }
        let sync_on_save = entry.syncs_on_save();
        if newly_unsent {
            let _ = mgr.save_registry();
        }
        (sync_on_save, newly_unsent)
    };

    if sync_on_save {
        state.background.schedule_sync_on_save(vault_id);
    }
    if newly_unsent {
        let _ = app.emit("cloud:unsent-changes", vault_id.to_string());
    }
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
                .is_some_and(|v| v.has_unsent_changes() && v.syncs_automatically())
    });
    if pending {
        state.background.schedule_sync_by(vault_id, Instant::now());
    }
}

/// Syncs a vault with every place it is linked to: the paired computer on the local network
/// first (it answers at once or not at all), then the cloud. Used by both manual IPC calls and
/// the background scheduler. Safe to invoke whether the `main` WebView2 window is open, hidden,
/// or hibernated.
pub async fn run_cloud_sync_for_vault(
    app: &AppHandle,
    vault_id: &str,
) -> Result<CloudSyncReport, String> {
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| crate::i18n::tr("Estado da aplicação indisponível.", "The app state is unavailable.").to_string())?;
    let _guard = hold_cloud_sync(app, vault_id)?;

    let _ = app.emit(
        "cloud:sync-status",
        CloudSyncStatusEvent {
            vault_id: vault_id.to_string(),
            syncing: true,
        },
    );

    let (cloud_cfg, lan_cfg, oauth, is_unlocked) = {
        let mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let entry = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| crate::i18n::tr("Cofre não encontrado.", "Vault not found.").to_string())?;
        if !entry.has_sync_link() {
            return Err(tr(
                "Este cofre está só neste aparelho. Escolha uma nuvem ou um computador para ele em Configurações > Sincronização.",
                "This vault is only on this device. Choose a cloud or a computer for it under Settings > Sync.",
            )
            .into());
        }
        (
            entry.cloud_sync.clone(),
            entry.lan_sync.clone(),
            mgr.registry.settings.oauth.clone(),
            mgr.unlocked.contains_key(vault_id),
        )
    };

    if !is_unlocked {
        return Err(tr(
            "Destrave o cofre para sincronizar.",
            "Unlock the vault to sync.",
        )
        .into());
    }

    let changes_at_start = state.background.change_count(vault_id);

    // Look for the computer while deciding the order: it goes first if it answers at once
    let mut search = lan_cfg.as_ref().map(|cfg| {
        tokio::spawn(find_computer(app.clone(), vault_id.to_string(), cfg.clone()))
    });
    let found_early = match search.as_mut() {
        Some(search) => tokio::time::timeout(LAN_HEAD_START, search).await.ok(),
        None => None,
    };
    let mut lan_result = None;
    if let (Some(cfg), Some(found)) = (&lan_cfg, found_early) {
        search = None;
        let found = found.unwrap_or_else(|e| Err(LanError::Failed(e.to_string())));
        lan_result =
            Some(sync_with_computer(app, &state, vault_id, cfg, found, changes_at_start).await);
    }

    let cloud_result = match &cloud_cfg {
        Some(cfg) => {
            let result =
                sync_linked_vault(app, &state, vault_id, cfg, &oauth, changes_at_start).await;
            if let Err(e) = &result {
                // Often nobody is waiting for this result (background sync): leave the reason
                // visible in the cloud settings, otherwise a blocked sync would go unnoticed.
                if let Ok(mut mgr) = state.manager.lock() {
                    let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
                        c.last_sync_status = Some(e.clone());
                        c.last_sync_failed = true;
                    });
                }
            }
            Some(result)
        }
        None => None,
    };

    // The computer took longer to answer (or is not there): its turn comes after the cloud
    if let (Some(cfg), Some(search)) = (&lan_cfg, search) {
        let found = search
            .await
            .unwrap_or_else(|e| Err(LanError::Failed(e.to_string())));
        lan_result =
            Some(sync_with_computer(app, &state, vault_id, cfg, found, changes_at_start).await);
    }

    let computer_away = matches!(lan_result, Some(Err(LanError::Unreachable)));
    let peer_name = lan_cfg.as_ref().map(|c| c.peer_name.as_str()).unwrap_or_default();
    let result = combine_sync_results(cloud_result, lan_result, peer_name);
    let end = if result.is_err() {
        SyncEnd::Failed
    } else if computer_away && computer_lacks_changes(&state, vault_id) {
        SyncEnd::ComputerStillWaiting
    } else {
        SyncEnd::Done
    };
    state.background.after_sync(vault_id, end, Instant::now());
    result
}

/// Whether the computer the vault is paired with still lacks changes made here, in a vault that
/// syncs by itself (one the user syncs by hand is not retried behind their back).
fn computer_lacks_changes(state: &AppState, vault_id: &str) -> bool {
    state.manager.lock().ok().is_some_and(|mgr| {
        mgr.registry.vaults.iter().find(|v| v.id == vault_id).is_some_and(|v| {
            v.syncs_automatically() && v.lan_sync.as_ref().is_some_and(|c| c.has_unsent_changes)
        })
    })
}

/// What the whole sync amounts to. The two links are independent, so one working does not hide
/// that the other failed; but a computer that is simply not on this network is no failure when
/// the cloud did its part.
fn combine_sync_results(
    cloud: Option<Result<CloudSyncReport, String>>,
    lan: Option<Result<CloudSyncReport, LanError>>,
    peer_name: &str,
) -> Result<CloudSyncReport, String> {
    match (cloud, lan) {
        (Some(Err(e)), _) => Err(e),
        (_, Some(Err(LanError::Failed(e)))) => Err(e),
        (Some(Ok(report)), _) => Ok(report),
        (None, Some(Ok(report))) => Ok(report),
        (None, Some(Err(unreachable))) => Err(unreachable.message(peer_name)),
        (None, None) => Err(crate::i18n::tr("Cofre sem sincronização.", "The vault does not sync.").into()),
    }
}

/// What one sync did, whatever the place it synced with.
struct SyncDone {
    report: SyncMergeReport,
    updated_sticky_notes: Vec<Note>,
    blobs_uploaded: usize,
    blobs_downloaded: usize,
    uploaded_vault: bool,
    synced_at: String,
    message: String,
}

impl SyncDone {
    fn into_report(self, vault_id: &str, provider: Option<CloudProvider>) -> CloudSyncReport {
        CloudSyncReport {
            vault_id: vault_id.to_string(),
            provider,
            merged_notes_added: self.report.notes_added,
            merged_notes_updated: self.report.notes_updated,
            conflicts_created: self.report.conflicts_created,
            blobs_uploaded: self.blobs_uploaded,
            blobs_downloaded: self.blobs_downloaded,
            uploaded_vault: self.uploaded_vault,
            synced_at: self.synced_at,
            message: self.message,
        }
    }

    /// Notify main board (if awake) & floating stickies if anything changed.
    fn announce(&self, app: &AppHandle, vault_id: &str, source_label: &str) {
        let report = &self.report;
        notify_vault_retired(app, vault_id, report);
        let removed = report.removed_note_ids.len();
        if report.notes_added == 0
            && report.notes_updated == 0
            && removed == 0
            && report.conflicts_created == 0
            && self.blobs_downloaded == 0
        {
            return;
        }
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: vault_id.to_string(),
                source: source_label.to_string(),
                notes_added: report.notes_added,
                notes_updated: report.notes_updated,
                notes_removed: removed,
                conflicts_created: report.conflicts_created,
            },
        );
        for note in &self.updated_sticky_notes {
            let _ = app.emit(
                "note:updated",
                NoteUpdatedEvent {
                    vault_id: vault_id.to_string(),
                    note: note.clone(),
                },
            );
        }
    }
}

/// The steps every sync goes through: download the other copy and merge it note by note, send
/// the merged vault if it holds something the other side lacks, then exchange attachments. The
/// rules live in `sync.rs`, where they are tested against an in-memory provider.
async fn sync_through(
    app: &AppHandle,
    state: &AppState,
    vault_id: &str,
    folder_id: &str,
    files: &impl RemoteFiles,
    source_label: &str,
    link: SyncLink,
) -> Result<SyncDone, String> {
    let merged =
        sync::merge_phase(&state.manager, vault_id, folder_id, files, source_label, link).await?;
    let report = &merged.report;
    let mut updated_sticky_notes = Vec::new();
    if report.notes_added > 0 || report.notes_updated > 0 || report.conflicts_created > 0 {
        let mgr = state.manager.lock().map_err(|e| e.to_string())?;
        for nid in sticky::list_currently_open_sticky_ids(app) {
            if let Ok(n) = mgr.get_note(vault_id, &nid) {
                updated_sticky_notes.push(n);
            }
        }
    }
    // Before any network step: even if the upload fails, these notes are already gone locally
    notify_removed_notes(app, vault_id, &report.removed_note_ids);

    let transfer =
        sync::transfer_phase(&state.manager, vault_id, folder_id, files, &merged, link).await?;

    let message = if is_pt() {
        format!(
            "Sincronizado (+{} novas, {} atualizadas, {} conflitos, {} anexos enviados, {} baixados)",
            report.notes_added,
            report.notes_updated,
            report.conflicts_created,
            transfer.blobs_uploaded,
            transfer.blobs_downloaded
        )
    } else {
        format!(
            "Synced (+{} new, {} updated, {} conflicts, {} attachments sent, {} downloaded)",
            report.notes_added,
            report.notes_updated,
            report.conflicts_created,
            transfer.blobs_uploaded,
            transfer.blobs_downloaded
        )
    };

    Ok(SyncDone {
        updated_sticky_notes,
        blobs_uploaded: transfer.blobs_uploaded,
        blobs_downloaded: transfer.blobs_downloaded,
        uploaded_vault: merged.should_upload,
        synced_at: Utc::now().to_rfc3339(),
        message,
        report: merged.report,
    })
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
    let done = sync_through(
        app,
        state,
        vault_id,
        &cfg.remote_folder_id,
        &files,
        source_label,
        SyncLink::Cloud,
    )
    .await?;

    // Persist sync timestamp & status in registry. A change saved after this sync started may
    // have missed it, so it keeps the vault marked as having unsent changes.
    {
        let mut mgr = state.manager.lock().map_err(|e| e.to_string())?;
        let all_sent = state.background.change_count(vault_id) == changes_at_start;
        let _ = mgr.update_cloud_sync(vault_id, &cfg.remote_folder_id, |c| {
            c.last_synced_at = Some(done.synced_at.clone());
            c.last_sync_status = Some(done.message.clone());
            c.last_sync_failed = false;
            if all_sent {
                c.has_unsent_changes = false;
            }
        });
    }

    done.announce(app, vault_id, source_label);
    Ok(done.into_report(vault_id, Some(cfg.provider.clone())))
}

/// The paired computer's copy of a vault, once the computer answered.
type FoundComputer = Result<(lan::client::LanFiles, String), LanError>;

/// Syncs the vault with the computer it is paired with (`found` says whether it answered), and
/// records how it went in the link.
async fn sync_with_computer(
    app: &AppHandle,
    state: &AppState,
    vault_id: &str,
    cfg: &LanSyncConfig,
    found: FoundComputer,
    changes_at_start: u64,
) -> Result<CloudSyncReport, LanError> {
    let outcome = match found {
        Ok((files, remote_vault_id)) => sync_through(
            app,
            state,
            vault_id,
            &remote_vault_id,
            &files,
            lan::SOURCE_LABEL,
            SyncLink::Lan,
        )
        .await
        .map_err(LanError::Failed),
        Err(e) => Err(e),
    };
    if let Ok(mut mgr) = state.manager.lock() {
        let all_sent = state.background.change_count(vault_id) == changes_at_start;
        let _ = mgr.update_lan_sync(vault_id, &cfg.peer_id, |c| match &outcome {
            Ok(done) => {
                c.last_synced_at = Some(done.synced_at.clone());
                c.last_sync_status = Some(done.message.clone());
                c.last_sync_failed = false;
                if all_sent {
                    c.has_unsent_changes = false;
                }
            }
            Err(LanError::Unreachable) => {
                c.last_sync_status = Some(LanError::Unreachable.message(&cfg.peer_name));
                c.last_sync_failed = false;
            }
            Err(LanError::Failed(e)) => {
                c.last_sync_status = Some(e.clone());
                c.last_sync_failed = true;
            }
        });
    }
    let done = outcome?;
    done.announce(app, vault_id, lan::SOURCE_LABEL);
    Ok(done.into_report(vault_id, None))
}

/// Looks for the computer a vault is paired with on the current network. Returns its copy of
/// the vault and the id the computer knows the vault by.
async fn find_computer(app: AppHandle, vault_id: String, cfg: LanSyncConfig) -> FoundComputer {
    let pair_again = || {
        LanError::Failed(if is_pt() {
            format!("Este aparelho não está mais pareado com o computador \"{}\". Pareie de novo em Configurações > Contas e aparelhos > Rede local.", cfg.peer_name)
        } else {
            format!("This device is no longer paired with the computer \"{}\". Pair again under Settings > Accounts & devices > Local network.", cfg.peer_name)
        })
    };
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| LanError::Failed(crate::i18n::tr("Estado da aplicação indisponível.", "The app state is unavailable.").into()))?;
    let (peer, remote_vault_id) = {
        let mgr = state
            .manager
            .lock()
            .map_err(|e| LanError::Failed(e.to_string()))?;
        let peer = mgr
            .registry
            .lan
            .peers
            .iter()
            .find(|p| p.id == cfg.peer_id)
            .cloned()
            .ok_or_else(pair_again)?;
        // The computer knows the vault by the id written inside its file
        let remote_vault_id = mgr
            .envelope_vault_id(&vault_id)
            .map_err(|e| LanError::Failed(e.to_string()))?;
        (peer, remote_vault_id)
    };
    let token = lan::peer_token(&peer.id).ok_or_else(pair_again)?;
    let reached = lan::client::reach(&peer, &token).await?;
    if peer.addresses.first() != Some(&reached.address) {
        if let Ok(mut mgr) = state.manager.lock() {
            lan::commands::remember_peer_address(&mut mgr, &peer.id, &reached.address);
        }
    }
    Ok((reached.files(&remote_vault_id), remote_vault_id))
}

/// A paired device sent this computer changes that were merged into an unlocked vault: show
/// them, and pass them on to this computer's own cloud.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn announce_remote_merge(app: &AppHandle, vault_id: &str, report: &SyncMergeReport) {
    notify_removed_notes(app, vault_id, &report.removed_note_ids);
    notify_vault_retired(app, vault_id, report);
    let removed = report.removed_note_ids.len();
    if report.notes_added == 0
        && report.notes_updated == 0
        && removed == 0
        && report.conflicts_created == 0
    {
        return;
    }
    let mut updated_sticky_notes = Vec::new();
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mgr) = state.manager.lock() {
            for nid in sticky::list_currently_open_sticky_ids(app) {
                if let Ok(n) = mgr.get_note(vault_id, &nid) {
                    updated_sticky_notes.push(n);
                }
            }
        }
    }
    let _ = app.emit(
        "vault:notes-reloaded",
        VaultNotesReloadedEvent {
            vault_id: vault_id.to_string(),
            source: lan::SOURCE_LABEL.to_string(),
            notes_added: report.notes_added,
            notes_updated: report.notes_updated,
            notes_removed: removed,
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
    schedule_cloud_sync_on_save_if_enabled(app, vault_id);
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
            .filter(|v| v.syncs_automatically())
            .map(|v| (v.id.clone(), v.last_sync_failed() || v.has_unsent_changes()))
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
            .filter(|v| v.has_unsent_changes() && v.syncs_automatically())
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
/// Tells the window that a merge brought the news that this vault was replaced by a new one
/// with a new key on another device: it no longer takes changes here either.
pub fn notify_vault_retired(app: &AppHandle, vault_id: &str, report: &SyncMergeReport) {
    if report.became_retired {
        let _ = app.emit("vault:retired", vault_id.to_string());
    }
}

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
                    .map(|v| (v.id.clone(), v.periodic_sync_seconds()))
                    .filter(|(_, secs)| *secs > 0)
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
    fn a_second_sync_of_the_same_vault_is_refused_while_one_runs() {
        let bg = BackgroundServices::default();
        assert!(bg.try_acquire_sync_lock("v1"));
        assert!(!bg.try_acquire_sync_lock("v1"));
        // Another vault is not held back
        assert!(bg.try_acquire_sync_lock("v2"));
        bg.end_sync("v1");
        assert!(bg.try_acquire_sync_lock("v1"));
    }

    #[test]
    fn ending_a_sync_counts_as_an_attempt() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        assert!(bg.try_acquire_sync_lock("v1"));
        bg.end_sync("v1");
        // Coming back right after it does not sync again
        assert!(bg
            .schedule_syncs_on_resume(&[("v1".to_string(), false)], t0)
            .is_empty());
        // The periodic sync counts its interval from the end of that sync
        assert!(bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], t0).is_empty());
    }

    #[test]
    fn periodic_sync_skips_a_vault_whose_sync_is_running() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], t0);
        assert!(bg.try_acquire_sync_lock("v1"));
        let late = t0 + Duration::from_secs(120);
        assert!(bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], late).is_empty());
        bg.release_sync_lock("v1");
        assert_eq!(
            bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], late),
            vec!["v1".to_string()]
        );
    }

    #[test]
    fn periodic_sync_forgets_a_vault_that_left_and_waits_a_full_interval_when_it_returns() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], t0);
        // Locked or unlinked: no longer a candidate
        bg.collect_due_periodic_syncs(vec![], t0 + Duration::from_secs(30));
        // Back after the old interval ran out: it starts counting again instead of firing at once
        let back = t0 + Duration::from_secs(90);
        assert!(bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], back).is_empty());
        assert_eq!(
            bg.collect_due_periodic_syncs(vec![("v1".into(), 60)], back + Duration::from_secs(60)),
            vec!["v1".to_string()]
        );
    }

    #[test]
    fn periodic_interval_is_at_least_ten_seconds() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.collect_due_periodic_syncs(vec![("v1".into(), 0)], t0);
        assert!(bg
            .collect_due_periodic_syncs(vec![("v1".into(), 0)], t0 + Duration::from_secs(9))
            .is_empty());
        assert_eq!(
            bg.collect_due_periodic_syncs(vec![("v1".into(), 0)], t0 + Duration::from_secs(10)),
            vec!["v1".to_string()]
        );
    }

    #[test]
    fn clearing_a_vault_also_resets_its_retry_backoff() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        bg.schedule_retry_after_failure("v1", t0);
        bg.schedule_retry_after_failure("v1", t0);
        bg.clear_vault_timers("v1");
        assert_eq!(bg.schedule_retry_after_failure("v1", t0), RETRY_FIRST);
    }

    #[test]
    fn sync_status_event_has_the_fields_the_page_reads() {
        let json = serde_json::to_value(CloudSyncStatusEvent {
            vault_id: "v1".into(),
            syncing: true,
        })
        .unwrap();
        assert_eq!(json, serde_json::json!({ "vaultId": "v1", "syncing": true }));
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

    fn report(provider: Option<CloudProvider>) -> CloudSyncReport {
        CloudSyncReport {
            vault_id: "v1".into(),
            provider,
            merged_notes_added: 0,
            merged_notes_updated: 0,
            conflicts_created: 0,
            blobs_uploaded: 0,
            blobs_downloaded: 0,
            uploaded_vault: false,
            synced_at: String::new(),
            message: "ok".into(),
        }
    }

    #[test]
    fn a_computer_out_of_reach_fails_the_sync_only_when_there_is_no_cloud() {
        let cloud_ok = || Some(Ok(report(Some(CloudProvider::GoogleDrive))));
        let lan_ok = || Some(Ok(report(None)));
        let away = || Some(Err(LanError::Unreachable));
        let refused = || Some(Err(LanError::Failed("recusado".into())));

        // Away from home, with a cloud: the cloud did its part
        let synced = combine_sync_results(cloud_ok(), away(), "PC").unwrap();
        assert_eq!(synced.provider, Some(CloudProvider::GoogleDrive));
        // Away from home, without one: nothing left this device
        assert!(combine_sync_results(None, away(), "PC").unwrap_err().contains("\"PC\""));
        // Computer only
        assert_eq!(combine_sync_results(None, lan_ok(), "PC").unwrap().provider, None);
        // One link working does not hide that the other failed
        assert_eq!(combine_sync_results(cloud_ok(), refused(), "PC").unwrap_err(), "recusado");
        let cloud_failed = combine_sync_results(Some(Err("sem internet".into())), lan_ok(), "PC");
        assert_eq!(cloud_failed.unwrap_err(), "sem internet");
    }

    #[test]
    fn a_computer_away_that_lacks_changes_keeps_being_retried() {
        let bg = BackgroundServices::default();
        let t0 = Instant::now();
        // The cloud did its part; the computer was away and still lacks changes made here
        assert_eq!(bg.after_sync("v1", SyncEnd::ComputerStillWaiting, t0), Some(RETRY_FIRST));
        assert_eq!(bg.after_sync("v1", SyncEnd::ComputerStillWaiting, t0), Some(RETRY_FIRST * 2));
        assert_eq!(bg.take_due_sync_on_save(t0 + RETRY_FIRST), vec!["v1".to_string()]);
        // Back home, the computer got everything: no more retries, and the count starts over
        assert_eq!(bg.after_sync("v1", SyncEnd::Done, t0), None);
        assert!(bg.take_due_sync_on_save(t0 + RETRY_MAX).is_empty());
        assert_eq!(bg.after_sync("v1", SyncEnd::Failed, t0), Some(RETRY_FIRST));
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
