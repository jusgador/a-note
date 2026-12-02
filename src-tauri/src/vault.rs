use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::Utc;
use thiserror::Error;
use uuid::Uuid;

use crate::backup;
use crate::crypto::{
    create_key_slot, decrypt_blob, decrypt_payload_bytes, encrypt_blob, encrypt_payload_bytes,
    generate_recovery_key, normalize_recovery_key, sha256_hex, try_unwrap_key_slot, CryptoError,
    Dek,
};
use crate::models::{
    AppSettings, AttachmentMeta, BackupExportReport, BackupImportReport, CloudSyncConfig,
    CreateVaultResponse, KeySlot, KeySlotInfo, KeySlotKind, Note, RegistryFile, StickyWindowState,
    SyncMergeReport, VaultFileEnvelope, VaultPayload, VaultRegistryEntry, VaultSummary,
    VAULT_MAGIC, VAULT_SCHEMA_VERSION,
};

pub const VAULT_FILENAME: &str = "vault.snote";
pub const BLOBS_DIRNAME: &str = "blobs";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Erro de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("Erro de serialização JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Crypto(#[from] CryptoError),
    #[error("Cofre não encontrado: {0}")]
    NotFound(String),
    #[error("Cofre está trancado. Destrave-o primeiro.")]
    Locked,
    #[error("Operação inválida: {0}")]
    Invalid(String),
}

pub struct UnlockedVault {
    pub dek: Option<Dek>, // None when open (passwordless) vault
    pub envelope: VaultFileEnvelope,
    pub payload: VaultPayload,
    pub last_disk_hash: String,
}

pub struct VaultManager {
    pub registry: RegistryFile,
    pub unlocked: HashMap<String, UnlockedVault>,
}

impl VaultManager {
    pub fn load() -> Self {
        let registry = load_registry_file().unwrap_or_default();
        let mut mgr = Self {
            registry,
            unlocked: HashMap::new(),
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
        dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("A Note")
    }

    fn registry_path() -> PathBuf {
        dirs::config_dir()
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ANote")
            .join("registry.json")
    }

    pub fn save_registry(&self) -> Result<(), VaultError> {
        let path = Self::registry_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.registry)?;
        atomic_write(&path, json.as_bytes())?;
        Ok(())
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
                    read_envelope(&vault_file)
                        .map(|e| e.key_slots.iter().map(KeySlotInfo::from).collect())
                        .unwrap_or_default()
                } else {
                    vec![]
                };
                let key_slot_kinds: Vec<KeySlotKind> =
                    key_slots.iter().map(|s| s.kind.clone()).collect();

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
                    cloud_sync: entry.cloud_sync.clone(),
                }
            })
            .collect()
    }

    pub fn create_vault(
        &mut self,
        name: String,
        folder_path: Option<String>,
        encrypted: bool,
        password: Option<String>,
    ) -> Result<CreateVaultResponse, VaultError> {
        let trimmed_name = name.trim().to_string();
        if trimmed_name.is_empty() {
            return Err(VaultError::Invalid("Informe um nome para o cofre.".into()));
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
                    "Já existe um arquivo vault.snote nesta pasta. Use 'Abrir Cofre Existente'.",
                    "A vault.snote file already exists in this folder. Use 'Open Existing Vault'.",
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
            }
        };

        let payload = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: vault_id.clone(),
            updated_at: now.clone(),
            notes: vec![welcome_note],
        };

        let (envelope, dek, recovery_key) = if encrypted {
            let pwd = password.unwrap_or_default();
            if pwd.len() < 4 {
                return Err(VaultError::Invalid(
                    "A senha-mestra deve ter pelo menos 4 caracteres.".into(),
                ));
            }
            let dek = Dek::generate();
            let pass_slot = create_key_slot(
                &dek,
                &pwd,
                KeySlotKind::Password,
                "Senha Mestra".to_string(),
            )?;
            let rec_key = generate_recovery_key();
            let rec_slot = create_key_slot(
                &dek,
                &rec_key,
                KeySlotKind::RecoveryKey,
                "Chave de Recuperação".to_string(),
            )?;

            let payload_bytes = serde_json::to_vec(&payload)?;
            let (nonce_b64, ciphertext_b64) = encrypt_payload_bytes(&dek, &payload_bytes)?;

            let env = VaultFileEnvelope {
                magic: VAULT_MAGIC.to_string(),
                version: VAULT_SCHEMA_VERSION,
                vault_id: vault_id.clone(),
                encrypted: true,
                key_slots: vec![pass_slot, rec_slot],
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

        let entry = VaultRegistryEntry {
            id: vault_id.clone(),
            name: trimmed_name,
            path: target_dir.to_string_lossy().to_string(),
            encrypted,
            created_at: now.clone(),
            last_opened_at: now,
            cloud_sync: None,
        };

        self.registry.vaults.push(entry);
        self.registry.active_vault_id = Some(vault_id.clone());
        self.save_registry()?;

        self.unlocked.insert(
            vault_id.clone(),
            UnlockedVault {
                dek,
                envelope,
                payload,
                last_disk_hash: disk_hash,
            },
        );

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

    pub fn register_existing_vault(
        &mut self,
        name: String,
        folder_path: String,
    ) -> Result<VaultSummary, VaultError> {
        let dir = PathBuf::from(folder_path.trim());
        let vault_file = dir.join(VAULT_FILENAME);
        if !vault_file.exists() {
            return Err(VaultError::Invalid(
                "Nenhum arquivo vault.snote encontrado nessa pasta.".into(),
            ));
        }

        let envelope = read_envelope(&vault_file)?;
        let normalized = dir.to_string_lossy().to_string();

        // Check if already registered
        if let Some(existing) = self
            .registry
            .vaults
            .iter()
            .find(|v| v.path.eq_ignore_ascii_case(&normalized) || v.id == envelope.vault_id)
        {
            let id = existing.id.clone();
            if !existing.encrypted && !self.unlocked.contains_key(&id) {
                let _ = self.unlock_vault(&id, None);
            }
            return self
                .list_vaults()
                .into_iter()
                .find(|v| v.id == id)
                .ok_or_else(|| VaultError::NotFound(id));
        }

        let display_name = if name.trim().is_empty() {
            dir.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Cofre Importado".to_string())
        } else {
            name.trim().to_string()
        };

        let now = Utc::now().to_rfc3339();
        let entry = VaultRegistryEntry {
            id: envelope.vault_id.clone(),
            name: display_name,
            path: normalized,
            encrypted: envelope.encrypted,
            created_at: now.clone(),
            last_opened_at: now,
            cloud_sync: None,
        };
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

    pub fn remove_vault_from_registry(&mut self, vault_id: &str) -> Result<(), VaultError> {
        self.unlocked.remove(vault_id);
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
        let vault_path = self.get_vault_path(vault_id)?;
        let vault_file = vault_path.join(VAULT_FILENAME);
        let (envelope, disk_hash) = read_envelope_with_hash(&vault_file)?;

        if !envelope.encrypted {
            return self.finish_unlock_vault(vault_id, envelope, None, disk_hash);
        }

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

        let mut unwrapped_dek: Option<Dek> = None;
        for slot in &envelope.key_slots {
            match slot.kind {
                KeySlotKind::Password => {
                    if let Ok(d) = try_unwrap_key_slot(slot, raw_secret.as_str()) {
                        unwrapped_dek = Some(d);
                        break;
                    }
                }
                KeySlotKind::RecoveryKey => {
                    if let Ok(d) = try_unwrap_key_slot(slot, normalized_rec.as_str()) {
                        unwrapped_dek = Some(d);
                        break;
                    }
                }
                _ => {}
            }
        }

        let dek = unwrapped_dek.ok_or(VaultError::Crypto(CryptoError::DecryptionFailed))?;
        self.finish_unlock_vault(vault_id, envelope, Some(dek), disk_hash)
    }

    /// Completes unlocking an encrypted or open vault once the `Dek` has been unwrapped
    /// (shared across Password, RecoveryKey, Keyfile, Windows Hello, and FIDO2/YubiKey).
    pub fn finish_unlock_vault(
        &mut self,
        vault_id: &str,
        envelope: VaultFileEnvelope,
        dek: Option<Dek>,
        disk_hash: String,
    ) -> Result<VaultSummary, VaultError> {
        let payload = if !envelope.encrypted {
            envelope
                .plaintext_payload
                .clone()
                .ok_or_else(|| VaultError::Invalid("Cofre aberto sem payload.".into()))?
        } else {
            let dek_ref = dek
                .as_ref()
                .ok_or(VaultError::Crypto(CryptoError::DecryptionFailed))?;
            decrypt_envelope_payload(&envelope, dek_ref)?
        };

        let entry = self
            .registry
            .vaults
            .iter_mut()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))?;
        entry.encrypted = envelope.encrypted;
        entry.last_opened_at = Utc::now().to_rfc3339();

        self.unlocked.insert(
            vault_id.to_string(),
            UnlockedVault {
                dek,
                envelope,
                payload,
                last_disk_hash: disk_hash,
            },
        );
        self.registry.active_vault_id = Some(vault_id.to_string());
        self.save_registry()?;

        self.list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
    }

    pub fn read_vault_envelope_with_hash(
        &self,
        vault_id: &str,
    ) -> Result<(VaultFileEnvelope, String), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        read_envelope_with_hash(&vault_path.join(VAULT_FILENAME))
    }

    pub fn get_vault_dek_clone(&self, vault_id: &str) -> Result<Dek, VaultError> {
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        uv.dek
            .clone()
            .ok_or_else(|| VaultError::Invalid("Este cofre não está criptografado.".into()))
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
        if !uv.envelope.encrypted {
            return Err(VaultError::Invalid(
                "Ative a criptografia do cofre antes de adicionar chaves de desbloqueio.".into(),
            ));
        }
        let info = KeySlotInfo::from(&slot);
        uv.envelope.key_slots.push(slot);
        persist_unlocked_vault(&vault_path, uv)?;
        Ok(info)
    }

    pub fn remove_key_slot(
        &mut self,
        vault_id: &str,
        slot_id: &str,
    ) -> Result<KeySlotKind, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        if !uv.envelope.encrypted {
            return Err(VaultError::Invalid("Cofre não é criptografado.".into()));
        }
        if uv.envelope.key_slots.len() <= 1 {
            return Err(VaultError::Invalid(
                "Não é possível remover o último método de desbloqueio do cofre.".into(),
            ));
        }
        let pos = uv
            .envelope
            .key_slots
            .iter()
            .position(|s| s.id == slot_id)
            .ok_or_else(|| VaultError::NotFound(format!("KeySlot {}", slot_id)))?;
        let removed = uv.envelope.key_slots.remove(pos);
        persist_unlocked_vault(&vault_path, uv)?;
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
        let now = Utc::now().to_rfc3339();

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

        let entry = VaultRegistryEntry {
            id: reg_id.clone(),
            name: display_name,
            path: restored_path_str.clone(),
            encrypted: envelope.encrypted,
            created_at: now.clone(),
            last_opened_at: now,
            cloud_sync: None,
        };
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
        entry.cloud_sync = config;
        self.save_registry()?;
        self.list_vaults()
            .into_iter()
            .find(|v| v.id == vault_id)
            .ok_or_else(|| VaultError::NotFound(vault_id.to_string()))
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

        let mut total_added = 0usize;
        let mut total_updated = 0usize;
        let mut total_conflicts = 0usize;
        let mut need_write_back = false;
        let mut disk_changed = false;

        // 1. Check main vault.snote for external modifications
        let raw_bytes = fs::read(&vault_file)?;
        let disk_hash = sha256_hex(&raw_bytes);
        if disk_hash != uv.last_disk_hash {
            if let Ok(remote_env) = serde_json::from_slice::<VaultFileEnvelope>(&raw_bytes) {
                if remote_env.magic == VAULT_MAGIC {
                    let remote_payload_opt = extract_payload_with_dek(&remote_env, uv.dek.as_ref()).ok();
                    if let Some(remote_payload) = remote_payload_opt {
                        let (merged, stats) = merge_payloads_detailed(&uv.payload, &remote_payload);
                        let merged_slots = merge_key_slots(&uv.envelope.key_slots, &remote_env.key_slots);
                        let slots_changed = merged_slots.len() != remote_env.key_slots.len();

                        uv.payload = merged;
                        uv.envelope.key_slots = merged_slots;
                        total_added += stats.notes_added;
                        total_updated += stats.notes_updated;
                        total_conflicts += stats.conflicts_created;
                        disk_changed = true;

                        // If local had notes or newer revisions than remote, write merged state back to disk
                        if stats.local_had_newer || stats.conflicts_created > 0 || slots_changed {
                            need_write_back = true;
                        } else {
                            uv.envelope = remote_env;
                            uv.last_disk_hash = disk_hash;
                        }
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
                if lower.starts_with("vault") && lower.ends_with(".snote") {
                    if let Ok(conflict_bytes) = fs::read(&p) {
                        if let Ok(conflict_env) = serde_json::from_slice::<VaultFileEnvelope>(&conflict_bytes) {
                            if conflict_env.magic == VAULT_MAGIC {
                                if let Ok(conflict_payload) =
                                    extract_payload_with_dek(&conflict_env, uv.dek.as_ref())
                                {
                                    let (merged, stats) =
                                        merge_payloads_detailed(&uv.payload, &conflict_payload);
                                    uv.payload = merged;
                                    uv.envelope.key_slots =
                                        merge_key_slots(&uv.envelope.key_slots, &conflict_env.key_slots);
                                    total_added += stats.notes_added;
                                    total_updated += stats.notes_updated;
                                    total_conflicts += stats.conflicts_created;
                                    need_write_back = true;
                                    disk_changed = true;
                                    // Archive conflict copy so it isn't re-merged repeatedly
                                    let archived = p.with_extension("snote.merged");
                                    let _ = fs::rename(&p, &archived);
                                }
                            }
                        }
                    }
                }
            }
        }

        if need_write_back {
            persist_unlocked_vault_raw(&vault_path, uv)?;
        }

        if disk_changed && (total_added > 0 || total_updated > 0 || total_conflicts > 0 || need_write_back) {
            Ok(Some(SyncMergeReport {
                vault_id: vault_id.to_string(),
                source: "folder-watcher".to_string(),
                notes_added: total_added,
                notes_updated: total_updated,
                conflicts_created: total_conflicts,
                synced_at: Utc::now().to_rfc3339(),
            }))
        } else {
            Ok(None)
        }
    }

    /// Merges remote `vault.snote` bytes downloaded from Google Drive or OneDrive into an unlocked vault.
    /// Returns `(SyncMergeReport, should_upload_vault_to_cloud)`.
    pub fn merge_remote_envelope_bytes(
        &mut self,
        vault_id: &str,
        remote_bytes: &[u8],
        source: &str,
    ) -> Result<(SyncMergeReport, bool), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;

        let remote_env: VaultFileEnvelope = serde_json::from_slice(remote_bytes)?;
        if remote_env.magic != VAULT_MAGIC {
            return Err(VaultError::Invalid(
                "Arquivo vault.snote remoto inválido.".into(),
            ));
        }

        let remote_payload = extract_payload_with_dek(&remote_env, uv.dek.as_ref())?;
        let (merged, stats) = merge_payloads_detailed(&uv.payload, &remote_payload);
        let merged_slots = merge_key_slots(&uv.envelope.key_slots, &remote_env.key_slots);
        let slots_diff = merged_slots.len() != remote_env.key_slots.len();

        uv.payload = merged;
        uv.envelope.key_slots = merged_slots;

        let should_upload = stats.local_had_newer || stats.conflicts_created > 0 || slots_diff;
        if stats.notes_added > 0 || stats.notes_updated > 0 || stats.conflicts_created > 0 || should_upload {
            persist_unlocked_vault_raw(&vault_path, uv)?;
        }

        Ok((
            SyncMergeReport {
                vault_id: vault_id.to_string(),
                source: source.to_string(),
                notes_added: stats.notes_added,
                notes_updated: stats.notes_updated,
                conflicts_created: stats.conflicts_created,
                synced_at: Utc::now().to_rfc3339(),
            },
            should_upload,
        ))
    }

    pub fn lock_vault(&mut self, vault_id: &str) {
        // Keep passwordless vaults unlocked only if desired; explicit lock removes DEK from RAM
        self.unlocked.remove(vault_id);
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
            .ok_or_else(|| VaultError::NotFound(format!("Nota {}", note_id)))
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
        };
        self.save_note(vault_id, note)
    }

    pub fn save_note(&mut self, vault_id: &str, mut note: Note) -> Result<Note, VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;

        let now = Utc::now().to_rfc3339();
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
            note.revision = existing.revision + 1;
            *existing = note.clone();
        } else {
            if note.sort_order.is_none() {
                if let Some(min_order) = uv.payload.notes.iter().filter_map(|n| n.sort_order).min()
                {
                    note.sort_order = Some(min_order - 1);
                }
            }
            note.revision = 1;
            uv.payload.notes.insert(0, note.clone());
        }

        uv.payload.updated_at = now;
        persist_unlocked_vault(&vault_path, uv)?;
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

        let mut changed = false;

        if let Some((ref target_id, new_pinned)) = pin_change {
            if let Some(note) = uv.payload.notes.iter_mut().find(|n| &n.id == target_id) {
                if note.pinned != new_pinned {
                    note.pinned = new_pinned;
                    note.revision += 1;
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
                    note.revision += 1;
                }
            }
            uv.payload.updated_at = Utc::now().to_rfc3339();
            persist_unlocked_vault(&vault_path, uv)?;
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

        uv.payload.notes.retain(|n| n.id != note_id);
        uv.payload.updated_at = Utc::now().to_rfc3339();
        persist_unlocked_vault(&vault_path, uv)?;
        Ok(())
    }

    pub fn empty_trash(&mut self, vault_id: &str) -> Result<(), VaultError> {
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;

        uv.payload.notes.retain(|n| n.deleted_at.is_none());
        uv.payload.updated_at = Utc::now().to_rfc3339();
        persist_unlocked_vault(&vault_path, uv)?;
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

        let raw_bytes = B64
            .decode(data_b64.trim())
            .map_err(|e| VaultError::Invalid(format!("Base64 inválido: {}", e)))?;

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
        // Basic path-traversal guard: hash must be hex only
        if !hash.chars().all(|c| c.is_ascii_hexdigit()) || hash.len() < 16 {
            return Err(VaultError::Invalid("Hash de anexo inválido.".into()));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get(vault_id).ok_or(VaultError::Locked)?;
        let blob_file = vault_path.join(BLOBS_DIRNAME).join(format!("{}.sblob", hash));
        let raw = fs::read(&blob_file)?;

        let plain = match &uv.dek {
            Some(dek) => decrypt_blob(dek, &raw)?,
            None => raw,
        };
        Ok(B64.encode(plain))
    }

    pub fn enable_encryption(
        &mut self,
        vault_id: &str,
        password: String,
    ) -> Result<String, VaultError> {
        if password.len() < 4 {
            return Err(VaultError::Invalid(
                "A senha-mestra deve ter pelo menos 4 caracteres.".into(),
            ));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        if uv.envelope.encrypted {
            return Err(VaultError::Invalid("Este cofre já está criptografado.".into()));
        }

        let dek = Dek::generate();
        let pass_slot = create_key_slot(
            &dek,
            &password,
            KeySlotKind::Password,
            "Senha Mestra".to_string(),
        )?;
        let rec_key = generate_recovery_key();
        let rec_slot = create_key_slot(
            &dek,
            &rec_key,
            KeySlotKind::RecoveryKey,
            "Chave de Recuperação".to_string(),
        )?;

        // Encrypt any existing plaintext blobs
        let blobs_dir = vault_path.join(BLOBS_DIRNAME);
        if blobs_dir.exists() {
            for entry in fs::read_dir(&blobs_dir)? {
                let entry = entry?;
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("sblob") {
                    let raw = fs::read(&p)?;
                    let enc = encrypt_blob(&dek, &raw)?;
                    atomic_write(&p, &enc)?;
                }
            }
        }

        uv.envelope.encrypted = true;
        uv.envelope.key_slots = vec![pass_slot, rec_slot];
        uv.envelope.plaintext_payload = None;
        uv.dek = Some(dek);
        persist_unlocked_vault(&vault_path, uv)?;

        if let Some(reg) = self.registry.vaults.iter_mut().find(|v| v.id == vault_id) {
            reg.encrypted = true;
        }
        self.save_registry()?;
        Ok(rec_key)
    }

    pub fn change_password(
        &mut self,
        vault_id: &str,
        new_password: String,
    ) -> Result<(), VaultError> {
        if new_password.len() < 4 {
            return Err(VaultError::Invalid(
                "A nova senha deve ter pelo menos 4 caracteres.".into(),
            ));
        }
        let vault_path = self.get_vault_path(vault_id)?;
        let uv = self.unlocked.get_mut(vault_id).ok_or(VaultError::Locked)?;
        let dek = uv
            .dek
            .as_ref()
            .ok_or_else(|| VaultError::Invalid("Cofre não é criptografado.".into()))?;

        let new_slot = create_key_slot(
            dek,
            &new_password,
            KeySlotKind::Password,
            "Senha Mestra".to_string(),
        )?;

        // Replace existing password slot(s) while preserving RecoveryKey and future hardware slots
        let mut kept: Vec<KeySlot> = uv
            .envelope
            .key_slots
            .iter()
            .filter(|s| s.kind != KeySlotKind::Password)
            .cloned()
            .collect();
        kept.insert(0, new_slot);
        uv.envelope.key_slots = kept;

        persist_unlocked_vault(&vault_path, uv)?;
        Ok(())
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
    pub local_had_newer: bool,
}

/// Note-by-note merge helper with detailed statistics (used by folder watcher & cloud sync).
pub fn merge_payloads_detailed(
    local: &VaultPayload,
    remote: &VaultPayload,
) -> (VaultPayload, MergeStats) {
    let mut stats = MergeStats::default();
    let mut by_id: HashMap<String, Note> = HashMap::new();
    for note in &local.notes {
        by_id.insert(note.id.clone(), note.clone());
    }

    let mut seen_remote_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

    for r_note in &remote.notes {
        seen_remote_ids.insert(r_note.id.clone());
        match by_id.get(&r_note.id) {
            None => {
                by_id.insert(r_note.id.clone(), r_note.clone());
                stats.notes_added += 1;
            }
            Some(l_note) => {
                if r_note.revision > l_note.revision
                    || (r_note.revision == l_note.revision && r_note.updated_at > l_note.updated_at)
                {
                    by_id.insert(r_note.id.clone(), r_note.clone());
                    stats.notes_updated += 1;
                } else if r_note.revision == l_note.revision
                    && r_note.updated_at == l_note.updated_at
                    && (r_note.content_html != l_note.content_html || r_note.title != l_note.title)
                {
                    // True tie conflict: keep both safely
                    let mut conflict_copy = r_note.clone();
                    conflict_copy.id = Uuid::new_v4().to_string();
                    conflict_copy.title = if conflict_copy.title.trim().is_empty() {
                        crate::i18n::tr("Nota sem título (Conflito)", "Untitled note (Conflict)")
                            .to_string()
                    } else {
                        format!(
                            "{} ({})",
                            conflict_copy.title,
                            crate::i18n::tr("Conflito", "Conflict")
                        )
                    };
                    by_id.insert(conflict_copy.id.clone(), conflict_copy);
                    stats.conflicts_created += 1;
                } else if l_note.revision > r_note.revision
                    || (l_note.revision == r_note.revision && l_note.updated_at > r_note.updated_at)
                {
                    stats.local_had_newer = true;
                }
            }
        }
    }

    // Check if local has any note that didn't exist on remote at all
    if local.notes.iter().any(|n| !seen_remote_ids.contains(&n.id)) {
        stats.local_had_newer = true;
    }

    let mut notes: Vec<Note> = by_id.into_values().collect();
    notes.sort_by(|a, b| match (a.sort_order, b.sort_order) {
        (Some(oa), Some(ob)) => oa.cmp(&ob).then_with(|| b.updated_at.cmp(&a.updated_at)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.updated_at.cmp(&a.updated_at),
    });
    let payload = VaultPayload {
        version: VAULT_SCHEMA_VERSION,
        vault_id: local.vault_id.clone(),
        updated_at: Utc::now().to_rfc3339(),
        notes,
    };
    (payload, stats)
}

#[allow(dead_code)]
pub fn merge_payloads(local: &VaultPayload, remote: &VaultPayload) -> VaultPayload {
    merge_payloads_detailed(local, remote).0
}

fn merge_key_slots(local_slots: &[KeySlot], remote_slots: &[KeySlot]) -> Vec<KeySlot> {
    let mut merged: Vec<KeySlot> = local_slots.to_vec();
    for r in remote_slots {
        if !merged.iter().any(|l| l.id == r.id) {
            merged.push(r.clone());
        }
    }
    merged
}

fn decrypt_envelope_payload(
    envelope: &VaultFileEnvelope,
    dek: &Dek,
) -> Result<VaultPayload, VaultError> {
    let nonce_b64 = envelope
        .nonce_b64
        .as_deref()
        .ok_or_else(|| VaultError::Invalid("Nonce ausente no cofre.".into()))?;
    let ct_b64 = envelope
        .ciphertext_b64
        .as_deref()
        .ok_or_else(|| VaultError::Invalid("Conteúdo cifrado ausente no cofre.".into()))?;

    let plain_bytes = decrypt_payload_bytes(dek, nonce_b64, ct_b64)?;
    let payload: VaultPayload = serde_json::from_slice(&plain_bytes)?;
    Ok(payload)
}

fn extract_payload_with_dek(
    envelope: &VaultFileEnvelope,
    dek: Option<&Dek>,
) -> Result<VaultPayload, VaultError> {
    if !envelope.encrypted {
        envelope
            .plaintext_payload
            .clone()
            .ok_or_else(|| VaultError::Invalid("Cofre aberto sem payload.".into()))
    } else {
        let dek = dek.ok_or(VaultError::Crypto(CryptoError::DecryptionFailed))?;
        decrypt_envelope_payload(envelope, dek)
    }
}

/// Persists an unlocked vault, first checking if `vault.snote` on disk changed externally
/// (e.g. synced by Google Drive Desktop / OneDrive) and merging note-by-note before writing.
fn persist_unlocked_vault(vault_dir: &Path, uv: &mut UnlockedVault) -> Result<(), VaultError> {
    let vault_file = vault_dir.join(VAULT_FILENAME);
    if vault_file.exists() && !uv.last_disk_hash.is_empty() {
        if let Ok(raw_bytes) = fs::read(&vault_file) {
            let current_hash = sha256_hex(&raw_bytes);
            if current_hash != uv.last_disk_hash {
                if let Ok(disk_env) = serde_json::from_slice::<VaultFileEnvelope>(&raw_bytes) {
                    if disk_env.magic == VAULT_MAGIC {
                        if let Ok(disk_payload) =
                            extract_payload_with_dek(&disk_env, uv.dek.as_ref())
                        {
                            let (merged, _stats) =
                                merge_payloads_detailed(&uv.payload, &disk_payload);
                            uv.payload = merged;
                        }
                    }
                }
            }
        }
    }
    persist_unlocked_vault_raw(vault_dir, uv)
}

fn persist_unlocked_vault_raw(vault_dir: &Path, uv: &mut UnlockedVault) -> Result<(), VaultError> {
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
    Ok(())
}

fn read_envelope(path: &Path) -> Result<VaultFileEnvelope, VaultError> {
    Ok(read_envelope_with_hash(path)?.0)
}

fn read_envelope_with_hash(path: &Path) -> Result<(VaultFileEnvelope, String), VaultError> {
    let bytes = fs::read(path)?;
    let hash = sha256_hex(&bytes);
    let env: VaultFileEnvelope = serde_json::from_slice(&bytes)?;
    if env.magic != VAULT_MAGIC {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "Arquivo não é um cofre válido do A Note.",
                "File is not a valid A Note vault.",
            )
            .into(),
        ));
    }
    Ok((env, hash))
}

fn write_envelope(path: &Path, env: &VaultFileEnvelope) -> Result<String, VaultError> {
    let json = serde_json::to_string_pretty(env)?;
    let bytes = json.as_bytes();
    let hash = sha256_hex(bytes);
    atomic_write(path, bytes)?;
    Ok(hash)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let tmp_path = path.with_extension("tmp");
    fs::write(&tmp_path, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path)?;
    Ok(())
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
        };

        let (merged, stats) = merge_payloads_detailed(&local, &remote);
        assert_eq!(stats.notes_added, 1); // n4
        assert_eq!(stats.notes_updated, 1); // n1
        assert_eq!(stats.conflicts_created, 1); // n3 conflict copy
        assert!(stats.local_had_newer); // n2 only existed locally
        assert_eq!(merged.notes.len(), 5);
        assert_eq!(
            merged.notes.iter().find(|n| n.id == "n1").unwrap().title,
            "Remoto mais novo"
        );
        assert!(merged
            .notes
            .iter()
            .any(|n| n.title.contains("(Conflito)") || n.title.contains("(Conflict)")));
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
        };
        let remote = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "v1".into(),
            updated_at: "2026-06-01T15:00:00Z".into(),
            notes: vec![n3, n2, n1],
        };

        let (merged, _stats) = merge_payloads_detailed(&local, &remote);
        let ids: Vec<&str> = merged.notes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["n1", "n2", "n3"]);
    }
}
