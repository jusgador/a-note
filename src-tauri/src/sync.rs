//! The rules of a sync, independent of the app window and of where the other copy is kept (a
//! cloud provider, or a paired computer on the local network).
//!
//! A sync is two phases, each of which talks to the network without holding the vault lock:
//! `merge_phase` (download the cloud copy and merge it) and `transfer_phase` (send the merged
//! vault, then exchange attachments). The caller reports to the user in between.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::cloud::{self, RemoteFiles};
use crate::models::SyncMergeReport;
use crate::vault::{BlobSyncPolicy, SyncLink, VaultManager};

/// Result of `merge_phase`, and what `transfer_phase` needs to finish the sync.
pub struct MergePhase {
    pub report: SyncMergeReport,
    pub should_upload: bool,
    replace_remote: bool,
    encrypted: bool,
    remote_file_id: Option<String>,
    local_dir: PathBuf,
}

pub struct TransferOutcome {
    pub blobs_uploaded: usize,
    pub blobs_downloaded: usize,
}

fn locked_during_sync() -> String {
    crate::i18n::tr(
        "Cofre foi trancado durante a sincronização.",
        "The vault was locked during the sync.",
    )
    .to_string()
}

/// Downloads the cloud `vault.snote` (if any) and merges it, note by note, into the unlocked
/// vault. Nothing is sent yet.
pub async fn merge_phase(
    manager: &Mutex<VaultManager>,
    vault_id: &str,
    folder_id: &str,
    files: &impl RemoteFiles,
    source: &str,
    link: SyncLink,
) -> Result<MergePhase, String> {
    let remote = cloud::fetch_remote_vault(files, folder_id).await?;
    // A folder in the trash looks empty: sending the vault there would look like a backup
    if remote.is_none() && files.folder_name(folder_id).await?.is_none() {
        return Err(files.folder_not_found());
    }

    let mut mgr = manager.lock().map_err(|e| e.to_string())?;
    if !mgr.unlocked.contains_key(vault_id) {
        return Err(locked_during_sync());
    }
    let (remote_file_id, report, should_upload, replace_remote) = match remote {
        Some((id, bytes)) => {
            let accept_open = mgr.accepts_open_remote(vault_id, link);
            let outcome = mgr
                .merge_remote_envelope_bytes(vault_id, &bytes, source, accept_open)
                .map_err(|e| e.to_string())?;
            (
                Some(id),
                outcome.report,
                outcome.should_upload,
                outcome.replace_remote,
            )
        }
        // The cloud has no vault.snote yet: send ours
        None => (None, SyncMergeReport::default(), true, false),
    };
    let encrypted = mgr
        .blob_sync_policy(vault_id)
        .map_err(|e| e.to_string())?
        .encrypted;
    let local_dir = mgr.get_vault_dir(vault_id).map_err(|e| e.to_string())?;

    Ok(MergePhase {
        report,
        should_upload,
        replace_remote,
        encrypted,
        remote_file_id,
        local_dir,
    })
}

/// Sends the merged `vault.snote` (when it holds something the cloud lacks) and then exchanges
/// attachments in both directions.
pub async fn transfer_phase(
    manager: &Mutex<VaultManager>,
    vault_id: &str,
    folder_id: &str,
    files: &impl RemoteFiles,
    merged: &MergePhase,
    link: SyncLink,
) -> Result<TransferOutcome, String> {
    let final_file_id = if merged.should_upload {
        Some(
            cloud::upload_vault_file(
                files,
                folder_id,
                &merged.local_dir,
                merged.remote_file_id.as_deref(),
                merged.replace_remote,
                merged.encrypted,
            )
            .await?,
        )
    } else {
        merged.remote_file_id.clone()
    };

    // From this point the cloud holds an encrypted vault.snote (ours, or one we could decrypt).
    // Stop accepting unencrypted copies right now, not after the attachments: a failure there
    // would otherwise leave the vault open to forged copies for as long as it lasted.
    let policy: BlobSyncPolicy = {
        let mut mgr = manager.lock().map_err(|e| e.to_string())?;
        if merged.encrypted {
            mgr.clear_accept_open_remote(vault_id, link)
                .map_err(|e| e.to_string())?;
        }
        if link == SyncLink::Cloud {
            let _ = mgr.update_cloud_sync(vault_id, folder_id, |c| {
                c.remote_vault_file_id = final_file_id.clone();
            });
        }
        // The network steps above took time. Decide about attachments with what the vault is
        // now: rules taken while it was still open would store attachments unencrypted.
        let fresh = mgr
            .blob_sync_policy(vault_id)
            .map_err(|_| locked_during_sync())?;
        if fresh.encrypted != merged.encrypted {
            return Err(crate::i18n::tr(
                "A criptografia do cofre mudou durante a sincronização. Sincronize de novo.",
                "The vault's encryption changed during the sync. Sync again.",
            )
            .into());
        }
        fresh
    };

    let (blobs_uploaded, blobs_downloaded) =
        cloud::sync_blobs(files, folder_id, &merged.local_dir, &policy).await?;
    Ok(TransferOutcome {
        blobs_uploaded,
        blobs_downloaded,
    })
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
