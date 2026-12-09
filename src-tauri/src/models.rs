use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Written by this version. Changed from V1 on purpose: the first release ignores fields it
/// does not know (deletions, revocations, edit vectors) and drops them when it saves, so it
/// must refuse these files instead of opening them.
pub const VAULT_MAGIC: &str = "ANOTE_VAULT_V2";
/// Still read; upgraded to `VAULT_MAGIC` the first time the vault is saved.
pub const VAULT_MAGIC_V1: &str = "ANOTE_VAULT_V1";
/// 3: key slots record their Argon2id cost (`KeySlot::kdf`). Versions that read only 2 would
/// derive with the old cost, fail, and drop the field when saving, so they must refuse the file.
pub const VAULT_SCHEMA_VERSION: u32 = 3;
/// 4: the vault was replaced by a new one with a new key (`VaultPayload::retired`). Written only
/// for such vaults, so that versions that do not know the mark refuse the file instead of
/// dropping the mark and going on writing notes under the old key.
pub const VAULT_SCHEMA_RETIRED: u32 = 4;
/// Highest schema this version reads.
pub const VAULT_SCHEMA_MAX: u32 = VAULT_SCHEMA_RETIRED;

/// Whether this version of the app may read and write a given `vault.snote`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultFormat {
    Supported,
    /// Written by a newer version: saving over it would lose whatever that version added.
    TooNew,
    NotAVault,
}

pub fn vault_format(magic: &str, version: u32) -> VaultFormat {
    if magic != VAULT_MAGIC && magic != VAULT_MAGIC_V1 {
        VaultFormat::NotAVault
    } else if version > VAULT_SCHEMA_MAX {
        VaultFormat::TooNew
    } else {
        VaultFormat::Supported
    }
}

/// Reads only the format fields, so it also works on files this version cannot fully parse.
pub fn peek_vault_format(bytes: &[u8]) -> VaultFormat {
    #[derive(Deserialize)]
    struct Header {
        #[serde(default)]
        magic: String,
        #[serde(default)]
        version: u32,
    }
    match serde_json::from_slice::<Header>(bytes) {
        Ok(h) => vault_format(&h.magic, h.version),
        Err(_) => VaultFormat::NotAVault,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentMeta {
    pub id: String,
    pub hash: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
    pub is_image: bool,
    pub created_at: String,
}

/// Key of the entry that stands for edits made before `Note::edits` existed.
pub const LEGACY_EDITS_KEY: &str = "_";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub title: String,
    pub content_html: String,
    pub plain_text: String,
    pub color: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub archived: bool,
    pub deleted_at: Option<String>,
    pub attachments: Vec<AttachmentMeta>,
    pub created_at: String,
    pub updated_at: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<i64>,
    /// How many times each device saved this note (a version vector). It tells an edit made on
    /// top of the other copy from one made in parallel, which `revision` alone cannot.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edits: BTreeMap<String, u64>,
    /// When `pinned` / `sort_order` last changed. They sync on their own, so dragging cards
    /// around never competes with an edit of the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_at: Option<String>,
}

/// Records a permanently deleted note so that merging an older copy of the vault
/// (cloud, synced folder, other device) cannot bring it back.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoteTombstone {
    pub id: String,
    pub deleted_at: String,
    /// Attachments that belonged to the note; removed once no live note references them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blob_hashes: Vec<String>,
}

/// Records a revoked unlock method (old password, removed keyfile / YubiKey...) so that
/// merging an older copy of the vault cannot restore it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RevokedKeySlot {
    pub id: String,
    pub revoked_at: String,
}

/// What the holder of the vault key last saw of one key slot. The slots themselves sit in the
/// envelope, outside the encryption, so anyone able to write the file can add, change or
/// replace them; this list, inside the encrypted payload, says which ones are genuine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeySlotSeal {
    pub id: String,
    /// SHA-256 of the slot as serialized by `vault::slot_digest`.
    pub digest: String,
    /// When this content of the slot was sealed. Between two genuine versions of the same
    /// slot (wrapped again at a higher cost, renamed), the later one is kept.
    pub sealed_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPayload {
    pub version: u32,
    pub vault_id: String,
    pub updated_at: String,
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_notes: Vec<NoteTombstone>,
    /// Kept inside the encrypted payload (not in the envelope) so it is authenticated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_key_slots: Vec<RevokedKeySlot>,
    /// One entry per key slot of an encrypted vault, sorted by id. Empty in vaults last saved
    /// before it existed: their slots are taken as found and sealed on the next save.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_slot_seals: Vec<KeySlotSeal>,
    /// Attachments taken out of notes that still exist. Like the attachments of deleted notes,
    /// their files are removed here, on the other devices and in the cloud once no note uses
    /// them. Ignored by versions before it existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_attachments: Vec<RemovedAttachment>,
    /// Set when the vault was replaced by a new one with a new key (`replace_vault_key`). It is
    /// kept only to be checked and deleted: no device adds or changes anything in it any more.
    /// Inside the encrypted payload, so only a holder of the vault key can set it, and a merge
    /// never clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired: Option<RetiredVault>,
}

impl VaultPayload {
    /// The schema this payload is written as: see `VAULT_SCHEMA_RETIRED`.
    pub fn schema_version(&self) -> u32 {
        if self.retired.is_some() {
            VAULT_SCHEMA_RETIRED
        } else {
            VAULT_SCHEMA_VERSION
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RetiredVault {
    pub retired_at: String,
    /// Id of the vault that took its place (the one written in that vault's own file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemovedAttachment {
    pub hash: String,
    pub removed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeySlotKind {
    Password,
    RecoveryKey,
    Keyfile,
    WindowsHello,
    Fido2Hmac,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySlot {
    pub id: String,
    pub kind: KeySlotKind,
    pub label: String,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub wrapped_dek_b64: String,
    pub created_at: String,
    /// When true on a `Keyfile` slot, unlocking requires BOTH the keyfile and the master password.
    #[serde(default)]
    pub requires_password: bool,
    /// FIDO2 / YubiKey credential ID (base64) for `Fido2Hmac` slots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id_b64: Option<String>,
    /// FIDO2 / YubiKey 32-byte hmac-secret salt (base64) for `Fido2Hmac` slots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hmac_salt_b64: Option<String>,
    /// Machine or device identifier (e.g., PC name for `WindowsHello`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// Whether a `Fido2Hmac` slot is used with the key's PIN (user verification). The key
    /// gives a different secret with and without it, so every unlock has to ask the same way
    /// the enrollment did. Absent on slots enrolled before the choice existed, which leave it
    /// to the key ("preferred").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fido2_requires_pin: Option<bool>,
    /// Argon2id cost that wraps this slot. Absent on slots written before schema 3, which all
    /// used `crypto::KDF_LEGACY`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySlotInfo {
    pub id: String,
    pub kind: KeySlotKind,
    pub label: String,
    pub created_at: String,
    pub requires_password: bool,
    pub device_name: Option<String>,
    pub fido2_requires_pin: Option<bool>,
}

impl From<&KeySlot> for KeySlotInfo {
    fn from(s: &KeySlot) -> Self {
        Self {
            id: s.id.clone(),
            kind: s.kind.clone(),
            label: s.label.clone(),
            created_at: s.created_at.clone(),
            requires_password: s.requires_password,
            device_name: s.device_name.clone(),
            fido2_requires_pin: s.fido2_requires_pin,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum CloudProvider {
    GoogleDrive,
    OneDrive,
}

fn default_sync_interval_seconds() -> u32 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncConfig {
    pub provider: CloudProvider,
    pub remote_folder_id: String,
    pub remote_folder_name: String,
    #[serde(default = "default_true")]
    pub auto_sync: bool,
    /// Periodic sync interval in seconds (0 = manual only, minimum 10s when > 0).
    #[serde(default = "default_sync_interval_seconds")]
    pub sync_interval_seconds: u32,
    /// When true, triggers a debounced background sync shortly after saving/deleting a note.
    #[serde(default = "default_true")]
    pub sync_on_save: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_status: Option<String>,
    /// Whether `last_sync_status` describes a sync that did not work. `last_synced_at` keeps the
    /// time of the last one that did.
    #[serde(default)]
    pub last_sync_failed: bool,
    /// Whether this device has changes that no sync has sent yet. Kept on disk so that, after the
    /// app was closed with changes still here, they are sent as soon as the vault is unlocked.
    #[serde(default)]
    pub has_unsent_changes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_vault_file_id: Option<String>,
}

impl CloudSyncConfig {
    /// A link that has not synced yet, with the default options.
    pub fn new(provider: CloudProvider, folder_id: String, folder_name: String) -> Self {
        Self {
            provider,
            remote_folder_id: folder_id,
            remote_folder_name: folder_name,
            auto_sync: true,
            sync_interval_seconds: default_sync_interval_seconds(),
            sync_on_save: true,
            last_synced_at: None,
            last_sync_status: None,
            last_sync_failed: false,
            has_unsent_changes: false,
            remote_vault_file_id: None,
        }
    }

    pub fn is_same_folder(&self, provider: &CloudProvider, folder_id: &str) -> bool {
        self.provider == *provider && self.remote_folder_id == folder_id
    }
}

/// Link of a vault to a paired computer on the local network (`lan.rs`). It works on its own or
/// next to a cloud link: each one syncs and keeps its state separately.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncConfig {
    /// `LanPeer::id` of the computer.
    pub peer_id: String,
    pub peer_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_status: Option<String>,
    /// Whether `last_sync_status` describes a sync that did not work. Not finding the computer
    /// on the current network is not a failure: the device is just somewhere else.
    #[serde(default)]
    pub last_sync_failed: bool,
    /// Whether this device has changes that the computer has not received yet.
    #[serde(default)]
    pub has_unsent_changes: bool,
    /// Same as `VaultRegistryEntry::accept_open_remote`, for the copy on the computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accept_open_remote: bool,
}

impl LanSyncConfig {
    pub fn new(peer_id: String, peer_name: String) -> Self {
        Self {
            peer_id,
            peer_name,
            last_synced_at: None,
            last_sync_status: None,
            last_sync_failed: false,
            has_unsent_changes: false,
            accept_open_remote: false,
        }
    }
}

/// A device allowed to sync with this computer over the local network.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanDevice {
    pub id: String,
    pub name: String,
    /// SHA-256 of the device's access token. The token itself is only on the device.
    pub token_sha256: String,
    pub paired_at: String,
}

/// A computer this device was paired with.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPeer {
    /// Fingerprint of the computer's certificate.
    pub id: String,
    pub name: String,
    /// Addresses it had when last seen, the one that worked last first.
    pub addresses: Vec<String>,
    /// Its name on the network (`name.local`), tried when no address answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub port: u16,
    /// The only certificate accepted from this computer.
    pub cert_der_b64: String,
    pub paired_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LanSettings {
    /// This computer answers paired devices on the local network.
    #[serde(default)]
    pub server_enabled: bool,
    /// Chosen the first time the server starts and kept, because paired devices store it.
    #[serde(default)]
    pub server_port: u16,
    #[serde(default)]
    pub devices: Vec<LanDevice>,
    #[serde(default)]
    pub peers: Vec<LanPeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OAuthClientSettings {
    #[serde(default)]
    pub google_client_id: String,
    #[serde(default)]
    pub google_client_secret: String,
    #[serde(default)]
    pub onedrive_client_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccountStatus {
    pub provider: CloudProvider,
    pub connected: bool,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
    pub has_client_id: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloudFolderInfo {
    /// Where the folder is: an id only means something inside its own provider.
    pub provider: CloudProvider,
    pub id: String,
    pub name: String,
    pub has_vault_file: bool,
    /// Id of the vault kept in the folder, read from its `vault.snote`. `None` when the folder
    /// has no vault or its file could not be read: the folder is then told apart by its id alone.
    #[serde(default)]
    pub vault_id: Option<String>,
}

/// A vault of this device whose cloud folder this account cannot reach (another account, or a
/// new Client ID, which only sees the folders it made). `folder` is the folder of the account
/// that already holds this same vault, put there by another device; `None` when there is none.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VaultToReattach {
    pub vault_id: String,
    pub vault_name: String,
    pub folder: Option<CloudFolderInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncReport {
    pub vault_id: String,
    /// `None` when the vault synced only with a computer on the local network.
    pub provider: Option<CloudProvider>,
    pub merged_notes_added: usize,
    pub merged_notes_updated: usize,
    pub conflicts_created: usize,
    pub blobs_uploaded: usize,
    pub blobs_downloaded: usize,
    pub uploaded_vault: bool,
    pub synced_at: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMergeReport {
    pub vault_id: String,
    pub source: String,
    pub notes_added: usize,
    pub notes_updated: usize,
    pub conflicts_created: usize,
    #[serde(default)]
    pub removed_note_ids: Vec<String>,
    /// This merge is how this device learned that the vault was replaced by a new one.
    #[serde(default)]
    pub became_retired: bool,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub magic: String,
    pub version: u32,
    pub vault_id: String,
    pub vault_name: String,
    pub encrypted: bool,
    pub created_at: String,
    pub vault_sha256: String,
    pub blob_hashes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupExportReport {
    pub backup_path: String,
    pub vault_name: String,
    pub encrypted: bool,
    pub blob_count: usize,
    pub total_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupImportReport {
    pub summary: VaultSummary,
    pub blob_count: usize,
    pub restored_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthCapabilities {
    pub windows_hello_available: bool,
    pub fido2_available: bool,
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultFileEnvelope {
    pub magic: String,
    pub version: u32,
    pub vault_id: String,
    pub encrypted: bool,
    pub key_slots: Vec<KeySlot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce_b64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ciphertext_b64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plaintext_payload: Option<VaultPayload>,
}

impl VaultFileEnvelope {
    pub fn format(&self) -> VaultFormat {
        vault_format(&self.magic, self.version)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultRegistryEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub encrypted: bool,
    pub created_at: String,
    pub last_opened_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_sync: Option<CloudSyncConfig>,
    /// Set when encryption was just enabled on a cloud-linked vault: the cloud still holds the
    /// unencrypted copy, which may be merged (and replaced) until the next successful sync.
    /// At any other moment an unencrypted copy of an encrypted vault is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accept_open_remote: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_sync: Option<LanSyncConfig>,
    /// What this device last saw of `VaultPayload::retired`, so that the list can say the vault
    /// was replaced while it is locked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
}

impl VaultRegistryEntry {
    /// A vault that has just entered the list: opened now, linked to nothing.
    pub fn new(id: String, name: String, path: String, encrypted: bool) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id,
            name,
            path,
            encrypted,
            created_at: now.clone(),
            last_opened_at: now,
            cloud_sync: None,
            accept_open_remote: false,
            lan_sync: None,
            retired: false,
            replaced_by: None,
        }
    }

    pub fn has_sync_link(&self) -> bool {
        self.cloud_sync.is_some() || self.lan_sync.is_some()
    }

    /// Whether a sync starts shortly after each change. The choice is made in the cloud options;
    /// a vault that only syncs with a computer always does.
    pub fn syncs_on_save(&self) -> bool {
        match &self.cloud_sync {
            Some(cfg) => cfg.sync_on_save,
            None => self.lan_sync.is_some(),
        }
    }

    /// Seconds between periodic syncs, or 0 for none.
    pub fn periodic_sync_seconds(&self) -> u32 {
        match &self.cloud_sync {
            Some(cfg) if cfg.auto_sync => cfg.sync_interval_seconds,
            Some(_) => 0,
            None if self.lan_sync.is_some() => default_sync_interval_seconds(),
            None => 0,
        }
    }

    /// Whether the vault syncs without being asked: on a timer or after each save.
    pub fn syncs_automatically(&self) -> bool {
        self.has_sync_link() && (self.periodic_sync_seconds() > 0 || self.syncs_on_save())
    }

    pub fn has_unsent_changes(&self) -> bool {
        self.cloud_sync.as_ref().is_some_and(|c| c.has_unsent_changes)
            || self.lan_sync.as_ref().is_some_and(|c| c.has_unsent_changes)
    }

    pub fn last_sync_failed(&self) -> bool {
        self.cloud_sync.as_ref().is_some_and(|c| c.last_sync_failed)
            || self.lan_sync.as_ref().is_some_and(|c| c.last_sync_failed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSummary {
    pub id: String,
    pub name: String,
    pub path: String,
    pub encrypted: bool,
    pub unlocked: bool,
    pub exists_on_disk: bool,
    pub note_count: Option<usize>,
    pub key_slot_kinds: Vec<KeySlotKind>,
    #[serde(default)]
    pub key_slots: Vec<KeySlotInfo>,
    #[serde(default)]
    pub has_local_biometric_slot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_sync: Option<CloudSyncConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_sync: Option<LanSyncConfig>,
    /// Unencrypted copies of this vault the app refused, left in its folder (see
    /// `vault::refused_copies_in`). The user is told: their edits did not reach the vault.
    #[serde(default)]
    pub refused_copies: Vec<String>,
    /// The vault was replaced by a new one with a new key and no longer takes changes.
    #[serde(default)]
    pub retired: bool,
    /// Id of the vault that replaced it, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    /// Set, until the vault is locked, when unlocking found the file in the vault folder
    /// without what this device had last saved, and brought it back from the device's own copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from_own_copy: Option<RestoredFromOwnCopy>,
}

/// What the device's own copy of the vault file gave back on unlock: the file in the vault
/// folder was older than the last one this device saved (rolled back, or replaced by the copy
/// of a device that had not received it).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoredFromOwnCopy {
    /// Notes that came back or went back to their later version.
    pub notes: usize,
    pub at: String,
}

/// What bringing in the notes of an unencrypted copy the app refused would do, or did
/// (`VaultManager::preview_refused_copy`, `import_refused_copy`). Nothing in the vault is
/// ever replaced or deleted by it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefusedCopyNotes {
    pub file_name: String,
    /// Titles of the notes the vault does not have: they come in as they are.
    pub new_notes: Vec<String>,
    /// Titles of the notes that differ from the vault's, or that were deleted from it: they
    /// come in as "(Conflict)" copies, next to what the vault has.
    pub changed_notes: Vec<String>,
    /// Notes the vault already has, as they are in the copy or in a later version.
    pub already_there: usize,
    /// Attachments of the notes coming in whose file is not in the vault folder, or is not
    /// what its name says: the notes come in without them.
    pub attachments_left_out: usize,
    /// After bringing the notes in: whether the copy, which holds them unencrypted, is gone.
    #[serde(default)]
    pub copy_deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateVaultResponse {
    pub summary: VaultSummary,
    pub recovery_key: Option<String>,
}

/// An attachment that could not be taken to the new vault: its file is missing here, does not
/// decrypt, or is not the content its name says.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrokenAttachment {
    pub note_title: String,
    pub filename: String,
}

/// Result of `replace_vault_key`. When attachments could not be copied and the caller did not
/// allow leaving them behind, nothing was created: `summary` is `None` and `broken_attachments`
/// says which ones.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceVaultKeyResponse {
    /// The new vault, already open.
    pub summary: Option<VaultSummary>,
    /// Its Recovery Key, to be shown once.
    pub recovery_key: Option<String>,
    /// Name the replaced vault now has in the list.
    pub old_vault_name: Option<String>,
    pub attachments_copied: usize,
    pub broken_attachments: Vec<BrokenAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveVaultReport {
    pub vault_id: String,
    pub vault_name: String,
    pub local_files_deleted: usize,
    pub local_folder_removed: bool,
    pub local_kept_other_files: bool,
    pub cloud_files_deleted: usize,
    pub cloud_folder_removed: bool,
    pub cloud_kept_other_files: bool,
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "classic".to_string()
}

fn default_language() -> String {
    "auto".to_string()
}

fn default_font_family() -> String {
    "sans".to_string()
}

fn default_font_size() -> u32 {
    14
}

fn default_auto_lock_minutes() -> u32 {
    15
}

fn default_toggle_board() -> String {
    "Ctrl+Alt+A".to_string()
}

fn default_quick_note() -> String {
    "Ctrl+Alt+N".to_string()
}

fn default_lock_all() -> String {
    "Ctrl+Alt+L".to_string()
}

fn default_dock_side() -> String {
    "right".to_string()
}

fn default_hover_delay_ms() -> u32 {
    180
}

fn default_peek_width_px() -> u32 {
    20
}

fn default_opacity() -> f64 {
    1.0
}

fn default_sticky_width() -> u32 {
    320
}

fn default_sticky_height() -> u32 {
    360
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomColor {
    pub id: String,
    pub label: String,
    pub hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockSettings {
    #[serde(default = "default_dock_side")]
    pub default_side: String,
    #[serde(default = "default_hover_delay_ms")]
    pub hover_delay_ms: u32,
    #[serde(default = "default_peek_width_px")]
    pub peek_width_px: u32,
    #[serde(default = "default_opacity")]
    pub default_opacity: f64,
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            default_side: default_dock_side(),
            hover_delay_ms: default_hover_delay_ms(),
            peek_width_px: default_peek_width_px(),
            default_opacity: default_opacity(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutConfig {
    #[serde(default = "default_toggle_board")]
    pub toggle_board: String,
    #[serde(default = "default_true")]
    pub toggle_board_enabled: bool,
    #[serde(default = "default_quick_note")]
    pub quick_note: String,
    #[serde(default = "default_true")]
    pub quick_note_enabled: bool,
    #[serde(default = "default_lock_all")]
    pub lock_all: String,
    #[serde(default = "default_true")]
    pub lock_all_enabled: bool,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            toggle_board: default_toggle_board(),
            toggle_board_enabled: true,
            quick_note: default_quick_note(),
            quick_note_enabled: true,
            lock_all: default_lock_all(),
            lock_all_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutActionStatus {
    pub action: String,
    pub accelerator: String,
    pub enabled: bool,
    pub registered: bool,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub hibernate_in_tray: bool,
    #[serde(default = "default_auto_lock_minutes")]
    pub auto_lock_minutes: u32,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    #[serde(default)]
    pub custom_colors: Vec<CustomColor>,
    #[serde(default)]
    pub dock: DockSettings,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub restore_stickies_on_launch: bool,
    #[serde(default)]
    pub oauth: OAuthClientSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: default_language(),
            theme: default_theme(),
            minimize_to_tray: true,
            hibernate_in_tray: false,
            auto_lock_minutes: default_auto_lock_minutes(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            shortcuts: ShortcutConfig::default(),
            custom_colors: vec![],
            dock: DockSettings::default(),
            autostart: false,
            restore_stickies_on_launch: true,
            oauth: OAuthClientSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickyWindowState {
    pub vault_id: String,
    pub note_id: String,
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(default = "default_sticky_width")]
    pub width: u32,
    #[serde(default = "default_sticky_height")]
    pub height: u32,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub docked_edge: Option<String>,
    #[serde(default)]
    pub dock_locked_open: bool,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default = "default_true")]
    pub is_open: bool,
}

impl StickyWindowState {
    pub fn new_default(vault_id: String, note_id: String, default_opacity: f64) -> Self {
        Self {
            vault_id,
            note_id,
            x: None,
            y: None,
            width: default_sticky_width(),
            height: default_sticky_height(),
            always_on_top: false,
            docked_edge: None,
            dock_locked_open: false,
            opacity: default_opacity.clamp(0.35, 1.0),
            is_open: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegistryFile {
    /// Random id of this installation, used to tell which device edited a note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_id: String,
    #[serde(default)]
    pub vaults: Vec<VaultRegistryEntry>,
    #[serde(default)]
    pub active_vault_id: Option<String>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub sticky_windows: Vec<StickyWindowState>,
    /// Local network sync: who may sync with this computer, and the computers this device
    /// syncs with. Kept out of `settings`, which the window sends back whole when saving.
    #[serde(default)]
    pub lan: LanSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteUpdatedEvent {
    pub vault_id: String,
    pub note: Note,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteDeletedEvent {
    pub vault_id: String,
    pub note_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultNotesReloadedEvent {
    pub vault_id: String,
    pub source: String,
    pub notes_added: usize,
    pub notes_updated: usize,
    pub notes_removed: usize,
    pub conflicts_created: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSettingsResponse {
    pub settings: AppSettings,
    pub shortcut_statuses: Vec<ShortcutActionStatus>,
    pub autostart_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fido2_pin_choice_is_kept_per_slot_and_absent_on_older_slots() {
        // As written before the choice existed
        let old = r#"{"id":"a","kind":"fido2Hmac","label":"YubiKey","saltB64":"","nonceB64":"",
            "wrappedDekB64":"","createdAt":"","credentialIdB64":"AA==","hmacSaltB64":"AA=="}"#;
        let slot: KeySlot = serde_json::from_str(old).unwrap();
        assert_eq!(slot.fido2_requires_pin, None);
        assert!(!serde_json::to_string(&slot).unwrap().contains("fido2RequiresPin"));

        for choice in [true, false] {
            let chosen = KeySlot { fido2_requires_pin: Some(choice), ..slot.clone() };
            let back: KeySlot =
                serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
            assert_eq!(back.fido2_requires_pin, Some(choice));
            assert_eq!(KeySlotInfo::from(&back).fido2_requires_pin, Some(choice));
        }
    }

    #[test]
    fn phase1_registry_deserializes_with_phase2_and_phase3_defaults() {
        let legacy_json = r#"{
            "vaults": [{
                "id": "v1",
                "name": "Pessoal",
                "path": "C:\\Notes\\Pessoal",
                "encrypted": true,
                "createdAt": "2026-01-01T00:00:00Z",
                "lastOpenedAt": "2026-01-01T00:00:00Z"
            }],
            "activeVaultId": "v1",
            "settings": {
                "theme": "classic",
                "minimizeToTray": true,
                "autoLockMinutes": 15,
                "fontFamily": "sans",
                "fontSize": 14,
                "shortcuts": {
                    "toggleBoard": "Ctrl+Alt+A",
                    "quickNote": "Ctrl+Alt+N",
                    "lockAll": "Ctrl+Alt+L"
                }
            }
        }"#;

        let reg: RegistryFile = serde_json::from_str(legacy_json).expect("legacy json parse");
        assert!(reg.settings.shortcuts.toggle_board_enabled);
        assert!(reg.settings.shortcuts.quick_note_enabled);
        assert!(reg.settings.shortcuts.lock_all_enabled);
        assert!(reg.settings.custom_colors.is_empty());
        assert_eq!(reg.settings.dock.default_side, "right");
        assert_eq!(reg.settings.dock.hover_delay_ms, 180);
        assert_eq!(reg.settings.dock.peek_width_px, 20);
        assert!(!reg.settings.autostart);
        assert!(!reg.settings.hibernate_in_tray);
        assert!(reg.settings.restore_stickies_on_launch);
        assert!(reg.sticky_windows.is_empty());
        assert!(reg.vaults[0].cloud_sync.is_none());
        assert!(reg.settings.oauth.google_client_id.is_empty());
        assert!(reg.settings.oauth.onedrive_client_id.is_empty());
    }

    #[test]
    fn phase1_keyslot_deserializes_with_phase3_defaults() {
        let legacy_slot = r#"{
            "id": "slot-1",
            "kind": "password",
            "label": "Senha Mestra",
            "saltB64": "AAAA",
            "nonceB64": "BBBB",
            "wrappedDekB64": "CCCC",
            "createdAt": "2026-01-01T00:00:00Z"
        }"#;
        let slot: KeySlot = serde_json::from_str(legacy_slot).expect("legacy keyslot parse");
        assert!(!slot.requires_password);
        assert!(slot.credential_id_b64.is_none());
        assert!(slot.hmac_salt_b64.is_none());
        assert!(slot.device_name.is_none());
    }

    #[test]
    fn a_vault_that_only_syncs_with_a_computer_does_it_by_itself() {
        let mut entry = VaultRegistryEntry {
            id: "v1".into(),
            name: "Pessoal".into(),
            path: String::new(),
            encrypted: true,
            created_at: String::new(),
            last_opened_at: String::new(),
            cloud_sync: None,
            accept_open_remote: false,
            lan_sync: None,
            retired: false,
            replaced_by: None,
        };
        assert!(!entry.has_sync_link() && !entry.syncs_automatically());
        assert_eq!(entry.periodic_sync_seconds(), 0);

        let mut lan = LanSyncConfig::new("pc".into(), "PC".into());
        lan.has_unsent_changes = true;
        entry.lan_sync = Some(lan);
        assert!(entry.syncs_on_save() && entry.syncs_automatically());
        assert_eq!(entry.periodic_sync_seconds(), 300);
        assert!(entry.has_unsent_changes() && !entry.last_sync_failed());

        // With a cloud too, the pace chosen for the cloud is the vault's pace
        let mut cloud = CloudSyncConfig::new(CloudProvider::OneDrive, "f".into(), "F".into());
        cloud.auto_sync = false;
        cloud.sync_on_save = false;
        cloud.last_sync_failed = true;
        entry.cloud_sync = Some(cloud);
        assert!(!entry.syncs_on_save() && !entry.syncs_automatically());
        assert_eq!(entry.periodic_sync_seconds(), 0);
        assert!(entry.last_sync_failed());
    }

    #[test]
    fn a_registry_written_before_local_network_sync_still_loads() {
        let old = r#"{"vaults":[{"id":"v1","name":"P","path":"","encrypted":false,
            "createdAt":"","lastOpenedAt":""}]}"#;
        let reg: RegistryFile = serde_json::from_str(old).unwrap();
        assert!(reg.vaults[0].lan_sync.is_none());
        assert!(!reg.lan.server_enabled && reg.lan.devices.is_empty() && reg.lan.peers.is_empty());
        assert!(!serde_json::to_string(&reg.vaults[0]).unwrap().contains("lanSync"));
    }

    #[test]
    fn sticky_window_state_clamps_opacity() {
        let low = StickyWindowState::new_default("v1".into(), "n1".into(), 0.1);
        assert!((low.opacity - 0.35).abs() < f64::EPSILON);
        let high = StickyWindowState::new_default("v1".into(), "n2".into(), 1.5);
        assert!((high.opacity - 1.0).abs() < f64::EPSILON);
        assert!(high.is_open);
    }
}
