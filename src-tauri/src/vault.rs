use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::Utc;
use thiserror::Error;
use uuid::Uuid;

use crate::backup;
use crate::crypto::{
    create_key_slot, decrypt_blob, decrypt_payload_bytes, encrypt_blob, encrypt_payload_bytes,
    generate_recovery_key, normalize_recovery_key, rewrap_key_slot_bytes, sha256_hex,
    slot_kdf_cost, slot_kdf_is_outdated, try_unwrap_key_slot, try_unwrap_key_slot_bytes,
    unlock_order,
    CryptoError, Dek, BLOB_MAGIC, MAX_KEY_SLOTS,
};
use crate::keyslots::UnwrappedKey;
use crate::models::{
    AppSettings, AttachmentMeta, BackupExportReport, BackupImportReport, BrokenAttachment,
    CloudProvider, CloudSyncConfig, CreateVaultResponse, KeySlot, KeySlotInfo, KeySlotKind,
    KeySlotSeal, LanSyncConfig, Note, NoteTombstone, RegistryFile, RemovedAttachment,
    RefusedCopyNotes, ReplaceVaultKeyResponse, RestoredFromOwnCopy, RetiredVault, RevokedKeySlot,
    StickyWindowState,
    SyncMergeReport,
    VaultFileEnvelope, VaultPayload, VaultFormat, VaultRegistryEntry, VaultSummary,
    LEGACY_EDITS_KEY, VAULT_MAGIC, VAULT_SCHEMA_MAX, VAULT_SCHEMA_VERSION,
};

pub const VAULT_FILENAME: &str = "vault.snote";
pub const BLOBS_DIRNAME: &str = "blobs";
/// Folder, in the app's own settings, of the copies described in `UnlockedVault::own_copy`.
pub const OWN_COPIES_DIRNAME: &str = "last-saved";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("{}", crate::trf!("Erro de E/S: {}", "I/O error: {}", .0))]
    Io(#[from] std::io::Error),
    #[error("{}", crate::trf!("Erro de serialização JSON: {}", "JSON serialization error: {}", .0))]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Crypto(#[from] CryptoError),
    #[error("{}", crate::trf!("Cofre não encontrado: {}", "Vault not found: {}", .0))]
    NotFound(String),
    #[error("{}", crate::i18n::tr("Cofre está trancado. Destrave-o primeiro.", "The vault is locked. Unlock it first."))]
    Locked,
    #[error("{}", crate::trf!("Operação inválida: {}", "Invalid operation: {}", .0))]
    Invalid(String),
    /// The vault was saved by a newer version of the app: reading it here would drop what that
    /// version added, and saving over it would lose it for good.
    #[error("{}", crate::trf!("Operação inválida: {}", "Invalid operation: {}", too_new_message()))]
    TooNew,
}

pub struct UnlockedVault {
    pub dek: Option<Dek>, // None when open (passwordless) vault
    pub envelope: VaultFileEnvelope,
    pub payload: VaultPayload,
    pub last_disk_hash: String,
    /// Where this device keeps its own copy of the vault file, written after every save and
    /// outside the vault folder. Whoever can write to that folder (the program that syncs it,
    /// someone in the cloud account behind it) can put an older `vault.snote` there while the
    /// vault is locked; unlocking merges this copy back, so what this device had saved, and
    /// the passwords it had revoked, do not go away with it. Only for encrypted vaults: in an
    /// open one nothing is authenticated, and the copy would be a second place holding the
    /// notes in clear. `None`: no copy is kept.
    pub own_copy: Option<PathBuf>,
    /// See `VaultSummary::restored_from_own_copy`.
    pub restored: Option<RestoredFromOwnCopy>,
}

/// One of the places a vault syncs with. Each keeps its own state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncLink {
    Cloud,
    /// A paired computer on the local network.
    Lan,
}

/// Result of merging a cloud copy of `vault.snote` into an unlocked vault.
pub struct RemoteMergeOutcome {
    pub report: SyncMergeReport,
    pub should_upload: bool,
    /// The cloud still holds an unencrypted copy that must be deleted, not just overwritten
    /// (overwriting would keep it readable in the provider's version history).
    pub replace_remote: bool,
}

/// What an external copy of `vault.snote` turned out to be, relative to the unlocked vault.
enum ForeignPayload {
    Readable(VaultPayload),
    /// Our vault is encrypted but the copy is not: anyone able to write to the folder could
    /// have forged it, so its content is never trusted.
    OpenCopyOfEncryptedVault,
    /// Our vault is still open here, but was encrypted on another device.
    EncryptedElsewhere,
    /// Opened with our key, but saved by a newer version of the app: never merged, never
    /// written over.
    TooNew,
    Unreadable,
}

/// How a new vault is protected.
pub enum NewVaultProtection {
    /// Not encrypted.
    Open,
    /// Encrypted; opens with this master password or with the recovery key.
    Password(String),
    /// Encrypted with no password slot at all: it starts with the recovery key alone, and the
    /// user then adds a security key, Windows Hello or a keyfile. With no password to guess,
    /// a copy of the file can only be attacked through 120-bit or 256-bit random secrets.
    RecoveryKeyOnly,
}

pub struct VaultManager {
    pub registry: RegistryFile,
    pub unlocked: HashMap<String, UnlockedVault>,
    /// Folder of the copies described in `UnlockedVault::own_copy`. `None` keeps no copy
    /// (the tests that are not about them).
    pub own_copies_dir: Option<PathBuf>,
}

impl VaultManager {
    pub fn load() -> Self {
        let registry = load_registry_file().unwrap_or_default();
        let mut mgr = Self {
            registry,
            unlocked: HashMap::new(),
            own_copies_dir: Some(crate::paths::app_config_dir().join(OWN_COPIES_DIRNAME)),
        };
        // Auto-open any passwordless vaults that exist on disk
        let open_ids: Vec<String> = mgr
            .registry
            .vaults
            .iter()
            .filter(|v| !v.encrypted)
            .map(|v| v.id.clone())
            .collect();
        for id in open_ids {
            let _ = mgr.unlock_vault(&id, None);
        }
        mgr
    }

    pub fn default_vaults_root() -> PathBuf {
        crate::paths::default_vaults_dir()
    }

    fn registry_path() -> PathBuf {
        crate::paths::app_config_dir().join("registry.json")
    }

    pub fn save_registry(&self) -> Result<(), VaultError> {
        // Unit tests must never touch the real registry of whoever runs them.
        if cfg!(test) {
            return Ok(());
        }
        let path = Self::registry_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.registry)?;
        atomic_write(&path, json.as_bytes())?;
        Ok(())
    }

    /// Random id of this installation, created on first use.
    pub(crate) fn device_id(&mut self) -> String {
        if self.registry.device_id.is_empty() {
            self.registry.device_id = Uuid::new_v4().simple().to_string()[..12].to_string();
            let _ = self.save_registry();
        }
        self.registry.device_id.clone()
    }

    /// File of this device's own copy of a listed vault (`UnlockedVault::own_copy`). The id may
    /// have been read from a file someone else wrote, so it never becomes part of the path as
    /// it is.
    fn own_copy_path(&self, vault_id: &str) -> Option<PathBuf> {
        let name = format!("{}.snote", &sha256_hex(vault_id.as_bytes())[..32]);
        self.own_copies_dir.as_ref().map(|dir| dir.join(name))
    }

    /// The vault left the list: its copy goes too.
    fn forget_own_copy(&self, vault_id: &str) {
        if let Some(path) = self.own_copy_path(vault_id) {
            let _ = fs::remove_file(path);
        }
    }

    pub fn list_vaults(&self) -> Vec<VaultSummary> {
        self.registry
            .vaults
            .iter()
            .map(|entry| {
                let vault_file = PathBuf::from(&entry.path).join(VAULT_FILENAME);
                let exists = vault_file.exists();
                let unlocked_ref = self.unlocked.get(&entry.id);
                let note_count = unlocked_ref.map(|u| {
                    u.payload
                        .notes
                        .iter()
                        .filter(|n| n.deleted_at.is_none() && !n.archived)
                        .count()
                });
                let key_slots: Vec<KeySlotInfo> = if let Some(u) = unlocked_ref {
                    u.envelope.key_slots.iter().map(KeySlotInfo::from).collect()
                } else if exists {
                    self.read_vault_envelope_with_hash(&entry.id)
                        .map(|(e, _)| e.key_slots.iter().map(KeySlotInfo::from).collect())
                        .unwrap_or_default()
                } else {
                    vec![]
                };
                let key_slot_kinds: Vec<KeySlotKind> =
                    key_slots.iter().map(|s| s.kind.clone()).collect();
                let has_local_biometric_slot =
                    crate::keyslots::has_local_biometric_slot_for(&key_slots);

                VaultSummary {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    path: entry.path.clone(),
                    encrypted: entry.encrypted,
                    unlocked: unlocked_ref.is_some(),
                    exists_on_disk: exists,
                    note_count,
                    key_slot_kinds,
                    key_slots,
                    has_local_biometric_slot,
                    cloud_sync: entry.cloud_sync.clone(),
                    lan_sync: entry.lan_sync.clone(),
                    refused_copies: if exists {
                        refused_copies_in(Path::new(&entry.path), entry.encrypted)
                    } else {
                        Vec::new()
                    },
                    // What the open vault says; while locked, what this device last saw
                    retired: unlocked_ref
                        .map_or(entry.retired, |u| u.payload.retired.is_some()),
                    replaced_by: match unlocked_ref {
                        Some(u) => u.payload.retired.as_ref().and_then(|r| r.replaced_by.clone()),
                        None => entry.replaced_by.clone(),
                    },
                    restored_from_own_copy: unlocked_ref.and_then(|u| u.restored.clone()),
                }
            })
            .collect()
    }

    /// See `refused_copies_in`.
    pub fn refused_copies(&self, vault_id: &str) -> Vec<String> {
        self.registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| refused_copies_in(Path::new(&v.path), v.encrypted))
            .unwrap_or_default()
    }

    /// What `import_refused_copy` would bring in from `file_name`, for the user to decide.
    pub fn preview_refused_copy(
        &self,
        vault_id: &str,
        file_name: &str,
    ) -> Result<RefusedCopyNotes, VaultError> {
        Ok(self.plan_refused_copy(vault_id, file_name)?.report)
    }

    /// Brings into the vault the notes of an unencrypted copy of it that the app refused
    /// (`refused_copies`), at the user's request: the copy came from a device that did not know
    /// yet that the vault was encrypted, and holds edits that are nowhere else. Nothing in it
    /// proves who wrote it, so nothing the vault has is replaced or deleted: a note the vault
    /// lacks is added, a note that differs comes in as a "(Conflict)" copy, and deletions,
    /// unlock methods and the retired mark of the copy are ignored. Then the copy, which holds
    /// the notes unencrypted, is deleted.
    pub fn import_refused_copy(
        &mut self,
        vault_id: &str,
        file_name: &str,
    ) -> Result<RefusedCopyNotes, VaultError> {
        let plan = self.plan_refused_copy(vault_id, file_name)?;
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        if !plan.notes.is_empty() {
            let before = uv.before_change();
            uv.payload.notes.extend(plan.notes);
            uv.payload.updated_at = Utc::now().to_rfc3339();
            persist_or_undo(&vault_path, uv, before)?;
        }
        if let Some(dek) = &uv.dek {
            // Attachments the other device wrote unencrypted, now used by a note of the vault
            encrypt_open_attachments(&vault_path.join(BLOBS_DIRNAME), dek, false);
        }
        let mut report = plan.report;
        report.copy_deleted = fs::remove_file(vault_path.join(file_name)).is_ok();
        Ok(report)
    }

    fn plan_refused_copy(
        &self,
        vault_id: &str,
        file_name: &str,
    ) -> Result<RefusedCopyPlan, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        // Only a name from the list: the page cannot point at any other file
        if !self.refused_copies(vault_id).iter().any(|f| f == file_name) {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este arquivo não está mais na pasta do cofre.",
                    "This file is no longer in the vault's folder.",
                )
                .into(),
            ));
        }
        let bytes = fs::read(vault_path.join(file_name))?;
        let copy = match crate::models::peek_vault_format(&bytes) {
            VaultFormat::Supported => serde_json::from_slice::<VaultFileEnvelope>(&bytes)?,
            VaultFormat::TooNew => return Err(too_new_error()),
            VaultFormat::NotAVault => {
                return Err(VaultError::Invalid(
                    crate::i18n::tr(
                        "Arquivo não é um cofre válido do A Note.",
                        "File is not a valid A Note vault.",
                    )
                    .into(),
                ))
            }
        };
        if copy.encrypted {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este arquivo está criptografado e a chave deste cofre não o abre: não há como ler as notas dele.",
                    "This file is encrypted and this vault's key does not open it: its notes cannot be read.",
                )
                .into(),
            ));
        }
        // Nothing else tells the copy of another vault from one of this vault
        if copy.vault_id != uv.envelope.vault_id {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este arquivo é a cópia de outro cofre: as notas dele não são trazidas para este.",
                    "This file is a copy of another vault: its notes are not brought into this one.",
                )
                .into(),
            ));
        }
        let payload = copy.plaintext_payload.ok_or_else(|| {
            VaultError::Invalid(crate::i18n::tr("Cofre aberto sem payload.", "Unencrypted vault without content.").into())
        })?;
        if payload.version > VAULT_SCHEMA_MAX {
            return Err(too_new_error());
        }

        let brought = notes_to_bring_in(uv, &payload.notes, Some(&vault_path));
        Ok(RefusedCopyPlan {
            notes: brought.notes,
            report: RefusedCopyNotes {
                file_name: file_name.to_string(),
                new_notes: brought.new_titles,
                changed_notes: brought.changed_titles,
                already_there: brought.already_there,
                attachments_left_out: brought.attachments_left_out,
                copy_deleted: false,
            },
        })
    }

    /// Atalho dos testes; o app chama `create_vault_protected` direto.
    #[cfg(test)]
    pub fn create_vault(
        &mut self,
        name: String,
        folder_path: Option<String>,
        encrypted: bool,
        password: Option<String>,
    ) -> Result<CreateVaultResponse, VaultError> {
        let protection = if encrypted {
            NewVaultProtection::Password(password.unwrap_or_default())
        } else {
            NewVaultProtection::Open
        };
        self.create_vault_protected(name, folder_path, protection)
    }

    pub fn create_vault_protected(
        &mut self,
        name: String,
        folder_path: Option<String>,
        protection: NewVaultProtection,
    ) -> Result<CreateVaultResponse, VaultError> {
        let encrypted = !matches!(protection, NewVaultProtection::Open);
        let trimmed_name = name.trim().to_string();
        if trimmed_name.is_empty() {
            return Err(VaultError::Invalid(crate::i18n::tr("Informe um nome para o cofre.", "Enter a name for the vault.").into()));
        }

        let vault_id = Uuid::new_v4().to_string();
        let target_dir = match folder_path {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
            _ => {
                let safe_slug: String = trimmed_name
                    .chars()
                    .map(|c| {
                        if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                Self::default_vaults_root().join(safe_slug.trim())
            }
        };

        let vault_file = target_dir.join(VAULT_FILENAME);
        if vault_file.exists() {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Já existe um arquivo vault.snote nesta pasta. Use 'Adicionar cofre' > 'Abrir pasta de cofre neste computador'.",
                    "A vault.snote file already exists in this folder. Use 'Add vault' > 'Open a vault folder on this computer'.",
                )
                .into(),
            ));
        }

        fs::create_dir_all(&target_dir)?;

        let now = Utc::now().to_rfc3339();
        let welcome_note = if crate::i18n::is_pt() {
            Note {
                id: Uuid::new_v4().to_string(),
                title: format!("Bem-vindo ao cofre \"{}\"", trimmed_name),
                content_html: "<p>Seu primeiro post-it no <strong>A Note</strong>! ✨</p><ul data-type=\"taskList\"><li data-type=\"taskItem\" data-checked=\"true\"><label><input type=\"checkbox\" checked=\"checked\"><span></span></label><div><p>Cofre criado e pronto para uso</p></div></li><li data-type=\"taskItem\" data-checked=\"false\"><label><input type=\"checkbox\"><span></span></label><div><p>Cole um print (Ctrl+V) ou anexe um arquivo nesta nota</p></div></li><li data-type=\"taskItem\" data-checked=\"false\"><label><input type=\"checkbox\"><span></span></label><div><p>Experimente trocar a cor do post-it e adicionar #tags</p></div></li></ul>".to_string(),
                plain_text: "Seu primeiro post-it no A Note! Cofre criado e pronto para uso. Cole um print (Ctrl+V) ou anexe um arquivo nesta nota.".to_string(),
                color: "yellow".to_string(),
                tags: vec!["inicio".to_string()],
                pinned: true,
                archived: false,
                deleted_at: None,
                attachments: vec![],
                created_at: now.clone(),
                updated_at: now.clone(),
                revision: 1,
                sort_order: None,
                edits: Default::default(),
                layout_at: None,
            }
        } else {
            Note {
                id: Uuid::new_v4().to_string(),
                title: format!("Welcome to vault \"{}\"", trimmed_name),
                content_html: "<p>Your first sticky note in <strong>A Note</strong>! ✨</p><ul data-type=\"taskList\"><li data-type=\"taskItem\" data-checked=\"true\"><label><input type=\"checkbox\" checked=\"checked\"><span></span></label><div><p>Vault created and ready to use</p></div></li><li data-type=\"taskItem\" data-checked=\"false\"><label><input type=\"checkbox\"><span></span></label><div><p>Paste a screenshot (Ctrl+V) or attach a file to this note</p></div></li><li data-type=\"taskItem\" data-checked=\"false\"><label><input type=\"checkbox\"><span></span></label><div><p>Try changing the note color and adding #tags</p></div></li></ul>".to_string(),
                plain_text: "Your first sticky note in A Note! Vault created and ready to use. Paste a screenshot (Ctrl+V) or attach a file to this note.".to_string(),
                color: "yellow".to_string(),
                tags: vec!["start".to_string()],
                pinned: true,
                archived: false,
                deleted_at: None,
                attachments: vec![],
                created_at: now.clone(),
                updated_at: now.clone(),
                revision: 1,
                sort_order: None,
                edits: Default::default(),
                layout_at: None,
            }
        };

        let mut payload = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: vault_id.clone(),
            updated_at: now.clone(),
            notes: vec![welcome_note],
            ..Default::default()
        };

        let (envelope, dek, recovery_key) = if encrypted {
            let dek = Dek::generate();
            let pass_slot = match &protection {
                NewVaultProtection::Password(pwd) => {
                    if pwd.len() < 4 {
                        return Err(VaultError::Invalid(
                            crate::i18n::tr("A senha-mestra deve ter pelo menos 4 caracteres.", "The master password must have at least 4 characters.").into(),
                        ));
                    }
                    Some(create_key_slot(
                        &dek,
                        pwd,
                        KeySlotKind::Password,
                        crate::i18n::tr("Senha Mestra", "Master password").to_string(),
                    )?)
                }
                _ => None,
            };
            let rec_key = generate_recovery_key();
            let rec_slot = create_key_slot(
                &dek,
                &rec_key,
                KeySlotKind::RecoveryKey,
                crate::i18n::tr("Chave de Recuperação", "Recovery Key").to_string(),
            )?;

            let key_slots: Vec<KeySlot> = pass_slot.into_iter().chain([rec_slot]).collect();
            payload.key_slot_seals = seal_key_slots(&key_slots, &[]);
            let payload_bytes = serde_json::to_vec(&payload)?;
            let (nonce_b64, ciphertext_b64) = encrypt_payload_bytes(&dek, &payload_bytes)?;

            let env = VaultFileEnvelope {
                magic: VAULT_MAGIC.to_string(),
                version: VAULT_SCHEMA_VERSION,
                vault_id: vault_id.clone(),
                encrypted: true,
                key_slots,
                nonce_b64: Some(nonce_b64),
                ciphertext_b64: Some(ciphertext_b64),
                plaintext_payload: None,
            };
            (env, Some(dek), Some(rec_key))
        } else {
            let env = VaultFileEnvelope {
                magic: VAULT_MAGIC.to_string(),
                version: VAULT_SCHEMA_VERSION,
                vault_id: vault_id.clone(),
                encrypted: false,
                key_slots: vec![],
                nonce_b64: None,
                ciphertext_b64: None,
                plaintext_payload: Some(payload.clone()),
            };
            (env, None, None)
        };

        let disk_hash = write_envelope(&vault_file, &envelope)?;

        let entry = VaultRegistryEntry::new(
            vault_id.clone(),
            trimmed_name,
            target_dir.to_string_lossy().to_string(),
            encrypted,
        );

        self.registry.vaults.push(entry);
        self.registry.active_vault_id = Some(vault_id.clone());
        self.save_registry()?;

        let created = UnlockedVault {
            dek,
            envelope,
            payload,
            last_disk_hash: disk_hash,
            own_copy: self.own_copy_path(&vault_id).filter(|_| encrypted),
            restored: None,
        };
        write_own_copy(&created);
        self.unlocked.insert(vault_id.clone(), created);

        let summary = self
            .list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id))?;

        Ok(CreateVaultResponse {
            summary,
            recovery_key,
        })
    }

    /// Adds to the list a vault folder the user picked ("Open vault folder on this computer").
    /// A copy of a listed vault (a restored backup, a folder copied by hand) gets an entry of its
    /// own with a new id, as restoring a backup does; a listed vault whose folder is gone is taken
    /// as moved here.
    pub fn register_existing_vault(
        &mut self,
        name: String,
        folder_path: String,
    ) -> Result<VaultSummary, VaultError> {
        self.register_vault_folder(name, folder_path, true)
    }

    /// Adds to the list a vault just brought from the cloud or a paired computer. If the same
    /// vault was listed in the meantime, returns that entry instead, and the caller refuses
    /// the import.
    pub fn register_imported_vault(
        &mut self,
        name: String,
        folder_path: String,
    ) -> Result<VaultSummary, VaultError> {
        self.register_vault_folder(name, folder_path, false)
    }

    fn register_vault_folder(
        &mut self,
        name: String,
        folder_path: String,
        copy_if_listed: bool,
    ) -> Result<VaultSummary, VaultError> {
        let dir = PathBuf::from(folder_path.trim());
        let vault_file = dir.join(VAULT_FILENAME);
        if !vault_file.exists() {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Nenhum arquivo vault.snote encontrado nessa pasta.", "No vault.snote file was found in this folder.").into(),
            ));
        }

        let envelope = read_envelope(&vault_file)?;
        let normalized = dir.to_string_lossy().to_string();

        // The same folder is already listed: nothing to add
        if let Some(existing) = self
            .registry
            .vaults
            .iter()
            .find(|v| same_folder(&v.path, &dir))
        {
            let id = existing.id.clone();
            return self.open_listed_vault(id);
        }

        // The same vault (the id written in its file) is listed with another folder
        let mut new_entry_id = envelope.vault_id.clone();
        if let Some(listed) = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == envelope.vault_id)
        {
            let id = listed.id.clone();
            if !PathBuf::from(&listed.path).join(VAULT_FILENAME).exists() {
                // Its folder no longer has the vault: it was moved here. The entry follows it and
                // keeps its name and its cloud and local network links.
                listed.path = normalized;
                self.save_registry()?;
                return self.open_listed_vault(id);
            }
            if !copy_if_listed {
                return self.open_listed_vault(id);
            }
            new_entry_id = Uuid::new_v4().to_string();
        }

        let display_name = if name.trim().is_empty() {
            dir.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| crate::i18n::tr("Cofre Importado", "Imported vault").to_string())
        } else {
            name.trim().to_string()
        };

        let entry =
            VaultRegistryEntry::new(new_entry_id, display_name, normalized, envelope.encrypted);
        let id = entry.id.clone();
        self.registry.vaults.push(entry);
        self.registry.active_vault_id = Some(id.clone());
        self.save_registry()?;

        if !envelope.encrypted {
            self.unlock_vault(&id, None)?;
        }

        self.list_vaults()
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| VaultError::NotFound(id))
    }

    /// Summary of a vault that was already listed, opening it first if it has no encryption.
    fn open_listed_vault(&mut self, id: String) -> Result<VaultSummary, VaultError> {
        let open_without_key = self
            .registry
            .vaults
            .iter()
            .any(|v| v.id == id && !v.encrypted);
        if open_without_key && !self.unlocked.contains_key(&id) {
            let _ = self.unlock_vault(&id, None);
        }
        self.list_vaults()
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| VaultError::NotFound(id))
    }

    pub fn remove_vault_from_registry(&mut self, vault_id: &str) -> Result<(), VaultError> {
        self.unlocked.remove(vault_id);
        self.forget_own_copy(vault_id);
        self.registry.vaults.retain(|v| v.id != vault_id);
        self.registry
            .sticky_windows
            .retain(|s| s.vault_id != vault_id);
        if self.registry.active_vault_id.as_deref() == Some(vault_id) {
            self.registry.active_vault_id = self.registry.vaults.first().map(|v| v.id.clone());
        }
        self.save_registry()?;
        Ok(())
    }

    pub fn get_vault_entry(&self, vault_id: &str) -> Option<VaultRegistryEntry> {
        self.registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .cloned()
    }

    pub fn unlock_vault(
        &mut self,
        vault_id: &str,
        secret: Option<String>,
    ) -> Result<VaultSummary, VaultError> {
        let (envelope, disk_hash) = self.read_vault_envelope_with_hash(vault_id)?;

        if !envelope.encrypted {
            return self.finish_unlock_vault(vault_id, envelope, None, disk_hash);
        }
        // The vault may have been encrypted on another device since it was registered here.
        self.mark_vault_encrypted(vault_id)?;

        let raw_secret = secret.unwrap_or_default();
        if raw_secret.is_empty() {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Informe a senha-mestra ou chave de recuperação.",
                    "Please enter the master password or recovery key.",
                )
                .into(),
            ));
        }
        let normalized_rec = normalize_recovery_key(&raw_secret);

        let mut unwrapped: Option<UnwrappedKey> = None;
        let typed_secret_slots = envelope
            .key_slots
            .iter()
            .filter(|s| matches!(s.kind, KeySlotKind::Password | KeySlotKind::RecoveryKey));
        for slot in unlock_order(typed_secret_slots) {
            match slot.kind {
                KeySlotKind::Password => {
                    if let Ok(d) = try_unwrap_key_slot(slot, raw_secret.as_str()) {
                        unwrapped = Some(UnwrappedKey {
                            dek: d,
                            slot_id: slot.id.clone(),
                        });
                        break;
                    }
                }
                KeySlotKind::RecoveryKey => {
                    if let Ok(d) = try_unwrap_key_slot(slot, normalized_rec.as_str()) {
                        unwrapped = Some(UnwrappedKey {
                            dek: d,
                            slot_id: slot.id.clone(),
                        });
                        break;
                    }
                }
                _ => {}
            }
        }

        let key = unwrapped.ok_or(VaultError::Crypto(CryptoError::DecryptionFailed))?;
        let slot_id = key.slot_id.clone();
        let summary = self.finish_unlock_vault(vault_id, envelope, Some(key), disk_hash)?;

        // Only these two slots hold a secret a person chose or has to type; it is here in clear
        // only now, so this is the one moment their Argon2id cost can be raised.
        let used_secret = match self.unlocked_slot_kind(vault_id, &slot_id) {
            Some(KeySlotKind::RecoveryKey) => normalized_rec.as_str(),
            _ => raw_secret.as_str(),
        };
        self.upgrade_slot_kdf(vault_id, &slot_id, used_secret.as_bytes());
        Ok(summary)
    }

    fn unlocked_slot_kind(&self, vault_id: &str, slot_id: &str) -> Option<KeySlotKind> {
        let uv = self.unlocked.get(vault_id)?;
        uv.envelope
            .key_slots
            .iter()
            .find(|s| s.id == slot_id)
            .map(|s| s.kind.clone())
    }

    /// Wraps the slot again at the current Argon2id cost if it is older. Best effort: the vault
    /// is already open, and a failure here only leaves the old cost for the next unlock.
    fn upgrade_slot_kdf(&mut self, vault_id: &str, slot_id: &str, secret: &[u8]) {
        let Ok(vault_path) = self.get_vault_path(vault_id) else {
            return;
        };
        let Some(uv) = self.unlocked.get_mut(vault_id) else {
            return;
        };
        let Some(dek) = uv.dek.as_ref() else {
            return;
        };
        let Some(pos) = uv.envelope.key_slots.iter().position(|s| s.id == slot_id) else {
            return;
        };
        let old = &uv.envelope.key_slots[pos];
        if !slot_kdf_is_outdated(old) {
            return;
        }
        let Ok(new_slot) = rewrap_key_slot_bytes(old, dek, secret) else {
            return;
        };
        // Never trade a working slot for one that does not open
        let reopens = try_unwrap_key_slot_bytes(&new_slot, secret)
            .map(|d| d.as_bytes() == dek.as_bytes())
            .unwrap_or(false);
        if !reopens {
            return;
        }
        let previous = std::mem::replace(&mut uv.envelope.key_slots[pos], new_slot);
        if persist_unlocked_vault(&vault_path, uv).is_err() {
            // Keep memory equal to the file, so a later save does not depend on this attempt
            if let Some(pos) = uv.envelope.key_slots.iter().position(|s| s.id == slot_id) {
                uv.envelope.key_slots[pos] = previous;
            }
        }
    }

    fn mark_vault_encrypted(&mut self, vault_id: &str) -> Result<(), VaultError> {
        let Some(entry) = self.registry.vaults.iter_mut().find(|v| v.id == vault_id) else {
            return Ok(());
        };
        if !entry.encrypted {
            entry.encrypted = true;
            self.save_registry()?;
        }
        Ok(())
    }

    /// Completes unlocking an encrypted or open vault once the `Dek` has been unwrapped
    /// (shared across Password, RecoveryKey, Keyfile, Windows Hello, and FIDO2/YubiKey).
    pub fn finish_unlock_vault(
        &mut self,
        vault_id: &str,
        mut envelope: VaultFileEnvelope,
        key: Option<UnwrappedKey>,
        disk_hash: String,
    ) -> Result<VaultSummary, VaultError> {
        let own_copy = self.own_copy_path(vault_id).filter(|_| envelope.encrypted);
        let entry = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;

        // An encrypted vault never becomes open by itself: there is no such feature, so the file
        // was replaced by someone else. Opening it would save every new note in clear text.
        if entry.encrypted && !envelope.encrypted {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este cofre é criptografado, mas o arquivo vault.snote na pasta foi trocado por uma versão sem criptografia. Por segurança ele não será aberto. Restaure um backup ou uma versão anterior do arquivo. Se foi você quem trocou o arquivo, remova o cofre da lista e abra a pasta novamente.",
                    "This vault is encrypted, but the vault.snote file in its folder was replaced by an unencrypted version. For safety it will not be opened. Restore a backup or a previous version of the file. If you replaced the file yourself, remove the vault from the list and open the folder again.",
                )
                .into(),
            ));
        }

        let (payload, dek, used_slot) = if !envelope.encrypted {
            let payload = envelope
                .plaintext_payload
                .clone()
                .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Cofre aberto sem payload.", "Unencrypted vault without content.").into()))?;
            (payload, None, None)
        } else {
            let key = key.ok_or(VaultError::Crypto(CryptoError::DecryptionFailed))?;
            let mut payload = decrypt_envelope_payload(&envelope, &key.dek)?;
            // The slot that has just released the vault key is genuine by that alone; the
            // others only if the payload vouches for them
            envelope.key_slots = sealed_key_slots(
                envelope.key_slots,
                &payload.key_slot_seals,
                Some(&key.slot_id),
            );
            envelope.key_slots = live_key_slots(envelope.key_slots, &payload.revoked_key_slots);
            payload.key_slot_seals = seal_key_slots(&envelope.key_slots, &payload.key_slot_seals);
            (payload, Some(key.dek), Some(key.slot_id))
        };

        let mut uv = UnlockedVault {
            dek,
            envelope,
            payload,
            last_disk_hash: disk_hash,
            own_copy,
            restored: None,
        };
        // Before the check below: a file put back to an older version would let a password
        // that was changed since open the vault again
        let brought_back = merge_own_copy(&mut uv);
        if used_slot.is_some_and(|id| !uv.envelope.key_slots.iter().any(|s| s.id == id)) {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Esta senha ou chave foi revogada. Use o método de desbloqueio atual do cofre.",
                    "This password or key was revoked. Use the vault's current unlock method.",
                )
                .into(),
            ));
        }

        let vault_dir = PathBuf::from(&entry.path);
        match brought_back {
            Some(stats) => {
                uv.restored = Some(RestoredFromOwnCopy {
                    notes: stats.notes_added + stats.notes_updated + stats.conflicts_created,
                    at: Utc::now().to_rfc3339(),
                });
                // The folder gets the whole vault again. Should this fail, the vault opens all
                // the same, the next save writes it, and the copy stays as it was until then.
                let _ = persist_unlocked_vault(&vault_dir, &mut uv);
            }
            None => refresh_own_copy(&uv),
        }

        entry.encrypted = uv.envelope.encrypted;
        entry.last_opened_at = Utc::now().to_rfc3339();
        entry.retired = uv.payload.retired.is_some();
        entry.replaced_by = uv.payload.retired.as_ref().and_then(|r| r.replaced_by.clone());
        remove_all_dead_blobs(&vault_dir, &uv.payload);
        if let Some(dek) = &uv.dek {
            // Finishes an encryption that stopped halfway, when it was enabled
            encrypt_open_attachments(&vault_dir.join(BLOBS_DIRNAME), dek, false);
        }

        self.unlocked.insert(vault_id.to_string(), uv);
        self.registry.active_vault_id = Some(vault_id.to_string());
        self.save_registry()?;

        self.list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
    }

    /// The vault file as it is in its folder, to be unlocked. Its unlock methods are joined by
    /// those of this device's own copy (`UnlockedVault::own_copy`): if the file was put back to
    /// an older version, the password set since is not in it. None of them is trusted for
    /// being listed here: one that releases the vault key still has to open the content, and
    /// `finish_unlock_vault` keeps only the ones the content vouches for.
    pub fn read_vault_envelope_with_hash(
        &self,
        vault_id: &str,
    ) -> Result<(VaultFileEnvelope, String), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let (mut envelope, hash) = read_envelope_with_hash(&vault_path.join(VAULT_FILENAME))?;
        let own_copy = self
            .own_copy_path(vault_id)
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| own_copy_of(&bytes, &envelope));
        for slot in own_copy.map(|copy| copy.key_slots).unwrap_or_default() {
            if !envelope.key_slots.iter().any(|s| s.id == slot.id) {
                envelope.key_slots.push(slot);
            }
        }
        Ok((envelope, hash))
    }

    pub fn get_vault_dek_clone(&self, vault_id: &str) -> Result<Dek, VaultError> {
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        uv.dek
            .clone()
            .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Este cofre não está criptografado.", "This vault is not encrypted.").into()))
    }

    pub fn get_vault_dir(&self, vault_id: &str) -> Result<PathBuf, VaultError> {
        self.get_vault_path(vault_id)
    }

    pub fn list_key_slots(&self, vault_id: &str) -> Result<Vec<KeySlotInfo>, VaultError> {
        if let Some(uv) = self.unlocked.get(vault_id) {
            return Ok(uv.envelope.key_slots.iter().map(KeySlotInfo::from).collect());
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let env = read_envelope(&vault_path.join(VAULT_FILENAME))?;
        Ok(env.key_slots.iter().map(KeySlotInfo::from).collect())
    }

    pub fn add_key_slot(
        &mut self,
        vault_id: &str,
        slot: KeySlot,
    ) -> Result<KeySlotInfo, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        if !uv.envelope.encrypted {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Ative a criptografia do cofre antes de adicionar chaves de desbloqueio.", "Encrypt the vault before adding ways to unlock it.").into(),
            ));
        }
        if uv.envelope.key_slots.len() >= MAX_KEY_SLOTS {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este cofre já tem o número máximo de métodos de desbloqueio. Remova um antes de adicionar outro.",
                    "This vault already has the maximum number of unlock methods. Remove one before adding another.",
                )
                .into(),
            ));
        }
        let info = KeySlotInfo::from(&slot);
        let before = uv.before_change();
        uv.envelope.key_slots.push(slot);
        persist_or_undo(&vault_path, uv, before)?;
        Ok(info)
    }

    /// Changes the name shown for an unlock method. The new name is sealed with the slot, so
    /// it reaches the other devices like any other change to the vault.
    pub fn rename_key_slot(
        &mut self,
        vault_id: &str,
        slot_id: &str,
        label: &str,
    ) -> Result<KeySlotInfo, VaultError> {
        let label: String = label.trim().chars().take(60).collect();
        if label.is_empty() {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Informe um nome.", "Please enter a name.").into(),
            ));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let before = uv.before_change();
        let slot = uv
            .envelope
            .key_slots
            .iter_mut()
            .find(|s| s.id == slot_id)
            .ok_or_else(|| VaultError::NotFound(format!("KeySlot {}", slot_id)))?;
        slot.label = label;
        let info = KeySlotInfo::from(&*slot);
        persist_or_undo(&vault_path, uv, before)?;
        Ok(info)
    }

    pub fn remove_key_slot(
        &mut self,
        vault_id: &str,
        slot_id: &str,
    ) -> Result<KeySlotKind, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        if !uv.envelope.encrypted {
            return Err(VaultError::Invalid(crate::i18n::tr("Cofre não é criptografado.", "The vault is not encrypted.").into()));
        }
        if uv.envelope.key_slots.len() <= 1 {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Não é possível remover o último método de desbloqueio do cofre.", "The vault's last way to unlock cannot be removed.").into(),
            ));
        }
        let pos = uv
            .envelope
            .key_slots
            .iter()
            .position(|s| s.id == slot_id)
            .ok_or_else(|| VaultError::NotFound(format!("KeySlot {}", slot_id)))?;
        // Windows Hello and Android biometrics live in this device alone: its secret is lost
        // with the Windows profile or a new fingerprint, and then nothing would open the vault
        let leaves_portable = uv
            .envelope
            .key_slots
            .iter()
            .enumerate()
            .any(|(i, s)| i != pos && s.kind != KeySlotKind::WindowsHello);
        if !leaves_portable {
            return Err(VaultError::Invalid(
                if cfg!(target_os = "android") {
                    crate::i18n::tr(
                        "Este é o último método que funciona fora deste aparelho. A biometria fica presa ao aparelho: se ele for trocado, o app reinstalado ou uma digital nova cadastrada, o cofre não abriria mais. Cadastre antes outro método (chave física, arquivo-chave ou senha).",
                        "This is the last method that works outside this device. Biometrics are tied to the device: if it is replaced, the app reinstalled or a new fingerprint added, the vault could no longer be opened. Add another method first (security key, keyfile or password).",
                    )
                } else {
                    crate::i18n::tr(
                        "Este é o último método que funciona fora deste aparelho. O Windows Hello fica preso ao aparelho: se ele for trocado ou o Windows reinstalado, o cofre não abriria mais. Cadastre antes outro método (chave física, arquivo-chave ou senha).",
                        "This is the last method that works outside this device. Windows Hello is tied to the device: if it is replaced or Windows reinstalled, the vault could no longer be opened. Add another method first (security key, keyfile or password).",
                    )
                }
                .into(),
            ));
        }
        let before = uv.before_change();
        let removed = uv.envelope.key_slots.remove(pos);
        revoke_key_slots(&mut uv.payload, [removed.id.as_str()]);
        persist_or_undo(&vault_path, uv, before)?;
        Ok(removed.kind)
    }

    pub fn export_backup(
        &self,
        vault_id: &str,
        dest_path: &Path,
    ) -> Result<BackupExportReport, VaultError> {
        let entry = self
            .registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;
        backup::export_vault_to_sbackup(Path::new(&entry.path), &entry.name, dest_path)
    }

    pub fn import_backup(
        &mut self,
        backup_path: &Path,
        target_folder: Option<String>,
        custom_name: Option<String>,
    ) -> Result<BackupImportReport, VaultError> {
        let manifest = backup::inspect_sbackup(backup_path)?;
        let display_name = custom_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| manifest.vault_name.clone());

        let target_dir = match target_folder {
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
                let mut candidate = Self::default_vaults_root().join(safe_slug.trim());
                if candidate.join(VAULT_FILENAME).exists() {
                    candidate = Self::default_vaults_root().join(format!(
                        "{} (Restaurado {})",
                        safe_slug.trim(),
                        Utc::now().format("%Y%m%d-%H%M%S")
                    ));
                }
                candidate
            }
        };

        let (_verified_manifest, blob_count) =
            backup::restore_sbackup_to_dir(backup_path, &target_dir)?;

        // Register restored vault; if same vault_id is already registered at another path, assign a new registry entry path or re-register cleanly
        let restored_path_str = target_dir.to_string_lossy().to_string();
        let envelope = read_envelope(&target_dir.join(VAULT_FILENAME))?;

        // Ensure unique registry ID if user restored a copy of an already-registered vault
        let reg_id = if self
            .registry
            .vaults
            .iter()
            .any(|v| v.id == envelope.vault_id)
        {
            Uuid::new_v4().to_string()
        } else {
            envelope.vault_id.clone()
        };

        let entry = VaultRegistryEntry::new(
            reg_id.clone(),
            display_name,
            restored_path_str.clone(),
            envelope.encrypted,
        );
        self.registry.vaults.push(entry);
        self.registry.active_vault_id = Some(reg_id.clone());
        self.save_registry()?;

        if !envelope.encrypted {
            self.unlock_vault(&reg_id, None)?;
        }

        let summary = self
            .list_vaults()
            .into_iter()
            .find(|v| v.id == reg_id)
            .ok_or_else(|| VaultError::NotFound(reg_id))?;

        Ok(BackupImportReport {
            summary,
            blob_count,
            restored_path: restored_path_str,
        })
    }

    pub fn set_cloud_sync(
        &mut self,
        vault_id: &str,
        config: Option<CloudSyncConfig>,
    ) -> Result<VaultSummary, VaultError> {
        let entry = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;
        let same_folder = match (&entry.cloud_sync, &config) {
            (Some(old), Some(new)) => old.is_same_folder(&new.provider, &new.remote_folder_id),
            _ => false,
        };
        if !same_folder {
            // The window only makes sense for the cloud folder that was linked back then
            entry.accept_open_remote = false;
        }
        entry.cloud_sync = config;
        self.save_registry()?;
        self.list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
    }

    /// A vault replaced by a new one is not taken to a cloud folder it is not in already: that
    /// would put one more copy, readable with the key being left behind, in a new place. Where
    /// it already is it keeps syncing, so that the other devices learn it was replaced.
    pub fn ensure_may_link_cloud(
        &self,
        vault_id: &str,
        provider: &CloudProvider,
        folder_id: &str,
    ) -> Result<(), VaultError> {
        let entry = self
            .get_vault_entry(vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;
        // The list remembers it while the vault is locked
        let retired = entry.retired
            || self
                .unlocked
                .get(vault_id)
                .is_some_and(|uv| uv.payload.retired.is_some());
        let already_there = entry
            .cloud_sync
            .as_ref()
            .is_some_and(|c| c.is_same_folder(provider, folder_id));
        if retired && !already_there {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este cofre foi substituído por outro com chave nova e não vai para uma nuvem nova. Ligue a sincronização no cofre novo.",
                    "This vault was replaced by a new one with a new key and is not taken to a new cloud. Turn sync on in the new vault.",
                )
                .into(),
            ));
        }
        Ok(())
    }

    /// Links the vault to a cloud folder already checked by `cloud::check_link_target`. The sync
    /// options the user chose survive a change of folder or provider.
    pub fn link_cloud_folder(
        &mut self,
        vault_id: &str,
        provider: CloudProvider,
        folder_id: String,
        folder_name: String,
    ) -> Result<VaultSummary, VaultError> {
        self.ensure_may_link_cloud(vault_id, &provider, &folder_id)?;
        let previous = self.get_vault_entry(vault_id).and_then(|v| v.cloud_sync);
        let mut cfg = CloudSyncConfig::new(provider, folder_id, folder_name);
        if let Some(old) = previous {
            cfg.auto_sync = old.auto_sync;
            cfg.sync_interval_seconds = old.sync_interval_seconds;
            cfg.sync_on_save = old.sync_on_save;
        }
        self.set_cloud_sync(vault_id, Some(cfg))
    }

    /// Id written inside the vault's own file. It is what identifies the vault across devices:
    /// the registry id differs from it in a copy restored from a backup.
    pub fn envelope_vault_id(&self, vault_id: &str) -> Result<String, VaultError> {
        if let Some(uv) = self.unlocked.get(vault_id) {
            return Ok(uv.envelope.vault_id.clone());
        }
        let path = self.get_vault_path(vault_id)?;
        Ok(read_envelope(&path.join(VAULT_FILENAME))?.vault_id)
    }

    /// Changes the vault's cloud link in place. Does nothing if, meanwhile, the vault was
    /// unlinked or linked to another folder: a sync that started earlier must not undo that.
    pub fn update_cloud_sync(
        &mut self,
        vault_id: &str,
        remote_folder_id: &str,
        update: impl FnOnce(&mut CloudSyncConfig),
    ) -> Result<(), VaultError> {
        let linked = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .and_then(|v| v.cloud_sync.as_mut())
            .filter(|c| c.remote_folder_id == remote_folder_id);
        if let Some(cfg) = linked {
            update(cfg);
            self.save_registry()?;
        }
        Ok(())
    }

    /// Detects external edits to `vault.snote` (or OneDrive/Google Drive conflict copy files)
    /// and merges note-by-note using `merge_payloads_detailed` without losing local or remote edits.
    pub fn sync_external_disk_change(
        &mut self,
        vault_id: &str,
    ) -> Result<Option<SyncMergeReport>, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let vault_file = vault_path.join(VAULT_FILENAME);
        if !vault_file.exists() {
            return Ok(None);
        }

        let uv = match self.unlocked.get_mut(vault_id) {
            Some(u) => u,
            None => return Ok(None),
        };

        let mut total = MergeStats::default();
        let mut need_write_back = false;
        let mut disk_changed = false;

        // 1. Check main vault.snote for external modifications
        let raw_bytes = fs::read(&vault_file)?;
        let disk_hash = sha256_hex(&raw_bytes);
        if disk_hash != uv.last_disk_hash {
            if crate::models::peek_vault_format(&raw_bytes) == VaultFormat::TooNew {
                return Err(too_new_error());
            }
            if let Some(disk_env) = parse_envelope(&raw_bytes) {
                match read_foreign_payload(&disk_env, uv) {
                    ForeignPayload::Readable(disk_payload) => {
                        let stats = merge_foreign_copy(uv, &disk_env, &disk_payload);
                        disk_changed = true;
                        // If local had newer data than disk, write the merged state back
                        if stats.local_had_newer || stats.conflicts_created > 0 {
                            need_write_back = true;
                        } else {
                            uv.last_disk_hash = disk_hash;
                        }
                        total.absorb(stats);
                    }
                    ForeignPayload::OpenCopyOfEncryptedVault => {
                        set_aside_rejected_copy(&vault_file, &disk_hash)?;
                        need_write_back = true;
                        disk_changed = true;
                    }
                    ForeignPayload::EncryptedElsewhere => {
                        // Everything saved here is already on disk; require the password from now on.
                        self.unlocked.remove(vault_id);
                        self.mark_vault_encrypted(vault_id)?;
                        return Ok(None);
                    }
                    // Another device already saved with a newer app: left as it is
                    ForeignPayload::TooNew => return Err(too_new_error()),
                    ForeignPayload::Unreadable => {
                        set_aside_unreadable_copy(&vault_file, &vault_file, &disk_hash)?;
                        need_write_back = true;
                        disk_changed = true;
                    }
                }
            }
        }

        // 2. Also detect cloud desktop conflict copies like `vault (1).snote` or `vault-DESKTOP.snote`
        if let Ok(entries) = fs::read_dir(&vault_path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let fname = match p.file_name().and_then(|n| n.to_str()) {
                    Some(n) => n,
                    None => continue,
                };
                if fname == VAULT_FILENAME {
                    continue;
                }
                let lower = fname.to_ascii_lowercase();
                if !lower.starts_with("vault") || !lower.ends_with(".snote") {
                    continue;
                }
                let Ok(conflict_bytes) = fs::read(&p) else {
                    continue;
                };
                let Some(conflict_env) = parse_envelope(&conflict_bytes) else {
                    continue;
                };
                match read_foreign_payload(&conflict_env, uv) {
                    ForeignPayload::Readable(conflict_payload) => {
                        total.absorb(merge_foreign_copy(uv, &conflict_env, &conflict_payload));
                        need_write_back = true;
                        disk_changed = true;
                        // Archive conflict copy so it isn't re-merged repeatedly
                        let archived = p.with_extension("snote.merged");
                        let _ = fs::rename(&p, &archived);
                    }
                    // Nothing in it this device can merge, but it may be all that is left of
                    // someone's edits. Left under its own name it would be ignored for ever
                    // without a word: it goes where the user is warned about it, as the vault
                    // file itself does. If it cannot be moved now, the next pass tries again.
                    ForeignPayload::Unreadable => {
                        let _ = set_aside_unreadable_copy(
                            &vault_file,
                            &p,
                            &sha256_hex(&conflict_bytes),
                        );
                    }
                    // An unencrypted copy of an encrypted vault is already reported where it
                    // is; one saved by a newer app waits for this device to be updated
                    _ => {}
                }
            }
        }

        if need_write_back {
            persist_unlocked_vault_raw(&vault_path, uv)?;
        }
        remove_dead_blobs(&vault_path, &uv.payload, &total.freed_blobs);
        self.remember_retirement(vault_id);

        if disk_changed
            && (need_write_back
                || total.notes_added > 0
                || total.notes_updated > 0
                || total.conflicts_created > 0
                || total.became_retired
                || !total.removed_note_ids.is_empty())
        {
            Ok(Some(total.into_report(vault_id, "folder-watcher")))
        } else {
            Ok(None)
        }
    }

    /// Copies to the list what the open vault says about having been replaced: the list is what
    /// is shown while the vault is locked.
    fn remember_retirement(&mut self, vault_id: &str) {
        let Some(uv) = self.unlocked.get(vault_id) else {
            return;
        };
        let retired = uv.payload.retired.is_some();
        let replaced_by = uv.payload.retired.as_ref().and_then(|r| r.replaced_by.clone());
        let Some(entry) = self.registry.vaults.iter_mut().find(|v| v.id == vault_id) else {
            return;
        };
        if entry.retired != retired || entry.replaced_by != replaced_by {
            entry.retired = retired;
            entry.replaced_by = replaced_by;
            let _ = self.save_registry();
        }
    }

    /// Whether an unencrypted copy of this encrypted vault may still come from `link`: only
    /// between enabling encryption and the first sync with that place after it.
    pub fn accepts_open_remote(&self, vault_id: &str, link: SyncLink) -> bool {
        self.registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .is_some_and(|v| match link {
                SyncLink::Cloud => v.accept_open_remote,
                SyncLink::Lan => v.lan_sync.as_ref().is_some_and(|l| l.accept_open_remote),
            })
    }

    /// Whether the vault is open in memory and, if so, whether it is encrypted.
    pub fn unlocked_is_encrypted(&self, vault_id: &str) -> Option<bool> {
        self.unlocked.get(vault_id).map(|uv| uv.envelope.encrypted)
    }

    /// Merges a `vault.snote` received from somewhere else (a cloud, a device on the local
    /// network) into an unlocked vault. `accept_open_remote` comes from `accepts_open_remote`.
    pub fn merge_remote_envelope_bytes(
        &mut self,
        vault_id: &str,
        remote_bytes: &[u8],
        source: &str,
        accept_open_remote: bool,
    ) -> Result<RemoteMergeOutcome, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;

        // Empty or cut short: an upload that died halfway (Google Drive creates the file before
        // sending its content). There is nothing in it to merge or to lose, and refusing it
        // would block every device forever, so it is treated as missing and replaced by ours.
        // Anything that is a complete file but not a vault we can read is still refused below.
        if serde_json::from_slice::<serde_json::Value>(remote_bytes).is_err() {
            return Ok(RemoteMergeOutcome {
                report: MergeStats::default().into_report(vault_id, source),
                should_upload: true,
                replace_remote: false,
            });
        }

        match crate::models::peek_vault_format(remote_bytes) {
            VaultFormat::Supported => {}
            VaultFormat::TooNew => return Err(too_new_error()),
            VaultFormat::NotAVault => {
                return Err(VaultError::Invalid(
                    crate::i18n::tr("Arquivo vault.snote remoto inválido.", "The remote vault.snote file is invalid.").into(),
                ))
            }
        }
        let remote_env: VaultFileEnvelope = serde_json::from_slice(remote_bytes)?;
        // Nothing else tells two unencrypted vaults apart: their notes would be mixed
        if remote_env.vault_id != uv.envelope.vault_id {
            return Err(VaultError::Invalid(crate::cloud_errors::other_vault()));
        }

        let mut remote_env = remote_env;
        let remote_payload = match read_foreign_payload(&remote_env, uv) {
            ForeignPayload::Readable(p) => p,
            ForeignPayload::OpenCopyOfEncryptedVault if accept_open_remote => {
                let open = remote_env
                    .plaintext_payload
                    .take()
                    .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Cofre aberto sem payload.", "Unencrypted vault without content.").into()))?;
                if open.version > VAULT_SCHEMA_MAX {
                    return Err(too_new_error());
                }
                // Nothing in this copy is authenticated. Its notes are the edits we are here to
                // rescue, and they come in without replacing any of ours (`notes_to_bring_in`);
                // its deletions, revocations, key slots and retired mark could only be used to
                // destroy the vault or lock its owner out, so they are left behind.
                let brought = notes_to_bring_in(uv, &open.notes, None);
                let stats = MergeStats {
                    notes_added: brought.new_titles.len(),
                    conflicts_created: brought.changed_titles.len(),
                    local_had_newer: true,
                    local_changed: !brought.notes.is_empty(),
                    ..Default::default()
                };
                if !brought.notes.is_empty() {
                    uv.payload.notes.extend(brought.notes);
                    uv.payload.updated_at = Utc::now().to_rfc3339();
                }
                // Written even with nothing new: the encrypted vault is about to take the place
                // of this copy, which is deleted rather than just written over
                persist_unlocked_vault_raw(&vault_path, uv)?;
                return Ok(RemoteMergeOutcome {
                    report: stats.into_report(vault_id, source),
                    should_upload: true,
                    replace_remote: true,
                });
            }
            ForeignPayload::OpenCopyOfEncryptedVault => {
                return Err(VaultError::Invalid(
                    crate::i18n::tr(
                        "Sincronização bloqueada: a cópia deste cofre na nuvem está sem criptografia e pode ter sido adulterada. Seus dados locais não foram alterados. Confira a pasta na nuvem, apague o vault.snote de lá e sincronize de novo.",
                        "Sync blocked: the cloud copy of this vault is not encrypted and may have been tampered with. Your local data was not changed. Check the cloud folder, delete its vault.snote and sync again.",
                    )
                    .into(),
                ));
            }
            ForeignPayload::EncryptedElsewhere => {
                return Err(VaultError::Invalid(
                    crate::i18n::tr(
                        "Este cofre foi criptografado em outro dispositivo. Remova-o da lista neste dispositivo (sem apagar os arquivos da nuvem) e importe-o novamente da nuvem com a senha.",
                        "This vault was encrypted on another device. Remove it from the list on this device (without deleting the cloud files) and import it from the cloud again with the password.",
                    )
                    .into(),
                ));
            }
            ForeignPayload::TooNew => return Err(too_new_error()),
            ForeignPayload::Unreadable => {
                return Err(VaultError::Crypto(CryptoError::DecryptionFailed));
            }
        };

        let stats = merge_foreign_copy(uv, &remote_env, &remote_payload);
        let should_upload =
            stats.local_had_newer || stats.conflicts_created > 0;
        if should_upload || stats.local_changed {
            persist_unlocked_vault_raw(&vault_path, uv)?;
        }
        remove_dead_blobs(&vault_path, &uv.payload, &stats.freed_blobs);
        self.remember_retirement(vault_id);

        Ok(RemoteMergeOutcome {
            report: stats.into_report(vault_id, source),
            should_upload,
            replace_remote: false,
        })
    }

    /// Called once `link` holds the encrypted vault: from here on, unencrypted copies coming
    /// from it are refused.
    pub fn clear_accept_open_remote(
        &mut self,
        vault_id: &str,
        link: SyncLink,
    ) -> Result<(), VaultError> {
        if let Some(entry) = self.registry.vaults.iter_mut().find(|v| v.id == vault_id) {
            let flag = match link {
                SyncLink::Cloud => Some(&mut entry.accept_open_remote),
                SyncLink::Lan => entry.lan_sync.as_mut().map(|l| &mut l.accept_open_remote),
            };
            if let Some(flag) = flag.filter(|f| **f) {
                *flag = false;
                self.save_registry()?;
            }
        }
        Ok(())
    }

    /// Links the vault to a paired computer (`Some`) or ends that link (`None`).
    pub fn set_lan_sync(
        &mut self,
        vault_id: &str,
        config: Option<LanSyncConfig>,
    ) -> Result<VaultSummary, VaultError> {
        let entry = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;
        entry.lan_sync = config;
        self.save_registry()?;
        self.list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
    }

    /// Changes the vault's link to a computer in place. Does nothing if, meanwhile, the vault
    /// was unlinked or linked to another computer.
    pub fn update_lan_sync(
        &mut self,
        vault_id: &str,
        peer_id: &str,
        update: impl FnOnce(&mut LanSyncConfig),
    ) -> Result<(), VaultError> {
        let linked = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .and_then(|v| v.lan_sync.as_mut())
            .filter(|c| c.peer_id == peer_id);
        if let Some(cfg) = linked {
            update(cfg);
            self.save_registry()?;
        }
        Ok(())
    }

    /// Everything the cloud sync needs to decide, blob by blob, what may be sent, kept or removed.
    pub fn blob_sync_policy(&self, vault_id: &str) -> Result<BlobSyncPolicy, VaultError> {
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        Ok(BlobSyncPolicy {
            encrypted: uv.envelope.encrypted,
            dek: uv.dek.clone(),
            dead: dead_blob_hashes(&uv.payload),
        })
    }

    pub fn lock_vault(&mut self, vault_id: &str) {
        // Keep passwordless vaults unlocked only if desired; explicit lock removes DEK from RAM
        self.unlocked.remove(vault_id);
    }

    /// The vaults `lock_all_encrypted_vaults` would lock now: encrypted and unlocked.
    pub fn unlocked_encrypted_vault_ids(&self) -> Vec<String> {
        self.registry
            .vaults
            .iter()
            .filter(|v| v.encrypted && self.unlocked.contains_key(&v.id))
            .map(|v| v.id.clone())
            .collect()
    }

    pub fn lock_all_encrypted_vaults(&mut self) -> Vec<String> {
        let encrypted_ids: Vec<String> = self
            .registry
            .vaults
            .iter()
            .filter(|v| v.encrypted)
            .map(|v| v.id.clone())
            .collect();
        for id in &encrypted_ids {
            self.unlocked.remove(id);
        }
        encrypted_ids
    }

    pub fn get_notes(&self, vault_id: &str) -> Result<Vec<Note>, VaultError> {
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        Ok(uv.payload.notes.clone())
    }

    pub fn get_note(&self, vault_id: &str, note_id: &str) -> Result<Note, VaultError> {
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        uv.payload
            .notes
            .iter()
            .find(|n| n.id == note_id)
            .cloned()
            .ok_or_else(|| VaultError::NotFound(crate::trf!("Nota {}", "Note {}", note_id)))
    }

    pub fn find_unlocked_vault_for_quick_note(&self) -> Option<String> {
        if let Some(active) = &self.registry.active_vault_id {
            if self.unlocked.contains_key(active) {
                return Some(active.clone());
            }
        }
        self.registry
            .vaults
            .iter()
            .find(|v| self.unlocked.contains_key(&v.id))
            .map(|v| v.id.clone())
    }

    pub fn create_quick_note(&mut self, vault_id: &str) -> Result<Note, VaultError> {
        let now = Utc::now().to_rfc3339();
        let note = Note {
            id: Uuid::new_v4().to_string(),
            title: String::new(),
            content_html: String::new(),
            plain_text: String::new(),
            color: "yellow".to_string(),
            tags: vec![],
            pinned: false,
            archived: false,
            deleted_at: None,
            attachments: vec![],
            created_at: now.clone(),
            updated_at: now,
            revision: 0,
            sort_order: None,
            edits: Default::default(),
            layout_at: None,
        };
        self.save_note(vault_id, note)
    }

    pub fn save_note(&mut self, vault_id: &str, mut note: Note) -> Result<Note, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let device = self.device_id();
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let before = uv.before_change();

        let now = Utc::now().to_rfc3339();
        // Attachments taken out of the note: their files go once no note uses them
        let mut removed_hashes: Vec<String> = Vec::new();
        note.updated_at = now.clone();
        if note.id.trim().is_empty() {
            note.id = Uuid::new_v4().to_string();
        }
        if note.created_at.trim().is_empty() {
            note.created_at = now.clone();
        }

        if let Some(existing) = uv.payload.notes.iter_mut().find(|n| n.id == note.id) {
            if note.sort_order.is_none() {
                note.sort_order = existing.sort_order;
            }
            // The window only knows the note it loaded: version data always comes from here
            note.layout_at = if note.pinned != existing.pinned
                || note.sort_order != existing.sort_order
            {
                Some(now.clone())
            } else {
                existing.layout_at.clone()
            };
            note.edits = edit_vector(existing);
            removed_hashes = existing
                .attachments
                .iter()
                .filter(|old| !note.attachments.iter().any(|a| a.hash == old.hash))
                .map(|old| old.hash.clone())
                .collect();
            if same_content(existing, &note) {
                // Pinning from the card, or a save with nothing new in it: layout only, like
                // dragging. Counting it as an edit of the content would make it clash with a
                // text edit made meanwhile on another device and leave a conflict copy. The
                // revision stays too, so that text arriving from that device is still newer for
                // an editor or post-it open here; the board takes an equal revision.
                note.updated_at = existing.updated_at.clone();
                note.revision = existing.revision;
            } else {
                *note.edits.entry(device).or_default() += 1;
                note.revision = existing.revision.saturating_add(1);
            }
            *existing = note.clone();
        } else if uv.payload.deleted_notes.iter().any(|t| t.id == note.id) {
            // Late autosave from a window that was still showing a permanently deleted note
            return Err(VaultError::NotFound(crate::trf!("Nota {}", "Note {}", note.id)));
        } else {
            if note.sort_order.is_none() {
                if let Some(min_order) = uv.payload.notes.iter().filter_map(|n| n.sort_order).min()
                {
                    note.sort_order = Some(min_order - 1);
                }
            }
            note.revision = 1;
            note.edits = BTreeMap::from([(device, 1)]);
            note.layout_at = None;
            uv.payload.notes.insert(0, note.clone());
        }

        if !removed_hashes.is_empty() {
            let removed: Vec<RemovedAttachment> = removed_hashes
                .iter()
                .map(|hash| RemovedAttachment {
                    hash: hash.clone(),
                    removed_at: now.clone(),
                })
                .collect();
            uv.payload.removed_attachments =
                merge_removed_attachments(&uv.payload.removed_attachments, &removed);
        }
        uv.payload.updated_at = now;
        persist_or_undo(&vault_path, uv, before)?;
        remove_dead_blobs(&vault_path, &uv.payload, &removed_hashes);
        Ok(note)
    }

    pub fn reorder_notes(
        &mut self,
        vault_id: &str,
        ordered_ids: Vec<String>,
        pin_change: Option<(String, bool)>,
    ) -> Result<Vec<Note>, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let before = uv.before_change();

        let mut changed = false;
        // Pinning and ordering are layout: they get their own timestamp and leave the content
        // version alone, otherwise dragging cards would beat a newer edit made elsewhere.
        let now = Utc::now().to_rfc3339();

        if let Some((ref target_id, new_pinned)) = pin_change {
            if let Some(note) = uv.payload.notes.iter_mut().find(|n| &n.id == target_id) {
                if note.pinned != new_pinned {
                    note.pinned = new_pinned;
                    note.layout_at = Some(now.clone());
                    changed = true;
                }
            }
        }

        // Deduplicate requested IDs and keep only those present in the vault
        let mut seen = std::collections::HashSet::new();
        let mut valid_ids: Vec<String> = Vec::new();
        for id in ordered_ids {
            if seen.insert(id.clone()) && uv.payload.notes.iter().any(|n| n.id == id) {
                valid_ids.push(id);
            }
        }

        if !valid_ids.is_empty() {
            let valid_set: std::collections::HashSet<&str> =
                valid_ids.iter().map(|s| s.as_str()).collect();
            let slots: Vec<usize> = uv
                .payload
                .notes
                .iter()
                .enumerate()
                .filter_map(|(idx, n)| valid_set.contains(n.id.as_str()).then_some(idx))
                .collect();

            if slots.len() == valid_ids.len() {
                let mut by_id: HashMap<String, Note> = HashMap::with_capacity(valid_ids.len());
                for &slot_idx in &slots {
                    let n = uv.payload.notes[slot_idx].clone();
                    by_id.insert(n.id.clone(), n);
                }
                for (slot_idx, id) in slots.into_iter().zip(valid_ids.into_iter()) {
                    if uv.payload.notes[slot_idx].id != id {
                        changed = true;
                    }
                    if let Some(note) = by_id.remove(&id) {
                        uv.payload.notes[slot_idx] = note;
                    }
                }
            }
        }

        if changed {
            for (idx, note) in uv.payload.notes.iter_mut().enumerate() {
                let next_order = Some(idx as i64);
                if note.sort_order != next_order {
                    note.sort_order = next_order;
                    note.layout_at = Some(now.clone());
                }
            }
            uv.payload.updated_at = now;
            persist_or_undo(&vault_path, uv, before)?;
        }

        Ok(uv.payload.notes.clone())
    }

    pub fn delete_note_permanently(
        &mut self,
        vault_id: &str,
        note_id: &str,
    ) -> Result<(), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;

        let before = uv.before_change();
        let freed = bury_notes(&mut uv.payload, |n| n.id == note_id);
        persist_or_undo(&vault_path, uv, before)?;
        remove_dead_blobs(&vault_path, &uv.payload, &freed);
        Ok(())
    }

    pub fn empty_trash(&mut self, vault_id: &str) -> Result<(), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;

        let before = uv.before_change();
        let freed = bury_notes(&mut uv.payload, |n| n.deleted_at.is_some());
        persist_or_undo(&vault_path, uv, before)?;
        remove_dead_blobs(&vault_path, &uv.payload, &freed);
        Ok(())
    }

    pub fn save_blob(
        &self,
        vault_id: &str,
        filename: String,
        mime_type: String,
        data_b64: String,
    ) -> Result<AttachmentMeta, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;

        let raw_bytes = B64
            .decode(data_b64.trim())
            .map_err(|e| VaultError::Invalid(crate::trf!("Base64 inválido: {}", "Invalid Base64: {}", e)))?;

        let hash = sha256_hex(&raw_bytes);
        let blobs_dir = vault_path.join(BLOBS_DIRNAME);
        fs::create_dir_all(&blobs_dir)?;
        let blob_file = blobs_dir.join(format!("{}.sblob", hash));

        if !blob_file.exists() {
            let to_write = match &uv.dek {
                Some(dek) => encrypt_blob(dek, &raw_bytes)?,
                None => raw_bytes.clone(),
            };
            atomic_write(&blob_file, &to_write)?;
        }

        let is_image = mime_type.starts_with("image/");
        Ok(AttachmentMeta {
            id: Uuid::new_v4().to_string(),
            hash,
            filename,
            mime_type,
            size: raw_bytes.len() as u64,
            is_image,
            created_at: Utc::now().to_rfc3339(),
        })
    }

    pub fn read_blob_b64(&self, vault_id: &str, hash: &str) -> Result<String, VaultError> {
        Ok(B64.encode(self.read_blob_bytes(vault_id, hash)?))
    }

    pub fn read_blob_bytes(&self, vault_id: &str, hash: &str) -> Result<Vec<u8>, VaultError> {
        // Basic path-traversal guard: hash must be hex only
        if !hash.chars().all(|c| c.is_ascii_hexdigit()) || hash.len() < 16 {
            return Err(VaultError::Invalid(crate::i18n::tr("Hash de anexo inválido.", "Invalid attachment hash.").into()));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        let blob_file = vault_path.join(BLOBS_DIRNAME).join(format!("{}.sblob", hash));
        let raw = fs::read(&blob_file)?;

        let plain = match &uv.dek {
            Some(dek) => decrypt_blob(dek, &raw)?,
            None => raw,
        };
        // The name is the SHA-256 of the content. Encryption alone does not tie a file to its
        // name: whoever writes to the folder could put one attachment in the place of another.
        if !sha256_hex(&plain).eq_ignore_ascii_case(hash) {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este anexo não confere com o que foi guardado: o arquivo dele na pasta do cofre foi trocado ou está danificado.",
                    "This attachment is not what was stored: its file in the vault's folder was replaced or is damaged.",
                )
                .into(),
            ));
        }
        Ok(plain)
    }

    /// Shorthand for the tests: encrypts an open vault with a password.
    #[cfg(test)]
    pub fn enable_encryption(
        &mut self,
        vault_id: &str,
        password: String,
    ) -> Result<String, VaultError> {
        self.enable_encryption_protected(vault_id, NewVaultProtection::Password(password))
    }

    /// Encrypts an open vault. With `RecoveryKeyOnly` it gets no password: the user then adds
    /// a security key, Windows Hello or a keyfile, as after creating a vault that way.
    pub fn enable_encryption_protected(
        &mut self,
        vault_id: &str,
        protection: NewVaultProtection,
    ) -> Result<String, VaultError> {
        let password = match protection {
            NewVaultProtection::Open => {
                return Err(VaultError::Invalid(crate::i18n::tr("Escolha como proteger o cofre.", "Choose how to protect the vault.").into()))
            }
            NewVaultProtection::Password(pwd) => {
                if pwd.len() < 4 {
                    return Err(VaultError::Invalid(
                        crate::i18n::tr("A senha-mestra deve ter pelo menos 4 caracteres.", "The master password must have at least 4 characters.").into(),
                    ));
                }
                Some(pwd)
            }
            NewVaultProtection::RecoveryKeyOnly => None,
        };
        let vault_path = self.get_vault_path(vault_id)?;
        let own_copy = self.own_copy_path(vault_id);
        // Last chance to merge pending unencrypted edits: after this point they are refused.
        self.sync_external_disk_change(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        if uv.envelope.encrypted {
            return Err(VaultError::Invalid(crate::i18n::tr("Este cofre já está criptografado.", "This vault is already encrypted.").into()));
        }

        let dek = Dek::generate();
        let pass_slot = password
            .map(|pwd| {
                create_key_slot(&dek, &pwd, KeySlotKind::Password, crate::i18n::tr("Senha Mestra", "Master password").to_string())
            })
            .transpose()?;
        let rec_key = generate_recovery_key();
        let rec_slot = create_key_slot(
            &dek,
            &rec_key,
            KeySlotKind::RecoveryKey,
            crate::i18n::tr("Chave de Recuperação", "Recovery Key").to_string(),
        )?;

        // The key goes to the vault file before anything is encrypted with it: an attachment
        // encrypted with a key that was never saved could not be read again by anyone.
        let before = uv.before_change();
        uv.envelope.encrypted = true;
        uv.envelope.key_slots = pass_slot.into_iter().chain([rec_slot]).collect();
        uv.envelope.plaintext_payload = None;
        uv.dek = Some(dek.clone());
        // From now on this device keeps its own copy of the file: written by the same save
        uv.own_copy = own_copy;
        if let Err(e) = persist_or_undo(&vault_path, uv, before) {
            uv.envelope.encrypted = false;
            uv.dek = None;
            uv.own_copy = None;
            return Err(e);
        }
        let envelope_id = uv.envelope.vault_id.clone();

        // From here on the vault is encrypted and the user needs the recovery key to be shown:
        // nothing below may make this call fail.
        if let Some(reg) = self.registry.vaults.iter_mut().find(|v| v.id == vault_id) {
            reg.encrypted = true;
            reg.accept_open_remote = reg.cloud_sync.is_some();
            if let Some(lan) = reg.lan_sync.as_mut() {
                lan.accept_open_remote = true;
            }
        }
        // If this fails the list is saved by whatever changes it next, and unlocking sees in the
        // file itself that the vault is encrypted
        let _ = self.save_registry();
        // What cannot be encrypted now (or is left by a crash) is encrypted at the next unlock
        encrypt_open_attachments(&vault_path.join(BLOBS_DIRNAME), &dek, true);
        remove_open_merged_copies(&vault_path, &envelope_id);
        Ok(rec_key)
    }

    pub fn change_password(
        &mut self,
        vault_id: &str,
        new_password: String,
    ) -> Result<(), VaultError> {
        if new_password.len() < 4 {
            return Err(VaultError::Invalid(
                crate::i18n::tr("A nova senha deve ter pelo menos 4 caracteres.", "The new password must have at least 4 characters.").into(),
            ));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let dek = uv
            .dek
            .as_ref()
            .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Cofre não é criptografado.", "The vault is not encrypted.").into()))?;

        let new_slot = create_key_slot(
            dek,
            &new_password,
            KeySlotKind::Password,
            crate::i18n::tr("Senha Mestra", "Master password").to_string(),
        )?;

        let before = uv.before_change();
        // Replace existing password slot(s) while preserving RecoveryKey and future hardware slots
        let (old, mut kept): (Vec<KeySlot>, Vec<KeySlot>) =
            std::mem::take(&mut uv.envelope.key_slots)
                .into_iter()
                .partition(|s| s.kind == KeySlotKind::Password);
        revoke_key_slots(&mut uv.payload, old.iter().map(|s| s.id.as_str()));
        kept.insert(0, new_slot);
        uv.envelope.key_slots = kept;

        persist_or_undo(&vault_path, uv, before)?;
        Ok(())
    }

    /// Replaces the Recovery Key: the new one is returned to be shown once, and the old one
    /// is revoked, so a copy of it found later no longer opens the vault.
    pub fn regenerate_recovery_key(&mut self, vault_id: &str) -> Result<String, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let dek = uv
            .dek
            .as_ref()
            .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Cofre não é criptografado.", "The vault is not encrypted.").into()))?;

        let rec_key = generate_recovery_key();
        let new_slot = create_key_slot(
            dek,
            &rec_key,
            KeySlotKind::RecoveryKey,
            crate::i18n::tr("Chave de Recuperação", "Recovery Key").to_string(),
        )?;

        let before = uv.before_change();
        let (old, mut kept): (Vec<KeySlot>, Vec<KeySlot>) =
            std::mem::take(&mut uv.envelope.key_slots)
                .into_iter()
                .partition(|s| s.kind == KeySlotKind::RecoveryKey);
        revoke_key_slots(&mut uv.payload, old.iter().map(|s| s.id.as_str()));
        kept.push(new_slot);
        uv.envelope.key_slots = kept;

        persist_or_undo(&vault_path, uv, before)?;
        Ok(rec_key)
    }

    /// Replaces the vault's data key in the only way that also shuts out whoever holds an old
    /// password and an old copy of the vault: a new vault with a new key is created next to this
    /// one, the notes and attachments are copied into it (each attachment decrypted, checked
    /// against its name and encrypted again), and this vault is retired. Nothing of this vault
    /// is deleted: the user checks the new one first.
    ///
    /// None of the ways to open this vault is carried over, because whoever held one of them
    /// holds the old key. The new vault starts with the password given (or none) and a new
    /// Recovery Key, returned to be shown once. The same password is refused.
    ///
    /// Attachments that are missing here or damaged stop everything, unless
    /// `allow_missing_attachments`: the answer then lists them and nothing was created.
    pub fn replace_vault_key(
        &mut self,
        vault_id: &str,
        protection: NewVaultProtection,
        allow_missing_attachments: bool,
    ) -> Result<ReplaceVaultKeyResponse, VaultError> {
        let password = match protection {
            NewVaultProtection::Open => {
                return Err(VaultError::Invalid(
                    crate::i18n::tr("Escolha como proteger o cofre novo.", "Choose how to protect the new vault.").into(),
                ))
            }
            NewVaultProtection::Password(pwd) => {
                if pwd.len() < 4 {
                    return Err(VaultError::Invalid(
                        crate::i18n::tr("A senha-mestra deve ter pelo menos 4 caracteres.", "The master password must have at least 4 characters.").into(),
                    ));
                }
                Some(pwd)
            }
            NewVaultProtection::RecoveryKeyOnly => None,
        };
        let old_dir = self.get_vault_path(vault_id)?;
        // What another program left in the folder is part of what gets copied
        self.sync_external_disk_change(vault_id)?;
        let old_name = self
            .get_vault_entry(vault_id)
            .map(|v| v.name)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;

        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        ensure_not_retired(uv)?;
        let old_dek = uv.dek.clone().ok_or_else(|| {
            VaultError::Invalid(
                crate::i18n::tr(
                    "Este cofre não é criptografado: não há chave para trocar.",
                    "This vault is not encrypted: there is no key to replace.",
                )
                .into(),
            )
        })?;
        if let Some(pwd) = &password {
            let password_slots = uv
                .envelope
                .key_slots
                .iter()
                .filter(|s| s.kind == KeySlotKind::Password);
            if unlock_order(password_slots)
                .into_iter()
                .any(|slot| try_unwrap_key_slot(slot, pwd).is_ok())
            {
                return Err(VaultError::Invalid(
                    crate::i18n::tr(
                        "A senha nova é igual à atual. Quem conhece a senha atual abriria também o cofre novo: escolha outra.",
                        "The new password is the same as the current one. Whoever knows the current password would open the new vault too: choose another.",
                    )
                    .into(),
                ));
            }
        }
        let notes = uv.payload.notes.clone();

        let new_id = Uuid::new_v4().to_string();
        let new_dir = replacement_dir(&old_dir);
        let written = write_replacement_vault(
            (&old_dir, &old_dek),
            &new_dir,
            &new_id,
            notes,
            password.as_deref(),
            allow_missing_attachments,
        );
        let new_vault = match written {
            Ok(Ok(new_vault)) => new_vault,
            Ok(Err(broken_attachments)) => {
                let _ = delete_vault_files_on_disk(&new_dir);
                return Ok(ReplaceVaultKeyResponse {
                    summary: None,
                    recovery_key: None,
                    old_vault_name: None,
                    attachments_copied: 0,
                    broken_attachments,
                });
            }
            Err(e) => {
                let _ = delete_vault_files_on_disk(&new_dir);
                return Err(e);
            }
        };
        let ReplacementVault {
            unlocked: mut new_unlocked,
            recovery_key,
            attachments_copied,
            broken_attachments,
        } = new_vault;
        new_unlocked.own_copy = self.own_copy_path(&new_id);
        write_own_copy(&new_unlocked);

        // The new vault takes the name and the post-its; the old one stays listed, marked
        let registry_before = self.registry.clone();
        let old_listed_name = format!("{} ({})", old_name, crate::i18n::tr("antigo", "old"));
        self.registry.vaults.push(VaultRegistryEntry::new(
            new_id.clone(),
            old_name,
            new_dir.to_string_lossy().to_string(),
            true,
        ));
        for old in self.registry.vaults.iter_mut().filter(|v| v.id == vault_id) {
            old.name = old_listed_name.clone();
            old.retired = true;
            old.replaced_by = Some(new_id.clone());
        }
        for sticky in self
            .registry
            .sticky_windows
            .iter_mut()
            .filter(|s| s.vault_id == vault_id)
        {
            sticky.vault_id = new_id.clone();
        }
        self.registry.active_vault_id = Some(new_id.clone());
        self.unlocked.insert(new_id.clone(), new_unlocked);

        // The list is saved first: should the app stop right after, both vaults are there and
        // the old one still works. Only then is the old vault marked, on disk, as replaced.
        let retired = self.save_registry().and_then(|_| {
            let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
            let now = Utc::now().to_rfc3339();
            uv.payload.retired = Some(RetiredVault {
                retired_at: now.clone(),
                replaced_by: Some(new_id.clone()),
            });
            uv.payload.updated_at = now;
            persist_unlocked_vault(&old_dir, uv)
        });
        if let Err(e) = retired {
            if let Some(uv) = self.unlocked.get_mut(vault_id) {
                uv.payload.retired = None;
            }
            self.unlocked.remove(&new_id);
            self.forget_own_copy(&new_id);
            self.registry = registry_before;
            let _ = self.save_registry();
            let _ = delete_vault_files_on_disk(&new_dir);
            return Err(e);
        }

        let summary = self
            .list_vaults()
            .into_iter()
            .find(|v| v.id == new_id)
            .ok_or_else(|| VaultError::NotFound(new_id.clone()))?;
        Ok(ReplaceVaultKeyResponse {
            summary: Some(summary),
            recovery_key: Some(recovery_key),
            old_vault_name: Some(old_listed_name),
            attachments_copied,
            broken_attachments,
        })
    }

    pub fn update_settings(&mut self, settings: AppSettings) -> Result<AppSettings, VaultError> {
        self.registry.settings = settings.clone();
        self.save_registry()?;
        Ok(settings)
    }

    pub fn get_sticky_state(&self, note_id: &str) -> Option<StickyWindowState> {
        self.registry
            .sticky_windows
            .iter()
            .find(|s| s.note_id == note_id)
            .cloned()
    }

    pub fn upsert_sticky_state(
        &mut self,
        state: StickyWindowState,
    ) -> Result<StickyWindowState, VaultError> {
        if let Some(existing) = self
            .registry
            .sticky_windows
            .iter_mut()
            .find(|s| s.note_id == state.note_id)
        {
            *existing = state.clone();
        } else {
            self.registry.sticky_windows.push(state.clone());
        }
        self.save_registry()?;
        Ok(state)
    }

    pub fn set_sticky_open_flag(&mut self, note_id: &str, is_open: bool) -> Result<(), VaultError> {
        if let Some(existing) = self
            .registry
            .sticky_windows
            .iter_mut()
            .find(|s| s.note_id == note_id)
        {
            existing.is_open = is_open;
            self.save_registry()?;
        }
        Ok(())
    }

    pub fn remove_sticky_state(&mut self, note_id: &str) -> Result<(), VaultError> {
        let before = self.registry.sticky_windows.len();
        self.registry.sticky_windows.retain(|s| s.note_id != note_id);
        if self.registry.sticky_windows.len() != before {
            self.save_registry()?;
        }
        Ok(())
    }

    pub fn open_stickies_for_vault(&self, vault_id: &str) -> Vec<StickyWindowState> {
        let Some(uv) = self.unlocked.get(vault_id) else {
            return vec![];
        };
        self.registry
            .sticky_windows
            .iter()
            .filter(|s| {
                s.is_open
                    && s.vault_id == vault_id
                    && uv
                        .payload
                        .notes
                        .iter()
                        .any(|n| n.id == s.note_id && n.deleted_at.is_none())
            })
            .cloned()
            .collect()
    }

    pub fn open_stickies_for_unlocked_vaults(&self) -> Vec<StickyWindowState> {
        self.registry
            .sticky_windows
            .iter()
            .filter(|s| {
                s.is_open
                    && self
                        .unlocked
                        .get(&s.vault_id)
                        .map(|uv| {
                            uv.payload
                                .notes
                                .iter()
                                .any(|n| n.id == s.note_id && n.deleted_at.is_none())
                        })
                        .unwrap_or(false)
            })
            .cloned()
            .collect()
    }

    fn get_vault_path(&self, vault_id: &str) -> Result<PathBuf, VaultError> {
        self.registry
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| PathBuf::from(&v.path))
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
    }
}

#[derive(Debug, Clone, Default)]
pub struct MergeStats {
    pub notes_added: usize,
    pub notes_updated: usize,
    pub conflicts_created: usize,
    /// Notes that existed locally and were permanently deleted on another device.
    pub removed_note_ids: Vec<String>,
    /// Local state holds something the other copy lacks, so it must be written / uploaded.
    pub local_had_newer: bool,
    /// Local state differs from what it was before the merge.
    pub local_changed: bool,
    /// Attachments of deleted notes learned in this merge (candidates for removal).
    pub freed_blobs: Vec<String>,
    /// This merge is how this device learned that the vault was replaced by a new one.
    pub became_retired: bool,
}

impl MergeStats {
    fn absorb(&mut self, other: MergeStats) {
        self.notes_added += other.notes_added;
        self.notes_updated += other.notes_updated;
        self.conflicts_created += other.conflicts_created;
        self.removed_note_ids.extend(other.removed_note_ids);
        self.local_had_newer |= other.local_had_newer;
        self.local_changed |= other.local_changed;
        self.freed_blobs.extend(other.freed_blobs);
        self.became_retired |= other.became_retired;
    }

    fn into_report(self, vault_id: &str, source: &str) -> SyncMergeReport {
        SyncMergeReport {
            vault_id: vault_id.to_string(),
            source: source.to_string(),
            notes_added: self.notes_added,
            notes_updated: self.notes_updated,
            conflicts_created: self.conflicts_created,
            removed_note_ids: self.removed_note_ids,
            became_retired: self.became_retired,
            synced_at: Utc::now().to_rfc3339(),
        }
    }
}

/// True when RFC 3339 timestamp `a` is strictly later than `b`.
fn is_later(a: &str, b: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(a),
        chrono::DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(a), Ok(b)) => a > b,
        _ => a > b,
    }
}

/// Union of two tombstone lists, in a canonical order so equal sets compare equal.
fn merge_tombstones(a: &[NoteTombstone], b: &[NoteTombstone]) -> Vec<NoteTombstone> {
    let mut by_id: HashMap<&str, NoteTombstone> = HashMap::new();
    for t in a.iter().chain(b) {
        match by_id.get_mut(t.id.as_str()) {
            None => {
                by_id.insert(&t.id, t.clone());
            }
            Some(known) => {
                if is_later(&t.deleted_at, &known.deleted_at) {
                    known.deleted_at = t.deleted_at.clone();
                }
                known.blob_hashes.extend(t.blob_hashes.iter().cloned());
            }
        }
    }
    let mut out: Vec<NoteTombstone> = by_id.into_values().collect();
    for t in &mut out {
        t.blob_hashes.sort();
        t.blob_hashes.dedup();
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// A vault replaced on either side stays replaced: no copy can bring it back into use. If two
/// devices each replaced it, both keep the earlier mark, so that they end up with the same one.
fn merge_retired(a: &Option<RetiredVault>, b: &Option<RetiredVault>) -> Option<RetiredVault> {
    match (a, b) {
        (Some(x), Some(y)) => {
            let x_first = if x.retired_at != y.retired_at {
                is_later(&y.retired_at, &x.retired_at)
            } else {
                x.replaced_by <= y.replaced_by
            };
            Some(if x_first { x.clone() } else { y.clone() })
        }
        (Some(x), None) | (None, Some(x)) => Some(x.clone()),
        (None, None) => None,
    }
}

/// A vault replaced by a new one with a new key (`VaultPayload::retired`) is kept only to be
/// read: whatever was written in it would be under the key someone else may hold.
fn ensure_not_retired(uv: &UnlockedVault) -> Result<(), VaultError> {
    if uv.payload.retired.is_none() {
        return Ok(());
    }
    Err(VaultError::Invalid(
        crate::i18n::tr(
            "Este cofre foi substituído por outro com chave nova e não aceita mais alterações. Use o cofre novo; se ele ainda não está neste aparelho, traga-o por Adicionar cofre.",
            "This vault was replaced by a new one with a new key and no longer takes changes. Use the new vault; if it is not on this device yet, bring it with Add vault.",
        )
        .into(),
    ))
}

/// Union of two revocation lists, in a canonical order so equal sets compare equal.
fn merge_revocations(a: &[RevokedKeySlot], b: &[RevokedKeySlot]) -> Vec<RevokedKeySlot> {
    let mut by_id: HashMap<&str, RevokedKeySlot> = HashMap::new();
    for r in a.iter().chain(b) {
        match by_id.get_mut(r.id.as_str()) {
            None => {
                by_id.insert(&r.id, r.clone());
            }
            Some(known) => {
                if is_later(&r.revoked_at, &known.revoked_at) {
                    known.revoked_at = r.revoked_at.clone();
                }
            }
        }
    }
    let mut out: Vec<RevokedKeySlot> = by_id.into_values().collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn revoke_key_slots<'a>(payload: &mut VaultPayload, ids: impl IntoIterator<Item = &'a str>) {
    let now = Utc::now().to_rfc3339();
    let new: Vec<RevokedKeySlot> = ids
        .into_iter()
        .map(|id| RevokedKeySlot {
            id: id.to_string(),
            revoked_at: now.clone(),
        })
        .collect();
    payload.revoked_key_slots = merge_revocations(&payload.revoked_key_slots, &new);
    payload.updated_at = now;
}

/// What a seal covers: every field of the slot, as this version serializes it.
pub fn slot_digest(slot: &KeySlot) -> String {
    sha256_hex(&serde_json::to_vec(slot).unwrap_or_default())
}

/// The manifest for `slots`, sorted by id. A slot whose content is the one already sealed
/// keeps its date; changed content is dated now. A slot never sealed before is dated by its
/// creation: either it has just been created, or it comes from a vault older than the
/// manifest, and then any version sealed since must win over it.
fn seal_key_slots(slots: &[KeySlot], previous: &[KeySlotSeal]) -> Vec<KeySlotSeal> {
    let now = Utc::now().to_rfc3339();
    let mut seals: Vec<KeySlotSeal> = slots
        .iter()
        .map(|slot| {
            let digest = slot_digest(slot);
            let sealed_at = match previous.iter().find(|p| p.id == slot.id) {
                Some(p) if p.digest == digest => p.sealed_at.clone(),
                Some(_) => now.clone(),
                None => slot.created_at.clone(),
            };
            KeySlotSeal {
                id: slot.id.clone(),
                digest,
                sealed_at,
            }
        })
        .collect();
    seals.sort_by(|a, b| a.id.cmp(&b.id));
    seals
}

/// Brings the manifest in line with the slots in memory, which are the genuine ones: they were
/// checked when the vault was unlocked or merged, or changed here since.
fn reseal_key_slots(uv: &mut UnlockedVault) {
    uv.payload.key_slot_seals = if uv.envelope.encrypted {
        seal_key_slots(&uv.envelope.key_slots, &uv.payload.key_slot_seals)
    } else {
        Vec::new()
    };
}

fn is_sealed(slot: &KeySlot, seals: &[KeySlotSeal]) -> bool {
    let digest = slot_digest(slot);
    seals.iter().any(|s| s.id == slot.id && s.digest == digest)
}

/// The slots of a file the payload vouches for, plus `trusted` (the one that opened it). A
/// payload with no manifest predates it: there is nothing to check its slots against.
fn sealed_key_slots(
    slots: Vec<KeySlot>,
    seals: &[KeySlotSeal],
    trusted: Option<&str>,
) -> Vec<KeySlot> {
    if seals.is_empty() {
        return slots;
    }
    slots
        .into_iter()
        .filter(|s| trusted == Some(s.id.as_str()) || is_sealed(s, seals))
        .collect()
}

/// Drops revoked slots. If two devices each revoked what the other one kept, nothing would be
/// left and the vault could never be opened again; the slot revoked last is then preserved.
fn live_key_slots(slots: Vec<KeySlot>, revoked: &[RevokedKeySlot]) -> Vec<KeySlot> {
    let revoked_at: HashMap<&str, &str> = revoked
        .iter()
        .map(|r| (r.id.as_str(), r.revoked_at.as_str()))
        .collect();
    let (dead, live): (Vec<KeySlot>, Vec<KeySlot>) = slots
        .into_iter()
        .partition(|s| revoked_at.contains_key(s.id.as_str()));
    if !live.is_empty() {
        return live;
    }
    dead.into_iter()
        .max_by(|a, b| {
            (revoked_at[a.id.as_str()], &a.id).cmp(&(revoked_at[b.id.as_str()], &b.id))
        })
        .into_iter()
        .collect()
}

/// Permanently deletes the matching notes, leaving tombstones behind.
/// Returns the attachment hashes they referenced.
fn bury_notes(payload: &mut VaultPayload, matches: impl Fn(&Note) -> bool) -> Vec<String> {
    let now = Utc::now().to_rfc3339();
    let (buried, kept): (Vec<Note>, Vec<Note>) = std::mem::take(&mut payload.notes)
        .into_iter()
        .partition(|n| matches(n));
    payload.notes = kept;

    let tombstones: Vec<NoteTombstone> = buried
        .iter()
        .map(|n| NoteTombstone {
            id: n.id.clone(),
            // Never earlier than the note itself, even if another device's clock runs ahead
            deleted_at: if is_later(&n.updated_at, &now) {
                n.updated_at.clone()
            } else {
                now.clone()
            },
            blob_hashes: n.attachments.iter().map(|a| a.hash.clone()).collect(),
        })
        .collect();
    let freed = tombstones
        .iter()
        .flat_map(|t| t.blob_hashes.iter().cloned())
        .collect();
    payload.deleted_notes = merge_tombstones(&payload.deleted_notes, &tombstones);
    payload.updated_at = now;
    freed
}

/// Attachments that belonged to deleted notes and are not used by any remaining note.
fn dead_blob_hashes(payload: &VaultPayload) -> HashSet<String> {
    let in_use: HashSet<&str> = payload
        .notes
        .iter()
        .flat_map(|n| n.attachments.iter().map(|a| a.hash.as_str()))
        .collect();
    payload
        .deleted_notes
        .iter()
        .flat_map(|t| t.blob_hashes.iter())
        .chain(payload.removed_attachments.iter().map(|r| &r.hash))
        .filter(|h| !in_use.contains(h.as_str()))
        .cloned()
        .collect()
}

/// Union of two lists of removed attachments, one entry per file (the latest removal), in a
/// canonical order so equal sets compare equal.
fn merge_removed_attachments(
    a: &[RemovedAttachment],
    b: &[RemovedAttachment],
) -> Vec<RemovedAttachment> {
    let mut by_hash: BTreeMap<&str, RemovedAttachment> = BTreeMap::new();
    for r in a.iter().chain(b) {
        match by_hash.get_mut(r.hash.as_str()) {
            None => {
                by_hash.insert(&r.hash, r.clone());
            }
            Some(known) => {
                if is_later(&r.removed_at, &known.removed_at) {
                    known.removed_at = r.removed_at.clone();
                }
            }
        }
    }
    by_hash.into_values().collect()
}

/// Encrypts, where they are, the attachments of an encrypted vault that are still unencrypted in
/// its folder. With `every`, all of them: right after encryption is enabled, when none is
/// encrypted yet. Otherwise only what a run that stopped halfway left behind: files without the
/// header of an encrypted attachment whose content is what their name says (anything else is
/// not ours to touch). Best effort: a file that cannot be read or written now stays for the
/// next unlock. Returns how many were encrypted.
pub(crate) fn encrypt_open_attachments(blobs_dir: &Path, dek: &Dek, every: bool) -> usize {
    let Ok(entries) = fs::read_dir(blobs_dir) else {
        return 0;
    };
    let mut encrypted = 0;
    for path in entries.flatten().map(|e| e.path()) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_safe_blob_file(name) {
            continue;
        }
        // Only the 8-byte header of each file is read unless it looks unencrypted
        if !every && has_blob_header(&path) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if !every && sha256_hex(&bytes) != name.trim_end_matches(".sblob") {
            continue;
        }
        let Ok(sealed) = encrypt_blob(dek, &bytes) else {
            continue;
        };
        if atomic_write(&path, &sealed).is_ok() {
            encrypted += 1;
        }
    }
    encrypted
}

fn has_blob_header(path: &Path) -> bool {
    let mut header = [0u8; BLOB_MAGIC.len()];
    fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut header))
        .is_ok_and(|_| &header == BLOB_MAGIC)
}

/// Removes from disk every attachment no note uses any more, whatever freed it. Run when the
/// vault is unlocked, before any attachment can be in the middle of being added: it catches
/// those left behind when the app closed between saving the vault and removing them.
fn remove_all_dead_blobs(vault_dir: &Path, payload: &VaultPayload) {
    let dead: Vec<String> = dead_blob_hashes(payload).into_iter().collect();
    remove_dead_blobs(vault_dir, payload, &dead);
}

/// Removes from disk those `candidates` that are really dead. Limited to hashes freed by the
/// current operation, so an attachment being re-added right now is not swept away.
fn remove_dead_blobs(vault_dir: &Path, payload: &VaultPayload, candidates: &[String]) {
    if candidates.is_empty() {
        return;
    }
    let dead = dead_blob_hashes(payload);
    let removed_at = removal_times(payload);
    for hash in candidates {
        let filename = format!("{}.sblob", hash);
        if !dead.contains(hash) || !is_safe_blob_file(&filename) {
            continue;
        }
        let path = vault_dir.join(BLOBS_DIRNAME).join(filename);
        // A file written after its removal is the same attachment added again, here or on a
        // device whose notes have not arrived yet: it stays
        let written = fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .map(chrono::DateTime::<Utc>::from);
        let removed = removed_at
            .get(hash)
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if let (Some(written), Some(removed)) = (written, removed) {
            if written > removed {
                continue;
            }
        }
        let _ = fs::remove_file(path);
    }
}

/// When each freed attachment was last let go of: its note deleted or itself taken out.
fn removal_times(payload: &VaultPayload) -> HashMap<String, String> {
    let mut times: HashMap<String, String> = HashMap::new();
    let freed = payload
        .deleted_notes
        .iter()
        .flat_map(|t| t.blob_hashes.iter().map(move |h| (h, &t.deleted_at)))
        .chain(payload.removed_attachments.iter().map(|r| (&r.hash, &r.removed_at)));
    for (hash, at) in freed {
        let later = times.get(hash).is_none_or(|known| is_later(at, known));
        if later {
            times.insert(hash.clone(), at.clone());
        }
    }
    times
}

/// The note's version vector. Notes last saved before vectors existed count as `revision`
/// edits by an unknown device, so they still compare correctly with newer copies.
fn edit_vector(note: &Note) -> BTreeMap<String, u64> {
    if note.edits.is_empty() {
        BTreeMap::from([(LEGACY_EDITS_KEY.to_string(), note.revision)])
    } else {
        note.edits.clone()
    }
}

fn vector_covers(a: &BTreeMap<String, u64>, b: &BTreeMap<String, u64>) -> bool {
    b.iter()
        .all(|(device, count)| a.get(device).copied().unwrap_or(0) >= *count)
}

/// Everything the user wrote. Pinning and ordering are compared apart (`same_layout`).
fn same_content(a: &Note, b: &Note) -> bool {
    a.title == b.title
        && a.content_html == b.content_html
        && a.color == b.color
        && a.tags == b.tags
        && a.archived == b.archived
        && a.deleted_at == b.deleted_at
        && a.attachments == b.attachments
}

fn same_layout(a: &Note, b: &Note) -> bool {
    a.pinned == b.pinned && a.sort_order == b.sort_order
}

fn content_digest(note: &Note) -> String {
    let hashes: Vec<&str> = note.attachments.iter().map(|a| a.hash.as_str()).collect();
    let parts = (
        &note.title,
        &note.content_html,
        &note.color,
        &note.tags,
        note.archived,
        &note.deleted_at,
        hashes,
    );
    sha256_hex(&serde_json::to_vec(&parts).unwrap_or_default())
}

fn note_digest(note: &Note) -> String {
    sha256_hex(&serde_json::to_vec(note).unwrap_or_default())
}

/// Copy of the version that lost a parallel edit. Deterministic on purpose: two devices that
/// resolve the same conflict must end up with one copy, not one each.
fn conflict_copy(loser: &Note) -> Note {
    let digest = sha256_hex(format!("anote-conflict|{}|{}", loser.id, content_digest(loser)).as_bytes());
    let id = format!(
        "{}-{}-{}-{}-{}",
        &digest[0..8],
        &digest[8..12],
        &digest[12..16],
        &digest[16..20],
        &digest[20..32]
    );
    // Same text in every language, or devices set to different languages would disagree
    let title = if loser.title.trim().is_empty() {
        "(Conflito/Conflict)".to_string()
    } else {
        format!("{} (Conflito/Conflict)", loser.title)
    };
    Note {
        id,
        title,
        pinned: false,
        sort_order: None,
        layout_at: None,
        revision: 1,
        edits: BTreeMap::new(),
        ..loser.clone()
    }
}

/// Merges two copies of the same note. Returns the note to keep and, when both sides were
/// edited in parallel with different results, a copy of the side that was not kept.
fn merge_note_versions(local: &Note, remote: &Note) -> (Note, Option<Note>) {
    let both_legacy = local.edits.is_empty() && remote.edits.is_empty();
    let (local_vec, remote_vec) = (edit_vector(local), edit_vector(remote));

    // `Some(true)`: local already contains every remote edit; `Some(false)`: the opposite;
    // `None`: same version on both sides, or edits made in parallel.
    let local_wins = if both_legacy {
        // Neither copy has a vector yet: only the old rule is available
        if local.revision != remote.revision {
            Some(local.revision > remote.revision)
        } else if local.updated_at != remote.updated_at {
            Some(is_later(&local.updated_at, &remote.updated_at))
        } else {
            None
        }
    } else {
        match (
            vector_covers(&local_vec, &remote_vec),
            vector_covers(&remote_vec, &local_vec),
        ) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    };

    let mut conflict = None;
    let local_is_base = match local_wins {
        Some(wins) => wins,
        // Same text on both sides: any choice is right, as long as every device makes the same
        // one. Otherwise each would keep its own copy and upload it forever.
        None if same_content(local, remote) => note_digest(local) >= note_digest(remote),
        None => {
            // Parallel edits: the later one stays in place, the other is kept as a copy
            let local_later = if local.updated_at != remote.updated_at {
                is_later(&local.updated_at, &remote.updated_at)
            } else {
                content_digest(local) > content_digest(remote)
            };
            conflict = Some(conflict_copy(if local_later { remote } else { local }));
            local_later
        }
    };
    // A revision counter alone cannot tell a newer copy from one edited in parallel: it still
    // says which one stays in place, but the other is kept as well, never dropped
    if both_legacy && conflict.is_none() && !same_content(local, remote) {
        conflict = Some(conflict_copy(if local_is_base { remote } else { local }));
    }
    let mut merged = if local_is_base { local.clone() } else { remote.clone() };

    merged.revision = local.revision.max(remote.revision);
    if !both_legacy {
        // Covers both sides, so the next merge sees this result as newer than either of them
        let mut vector = local_vec;
        for (device, count) in remote_vec {
            let entry = vector.entry(device).or_default();
            *entry = (*entry).max(count);
        }
        merged.edits = vector;
    }

    // Layout follows whoever changed it last, whatever happened to the text
    let layout_from = match (&local.layout_at, &remote.layout_at) {
        (Some(l), Some(r)) if l != r => Some(if is_later(l, r) { local } else { remote }),
        (Some(_), None) => Some(local),
        (None, Some(_)) => Some(remote),
        _ => None,
    };
    if let Some(source) = layout_from {
        merged.pinned = source.pinned;
        merged.sort_order = source.sort_order;
        merged.layout_at = source.layout_at.clone();
    }
    (merged, conflict)
}

/// Note-by-note merge helper with detailed statistics (used by folder watcher & cloud sync).
pub fn merge_payloads_detailed(
    local: &VaultPayload,
    remote: &VaultPayload,
) -> (VaultPayload, MergeStats) {
    let mut stats = MergeStats::default();

    let mut deleted_notes = merge_tombstones(&local.deleted_notes, &remote.deleted_notes);
    let removed_attachments =
        merge_removed_attachments(&local.removed_attachments, &remote.removed_attachments);
    let deleted_at: HashMap<String, String> = deleted_notes
        .iter()
        .map(|t| (t.id.clone(), t.deleted_at.clone()))
        .collect();
    // A note edited on another device *after* the deletion survives: the edit is newer.
    let is_deleted = |n: &Note| {
        deleted_at
            .get(&n.id)
            .is_some_and(|at| !is_later(&n.updated_at, at))
    };
    for note in local.notes.iter().chain(&remote.notes) {
        if is_deleted(note) {
            if let Some(t) = deleted_notes.iter_mut().find(|t| t.id == note.id) {
                t.blob_hashes
                    .extend(note.attachments.iter().map(|a| a.hash.clone()));
            }
        }
    }
    let deleted_notes = merge_tombstones(&deleted_notes, &[]);
    let revoked_key_slots =
        merge_revocations(&local.revoked_key_slots, &remote.revoked_key_slots);

    let mut by_id: HashMap<String, Note> = HashMap::new();
    for note in local.notes.iter().filter(|n| !is_deleted(n)) {
        by_id.insert(note.id.clone(), note.clone());
    }

    let mut seen_remote_ids: HashSet<String> = HashSet::new();
    let mut pending_conflicts: Vec<Note> = Vec::new();
    let mut notes_changed = false;

    for r_note in &remote.notes {
        if is_deleted(r_note) {
            stats.local_had_newer = true;
            continue;
        }
        seen_remote_ids.insert(r_note.id.clone());
        match by_id.get(&r_note.id) {
            None => {
                by_id.insert(r_note.id.clone(), r_note.clone());
                stats.notes_added += 1;
            }
            Some(l_note) => {
                let (merged, conflict) = merge_note_versions(l_note, r_note);
                if merged != *r_note {
                    stats.local_had_newer = true;
                }
                if merged != *l_note {
                    notes_changed = true;
                    if !same_content(&merged, l_note) || !same_layout(&merged, l_note) {
                        stats.notes_updated += 1;
                    }
                }
                by_id.insert(merged.id.clone(), merged);
                if let Some(copy) = conflict {
                    pending_conflicts.push(copy);
                }
            }
        }
    }

    // The version that lost a parallel edit is kept as a separate note. Its id is derived from
    // its content, so every device creates the very same copy instead of one each.
    for copy in pending_conflicts {
        if deleted_at.contains_key(&copy.id) || by_id.contains_key(&copy.id) {
            continue;
        }
        if !remote.notes.iter().any(|n| n.id == copy.id) {
            stats.local_had_newer = true;
        }
        stats.conflicts_created += 1;
        by_id.insert(copy.id.clone(), copy);
    }

    stats.removed_note_ids = local
        .notes
        .iter()
        .filter(|n| !by_id.contains_key(&n.id))
        .map(|n| n.id.clone())
        .collect();

    let retired = merge_retired(&local.retired, &remote.retired);
    stats.became_retired = local.retired.is_none() && retired.is_some();

    // Anything the local side knows and the remote copy lacks (notes, deletions, revocations)
    stats.local_had_newer |= by_id.keys().any(|id| {
        !seen_remote_ids.contains(id) && local.notes.iter().any(|n| &n.id == id)
    }) || deleted_notes != merge_tombstones(&remote.deleted_notes, &[])
        || removed_attachments != merge_removed_attachments(&remote.removed_attachments, &[])
        || revoked_key_slots != merge_revocations(&remote.revoked_key_slots, &[])
        || retired != remote.retired;

    stats.local_changed = notes_changed
        || stats.notes_added > 0
        || stats.notes_updated > 0
        || stats.conflicts_created > 0
        || !stats.removed_note_ids.is_empty()
        || deleted_notes != merge_tombstones(&local.deleted_notes, &[])
        || removed_attachments != merge_removed_attachments(&local.removed_attachments, &[])
        || revoked_key_slots != merge_revocations(&local.revoked_key_slots, &[])
        || retired != local.retired;

    let known_blobs: HashSet<&String> = local
        .deleted_notes
        .iter()
        .flat_map(|t| &t.blob_hashes)
        .collect();
    let known_removed: HashSet<&String> =
        local.removed_attachments.iter().map(|r| &r.hash).collect();
    stats.freed_blobs = deleted_notes
        .iter()
        .flat_map(|t| &t.blob_hashes)
        .filter(|h| !known_blobs.contains(h))
        .chain(
            removed_attachments
                .iter()
                .map(|r| &r.hash)
                .filter(|h| !known_removed.contains(h)),
        )
        .cloned()
        .collect();

    let mut notes: Vec<Note> = by_id.into_values().collect();
    notes.sort_by(|a, b| {
        match (a.sort_order, b.sort_order) {
            (Some(oa), Some(ob)) => oa.cmp(&ob).then_with(|| b.updated_at.cmp(&a.updated_at)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.updated_at.cmp(&a.updated_at),
        }
        // Without a last word the order of equal notes would differ from device to device
        .then_with(|| a.id.cmp(&b.id))
    });
    let mut payload = VaultPayload {
        version: VAULT_SCHEMA_VERSION,
        vault_id: local.vault_id.clone(),
        updated_at: Utc::now().to_rfc3339(),
        notes,
        deleted_notes,
        revoked_key_slots,
        // Settled together with the slots themselves, in `merge_foreign_copy`
        key_slot_seals: local.key_slot_seals.clone(),
        removed_attachments,
        retired,
    };
    payload.version = payload.schema_version();
    (payload, stats)
}

/// Merges an already authenticated external copy (notes, deletions and key slots) into `uv`.
fn merge_foreign_copy(
    uv: &mut UnlockedVault,
    other_env: &VaultFileEnvelope,
    other_payload: &VaultPayload,
) -> MergeStats {
    // Changes made here since the last save get their date before being compared
    reseal_key_slots(uv);
    let local_seals = uv.payload.key_slot_seals.clone();
    let (mut merged, mut stats) = merge_payloads_detailed(&uv.payload, other_payload);
    let (slots, seals) = merge_key_slots(
        (&uv.envelope.key_slots, &local_seals),
        (&other_env.key_slots, &other_payload.key_slot_seals),
        &merged.revoked_key_slots,
    );
    // Also true when the other copy has no manifest yet: ours has to reach it
    stats.local_had_newer |= seals != other_payload.key_slot_seals;
    stats.local_changed |= seals != local_seals;
    merged.key_slot_seals = seals;
    uv.payload = merged;
    uv.envelope.key_slots = slots;
    stats
}

/// Which of two genuine versions of the same slot to keep. Both open with the same secret, so
/// no choice can lock anyone out: the costlier derivation wins (a slot wrapped again must not
/// be undone by a device that still holds the old one), then the one sealed later (a rename).
fn newer_slot_version(a: (&KeySlot, &KeySlotSeal), b: (&KeySlot, &KeySlotSeal)) -> bool {
    let key = |(slot, seal): (&KeySlot, &KeySlotSeal)| (slot_kdf_cost(slot), seal.digest.clone());
    let (cost_a, digest_a) = key(a);
    let (cost_b, digest_b) = key(b);
    if cost_a != cost_b {
        return cost_a > cost_b;
    }
    if a.1.sealed_at != b.1.sealed_at {
        return is_later(&a.1.sealed_at, &b.1.sealed_at);
    }
    digest_a > digest_b
}

/// Merges the key slots of two copies of an encrypted vault, each given with its manifest.
///
/// Ours are genuine. The other copy's count only where its own payload, which we could
/// decrypt, vouches for them: a slot added or altered by someone without the vault key is
/// ignored, and so are all the slots of a copy that has no manifest.
fn merge_key_slots(
    (local_slots, local_seals): (&[KeySlot], &[KeySlotSeal]),
    (remote_slots, remote_seals): (&[KeySlot], &[KeySlotSeal]),
    revoked: &[RevokedKeySlot],
) -> (Vec<KeySlot>, Vec<KeySlotSeal>) {
    let seal_of = |slot: &KeySlot, seals: &[KeySlotSeal]| {
        let digest = slot_digest(slot);
        seals
            .iter()
            .find(|s| s.id == slot.id && s.digest == digest)
            .cloned()
    };
    let mut merged: Vec<(KeySlot, KeySlotSeal)> = local_slots
        .iter()
        .filter_map(|slot| Some((slot.clone(), seal_of(slot, local_seals)?)))
        .collect();

    for remote in remote_slots {
        let Some(remote_seal) = seal_of(remote, remote_seals) else {
            continue;
        };
        let Some(pos) = merged.iter().position(|(l, _)| l.id == remote.id) else {
            if merged.len() < MAX_KEY_SLOTS {
                merged.push((remote.clone(), remote_seal));
            }
            continue;
        };
        let (local, local_seal) = &mut merged[pos];
        if local_seal.digest == remote_seal.digest {
            // Same content sealed at different moments: both devices settle on one date
            if is_later(&local_seal.sealed_at, &remote_seal.sealed_at) {
                local_seal.sealed_at = remote_seal.sealed_at;
            }
        } else if newer_slot_version((remote, &remote_seal), (local, local_seal)) {
            *local = remote.clone();
            *local_seal = remote_seal;
        }
    }

    let live = live_key_slots(merged.iter().map(|(s, _)| s.clone()).collect(), revoked);
    let mut seals: Vec<KeySlotSeal> = merged
        .into_iter()
        .filter(|(slot, _)| live.iter().any(|l| l.id == slot.id))
        .map(|(_, seal)| seal)
        .collect();
    seals.sort_by(|a, b| a.id.cmp(&b.id));
    (live, seals)
}

fn parse_envelope(bytes: &[u8]) -> Option<VaultFileEnvelope> {
    serde_json::from_slice::<VaultFileEnvelope>(bytes)
        .ok()
        .filter(|env| env.format() == VaultFormat::Supported)
}

fn too_new_message() -> &'static str {
    crate::i18n::tr(
        "Este cofre foi gravado por uma versão mais nova do A Note. Atualize o aplicativo neste dispositivo para abrir ou sincronizar o cofre.",
        "This vault was saved by a newer version of A Note. Update the app on this device to open or sync the vault.",
    )
}

fn too_new_error() -> VaultError {
    VaultError::TooNew
}

/// Single gate through which any external copy of the vault (disk, conflict file, cloud) is read.
fn read_foreign_payload(env: &VaultFileEnvelope, uv: &UnlockedVault) -> ForeignPayload {
    match (&uv.dek, env.encrypted) {
        (Some(_), false) => ForeignPayload::OpenCopyOfEncryptedVault,
        (None, true) if env.vault_id == uv.envelope.vault_id => ForeignPayload::EncryptedElsewhere,
        (None, true) => ForeignPayload::Unreadable,
        (Some(dek), true) => match decrypt_envelope_payload(env, dek) {
            Ok(payload) => ForeignPayload::Readable(payload),
            Err(VaultError::TooNew) => ForeignPayload::TooNew,
            Err(_) => ForeignPayload::Unreadable,
        },
        (None, false) => match env.plaintext_payload.clone() {
            // The version at the top of the file may lag behind the one of the content
            Some(payload) if payload.version > VAULT_SCHEMA_MAX => ForeignPayload::TooNew,
            Some(payload) => ForeignPayload::Readable(payload),
            None => ForeignPayload::Unreadable,
        },
    }
}

/// Copies of the vault that the app refused and leaves in its folder. Unencrypted copies of an
/// encrypted vault: set aside by the app (`vault.snote.rejected-*`) or left by the program that
/// syncs the folder as a conflict copy (`vault (1).snote`); their notes are readable there. And
/// files this vault's key does not open, set aside instead of written over
/// (`vault.snote.unreadable-*`). The edits in them did not reach the vault, so the user is told.
/// File names, sorted.
pub fn refused_copies_in(dir: &Path, vault_encrypted: bool) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            let refused = if lower.starts_with("vault.snote.rejected-")
                || lower.starts_with("vault.snote.unreadable-")
            {
                true
            } else if vault_encrypted
                && lower != VAULT_FILENAME
                && lower.starts_with("vault")
                && lower.ends_with(".snote")
            {
                fs::read(e.path())
                    .ok()
                    .and_then(|bytes| parse_envelope(&bytes))
                    .is_some_and(|env| !env.encrypted)
            } else {
                false
            };
            refused.then_some(name)
        })
        .collect();
    names.sort();
    names
}

/// What enters the vault from the notes of an unencrypted copy of it, and what was left out.
struct NotesBroughtIn {
    notes: Vec<Note>,
    /// Titles, as the copy has them, of the notes the vault lacked.
    new_titles: Vec<String>,
    /// Titles of the notes that came in as "(Conflict)" copies.
    changed_titles: Vec<String>,
    already_there: usize,
    attachments_left_out: usize,
}

/// Picks, from the notes of an unencrypted copy of an encrypted vault, what may enter the vault.
/// Nothing in such a copy proves who wrote it, so nothing the vault has is replaced or deleted:
/// a note the vault lacks comes in as it is, a note that differs comes in as a "(Conflict)" copy
/// next to the vault's, and a note the vault has in this very text or in a later version (its
/// edit vector covers the copy's) is left out. A note deleted from the vault comes back only as
/// a conflict copy, and a conflict copy deleted afterwards does not come back.
///
/// With `attachments_in` (the vault folder), an attachment is kept only if its file is there
/// and is what its name says. Without it they are kept as listed: the sync that brought the
/// copy downloads the files next, checking each one against its name.
fn notes_to_bring_in(
    uv: &UnlockedVault,
    copy_notes: &[Note],
    attachments_in: Option<&Path>,
) -> NotesBroughtIn {
    let deleted: HashSet<&str> = uv.payload.deleted_notes.iter().map(|t| t.id.as_str()).collect();
    let in_vault = |id: &str| uv.payload.notes.iter().find(|n| n.id == id);
    let mut brought = NotesBroughtIn {
        notes: Vec::new(),
        new_titles: Vec::new(),
        changed_titles: Vec::new(),
        already_there: 0,
        attachments_left_out: 0,
    };
    for note in copy_notes {
        let (mut incoming, is_new) = match in_vault(&note.id) {
            // The vault has this very text, or a later version of this note
            Some(ours)
                if same_content(ours, note)
                    || vector_covers(&edit_vector(ours), &edit_vector(note)) =>
            {
                brought.already_there += 1;
                continue;
            }
            Some(_) => (conflict_copy(note), false),
            // Deleted from the vault: its id cannot come back, its text can
            None if deleted.contains(note.id.as_str()) => (conflict_copy(note), false),
            None => (note.clone(), true),
        };
        // Brought in before (this copy or another), or brought in and then deleted
        if (!is_new
            && (in_vault(&incoming.id).is_some() || deleted.contains(incoming.id.as_str())))
            || brought.notes.iter().any(|n| n.id == incoming.id)
        {
            brought.already_there += 1;
            continue;
        }
        if let Some(vault_dir) = attachments_in {
            let listed = incoming.attachments.len();
            incoming
                .attachments
                .retain(|a| attachment_is_in_folder(vault_dir, uv.dek.as_ref(), &a.hash));
            brought.attachments_left_out += listed - incoming.attachments.len();
        }
        // The title the user knows it by: the copy's own, without the "(Conflict)" mark
        let titles = if is_new {
            &mut brought.new_titles
        } else {
            &mut brought.changed_titles
        };
        titles.push(note.title.clone());
        brought.notes.push(incoming);
    }
    brought
}

/// What `VaultManager::import_refused_copy` adds to the vault, and what it tells the user.
struct RefusedCopyPlan {
    notes: Vec<Note>,
    report: RefusedCopyNotes,
}

/// Whether the file of an attachment is in the vault folder with the content its name (the
/// SHA-256 of that content) promises. In an encrypted vault it may still be unencrypted, as
/// the device that did not know about the encryption wrote it: it is encrypted when a note of
/// the vault comes to use it.
fn attachment_is_in_folder(vault_dir: &Path, dek: Option<&Dek>, hash: &str) -> bool {
    if !hash.chars().all(|c| c.is_ascii_hexdigit()) || hash.len() < 16 {
        return false;
    }
    let Ok(raw) = fs::read(vault_dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", hash))) else {
        return false;
    };
    let is = |content: &[u8]| sha256_hex(content).eq_ignore_ascii_case(hash);
    match dek {
        Some(dek) if raw.starts_with(BLOB_MAGIC) => {
            decrypt_blob(dek, &raw).is_ok_and(|plain| is(&plain))
        }
        _ => is(&raw),
    }
}

/// Keeps a refused unencrypted `vault.snote` next to the vault instead of destroying it:
/// it may come from an outdated device and hold edits the user wants to recover by hand.
fn set_aside_rejected_copy(vault_file: &Path, disk_hash: &str) -> Result<(), VaultError> {
    set_aside(vault_file, vault_file, "rejected", disk_hash)
}

/// Keeps next to the vault a complete `vault.snote` that this vault's key does not open
/// (`vault.snote.unreadable-*`): damaged on the way, written with another key, or of some other
/// vault. There is nothing in it this device can merge, but it may be all that is left of
/// someone's edits, so it is never written over.
/// `copy` is that file: the vault file itself, or a conflict copy of it left by the program that
/// syncs the folder.
fn set_aside_unreadable_copy(
    vault_file: &Path,
    copy: &Path,
    copy_hash: &str,
) -> Result<(), VaultError> {
    set_aside(vault_file, copy, "unreadable", copy_hash)
}

/// Moves `copy` next to the vault file, under the vault file's name followed by `why` and the
/// start of the copy's hash: the names `refused_copies_in` reports.
fn set_aside(vault_file: &Path, copy: &Path, why: &str, copy_hash: &str) -> Result<(), VaultError> {
    let short = &copy_hash[..8.min(copy_hash.len())];
    fs::rename(
        copy,
        vault_file.with_extension(format!("snote.{}-{}", why, short)),
    )?;
    Ok(())
}

/// Deletes conflict copies this app had already merged and archived while the vault was still
/// open: they would keep the notes readable after encryption is enabled.
fn remove_open_merged_copies(vault_dir: &Path, vault_id: &str) {
    let Ok(entries) = fs::read_dir(vault_dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        let is_archive = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase())
            .is_some_and(|n| n.starts_with("vault") && n.ends_with(".snote.merged"));
        if !is_archive {
            continue;
        }
        let is_open_copy = fs::read(&path)
            .ok()
            .and_then(|b| parse_envelope(&b))
            .is_some_and(|env| !env.encrypted && env.vault_id == vault_id);
        if is_open_copy {
            let _ = fs::remove_file(&path);
        }
    }
}

/// A vault written by `write_replacement_vault`, open and ready to be listed.
struct ReplacementVault {
    unlocked: UnlockedVault,
    recovery_key: String,
    attachments_copied: usize,
    /// Attachments left behind because the caller allowed it.
    broken_attachments: Vec<BrokenAttachment>,
}

/// Folder for the vault that replaces the one in `old_dir`: next to it, with the same name
/// followed by the moment of the replacement.
fn replacement_dir(old_dir: &Path) -> PathBuf {
    let name = old_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "A Note".to_string());
    // A vault replaced before already carries a moment in its folder name
    let base = match name.rsplit_once(' ') {
        Some((head, tail)) if !head.is_empty() && is_replacement_stamp(tail) => head,
        _ => name.as_str(),
    };
    let parent = old_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(VaultManager::default_vaults_root);
    // The user's own clock: the folder is theirs to recognize
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut dir = parent.join(format!("{base} {stamp}"));
    let mut n = 2;
    while dir.exists() {
        dir = parent.join(format!("{base} {stamp} ({n})"));
        n += 1;
    }
    dir
}

fn is_replacement_stamp(text: &str) -> bool {
    text.len() == 15
        && text
            .char_indices()
            .all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() })
}

/// The content of an attachment of an encrypted vault, only if it is what its name says. A file
/// left unencrypted by an interrupted encryption counts too.
fn read_attachment_plain(vault_dir: &Path, hash: &str, dek: &Dek) -> Option<Vec<u8>> {
    let filename = format!("{}.sblob", hash);
    if !is_safe_blob_file(&filename) {
        return None;
    }
    let raw = fs::read(vault_dir.join(BLOBS_DIRNAME).join(filename)).ok()?;
    let plain = if raw.starts_with(BLOB_MAGIC) {
        decrypt_blob(dek, &raw).ok()?
    } else {
        raw
    };
    (sha256_hex(&plain) == hash).then_some(plain)
}

/// Writes, in `new_dir`, a new vault with a new key holding `notes` and their attachments, taken
/// from the vault in `old_dir`. Everything is read back from disk and checked before it returns.
///
/// `Ok(Err(list))`: attachments could not be copied and `allow_missing_attachments` is false.
/// Whatever this wrote in `new_dir` is for the caller to remove when it does not return a vault.
fn write_replacement_vault(
    (old_dir, old_dek): (&Path, &Dek),
    new_dir: &Path,
    new_id: &str,
    notes: Vec<Note>,
    password: Option<&str>,
    allow_missing_attachments: bool,
) -> Result<Result<ReplacementVault, Vec<BrokenAttachment>>, VaultError> {
    let vault_file = new_dir.join(VAULT_FILENAME);
    if vault_file.exists() {
        return Err(VaultError::Invalid(
            crate::i18n::tr("A pasta do cofre novo já contém um cofre.", "The new vault's folder already holds a vault.").into(),
        ));
    }
    let copy_failed = || {
        VaultError::Invalid(
            crate::i18n::tr(
                "A conferência do cofre novo falhou. Nada foi alterado: o cofre atual continua como estava.",
                "Checking the new vault failed. Nothing was changed: the current vault is as it was.",
            )
            .into(),
        )
    };
    fs::create_dir_all(new_dir)?;
    let new_dek = Dek::generate();

    // One entry per file, with the first note that uses it to name it to the user
    let mut wanted: BTreeMap<&str, BrokenAttachment> = BTreeMap::new();
    for note in &notes {
        for attachment in &note.attachments {
            wanted
                .entry(attachment.hash.as_str())
                .or_insert_with(|| BrokenAttachment {
                    note_title: note.title.clone(),
                    filename: attachment.filename.clone(),
                });
        }
    }
    let new_blobs = new_dir.join(BLOBS_DIRNAME);
    let mut broken: Vec<BrokenAttachment> = Vec::new();
    let mut attachments_copied = 0usize;
    for (hash, named) in wanted {
        let Some(plain) = read_attachment_plain(old_dir, hash, old_dek) else {
            broken.push(named);
            continue;
        };
        if !broken.is_empty() && !allow_missing_attachments {
            // No vault will come out of this: the rest is only looked at, to list what is wrong
            continue;
        }
        fs::create_dir_all(&new_blobs)?;
        let file = new_blobs.join(format!("{}.sblob", hash));
        atomic_write(&file, &encrypt_blob(&new_dek, &plain)?)?;
        // From the disk, not from memory: this file is what the new vault will have
        let reread = decrypt_blob(&new_dek, &fs::read(&file)?).map_err(|_| copy_failed())?;
        if sha256_hex(&reread) != hash {
            return Err(copy_failed());
        }
        attachments_copied += 1;
    }
    if !broken.is_empty() && !allow_missing_attachments {
        return Ok(Err(broken));
    }

    let pass_slot = password
        .map(|pwd| {
            create_key_slot(
                &new_dek,
                pwd,
                KeySlotKind::Password,
                crate::i18n::tr("Senha Mestra", "Master password").to_string(),
            )
        })
        .transpose()?;
    let recovery_key = generate_recovery_key();
    let rec_slot = create_key_slot(
        &new_dek,
        &recovery_key,
        KeySlotKind::RecoveryKey,
        crate::i18n::tr("Chave de Recuperação", "Recovery Key").to_string(),
    )?;
    let key_slots: Vec<KeySlot> = pass_slot.into_iter().chain([rec_slot]).collect();

    // Deletions and revocations stay behind: they only matter against older copies of a vault,
    // and this one has none
    let payload = VaultPayload {
        version: VAULT_SCHEMA_VERSION,
        vault_id: new_id.to_string(),
        updated_at: Utc::now().to_rfc3339(),
        notes,
        key_slot_seals: seal_key_slots(&key_slots, &[]),
        ..Default::default()
    };
    let (nonce_b64, ciphertext_b64) =
        encrypt_payload_bytes(&new_dek, &serde_json::to_vec(&payload)?)?;
    let envelope = VaultFileEnvelope {
        magic: VAULT_MAGIC.to_string(),
        version: VAULT_SCHEMA_VERSION,
        vault_id: new_id.to_string(),
        encrypted: true,
        key_slots,
        nonce_b64: Some(nonce_b64),
        ciphertext_b64: Some(ciphertext_b64),
        plaintext_payload: None,
    };
    let disk_hash = write_envelope(&vault_file, &envelope)?;

    // Open it again the way the user will have to: with the Recovery Key that is about to be shown
    let (on_disk, _) = read_envelope_with_hash(&vault_file)?;
    let opened = on_disk
        .key_slots
        .iter()
        .find(|s| s.kind == KeySlotKind::RecoveryKey)
        .and_then(|slot| try_unwrap_key_slot(slot, &recovery_key).ok())
        .and_then(|dek| decrypt_envelope_payload(&on_disk, &dek).ok());
    if opened.is_none_or(|back| back.notes != payload.notes) {
        return Err(copy_failed());
    }

    Ok(Ok(ReplacementVault {
        unlocked: UnlockedVault {
            dek: Some(new_dek),
            envelope,
            payload,
            last_disk_hash: disk_hash,
            // Set by the manager, which knows where the copies are kept
            own_copy: None,
            restored: None,
        },
        recovery_key,
        attachments_copied,
        broken_attachments: broken,
    }))
}

/// Rules applied to each `blobs/*.sblob` during cloud sync.
///
/// Blob names are the hash of the *plain* content, so the name alone cannot tell an encrypted
/// blob from an unencrypted one: the bytes have to be checked.
pub struct BlobSyncPolicy {
    pub encrypted: bool,
    /// `None` on an encrypted vault that is being imported and was not unlocked yet.
    pub dek: Option<Dek>,
    /// Hashes whose notes were permanently deleted: never transferred, removed from the cloud.
    pub dead: HashSet<String>,
}

impl BlobSyncPolicy {
    /// Are these bytes a proper blob for this vault (encrypted when it must be, right content)?
    pub fn is_valid(&self, hash: &str, bytes: &[u8]) -> bool {
        match (self.encrypted, &self.dek) {
            (false, _) => sha256_hex(bytes) == hash,
            (true, Some(dek)) => {
                decrypt_blob(dek, bytes).is_ok_and(|plain| sha256_hex(&plain) == hash)
            }
            (true, None) => bytes.starts_with(BLOB_MAGIC),
        }
    }

    /// Whether `is_valid` looks at the content itself. An encrypted vault not unlocked yet only
    /// sees the header of each attachment: enough to refuse a file, not to call it damaged.
    pub fn can_check_content(&self) -> bool {
        !self.encrypted || self.dek.is_some()
    }

    /// Turns downloaded bytes into what may be stored locally, or `None` if they must be discarded.
    /// An unencrypted leftover with the right content is encrypted before touching the disk.
    pub fn accept_download(&self, hash: &str, bytes: Vec<u8>) -> Option<Vec<u8>> {
        if self.is_valid(hash, &bytes) {
            return Some(bytes);
        }
        self.encrypt_leftover(hash, &bytes)
    }

    /// Encrypts an attachment that is still unencrypted although the vault no longer is (cloud
    /// leftover, interrupted encryption). `None` if it is not that, or its content is wrong.
    pub fn encrypt_leftover(&self, hash: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        let dek = self.dek.as_ref().filter(|_| self.encrypted)?;
        if bytes.starts_with(BLOB_MAGIC) || sha256_hex(bytes) != hash {
            return None;
        }
        encrypt_blob(dek, bytes).ok()
    }
}

fn decrypt_envelope_payload(
    envelope: &VaultFileEnvelope,
    dek: &Dek,
) -> Result<VaultPayload, VaultError> {
    let nonce_b64 = envelope
        .nonce_b64
        .as_deref()
        .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Nonce ausente no cofre.", "The vault file has no nonce.").into()))?;
    let ct_b64 = envelope
        .ciphertext_b64
        .as_deref()
        .ok_or_else(|| VaultError::Invalid(crate::i18n::tr("Conteúdo cifrado ausente no cofre.", "The vault file has no encrypted content.").into()))?;

    let plain_bytes = decrypt_payload_bytes(dek, nonce_b64, ct_b64)?;
    // The envelope's version is not authenticated; this one is. It is read before the rest:
    // what a newer version saved may not even fit what this one expects to find.
    #[derive(serde::Deserialize)]
    struct Version {
        #[serde(default)]
        version: u32,
    }
    if serde_json::from_slice::<Version>(&plain_bytes).is_ok_and(|v| v.version > VAULT_SCHEMA_MAX) {
        return Err(too_new_error());
    }
    Ok(serde_json::from_slice(&plain_bytes)?)
}

/// What a change may alter in an unlocked vault, taken before the change so it can be undone.
struct VaultBefore {
    key_slots: Vec<KeySlot>,
    payload: VaultPayload,
}

impl UnlockedVault {
    fn before_change(&self) -> VaultBefore {
        VaultBefore {
            key_slots: self.envelope.key_slots.clone(),
            payload: self.payload.clone(),
        }
    }
}

/// Saves a change just made to the vault. If the save fails, the change is undone in memory:
/// the user is told it failed, so nothing of it may reach the file with a later save (a
/// password thought unchanged, a note thought not deleted).
fn persist_or_undo(
    vault_dir: &Path,
    uv: &mut UnlockedVault,
    before: VaultBefore,
) -> Result<(), VaultError> {
    let saved = persist_unlocked_vault(vault_dir, uv);
    if saved.is_err() {
        uv.envelope.key_slots = before.key_slots;
        uv.payload = before.payload;
        // The content prepared for the file that was not written: built again by the next save
        uv.envelope.nonce_b64 = None;
        uv.envelope.ciphertext_b64 = None;
        uv.envelope.plaintext_payload = None;
    }
    saved
}

/// Persists an unlocked vault, first checking if `vault.snote` on disk changed externally
/// (e.g. synced by Google Drive Desktop / OneDrive) and merging note-by-note before writing.
fn persist_unlocked_vault(vault_dir: &Path, uv: &mut UnlockedVault) -> Result<(), VaultError> {
    let vault_file = vault_dir.join(VAULT_FILENAME);
    let mut freed_blobs = Vec::new();
    if vault_file.exists() && !uv.last_disk_hash.is_empty() {
        if let Ok(raw_bytes) = fs::read(&vault_file) {
            let current_hash = sha256_hex(&raw_bytes);
            if current_hash != uv.last_disk_hash {
                if crate::models::peek_vault_format(&raw_bytes) == VaultFormat::TooNew {
                    // Another device already saved with a newer app: writing would undo it
                    return Err(too_new_error());
                }
                if let Some(disk_env) = parse_envelope(&raw_bytes) {
                    match read_foreign_payload(&disk_env, uv) {
                        ForeignPayload::Readable(disk_payload) => {
                            freed_blobs =
                                merge_foreign_copy(uv, &disk_env, &disk_payload).freed_blobs;
                        }
                        ForeignPayload::OpenCopyOfEncryptedVault => {
                            set_aside_rejected_copy(&vault_file, &current_hash)?;
                        }
                        ForeignPayload::EncryptedElsewhere => {
                            // Writing now would replace the encrypted vault by clear text
                            return Err(VaultError::Invalid(
                                crate::i18n::tr(
                                    "Este cofre foi criptografado em outro dispositivo. Destrave-o com a senha para continuar.",
                                    "This vault was encrypted on another device. Unlock it with the password to continue.",
                                )
                                .into(),
                            ));
                        }
                        // Writing would undo what the newer app saved, as above
                        ForeignPayload::TooNew => return Err(too_new_error()),
                        ForeignPayload::Unreadable => {
                            set_aside_unreadable_copy(&vault_file, &vault_file, &current_hash)?;
                        }
                    }
                }
            }
        }
    }
    persist_unlocked_vault_raw(vault_dir, uv)?;
    remove_dead_blobs(vault_dir, &uv.payload, &freed_blobs);
    Ok(())
}

fn persist_unlocked_vault_raw(vault_dir: &Path, uv: &mut UnlockedVault) -> Result<(), VaultError> {
    // Vaults read in an older format are upgraded the first time they are saved
    uv.envelope.magic = VAULT_MAGIC.to_string();
    uv.payload.version = uv.payload.schema_version();
    uv.envelope.version = uv.payload.version;
    reseal_key_slots(uv);
    if uv.envelope.encrypted {
        let dek = uv.dek.as_ref().ok_or(VaultError::Locked)?;
        let bytes = serde_json::to_vec(&uv.payload)?;
        let (nonce_b64, ct_b64) = encrypt_payload_bytes(dek, &bytes)?;
        uv.envelope.nonce_b64 = Some(nonce_b64);
        uv.envelope.ciphertext_b64 = Some(ct_b64);
        uv.envelope.plaintext_payload = None;
    } else {
        uv.envelope.plaintext_payload = Some(uv.payload.clone());
        uv.envelope.nonce_b64 = None;
        uv.envelope.ciphertext_b64 = None;
    }
    let vault_file = vault_dir.join(VAULT_FILENAME);
    uv.last_disk_hash = write_envelope(&vault_file, &uv.envelope)?;
    write_own_copy(uv);
    Ok(())
}

/// Keeps this device's own copy of the vault file equal to what has just been saved
/// (`UnlockedVault::own_copy`). Best effort: the vault itself is already saved, and a copy left
/// behind only brings back, at the next unlock, things the vault file already has.
fn write_own_copy(uv: &UnlockedVault) {
    let Some(path) = &uv.own_copy else {
        return;
    };
    if !uv.envelope.encrypted {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = write_envelope(path, &uv.envelope);
}

/// After an unlock that needed nothing from the own copy: the copy takes what the vault file
/// has, which other devices may have changed while the vault was locked here.
fn refresh_own_copy(uv: &UnlockedVault) {
    let Some(path) = &uv.own_copy else {
        return;
    };
    let same = fs::read(path).is_ok_and(|copy| sha256_hex(&copy) == uv.last_disk_hash);
    if !same {
        write_own_copy(uv);
    }
}

/// What was read from this device's own copy of the vault file, if it is a copy of the vault
/// in `file`.
fn own_copy_of(bytes: &[u8], file: &VaultFileEnvelope) -> Option<VaultFileEnvelope> {
    let copy = parse_envelope(bytes)?;
    (copy.encrypted && file.encrypted && copy.vault_id == file.vault_id).then_some(copy)
}

/// Merges this device's own copy of the vault file (`UnlockedVault::own_copy`) into the vault
/// just read from its folder, note by note, as any other copy of it. Returns what the merge
/// did when the file lacked something the copy had: it was put back to an older version, or
/// replaced by the file of a device that had not received what this one saved. A copy the
/// vault key does not open, or of another vault, is not used.
fn merge_own_copy(uv: &mut UnlockedVault) -> Option<MergeStats> {
    let bytes = fs::read(uv.own_copy.as_ref()?).ok()?;
    // The usual case: nothing touched the file since this device saved it
    if sha256_hex(&bytes) == uv.last_disk_hash {
        return None;
    }
    let copy = own_copy_of(&bytes, &uv.envelope)?;
    let payload = decrypt_envelope_payload(&copy, uv.dek.as_ref()?).ok()?;
    let before = uv.before_change();
    let stats = merge_foreign_copy(uv, &copy, &payload);
    if stats.local_changed {
        return Some(stats);
    }
    // The file has all the copy had: it stays exactly as it was read
    uv.envelope.key_slots = before.key_slots;
    uv.payload = before.payload;
    None
}

/// Whether a listed vault path and a folder are the same folder, however each was written
/// (separators, letter case, a trailing separator).
fn same_folder(listed: &str, dir: &Path) -> bool {
    let listed = Path::new(listed);
    match (fs::canonicalize(listed), fs::canonicalize(dir)) {
        (Ok(a), Ok(b)) => a == b,
        _ => listed
            .to_string_lossy()
            .eq_ignore_ascii_case(&dir.to_string_lossy()),
    }
}

fn read_envelope(path: &Path) -> Result<VaultFileEnvelope, VaultError> {
    Ok(read_envelope_with_hash(path)?.0)
}

fn read_envelope_with_hash(path: &Path) -> Result<(VaultFileEnvelope, String), VaultError> {
    let bytes = fs::read(path)?;
    let hash = sha256_hex(&bytes);
    match crate::models::peek_vault_format(&bytes) {
        VaultFormat::Supported => {}
        VaultFormat::TooNew => return Err(too_new_error()),
        VaultFormat::NotAVault => {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Arquivo não é um cofre válido do A Note.",
                    "File is not a valid A Note vault.",
                )
                .into(),
            ))
        }
    }
    let env: VaultFileEnvelope = serde_json::from_slice(&bytes)?;
    Ok((env, hash))
}

fn write_envelope(path: &Path, env: &VaultFileEnvelope) -> Result<String, VaultError> {
    let json = serde_json::to_string_pretty(env)?;
    let bytes = json.as_bytes();
    let hash = sha256_hex(bytes);
    atomic_write(path, bytes)?;
    Ok(hash)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    use std::io::Write;

    let tmp_path = path.with_extension("tmp");
    let written = (|| {
        let mut tmp = fs::File::create(&tmp_path)?;
        tmp.write_all(bytes)?;
        // On disk before it takes the old file's place, so a crash leaves either the old
        // content or the new one, never a cut file.
        tmp.sync_all()?;
        drop(tmp);
        // `rename` replaces an existing destination in one step, on Windows too. The old file
        // is never deleted first: that left a moment with no vault file at all.
        fs::rename(&tmp_path, path)
    })();
    if written.is_err() {
        // Read-only or locked destination: do not leave a copy of the content lying around
        let _ = fs::remove_file(&tmp_path);
    }
    Ok(written?)
}

fn load_registry_file() -> Option<RegistryFile> {
    let path = VaultManager::registry_path();
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[derive(Debug, Clone, Default)]
pub struct LocalDeleteReport {
    pub files_deleted: usize,
    pub folder_removed: bool,
    pub kept_other_files: bool,
}

fn is_safe_blob_file(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".sblob") else {
        return false;
    };
    stem.len() >= 16 && stem.chars().all(|c| c.is_ascii_hexdigit())
}

/// Safely deletes only vault files (`vault.snote`, atomic temp files, and `blobs/*.sblob`)
/// inside `vault_dir`. Removes `blobs/` and `vault_dir` itself only when they become empty,
/// preventing accidental deletion of unrelated user files in shared folders.
pub fn delete_vault_files_on_disk(vault_dir: &Path) -> Result<LocalDeleteReport, VaultError> {
    let mut report = LocalDeleteReport::default();
    if !vault_dir.exists() {
        return Ok(report);
    }

    let vault_file = vault_dir.join(VAULT_FILENAME);
    if vault_file.is_file() {
        fs::remove_file(&vault_file)?;
        report.files_deleted += 1;
    }

    let tmp_file = vault_file.with_extension("tmp");
    if tmp_file.is_file() {
        let _ = fs::remove_file(&tmp_file);
        report.files_deleted += 1;
    }

    let blobs_dir = vault_dir.join(BLOBS_DIRNAME);
    if blobs_dir.is_dir() {
        for entry in fs::read_dir(&blobs_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    if is_safe_blob_file(name) {
                        fs::remove_file(&path)?;
                        report.files_deleted += 1;
                    }
                }
            }
        }
        let blobs_empty = fs::read_dir(&blobs_dir)?.next().is_none();
        if blobs_empty {
            fs::remove_dir(&blobs_dir)?;
        }
    }

    let dir_empty = fs::read_dir(vault_dir)?.next().is_none();
    if dir_empty {
        fs::remove_dir(vault_dir)?;
        report.folder_removed = true;
    } else {
        report.kept_other_files = true;
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_note(id: &str, title: &str, html: &str, rev: u64, updated: &str) -> Note {
        Note {
            id: id.into(),
            title: title.into(),
            content_html: html.into(),
            plain_text: title.into(),
            color: "yellow".into(),
            tags: vec![],
            pinned: false,
            archived: false,
            deleted_at: None,
            attachments: vec![],
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: updated.into(),
            revision: rev,
            sort_order: None,
            edits: Default::default(),
            layout_at: None,
        }
    }

    #[test]
    fn merge_payloads_resolves_revisions_and_true_conflicts() {
        let local = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "v1".into(),
            updated_at: "2026-06-01T10:00:00Z".into(),
            notes: vec![
                sample_note("n1", "Local antigo", "<p>old</p>", 1, "2026-06-01T09:00:00Z"),
                sample_note("n2", "Só local", "<p>local</p>", 2, "2026-06-01T09:30:00Z"),
                sample_note("n3", "Empate", "<p>versao A</p>", 3, "2026-06-01T10:00:00Z"),
            ],
            ..Default::default()
        };
        let remote = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "v1".into(),
            updated_at: "2026-06-01T10:05:00Z".into(),
            notes: vec![
                sample_note("n1", "Remoto mais novo", "<p>new</p>", 2, "2026-06-01T10:01:00Z"),
                sample_note("n4", "Só remoto", "<p>remote</p>", 1, "2026-06-01T10:02:00Z"),
                sample_note("n3", "Empate", "<p>versao B</p>", 3, "2026-06-01T10:00:00Z"),
            ],
            ..Default::default()
        };

        let (merged, stats) = merge_payloads_detailed(&local, &remote);
        assert_eq!(stats.notes_added, 1); // n4
        assert_eq!(stats.notes_updated, 1); // n1
        // n3 (same revision) and n1: these notes have no version vector, so the lower
        // revision of n1 may be an older copy or a parallel edit, and is kept as a copy too
        assert_eq!(stats.conflicts_created, 2);
        assert!(stats.local_had_newer); // n2 only existed locally
        assert_eq!(merged.notes.len(), 6);
        assert_eq!(
            merged.notes.iter().find(|n| n.id == "n1").unwrap().title,
            "Remoto mais novo"
        );
        assert!(merged
            .notes
            .iter()
            .any(|n| n.title == "Local antigo (Conflito/Conflict)"));
        assert!(merged
            .notes
            .iter()
            .any(|n| n.title == "Empate (Conflito/Conflict)"));
    }

    /// A manager with one passwordless vault in its own temporary folder.
    fn listed_vault() -> (VaultManager, String, PathBuf) {
        let base = std::env::temp_dir().join(format!("anote_reg_test_{}", Uuid::new_v4()));
        let dir = base.join("Original");
        let mut mgr = VaultManager {
            registry: RegistryFile::default(),
            unlocked: HashMap::new(),
            own_copies_dir: None,
        };
        let created = mgr
            .create_vault("Original".into(), Some(dir.to_string_lossy().into()), false, None)
            .unwrap();
        (mgr, created.summary.id, dir)
    }

    fn copy_vault_file(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        fs::copy(from.join(VAULT_FILENAME), to.join(VAULT_FILENAME)).unwrap();
    }

    #[test]
    fn opening_a_copy_of_a_listed_vault_adds_it_with_its_own_id() {
        let (mut mgr, id, dir) = listed_vault();
        let copy_dir = dir.with_file_name("Copia");
        copy_vault_file(&dir, &copy_dir);

        let copy = mgr
            .register_existing_vault("Cópia".into(), copy_dir.to_string_lossy().into())
            .unwrap();

        assert_ne!(copy.id, id, "the copy must not stand for the original");
        assert_eq!(copy.name, "Cópia");
        assert!(copy.unlocked);
        assert_eq!(mgr.registry.vaults.len(), 2);
        assert!(same_folder(&mgr.get_vault_entry(&id).unwrap().path, &dir));
        assert!(same_folder(&mgr.get_vault_entry(&copy.id).unwrap().path, &copy_dir));
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_listed_vault_moved_to_another_folder_keeps_its_entry() {
        let (mut mgr, id, dir) = listed_vault();
        let link = CloudSyncConfig::new(CloudProvider::GoogleDrive, "pasta".into(), "A Note".into());
        mgr.set_cloud_sync(&id, Some(link)).unwrap();
        let moved = dir.with_file_name("Movido");
        fs::rename(&dir, &moved).unwrap();

        let reopened = mgr
            .register_existing_vault(String::new(), moved.to_string_lossy().into())
            .unwrap();

        assert_eq!(reopened.id, id);
        assert_eq!(reopened.name, "Original");
        assert!(reopened.cloud_sync.is_some(), "the move must keep the cloud link");
        assert_eq!(mgr.registry.vaults.len(), 1);
        assert!(same_folder(&mgr.get_vault_entry(&id).unwrap().path, &moved));
        let _ = fs::remove_dir_all(moved.parent().unwrap());
    }

    #[test]
    fn the_listed_folder_written_another_way_is_not_added_again() {
        let (mut mgr, id, dir) = listed_vault();
        let written_otherwise = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);

        let reopened = mgr
            .register_existing_vault("Outro nome".into(), written_otherwise)
            .unwrap();

        assert_eq!(reopened.id, id);
        assert_eq!(mgr.registry.vaults.len(), 1);
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn an_import_of_a_listed_vault_returns_the_listed_entry() {
        let (mut mgr, id, dir) = listed_vault();
        let import_dir = dir.with_file_name("Nuvem");
        copy_vault_file(&dir, &import_dir);

        let registered = mgr
            .register_imported_vault("Da nuvem".into(), import_dir.to_string_lossy().into())
            .unwrap();

        assert_eq!(registered.id, id, "the caller refuses the import by this id");
        assert_eq!(mgr.registry.vaults.len(), 1);
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn atomic_write_replaces_an_existing_file() {
        let base = std::env::temp_dir().join(format!("anote_atomic_{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let path = base.join(VAULT_FILENAME);

        atomic_write(&path, b"first").unwrap();
        atomic_write(&path, b"second").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert!(!path.with_extension("tmp").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_vault_files_removes_dedicated_folder_cleanly() {
        let base = std::env::temp_dir().join(format!("anote_del_test_{}", Uuid::new_v4()));
        let blobs = base.join(BLOBS_DIRNAME);
        fs::create_dir_all(&blobs).unwrap();
        fs::write(base.join(VAULT_FILENAME), b"{}").unwrap();
        fs::write(blobs.join("0123456789abcdef0123456789abcdef.sblob"), b"bin").unwrap();

        let rep = delete_vault_files_on_disk(&base).expect("delete succeeded");
        assert_eq!(rep.files_deleted, 2);
        assert!(rep.folder_removed);
        assert!(!rep.kept_other_files);
        assert!(!base.exists());
    }

    #[test]
    fn delete_vault_files_preserves_unrelated_files_in_shared_folder() {
        let base = std::env::temp_dir().join(format!("anote_del_shared_{}", Uuid::new_v4()));
        let blobs = base.join(BLOBS_DIRNAME);
        fs::create_dir_all(&blobs).unwrap();
        fs::write(base.join(VAULT_FILENAME), b"{}").unwrap();
        fs::write(base.join("meu_documento.txt"), b"keep me").unwrap();
        fs::write(blobs.join("0123456789abcdef0123456789abcdef.sblob"), b"bin").unwrap();

        let rep = delete_vault_files_on_disk(&base).expect("delete succeeded");
        assert_eq!(rep.files_deleted, 2);
        assert!(!rep.folder_removed);
        assert!(rep.kept_other_files);
        assert!(!base.join(VAULT_FILENAME).exists());
        assert!(!blobs.exists());
        assert!(base.join("meu_documento.txt").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn merge_payloads_preserves_custom_sort_order() {
        let mut n1 = sample_note("n1", "Primeira", "<p>a</p>", 2, "2026-06-01T08:00:00Z");
        n1.sort_order = Some(0);
        let mut n2 = sample_note("n2", "Segunda", "<p>b</p>", 2, "2026-06-01T12:00:00Z");
        n2.sort_order = Some(1);
        let mut n3 = sample_note("n3", "Terceira", "<p>c</p>", 2, "2026-06-01T15:00:00Z");
        n3.sort_order = Some(2);

        let local = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "v1".into(),
            updated_at: "2026-06-01T15:00:00Z".into(),
            notes: vec![n1.clone(), n2.clone(), n3.clone()],
            ..Default::default()
        };
        let remote = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "v1".into(),
            updated_at: "2026-06-01T15:00:00Z".into(),
            notes: vec![n3, n2, n1],
            ..Default::default()
        };

        let (merged, _stats) = merge_payloads_detailed(&local, &remote);
        let ids: Vec<&str> = merged.notes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["n1", "n2", "n3"]);
    }
}

#[cfg(test)]
#[path = "vault_security_tests.rs"]
mod security_tests;

#[cfg(test)]
#[path = "recovery_recipe_tests.rs"]
mod recovery_recipe_tests;
