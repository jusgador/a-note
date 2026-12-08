use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use chrono::Utc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::crypto::sha256_hex;
use crate::models::{BackupExportReport, BackupManifest, VaultFileEnvelope, VaultFormat};
use crate::vault::{VaultError, BLOBS_DIRNAME, VAULT_FILENAME};

pub const BACKUP_MAGIC: &str = "ANOTE_BACKUP_V1";
pub const BACKUP_VERSION: u32 = 1;
const MANIFEST_FILENAME: &str = "manifest.json";

/// Exports a vault folder (`vault.snote` + `blobs/*.sblob`) into a single Zero-Knowledge `.sbackup` archive.
pub fn export_vault_to_sbackup(
    vault_dir: &Path,
    vault_name: &str,
    dest_path: &Path,
) -> Result<BackupExportReport, VaultError> {
    let vault_file = vault_dir.join(VAULT_FILENAME);
    if !vault_file.exists() {
        return Err(VaultError::Invalid(
            crate::i18n::tr("Arquivo vault.snote não encontrado na pasta do cofre.", "The vault.snote file was not found in the vault folder.").into(),
        ));
    }

    let vault_bytes = fs::read(&vault_file)?;
    let envelope: VaultFileEnvelope = serde_json::from_slice(&vault_bytes)?;
    if envelope.format() == VaultFormat::NotAVault {
        return Err(VaultError::Invalid(
            crate::i18n::tr("Arquivo vault.snote inválido ou corrompido.", "Invalid or corrupted vault.snote file.").into(),
        ));
    }
    let vault_sha256 = sha256_hex(&vault_bytes);

    // Collect all encrypted/plaintext .sblob files
    let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
    let blobs_dir = vault_dir.join(BLOBS_DIRNAME);
    if blobs_dir.exists() && blobs_dir.is_dir() {
        for entry in fs::read_dir(&blobs_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("sblob") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if stem.chars().all(|c| c.is_ascii_hexdigit()) && stem.len() >= 16 {
                        let data = fs::read(&path)?;
                        blobs.push((stem.to_string(), data));
                    }
                }
            }
        }
    }
    blobs.sort_by(|a, b| a.0.cmp(&b.0));

    let now = Utc::now().to_rfc3339();
    let manifest = BackupManifest {
        magic: BACKUP_MAGIC.to_string(),
        version: BACKUP_VERSION,
        vault_id: envelope.vault_id.clone(),
        vault_name: vault_name.to_string(),
        encrypted: envelope.encrypted,
        created_at: now.clone(),
        vault_sha256,
        blob_hashes: blobs.iter().map(|(h, _)| h.clone()).collect(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = dest_path.with_extension("sbackup.tmp");
    {
        let file = File::create(&tmp_path)?;
        let mut zip = ZipWriter::new(file);

        let manifest_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file(MANIFEST_FILENAME, manifest_opts)
            .map_err(|e| VaultError::Invalid(crate::trf!("Erro ao gravar manifesto no backup: {}", "Error writing the manifest to the backup: {}", e)))?;
        zip.write_all(&manifest_bytes)?;

        // Encrypted vault & blobs are already high-entropy; Stored is instant and avoids overhead
        let stored_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(VAULT_FILENAME, stored_opts)
            .map_err(|e| VaultError::Invalid(crate::trf!("Erro ao gravar cofre no backup: {}", "Error writing the vault to the backup: {}", e)))?;
        zip.write_all(&vault_bytes)?;

        for (hash, data) in &blobs {
            let entry_name = format!("{}/{}.sblob", BLOBS_DIRNAME, hash);
            zip.start_file(&entry_name, stored_opts)
                .map_err(|e| VaultError::Invalid(crate::trf!("Erro ao gravar anexo no backup: {}", "Error writing an attachment to the backup: {}", e)))?;
            zip.write_all(data)?;
        }

        zip.finish()
            .map_err(|e| VaultError::Invalid(crate::trf!("Erro ao finalizar arquivo .sbackup: {}", "Error finishing the .sbackup file: {}", e)))?;
    }

    // `rename` replaces an existing destination in one step; the old backup is never deleted first.
    fs::rename(&tmp_path, dest_path)?;

    let total_bytes = fs::metadata(dest_path)?.len();

    Ok(BackupExportReport {
        backup_path: dest_path.to_string_lossy().to_string(),
        vault_name: vault_name.to_string(),
        encrypted: envelope.encrypted,
        blob_count: blobs.len(),
        total_bytes,
        created_at: now,
    })
}

/// Inspects a `.sbackup` archive and returns its verified manifest without extracting.
pub fn inspect_sbackup(backup_path: &Path) -> Result<BackupManifest, VaultError> {
    let file = File::open(backup_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| VaultError::Invalid(crate::trf!("Arquivo .sbackup inválido: {}", "Invalid .sbackup file: {}", e)))?;
    let mut manifest_entry = archive
        .by_name(MANIFEST_FILENAME)
        .map_err(|_| VaultError::Invalid(crate::i18n::tr("Backup não contém manifest.json válido.", "The backup has no valid manifest.json.").into()))?;
    let mut raw = Vec::new();
    manifest_entry.read_to_end(&mut raw)?;
    let manifest: BackupManifest = serde_json::from_slice(&raw)?;
    if manifest.magic != BACKUP_MAGIC {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "Assinatura do backup inválida (não é um arquivo .sbackup do A Note).",
                "Invalid backup signature (not a valid A Note .sbackup archive).",
            )
            .into(),
        ));
    }
    Ok(manifest)
}

/// Validates integrity and restores a `.sbackup` archive into `target_dir`.
pub fn restore_sbackup_to_dir(
    backup_path: &Path,
    target_dir: &Path,
) -> Result<(BackupManifest, usize), VaultError> {
    if target_dir.join(VAULT_FILENAME).exists() {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "A pasta de destino já contém um vault.snote. Escolha uma pasta vazia.",
                "The destination folder already holds a vault.snote. Choose an empty folder.",
            )
            .into(),
        ));
    }

    let file = File::open(backup_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| VaultError::Invalid(crate::trf!("Arquivo .sbackup inválido: {}", "Invalid .sbackup file: {}", e)))?;

    // 1. Read & verify manifest
    let manifest: BackupManifest = {
        let mut entry = archive
            .by_name(MANIFEST_FILENAME)
            .map_err(|_| VaultError::Invalid(crate::i18n::tr("Manifesto ausente no arquivo .sbackup.", "The .sbackup file has no manifest.").into()))?;
        let mut raw = Vec::new();
        entry.read_to_end(&mut raw)?;
        let m: BackupManifest = serde_json::from_slice(&raw)?;
        if m.magic != BACKUP_MAGIC {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Assinatura inválida no arquivo .sbackup.", "Invalid signature in the .sbackup file.").into(),
            ));
        }
        m
    };

    // 2. Read & verify vault.snote SHA-256 + envelope magic
    let vault_bytes = {
        let mut entry = archive
            .by_name(VAULT_FILENAME)
            .map_err(|_| VaultError::Invalid(crate::i18n::tr("Arquivo vault.snote ausente no backup.", "The backup has no vault.snote file.").into()))?;
        let mut raw = Vec::new();
        entry.read_to_end(&mut raw)?;
        raw
    };
    let actual_sha = sha256_hex(&vault_bytes);
    if actual_sha != manifest.vault_sha256 {
        return Err(VaultError::Invalid(
            crate::i18n::tr("Falha na verificação de integridade (SHA-256 do vault.snote não confere). Backup corrompido ou adulterado.", "Integrity check failed (the SHA-256 of vault.snote does not match). The backup is corrupted or was tampered with.").into(),
        ));
    }
    let env: VaultFileEnvelope = serde_json::from_slice(&vault_bytes)?;
    match env.format() {
        VaultFormat::Supported => {}
        VaultFormat::TooNew => {
            return Err(VaultError::Invalid(
                crate::i18n::tr(
                    "Este backup foi criado por uma versão mais nova do A Note. Atualize o aplicativo para restaurá-lo.",
                    "This backup was created by a newer version of A Note. Update the app to restore it.",
                )
                .into(),
            ))
        }
        VaultFormat::NotAVault => {
            return Err(VaultError::Invalid(
                crate::i18n::tr("Conteúdo vault.snote inválido dentro do backup.", "Invalid vault.snote content in the backup.").into(),
            ))
        }
    }

    // 3. Read all blobs into memory (validating names) before writing to disk
    let mut restored_blobs: Vec<(String, Vec<u8>)> = Vec::with_capacity(manifest.blob_hashes.len());
    for hash in &manifest.blob_hashes {
        if !hash.chars().all(|c| c.is_ascii_hexdigit()) || hash.len() < 16 {
            return Err(VaultError::Invalid(crate::trf!(
                "Hash de anexo inválido no manifesto do backup: {}", "Invalid attachment hash in the backup manifest: {}",
                hash
            )));
        }
        let zip_name = format!("{}/{}.sblob", BLOBS_DIRNAME, hash);
        let mut entry = archive.by_name(&zip_name).map_err(|_| {
            VaultError::Invalid(crate::trf!(
                "Anexo {} listado no manifesto não foi encontrado no backup.", "Attachment {} listed in the manifest was not found in the backup.",
                zip_name
            ))
        })?;
        let mut raw = Vec::new();
        entry.read_to_end(&mut raw)?;
        restored_blobs.push((hash.clone(), raw));
    }

    // 4. Write atomically to target_dir
    fs::create_dir_all(target_dir)?;
    fs::write(target_dir.join(VAULT_FILENAME), &vault_bytes)?;
    if !restored_blobs.is_empty() {
        let blobs_dir = target_dir.join(BLOBS_DIRNAME);
        fs::create_dir_all(&blobs_dir)?;
        for (hash, data) in &restored_blobs {
            fs::write(blobs_dir.join(format!("{}.sblob", hash)), data)?;
        }
    }

    Ok((manifest, restored_blobs.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{create_key_slot, encrypt_blob, encrypt_payload_bytes, Dek};
    use crate::models::{KeySlotKind, VaultPayload, VAULT_MAGIC, VAULT_SCHEMA_VERSION};

    #[test]
    fn export_and_restore_encrypted_sbackup_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("anote_backup_test_{}", uuid::Uuid::new_v4()));
        let src_dir = tmp.join("src_vault");
        let dst_dir = tmp.join("restored_vault");
        let backup_file = tmp.join("meu_cofre.sbackup");
        fs::create_dir_all(src_dir.join(BLOBS_DIRNAME)).unwrap();

        let dek = Dek::generate();
        let slot = create_key_slot(&dek, "Senha123!", KeySlotKind::Password, "Senha".into()).unwrap();
        let payload = VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: "vault-test-1".into(),
            updated_at: Utc::now().to_rfc3339(),
            ..Default::default()
        };
        let (nonce, ct) = encrypt_payload_bytes(&dek, &serde_json::to_vec(&payload).unwrap()).unwrap();
        let env = VaultFileEnvelope {
            magic: VAULT_MAGIC.into(),
            version: VAULT_SCHEMA_VERSION,
            vault_id: "vault-test-1".into(),
            encrypted: true,
            key_slots: vec![slot],
            nonce_b64: Some(nonce),
            ciphertext_b64: Some(ct),
            plaintext_payload: None,
        };
        fs::write(
            src_dir.join(VAULT_FILENAME),
            serde_json::to_vec_pretty(&env).unwrap(),
        )
        .unwrap();

        let blob_plain = b"fake-png-bytes-for-test";
        let blob_hash = sha256_hex(blob_plain);
        let blob_enc = encrypt_blob(&dek, blob_plain).unwrap();
        fs::write(
            src_dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", blob_hash)),
            &blob_enc,
        )
        .unwrap();

        let export_report = export_vault_to_sbackup(&src_dir, "Meu Cofre", &backup_file).unwrap();
        assert_eq!(export_report.blob_count, 1);
        assert!(export_report.encrypted);
        assert!(backup_file.exists());

        let manifest = inspect_sbackup(&backup_file).unwrap();
        assert_eq!(manifest.vault_id, "vault-test-1");
        assert_eq!(manifest.blob_hashes, vec![blob_hash.clone()]);

        let (restored_manifest, restored_blobs) = restore_sbackup_to_dir(&backup_file, &dst_dir).unwrap();
        assert_eq!(restored_manifest.vault_id, "vault-test-1");
        assert_eq!(restored_blobs, 1);
        assert_eq!(
            fs::read(src_dir.join(VAULT_FILENAME)).unwrap(),
            fs::read(dst_dir.join(VAULT_FILENAME)).unwrap()
        );
        assert_eq!(
            fs::read(src_dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", blob_hash))).unwrap(),
            fs::read(dst_dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", blob_hash))).unwrap()
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
