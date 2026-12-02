use std::path::PathBuf;
use std::sync::Mutex;
use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::backup;
use crate::cloud;
use crate::keyslots;
use crate::models::{
    AppSettings, AttachmentMeta, AuthCapabilities, BackupExportReport, BackupImportReport,
    BackupManifest, CloudAccountStatus, CloudFolderInfo, CloudProvider, CloudSyncConfig,
    CloudSyncReport, CreateVaultResponse, KeySlotInfo, KeySlotKind, Note, NoteDeletedEvent,
    NoteUpdatedEvent, RemoveVaultReport, SaveSettingsResponse, ShortcutActionStatus,
    StickyWindowState, SyncMergeReport, VaultNotesReloadedEvent, VaultSummary,
};
use crate::shortcuts;
use crate::sticky;
use crate::vault::{self, VaultManager};
use crate::watcher::VaultWatcherManager;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;

pub struct AppState {
    pub manager: Mutex<VaultManager>,
    pub shortcut_statuses: Mutex<Vec<ShortcutActionStatus>>,
    pub watcher: VaultWatcherManager,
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

fn start_watching_vault(app: &AppHandle, state: &AppState, vault_id: &str) {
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
pub fn create_vault(
    app: AppHandle,
    state: State<AppState>,
    name: String,
    folder_path: Option<String>,
    encrypted: bool,
    password: Option<String>,
) -> Result<CreateVaultResponse, String> {
    let res = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.create_vault(name, folder_path, encrypted, password)
            .map_err(err_str)?
    };
    start_watching_vault(&app, &state, &res.summary.id);
    Ok(res)
}

#[tauri::command]
pub async fn open_existing_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    folder_path: String,
) -> Result<VaultSummary, String> {
    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.register_existing_vault(name, folder_path)
            .map_err(err_str)?
    };
    if summary.unlocked {
        start_watching_vault(&app, &state, &summary.id);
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
            .ok_or_else(|| "Cofre não encontrado.".to_string())?;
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
                return Err(format!("Falha ao excluir arquivos locais do cofre: {}", e));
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
    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.unlock_vault(&vault_id, secret).map_err(err_str)?
    };
    start_watching_vault(&app, &state, &vault_id);
    // Restore any floating post-its that were open before this vault was locked
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub async fn lock_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<(), String> {
    state.watcher.unwatch_vault(&vault_id);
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
    let locked_ids = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.lock_all_encrypted_vaults()
    };
    state.watcher.unwatch_vaults(&locked_ids);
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

    Ok(notes)
}

#[tauri::command]
pub async fn create_quick_sticky_note(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: Option<String>,
) -> Result<Note, String> {
    let (target_vault, note) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let vid = match vault_id {
            Some(v) if mgr.unlocked.contains_key(&v) => v,
            _ => mgr
                .find_unlocked_vault_for_quick_note()
                .ok_or_else(|| "Nenhum cofre destravado disponível.".to_string())?,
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
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.delete_note_permanently(&vault_id, &note_id)
            .map_err(err_str)?;
        let _ = mgr.remove_sticky_state(&note_id);
    }
    let _ = sticky::close_sticky_window(&app, &note_id, false);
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

#[tauri::command]
pub fn enable_vault_encryption(
    state: State<AppState>,
    vault_id: String,
    password: String,
) -> Result<String, String> {
    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.enable_encryption(&vault_id, password).map_err(err_str)
}

#[tauri::command]
pub fn change_vault_password(
    state: State<AppState>,
    vault_id: String,
    new_password: String,
) -> Result<(), String> {
    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.change_password(&vault_id, new_password)
        .map_err(err_str)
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
                .ok_or_else(|| "Estado da janela Post-it não encontrado.".to_string())?;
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
    shortcuts::show_main_window(&app);
    let _ = app.emit(
        "main:open-note",
        serde_json::json!({ "vaultId": vault_id, "noteId": note_id }),
    );
    Ok(())
}

// ============================================================================
// PHASE 3: BACKUP (.sbackup)
// ============================================================================

#[tauri::command]
pub fn export_vault_backup(
    state: State<AppState>,
    vault_id: String,
    dest_path: String,
) -> Result<BackupExportReport, String> {
    let mgr = state.manager.lock().map_err(err_str)?;
    mgr.export_backup(&vault_id, &PathBuf::from(dest_path))
        .map_err(err_str)
}

#[tauri::command]
pub fn inspect_vault_backup(backup_path: String) -> Result<BackupManifest, String> {
    backup::inspect_sbackup(&PathBuf::from(backup_path)).map_err(err_str)
}

#[tauri::command]
pub async fn import_vault_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    backup_path: String,
    target_folder: Option<String>,
    custom_name: Option<String>,
) -> Result<BackupImportReport, String> {
    let report = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.import_backup(&PathBuf::from(backup_path), target_folder, custom_name)
            .map_err(err_str)?
    };
    if report.summary.unlocked {
        start_watching_vault(&app, &state, &report.summary.id);
        sticky::restore_stickies_for_vault_async(app, report.summary.id.clone(), true);
    }
    Ok(report)
}

// ============================================================================
// PHASE 3: SYNCED FOLDER AUTO-MERGE
// ============================================================================

#[tauri::command]
pub async fn sync_vault_folder_now(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<Option<SyncMergeReport>, String> {
    let (report_opt, updated_sticky_notes) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let report_opt = mgr
            .sync_external_disk_change(&vault_id)
            .map_err(err_str)?;
        let mut sticky_notes = Vec::new();
        if report_opt.is_some() {
            let open_ids = sticky::list_currently_open_sticky_ids(&app);
            for nid in open_ids {
                if let Ok(n) = mgr.get_note(&vault_id, &nid) {
                    sticky_notes.push(n);
                }
            }
        }
        (report_opt, sticky_notes)
    };

    if let Some(ref rep) = report_opt {
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: rep.vault_id.clone(),
                source: rep.source.clone(),
                notes_added: rep.notes_added,
                notes_updated: rep.notes_updated,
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

#[tauri::command]
pub fn generate_keyfile(dest_path: String) -> Result<String, String> {
    keyslots::generate_keyfile_to_path(&PathBuf::from(dest_path))
}

#[tauri::command]
pub async fn add_keyfile_slot(
    state: State<'_, AppState>,
    vault_id: String,
    keyfile_path: String,
    label: String,
    password_for_2fa: Option<String>,
) -> Result<KeySlotInfo, String> {
    let dek = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.get_vault_dek_clone(&vault_id).map_err(err_str)?
    };
    let slot = tokio::task::spawn_blocking(move || {
        keyslots::create_keyfile_slot(
            &dek,
            &PathBuf::from(keyfile_path),
            label,
            password_for_2fa.as_deref(),
        )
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
    keyfile_path: String,
    password: Option<String>,
) -> Result<VaultSummary, String> {
    let (envelope, disk_hash) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.read_vault_envelope_with_hash(&vault_id)
            .map_err(err_str)?
    };
    let env_clone = envelope.clone();
    let dek = tokio::task::spawn_blocking(move || {
        keyslots::try_unwrap_with_keyfile(
            &env_clone,
            &PathBuf::from(keyfile_path),
            password.as_deref(),
        )
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(dek), disk_hash)
            .map_err(err_str)?
    };
    start_watching_vault(&app, &state, &vault_id);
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
            .unwrap_or_else(|| "Cofre".to_string());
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
            .unwrap_or_else(|| "Cofre".to_string());
        (env, hash, name)
    };

    let env_clone = envelope.clone();
    let dek = tokio::task::spawn_blocking(move || {
        keyslots::try_unwrap_with_windows_hello(hwnd, &env_clone, &vault_name)
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(dek), disk_hash)
            .map_err(err_str)?
    };
    start_watching_vault(&app, &state, &vault_id);
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub async fn enroll_fido2_slot(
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
            .unwrap_or_else(|| "Cofre".to_string());
        (dek, name)
    };

    let slot = tokio::task::spawn_blocking(move || {
        keyslots::enroll_fido2_slot(hwnd, &dek, &vault_name, label)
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
    let dek = tokio::task::spawn_blocking(move || {
        keyslots::try_unwrap_with_fido2(hwnd, &env_clone, slot_id_hint.as_deref())
    })
    .await
    .map_err(err_str)??;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.finish_unlock_vault(&vault_id, envelope, Some(dek), disk_hash)
            .map_err(err_str)?
    };
    start_watching_vault(&app, &state, &vault_id);
    sticky::restore_stickies_for_vault_async(app, vault_id, true);
    Ok(summary)
}

#[tauri::command]
pub fn remove_vault_key_slot(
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
pub fn cloud_disconnect_account(provider: CloudProvider) -> Result<(), String> {
    cloud::disconnect_provider(&provider)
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

#[tauri::command]
pub fn cloud_link_vault(
    state: State<AppState>,
    vault_id: String,
    provider: CloudProvider,
    folder_id: String,
    folder_name: String,
    auto_sync: bool,
    sync_interval_seconds: Option<u32>,
    sync_on_save: Option<bool>,
) -> Result<VaultSummary, String> {
    let mut mgr = state.manager.lock().map_err(err_str)?;
    let interval = match sync_interval_seconds.unwrap_or(300) {
        0 => 0,
        s => s.max(10),
    };
    let cfg = CloudSyncConfig {
        provider,
        remote_folder_id: folder_id,
        remote_folder_name: folder_name,
        auto_sync: auto_sync && interval > 0,
        sync_interval_seconds: interval,
        sync_on_save: sync_on_save.unwrap_or(true),
        last_synced_at: None,
        last_sync_status: Some("Vinculado — pronto para sincronizar".to_string()),
        remote_vault_file_id: None,
    };
    mgr.set_cloud_sync(&vault_id, Some(cfg)).map_err(err_str)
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
        .ok_or_else(|| "Este cofre não está vinculado à nuvem.".to_string())?;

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
    let mut mgr = state.manager.lock().map_err(err_str)?;
    mgr.set_cloud_sync(&vault_id, None).map_err(err_str)
}

#[tauri::command]
pub async fn cloud_sync_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> Result<CloudSyncReport, String> {
    let (cfg, oauth, local_dir, is_unlocked) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let entry = mgr
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| "Cofre não encontrado.".to_string())?;
        let cfg = entry
            .cloud_sync
            .clone()
            .ok_or_else(|| "Este cofre não está vinculado ao Google Drive nem ao OneDrive.".to_string())?;
        let oauth = mgr.registry.settings.oauth.clone();
        let dir = PathBuf::from(&entry.path);
        let unlocked = mgr.unlocked.contains_key(&vault_id);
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
    let (merge_added, merge_updated, conflicts, should_upload, updated_sticky_notes) = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let res = if let Some(ref remote_bytes) = snap.remote_vault_bytes {
            let (rep, upload) = mgr
                .merge_remote_envelope_bytes(&vault_id, remote_bytes, source_label)
                .map_err(err_str)?;
            (
                rep.notes_added,
                rep.notes_updated,
                rep.conflicts_created,
                upload,
            )
        } else {
            // Remote doesn't have vault.snote yet -> upload our local vault
            (0, 0, 0, true)
        };

        let mut sticky_notes = Vec::new();
        if res.0 > 0 || res.1 > 0 || res.2 > 0 {
            let open_ids = sticky::list_currently_open_sticky_ids(&app);
            for nid in open_ids {
                if let Ok(n) = mgr.get_note(&vault_id, &nid) {
                    sticky_notes.push(n);
                }
            }
        }
        (res.0, res.1, res.2, res.3, sticky_notes)
    };

    // 3. Upload merged vault.snote (if needed) + incremental blobs/*.sblob sync
    let (final_file_id, blobs_uploaded, blobs_downloaded) =
        cloud::finish_cloud_sync_upload_and_blobs(
            &cfg,
            &snap.token,
            &local_dir,
            snap.remote_vault_file_id.as_deref(),
            should_upload,
        )
        .await?;

    let synced_at = Utc::now().to_rfc3339();
    let msg = format!(
        "Sincronizado (+{} novas, {} atualizadas, {} conflitos, {} anexos enviados, {} baixados)",
        merge_added, merge_updated, conflicts, blobs_uploaded, blobs_downloaded
    );

    // 4. Persist sync timestamp & status in registry
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let mut next_cfg = cfg.clone();
        next_cfg.last_synced_at = Some(synced_at.clone());
        next_cfg.last_sync_status = Some(msg.clone());
        next_cfg.remote_vault_file_id = final_file_id;
        let _ = mgr.set_cloud_sync(&vault_id, Some(next_cfg));
    }

    // 5. Notify main board & floating stickies if anything changed
    if merge_added > 0 || merge_updated > 0 || conflicts > 0 || blobs_downloaded > 0 {
        let _ = app.emit(
            "vault:notes-reloaded",
            VaultNotesReloadedEvent {
                vault_id: vault_id.clone(),
                source: source_label.to_string(),
                notes_added: merge_added,
                notes_updated: merge_updated,
                conflicts_created: conflicts,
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

    Ok(CloudSyncReport {
        vault_id,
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

#[tauri::command]
pub async fn cloud_import_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: CloudProvider,
    folder_id: String,
    folder_name: String,
    local_folder: Option<String>,
    custom_name: Option<String>,
) -> Result<VaultSummary, String> {
    let oauth = {
        let mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.settings.oauth.clone()
    };

    let display_name = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| folder_name.clone());

    let target_dir = match local_folder {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => {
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
            let mut candidate = VaultManager::default_vaults_root().join(safe_slug.trim());
            if candidate.join("vault.snote").exists() {
                candidate = VaultManager::default_vaults_root().join(format!(
                    "{} (Nuvem {})",
                    safe_slug.trim(),
                    Utc::now().format("%Y%m%d-%H%M%S")
                ));
            }
            candidate
        }
    };

    let (vault_fid, downloaded_blobs) =
        cloud::download_cloud_vault_to_dir(&provider, &oauth, &folder_id, &target_dir).await?;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let registered = mgr
            .register_existing_vault(display_name, target_dir.to_string_lossy().to_string())
            .map_err(err_str)?;
        let cfg = CloudSyncConfig {
            provider,
            remote_folder_id: folder_id,
            remote_folder_name: folder_name,
            auto_sync: true,
            sync_interval_seconds: 300,
            sync_on_save: true,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            last_sync_status: Some(format!(
                "Importado da nuvem ({} anexos baixados)",
                downloaded_blobs
            )),
            remote_vault_file_id: vault_fid,
        };
        mgr.set_cloud_sync(&registered.id, Some(cfg))
            .map_err(err_str)?
    };

    if summary.unlocked {
        start_watching_vault(&app, &state, &summary.id);
        sticky::restore_stickies_for_vault_async(app, summary.id.clone(), true);
    }

    Ok(summary)
}
