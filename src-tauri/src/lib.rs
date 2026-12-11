#[cfg(test)]
mod acl_tests;
#[cfg(test)]
mod android_keep_tests;
mod android_biometric;
mod android_export;
mod android_fido2;
mod android_keystore;
mod background;
mod backup;
mod cloud;
mod cloud_errors;
mod commands;
mod crypto;
mod dpapi;
mod i18n;
mod keyslots;
mod lan;
mod models;
mod paths;
mod picked_file;
mod shortcuts;
mod sticky;
mod sync;
mod vault;
mod watcher;

use std::sync::atomic::AtomicBool;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, RunEvent};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    WindowEvent,
};

use background::BackgroundServices;
use commands::AppState;
use vault::VaultManager;
use watcher::VaultWatcherManager;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub const MAIN_TRAY_ID: &str = "main-tray";

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn build_tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open_item = MenuItem::with_id(
        app,
        "open",
        i18n::tr("Abrir A Note", "Open A Note"),
        true,
        None::<&str>,
    )?;
    let new_note_item = MenuItem::with_id(
        app,
        "new_note",
        i18n::tr("Nova Nota Rápida Flutuante", "New Quick Sticky Note"),
        true,
        None::<&str>,
    )?;
    let lock_all_item = MenuItem::with_id(
        app,
        "lock_all",
        i18n::tr("Trancar Cofres", "Lock All Vaults"),
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(
        app,
        "quit",
        i18n::tr("Sair", "Quit"),
        true,
        None::<&str>,
    )?;

    Menu::with_items(app, &[&open_item, &new_note_item, &lock_all_item, &quit_item])
}

pub fn refresh_tray_menu(#[allow(unused_variables)] app: &AppHandle) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
        if let Ok(menu) = build_tray_menu(app) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

/// Whether a window may load `url`: only the app's own pages. Every window is created with this
/// as its navigation filter, so a link inside a note can never replace the app's interface with
/// a page chosen by whoever wrote the note.
pub fn is_app_url(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" => true,
        "about" => url.as_str() == "about:blank",
        "http" | "https" => {
            let host = url.host_str().unwrap_or_default();
            host == "tauri.localhost" || (cfg!(debug_assertions) && host == "localhost")
        }
        _ => false,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Reduce WebView2 GPU process RAM on Windows (~108 MB -> ~73 MB measured in release).
    // Applied globally via env var before WebView2 initialization so main + sticky windows
    // share identical browser arguments (avoiding ERROR_INVALID_STATE). Remove this block
    // to revert to GPU-accelerated rendering if visual/blur performance is ever affected.
    #[cfg(target_os = "windows")]
    if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-gpu");
    }

    let mut builder = tauri::Builder::default();

    // Only one copy of the app may run. A second one would hold the same vaults open and write
    // and sync their files at the same time as the first. Launching the app again (Start menu,
    // shortcut) instead brings the running copy's main window back; a second autostart launch
    // just exits. This plugin must be registered before any other.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == "--autostart") {
                shortcuts::show_main_window(app);
            }
        }));
    }

    builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder
            .plugin(tauri_plugin_global_shortcut::Builder::new().build())
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                Some(vec!["--autostart"]),
            ));
    }

    builder = builder.setup(move |app| {
        if let Ok(data_dir) = app.path().app_data_dir() {
            let _ = std::fs::create_dir_all(&data_dir);
            paths::init_app_data_dir(data_dir);
        }
        picked_file::remove_leftover_copies();

        let manager = VaultManager::load();
        i18n::set_current_lang(&manager.registry.settings.language);

        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let initial_shortcuts = manager.registry.settings.shortcuts.clone();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let initial_minimize_to_tray = manager.registry.settings.minimize_to_tray;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let initial_hibernate_in_tray = manager.registry.settings.hibernate_in_tray;
        // Vaults open from the start (without encryption) that an earlier session left with
        // changes not sent to the cloud.
        let initial_unlocked_ids: Vec<String> = manager.unlocked.keys().cloned().collect();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let initial_unlocked_dirs: Vec<(String, std::path::PathBuf)> = manager
            .unlocked
            .keys()
            .filter_map(|id| manager.get_vault_dir(id).ok().map(|p| (id.clone(), p)))
            .collect();

        app.manage(AppState {
            manager: Mutex::new(manager),
            shortcut_statuses: Mutex::new(vec![]),
            watcher: VaultWatcherManager::default(),
            background: BackgroundServices::default(),
            is_quitting: AtomicBool::new(false),
            main_window_creating: AtomicBool::new(false),
            last_main_geometry: Mutex::new(None),
            pending_main_action: Mutex::new(None),
            lan: lan::LanRuntime::default(),
            picks: picked_file::Picks::default(),
        });

        // Start Rust background service (inactivity auto-lock + periodic & on-save cloud sync)
        // so these continue running even when the main WebView2 is hibernated in the tray.
        background::start_background_loop(app.handle().clone());
        // The computer goes back to answering its paired devices on the local network
        lan::commands::start_server_if_enabled(app.handle());

        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let menu = build_tray_menu(app.handle())?;

            let mut tray_builder = TrayIconBuilder::with_id(MAIN_TRAY_ID)
                .menu(&menu)
                .tooltip("A Note")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => shortcuts::show_main_window(app),
                    "new_note" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            shortcuts::trigger_quick_floating_note(&handle);
                        });
                    }
                    "lock_all" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            shortcuts::trigger_lock_all_vaults(&handle);
                        });
                    }
                    "quit" => {
                        if let Some(st) = app.try_state::<AppState>() {
                            st.is_quitting.store(true, Ordering::SeqCst);
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        shortcuts::show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }

            let _tray = tray_builder.build(app)?;

            // Register configured global shortcuts
            let _ = shortcuts::apply_global_shortcuts(app.handle(), &initial_shortcuts);

            // Create the main window on demand: when launched via Windows --autostart with
            // minimize_to_tray + hibernate_in_tray enabled, skip instantiating WebView2 completely
            // so the app starts directly in the tray (~4-10 MB RAM, zero WebView2 boot overhead).
            let started_via_autostart = std::env::args().any(|a| a == "--autostart");
            let start_hibernated =
                started_via_autostart && initial_minimize_to_tray && initial_hibernate_in_tray;
            let start_hidden =
                started_via_autostart && initial_minimize_to_tray && !initial_hibernate_in_tray;

            if !start_hibernated {
                if let Some(mut cfg) = app.config().app.windows.first().cloned() {
                    cfg.visible = !start_hidden;
                    tauri::WebviewWindowBuilder::from_config(app.handle(), &cfg)?
                        .on_navigation(is_app_url)
                        .build()?;
                }
            }

            // Start watching all initially unlocked vaults (e.g., passwordless vaults in synced folders)
            if let Some(st) = app.try_state::<AppState>() {
                for (vid, dir) in initial_unlocked_dirs {
                    st.watcher.watch_vault(app.handle().clone(), vid, dir);
                }
            }

            // Restore any open floating Post-its from currently unlocked vaults off the main thread
            sticky::restore_all_unlocked_stickies_async(app.handle().clone());
        }

        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            if let Some(cfg) = app.config().app.windows.first().cloned() {
                tauri::WebviewWindowBuilder::from_config(app.handle(), &cfg)?
                    .on_navigation(is_app_url)
                    .build()?;
            }
        }

        for vid in &initial_unlocked_ids {
            background::sync_unsent_changes_after_unlock(app.handle(), vid);
        }

        Ok(())
    });

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let label = window.label().to_string();
                if label == "main" {
                    let (minimize_to_tray, hibernate_in_tray) = window
                        .app_handle()
                        .try_state::<AppState>()
                        .and_then(|st| {
                            st.manager.lock().ok().map(|m| {
                                (
                                    m.registry.settings.minimize_to_tray,
                                    m.registry.settings.hibernate_in_tray,
                                )
                            })
                        })
                        .unwrap_or((true, false));

                    if minimize_to_tray {
                        if hibernate_in_tray {
                            // Snapshot window geometry and allow WebView2 to destroy cleanly.
                            // RunEvent::ExitRequested keeps the Rust tray backend alive.
                            shortcuts::save_main_window_geometry_from_window(window);
                        } else {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                    }
                } else if let Some(note_id) = label.strip_prefix("sticky-") {
                    // Explicit Alt+F4 or OS close on a sticky window marks it closed
                    if let Some(st) = window.app_handle().try_state::<AppState>() {
                        if let Ok(mut mgr) = st.manager.lock() {
                            let _ = mgr.set_sticky_open_flag(note_id, false);
                        }
                    }
                }
            }
        });
    }

    let app = builder
        .invoke_handler(tauri::generate_handler![
            commands::is_mobile_platform,
            commands::get_default_vaults_dir,
            commands::list_vaults,
            commands::get_active_vault_id,
            commands::set_active_vault_id,
            commands::report_user_activity,
            commands::take_pending_main_action,
            commands::create_vault,
            commands::open_existing_vault,
            commands::reveal_refused_copy,
            commands::preview_refused_copy,
            commands::import_refused_copy,
            commands::remove_vault,
            commands::unlock_vault,
            commands::lock_vault,
            commands::lock_all_vaults,
            commands::list_notes,
            commands::get_note,
            commands::save_note,
            commands::reorder_notes,
            commands::create_quick_sticky_note,
            commands::delete_note_permanently,
            commands::empty_trash,
            commands::save_blob,
            commands::read_blob,
            commands::save_attachment_to_downloads,
            commands::set_handwriting_sheet_open,
            commands::enable_vault_encryption,
            commands::change_vault_password,
            commands::regenerate_recovery_key,
            commands::replace_vault_key,
            commands::get_settings,
            commands::save_settings,
            commands::get_shortcut_statuses,
            commands::check_shortcut_availability,
            commands::open_sticky_note,
            commands::close_sticky_note,
            commands::get_sticky_state,
            commands::list_open_sticky_ids,
            commands::update_sticky_state,
            commands::set_sticky_dock_expanded,
            commands::is_cursor_inside_sticky,
            commands::save_sticky_geometry,
            commands::focus_main_note,
            // Phase 3: Backup, Auto-Merge, Key Slots & Cloud OAuth Sync
            commands::export_vault_backup,
            commands::inspect_vault_backup,
            commands::import_vault_backup,
            commands::sync_vault_folder_now,
            commands::get_auth_capabilities,
            commands::list_vault_key_slots,
            commands::generate_keyfile,
            commands::pick_path,
            commands::add_keyfile_slot,
            commands::unlock_vault_with_keyfile,
            commands::enroll_windows_hello_slot,
            commands::unlock_vault_with_windows_hello,
            commands::enroll_fido2_slot,
            commands::unlock_vault_with_fido2,
            commands::remove_vault_key_slot,
            commands::rename_vault_key_slot,
            commands::cloud_get_account_statuses,
            commands::cloud_connect_account,
            commands::cloud_disconnect_account,
            commands::cloud_list_folders,
            commands::cloud_create_folder,
            commands::cloud_link_vault,
            commands::cloud_vaults_to_reattach,
            commands::cloud_send_vault_to_new_folder,
            commands::cloud_update_sync_options,
            commands::cloud_unlink_vault,
            commands::cloud_sync_vault,
            commands::cloud_import_vault,
            lan::commands::lan_get_status,
            lan::commands::lan_set_server_enabled,
            lan::commands::lan_start_pairing,
            lan::commands::lan_cancel_pairing,
            lan::commands::lan_remove_device,
            lan::commands::lan_read_pairing_code,
            lan::commands::lan_pair,
            lan::commands::lan_remove_peer,
            lan::commands::lan_list_peer_vaults,
            lan::commands::lan_link_vault,
            lan::commands::lan_unlink_vault,
            lan::commands::lan_import_vault,
            lan::commands::lan_take_pending_pair_link,
            lan::commands::lan_scan_qr_code,
            lan::commands::lan_open_app_settings,
        ])
        .build(tauri::generate_context!())
        .expect("Failed to build A Note");

    app.run(|#[allow(unused_variables)] app_handle, event| {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let RunEvent::WindowEvent {
            event: window_event,
            ..
        } = &event
        {
            match window_event {
                tauri::WindowEvent::Resumed => background::on_app_resumed(app_handle),
                tauri::WindowEvent::Suspended => background::on_app_suspended(app_handle),
                _ => {}
            }
        }
        if let RunEvent::ExitRequested { code, api, .. } = event {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if code.is_none() {
                let keep_alive = app_handle
                    .try_state::<AppState>()
                    .map(|st| {
                        !st.is_quitting.load(Ordering::SeqCst)
                            && st
                                .manager
                                .lock()
                                .ok()
                                .map(|m| m.registry.settings.minimize_to_tray)
                                .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if keep_alive {
                    api.prevent_exit();
                }
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            let _ = (code, api);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::is_app_url;

    fn allowed(url: &str) -> bool {
        is_app_url(&tauri::Url::parse(url).unwrap())
    }

    #[test]
    fn windows_only_load_the_apps_own_pages() {
        assert!(allowed("tauri://localhost/index.html"));
        assert!(allowed("http://tauri.localhost/index.html?mode=sticky&vaultId=a&noteId=b"));
        assert!(allowed("https://tauri.localhost/"));
        assert!(allowed("about:blank"));

        assert!(!allowed("https://example.com/"));
        assert!(!allowed("https://tauri.localhost.example.com/"));
        assert!(!allowed("https://example.com/?x=tauri.localhost"));
        assert!(!allowed("http://user@example.com/tauri.localhost"));
        assert!(!allowed("file:///C:/Windows/System32/calc.exe"));
        assert!(!allowed("data:text/html,<h1>x</h1>"));
        assert!(!allowed("javascript:alert(1)"));
        assert!(!allowed("about:srcdoc"));
        assert!(!allowed("ms-msdt:/id"));
    }
}
