#[cfg(any(target_os = "android", target_os = "ios"))]
use tauri::AppHandle;

#[cfg(any(target_os = "android", target_os = "ios"))]
use crate::models::StickyWindowState;

pub fn sticky_label(note_id: &str) -> String {
    format!("sticky-{}", note_id)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop {
    use tauri::{
        AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
        WebviewWindowBuilder,
    };

    use super::sticky_label;
    use crate::commands::AppState;
    use crate::models::{DockSettings, StickyWindowState};

    fn encode_query_component(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        for b in input.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char);
                }
                _ => out.push_str(&format!("%{:02X}", b)),
            }
        }
        out
    }

    pub fn position_docked_window(
        window: &WebviewWindow,
        state: &StickyWindowState,
        dock: &DockSettings,
        expanded: bool,
    ) -> Result<(), String> {
        let Some(edge) = state.docked_edge.as_deref() else {
            return Ok(());
        };

        let monitor = window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten())
            .ok_or_else(|| crate::i18n::tr("Monitor não encontrado para ancoragem.", "No monitor found to dock to.").to_string())?;

        let scale = monitor.scale_factor();
        let work = monitor.work_area();
        let work_x = work.position.x;
        let work_y = work.position.y;
        let work_w = work.size.width as i32;
        let work_h = work.size.height as i32;

        let peek_w_logical = dock.peek_width_px.clamp(12, 48) as f64;
        let exp_w_logical = state.width.max(240) as f64;
        let exp_h_logical = state.height.max(200) as f64;
        let tab_h_logical = exp_h_logical.clamp(110.0, 210.0);

        let (w_px, h_px) = if expanded {
            (
                (exp_w_logical * scale).round() as u32,
                (exp_h_logical * scale).round() as u32,
            )
        } else {
            (
                (peek_w_logical * scale).round() as u32,
                (tab_h_logical * scale).round() as u32,
            )
        };

        let x_px = if edge == "left" {
            work_x
        } else {
            work_x + work_w - (w_px as i32)
        };

        let desired_y_px = match state.y {
            Some(logical_y) => (logical_y as f64 * scale).round() as i32,
            None => work_y + (96.0 * scale).round() as i32,
        };
        let max_y_px = (work_y + work_h - h_px as i32).max(work_y);
        let y_px = desired_y_px.clamp(work_y, max_y_px);

        let size = PhysicalSize::new(w_px, h_px);
        let pos = PhysicalPosition::new(x_px, y_px);

        if edge == "right" && expanded {
            let _ = window.set_position(pos);
            let _ = window.set_size(size);
            let _ = window.set_position(pos);
        } else {
            let _ = window.set_size(size);
            let _ = window.set_position(pos);
        }

        Ok(())
    }

    fn spawn_sticky_window(
        app: &AppHandle,
        state: &StickyWindowState,
        dock: &DockSettings,
        start_collapsed: bool,
        focus_window: bool,
    ) -> Result<(), String> {
        let label = sticky_label(&state.note_id);
        if let Some(existing) = app.get_webview_window(&label) {
            let _ = existing.show();
            let _ = existing.unminimize();
            let _ = existing.set_always_on_top(state.always_on_top || state.docked_edge.is_some());
            if state.docked_edge.is_some() {
                let _ = position_docked_window(&existing, state, dock, !start_collapsed);
            }
            if focus_window {
                let _ = existing.set_focus();
            }
            return Ok(());
        }

        let url_str = format!(
            "index.html?mode=sticky&vaultId={}&noteId={}&collapsed={}",
            encode_query_component(&state.vault_id),
            encode_query_component(&state.note_id),
            if start_collapsed && state.docked_edge.is_some() && !state.dock_locked_open {
                "1"
            } else {
                "0"
            }
        );

        let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url_str.into()))
            .title(crate::i18n::tr("Post-it — A Note", "Sticky Note — A Note"))
            .on_navigation(crate::is_app_url)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(true)
            .skip_taskbar(true)
            .focused(focus_window)
            .always_on_top(state.always_on_top || state.docked_edge.is_some())
            .min_inner_size(12.0, 90.0)
            .inner_size(state.width.max(240) as f64, state.height.max(200) as f64);

        if let (Some(x), Some(y)) = (state.x, state.y) {
            if state.docked_edge.is_none() {
                builder = builder.position(x as f64, y as f64);
            }
        } else if state.docked_edge.is_none() {
            // Cascade open stickies cleanly so new notes don't overlap identically
            let open_count = app
                .webview_windows()
                .keys()
                .filter(|k| k.starts_with("sticky-"))
                .count() as i32;
            let offset = (open_count % 8) * 28;
            builder = builder.position((180 + offset) as f64, (120 + offset) as f64);
        }

        let window = builder
            .build()
            .map_err(|e| crate::trf!("Falha ao abrir janela Post-it: {}", "Failed to open the sticky note window: {}", e))?;

        if state.docked_edge.is_some() {
            let expanded = !start_collapsed || state.dock_locked_open;
            let _ = position_docked_window(&window, state, dock, expanded);
        }

        Ok(())
    }

    pub fn open_sticky_window(
        app: &AppHandle,
        vault_id: &str,
        note_id: &str,
    ) -> Result<StickyWindowState, String> {
        let (state, dock) = {
            let app_state = app
                .try_state::<AppState>()
                .ok_or_else(|| crate::i18n::tr("Estado da aplicação indisponível.", "The app state is unavailable.").to_string())?;
            let mut mgr = app_state
                .manager
                .lock()
                .map_err(|e| crate::trf!("Erro ao bloquear estado: {}", "Error locking the state: {}", e))?;

            // Ensure note exists in unlocked vault
            let _ = mgr
                .get_note(vault_id, note_id)
                .map_err(|e| e.to_string())?;

            let dock = mgr.registry.settings.dock.clone();
            let mut st = mgr
                .get_sticky_state(note_id)
                .unwrap_or_else(|| {
                    StickyWindowState::new_default(
                        vault_id.to_string(),
                        note_id.to_string(),
                        dock.default_opacity,
                    )
                });
            st.vault_id = vault_id.to_string();
            st.is_open = true;
            let saved = mgr.upsert_sticky_state(st).map_err(|e| e.to_string())?;
            (saved, dock)
        };

        spawn_sticky_window(app, &state, &dock, false, true)?;
        let _ = app.emit("sticky:state-updated", &state);
        let _ = app.emit("sticky:list-changed", ());
        Ok(state)
    }

    pub fn close_sticky_window(
        app: &AppHandle,
        note_id: &str,
        mark_closed_in_registry: bool,
    ) -> Result<(), String> {
        if mark_closed_in_registry {
            if let Some(app_state) = app.try_state::<AppState>() {
                if let Ok(mut mgr) = app_state.manager.lock() {
                    let _ = mgr.set_sticky_open_flag(note_id, false);
                }
            }
        }

        let label = sticky_label(note_id);
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.destroy();
        }
        let _ = app.emit("sticky:list-changed", ());
        Ok(())
    }

    pub fn hide_stickies_for_vaults(app: &AppHandle, vault_ids: &[String]) {
        let note_ids: Vec<String> = {
            let Some(app_state) = app.try_state::<AppState>() else {
                return;
            };
            let Ok(mgr) = app_state.manager.lock() else {
                return;
            };
            mgr.registry
                .sticky_windows
                .iter()
                .filter(|s| vault_ids.iter().any(|v| v == &s.vault_id))
                .map(|s| s.note_id.clone())
                .collect()
        };

        for note_id in note_ids {
            let label = sticky_label(&note_id);
            if let Some(window) = app.get_webview_window(&label) {
                // Destroy WebView without setting is_open=false so unlocking restores them cleanly
                // and zero decrypted text lingers in hidden DOMs.
                let _ = window.destroy();
            }
        }
        let _ = app.emit("sticky:list-changed", ());
    }

    pub fn restore_stickies_for_vault_async(
        app: AppHandle,
        vault_id: String,
        start_collapsed_if_docked: bool,
    ) {
        std::thread::spawn(move || {
            let (stickies, dock, enabled) = {
                let Some(app_state) = app.try_state::<AppState>() else {
                    return;
                };
                let Ok(mgr) = app_state.manager.lock() else {
                    return;
                };
                (
                    mgr.open_stickies_for_vault(&vault_id),
                    mgr.registry.settings.dock.clone(),
                    mgr.registry.settings.restore_stickies_on_launch,
                )
            };

            if !enabled || stickies.is_empty() {
                return;
            }

            for st in stickies {
                let _ = spawn_sticky_window(&app, &st, &dock, start_collapsed_if_docked, false);
            }
            let _ = app.emit("sticky:list-changed", ());
        });
    }

    pub fn restore_all_unlocked_stickies_async(app: AppHandle) {
        std::thread::spawn(move || {
            // Give the main Windows event loop a brief moment to start pumping messages
            std::thread::sleep(std::time::Duration::from_millis(200));

            let (stickies, dock, enabled) = {
                let Some(app_state) = app.try_state::<AppState>() else {
                    return;
                };
                let Ok(mgr) = app_state.manager.lock() else {
                    return;
                };
                (
                    mgr.open_stickies_for_unlocked_vaults(),
                    mgr.registry.settings.dock.clone(),
                    mgr.registry.settings.restore_stickies_on_launch,
                )
            };

            if !enabled || stickies.is_empty() {
                return;
            }

            for st in stickies {
                let _ = spawn_sticky_window(&app, &st, &dock, true, false);
            }
            let _ = app.emit("sticky:list-changed", ());
        });
    }

    pub fn list_currently_open_sticky_ids(app: &AppHandle) -> Vec<String> {
        app.webview_windows()
            .keys()
            .filter_map(|label| label.strip_prefix("sticky-").map(|s| s.to_string()))
            .collect()
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use desktop::{
    close_sticky_window, hide_stickies_for_vaults, list_currently_open_sticky_ids,
    open_sticky_window, position_docked_window, restore_all_unlocked_stickies_async,
    restore_stickies_for_vault_async,
};

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn open_sticky_window(
    _app: &AppHandle,
    _vault_id: &str,
    _note_id: &str,
) -> Result<StickyWindowState, String> {
    Err(crate::i18n::tr("Post-its flutuantes estão disponíveis apenas na versão desktop.", "Floating sticky notes are only available on desktop.").into())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn close_sticky_window(
    _app: &AppHandle,
    _note_id: &str,
    _mark_closed_in_registry: bool,
) -> Result<(), String> {
    Ok(())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn hide_stickies_for_vaults(_app: &AppHandle, _vault_ids: &[String]) {}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn restore_stickies_for_vault_async(
    _app: AppHandle,
    _vault_id: String,
    _start_collapsed_if_docked: bool,
) {
}

#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(dead_code)]
pub fn restore_all_unlocked_stickies_async(_app: AppHandle) {}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn list_currently_open_sticky_ids(_app: &AppHandle) -> Vec<String> {
    Vec::new()
}
