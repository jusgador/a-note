//! Regression tests for what an outdated or hostile copy of the vault (cloud, synced folder,
//! other device) must not be able to do.

use super::*;
use crate::models::CloudProvider;

const OLD_PASSWORD: &str = "senha-antiga";
const NEW_PASSWORD: &str = "senha-nova-123";

struct TestVault {
    mgr: VaultManager,
    id: String,
    dir: PathBuf,
}

impl TestVault {
    fn new(password: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("anote_sec_test_{}", Uuid::new_v4()));
        let mut mgr = VaultManager {
            registry: RegistryFile::default(),
            unlocked: HashMap::new(),
        };
        let created = mgr
            .create_vault(
                "Teste".into(),
                Some(dir.to_string_lossy().into()),
                password.is_some(),
                password.map(str::to_string),
            )
            .unwrap();
        Self {
            id: created.summary.id,
            mgr,
            dir,
        }
    }

    /// Same vault registered on a second device, with its own folder.
    fn clone_to_other_device(&self, password: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("anote_sec_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(VAULT_FILENAME), self.file()).unwrap();
        let mut mgr = VaultManager {
            registry: RegistryFile::default(),
            unlocked: HashMap::new(),
        };
        let summary = mgr
            .register_existing_vault("Outro".into(), dir.to_string_lossy().into())
            .unwrap();
        if password.is_some() {
            mgr.unlock_vault(&summary.id, password.map(str::to_string))
                .unwrap();
        }
        Self {
            id: summary.id,
            mgr,
            dir,
        }
    }

    fn file(&self) -> Vec<u8> {
        fs::read(self.dir.join(VAULT_FILENAME)).unwrap()
    }

    fn envelope(&self) -> VaultFileEnvelope {
        serde_json::from_slice(&self.file()).unwrap()
    }

    fn write_file(&self, env: &VaultFileEnvelope) {
        fs::write(
            self.dir.join(VAULT_FILENAME),
            serde_json::to_vec(env).unwrap(),
        )
        .unwrap();
    }

    fn opens_with(&mut self, password: &str) -> bool {
        self.mgr.lock_vault(&self.id);
        self.mgr
            .unlock_vault(&self.id, Some(password.into()))
            .is_ok()
    }

    fn first_note(&self) -> Note {
        self.mgr.get_notes(&self.id).unwrap()[0].clone()
    }

    fn merge(&mut self, bytes: &[u8]) -> Result<RemoteMergeOutcome, VaultError> {
        self.mgr
            .merge_remote_envelope_bytes(&self.id, bytes, "google-drive")
    }

    fn attach(&mut self, note: &mut Note, content: &[u8]) -> PathBuf {
        let meta = self
            .mgr
            .save_blob(
                &self.id,
                "a.txt".into(),
                "text/plain".into(),
                B64.encode(content),
            )
            .unwrap();
        let path = self
            .dir
            .join(BLOBS_DIRNAME)
            .join(format!("{}.sblob", meta.hash));
        note.attachments.push(meta);
        *note = self.mgr.save_note(&self.id, note.clone()).unwrap();
        path
    }

    fn link_to_cloud(&mut self) {
        let cfg = CloudSyncConfig {
            provider: CloudProvider::GoogleDrive,
            remote_folder_id: "folder".into(),
            remote_folder_name: "folder".into(),
            auto_sync: true,
            sync_interval_seconds: 300,
            sync_on_save: true,
            last_synced_at: None,
            last_sync_status: None,
            remote_vault_file_id: None,
        };
        self.mgr.set_cloud_sync(&self.id, Some(cfg)).unwrap();
    }
}

impl Drop for TestVault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// What someone able to write to the synced folder, but without any key, can produce.
fn forge_open_copy(env: &VaultFileEnvelope, notes: Vec<Note>) -> VaultFileEnvelope {
    VaultFileEnvelope {
        encrypted: false,
        nonce_b64: None,
        ciphertext_b64: None,
        plaintext_payload: Some(VaultPayload {
            version: VAULT_SCHEMA_VERSION,
            vault_id: env.vault_id.clone(),
            updated_at: Utc::now().to_rfc3339(),
            notes,
            ..Default::default()
        }),
        ..env.clone()
    }
}

fn evil_note(base: &Note) -> Note {
    Note {
        id: "evil".into(),
        content_html: "<img src=x onerror=alert(1)>".into(),
        ..base.clone()
    }
}

// ---------------------------------------------------------------------------
// 1. Revoked passwords and keys stay revoked
// ---------------------------------------------------------------------------

#[test]
fn old_password_stays_revoked_after_merging_older_copies() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let old_copy = v.file();
    v.mgr.change_password(&v.id, NEW_PASSWORD.into()).unwrap();

    // Cloud
    let outcome = v.merge(&old_copy).unwrap();
    assert!(outcome.should_upload, "the revocation must reach the cloud");
    assert!(!v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(NEW_PASSWORD));

    // Synced folder: older file dropped over ours, then picked up by the watcher
    fs::write(v.dir.join(VAULT_FILENAME), &old_copy).unwrap();
    v.mgr.sync_external_disk_change(&v.id).unwrap();
    assert!(!v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(NEW_PASSWORD));

    // Synced folder: older file picked up by the merge that precedes every save
    fs::write(v.dir.join(VAULT_FILENAME), &old_copy).unwrap();
    v.mgr.save_note(&v.id, v.first_note()).unwrap();
    assert!(!v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(NEW_PASSWORD));
}

#[test]
fn revocation_reaches_other_devices_and_converges() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    a.mgr.change_password(&a.id, NEW_PASSWORD.into()).unwrap();

    let outcome = b.merge(&a.file()).unwrap();
    assert!(!outcome.should_upload, "B has nothing A lacks");
    assert!(!b.opens_with(OLD_PASSWORD));
    assert!(b.opens_with(NEW_PASSWORD));
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn slot_revoked_elsewhere_is_refused_even_if_still_listed_in_the_file() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let old_slot = v.envelope().key_slots[0].clone();
    v.mgr.change_password(&v.id, NEW_PASSWORD.into()).unwrap();

    let mut env = v.envelope();
    env.key_slots.push(old_slot);
    v.write_file(&env);
    assert!(!v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(NEW_PASSWORD));
}

#[test]
fn removed_key_stays_removed_but_new_keys_still_sync() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let recovery = a
        .envelope()
        .key_slots
        .iter()
        .find(|s| s.kind == KeySlotKind::RecoveryKey)
        .unwrap()
        .id
        .clone();
    a.mgr.remove_key_slot(&a.id, &recovery).unwrap();

    let dek = b.mgr.get_vault_dek_clone(&b.id).unwrap();
    let added = create_key_slot(&dek, "k", KeySlotKind::Keyfile, "Pendrive".into()).unwrap();
    b.mgr.add_key_slot(&b.id, added.clone()).unwrap();

    a.merge(&b.file()).unwrap();
    let ids: Vec<String> = a.envelope().key_slots.into_iter().map(|s| s.id).collect();
    assert!(!ids.contains(&recovery));
    assert!(ids.contains(&added.id));
}

#[test]
fn crossed_revocations_never_leave_a_vault_without_keys() {
    let slot = |id: &str| KeySlot {
        id: id.into(),
        kind: KeySlotKind::Password,
        label: String::new(),
        salt_b64: String::new(),
        nonce_b64: String::new(),
        wrapped_dek_b64: String::new(),
        created_at: String::new(),
        requires_password: false,
        credential_id_b64: None,
        hmac_salt_b64: None,
        device_name: None,
    };
    let revoked = [
        RevokedKeySlot {
            id: "x".into(),
            revoked_at: "2026-01-01T00:00:00+00:00".into(),
        },
        RevokedKeySlot {
            id: "y".into(),
            revoked_at: "2026-01-02T00:00:00+00:00".into(),
        },
    ];
    let ids = |s: Vec<KeySlot>| s.into_iter().map(|k| k.id).collect::<Vec<_>>();
    // Each device kept a different slot: both must settle on the same one
    let from_a = merge_key_slots(&[slot("x")], &[slot("y")], &revoked);
    let from_b = merge_key_slots(&[slot("y")], &[slot("x")], &revoked);
    assert_eq!(ids(from_a), vec!["y"]);
    assert_eq!(ids(from_b), vec!["y"]);
}

// ---------------------------------------------------------------------------
// 2. An encrypted vault never accepts or produces clear text
// ---------------------------------------------------------------------------

#[test]
fn unencrypted_cloud_copy_cannot_inject_notes() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let before = v.file();
    let forged = forge_open_copy(&v.envelope(), vec![evil_note(&v.first_note())]);

    assert!(v.merge(&serde_json::to_vec(&forged).unwrap()).is_err());
    assert!(v.mgr.get_note(&v.id, "evil").is_err());
    assert_eq!(v.file(), before, "local vault must be untouched");
}

#[test]
fn unencrypted_file_in_synced_folder_cannot_inject_notes_or_downgrade() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    // Emptied vault: the case where the old merge adopted the unencrypted envelope
    let first = v.first_note();
    v.mgr.delete_note_permanently(&v.id, &first.id).unwrap();

    for through_watcher in [true, false] {
        v.write_file(&forge_open_copy(&v.envelope(), vec![evil_note(&first)]));
        if through_watcher {
            v.mgr.sync_external_disk_change(&v.id).unwrap();
            assert!(v.envelope().encrypted, "encrypted copy must be restored");
        }
        let mut note = v.mgr.create_quick_note(&v.id).unwrap();
        note.plain_text = "SEGREDO-EM-CLARO".into();
        v.mgr.save_note(&v.id, note).unwrap();

        assert!(v.envelope().encrypted);
        assert!(!String::from_utf8_lossy(&v.file()).contains("SEGREDO-EM-CLARO"));
        assert!(v.mgr.get_note(&v.id, "evil").is_err());
    }
    let set_aside = fs::read_dir(&v.dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".rejected-"))
        .count();
    assert!(set_aside >= 1, "refused file is kept for manual recovery");
    assert!(v.opens_with(OLD_PASSWORD));
}

#[test]
fn unencrypted_conflict_copy_is_ignored() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let forged = forge_open_copy(&v.envelope(), vec![evil_note(&v.first_note())]);
    let conflict = v.dir.join("vault (1).snote");
    fs::write(&conflict, serde_json::to_vec(&forged).unwrap()).unwrap();

    assert!(v.mgr.sync_external_disk_change(&v.id).unwrap().is_none());
    assert!(v.mgr.get_note(&v.id, "evil").is_err());
    assert!(conflict.exists());
}

#[test]
fn locked_vault_replaced_by_open_file_does_not_open() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    v.mgr.lock_vault(&v.id);
    v.write_file(&forge_open_copy(&v.envelope(), vec![]));

    assert!(v.mgr.unlock_vault(&v.id, None).is_err());
    assert!(v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).is_err());
    assert!(v.mgr.registry.vaults[0].encrypted);
}

#[test]
fn open_vaults_keep_merging_normally() {
    let mut a = TestVault::new(None);
    let mut b = a.clone_to_other_device(None);
    let note = b.mgr.create_quick_note(&b.id).unwrap();

    let outcome = a.merge(&b.file()).unwrap();
    assert_eq!(outcome.report.notes_added, 1);
    assert!(a.mgr.get_note(&a.id, &note.id).is_ok());
}

#[test]
fn device_with_open_copy_locks_instead_of_overwriting_encrypted_file() {
    for through_watcher in [true, false] {
        let mut a = TestVault::new(None);
        let mut b = a.clone_to_other_device(None);
        a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
        fs::write(b.dir.join(VAULT_FILENAME), a.file()).unwrap();

        if through_watcher {
            b.mgr.sync_external_disk_change(&b.id).unwrap();
            assert!(!b.mgr.unlocked.contains_key(&b.id));
            assert!(b.mgr.registry.vaults[0].encrypted);
            assert!(b.opens_with(NEW_PASSWORD));
        } else {
            assert!(b.mgr.create_quick_note(&b.id).is_err());
        }
        assert!(b.envelope().encrypted);
    }
}

// ---------------------------------------------------------------------------
// 3. Enabling encryption cleans up what was already in the cloud / folder
// ---------------------------------------------------------------------------

#[test]
fn open_cloud_copy_is_merged_and_replaced_only_right_after_enabling_encryption() {
    let mut a = TestVault::new(None);
    a.link_to_cloud();
    let mut b = a.clone_to_other_device(None);
    let from_b = b.mgr.create_quick_note(&b.id).unwrap();
    let cloud = b.file();

    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
    let outcome = a.merge(&cloud).unwrap();
    assert!(outcome.should_upload && outcome.replace_remote);
    assert!(a.mgr.get_note(&a.id, &from_b.id).is_ok(), "edits from B are kept");
    assert!(a.envelope().encrypted);

    a.mgr.clear_accept_open_remote(&a.id).unwrap();
    assert!(a.merge(&cloud).is_err(), "from now on open copies are refused");
}

#[test]
fn blob_policy_tells_encrypted_blobs_from_open_leftovers() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let path = v.attach(&mut note, b"anexo secreto");
    let hash = note.attachments[0].hash.clone();
    let open_bytes = fs::read(&path).unwrap();
    assert!(v.mgr.blob_sync_policy(&v.id).unwrap().is_valid(&hash, &open_bytes));

    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();
    let encrypted_bytes = fs::read(&path).unwrap();
    assert_ne!(open_bytes.len(), encrypted_bytes.len(), "cloud sync compares sizes");

    let policy = v.mgr.blob_sync_policy(&v.id).unwrap();
    assert!(policy.is_valid(&hash, &encrypted_bytes));
    assert!(!policy.is_valid(&hash, &open_bytes), "would be sent in clear");

    // Downloading an open leftover: right content is encrypted first, anything else is discarded
    let stored = policy.accept_download(&hash, open_bytes).unwrap();
    assert!(policy.is_valid(&hash, &stored));
    assert!(policy.accept_download(&hash, b"adulterado".to_vec()).is_none());

    let importing = BlobSyncPolicy {
        encrypted: true,
        dek: None,
        dead: HashSet::new(),
    };
    assert!(importing.accept_download(&hash, encrypted_bytes).is_some());
    assert!(importing.accept_download(&hash, b"anexo secreto".to_vec()).is_none());
}

#[test]
fn enabling_encryption_removes_open_archived_conflict_copies() {
    let mut v = TestVault::new(None);
    let archived = v.dir.join("vault (1).snote.merged");
    fs::write(&archived, v.file()).unwrap();
    let unrelated = v.dir.join("vault-receitas.snote.merged");
    fs::write(&unrelated, b"nao e um cofre").unwrap();

    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();
    assert!(!archived.exists());
    assert!(unrelated.exists());
}

// ---------------------------------------------------------------------------
// 5. Permanently deleted notes and their attachments stay deleted
// ---------------------------------------------------------------------------

#[test]
fn deleted_note_and_attachment_do_not_come_back() {
    let mut a = TestVault::new(None);
    let mut note = a.first_note();
    let blob = a.attach(&mut note, b"anexo");
    let hash = note.attachments[0].hash.clone();
    let old_copy = a.file();
    let mut b = a.clone_to_other_device(None);
    let b_blob = b.dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", hash));
    fs::create_dir_all(b_blob.parent().unwrap()).unwrap();
    fs::copy(&blob, &b_blob).unwrap();

    a.mgr.delete_note_permanently(&a.id, &note.id).unwrap();
    assert!(!blob.exists());
    assert!(a.merge(&old_copy).unwrap().should_upload);
    assert!(a.mgr.get_note(&a.id, &note.id).is_err());
    assert!(a.mgr.blob_sync_policy(&a.id).unwrap().dead.contains(&hash));

    // A late autosave from a window still showing the note must not recreate it
    assert!(a.mgr.save_note(&a.id, note.clone()).is_err());

    // Other device learns about the deletion
    let outcome = b.merge(&a.file()).unwrap();
    assert_eq!(outcome.report.removed_note_ids, vec![note.id.clone()]);
    assert!(!outcome.should_upload);
    assert!(b.mgr.get_note(&b.id, &note.id).is_err());
    assert!(!b_blob.exists());
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn emptying_trash_is_also_permanent() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    note.deleted_at = Some(Utc::now().to_rfc3339());
    let blob = v.attach(&mut note, b"anexo");
    let old_copy = v.file();

    v.mgr.empty_trash(&v.id).unwrap();
    v.merge(&old_copy).unwrap();
    assert!(v.mgr.get_notes(&v.id).unwrap().is_empty());
    assert!(!blob.exists());
}

#[test]
fn attachment_shared_with_a_living_note_is_kept() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo");
    let mut other = v.mgr.create_quick_note(&v.id).unwrap();
    v.attach(&mut other, b"anexo");

    v.mgr.delete_note_permanently(&v.id, &note.id).unwrap();
    assert!(blob.exists());
    assert!(v.mgr.blob_sync_policy(&v.id).unwrap().dead.is_empty());

    v.mgr.delete_note_permanently(&v.id, &other.id).unwrap();
    assert!(!blob.exists());
}

#[test]
fn edit_made_elsewhere_after_the_deletion_survives() {
    let mut a = TestVault::new(None);
    let mut b = a.clone_to_other_device(None);
    let note = a.first_note();
    a.mgr.delete_note_permanently(&a.id, &note.id).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let mut edited = b.first_note();
    edited.title = "Editada depois".into();
    b.mgr.save_note(&b.id, edited).unwrap();

    a.merge(&b.file()).unwrap();
    assert_eq!(a.mgr.get_note(&a.id, &note.id).unwrap().title, "Editada depois");
    b.merge(&a.file()).unwrap();
    assert_eq!(b.mgr.get_note(&b.id, &note.id).unwrap().title, "Editada depois");
}

#[test]
fn vaults_written_by_previous_versions_still_open() {
    let legacy = r#"{"version":1,"vaultId":"v","updatedAt":"2026-01-01T00:00:00Z","notes":[]}"#;
    let payload: VaultPayload = serde_json::from_str(legacy).unwrap();
    assert!(payload.deleted_notes.is_empty() && payload.revoked_key_slots.is_empty());
    // And nothing new is written until it is needed
    assert_eq!(serde_json::to_string(&payload).unwrap(), legacy);
}
