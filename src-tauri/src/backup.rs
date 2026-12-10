use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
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
/// Largest `manifest.json` read from a backup. It is the only compressed part of the archive, so
/// the only one that can unpack to more than the file holds; an attachment takes about 70 bytes
/// of it.
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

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

fn open_archive(backup_path: &Path) -> Result<ZipArchive<File>, VaultError> {
    let file = File::open(backup_path)?;
    ZipArchive::new(file)
        .map_err(|e| VaultError::Invalid(crate::trf!("Arquivo .sbackup inválido: {}", "Invalid .sbackup file: {}", e)))
}

/// The manifest of a backup, checked: its size, its signature and the list of attachments (only
/// names the app writes, each one once).
fn read_manifest(archive: &mut ZipArchive<File>) -> Result<BackupManifest, VaultError> {
    let entry = archive
        .by_name(MANIFEST_FILENAME)
        .map_err(|_| VaultError::Invalid(crate::i18n::tr("Backup não contém manifest.json válido.", "The backup has no valid manifest.json.").into()))?;
    let mut raw = Vec::new();
    entry.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "A lista de anexos deste backup (manifest.json) é maior do que o A Note aceita. O arquivo não foi aberto.",
                "This backup's list of attachments (manifest.json) is larger than A Note accepts. The file was not opened.",
            )
            .into(),
        ));
    }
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
    // Compared without case: on Windows two names that differ only in case are the same file
    let mut seen = HashSet::with_capacity(manifest.blob_hashes.len());
    for hash in &manifest.blob_hashes {
        if !hash.chars().all(|c| c.is_ascii_hexdigit()) || hash.len() < 16 {
            return Err(VaultError::Invalid(crate::trf!(
                "Hash de anexo inválido no manifesto do backup: {}", "Invalid attachment hash in the backup manifest: {}",
                hash
            )));
        }
        if !seen.insert(hash.to_ascii_lowercase()) {
            return Err(VaultError::Invalid(crate::trf!(
                "O manifesto do backup lista o mesmo anexo mais de uma vez: {}", "The backup manifest lists the same attachment more than once: {}",
                hash
            )));
        }
    }
    Ok(manifest)
}

/// Copies out a part of the backup that A Note writes without compression: the vault file and
/// each attachment. Such a part cannot unpack to more than the archive holds, which is what
/// keeps a small file from filling the memory or the disk. `budget` is what is left of the
/// archive's size, so parts made to share the same bytes of the file are not copied out again
/// and again either.
fn copy_stored_entry(
    archive: &mut ZipArchive<File>,
    name: &str,
    missing: impl FnOnce() -> String,
    budget: &mut u64,
    out: &mut dyn Write,
) -> Result<(), VaultError> {
    let mut entry = archive.by_name(name).map_err(|_| VaultError::Invalid(missing()))?;
    if entry.compression() != CompressionMethod::Stored {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "Este .sbackup foi compactado de novo por outro programa: o A Note grava o cofre e os anexos sem compactação, e só restaura backups assim. Use o arquivo original; se só existir este, as ferramentas de recuperação (docs/recovery.md) ainda o abrem.",
                "This .sbackup was compressed again by another program: A Note writes the vault and the attachments uncompressed, and only restores backups like that. Use the original file; if this is the only one, the recovery tools (docs/recovery.md) still open it.",
            )
            .into(),
        ));
    }
    // Read to its end whenever it fits, so the archive's own checksum of the part is verified
    let copied = io::copy(&mut (&mut entry).take(budget.saturating_add(1)), out)?;
    if copied > *budget {
        return Err(VaultError::Invalid(
            crate::i18n::tr(
                "Este .sbackup está danificado ou foi adulterado: o conteúdo declarado é maior do que o próprio arquivo.",
                "This .sbackup is damaged or was tampered with: the content it declares is larger than the file itself.",
            )
            .into(),
        ));
    }
    *budget -= copied;
    Ok(())
}

/// Inspects a `.sbackup` archive and returns its verified manifest without extracting.
pub fn inspect_sbackup(backup_path: &Path) -> Result<BackupManifest, VaultError> {
    read_manifest(&mut open_archive(backup_path)?)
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

    let mut archive = open_archive(backup_path)?;

    // 1. Read & verify manifest
    let manifest = read_manifest(&mut archive)?;
    let mut budget = fs::metadata(backup_path)?.len();

    // 2. Read & verify vault.snote SHA-256 + envelope magic
    let mut vault_bytes = Vec::new();
    copy_stored_entry(
        &mut archive,
        VAULT_FILENAME,
        || crate::i18n::tr("Arquivo vault.snote ausente no backup.", "The backup has no vault.snote file.").into(),
        &mut budget,
        &mut vault_bytes,
    )?;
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

    // 3. Attachments go one at a time from the archive to a folder of their own inside
    //    `target_dir`, never all in memory. They only move to `blobs/` once every one of them
    //    was copied, and `vault.snote` is written last: the folder only looks like a vault when
    //    it is whole.
    let created_target = !target_dir.exists();
    fs::create_dir_all(target_dir)?;
    let staging = target_dir.join(format!(".restoring-{}", uuid::Uuid::new_v4()));
    let restored = (|| -> Result<(), VaultError> {
        if !manifest.blob_hashes.is_empty() {
            fs::create_dir_all(&staging)?;
            for hash in &manifest.blob_hashes {
                let file_name = format!("{}.sblob", hash);
                let zip_name = format!("{}/{}", BLOBS_DIRNAME, file_name);
                let mut out = File::create(staging.join(&file_name))?;
                copy_stored_entry(
                    &mut archive,
                    &zip_name,
                    || {
                        crate::trf!(
                            "Anexo {} listado no manifesto não foi encontrado no backup.", "Attachment {} listed in the manifest was not found in the backup.",
                            zip_name
                        )
                    },
                    &mut budget,
                    &mut out,
                )?;
            }
            let blobs_dir = target_dir.join(BLOBS_DIRNAME);
            fs::create_dir_all(&blobs_dir)?;
            for hash in &manifest.blob_hashes {
                let file_name = format!("{}.sblob", hash);
                fs::rename(staging.join(&file_name), blobs_dir.join(&file_name))?;
            }
        }
        crate::vault::atomic_write(&target_dir.join(VAULT_FILENAME), &vault_bytes)
    })();
    let _ = fs::remove_dir_all(&staging);
    if let Err(err) = restored {
        // A folder made for this restore holds nothing else: it goes away with what was copied
        if created_target {
            let _ = fs::remove_dir_all(target_dir);
        }
        return Err(err);
    }

    let blob_count = manifest.blob_hashes.len();
    Ok((manifest, blob_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{create_key_slot, encrypt_blob, encrypt_payload_bytes, Dek};
    use crate::models::{KeySlotKind, VaultPayload, VAULT_MAGIC, VAULT_SCHEMA_VERSION};
    use std::path::PathBuf;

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

        // Nothing of the folder the attachments pass through is left
        let leftovers: Vec<String> = fs::read_dir(&dst_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(".restoring-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        let _ = fs::remove_dir_all(&tmp);
    }

    fn test_base() -> PathBuf {
        let base = std::env::temp_dir().join(format!("anote_backup_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        base
    }

    /// A backup, as the app writes it, of a vault without encryption holding these attachments.
    fn sample_backup(base: &Path, blobs: &[&[u8]]) -> PathBuf {
        let src_dir = base.join("cofre");
        fs::create_dir_all(src_dir.join(BLOBS_DIRNAME)).unwrap();
        let env = VaultFileEnvelope {
            magic: VAULT_MAGIC.into(),
            version: VAULT_SCHEMA_VERSION,
            vault_id: "vault-test-2".into(),
            encrypted: false,
            key_slots: vec![],
            nonce_b64: None,
            ciphertext_b64: None,
            plaintext_payload: Some(VaultPayload {
                version: VAULT_SCHEMA_VERSION,
                vault_id: "vault-test-2".into(),
                updated_at: Utc::now().to_rfc3339(),
                ..Default::default()
            }),
        };
        fs::write(src_dir.join(VAULT_FILENAME), serde_json::to_vec(&env).unwrap()).unwrap();
        for data in blobs {
            let name = format!("{}.sblob", sha256_hex(data));
            fs::write(src_dir.join(BLOBS_DIRNAME).join(name), data).unwrap();
        }
        let archive = base.join("original.sbackup");
        export_vault_to_sbackup(&src_dir, "Cofre", &archive).unwrap();
        archive
    }

    /// How the app writes each part of a backup.
    fn as_the_app_writes(name: &str) -> CompressionMethod {
        if name == MANIFEST_FILENAME {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        }
    }

    /// The parts of `backup` written again to another archive, each one as `edit` gives it back.
    fn rewritten(
        backup: &Path,
        edit: impl Fn(&str, Vec<u8>) -> (Vec<u8>, CompressionMethod),
    ) -> PathBuf {
        let dest = backup.with_file_name("alterado.sbackup");
        let mut archive = open_archive(backup).unwrap();
        let mut zip = ZipWriter::new(File::create(&dest).unwrap());
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let name = entry.name().unwrap().to_string();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            let (content, method) = edit(&name, content);
            zip.start_file(&name, SimpleFileOptions::default().compression_method(method))
                .unwrap();
            zip.write_all(&content).unwrap();
        }
        zip.finish().unwrap();
        dest
    }

    fn refusal(result: Result<(BackupManifest, usize), VaultError>) -> String {
        result.err().expect("the backup should be refused").to_string()
    }

    #[test]
    fn backup_with_several_attachments_is_restored_one_file_at_a_time() {
        let base = test_base();
        let big = vec![7u8; 300_000];
        let blobs: [&[u8]; 3] = [b"primeiro", b"", &big];
        let archive = sample_backup(&base, &blobs);
        let dest = base.join("destino");

        let (manifest, count) = restore_sbackup_to_dir(&archive, &dest).unwrap();
        assert_eq!(count, 3);
        assert_eq!(manifest.blob_hashes.len(), 3);
        for data in blobs {
            let restored = dest.join(BLOBS_DIRNAME).join(format!("{}.sblob", sha256_hex(data)));
            assert_eq!(fs::read(restored).unwrap(), data);
        }
        let names: Vec<String> = fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 2, "only vault.snote and blobs/: {names:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn backup_compressed_again_by_another_program_is_refused() {
        let base = test_base();
        let archive = sample_backup(&base, &[b"anexo"]);
        let recompressed = rewritten(&archive, |_, content| (content, CompressionMethod::Deflated));
        let dest = base.join("destino");

        let message = refusal(restore_sbackup_to_dir(&recompressed, &dest));
        assert!(
            message.contains("compactado de novo") || message.contains("compressed again"),
            "{message}"
        );
        assert!(!dest.exists());
        // The list of attachments is still read: it is the part the app itself compresses
        assert_eq!(inspect_sbackup(&recompressed).unwrap().blob_hashes.len(), 1);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_that_fails_at_an_attachment_leaves_nothing_behind() {
        let base = test_base();
        let (first, second): (&[u8], &[u8]) = (b"um anexo", b"outro anexo");
        let archive = sample_backup(&base, &[first, second]);
        // The export lists the attachments by name: the last one is the one that fails
        let last = sha256_hex(first).max(sha256_hex(second));
        let last_entry = format!("{}/{}.sblob", BLOBS_DIRNAME, last);
        let damaged = rewritten(&archive, |name, content| {
            let method = if name == last_entry {
                CompressionMethod::Deflated
            } else {
                as_the_app_writes(name)
            };
            (content, method)
        });

        // A folder made for the restore goes away
        let new_dest = base.join("destino");
        refusal(restore_sbackup_to_dir(&damaged, &new_dest));
        assert!(!new_dest.exists());

        // A folder that was already there keeps what it had, and gets nothing
        let old_dest = base.join("pasta-do-usuario");
        fs::create_dir_all(&old_dest).unwrap();
        fs::write(old_dest.join("outro.txt"), b"do usuario").unwrap();
        refusal(restore_sbackup_to_dir(&damaged, &old_dest));
        let names: Vec<String> = fs::read_dir(&old_dest)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["outro.txt".to_string()]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn manifest_listing_an_attachment_twice_is_refused() {
        let base = test_base();
        let archive = sample_backup(&base, &[b"anexo"]);
        let repeated = rewritten(&archive, |name, content| {
            if name != MANIFEST_FILENAME {
                return (content, as_the_app_writes(name));
            }
            let mut manifest: BackupManifest = serde_json::from_slice(&content).unwrap();
            // Same file on Windows, whatever the case
            let again = manifest.blob_hashes[0].to_uppercase();
            manifest.blob_hashes.push(again);
            (serde_json::to_vec(&manifest).unwrap(), CompressionMethod::Deflated)
        });
        let dest = base.join("destino");

        assert!(inspect_sbackup(&repeated).is_err());
        let message = refusal(restore_sbackup_to_dir(&repeated, &dest));
        assert!(message.contains("mais de uma vez") || message.contains("more than once"), "{message}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn manifest_that_unpacks_to_more_than_the_limit_is_refused() {
        let base = test_base();
        let archive = sample_backup(&base, &[]);
        // Valid JSON followed by blanks: a few kilobytes in the archive, past the limit unpacked
        let inflated = rewritten(&archive, |name, mut content| {
            if name == MANIFEST_FILENAME {
                content.resize(MAX_MANIFEST_BYTES as usize + 1, b' ');
            }
            (content, as_the_app_writes(name))
        });
        assert!(fs::metadata(&inflated).unwrap().len() < 1024 * 1024);
        let dest = base.join("destino");

        assert!(inspect_sbackup(&inflated).is_err());
        let message = refusal(restore_sbackup_to_dir(&inflated, &dest));
        assert!(message.contains("manifest.json"), "{message}");
        assert!(!dest.exists());

        // At the limit itself it is still read
        let at_limit = rewritten(&archive, |name, mut content| {
            if name == MANIFEST_FILENAME {
                content.resize(MAX_MANIFEST_BYTES as usize, b' ');
            }
            (content, as_the_app_writes(name))
        });
        assert!(inspect_sbackup(&at_limit).is_ok());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn part_larger_than_what_is_left_of_the_archive_is_refused() {
        let base = test_base();
        let archive_path = sample_backup(&base, &[b"anexo"]);
        let vault_len = fs::metadata(base.join("cofre").join(VAULT_FILENAME)).unwrap().len();
        let mut archive = open_archive(&archive_path).unwrap();
        let missing = || String::from("ausente");

        // Exactly what fits is copied, and counted
        let mut budget = vault_len;
        let mut out = Vec::new();
        copy_stored_entry(&mut archive, VAULT_FILENAME, missing, &mut budget, &mut out).unwrap();
        assert_eq!(out.len() as u64, vault_len);
        assert_eq!(budget, 0);

        // One byte short, it is refused
        let mut budget = vault_len - 1;
        let mut out = Vec::new();
        let refused = copy_stored_entry(&mut archive, VAULT_FILENAME, missing, &mut budget, &mut out);
        assert!(refused.is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
