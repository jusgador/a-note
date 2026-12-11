use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::background::{self, BackgroundServices, MainWindowGeometry, PendingMainAction};
use crate::backup;
use crate::cloud;
use crate::keyslots;
use crate::picked_file;
use crate::models::{
    AppSettings, AttachmentMeta, AuthCapabilities, BackupExportReport, BackupImportReport,
    BackupManifest, CloudAccountStatus, CloudFolderInfo, CloudProvider, CloudSyncConfig,
    CloudSyncReport, CreateVaultResponse, KeySlotInfo, KeySlotKind, Note, NoteDeletedEvent,
    NoteUpdatedEvent, RefusedCopyNotes, RemoveVaultReport, ReplaceVaultKeyResponse,
    SaveSettingsResponse,
    ShortcutActionStatus, StickyWindowState, SyncMergeReport, VaultNotesReloadedEvent,
    VaultSummary, VaultToReattach,
};
use crate::shortcuts;
use crate::sticky;
use crate::picked_file::{PickPurpose, Picked};
use crate::vault::{self, NewVaultProtection, VaultManager};
use crate::watcher::VaultWatcherManager;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;

pub struct AppState {
    pub manager: Mutex<VaultManager>,
    pub shortcut_statuses: Mutex<Vec<ShortcutActionStatus>>,
    pub watcher: VaultWatcherManager,
    pub background: BackgroundServices,
    pub is_quitting: AtomicBool,
    pub main_window_creating: AtomicBool,
    pub last_main_geometry: Mutex<Option<MainWindowGeometry>>,
    pub pending_main_action: Mutex<Option<PendingMainAction>>,
    pub lan: crate::lan::LanRuntime,
    /// Files and folders the user picked in a dialog opened by `pick_path`.
    pub picks: picked_file::Picks,
}

fn err_str<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn main_window_hwnd(app: &AppHandle) -> Option<isize> {
    #[cfg(target_os = "windows")]
    {
        if let Some(win) = app.get_webview_window("main") {
            if let Ok(hwnd) = win.hwnd() {
                return Some(hwnd.0 as isize);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
    }
    None
}

/// Starts what runs for a vault while it is unlocked: the folder watcher, and the sync of changes
/// that an earlier session left unsent.
pub(crate) fn start_vault_services(app: &AppHandle, state: &AppState, vault_id: &str) {
    let dir_opt = state
        .manager
        .lock()
        .ok()
        .and_then(|mgr| mgr.get_vault_dir(vault_id).ok());
    if let Some(dir) = dir_opt {
        state
            .watcher
            .watch_vault(app.clone(), vault_id.to_string(), dir);
    }
    background::sync_unsent_changes_after_unlock(app, vault_id);
}

#[tauri::command]
pub fn is_mobile_platform() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

#[tauri::command]
pub fn get_default_vaults_dir() -> String {
    VaultManager::default_vaults_root()
        .to_string_lossy()
        .to_string()
}

#[tauri::command]
pub fn list_vaults(state: State<AppState>) -> Result<Vec<VaultSummary>, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    Ok(mgr.list_vaults())
}

#[tauri::command]
pub fn get_active_vault_id(state: State<AppState>) -> Result<Option<String>, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    Ok(mgr.registry.active_vault_id.clone())
}

#[tauri::command]
pub fn set_active_vault_id(
    state: State<AppState>,
    vault_id: Option<String>,
) -> Result<(), String> {
    state.background.touch_activity();
    let mut mgr = state.manager.lock().map_err(err_str)?;
    if mgr.registry.active_vault_id != vault_id {
        mgr.registry.active_vault_id = vault_id;
        let _ = mgr.save_registry();
    }
    Ok(())
}

#[tauri::command]
pub fn report_user_activity(state: State<AppState>) {
    state.background.touch_activity();
}

#[tauri::command]
pub fn take_pending_main_action(state: State<AppState>) -> Option<PendingMainAction> {
    state
        .pending_main_action
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
}

// `async`: Argon2id runs here, and a plain command would run it on the main thread, freezing
// the window (on Android, long enough for the system to report the app as not responding).
#[tauri::command(async)]
pub fn create_vault(
    app: AppHandle,
    state: State<AppState>,
    name: String,
    folder_token: Option<String>,
    encrypted: bool,
    password: Option<String>,
    passwordless: Option<bool>,
) -> Result<CreateVaultResponse, String> {
    // No folder: the default one. A folder: only one the user picked in `pick_path`
    let folder_path = folder_token
        .filter(|token| !token.is_empty())
        .map(|token| state.picks.target(&token, &[PickPurpose::NewVaultFolder]))
        .transpose()?;
    // Asked for explicitly, never inferred from a missing password
    let protection = match (encrypted, passwordless.unwrap_or(false)) {
        (false, _) => NewVaultProtection::Open,
        (true, true) => NewVaultProtection::RecoveryKeyOnly,
        (true, false) => NewVaultProtection::Password(password.unwrap_or_default()),
    };
    let res = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.create_vault_protected(name, folder_path, protection)
            .map_err(err_str)?
    };
    start_vault_services(&app, &state, &res.summary.id);
    Ok(res)
}

#[tauri::command]
pub async fn open_existing_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    folder_token: String,
) -> Result<VaultSummary, String> {
    let folder_path = state
        .picks
        .target(&folder_token, &[PickPurpose::ExistingVaultFolder])?;
    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.register_existing_vault(name, folder_path)
            .map_err(err_str)?
    };
    if summary.unlocked {
        start_vault_services(&app, &state, &summary.id);
        sticky::restore_stickies_for_vault_async(app, summary.id.clone(), true);
    }
    Ok(summary)
}

#[tauri::command]
pub async fn remove_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    delete_local_files: Option<bool>,
    delete_cloud_files: Option<bool>,
) -> Result<RemoveVaultReport, String> {
    let del_local = delete_local_files.unwrap_or(false);
    let del_cloud = delete_cloud_files.unwrap_or(false);

    let (entry, oauth) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let entry = mgr
            .get_vault_entry(&vault_id)
            .ok_or_else(|| crate::i18n::tr("Cofre não encontrado.", "Vault not found.").to_string())?;
        let oauth = mgr.registry.settings.oauth.clone();
        (entry, oauth)
    };

    // 1. Delete cloud files FIRST (if requested & linked) so a network/auth error
    //    aborts cleanly before removing the vault from the registry.
    let mut cloud_report = cloud::CloudDeleteReport::default();
    let mut cloud_deleted = false;
    if del_cloud {
        if let Some(ref cfg) = entry.cloud_sync {
            cloud_report = cloud::delete_cloud_vault_files(cfg, &oauth).await?;
            cloud_deleted = true;
        }
    }

    // 2. Stop watcher (releasing directory handles on Windows) and close open stickies
    state.watcher.unwatch_vault(&vault_id);
    state.background.clear_vault_timers(&vault_id);
    sticky::hide_stickies_for_vaults(&app, &[vault_id.clone()]);

    // 3. Delete local vault files safely (if requested)
    let mut local_report = vault::LocalDeleteReport::default();
    if del_local {
        let dir = PathBuf::from(&entry.path);
        match vault::delete_vault_files_on_disk(&dir) {
            Ok(rep) => local_report = rep,
            Err(e) => {
                // If cloud was already deleted, unlink it in registry so state stays consistent
                if cloud_deleted {
                    if let Ok(mut mgr) = state.manager.lock() {
                        let _ = mgr.set_cloud_sync(&vault_id, None);
                    }
                }
                return Err(crate::trf!("Falha ao excluir arquivos locais do cofre: {}", "Failed to delete the vault's local files: {}", e));
            }
        }
    }

    // 4. Remove vault from app registry
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.remove_vault_from_registry(&vault_id).map_err(err_str)?;
    }

    Ok(RemoveVaultReport {
        vault_id,
        vault_name: entry.name,
        local_files_deleted: local_report.files_deleted,
        local_folder_removed: local_report.folder_removed,
        local_kept_other_files: local_report.kept_other_files,
        cloud_files_deleted: cloud_report.files_deleted,
        cloud_folder_removed: cloud_report.folder_removed,
        cloud_kept_other_files: cloud_report.kept_other_files,
    })
}

#[tauri::command]
pub async fn unlock_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    secret: Option<String>,
) -> Result<VaultSummary, String> {
    state.background.touch_activity();
    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.unlock_vault(&vault_id, secret).map_err(err_str)?
    };
    start_vault_services(&app, &state, &vault_id);
    // Restore any floating post-its that were open before this vault was locked
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

/// `sticky::flush_stickies_for_vaults`, off the thread that runs the commands: it blocks while
/// it waits for the sticky notes to answer.
async fn flush_stickies_before_lock(app: &AppHandle, vault_ids: Vec<String>) {
    if vault_ids.is_empty() {
        return;
    }
    let app = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        sticky::flush_stickies_for_vaults(&app, &vault_ids);
    })
    .await;
}

#[tauri::command]
pub async fn lock_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<(), String> {
    // What was typed in a floating sticky note just before is saved first
    flush_stickies_before_lock(&app, vec![vault_id.clone()]).await;
    state.watcher.unwatch_vault(&vault_id);
    state.background.clear_vault_timers(&vault_id);
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.lock_vault(&vault_id);
    }
    sticky::hide_stickies_for_vaults(&app, &[vault_id.clone()]);
    let _ = app.emit("vault:locked", &vault_id);
    Ok(())
}

#[tauri::command]
pub async fn lock_all_vaults(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let about_to_lock = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.unlocked_encrypted_vault_ids()
    };
    flush_stickies_before_lock(&app, about_to_lock).await;
    let locked_ids = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.lock_all_encrypted_vaults()
    };
    state.watcher.unwatch_vaults(&locked_ids);
    state.background.clear_vaults_timers(&locked_ids);
    sticky::hide_stickies_for_vaults(&app, &locked_ids);
    let _ = app.emit("tray:locked-all", ());
    Ok(())
}

#[tauri::command]
pub fn list_notes(state: State<AppState>, vault_id: String) -> Result<Vec<Note>, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.get_notes(&vault_id).map_err(err_str)
}

#[tauri::command]
pub fn get_note(
    state: State<AppState>,
    vault_id: String,
    note_id: String,
) -> Result<Note, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.get_note(&vault_id, &note_id).map_err(err_str)
}

#[tauri::command]
pub async fn save_note(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    note: Note,
) -> Result<Note, String> {
    state.background.touch_activity();
    let saved = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.save_note(&vault_id, note).map_err(err_str)?
    };

    let _ = app.emit(
        "note:updated",
        NoteUpdatedEvent {
            vault_id: vault_id.clone(),
            note: saved.clone(),
        },
    );

    if saved.deleted_at.is_some() {
        let _ = sticky::close_sticky_window(&app, &saved.id, true);
    }

    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);

    Ok(saved)
}

#[tauri::command]
pub async fn reorder_notes(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    ordered_ids: Vec<String>,
    pinned_note_id: Option<String>,
    pinned_value: Option<bool>,
) -> Result<Vec<Note>, String> {
    state.background.touch_activity();
    let pin_change = pinned_note_id.zip(pinned_value);
    let notes = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.reorder_notes(&vault_id, ordered_ids, pin_change.clone())
            .map_err(err_str)?
    };

    // If a note's pinned state changed during drag, notify any open sticky window for it
    if let Some((ref nid, _)) = pin_change {
        if let Some(updated) = notes.iter().find(|n| &n.id == nid) {
            let _ = app.emit(
                "note:updated",
                NoteUpdatedEvent {
                    vault_id: vault_id.clone(),
                    note: updated.clone(),
                },
            );
        }
    }

    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);

    Ok(notes)
}

#[tauri::command]
pub async fn create_quick_sticky_note(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: Option<String>,
) -> Result<Note, String> {
    state.background.touch_activity();
    let (target_vault, note) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let vid = match vault_id {
            Some(v) if mgr.unlocked.contains_key(&v) => v,
            _ => mgr
                .find_unlocked_vault_for_quick_note()
                .ok_or_else(|| crate::i18n::tr("Nenhum cofre destravado disponível.", "No unlocked vault available.").to_string())?,
        };
        let created = mgr.create_quick_note(&vid).map_err(err_str)?;
        (vid, created)
    };

    let _ = app.emit(
        "note:updated",
        NoteUpdatedEvent {
            vault_id: target_vault.clone(),
            note: note.clone(),
        },
    );
    background::schedule_cloud_sync_on_save_if_enabled(&app, &target_vault);
    let _ = sticky::open_sticky_window(&app, &target_vault, &note.id)?;
    Ok(note)
}

#[tauri::command]
pub async fn delete_note_permanently(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    note_id: String,
) -> Result<(), String> {
    state.background.touch_activity();
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.delete_note_permanently(&vault_id, &note_id)
            .map_err(err_str)?;
        let _ = mgr.remove_sticky_state(&note_id);
    }
    let _ = sticky::close_sticky_window(&app, &note_id, false);
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    let _ = app.emit(
        "note:deleted",
        NoteDeletedEvent {
            vault_id,
            note_id,
        },
    );
    Ok(())
}

#[tauri::command]
pub async fn empty_trash(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<(), String> {
    state.background.touch_activity();
    let trashed_ids: Vec<String> = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let ids: Vec<String> = mgr
            .get_notes(&vault_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.deleted_at.is_some())
            .map(|n| n.id)
            .collect();
        mgr.empty_trash(&vault_id).map_err(err_str)?;
        for id in &ids {
            let _ = mgr.remove_sticky_state(id);
        }
        ids
    };
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    for note_id in trashed_ids {
        let _ = sticky::close_sticky_window(&app, &note_id, false);
        let _ = app.emit(
            "note:deleted",
            NoteDeletedEvent {
                vault_id: vault_id.clone(),
                note_id,
            },
        );
    }
    Ok(())
}

#[tauri::command]
pub fn save_blob(
    state: State<AppState>,
    vault_id: String,
    filename: String,
    mime_type: String,
    data_b64: String,
) -> Result<AttachmentMeta, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.save_blob(&vault_id, filename, mime_type, data_b64)
        .map_err(err_str)
}

#[tauri::command]
pub fn read_blob(
    state: State<AppState>,
    vault_id: String,
    hash: String,
) -> Result<String, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.read_blob_b64(&vault_id, &hash).map_err(err_str)
}

/// Saves a decrypted attachment in the phone's Download folder and returns where it went. Only
/// on Android: there the WebView ignores a link with `download`. `async` keeps a large
/// attachment off the main thread.
#[tauri::command(async)]
pub fn save_attachment_to_downloads(
    state: State<AppState>,
    vault_id: String,
    hash: String,
    filename: String,
    mime_type: String,
) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let data = {
            let mgr = state.manager.lock().map_err(err_str)?;
            mgr.read_blob_bytes(&vault_id, &hash).map_err(err_str)?
        };
        crate::android_export::save_to_downloads(&filename, &mime_type, &data)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (state, vault_id, hash, filename, mime_type);
        Err(crate::i18n::tr("Disponível só no Android.", "Only available on Android.").into())
    }
}

/// The sheet for writing by hand opened or closed. On Android, while it is open the S Pen's side
/// button held as the pen touches erases (`MainActivity.dispatchTouchEvent`); elsewhere the
/// button keeps Samsung's own uses. Nothing to do on the desktop.
#[tauri::command]
pub fn set_handwriting_sheet_open(open: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        crate::android_biometric::with_app_class("com.ricardo.anote.MainActivity", |env, cls| {
            env.call_static_method(cls, "setHandwritingSheetOpen", "(Z)V", &[JValue::Bool(u8::from(open))])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = open;
        Ok(())
    }
}

// `async`: Argon2id runs here, and a plain command would run it on the main thread, freezing
// the window (on Android, long enough for the system to report the app as not responding).
#[tauri::command(async)]
pub fn enable_vault_encryption(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    password: Option<String>,
    passwordless: Option<bool>,
) -> Result<String, String> {
    // Asked for explicitly, never inferred from a missing password
    let protection = if passwordless.unwrap_or(false) {
        NewVaultProtection::RecoveryKeyOnly
    } else {
        NewVaultProtection::Password(password.unwrap_or_default())
    };
    let recovery_key = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        // Checked while holding the vault lock: a sync decides how to treat attachments under
        // this same lock, so either it has not decided yet or it shows up here as running.
        // Encrypting in the middle of one would mix encrypted and unencrypted attachments.
        if state.background.is_sync_in_flight(&vault_id) {
            return Err(crate::i18n::tr(
                "Há uma sincronização com a nuvem em andamento. Aguarde terminar e tente de novo.",
                "A cloud sync is in progress. Wait for it to finish and try again.",
            )
            .into());
        }
        mgr.enable_encryption_protected(&vault_id, protection)
            .map_err(err_str)?
    };
    // Replace the unencrypted copies in the cloud right away instead of at the next edit
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    Ok(recovery_key)
}

// `async`: Argon2id runs here, and a plain command would run it on the main thread, freezing
// the window (on Android, long enough for the system to report the app as not responding).
#[tauri::command(async)]
pub fn change_vault_password(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    new_password: String,
) -> Result<(), String> {
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.change_password(&vault_id, new_password)
            .map_err(err_str)?;
    }
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    Ok(())
}

/// Replaces the vault's data key: a new vault with a new key takes this one's place, and this
/// one is kept, retired, to be checked and deleted (`VaultManager::replace_vault_key`).
/// `async`: Argon2id and the copy of every attachment run here.
#[tauri::command(async)]
pub fn replace_vault_key(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    password: Option<String>,
    passwordless: Option<bool>,
    allow_missing_attachments: Option<bool>,
) -> Result<ReplaceVaultKeyResponse, String> {
    // Asked for explicitly, never inferred from a missing password
    let protection = if passwordless.unwrap_or(false) {
        NewVaultProtection::RecoveryKeyOnly
    } else {
        NewVaultProtection::Password(password.unwrap_or_default())
    };
    let response = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        // A sync in the middle could bring notes or attachments after they were copied
        if state.background.is_sync_in_flight(&vault_id) {
            return Err(crate::i18n::tr(
                "Há uma sincronização em andamento. Aguarde terminar e tente de novo.",
                "A sync is in progress. Wait for it to finish and try again.",
            )
            .into());
        }
        mgr.replace_vault_key(
            &vault_id,
            protection,
            allow_missing_attachments.unwrap_or(false),
        )
        .map_err(err_str)?
    };
    if let Some(new_vault) = &response.summary {
        // The post-its now belong to the new vault: their windows are opened again for it
        sticky::hide_stickies_for_vaults(&app, &[new_vault.id.clone()]);
        start_vault_services(&app, &state, &new_vault.id);
        sticky::restore_stickies_for_vault_async(app.clone(), new_vault.id.clone(), false);
        // The other devices learn that the old vault was replaced through its own sync
        background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    }
    Ok(response)
}

/// Creates a new Recovery Key and revokes the old one. The new key is returned to be shown once.
#[tauri::command(async)]
pub fn regenerate_recovery_key(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
) -> Result<String, String> {
    let recovery_key = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.regenerate_recovery_key(&vault_id).map_err(err_str)?
    };
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    Ok(recovery_key)
}

#[tauri::command]
pub fn get_settings(
    #[allow(unused_variables)] app: AppHandle,
    state: State<AppState>,
) -> Result<AppSettings, String> {
    let mut settings = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.clone()
    };
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Ok(enabled) = app.autolaunch().is_enabled() {
            settings.autostart = enabled;
        }
    }
    Ok(settings)
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<AppState>,
    settings: AppSettings,
) -> Result<SaveSettingsResponse, String> {
    let saved = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.update_settings(settings).map_err(err_str)?
    };

    crate::i18n::set_current_lang(&saved.language);
    crate::refresh_tray_menu(&app);

    let shortcut_statuses = shortcuts::apply_global_shortcuts(&app, &saved.shortcuts);

    let mut autostart_error: Option<String> = None;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let al = app.autolaunch();
        let res = if saved.autostart {
            al.enable()
        } else {
            al.disable()
        };
        if let Err(e) = res {
            autostart_error = Some(format!(
                "{}: {}",
                crate::i18n::tr(
                    "Não foi possível atualizar inicialização automática com o Windows",
                    "Could not update automatic startup with Windows"
                ),
                e
            ));
        }
    }

    let _ = app.emit("settings:updated", &saved);

    Ok(SaveSettingsResponse {
        settings: saved,
        shortcut_statuses,
        autostart_error,
    })
}

#[tauri::command]
pub fn get_shortcut_statuses(
    state: State<AppState>,
) -> Result<Vec<ShortcutActionStatus>, String> {
    let guard = state.shortcut_statuses.lock().map_err(err_str)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn check_shortcut_availability(
    app: AppHandle,
    action: String,
    accelerator: String,
    toggle_board: String,
    quick_note: String,
    lock_all: String,
) -> ShortcutActionStatus {
    let others = vec![
        ("toggleBoard".to_string(), toggle_board),
        ("quickNote".to_string(), quick_note),
        ("lockAll".to_string(), lock_all),
    ];
    shortcuts::check_shortcut_availability(&app, &action, &accelerator, &others)
}

#[tauri::command]
pub async fn open_sticky_note(
    app: AppHandle,
    vault_id: String,
    note_id: String,
) -> Result<StickyWindowState, String> {
    sticky::open_sticky_window(&app, &vault_id, &note_id)
}

#[tauri::command]
pub async fn close_sticky_note(app: AppHandle, note_id: String) -> Result<(), String> {
    sticky::close_sticky_window(&app, &note_id, true)
}

#[tauri::command]
pub fn get_sticky_state(
    state: State<AppState>,
    note_id: String,
) -> Result<Option<StickyWindowState>, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    Ok(mgr.get_sticky_state(&note_id))
}

#[tauri::command]
pub fn list_open_sticky_ids(app: AppHandle) -> Vec<String> {
    sticky::list_currently_open_sticky_ids(&app)
}

#[tauri::command]
pub async fn update_sticky_state(
    app: AppHandle,
    state: State<'_, AppState>,
    mut sticky_state: StickyWindowState,
    #[allow(unused_variables)] expanded: Option<bool>,
) -> Result<StickyWindowState, String> {
    sticky_state.opacity = sticky_state.opacity.clamp(0.35, 1.0);
    sticky_state.width = sticky_state.width.clamp(220, 1200);
    sticky_state.height = sticky_state.height.clamp(180, 1000);

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let live_window = app.get_webview_window(&sticky::sticky_label(&sticky_state.note_id));

    let (saved, _dock) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let prev_docked = mgr
                .get_sticky_state(&sticky_state.note_id)
                .and_then(|s| s.docked_edge);

            // When transitioning from free-floating to docked, snapshot live window Y and size
            // so the collapsed tab anchors at the note's current vertical position and preserves its size.
            if prev_docked.is_none() && sticky_state.docked_edge.is_some() {
                if let Some(ref window) = live_window {
                    let scale = window.scale_factor().unwrap_or(1.0);
                    if let Ok(pos) = window.outer_position() {
                        sticky_state.y = Some((pos.y as f64 / scale).round() as i32);
                    }
                    if let Ok(sz) = window.inner_size() {
                        let lw = (sz.width as f64 / scale).round() as u32;
                        let lh = (sz.height as f64 / scale).round() as u32;
                        if lw >= 200 && lh >= 160 {
                            sticky_state.width = lw.clamp(220, 1200);
                            sticky_state.height = lh.clamp(180, 1000);
                        }
                    }
                }
            }
        }

        let dock = mgr.registry.settings.dock.clone();
        let saved = mgr.upsert_sticky_state(sticky_state).map_err(err_str)?;
        (saved, dock)
    };

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(window) = live_window {
        let effective_top = saved.always_on_top || saved.docked_edge.is_some();
        let _ = window.set_always_on_top(effective_top);
        if saved.docked_edge.is_some() {
            let is_expanded = if saved.dock_locked_open {
                true
            } else {
                expanded.unwrap_or(true)
            };
            let _ = sticky::position_docked_window(&window, &saved, &_dock, is_expanded);
        } else {
            // Undocked: restore normal expanded size if it was previously collapsed
            let _ = window.set_size(tauri::LogicalSize::new(
                saved.width as f64,
                saved.height as f64,
            ));
        }
    }

    let _ = app.emit("sticky:state-updated", &saved);
    Ok(saved)
}

#[tauri::command]
pub fn is_cursor_inside_sticky(
    #[allow(unused_variables)] app: AppHandle,
    #[allow(unused_variables)] note_id: String,
) -> Result<bool, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let label = sticky::sticky_label(&note_id);
        let Some(window) = app.get_webview_window(&label) else {
            return Ok(false);
        };
        let (Ok(cursor), Ok(pos), Ok(size)) = (
            window.cursor_position(),
            window.outer_position(),
            window.outer_size(),
        ) else {
            return Ok(false);
        };
        let inside = cursor.x >= pos.x as f64
            && cursor.x <= (pos.x as f64 + size.width as f64)
            && cursor.y >= pos.y as f64
            && cursor.y <= (pos.y as f64 + size.height as f64);
        Ok(inside)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Ok(false)
}

#[tauri::command]
pub async fn set_sticky_dock_expanded(
    #[allow(unused_variables)] app: AppHandle,
    #[allow(unused_variables)] state: State<'_, AppState>,
    #[allow(unused_variables)] note_id: String,
    #[allow(unused_variables)] expanded: bool,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let (st, dock) = {
            let mgr = state.manager.lock().map_err(err_str)?;
            let st = mgr
                .get_sticky_state(&note_id)
                .ok_or_else(|| crate::i18n::tr("Estado da janela Post-it não encontrado.", "Sticky note window state not found.").to_string())?;
            (st, mgr.registry.settings.dock.clone())
        };

        let label = sticky::sticky_label(&note_id);
        if let Some(window) = app.get_webview_window(&label) {
            sticky::position_docked_window(&window, &st, &dock, expanded)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn save_sticky_geometry(
    #[allow(unused_variables)] app: AppHandle,
    #[allow(unused_variables)] state: State<'_, AppState>,
    #[allow(unused_variables)] note_id: String,
    #[allow(unused_variables)] is_collapsed: bool,
) -> Result<Option<StickyWindowState>, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let label = sticky::sticky_label(&note_id);
        let Some(window) = app.get_webview_window(&label) else {
            return Ok(None);
        };

        let scale = window.scale_factor().unwrap_or(1.0);
        let pos = window.outer_position().ok();
        let size = window.inner_size().ok();

        let mut mgr = state.manager.lock().map_err(err_str)?;
        let Some(mut st) = mgr.get_sticky_state(&note_id) else {
            return Ok(None);
        };

        if let Some(p) = pos {
            let lx = (p.x as f64 / scale).round() as i32;
            let ly = (p.y as f64 / scale).round() as i32;
            if st.docked_edge.is_none() {
                st.x = Some(lx);
            }
            st.y = Some(ly);
        }
        if !is_collapsed {
            if let Some(sz) = size {
                let lw = (sz.width as f64 / scale).round() as u32;
                let lh = (sz.height as f64 / scale).round() as u32;
                if lw >= 200 && lh >= 160 {
                    st.width = lw;
                    st.height = lh;
                }
            }
        }

        let saved = mgr.upsert_sticky_state(st).map_err(err_str)?;
        Ok(Some(saved))
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Ok(None)
}

#[tauri::command]
pub async fn focus_main_note(
    app: AppHandle,
    vault_id: String,
    note_id: String,
) -> Result<(), String> {
    shortcuts::ensure_main_window_visible(
        &app,
        Some(PendingMainAction::OpenNote { vault_id, note_id }),
    );
    Ok(())
}

// ============================================================================
// PHASE 3: BACKUP (.sbackup)
// ============================================================================

// The paths below come from the system file dialog: on Android, `content://` addresses, which
// `picked_file` turns into files the app can read or write. `async` keeps those copies (a backup
// can be large) off the main thread.

#[tauri::command(async)]
pub fn export_vault_backup(
    state: State<AppState>,
    vault_id: String,
    dest_token: String,
) -> Result<BackupExportReport, String> {
    let dest_path = state.picks.target(&dest_token, &[PickPurpose::BackupToSave])?;
    let mgr = state.manager.lock().map_err(err_str)?;
    let mut report = picked_file::write_output(&dest_path, |path| {
        mgr.export_backup(&vault_id, path).map_err(err_str)
    })?;
    if picked_file::is_content_uri(&dest_path) {
        report.backup_path = picked_file::display_name(&dest_path);
    }
    Ok(report)
}

#[tauri::command(async)]
pub fn inspect_vault_backup(
    state: State<AppState>,
    backup_token: String,
) -> Result<BackupManifest, String> {
    let backup_path = state.picks.target(&backup_token, &[PickPurpose::BackupToRead])?;
    let input = picked_file::open_input(&backup_path)?;
    backup::inspect_sbackup(input.path()).map_err(err_str)
}

#[tauri::command]
pub async fn import_vault_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    backup_token: String,
    target_folder_token: Option<String>,
    custom_name: Option<String>,
) -> Result<BackupImportReport, String> {
    let backup_path = state.picks.target(&backup_token, &[PickPurpose::BackupToRead])?;
    let target_folder = target_folder_token
        .filter(|token| !token.is_empty())
        .map(|token| state.picks.target(&token, &[PickPurpose::RestoreFolder]))
        .transpose()?;
    let input = picked_file::open_input(&backup_path)?;
    let report = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.import_backup(input.path(), target_folder, custom_name)
            .map_err(err_str)?
    };
    drop(input);
    if report.summary.unlocked {
        start_vault_services(&app, &state, &report.summary.id);
        sticky::restore_stickies_for_vault_async(app, report.summary.id.clone(), true);
    }
    Ok(report)
}

// ============================================================================
// PHASE 3: SYNCED FOLDER AUTO-MERGE
// ============================================================================

/// Shows in the file manager a copy of the vault the app refused (`VaultSummary::refused_copies`).
/// Only names from that list are accepted, so the page cannot point at any other file.
#[tauri::command]
pub fn reveal_refused_copy(
    state: State<AppState>,
    vault_id: String,
    file_name: String,
) -> Result<(), String> {
    let dir = {
        let mgr = state.manager.lock().map_err(err_str)?;
        if !mgr.refused_copies(&vault_id).contains(&file_name) {
            return Err(crate::i18n::tr(
                "Este arquivo não está mais na pasta do cofre.",
                "This file is no longer in the vault's folder.",
            )
            .into());
        }
        mgr.get_vault_dir(&vault_id).map_err(err_str)?
    };
    tauri_plugin_opener::reveal_item_in_dir(dir.join(file_name)).map_err(err_str)
}

/// What `import_refused_copy` would bring into the vault, for the user to look at first.
#[tauri::command(async)]
pub fn preview_refused_copy(
    state: State<AppState>,
    vault_id: String,
    file_name: String,
) -> Result<RefusedCopyNotes, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.preview_refused_copy(&vault_id, &file_name).map_err(err_str)
}

/// Brings into the vault the notes of an unencrypted copy the app refused, replacing nothing,
/// and deletes the copy (`VaultManager::import_refused_copy`).
#[tauri::command(async)]
pub fn import_refused_copy(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    file_name: String,
) -> Result<RefusedCopyNotes, String> {
    state.background.touch_activity();
    let report = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.import_refused_copy(&vault_id, &file_name).map_err(err_str)?
    };
    let _ = app.emit("vault:refused-copies", vault_id.clone());
    if !report.new_notes.is_empty() || !report.changed_notes.is_empty() {
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: vault_id.clone(),
                source: "copia-recusada".to_string(),
                notes_added: report.new_notes.len(),
                notes_updated: 0,
                notes_removed: 0,
                conflicts_created: report.changed_notes.len(),
            },
        );
        background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    }
    Ok(report)
}

#[tauri::command]
pub async fn sync_vault_folder_now(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<Option<SyncMergeReport>, String> {
    let (report_opt, updated_sticky_notes, locked_by_sync) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let was_unlocked = mgr.unlocked.contains_key(&vault_id);
        let report_opt = mgr
            .sync_external_disk_change(&vault_id)
            .map_err(err_str)?;
        let locked_by_sync = was_unlocked && !mgr.unlocked.contains_key(&vault_id);
        let mut sticky_notes = Vec::new();
        if report_opt.is_some() {
            let open_ids = sticky::list_currently_open_sticky_ids(&app);
            for nid in open_ids {
                if let Ok(n) = mgr.get_note(&vault_id, &nid) {
                    sticky_notes.push(n);
                }
            }
        }
        (report_opt, sticky_notes, locked_by_sync)
    };
    if locked_by_sync {
        background::notify_vault_locked_by_sync(&app, &vault_id);
    }

    if let Some(ref rep) = report_opt {
        background::notify_removed_notes(&app, &vault_id, &rep.removed_note_ids);
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: rep.vault_id.clone(),
                source: rep.source.clone(),
                notes_added: rep.notes_added,
                notes_updated: rep.notes_updated,
                notes_removed: rep.removed_note_ids.len(),
                conflicts_created: rep.conflicts_created,
            },
        );
        for note in updated_sticky_notes {
            let _ = app.emit(
                "note:updated",
                NoteUpdatedEvent {
                    vault_id: vault_id.clone(),
                    note,
                },
            );
        }
    }

    Ok(report_opt)
}

// ============================================================================
// PHASE 3: ADVANCED KEY SLOTS (Keyfile, Windows Hello, FIDO2 / YubiKey)
// ============================================================================

#[tauri::command]
pub async fn get_auth_capabilities() -> Result<AuthCapabilities, String> {
    tokio::task::spawn_blocking(keyslots::get_auth_capabilities)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub fn list_vault_key_slots(
    state: State<AppState>,
    vault_id: String,
) -> Result<Vec<KeySlotInfo>, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.list_key_slots(&vault_id).map_err(err_str)
}

/// Returns what the interface keeps as the keyfile's location: the path, or on Android the
/// `content://` address it was saved to.
#[tauri::command(async)]
pub fn generate_keyfile(state: State<AppState>, dest_token: String) -> Result<(), String> {
    let dest_path = state.picks.target(&dest_token, &[PickPurpose::KeyfileToSave])?;
    picked_file::write_output(&dest_path, keyslots::generate_keyfile_to_path)?;
    Ok(())
}

/// Opens the system dialog for the user to pick a file or a folder, keeps the answer on this
/// side (`picked_file::Picks`) and gives the page a token for it. It is the only way a path
/// reaches the commands that read or write outside the vaults: the page never names one.
/// `suggested_name` is only a file name to offer in a "Save as" dialog.
#[tauri::command(async)]
pub fn pick_path(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    purpose: PickPurpose,
    suggested_name: Option<String>,
) -> Result<Option<Picked>, String> {
    use tauri_plugin_dialog::{DialogExt, FilePath};
    let tr = crate::i18n::tr;

    let (title, filter): (&str, Option<(&str, &str)>) = match purpose {
        PickPurpose::NewVaultFolder => (
            tr(
                "Escolher pasta para o novo cofre (Local, Drive ou OneDrive)",
                "Choose folder for the new vault (Local, Drive, or OneDrive)",
            ),
            None,
        ),
        PickPurpose::ExistingVaultFolder => (
            tr(
                "Selecione a pasta que contém vault.snote",
                "Select the folder containing vault.snote",
            ),
            None,
        ),
        PickPurpose::RestoreFolder => (
            tr(
                "Escolher pasta vazia de destino para restaurar o cofre",
                "Choose an empty destination folder to restore the vault",
            ),
            None,
        ),
        PickPurpose::KeyfileToRead => (
            tr(
                "Selecionar arquivo-chave (.skey ou qualquer arquivo)",
                "Select keyfile (.skey or any file)",
            ),
            None,
        ),
        PickPurpose::KeyfileToSave => (
            tr("Salvar novo arquivo-chave (.skey)", "Save new keyfile (.skey)"),
            Some((tr("Arquivo-chave A Note", "A Note Keyfile"), "skey")),
        ),
        PickPurpose::BackupToRead => (
            tr(
                "Selecionar arquivo de backup (.sbackup)",
                "Select backup file (.sbackup)",
            ),
            Some((tr("Backup A Note (.sbackup)", "A Note Backup (.sbackup)"), "sbackup")),
        ),
        PickPurpose::BackupToSave => (
            tr("Exportar backup (.sbackup)", "Export backup (.sbackup)"),
            Some((tr("Backup A Note (.sbackup)", "A Note Backup (.sbackup)"), "sbackup")),
        ),
    };

    let mut dialog = window.dialog().file().set_title(title);
    #[cfg(desktop)]
    {
        dialog = dialog.set_parent(&window);
    }
    if let Some((name, extension)) = filter {
        dialog = dialog.add_filter(name, &[extension]);
    }
    let answer = if purpose.is_folder() {
        #[cfg(desktop)]
        {
            dialog.blocking_pick_folder()
        }
        #[cfg(not(desktop))]
        {
            let _ = dialog;
            return Err(tr(
                "Neste aparelho os cofres ficam no armazenamento interno do app.",
                "On this device vaults are kept in the app's internal storage.",
            )
            .into());
        }
    } else if purpose.is_save() {
        if let Some(name) = suggested_name.filter(|n| !n.trim().is_empty()) {
            // Only ever a file name: where it goes is chosen in the dialog
            dialog = dialog.set_file_name(picked_file::safe_file_name(&name));
        }
        dialog.blocking_save_file()
    } else {
        dialog.blocking_pick_file()
    };

    Ok(answer.map(|picked| {
        let target = match picked {
            FilePath::Url(url) => url.to_string(),
            FilePath::Path(path) => path.to_string_lossy().to_string(),
        };
        state.picks.hold(purpose, target)
    }))
}

#[tauri::command]
pub async fn add_keyfile_slot(
    state: State<'_, AppState>,
    vault_id: String,
    keyfile_token: String,
    label: String,
    password_for_2fa: Option<String>,
) -> Result<KeySlotInfo, String> {
    // A keyfile just generated here is picked "to save"; it is then read like any other
    let keyfile_path = state.picks.target(
        &keyfile_token,
        &[PickPurpose::KeyfileToRead, PickPurpose::KeyfileToSave],
    )?;
    let dek = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.get_vault_dek_clone(&vault_id).map_err(err_str)?
    };
    let slot = tokio::task::spawn_blocking(move || {
        let keyfile = picked_file::open_input(&keyfile_path)?;
        keyslots::create_keyfile_slot(&dek, keyfile.path(), label, password_for_2fa.as_deref())
    })
    .await
    .map_err(err_str)??;

    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.add_key_slot(&vault_id, slot).map_err(err_str)
}

#[tauri::command]
pub async fn unlock_vault_with_keyfile(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    keyfile_token: String,
    password: Option<String>,
) -> Result<VaultSummary, String> {
    let keyfile_path = state.picks.target(
        &keyfile_token,
        &[PickPurpose::KeyfileToRead, PickPurpose::KeyfileToSave],
    )?;
    let (envelope, disk_hash) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.read_vault_envelope_with_hash(&vault_id)
            .map_err(err_str)?
    };
    let env_clone = envelope.clone();
    let key = tokio::task::spawn_blocking(move || {
        let keyfile = picked_file::open_input(&keyfile_path)?;
        keyslots::try_unwrap_with_keyfile(&env_clone, keyfile.path(), password.as_deref())
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(key), disk_hash)
            .map_err(err_str)?
    };
    state.background.touch_activity();
    start_vault_services(&app, &state, &vault_id);
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub async fn enroll_windows_hello_slot(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    label: Option<String>,
) -> Result<KeySlotInfo, String> {
    let hwnd = main_window_hwnd(&app);
    let (dek, vault_name) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let dek = mgr.get_vault_dek_clone(&vault_id).map_err(err_str)?;
        let name = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| crate::i18n::tr("Cofre", "Vault").to_string());
        (dek, name)
    };

    let slot = tokio::task::spawn_blocking(move || {
        keyslots::enroll_windows_hello_slot(hwnd, &dek, &vault_name, label)
    })
    .await
    .map_err(err_str)??;

    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.add_key_slot(&vault_id, slot).map_err(err_str)
}

#[tauri::command]
pub async fn unlock_vault_with_windows_hello(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<VaultSummary, String> {
    let hwnd = main_window_hwnd(&app);
    let (envelope, disk_hash, vault_name) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let (env, hash) = mgr
            .read_vault_envelope_with_hash(&vault_id)
            .map_err(err_str)?;
        let name = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| crate::i18n::tr("Cofre", "Vault").to_string());
        (env, hash, name)
    };

    let env_clone = envelope.clone();
    let key = tokio::task::spawn_blocking(move || {
        keyslots::try_unwrap_with_windows_hello(hwnd, &env_clone, &vault_name)
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(key), disk_hash)
            .map_err(err_str)?
    };
    state.background.touch_activity();
    start_vault_services(&app, &state, &vault_id);
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub async fn enroll_fido2_slot(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    label: Option<String>,
    require_pin: Option<bool>,
) -> Result<KeySlotInfo, String> {
    let hwnd = main_window_hwnd(&app);
    let (dek, vault_name) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let dek = mgr.get_vault_dek_clone(&vault_id).map_err(err_str)?;
        let name = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| crate::i18n::tr("Cofre", "Vault").to_string());
        (dek, name)
    };

    // Without an explicit choice the key's PIN is required: possession alone should not open
    // a vault unless the user asked for that
    let require_pin = require_pin.unwrap_or(true);
    let slot = tokio::task::spawn_blocking(move || {
        keyslots::enroll_fido2_slot(hwnd, &dek, &vault_name, label, require_pin)
    })
    .await
    .map_err(err_str)??;

    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.add_key_slot(&vault_id, slot).map_err(err_str)
}

#[tauri::command]
pub async fn unlock_vault_with_fido2(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    slot_id_hint: Option<String>,
) -> Result<VaultSummary, String> {
    let hwnd = main_window_hwnd(&app);
    let (envelope, disk_hash) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.read_vault_envelope_with_hash(&vault_id)
            .map_err(err_str)?
    };

    let env_clone = envelope.clone();
    let key = tokio::task::spawn_blocking(move || {
        keyslots::try_unwrap_with_fido2(hwnd, &env_clone, slot_id_hint.as_deref())
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(key), disk_hash)
            .map_err(err_str)?
    };
    state.background.touch_activity();
    start_vault_services(&app, &state, &vault_id);
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub fn rename_vault_key_slot(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    slot_id: String,
    label: String,
) -> Result<KeySlotInfo, String> {
    let info = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.rename_key_slot(&vault_id, &slot_id, &label)
            .map_err(err_str)?
    };
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    Ok(info)
}

#[tauri::command]
pub fn remove_vault_key_slot(
    app: AppHandle,
    state: State<AppState>,
    vault_id: String,
    slot_id: String,
) -> Result<(), String> {
    let removed_kind = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.remove_key_slot(&vault_id, &slot_id).map_err(err_str)?
    };
    if removed_kind == KeySlotKind::WindowsHello {
        keyslots::cleanup_windows_hello_local_secret(&slot_id);
    }
    background::schedule_cloud_sync_on_save_if_enabled(&app, &vault_id);
    Ok(())
}

// ============================================================================
// PHASE 3: CLOUD DIRECT OAUTH CONNECTOR (Google Drive & OneDrive)
// ============================================================================

#[tauri::command]
pub fn cloud_get_account_statuses(
    state: State<AppState>,
) -> Result<Vec<CloudAccountStatus>, String> {
    let oauth = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.oauth.clone()
    };
    Ok(cloud::get_account_statuses(&oauth))
}

#[tauri::command]
pub async fn cloud_connect_account(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: CloudProvider,
) -> Result<CloudAccountStatus, String> {
    let oauth = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.oauth.clone()
    };
    cloud::connect_cloud_account(&app, provider, &oauth).await
}

#[tauri::command]
pub async fn cloud_disconnect_account(provider: CloudProvider) -> Result<bool, String> {
    cloud::disconnect_provider(&provider).await
}

#[tauri::command]
pub async fn cloud_list_folders(
    state: State<'_, AppState>,
    provider: CloudProvider,
) -> Result<Vec<CloudFolderInfo>, String> {
    let oauth = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.oauth.clone()
    };
    cloud::list_cloud_folders(&provider, &oauth).await
}

#[tauri::command]
pub async fn cloud_create_folder(
    state: State<'_, AppState>,
    provider: CloudProvider,
    folder_name: String,
) -> Result<CloudFolderInfo, String> {
    let oauth = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.oauth.clone()
    };
    cloud::create_cloud_vault_folder(&provider, &oauth, &folder_name).await
}

/// Links the vault to a cloud folder, after checking with the provider that the folder is there
/// and does not hold another vault. A vault has one link at a time: `replace` says the user agreed
/// to leave the current one.
#[tauri::command]
pub async fn cloud_link_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    provider: CloudProvider,
    folder_id: String,
    replace: bool,
) -> Result<VaultSummary, String> {
    let _guard = background::hold_cloud_sync_waiting(&app, &vault_id).await?;
    let (envelope_id, oauth) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        // Refused before the account is even reached
        mgr.ensure_may_link_cloud(&vault_id, &provider, &folder_id)
            .map_err(err_str)?;
        let current = mgr.get_vault_entry(&vault_id).and_then(|v| v.cloud_sync);
        if current.is_some_and(|c| !c.is_same_folder(&provider, &folder_id)) && !replace {
            return Err(crate::i18n::tr(
                "Este cofre já está em outra nuvem ou pasta. Confirme a troca para continuar.",
                "This vault is already in another cloud or folder. Confirm the switch to continue.",
            )
            .into());
        }
        let envelope_id = mgr.envelope_vault_id(&vault_id).map_err(err_str)?;
        (envelope_id, mgr.registry.settings.oauth.clone())
    };
    let files = cloud::CloudFiles::connect(&provider, &oauth).await?;
    let folder_name = cloud::check_link_target(&files, &folder_id, &envelope_id).await?;

    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.link_cloud_folder(&vault_id, provider, folder_id, folder_name)
        .map_err(err_str)
}

/// The vaults of this device linked to `provider` whose folder the connected account cannot
/// reach (another account, or a new Client ID), each with the folder of the account that already
/// holds it, if any. `vault_id` limits the check to one vault.
#[tauri::command]
pub async fn cloud_vaults_to_reattach(
    state: State<'_, AppState>,
    provider: CloudProvider,
    vault_id: Option<String>,
) -> Result<Vec<VaultToReattach>, String> {
    let (oauth, linked) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let linked = mgr
            .registry
            .vaults
            .iter()
            .filter(|v| vault_id.as_deref().is_none_or(|id| id == v.id))
            .filter_map(|v| {
                let link = v.cloud_sync.as_ref().filter(|c| c.provider == provider)?;
                Some(cloud::LinkedVault {
                    vault_id: v.id.clone(),
                    vault_name: v.name.clone(),
                    folder_id: link.remote_folder_id.clone(),
                    envelope_id: mgr.envelope_vault_id(&v.id).ok(),
                })
            })
            .collect::<Vec<_>>();
        (mgr.registry.settings.oauth.clone(), linked)
    };
    if linked.is_empty() {
        return Ok(Vec::new());
    }
    let files = cloud::CloudFiles::connect(&provider, &oauth).await?;
    let missing = cloud::unreachable_links(&files, linked).await?;
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let folders = cloud::list_cloud_folders(&provider, &oauth).await?;
    Ok(cloud::reattach_plan(missing, &folders))
}

/// Creates a folder named after the vault in `provider`'s account and links the vault to it,
/// leaving the folder it used before. The next sync sends the vault there.
#[tauri::command]
pub async fn cloud_send_vault_to_new_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    provider: CloudProvider,
) -> Result<VaultSummary, String> {
    let (oauth, name) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let entry = mgr.get_vault_entry(&vault_id).ok_or_else(|| {
            crate::i18n::tr("Cofre não encontrado.", "Vault not found.").to_string()
        })?;
        (mgr.registry.settings.oauth.clone(), entry.name)
    };
    let folders = cloud::list_cloud_folders_plain(&provider, &oauth).await?;
    let folder_name = cloud::free_folder_name(&name, &folders);
    let folder = cloud::create_cloud_vault_folder(&provider, &oauth, &folder_name).await?;
    cloud_link_vault(app, state, vault_id, provider, folder.id, true).await
}

#[tauri::command]
pub fn cloud_update_sync_options(
    state: State<AppState>,
    vault_id: String,
    sync_interval_seconds: u32,
    sync_on_save: bool,
) -> Result<VaultSummary, String> {
    let mut mgr = state.manager.lock().map_err(err_str)?;
    let mut cfg = mgr
        .registry
        .vaults
        .iter()
        .find(|v| v.id == vault_id)
        .and_then(|v| v.cloud_sync.clone())
        .ok_or_else(|| {
            crate::i18n::tr(
                "Este cofre não está em nenhuma nuvem.",
                "This vault is not in any cloud.",
            )
            .to_string()
        })?;

    let clamped = if sync_interval_seconds == 0 {
        0
    } else {
        sync_interval_seconds.clamp(10, 86_400)
    };
    cfg.sync_interval_seconds = clamped;
    cfg.auto_sync = clamped > 0;
    cfg.sync_on_save = sync_on_save;
    mgr.set_cloud_sync(&vault_id, Some(cfg)).map_err(err_str)
}

#[tauri::command]
pub fn cloud_unlink_vault(
    state: State<AppState>,
    vault_id: String,
) -> Result<VaultSummary, String> {
    state.background.clear_vault_timers(&vault_id);
    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.set_cloud_sync(&vault_id, None).map_err(err_str)
}

#[tauri::command]
pub async fn cloud_sync_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<CloudSyncReport, String> {
    state.background.touch_activity();
    background::run_cloud_sync_for_vault(&app, &vault_id).await
}

/// Folder, under the default vaults folder, for a vault brought from somewhere else (`origin`
/// says where, for the name of a second folder when the first choice is taken). `used_paths`
/// holds the folders of the vaults listed on this device.
pub(crate) fn import_target_dir(display_name: &str, used_paths: &[String], origin: &str) -> PathBuf {
    let safe_slug: String = display_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let candidate = VaultManager::default_vaults_root().join(safe_slug.trim());
    // A folder can also belong to a listed vault whose files are missing right now
    let taken = used_paths
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&candidate.to_string_lossy()));
    if taken || candidate.join("vault.snote").exists() {
        return VaultManager::default_vaults_root().join(format!(
            "{} ({} {})",
            safe_slug.trim(),
            origin,
            Utc::now().format("%Y%m%d-%H%M%S")
        ));
    }
    candidate
}

#[tauri::command]
pub async fn cloud_import_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: CloudProvider,
    folder_id: String,
    folder_name: String,
    custom_name: Option<String>,
) -> Result<VaultSummary, String> {
    let (oauth, known_vaults, used_paths) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let vaults = &mgr.registry.vaults;
        (
            mgr.registry.settings.oauth.clone(),
            vaults
                .iter()
                .map(|v| (v.id.clone(), v.name.clone()))
                .collect::<Vec<_>>(),
            vaults.iter().map(|v| v.path.clone()).collect::<Vec<_>>(),
        )
    };

    let display_name = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| folder_name.clone());

    let target_dir =
        import_target_dir(&display_name, &used_paths, crate::i18n::tr("Nuvem", "Cloud"));

    let files = cloud::CloudFiles::connect(&provider, &oauth).await?;
    let imported = cloud::download_cloud_vault_to_dir(&files, &folder_id, &target_dir, |id| {
        cloud::already_on_this_device(id, &known_vaults)
    })
    .await?;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let registered = mgr
            .register_imported_vault(display_name, target_dir.to_string_lossy().to_string())
            .map_err(err_str)?;
        // Registering returns the existing entry when the vault was added in the meantime: its
        // cloud link is not ours to change
        if registered.cloud_sync.is_some() || registered.id != imported.vault_id {
            return Err(cloud::already_on_this_device(
                &registered.id,
                &[(registered.id.clone(), registered.name.clone())],
            )
            .unwrap_or_default());
        }
        let mut cfg = CloudSyncConfig::new(provider, folder_id, folder_name);
        cfg.last_synced_at = Some(Utc::now().to_rfc3339());
        cfg.last_sync_status = Some(if crate::i18n::is_pt() {
            format!("Trazido da nuvem ({} anexos baixados)", imported.blobs_downloaded)
        } else {
            format!("Brought from the cloud ({} attachments downloaded)", imported.blobs_downloaded)
        });
        cfg.remote_vault_file_id = Some(imported.remote_vault_file_id);
        mgr.set_cloud_sync(&registered.id, Some(cfg))
            .map_err(err_str)?
    };

    if summary.unlocked {
        start_vault_services(&app, &state, &summary.id);
        sticky::restore_stickies_for_vault_async(app, summary.id.clone(), true);
    }

    Ok(summary)
}
