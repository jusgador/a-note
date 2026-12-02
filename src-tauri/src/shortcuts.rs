#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::collections::HashSet;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::str::FromStr;

use tauri::{AppHandle, Emitter, Manager};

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

pub fn show_main_window(app: &AppHandle) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = app;
}

#[allow(dead_code)]
pub fn toggle_main_window(app: &AppHandle) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(window) = app.get_webview_window("main") {
        let is_visible = window.is_visible().unwrap_or(false);
        let is_minimized = window.is_minimized().unwrap_or(false);
        if is_visible && !is_minimized {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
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
        let Ok(mut mgr) = state.manager.lock() else {
            return;
        };
        let Some(vault_id) = mgr.find_unlocked_vault_for_quick_note() else {
            drop(mgr);
            show_main_window(app);
            let _ = app.emit("shortcut:need-unlock", ());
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
        let _ = sticky::open_sticky_window(app, &vault_id, &note.id);
    }
}

#[allow(dead_code)]
pub fn trigger_lock_all_vaults(app: &AppHandle) {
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
                conflict: Some(format!("Combinação inválida ({})", e)),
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
                        "Conflito interno: este atalho já está em uso em outra ação.".to_string(),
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
            conflict: Some(format!(
                "Conflito: o Windows ou outro aplicativo já utiliza este atalho ({}).",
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
