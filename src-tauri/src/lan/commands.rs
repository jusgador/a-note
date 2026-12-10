//! What the window can ask about the local network sync: turning this computer's server on and
//! off, pairing, and linking vaults to a paired computer.

use std::path::PathBuf;

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, State};

use super::client::{self, LanError};
use super::PairingCode;
use crate::background;
use crate::cloud;
use crate::commands::{import_target_dir, start_vault_services, AppState};
use crate::i18n::{is_pt, tr};
use crate::keyslots;
use crate::models::{LanPeer, LanSyncConfig, VaultSummary};
use crate::sticky;
use crate::vault::VaultManager;

fn err_str<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanDeviceInfo {
    pub id: String,
    pub name: String,
    pub paired_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPeerInfo {
    pub id: String,
    pub name: String,
    pub address: Option<String>,
    pub paired_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanStatus {
    /// Whether this device can be the computer other devices sync with (desktop only).
    pub can_serve: bool,
    pub server_enabled: bool,
    pub server_running: bool,
    pub server_error: Option<String>,
    pub device_name: String,
    pub addresses: Vec<String>,
    pub port: u16,
    /// Devices allowed to sync with this computer.
    pub devices: Vec<LanDeviceInfo>,
    /// Computers this device syncs with.
    pub peers: Vec<LanPeerInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPairingOffer {
    /// The pairing link, to copy by hand when the QR code cannot be read.
    pub code: String,
    /// The same link as a QR code: one string per row, '1' for a dark module.
    pub qr: Vec<String>,
    pub expires_in_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPairResult {
    pub peer: LanPeerInfo,
    /// Names of the vaults that are on both sides and now sync with the computer.
    pub linked_vaults: Vec<String>,
    /// How many vaults the computer has that are not on this device.
    pub other_vaults: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanRemoteVaultInfo {
    pub id: String,
    pub name: String,
    pub encrypted: bool,
    /// The vault of this device that is the same one, if it is here.
    pub local_vault_id: Option<String>,
    /// Whether that vault already syncs with this computer.
    pub linked: bool,
}

fn peer_info(peer: &LanPeer) -> LanPeerInfo {
    LanPeerInfo {
        id: peer.id.clone(),
        name: peer.name.clone(),
        address: peer.addresses.first().cloned(),
        paired_at: peer.paired_at.clone(),
    }
}

/// Puts the address the computer answered at first in its list, so it is tried first next time.
pub fn remember_peer_address(mgr: &mut VaultManager, peer_id: &str, address: &str) {
    let Some(peer) = mgr.registry.lan.peers.iter_mut().find(|p| p.id == peer_id) else {
        return;
    };
    if peer.addresses.first().map(String::as_str) == Some(address) {
        return;
    }
    peer.addresses.retain(|a| a != address);
    peer.addresses.insert(0, address.to_string());
    peer.addresses.truncate(4);
    let _ = mgr.save_registry();
}

fn find_peer(state: &AppState, peer_id: &str) -> Result<(LanPeer, String), String> {
    let not_paired = || {
        tr(
            "Este aparelho não está pareado com esse computador.",
            "This device is not paired with that computer.",
        )
        .to_string()
    };
    let peer = state
        .manager
        .lock()
        .map_err(err_str)?
        .registry
        .lan
        .peers
        .iter()
        .find(|p| p.id == peer_id)
        .cloned()
        .ok_or_else(not_paired)?;
    let token = super::peer_token(&peer.id).ok_or_else(not_paired)?;
    Ok((peer, token))
}

async fn reach_peer(state: &AppState, peer_id: &str) -> Result<client::Reached, String> {
    let (peer, token) = find_peer(state, peer_id)?;
    let reached = client::reach(&peer, &token)
        .await
        .map_err(|e| e.message(&peer.name))?;
    if let Ok(mut mgr) = state.manager.lock() {
        remember_peer_address(&mut mgr, &peer.id, &reached.address);
    }
    Ok(reached)
}

// ---------------------------------------------------------------------------
// This computer as the server (desktop only)
// ---------------------------------------------------------------------------

#[cfg(desktop)]
mod serving {
    use std::sync::{Arc, Mutex};

    use tauri::{AppHandle, Emitter, Manager};

    use crate::background;
    use crate::commands::AppState;
    use crate::keyslots;
    use crate::lan::server::{self, Host};
    use crate::lan::SOURCE_LABEL;
    use crate::models::{LanDevice, SyncMergeReport, VaultNotesReloadedEvent};
    use crate::vault::VaultManager;

    struct AppHost(AppHandle);

    impl Host for AppHost {
        fn manager(&self) -> &Mutex<VaultManager> {
            &self.0.state::<AppState>().inner().manager
        }

        fn computer_name(&self) -> String {
            keyslots::device_name()
        }

        fn merged(&self, vault_id: &str, report: &SyncMergeReport) {
            background::announce_remote_merge(&self.0, vault_id, report);
        }

        fn vault_file_replaced(&self, vault_id: &str) {
            crate::watcher::trigger_external_merge(&self.0, vault_id);
        }

        fn blob_received(&self, vault_id: &str) {
            // Notes already on screen may be waiting for this attachment
            let _ = self.0.emit(
                "vault:notes-reloaded",
                VaultNotesReloadedEvent {
                    vault_id: vault_id.to_string(),
                    source: SOURCE_LABEL.to_string(),
                    notes_added: 0,
                    notes_updated: 0,
                    notes_removed: 0,
                    conflicts_created: 0,
                },
            );
        }

        fn device_paired(&self, device: &LanDevice) {
            let _ = self.0.emit("lan:device-paired", device.name.clone());
        }
    }

    /// Starts or stops the server so that it matches the setting.
    pub async fn apply_server_setting(app: &AppHandle) {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let (enabled, port) = match state.manager.lock() {
            Ok(mgr) => (mgr.registry.lan.server_enabled, mgr.registry.lan.server_port),
            Err(_) => return,
        };
        let mut running = state.lan.server.lock().await;
        let set_error = |error: Option<String>| {
            if let Ok(mut slot) = state.lan.server_error.lock() {
                *slot = error;
            }
        };
        if !enabled {
            *running = None;
            state.lan.pairing.cancel();
            set_error(None);
            return;
        }
        if running.is_some() {
            return;
        }
        let started = match crate::lan::server_identity() {
            Ok(identity) => {
                server::start(
                    Arc::new(AppHost(app.clone())),
                    Arc::clone(&state.lan.pairing),
                    &identity,
                    port,
                )
                .await
            }
            Err(e) => Err(e),
        };
        match started {
            Ok(server) => {
                if server.port != port {
                    if let Ok(mut mgr) = state.manager.lock() {
                        mgr.registry.lan.server_port = server.port;
                        let _ = mgr.save_registry();
                    }
                }
                *running = Some(server);
                set_error(None);
            }
            Err(e) => set_error(Some(e)),
        }
    }
}

/// Called when the app starts: the server comes back if it was on.
pub fn start_server_if_enabled(#[allow(unused_variables)] app: &AppHandle) {
    #[cfg(desktop)]
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            serving::apply_server_setting(&app).await;
        });
    }
}

fn only_on_computers() -> String {
    tr(
        "Só um computador pode receber outros aparelhos. Neste aparelho, pareie com o computador.",
        "Only a computer can receive other devices. On this device, pair with the computer.",
    )
    .into()
}

async fn status(state: &AppState) -> Result<LanStatus, String> {
    #[cfg(desktop)]
    let (server_running, server_error) = (
        state.lan.server.lock().await.is_some(),
        state.lan.server_error.lock().map_err(err_str)?.clone(),
    );
    #[cfg(not(desktop))]
    let (server_running, server_error) = (false, None);

    let mgr = state.manager.lock().map_err(err_str)?;
    let lan = &mgr.registry.lan;
    Ok(LanStatus {
        can_serve: cfg!(desktop),
        server_enabled: lan.server_enabled,
        server_running,
        server_error,
        device_name: keyslots::device_name(),
        addresses: if server_running {
            super::local_addresses()
        } else {
            Vec::new()
        },
        port: lan.server_port,
        devices: lan
            .devices
            .iter()
            .map(|d| LanDeviceInfo {
                id: d.id.clone(),
                name: d.name.clone(),
                paired_at: d.paired_at.clone(),
            })
            .collect(),
        peers: lan.peers.iter().map(peer_info).collect(),
    })
}

#[tauri::command]
pub async fn lan_get_status(state: State<'_, AppState>) -> Result<LanStatus, String> {
    status(&state).await
}

#[tauri::command]
pub async fn lan_set_server_enabled(
    #[allow(unused_variables)] app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<LanStatus, String> {
    if enabled && !cfg!(desktop) {
        return Err(only_on_computers());
    }
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.lan.server_enabled = enabled;
        mgr.save_registry().map_err(err_str)?;
    }
    #[cfg(desktop)]
    serving::apply_server_setting(&app).await;
    status(&state).await
}

/// Starts offering a pairing code. The one offered before stops working.
#[tauri::command]
pub async fn lan_start_pairing(
    #[allow(unused_variables)] state: State<'_, AppState>,
) -> Result<LanPairingOffer, String> {
    #[cfg(desktop)]
    {
        let port = match state.lan.server.lock().await.as_ref() {
            Some(server) => server.port,
            None => {
                let error = state.lan.server_error.lock().map_err(err_str)?.clone();
                return Err(error.unwrap_or_else(|| {
                    tr(
                        "Ligue antes a sincronização pela rede local neste computador.",
                        "First turn on local network sync on this computer.",
                    )
                    .into()
                }));
            }
        };
        let addresses = super::local_addresses();
        if addresses.is_empty() {
            return Err(tr(
                "Este computador não está em nenhuma rede. Conecte-o ao Wi-Fi ou ao cabo e tente de novo.",
                "This computer is not on any network. Connect it to Wi-Fi or cable and try again.",
            )
            .into());
        }
        let identity = super::server_identity()?;
        let name = keyslots::device_name();
        let host = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
            .then(|| format!("{}.local", name.to_lowercase()));
        let code = PairingCode::new(
            name,
            addresses,
            host,
            port,
            super::fingerprint(&identity.cert_der),
            state.lan.pairing.offer(),
        )
        .to_link();
        Ok(LanPairingOffer {
            qr: super::qr_rows(&code)?,
            code,
            expires_in_seconds: super::server::PAIRING_TTL.as_secs(),
        })
    }
    #[cfg(not(desktop))]
    {
        Err(only_on_computers())
    }
}

#[tauri::command]
pub fn lan_cancel_pairing(#[allow(unused_variables)] state: State<AppState>) {
    #[cfg(desktop)]
    state.lan.pairing.cancel();
}

/// Stops accepting a device. Its token stops working at once.
#[tauri::command]
pub async fn lan_remove_device(
    state: State<'_, AppState>,
    device_id: String,
) -> Result<LanStatus, String> {
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.lan.devices.retain(|d| d.id != device_id);
        mgr.save_registry().map_err(err_str)?;
    }
    status(&state).await
}

// ---------------------------------------------------------------------------
// This device as a client of a paired computer
// ---------------------------------------------------------------------------

/// What a pairing code says about the computer it is from (its name and where it will be looked
/// for), to ask the user before pairing.
#[tauri::command]
pub fn lan_read_pairing_code(code: String) -> Result<super::PairingPreview, String> {
    Ok(PairingCode::parse(&code)?.preview())
}

/// Pairs this device with the computer that showed `code`, then links to it every vault that
/// is already on both.
#[tauri::command]
pub async fn lan_pair(
    state: State<'_, AppState>,
    code: String,
) -> Result<LanPairResult, String> {
    let code = PairingCode::parse(&code)?;
    if super::own_fingerprint().as_deref() == Some(code.f.as_str()) {
        return Err(tr(
            "Este código é deste mesmo computador. Abra-o no outro aparelho.",
            "This code is from this very computer. Open it on the other device.",
        )
        .into());
    }
    let device_id = state.manager.lock().map_err(err_str)?.device_id();
    let (peer, token) = client::pair(&code, &device_id, &keyslots::device_name())
        .await
        .map_err(|e| match e {
            LanError::Unreachable if is_pt() => format!(
                "O computador \"{}\" não foi encontrado nesta rede. Confira se este aparelho está no mesmo Wi-Fi e se o Firewall do Windows permite o A Note em redes privadas.",
                code.n
            ),
            LanError::Unreachable => format!(
                "The computer \"{}\" was not found on this network. Check that this device is on the same Wi-Fi and that Windows Firewall allows A Note on private networks.",
                code.n
            ),
            LanError::Failed(msg) => msg,
        })?;
    super::store_peer_token(&peer.id, &token)?;
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        mgr.registry.lan.peers.retain(|p| p.id != peer.id);
        mgr.registry.lan.peers.push(peer.clone());
        mgr.save_registry().map_err(err_str)?;
    }

    // Listing the computer's vaults can fail without undoing the pairing
    let remote = match client::reach(&peer, &token).await {
        Ok(reached) => reached.list_vaults().await.unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let mut linked_vaults = Vec::new();
    let mut here = 0usize;
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let local: Vec<(String, String, bool)> = mgr
            .registry
            .vaults
            .iter()
            .filter_map(|v| {
                let id = mgr.envelope_vault_id(&v.id).ok()?;
                Some((v.id.clone(), id, v.lan_sync.is_some()))
            })
            .collect();
        for vault in &remote {
            let Some((local_id, _, linked)) = local.iter().find(|(_, id, _)| *id == vault.id)
            else {
                continue;
            };
            here += 1;
            if *linked {
                continue;
            }
            let mut cfg = LanSyncConfig::new(peer.id.clone(), peer.name.clone());
            cfg.has_unsent_changes = true;
            if let Ok(summary) = mgr.set_lan_sync(local_id, Some(cfg)) {
                if summary.unlocked {
                    state.background.request_sync_now(local_id);
                }
                linked_vaults.push(summary.name);
            }
        }
    }
    Ok(LanPairResult {
        peer: peer_info(&peer),
        linked_vaults,
        other_vaults: remote.len() - here,
    })
}

/// Forgets a computer: its vaults here stop syncing with it (and stay where they are).
#[tauri::command]
pub async fn lan_remove_peer(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<LanStatus, String> {
    {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        for vault in mgr.registry.vaults.iter_mut() {
            if vault.lan_sync.as_ref().is_some_and(|l| l.peer_id == peer_id) {
                vault.lan_sync = None;
            }
        }
        mgr.registry.lan.peers.retain(|p| p.id != peer_id);
        mgr.save_registry().map_err(err_str)?;
    }
    super::forget_peer_token(&peer_id);
    status(&state).await
}

/// The vaults kept on a paired computer, and which of them are on this device too.
#[tauri::command]
pub async fn lan_list_peer_vaults(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<Vec<LanRemoteVaultInfo>, String> {
    let remote = reach_peer(&state, &peer_id).await?.list_vaults().await?;
    let mgr = state.manager.lock().map_err(err_str)?;
    let local: Vec<(String, String, bool)> = mgr
        .registry
        .vaults
        .iter()
        .filter_map(|v| {
            let id = mgr.envelope_vault_id(&v.id).ok()?;
            let linked = v.lan_sync.as_ref().is_some_and(|l| l.peer_id == peer_id);
            Some((v.id.clone(), id, linked))
        })
        .collect();
    Ok(remote
        .into_iter()
        .map(|vault| {
            let same = local.iter().find(|(_, id, _)| *id == vault.id);
            LanRemoteVaultInfo {
                local_vault_id: same.map(|(local_id, _, _)| local_id.clone()),
                linked: same.is_some_and(|(_, _, linked)| *linked),
                id: vault.id,
                name: vault.name,
                encrypted: vault.encrypted,
            }
        })
        .collect())
}

/// Makes a vault sync with a paired computer that already holds the same vault.
#[tauri::command]
pub async fn lan_link_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    peer_id: String,
) -> Result<VaultSummary, String> {
    let _guard = background::hold_cloud_sync(&app, &vault_id)?;
    let remote_vault_id = state
        .manager
        .lock()
        .map_err(err_str)?
        .envelope_vault_id(&vault_id)
        .map_err(err_str)?;
    let reached = reach_peer(&state, &peer_id).await?;
    let peer_name = find_peer(&state, &peer_id)?.0.name;
    if reached.vault(&remote_vault_id).await?.is_none() {
        return Err(if is_pt() {
            format!("Este cofre ainda não está no computador \"{peer_name}\". Leve-o para lá primeiro (por um backup .sbackup ou pela nuvem) e tente de novo.")
        } else {
            format!("This vault is not on the computer \"{peer_name}\" yet. Take it there first (with a .sbackup backup or through the cloud) and try again.")
        });
    }
    let mut mgr = state.manager.lock().map_err(err_str)?;
    let mut cfg = LanSyncConfig::new(peer_id, peer_name);
    cfg.has_unsent_changes = true;
    let summary = mgr.set_lan_sync(&vault_id, Some(cfg)).map_err(err_str)?;
    if summary.unlocked {
        state.background.request_sync_now(&vault_id);
    }
    Ok(summary)
}

#[tauri::command]
pub fn lan_unlink_vault(state: State<AppState>, vault_id: String) -> Result<VaultSummary, String> {
    let mut mgr = state.manager.lock().map_err(err_str)?;
    let has_cloud = mgr
        .get_vault_entry(&vault_id)
        .is_some_and(|v| v.cloud_sync.is_some());
    if !has_cloud {
        state.background.clear_vault_timers(&vault_id);
    }
    mgr.set_lan_sync(&vault_id, None).map_err(err_str)
}

/// Brings to this device a vault that is only on the paired computer, and keeps the two in sync.
#[tauri::command]
pub async fn lan_import_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    peer_id: String,
    remote_vault_id: String,
    name: String,
) -> Result<VaultSummary, String> {
    let (known_vaults, used_paths) = {
        let mgr = state.manager.lock().map_err(err_str)?;
        let vaults = &mgr.registry.vaults;
        (
            vaults
                .iter()
                .map(|v| (v.id.clone(), v.name.clone()))
                .collect::<Vec<_>>(),
            vaults.iter().map(|v| v.path.clone()).collect::<Vec<_>>(),
        )
    };
    let display_name = Some(name.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| tr("Cofre do computador", "Vault from the computer").to_string());
    let target_dir: PathBuf = import_target_dir(&display_name, &used_paths, crate::i18n::tr("Rede local", "Local network"));

    let reached = reach_peer(&state, &peer_id).await?;
    let peer_name = find_peer(&state, &peer_id)?.0.name;
    let files = reached.files(&remote_vault_id);
    let imported =
        cloud::download_cloud_vault_to_dir(&files, &remote_vault_id, &target_dir, |id| {
            cloud::already_on_this_device(id, &known_vaults)
        })
        .await?;

    let summary = {
        let mut mgr = state.manager.lock().map_err(err_str)?;
        let registered = mgr
            .register_imported_vault(display_name, target_dir.to_string_lossy().to_string())
            .map_err(err_str)?;
        if registered.lan_sync.is_some() || registered.id != imported.vault_id {
            return Err(cloud::already_on_this_device(
                &registered.id,
                &[(registered.id.clone(), registered.name.clone())],
            )
            .unwrap_or_default());
        }
        let mut cfg = LanSyncConfig::new(peer_id, peer_name);
        cfg.last_synced_at = Some(Utc::now().to_rfc3339());
        cfg.last_sync_status = Some(if is_pt() {
            format!("Trazido do computador ({} anexos baixados)", imported.blobs_downloaded)
        } else {
            format!("Brought from the computer ({} attachments downloaded)", imported.blobs_downloaded)
        });
        mgr.set_lan_sync(&registered.id, Some(cfg)).map_err(err_str)?
    };

    if summary.unlocked {
        start_vault_services(&app, &state, &summary.id);
        sticky::restore_stickies_for_vault_async(app, summary.id.clone(), true);
    }
    Ok(summary)
}

/// A pairing link that opened the app (Android: the camera, or any app that follows links).
/// Returned once.
#[tauri::command]
pub fn lan_take_pending_pair_link() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JString;
        let link = crate::android_biometric::with_app_class(
            "com.ricardo.anote.MainActivity",
            |env, cls| {
                let obj = env
                    .call_static_method(cls, "takePendingPairLink", "()Ljava/lang/String;", &[])
                    .and_then(|v| v.l())
                    .map_err(|e| e.to_string())?;
                if obj.is_null() {
                    return Ok(None);
                }
                let text: String = env
                    .get_string(&JString::from(obj))
                    .map_err(|e| e.to_string())?
                    .into();
                Ok(Some(text))
            },
        );
        link.ok().flatten().filter(|l| l.starts_with(super::PAIR_LINK_PREFIX))
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// Reads the computer's pairing QR code with the camera (Android). Waits while the user aims.
#[tauri::command]
pub async fn lan_scan_qr_code() -> Result<super::qr::QrScan, String> {
    tokio::task::spawn_blocking(super::qr::scan)
        .await
        .map_err(err_str)?
}

/// Opens the app's page in the system settings, to give the camera permission back.
#[tauri::command]
pub fn lan_open_app_settings() -> Result<(), String> {
    super::qr::open_app_settings()
}
