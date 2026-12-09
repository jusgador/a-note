//! Which window may call which command. With the app's commands declared in `build.rs`, a
//! command nobody was given is refused at run time, in silence for whoever wrote it: these tests
//! fail at once instead, and make widening what a sticky note window may call a visible change.

use std::collections::BTreeSet;

const DECLARED: &[&str] = include!("../app-commands.rs");

/// All a floating sticky note window needs: its own note and attachments, its own window, the
/// settings it is drawn with, and telling the app that the user is there.
const STICKY_WINDOW: &[&str] = &[
    "close_sticky_note",
    "focus_main_note",
    "get_note",
    "get_settings",
    "get_sticky_state",
    "is_cursor_inside_sticky",
    "read_blob",
    "report_user_activity",
    "save_blob",
    "save_note",
    "save_sticky_geometry",
    "set_sticky_dock_expanded",
    "update_sticky_state",
];

fn registered() -> BTreeSet<String> {
    let lib = include_str!("lib.rs");
    let start = lib.find("generate_handler![").expect("handler list");
    let end = start + lib[start..].find("])").expect("end of handler list");
    lib[start..end]
        .lines()
        .filter_map(|line| line.trim().trim_end_matches(',').rsplit("::").next())
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

struct Capability {
    windows: Vec<String>,
    /// The app's own commands it allows, as command names.
    commands: BTreeSet<String>,
}

fn capability(json: &str) -> Capability {
    let value: serde_json::Value = serde_json::from_str(json).expect("capability file");
    let strings = |key: &str| -> Vec<String> {
        value[key]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    Capability {
        windows: strings("windows"),
        commands: strings("permissions")
            .iter()
            .filter_map(|p| p.strip_prefix("allow-"))
            .map(|c| c.replace('-', "_"))
            .collect(),
    }
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn every_registered_command_is_declared_and_nothing_else() {
    assert_eq!(registered(), set(DECLARED));
    assert_eq!(set(DECLARED).len(), DECLARED.len(), "a command is listed twice");
}

#[test]
fn the_main_window_may_call_every_command() {
    let shared = capability(include_str!("../capabilities/default.json"));
    let main = capability(include_str!("../capabilities/main.json"));
    assert_eq!(main.windows, vec!["main".to_string()], "only the main window");
    let all: BTreeSet<String> = shared.commands.union(&main.commands).cloned().collect();
    assert_eq!(all, registered(), "a command no window may call, or a permission for none");
    assert!(shared.commands.is_disjoint(&main.commands), "a command given twice");
}

#[test]
fn a_sticky_note_window_may_call_only_what_it_needs() {
    let shared = capability(include_str!("../capabilities/default.json"));
    assert!(shared.windows.contains(&"sticky-*".to_string()));
    assert_eq!(shared.commands, set(STICKY_WINDOW));

    // Nothing else reaches it by another capability file
    let desktop = capability(include_str!("../capabilities/desktop.json"));
    assert!(desktop.commands.is_disjoint(&registered()));

    // What it must never have: the vault's keys, other notes, files and the cloud
    for forbidden in [
        "change_vault_password",
        "replace_vault_key",
        "remove_vault_key_slot",
        "export_vault_backup",
        "generate_keyfile",
        "pick_path",
        "remove_vault",
        "delete_note_permanently",
        "list_notes",
        "unlock_vault",
        "cloud_sync_vault",
        "save_settings",
    ] {
        assert!(registered().contains(forbidden), "{forbidden} is not a command");
        assert!(!shared.commands.contains(forbidden), "{forbidden}");
    }
}
