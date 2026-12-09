#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::collections::HashSet;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::str::FromStr;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager};

use crate::background::{self, PendingMainAction};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::background::MainWindowGeometry;
use crate::commands::AppState;
use crate::models::{NoteUpdatedEvent, ShortcutActionStatus, ShortcutConfig};
use crate::sticky;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub fn normalize_accelerator(raw: &str) -> String {
    raw.split('+')
        .map(|part| {
            let p = part.trim();
            match p.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "Ctrl".to_string(),
                "alt" | "option" => "Alt".to_string(),
                "shift" => "Shift".to_string(),
                "win" | "meta" | "cmd" | "command" | "super" => "Super".to_string(),
                "esc" | "escape" => "Escape".to_string(),
                "space" | " " => "Space".to_string(),
                "enter" | "return" => "Enter".to_string(),
                "backspace" => "Backspace".to_string(),
                "delete" | "del" => "Delete".to_string(),
                "tab" => "Tab".to_string(),
                other if other.len() == 1 => other.to_ascii_uppercase(),
                other if other.starts_with('f') && other[1..].chars().all(|c| c.is_ascii_digit()) => {
                    other.to_ascii_uppercase()
                }
                _ => p.to_string(),
            }
        })
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn save_main_window_geometry_from_window(window: &tauri::Window) {
    // Do not overwrite saved geometry with Windows minimized sentinel coordinates (-32000)
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    let lx = pos.x as f64 / scale;
    let ly = pos.y as f64 / scale;
    let lw = (size.width as f64 / scale).clamp(760.0, 3840.0);
    let lh = (size.height as f64 / scale).clamp(520.0, 2160.0);

    // Ignore bogus off-screen coordinates
    if lx < -10_000.0 || ly < -10_000.0 {
        return;
    }

    if let Some(state) = window.app_handle().try_state::<AppState>() {
        if let Ok(mut guard) = state.last_main_geometry.lock() {
            let prev = *guard;
            // When maximized, preserve previous normal size/pos if known so unmaximize feels natural
            let geom = if maximized {
                if let Some(p) = prev {
                    MainWindowGeometry {
                        maximized: true,
                        ..p
                    }
                } else {
                    MainWindowGeometry {
                        x: lx,
                        y: ly,
                        width: 1120.0,
                        height: 740.0,
                        maximized: true,
                    }
                }
            } else {
                MainWindowGeometry {
                    x: lx,
                    y: ly,
                    width: lw,
                    height: lh,
                    maximized: false,
                }
            };
            *guard = Some(geom);
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct CreatingFlagReset {
    app: AppHandle,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Drop for CreatingFlagReset {
    fn drop(&mut self) {
        if let Some(st) = self.app.try_state::<AppState>() {
            st.main_window_creating.store(false, Ordering::SeqCst);
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn dispatch_pending_action_live(app: &AppHandle, action: PendingMainAction) {
    match action {
        PendingMainAction::OpenNote { vault_id, note_id } => {
            let _ = app.emit(
                "main:open-note",
                serde_json::json!({ "vaultId": vault_id, "noteId": note_id }),
            );
        }
        PendingMainAction::NeedUnlockToast => {
            let _ = app.emit("shortcut:need-unlock", ());
        }
    }
}

/// Ensures the `main` window is visible and focused. If it was hibernated (destroyed to
/// release WebView2 RAM while minimized to tray), recreates it safely off the UI thread.
pub fn ensure_main_window_visible(app: &AppHandle, pending_action: Option<PendingMainAction>) {
    if let Some(state) = app.try_state::<AppState>() {
        state.background.touch_activity();
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
            if let Some(action) = pending_action {
                dispatch_pending_action_live(app, action);
            }
            return;
        }

        // Main window was hibernated: queue any pending action for bootstrap pickup
        if let Some(state) = app.try_state::<AppState>() {
            if let Some(action) = pending_action {
                if let Ok(mut slot) = state.pending_main_action.lock() {
                    *slot = Some(action);
                }
            }
            // Prevent concurrent duplicate builds from rapid tray double-clicks
            if state
                .main_window_creating
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
        }

        // CRITICAL on Windows: always construct WebviewWindowBuilder off the main UI thread
        // so WebView2 COM initialization never deadlocks when called from tray callbacks.
        let handle = app.clone();
        std::thread::spawn(move || {
            let _reset = CreatingFlagReset {
                app: handle.clone(),
            };

            if let Some(existing) = handle.get_webview_window("main") {
                let _ = existing.show();
                let _ = existing.unminimize();
                let _ = existing.set_focus();
                return;
            }

            let saved_geom = handle
                .try_state::<AppState>()
                .and_then(|st| st.last_main_geometry.lock().ok().and_then(|g| *g));

            let mut builder = tauri::WebviewWindowBuilder::new(
                &handle,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("A Note")
            .resizable(true)
            .min_inner_size(760.0, 520.0)
            .focused(true)
            .on_navigation(crate::is_app_url);

            if let Some(geom) = saved_geom {
                builder = builder
                    .inner_size(geom.width.max(760.0), geom.height.max(520.0))
                    .position(geom.x, geom.y);
            } else {
                builder = builder.inner_size(1120.0, 740.0).center();
            }

            if let Ok(window) = builder.build() {
                if saved_geom.map(|g| g.maximized).unwrap_or(false) {
                    let _ = window.maximize();
                }
                let _ = window.show();
                let _ = window.set_focus();
            }
        });
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = pending_action;
}

pub fn show_main_window(app: &AppHandle) {
    ensure_main_window_visible(app, None);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn hide_or_hibernate_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let should_hibernate = app
        .try_state::<AppState>()
        .and_then(|st| {
            st.manager
                .lock()
                .ok()
                .map(|m| m.registry.settings.minimize_to_tray && m.registry.settings.hibernate_in_tray)
        })
        .unwrap_or(false);

    if should_hibernate {
        save_main_window_geometry_from_window(&window.as_ref().window());
        let _ = window.destroy();
    } else {
        let _ = window.hide();
    }
}

#[allow(dead_code)]
pub fn toggle_main_window(app: &AppHandle) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Some(window) = app.get_webview_window("main") {
            let is_visible = window.is_visible().unwrap_or(false);
            let is_minimized = window.is_minimized().unwrap_or(false);
            if is_visible && !is_minimized {
                hide_or_hibernate_main_window(app);
            } else {
                ensure_main_window_visible(app, None);
            }
        } else {
            // Main window was hibernated -> recreate and show it
            ensure_main_window_visible(app, None);
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = app;
}

#[allow(dead_code)]
pub fn trigger_quick_floating_note(app: &AppHandle) {
    let created = {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        state.background.touch_activity();
        let Ok(mut mgr) = state.manager.lock() else {
            return;
        };
        let Some(vault_id) = mgr.find_unlocked_vault_for_quick_note() else {
            drop(mgr);
            ensure_main_window_visible(app, Some(PendingMainAction::NeedUnlockToast));
            return;
        };
        match mgr.create_quick_note(&vault_id) {
            Ok(note) => Some((vault_id, note)),
            Err(_) => None,
        }
    };

    if let Some((vault_id, note)) = created {
        let _ = app.emit(
            "note:updated",
            NoteUpdatedEvent {
                vault_id: vault_id.clone(),
                note: note.clone(),
            },
        );
        background::schedule_cloud_sync_on_save_if_enabled(app, &vault_id);
        let _ = sticky::open_sticky_window(app, &vault_id, &note.id);
    }
}

#[allow(dead_code)]
pub fn trigger_lock_all_vaults(app: &AppHandle) {
    // Every caller runs this off the main thread (tray, global shortcut, auto-lock), as the
    // wait for the sticky notes requires
    let about_to_lock = app
        .try_state::<AppState>()
        .and_then(|state| state.manager.lock().ok().map(|mgr| mgr.unlocked_encrypted_vault_ids()))
        .unwrap_or_default();
    sticky::flush_stickies_for_vaults(app, &about_to_lock);

    let locked_ids = {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let ids = {
            let Ok(mut mgr) = state.manager.lock() else {
                return;
            };
            mgr.lock_all_encrypted_vaults()
        };
        state.watcher.unwatch_vaults(&ids);
        state.background.clear_vaults_timers(&ids);
        ids
    };

    sticky::hide_stickies_for_vaults(app, &locked_ids);
    let _ = app.emit("tray:locked-all", ());
}

#[allow(dead_code)]
pub fn execute_shortcut_action(app: &AppHandle, action: &str) {
    match action {
        "toggleBoard" => toggle_main_window(app),
        "quickNote" => trigger_quick_floating_note(app),
        "lockAll" => trigger_lock_all_vaults(app),
        _ => {}
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn apply_global_shortcuts(
    app: &AppHandle,
    config: &ShortcutConfig,
) -> Vec<ShortcutActionStatus> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let entries = [
        ("toggleBoard", config.toggle_board.clone(), config.toggle_board_enabled),
        ("quickNote", config.quick_note.clone(), config.quick_note_enabled),
        ("lockAll", config.lock_all.clone(), config.lock_all_enabled),
    ];

    let mut seen: HashSet<String> = HashSet::new();
    let mut statuses = Vec::with_capacity(entries.len());

    for (action, raw_accel, enabled) in entries {
        let normalized = normalize_accelerator(&raw_accel);
        if !enabled || normalized.is_empty() {
            statuses.push(ShortcutActionStatus {
                action: action.to_string(),
                accelerator: normalized,
                enabled,
                registered: false,
                conflict: None,
            });
            continue;
        }

        let parsed = match Shortcut::from_str(&normalized) {
            Ok(s) => s,
            Err(e) => {
                statuses.push(ShortcutActionStatus {
                    action: action.to_string(),
                    accelerator: normalized,
                    enabled,
                    registered: false,
                    conflict: Some(format!(
                        "{} ({})",
                        crate::i18n::tr("Combinação inválida", "Invalid shortcut combination"),
                        e
                    )),
                });
                continue;
            }
        };

        let dedup_key = parsed.to_string();
        if !seen.insert(dedup_key) {
            statuses.push(ShortcutActionStatus {
                action: action.to_string(),
                accelerator: normalized,
                enabled,
                registered: false,
                conflict: Some(
                    crate::i18n::tr(
                        "Conflito interno: este atalho já está atribuído a outra ação do A Note.",
                        "Internal conflict: this shortcut is already assigned to another A Note action.",
                    )
                    .to_string(),
                ),
            });
            continue;
        }

        let action_owned = action.to_string();
        match gs.on_shortcut(parsed, move |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                // CRITICAL on Windows: run outside the main UI event loop thread so
                // WebviewWindowBuilder::build() never deadlocks WebView2 COM creation.
                let handle = app_handle.clone();
                let act = action_owned.clone();
                std::thread::spawn(move || {
                    execute_shortcut_action(&handle, &act);
                });
            }
        }) {
            Ok(()) => {
                statuses.push(ShortcutActionStatus {
                    action: action.to_string(),
                    accelerator: normalized,
                    enabled,
                    registered: true,
                    conflict: None,
                });
            }
            Err(e) => {
                statuses.push(ShortcutActionStatus {
                    action: action.to_string(),
                    accelerator: normalized,
                    enabled,
                    registered: false,
                    conflict: Some(format!(
                        "{} ({}).",
                        crate::i18n::tr(
                            "Conflito: o Windows ou outro aplicativo já usa este atalho",
                            "Conflict: Windows or another app is already using this shortcut"
                        ),
                        e
                    )),
                });
            }
        }
    }

    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut guard) = state.shortcut_statuses.lock() {
            *guard = statuses.clone();
        }
    }

    statuses
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn apply_global_shortcuts(
    _app: &AppHandle,
    config: &ShortcutConfig,
) -> Vec<ShortcutActionStatus> {
    vec![
        ShortcutActionStatus {
            action: "toggleBoard".to_string(),
            accelerator: config.toggle_board.clone(),
            enabled: config.toggle_board_enabled,
            registered: false,
            conflict: None,
        },
        ShortcutActionStatus {
            action: "quickNote".to_string(),
            accelerator: config.quick_note.clone(),
            enabled: config.quick_note_enabled,
            registered: false,
            conflict: None,
        },
        ShortcutActionStatus {
            action: "lockAll".to_string(),
            accelerator: config.lock_all.clone(),
            enabled: config.lock_all_enabled,
            registered: false,
            conflict: None,
        },
    ]
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn check_shortcut_availability(
    app: &AppHandle,
    action: &str,
    accelerator: &str,
    other_shortcuts: &[(String, String)],
) -> ShortcutActionStatus {
    let normalized = normalize_accelerator(accelerator);
    if normalized.is_empty() {
        return ShortcutActionStatus {
            action: action.to_string(),
            accelerator: normalized,
            enabled: false,
            registered: false,
            conflict: None,
        };
    }

    let parsed = match Shortcut::from_str(&normalized) {
        Ok(s) => s,
        Err(e) => {
            return ShortcutActionStatus {
                action: action.to_string(),
                accelerator: normalized,
                enabled: true,
                registered: false,
                conflict: Some(crate::trf!("Combinação inválida ({})", "Invalid combination ({})", e)),
            };
        }
    };

    let target_key = parsed.to_string();
    for (other_action, other_accel) in other_shortcuts {
        if other_action == action || other_accel.trim().is_empty() {
            continue;
        }
        if let Ok(other_parsed) = Shortcut::from_str(&normalize_accelerator(other_accel)) {
            if other_parsed.to_string() == target_key {
                return ShortcutActionStatus {
                    action: action.to_string(),
                    accelerator: normalized,
                    enabled: true,
                    registered: false,
                    conflict: Some(
                        crate::i18n::tr("Conflito interno: este atalho já está em uso em outra ação.", "Internal conflict: this shortcut is already used by another action.").to_string(),
                    ),
                };
            }
        }
    }

    let gs = app.global_shortcut();
    if gs.is_registered(parsed) {
        // Already registered by our own app (safe)
        return ShortcutActionStatus {
            action: action.to_string(),
            accelerator: normalized,
            enabled: true,
            registered: true,
            conflict: None,
        };
    }

    // Probe OS availability cleanly by registering and immediately unregistering
    match gs.register(parsed) {
        Ok(()) => {
            let _ = gs.unregister(parsed);
            ShortcutActionStatus {
                action: action.to_string(),
                accelerator: normalized,
                enabled: true,
                registered: true,
                conflict: None,
            }
        }
        Err(e) => ShortcutActionStatus {
            action: action.to_string(),
            accelerator: normalized,
            enabled: true,
            registered: false,
            conflict: Some(crate::trf!(
                "Conflito: o Windows ou outro aplicativo já utiliza este atalho ({}).", "Conflict: Windows or another app already uses this shortcut ({}).",
                e
            )),
        },
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn check_shortcut_availability(
    _app: &AppHandle,
    action: &str,
    accelerator: &str,
    _other_shortcuts: &[(String, String)],
) -> ShortcutActionStatus {
    ShortcutActionStatus {
        action: action.to_string(),
        accelerator: normalize_accelerator(accelerator),
        enabled: !accelerator.trim().is_empty(),
        registered: false,
        conflict: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_common_accelerators() {
        assert_eq!(normalize_accelerator("ctrl + alt + n"), "Ctrl+Alt+N");
        assert_eq!(normalize_accelerator("Win+Shift+a"), "Super+Shift+A");
        assert_eq!(normalize_accelerator("control+f5"), "Ctrl+F5");
        assert_eq!(normalize_accelerator("  "), "");
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn parses_normalized_shortcuts_with_tauri_plugin() {
        assert!(Shortcut::from_str(&normalize_accelerator("Ctrl+Alt+A")).is_ok());
        assert!(Shortcut::from_str(&normalize_accelerator("Ctrl+Shift+F2")).is_ok());
        assert!(Shortcut::from_str(&normalize_accelerator("Win+Alt+N")).is_ok());
    }
}
