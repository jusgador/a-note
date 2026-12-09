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
        Self::create(password, None)
    }

    /// A vault on a device that keeps its own copy of the vault file, as the app does.
    fn keeping_own_copy(password: Option<&str>) -> Self {
        let copies = std::env::temp_dir().join(format!("anote_sec_test_copies_{}", Uuid::new_v4()));
        Self::create(password, Some(copies))
    }

    fn create(password: Option<&str>, own_copies_dir: Option<PathBuf>) -> Self {
        let dir = std::env::temp_dir().join(format!("anote_sec_test_{}", Uuid::new_v4()));
        let mut mgr = VaultManager {
            registry: RegistryFile::default(),
            unlocked: HashMap::new(),
            own_copies_dir,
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
            own_copies_dir: None,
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
        let accept_open = self.mgr.accepts_open_remote(&self.id, SyncLink::Cloud);
        self.mgr
            .merge_remote_envelope_bytes(&self.id, bytes, "google-drive", accept_open)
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
            last_sync_failed: false,
            has_unsent_changes: false,
            remote_vault_file_id: None,
        };
        self.mgr.set_cloud_sync(&self.id, Some(cfg)).unwrap();
    }
}

impl Drop for TestVault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        if let Some(copies) = &self.mgr.own_copies_dir {
            let _ = fs::remove_dir_all(copies);
        }
    }
}

/// The same file as a version older than the key slot manifest would have written it.
fn without_manifest(v: &TestVault, env: &VaultFileEnvelope) -> VaultFileEnvelope {
    let dek = v.mgr.get_vault_dek_clone(&v.id).unwrap();
    let mut payload = decrypt_envelope_payload(env, &dek).unwrap();
    payload.key_slot_seals.clear();
    let (nonce, ciphertext) =
        encrypt_payload_bytes(&dek, &serde_json::to_vec(&payload).unwrap()).unwrap();
    VaultFileEnvelope {
        nonce_b64: Some(nonce),
        ciphertext_b64: Some(ciphertext),
        ..env.clone()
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
        fido2_requires_pin: None,
        kdf: None,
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
    let (x, y) = ([slot("x")], [slot("y")]);
    let (seal_x, seal_y) = (seal_key_slots(&x, &[]), seal_key_slots(&y, &[]));
    // Each device kept a different slot: both must settle on the same one
    let (from_a, seals_a) = merge_key_slots((&x, &seal_x), (&y, &seal_y), &revoked);
    let (from_b, seals_b) = merge_key_slots((&y, &seal_y), (&x, &seal_x), &revoked);
    assert_eq!(ids(from_a), vec!["y"]);
    assert_eq!(ids(from_b), vec!["y"]);
    assert_eq!(seals_a, seals_b);
    assert_eq!(seals_a, seal_y);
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
    let refused = v.mgr.refused_copies(&v.id);
    assert_eq!(refused.len(), set_aside, "the user is told about each one");
    assert!(refused.iter().all(|n| n.starts_with("vault.snote.rejected-")));
    assert_eq!(v.mgr.list_vaults()[0].refused_copies, refused);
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
    assert_eq!(v.mgr.refused_copies(&v.id), vec!["vault (1).snote".to_string()]);

    // Deleting it ends the warning
    fs::remove_file(&conflict).unwrap();
    assert!(v.mgr.refused_copies(&v.id).is_empty());
}

#[test]
fn only_unencrypted_copies_of_an_encrypted_vault_are_reported_as_refused() {
    let v = TestVault::new(Some(OLD_PASSWORD));
    let forged = serde_json::to_vec(&forge_open_copy(&v.envelope(), vec![])).unwrap();
    fs::write(v.dir.join("vault (2).snote"), v.file()).unwrap();
    fs::write(v.dir.join("vault (3).snote.merged"), &forged).unwrap();
    fs::write(v.dir.join("notas.txt"), &forged).unwrap();
    assert!(v.mgr.refused_copies(&v.id).is_empty());

    // An open vault merges open conflict copies: nothing is refused
    let open = TestVault::new(None);
    fs::write(open.dir.join("vault (1).snote"), open.file()).unwrap();
    assert!(open.mgr.refused_copies(&open.id).is_empty());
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

    a.mgr.clear_accept_open_remote(&a.id, SyncLink::Cloud).unwrap();
    assert!(a.merge(&cloud).is_err(), "from now on open copies are refused");
}

#[test]
fn open_cloud_copy_can_add_notes_but_never_delete_them_or_revoke_keys() {
    let mut a = TestVault::new(None);
    a.link_to_cloud();
    let mut note = a.first_note();
    let blob = a.attach(&mut note, b"anexo importante");
    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
    assert!(a.mgr.registry.vaults[0].accept_open_remote);

    // What someone able to write to the cloud can put there while the window is open
    let env = a.envelope();
    let mut extra = evil_note(&note);
    extra.attachments.clear();
    let mut forged = forge_open_copy(&env, vec![extra]);
    let payload = forged.plaintext_payload.as_mut().unwrap();
    payload.deleted_notes = vec![NoteTombstone {
        id: note.id.clone(),
        deleted_at: "2099-01-01T00:00:00+00:00".into(),
        blob_hashes: vec![],
    }];
    payload.revoked_key_slots = env
        .key_slots
        .iter()
        .map(|s| RevokedKeySlot {
            id: s.id.clone(),
            revoked_at: "2099-01-01T00:00:00+00:00".into(),
        })
        .collect();
    payload.retired = Some(RetiredVault {
        retired_at: "2099-01-01T00:00:00+00:00".into(),
        replaced_by: Some("forjado".into()),
    });
    let mut foreign_slot = env.key_slots[0].clone();
    foreign_slot.id = "forjado".into();
    forged.key_slots.push(foreign_slot);

    let outcome = a.merge(&serde_json::to_vec(&forged).unwrap()).unwrap();
    assert!(outcome.replace_remote);
    assert!(!outcome.report.became_retired, "nor is the vault taken out of use");
    assert!(a.mgr.create_quick_note(&a.id).is_ok());
    assert!(a.mgr.get_note(&a.id, "evil").is_ok(), "notes are still rescued");
    assert!(a.mgr.get_note(&a.id, &note.id).is_ok(), "nothing is deleted");
    assert!(blob.exists());
    let ids: Vec<String> = a.envelope().key_slots.into_iter().map(|s| s.id).collect();
    assert_eq!(ids.len(), 2, "no slot added or removed: {ids:?}");
    assert!(!ids.contains(&"forjado".to_string()));
    assert!(a.opens_with(NEW_PASSWORD));
}

#[test]
fn open_copy_of_another_vault_is_refused_even_inside_the_window() {
    let mut a = TestVault::new(None);
    a.link_to_cloud();
    let note = a.first_note();
    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();

    let other = VaultFileEnvelope {
        vault_id: "outro-cofre".into(),
        ..forge_open_copy(&a.envelope(), vec![evil_note(&note)])
    };
    assert!(a.merge(&serde_json::to_vec(&other).unwrap()).is_err());
    assert!(a.mgr.get_note(&a.id, "evil").is_err());
}

#[test]
fn window_for_open_cloud_copies_exists_only_for_the_folder_linked_at_that_moment() {
    // Never linked: there is no open copy of ours anywhere to rescue
    let mut a = TestVault::new(None);
    let note = a.first_note();
    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
    assert!(!a.mgr.registry.vaults[0].accept_open_remote);
    let forged = serde_json::to_vec(&forge_open_copy(&a.envelope(), vec![evil_note(&note)])).unwrap();
    assert!(a.merge(&forged).is_err());

    // Linked, then unlinked: linking again (maybe elsewhere) starts with the window closed
    let mut b = TestVault::new(None);
    b.link_to_cloud();
    let note = b.first_note();
    b.mgr.enable_encryption(&b.id, NEW_PASSWORD.into()).unwrap();
    b.mgr.set_cloud_sync(&b.id, None).unwrap();
    b.link_to_cloud();
    let forged = serde_json::to_vec(&forge_open_copy(&b.envelope(), vec![evil_note(&note)])).unwrap();
    assert!(b.merge(&forged).is_err());
}

#[test]
fn switching_clouds_closes_the_window_for_open_copies_and_keeps_the_sync_options() {
    let mut v = TestVault::new(None);
    v.link_to_cloud();
    let mut cfg = v.mgr.registry.vaults[0].cloud_sync.clone().unwrap();
    cfg.auto_sync = false;
    cfg.sync_interval_seconds = 0;
    cfg.sync_on_save = false;
    cfg.last_synced_at = Some("2026-01-01T00:00:00Z".into());
    v.mgr.set_cloud_sync(&v.id, Some(cfg)).unwrap();
    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();

    // Same folder: still the place where the open copy is
    v.mgr
        .link_cloud_folder(&v.id, CloudProvider::GoogleDrive, "folder".into(), "folder".into())
        .unwrap();
    assert!(v.mgr.registry.vaults[0].accept_open_remote);

    v.mgr
        .link_cloud_folder(&v.id, CloudProvider::OneDrive, "outra".into(), "Outra".into())
        .unwrap();
    let entry = &v.mgr.registry.vaults[0];
    assert!(!entry.accept_open_remote);
    let cfg = entry.cloud_sync.as_ref().unwrap();
    assert_eq!(cfg.provider, CloudProvider::OneDrive);
    assert_eq!((cfg.auto_sync, cfg.sync_interval_seconds, cfg.sync_on_save), (false, 0, false));
    assert!(cfg.last_synced_at.is_none(), "nothing was synced with the new cloud yet");
}

#[test]
fn sync_that_started_earlier_does_not_undo_unlinking_or_relinking() {
    let mut v = TestVault::new(None);
    v.link_to_cloud();
    v.mgr
        .update_cloud_sync(&v.id, "folder", |c| c.last_sync_status = Some("ok".into()))
        .unwrap();
    let cfg = v.mgr.registry.vaults[0].cloud_sync.clone().unwrap();
    assert_eq!(cfg.last_sync_status.as_deref(), Some("ok"));

    // Linked to another folder meanwhile
    v.mgr
        .update_cloud_sync(&v.id, "outra-pasta", |c| c.last_sync_status = Some("velho".into()))
        .unwrap();
    let cfg = v.mgr.registry.vaults[0].cloud_sync.clone().unwrap();
    assert_eq!(cfg.last_sync_status.as_deref(), Some("ok"));

    // Unlinked meanwhile
    v.mgr.set_cloud_sync(&v.id, None).unwrap();
    v.mgr
        .update_cloud_sync(&v.id, "folder", |c| c.last_sync_status = Some("velho".into()))
        .unwrap();
    assert!(v.mgr.registry.vaults[0].cloud_sync.is_none());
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
fn unencrypted_attachment_left_in_an_encrypted_vault_can_be_repaired() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let path = v.attach(&mut note, b"anexo secreto");
    let hash = note.attachments[0].hash.clone();
    let open_bytes = fs::read(&path).unwrap();
    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();

    // State left by an interrupted encryption or by a sync that raced with it
    fs::write(&path, &open_bytes).unwrap();
    assert!(v.mgr.read_blob_b64(&v.id, &hash).is_err());

    let policy = v.mgr.blob_sync_policy(&v.id).unwrap();
    let repaired = policy.encrypt_leftover(&hash, &open_bytes).unwrap();
    fs::write(&path, &repaired).unwrap();
    assert_eq!(
        B64.decode(v.mgr.read_blob_b64(&v.id, &hash).unwrap()).unwrap(),
        b"anexo secreto"
    );
    assert!(policy.encrypt_leftover(&hash, &repaired).is_none(), "already encrypted");
    assert!(policy.encrypt_leftover(&hash, b"adulterado").is_none());
}

#[test]
fn enabling_encryption_with_an_attachment_it_cannot_read_loses_none_of_the_others() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let contents: Vec<Vec<u8>> = (0..6).map(|i| format!("anexo {}", i).into_bytes()).collect();
    for content in &contents {
        v.attach(&mut note, content);
    }
    // Something among the attachments that cannot be read as a file. Listed last where folders
    // are listed by name: by then the others have been encrypted.
    fs::create_dir(v.dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", "f".repeat(64)))).unwrap();

    // Whether it goes through or not, no attachment may end up encrypted with a key that was
    // not kept
    let _ = v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into());
    for (meta, content) in note.attachments.iter().zip(&contents) {
        assert_eq!(v.mgr.read_blob_bytes(&v.id, &meta.hash).unwrap(), *content);
    }

    assert!(v.opens_with(NEW_PASSWORD), "the vault was encrypted all the same");
    for (meta, content) in note.attachments.iter().zip(&contents) {
        assert_eq!(v.mgr.read_blob_bytes(&v.id, &meta.hash).unwrap(), *content);
        let file = v.dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", meta.hash));
        assert!(fs::read(file).unwrap().starts_with(BLOB_MAGIC));
    }
}

#[test]
fn encryption_that_could_not_be_saved_leaves_the_vault_open_and_its_attachments_as_they_were() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let path = v.attach(&mut note, b"anexo secreto");
    let hash = note.attachments[0].hash.clone();
    let open_bytes = fs::read(&path).unwrap();
    let on_disk = v.file();

    block_saving(&v);
    assert!(v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).is_err());
    assert_eq!(fs::read(&path).unwrap(), open_bytes, "not encrypted with a key that was never saved");
    assert_eq!(v.file(), on_disk);
    assert_eq!(v.mgr.unlocked_is_encrypted(&v.id), Some(false));
    assert!(!v.mgr.registry.vaults[0].encrypted);
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &hash).unwrap(), b"anexo secreto");

    // A save that works later does not encrypt the vault behind the user's back: no recovery
    // key was ever shown
    allow_saving(&v);
    v.mgr.create_quick_note(&v.id).unwrap();
    assert!(!v.envelope().encrypted);
    assert!(v.envelope().key_slots.is_empty());
    v.mgr.lock_vault(&v.id);
    assert!(v.mgr.unlock_vault(&v.id, None).is_ok());
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &hash).unwrap(), b"anexo secreto");

    // And enabling it afterwards works
    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();
    assert!(v.opens_with(NEW_PASSWORD));
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &hash).unwrap(), b"anexo secreto");
}

#[test]
fn attachments_left_unencrypted_by_an_interrupted_encryption_are_encrypted_at_the_next_unlock() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let path = v.attach(&mut note, b"anexo secreto");
    let hash = note.attachments[0].hash.clone();
    let open_bytes = fs::read(&path).unwrap();
    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();

    // What stopping halfway leaves: the vault file encrypted, with its key, and this attachment
    // still as it was
    fs::write(&path, &open_bytes).unwrap();
    // Next to something that only looks like an attachment left behind
    let tampered = v.dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", "a".repeat(64)));
    fs::write(&tampered, b"conteudo que nao bate com o nome").unwrap();

    assert!(v.opens_with(NEW_PASSWORD));
    assert!(fs::read(&path).unwrap().starts_with(BLOB_MAGIC), "no longer readable in the folder");
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &hash).unwrap(), b"anexo secreto");
    assert_eq!(fs::read(&tampered).unwrap(), b"conteudo que nao bate com o nome");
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
fn attachment_taken_out_of_a_note_is_deleted_everywhere() {
    let mut a = TestVault::new(None);
    let mut note = a.first_note();
    let blob = a.attach(&mut note, b"anexo");
    let hash = note.attachments[0].hash.clone();
    let mut b = a.clone_to_other_device(None);
    let b_blob = b.dir.join(BLOBS_DIRNAME).join(format!("{}.sblob", hash));
    fs::create_dir_all(b_blob.parent().unwrap()).unwrap();
    fs::copy(&blob, &b_blob).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));

    note.attachments.clear();
    let note = a.mgr.save_note(&a.id, note).unwrap();
    assert!(note.attachments.is_empty());
    assert!(!blob.exists(), "the file goes with the attachment");
    assert!(
        a.mgr.blob_sync_policy(&a.id).unwrap().dead.contains(&hash),
        "and so does the cloud's copy"
    );

    // The other device learns about it
    let outcome = b.merge(&a.file()).unwrap();
    assert!(!outcome.should_upload);
    assert!(!b_blob.exists());
    assert!(b.mgr.get_note(&b.id, &note.id).unwrap().attachments.is_empty());
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn attachment_taken_out_but_used_by_another_note_is_kept() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo");
    let mut other = v.mgr.create_quick_note(&v.id).unwrap();
    v.attach(&mut other, b"anexo");

    note.attachments.clear();
    v.mgr.save_note(&v.id, note).unwrap();
    assert!(blob.exists());
    assert!(v.mgr.blob_sync_policy(&v.id).unwrap().dead.is_empty());
}

#[test]
fn attachment_added_again_after_being_taken_out_stays() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo");
    note.attachments.clear();
    let mut note = v.mgr.save_note(&v.id, note).unwrap();
    assert!(!blob.exists());

    std::thread::sleep(std::time::Duration::from_millis(5));
    v.attach(&mut note, b"anexo");
    assert!(blob.exists());
    assert!(v.mgr.blob_sync_policy(&v.id).unwrap().dead.is_empty());
    v.mgr.lock_vault(&v.id);
    v.mgr.unlock_vault(&v.id, None).unwrap();
    assert!(blob.exists());
}

#[test]
fn attachment_file_written_after_its_removal_is_kept() {
    // Another device added the same file again and its notes have not arrived yet
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo");
    note.attachments.clear();
    v.mgr.save_note(&v.id, note).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    fs::write(&blob, b"de outro aparelho").unwrap();

    v.mgr.lock_vault(&v.id);
    v.mgr.unlock_vault(&v.id, None).unwrap();
    assert!(blob.exists());
}

#[test]
fn attachment_left_behind_by_a_crash_is_removed_on_unlock() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo");
    let hash = note.attachments[0].hash.clone();
    std::thread::sleep(std::time::Duration::from_millis(5));
    // The vault was saved without the attachment, and the app closed before removing the file
    let uv = v.mgr.unlocked.get_mut(&v.id).unwrap();
    let saved = uv.payload.notes.iter_mut().find(|n| n.id == note.id).unwrap();
    saved.attachments.clear();
    uv.payload.removed_attachments.push(RemovedAttachment {
        hash,
        removed_at: Utc::now().to_rfc3339(),
    });
    persist_unlocked_vault_raw(&v.dir, uv).unwrap();
    assert!(blob.exists());

    v.mgr.lock_vault(&v.id);
    v.mgr.unlock_vault(&v.id, None).unwrap();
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

// ---------------------------------------------------------------------------
// 6. Edits made in parallel on two devices are never lost silently
// ---------------------------------------------------------------------------

/// Two devices holding the same open vault with two notes; returns (A, B, welcome note, other).
fn two_devices() -> (TestVault, TestVault, Note, Note) {
    let mut a = TestVault::new(None);
    let other = a.mgr.create_quick_note(&a.id).unwrap();
    let target = a
        .mgr
        .get_notes(&a.id)
        .unwrap()
        .into_iter()
        .find(|n| n.id != other.id)
        .unwrap();
    let b = a.clone_to_other_device(None);
    (a, b, target, other)
}

fn retitle(v: &mut TestVault, note_id: &str, title: &str) -> Note {
    let mut note = v.mgr.get_note(&v.id, note_id).unwrap();
    note.title = title.into();
    v.mgr.save_note(&v.id, note).unwrap()
}

fn titles(v: &TestVault) -> Vec<String> {
    let mut all: Vec<String> = v
        .mgr
        .get_notes(&v.id)
        .unwrap()
        .into_iter()
        .map(|n| n.title)
        .collect();
    all.sort();
    all
}

fn ids_in_order(v: &TestVault) -> Vec<String> {
    v.mgr.get_notes(&v.id).unwrap().into_iter().map(|n| n.id).collect()
}

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(5));
}

#[test]
fn reordering_on_one_device_does_not_overwrite_a_newer_edit_from_another() {
    let (mut a, mut b, target, other) = two_devices();
    // B only drags cards around, more than once
    b.mgr
        .reorder_notes(&b.id, vec![target.id.clone(), other.id.clone()], None)
        .unwrap();
    b.mgr
        .reorder_notes(&b.id, vec![other.id.clone(), target.id.clone()], Some((target.id.clone(), true)))
        .unwrap();
    pause();
    retitle(&mut a, &target.id, "EDITADO EM A");

    let outcome = a.merge(&b.file()).unwrap();
    let merged = a.mgr.get_note(&a.id, &target.id).unwrap();
    assert_eq!(merged.title, "EDITADO EM A", "the text edit must survive");
    assert!(merged.pinned, "and the layout change from B is applied too");
    assert_eq!(outcome.report.conflicts_created, 0);
    assert_eq!(ids_in_order(&a), ids_in_order(&b));

    assert!(outcome.should_upload);
    assert!(!b.merge(&a.file()).unwrap().should_upload);
    assert_eq!(b.mgr.get_note(&b.id, &target.id).unwrap().title, "EDITADO EM A");
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn parallel_edits_keep_both_versions_and_converge_without_duplicates() {
    let (mut a, mut b, target, _) = two_devices();
    // A saves many times (autosave), B saves once but later: neither count nor clock may
    // silently pick a winner
    for i in 0..5 {
        retitle(&mut a, &target.id, &format!("versao A {}", i));
    }
    pause();
    retitle(&mut b, &target.id, "versao B");
    let (a_before, b_before) = (a.file(), b.file());

    // Each device meets the other's copy on its own
    let outcome = a.merge(&b_before).unwrap();
    assert_eq!(outcome.report.conflicts_created, 1);
    b.merge(&a_before).unwrap();

    for v in [&a, &b] {
        assert_eq!(v.mgr.get_note(&v.id, &target.id).unwrap().title, "versao B");
        assert!(titles(v).contains(&"versao A 4 (Conflito/Conflict)".to_string()));
        assert_eq!(v.mgr.get_notes(&v.id).unwrap().len(), 3);
    }
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
    assert!(!b.merge(&a.file()).unwrap().should_upload, "must not ping-pong");
    assert_eq!(titles(&a), titles(&b));
    assert_eq!(a.mgr.get_notes(&a.id).unwrap().len(), 3, "one copy, not one per device");
}

#[test]
fn edit_made_on_top_of_the_other_copy_is_not_a_conflict() {
    let (mut a, mut b, target, _) = two_devices();
    for i in 0..5 {
        retitle(&mut a, &target.id, &format!("rascunho {}", i));
    }
    b.merge(&a.file()).unwrap();
    retitle(&mut b, &target.id, "versao final");

    let outcome = a.merge(&b.file()).unwrap();
    assert_eq!(outcome.report.conflicts_created, 0);
    assert!(!outcome.should_upload);
    assert_eq!(a.mgr.get_note(&a.id, &target.id).unwrap().title, "versao final");
    assert_eq!(a.mgr.get_notes(&a.id).unwrap().len(), 2);
}

#[test]
fn deleted_conflict_copy_does_not_come_back() {
    let (mut a, mut b, target, _) = two_devices();
    retitle(&mut a, &target.id, "versao A");
    pause();
    retitle(&mut b, &target.id, "versao B");
    let b_before = b.file();

    a.merge(&b_before).unwrap();
    let copy = a
        .mgr
        .get_notes(&a.id)
        .unwrap()
        .into_iter()
        .find(|n| n.title.contains("(Conflito/Conflict)"))
        .unwrap();
    a.mgr.delete_note_permanently(&a.id, &copy.id).unwrap();
    a.merge(&b_before).unwrap();
    assert!(a.mgr.get_note(&a.id, &copy.id).is_err());
}

#[test]
fn exact_tie_is_settled_the_same_way_on_both_devices() {
    let mut a = TestVault::new(None);
    let mut b = a.clone_to_other_device(None);
    {
        // Same revision and timestamp, different text (as written by previous versions)
        let uv = b.mgr.unlocked.get_mut(&b.id).unwrap();
        uv.payload.notes[0].content_html = "<p>versao B</p>".into();
        persist_unlocked_vault_raw(&b.dir, uv).unwrap();
    }
    for _ in 0..3 {
        a.merge(&b.file()).unwrap();
        b.merge(&a.file()).unwrap();
    }
    assert_eq!(a.mgr.get_notes(&a.id).unwrap().len(), 2, "one note and one conflict copy");
    assert_eq!(b.mgr.get_notes(&b.id).unwrap().len(), 2);
    assert_eq!(a.mgr.get_notes(&a.id).unwrap(), b.mgr.get_notes(&b.id).unwrap());
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn copies_with_only_a_revision_counter_never_lose_the_one_that_is_not_kept() {
    let (mut a, mut b, target, _) = two_devices();
    // As the previous version of the app left them: the same note edited on both devices, no
    // version vectors, saved more times on A. The counter cannot tell a newer copy from one
    // edited in parallel.
    let by_old_app = |v: &mut TestVault, title: &str, saves: u64, at: &str| {
        let uv = v.mgr.unlocked.get_mut(&v.id).unwrap();
        for note in &mut uv.payload.notes {
            note.edits.clear();
            if note.id == target.id {
                note.title = title.into();
                note.revision += saves;
                note.updated_at = at.into();
            }
        }
        persist_unlocked_vault_raw(&v.dir, uv).unwrap();
    };
    by_old_app(&mut a, "escrita em A", 5, "2026-01-02T10:00:00Z");
    by_old_app(&mut b, "escrita em B", 1, "2026-01-02T11:00:00Z");
    let (a_before, b_before) = (a.file(), b.file());

    // Each device meets the other's copy on its own
    let outcome = a.merge(&b_before).unwrap();
    assert_eq!(outcome.report.conflicts_created, 1);
    b.merge(&a_before).unwrap();

    for v in [&a, &b] {
        assert_eq!(
            v.mgr.get_note(&v.id, &target.id).unwrap().title,
            "escrita em A",
            "the counter still says which one stays in place"
        );
        assert!(
            titles(v).contains(&"escrita em B (Conflito/Conflict)".to_string()),
            "and the other is kept: {:?}",
            titles(v)
        );
        assert_eq!(v.mgr.get_notes(&v.id).unwrap().len(), 3);
    }
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
    assert!(!b.merge(&a.file()).unwrap().should_upload, "must not ping-pong");
    assert_eq!(titles(&a), titles(&b));
    assert_eq!(a.mgr.get_notes(&a.id).unwrap().len(), 3, "one copy, not one per device");
}

#[test]
fn notes_from_previous_versions_merge_with_edited_ones_without_loss() {
    let (mut a, mut b, target, _) = two_devices();
    // What both devices hold right after updating the app: no version vectors yet
    for v in [&mut a, &mut b] {
        let uv = v.mgr.unlocked.get_mut(&v.id).unwrap();
        for note in &mut uv.payload.notes {
            note.edits.clear();
        }
        persist_unlocked_vault_raw(&v.dir, uv).unwrap();
    }
    let untouched_copy = b.file();

    // Edited here, untouched there: plain update
    retitle(&mut a, &target.id, "editada no app novo");
    let outcome = b.merge(&a.file()).unwrap();
    assert_eq!(outcome.report.conflicts_created, 0);
    assert_eq!(b.mgr.get_note(&b.id, &target.id).unwrap().title, "editada no app novo");
    assert_eq!(a.merge(&untouched_copy).unwrap().report.conflicts_created, 0);
    assert_eq!(a.mgr.get_note(&a.id, &target.id).unwrap().title, "editada no app novo");

    // Edited here and, meanwhile, by a device still running the previous version
    // (higher revision, no vector): both texts are kept
    let mut by_old_app: VaultFileEnvelope = serde_json::from_slice(&untouched_copy).unwrap();
    {
        let note = by_old_app
            .plaintext_payload
            .as_mut()
            .unwrap()
            .notes
            .iter_mut()
            .find(|n| n.id == target.id)
            .unwrap();
        note.title = "editada no app antigo".into();
        note.revision += 3;
    }
    let outcome = a.merge(&serde_json::to_vec(&by_old_app).unwrap()).unwrap();
    assert_eq!(outcome.report.conflicts_created, 1);
    let all = titles(&a).join(" | ");
    assert!(all.contains("editada no app novo") && all.contains("editada no app antigo"), "{all}");
}

#[test]
fn revision_counter_cannot_overflow() {
    let mut v = TestVault::new(None);
    v.mgr.unlocked.get_mut(&v.id).unwrap().payload.notes[0].revision = u64::MAX;
    let saved = v.mgr.save_note(&v.id, v.first_note()).unwrap();
    assert_eq!(saved.revision, u64::MAX);
}

// ---------------------------------------------------------------------------
// 7. File format: older apps must refuse newer vaults instead of damaging them
// ---------------------------------------------------------------------------

/// The check the first release (v0.1.0) applies before opening a vault.
fn first_release_would_open(file: &[u8]) -> bool {
    let env: VaultFileEnvelope = serde_json::from_slice(file).unwrap();
    env.magic == "ANOTE_VAULT_V1"
}

#[test]
fn vaults_saved_by_this_version_are_refused_by_the_first_release() {
    for password in [None, Some(OLD_PASSWORD)] {
        let v = TestVault::new(password);
        assert!(!first_release_would_open(&v.file()));
        assert_eq!(v.envelope().version, VAULT_SCHEMA_VERSION);
    }
}

#[test]
fn vault_from_the_first_release_opens_and_is_upgraded_on_first_save() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut env = v.envelope();
    env.magic = "ANOTE_VAULT_V1".into();
    env.version = 1;
    v.write_file(&env);
    assert!(first_release_would_open(&v.file()));

    assert!(v.opens_with(OLD_PASSWORD));
    v.mgr.create_quick_note(&v.id).unwrap();
    assert!(!first_release_would_open(&v.file()), "upgraded when saved");
    assert!(v.opens_with(OLD_PASSWORD));
    assert_eq!(v.mgr.get_notes(&v.id).unwrap().len(), 2);
}

#[test]
fn vault_saved_by_a_newer_version_is_never_opened_merged_or_overwritten() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.file();
    let mut newer_env = v.envelope();
    newer_env.version = VAULT_SCHEMA_MAX + 1;
    let newer = serde_json::to_vec(&newer_env).unwrap();

    // Cloud
    let err = v.merge(&newer).err().unwrap().to_string();
    assert!(err.contains("newer version") || err.contains("mais nova"), "{err}");
    assert_eq!(v.file(), ours, "local vault untouched");

    // Synced folder, vault unlocked: neither the watcher nor a save may write over it
    fs::write(v.dir.join(VAULT_FILENAME), &newer).unwrap();
    assert!(v.mgr.sync_external_disk_change(&v.id).is_err());
    assert!(v.mgr.create_quick_note(&v.id).is_err());
    assert_eq!(v.file(), newer, "the newer file is still there");

    // Locked: does not open
    v.mgr.lock_vault(&v.id);
    assert!(v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).is_err());
}

#[test]
fn newer_version_is_detected_even_if_the_file_header_claims_otherwise() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.file();
    // The header is not authenticated, the encrypted payload is
    let (env, dek) = {
        let uv = v.mgr.unlocked.get(&v.id).unwrap();
        (uv.envelope.clone(), uv.dek.clone().unwrap())
    };
    let payload = VaultPayload {
        version: VAULT_SCHEMA_MAX + 1,
        vault_id: env.vault_id.clone(),
        updated_at: Utc::now().to_rfc3339(),
        ..Default::default()
    };
    let (nonce, ct) = encrypt_payload_bytes(&dek, &serde_json::to_vec(&payload).unwrap()).unwrap();
    let disguised = VaultFileEnvelope {
        nonce_b64: Some(nonce),
        ciphertext_b64: Some(ct),
        ..env
    };
    assert!(v.merge(&serde_json::to_vec(&disguised).unwrap()).is_err());
    assert_eq!(v.file(), ours);
}

#[test]
fn backup_made_by_a_newer_version_is_not_restored() {
    let v = TestVault::new(None);
    let mut env = v.envelope();
    env.version = VAULT_SCHEMA_MAX + 1;
    v.write_file(&env);
    let base = std::env::temp_dir().join(format!("anote_fmt_test_{}", Uuid::new_v4()));
    let archive = base.join("novo.sbackup");
    backup::export_vault_to_sbackup(&v.dir, "Teste", &archive).unwrap();
    assert!(backup::restore_sbackup_to_dir(&archive, &base.join("destino")).is_err());
    assert!(!base.join("destino").join(VAULT_FILENAME).exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn unknown_files_are_not_taken_for_vaults() {
    use crate::models::peek_vault_format;
    assert_eq!(peek_vault_format(b""), VaultFormat::NotAVault);
    assert_eq!(peek_vault_format(b"{\"magic\":\"OUTRO\",\"version\":1}"), VaultFormat::NotAVault);
    assert_eq!(peek_vault_format(b"{\"magic\":\"ANOTE_VAULT_V1\",\"version\":1}"), VaultFormat::Supported);
    assert_eq!(peek_vault_format(b"{\"magic\":\"ANOTE_VAULT_V2\",\"version\":2}"), VaultFormat::Supported);
    assert_eq!(peek_vault_format(b"{\"magic\":\"ANOTE_VAULT_V2\",\"version\":3}"), VaultFormat::Supported);
    // A vault replaced by a new one (`VaultPayload::retired`)
    assert_eq!(peek_vault_format(b"{\"magic\":\"ANOTE_VAULT_V2\",\"version\":4}"), VaultFormat::Supported);
    assert_eq!(
        peek_vault_format(b"{\"magic\":\"ANOTE_VAULT_V2\",\"version\":5,\"futuro\":[1,2]}"),
        VaultFormat::TooNew
    );
}

// ---------------------------------------------------------------------------
// 8. A broken upload in the cloud must not block sync forever
// ---------------------------------------------------------------------------

#[test]
fn empty_or_truncated_cloud_file_is_replaced_by_the_local_vault() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.file();
    let truncated = &ours[..ours.len() / 2];

    for broken in [&b""[..], &b"   "[..], truncated] {
        let outcome = v.merge(broken).unwrap();
        assert!(outcome.should_upload, "our copy must be sent");
        assert!(!outcome.replace_remote);
        assert_eq!(outcome.report.notes_added + outcome.report.notes_updated, 0);
        assert_eq!(v.file(), ours, "local vault untouched");
    }
}

#[test]
fn complete_cloud_file_that_cannot_be_read_is_never_overwritten() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.file();

    // Some other file
    assert!(v.merge(br#"{"magic":"OUTRO","version":1}"#).is_err());
    assert!(v.merge(br#"{"qualquer":"json"}"#).is_err());
    // A vault encrypted with another key (e.g. the folder belongs to a different vault)
    let other = TestVault::new(Some(NEW_PASSWORD));
    assert!(v.merge(&other.file()).is_err());
    assert_eq!(v.file(), ours);
}

/// A vault saved by A Note 0.2.4: schema 2, both slots at the old Argon2id cost.
#[test]
fn old_slots_are_wrapped_again_at_the_new_cost_when_unlocked() {
    use crate::crypto::{create_legacy_key_slot, slot_kdf_is_outdated, KDF_CURRENT};
    const RECOVERY: &str = "ANOTE-AAAA-BBBB-CCCC-DDDD-EEEE-FFFF";

    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let dek = v.mgr.get_vault_dek_clone(&v.id).unwrap();
    let mut env = v.envelope();
    for slot in env.key_slots.iter_mut() {
        let secret = match slot.kind {
            KeySlotKind::Password => OLD_PASSWORD,
            _ => RECOVERY,
        };
        let legacy = create_legacy_key_slot(&dek, secret, slot.kind.clone(), slot.label.clone())
            .unwrap();
        *slot = KeySlot {
            id: slot.id.clone(),
            ..legacy
        };
    }
    env.version = 2;
    let env = without_manifest(&v, &env);
    v.write_file(&env);
    let ids: Vec<String> = env.key_slots.iter().map(|s| s.id.clone()).collect();

    assert!(v.opens_with(OLD_PASSWORD));
    let env = v.envelope();
    assert_eq!(env.version, VAULT_SCHEMA_VERSION);
    assert_eq!(env.key_slots.iter().map(|s| s.id.clone()).collect::<Vec<_>>(), ids);
    let kind_kdf = |env: &VaultFileEnvelope, kind: KeySlotKind| {
        env.key_slots.iter().find(|s| s.kind == kind).unwrap().kdf
    };
    assert_eq!(kind_kdf(&env, KeySlotKind::Password), Some(KDF_CURRENT));
    // The recovery key was not typed, so it could not be wrapped again
    assert_eq!(kind_kdf(&env, KeySlotKind::RecoveryKey), None);

    assert!(v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(&RECOVERY.to_lowercase()));
    let env = v.envelope();
    assert!(env.key_slots.iter().all(|s| !slot_kdf_is_outdated(s)));
    assert!(v.opens_with(RECOVERY));
    assert!(!v.opens_with("senha-errada"));
}

/// Unlocking must not rewrite a vault whose slots are already at the current cost.
#[test]
fn unlocking_a_current_vault_does_not_rewrite_it() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let before = v.file();
    assert!(v.opens_with(OLD_PASSWORD));
    assert_eq!(v.file(), before);
}

// ---------------------------------------------------------------------------
// 9. Key slots forged by someone able to write to the cloud or the synced folder
// ---------------------------------------------------------------------------

/// Without any key, all a forged slot can do is waste time: it never opens the vault.
fn forged_slot(model: &KeySlot, id: usize) -> KeySlot {
    KeySlot {
        id: format!("forjado-{}", id),
        kdf: Some(crate::models::KdfParams {
            memory_kib: 256 * 1024,
            iterations: 8,
            parallelism: 4,
        }),
        ..model.clone()
    }
}

#[test]
fn forged_slots_cannot_crowd_the_vault_or_push_real_ones_out() {
    let a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let real: Vec<String> = a.envelope().key_slots.iter().map(|s| s.id.clone()).collect();

    let mut env = a.envelope();
    let model = env.key_slots[0].clone();
    let forged: Vec<KeySlot> = (0..200).map(|i| forged_slot(&model, i)).collect();
    env.key_slots.splice(0..0, forged);
    b.merge(&serde_json::to_vec(&env).unwrap()).unwrap();

    // The copy's own payload does not vouch for them: none gets in
    let kept: Vec<String> = b.envelope().key_slots.into_iter().map(|s| s.id).collect();
    assert_eq!(kept, real);

    // Nor from a copy with no manifest at all, where nothing can be checked
    b.merge(&serde_json::to_vec(&without_manifest(&a, &env)).unwrap()).unwrap();
    let kept: Vec<String> = b.envelope().key_slots.into_iter().map(|s| s.id).collect();
    assert_eq!(kept, real);
}

#[test]
fn a_file_cannot_bring_forged_or_altered_slots_into_the_vault_it_opens() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    v.mgr.lock_vault(&v.id);
    let mut env = v.envelope();
    let recovery_id = env.key_slots[1].id.clone();
    // A forged slot, and a real one whose visible data was changed
    let forged = forged_slot(&env.key_slots[0], 0);
    env.key_slots.push(forged);
    env.key_slots[1].label = "Clique aqui".into();
    v.write_file(&env);

    assert!(v.opens_with(OLD_PASSWORD));
    let slots = v.mgr.list_key_slots(&v.id).unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].kind, KeySlotKind::Password);

    // Neither is written back: the next save holds only what was checked
    let n = v.first_note();
    v.mgr.save_note(&v.id, n).unwrap();
    assert!(!v.envelope().key_slots.iter().any(|s| s.id == recovery_id));
}

#[test]
fn a_slot_wrapped_again_reaches_devices_that_never_type_the_password() {
    use crate::crypto::{create_legacy_key_slot, KDF_CURRENT};
    const RECOVERY: &str = "ANOTE-AAAA-BBBB-CCCC-DDDD-EEEE-FFFF";

    // A vault as 0.2.4 left it: schema 2, 32 MiB slots, no manifest
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let dek = a.mgr.get_vault_dek_clone(&a.id).unwrap();
    let mut env = a.envelope();
    for slot in env.key_slots.iter_mut() {
        let secret = if slot.kind == KeySlotKind::Password { OLD_PASSWORD } else { RECOVERY };
        let legacy =
            create_legacy_key_slot(&dek, secret, slot.kind.clone(), slot.label.clone()).unwrap();
        *slot = KeySlot { id: slot.id.clone(), created_at: slot.created_at.clone(), ..legacy };
    }
    env.version = 2;
    let env = without_manifest(&a, &env);
    a.write_file(&env);
    a.mgr.lock_vault(&a.id);
    let password_id = env.key_slots[0].id.clone();
    let recovery_id = env.key_slots[1].id.clone();
    let password_kdf = |v: &TestVault| {
        v.envelope().key_slots.iter().find(|s| s.id == password_id).unwrap().kdf
    };

    // B opens it the way Windows Hello or biometrics would: the password is never typed there
    let mut b = a.clone_to_other_device(None);
    let (b_env, hash) = b.mgr.read_vault_envelope_with_hash(&b.id).unwrap();
    let key = UnwrappedKey { dek: dek.clone(), slot_id: recovery_id };
    b.mgr.finish_unlock_vault(&b.id, b_env, Some(key), hash).unwrap();

    // A unlocks with the password: the slot is wrapped again at the current cost
    assert!(a.opens_with(OLD_PASSWORD));
    assert_eq!(password_kdf(&a), Some(KDF_CURRENT));

    // B takes the new version instead of keeping its 32 MiB one...
    b.merge(&a.file()).unwrap();
    assert_eq!(password_kdf(&b), Some(KDF_CURRENT));
    // ...so what B uploads later does not undo it, for A or for a new device
    let n = b.first_note();
    b.mgr.save_note(&b.id, n).unwrap();
    assert_eq!(password_kdf(&b), Some(KDF_CURRENT));
    assert!(!a.merge(&b.file()).unwrap().should_upload);
    assert_eq!(password_kdf(&a), Some(KDF_CURRENT));
    assert!(b.opens_with(OLD_PASSWORD));
}

#[test]
fn renaming_an_unlock_method_reaches_the_other_device() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let id = a.envelope().key_slots[0].id.clone();
    pause();
    a.mgr.rename_key_slot(&a.id, &id, "  Senha de casa  ").unwrap();
    assert!(a.mgr.rename_key_slot(&a.id, &id, "   ").is_err());

    assert!(!b.merge(&a.file()).unwrap().should_upload);
    let label = |v: &TestVault| v.envelope().key_slots.into_iter().find(|s| s.id == id).unwrap().label;
    assert_eq!(label(&b), "Senha de casa");
    // And the device that renamed is not asked to take the old name back
    let n = b.first_note();
    b.mgr.save_note(&b.id, n).unwrap();
    a.merge(&b.file()).unwrap();
    assert_eq!(label(&a), "Senha de casa");
    assert!(a.opens_with(OLD_PASSWORD) && b.opens_with(OLD_PASSWORD));
}

#[test]
fn two_devices_end_up_with_the_same_manifest() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let model = a.envelope().key_slots[0].clone();
    a.mgr.add_key_slot(&a.id, KeySlot { id: "de-a".into(), ..model.clone() }).unwrap();
    b.mgr.add_key_slot(&b.id, KeySlot { id: "de-b".into(), ..model }).unwrap();

    assert!(b.merge(&a.file()).unwrap().should_upload);
    assert!(!a.merge(&b.file()).unwrap().should_upload);
    assert!(!b.merge(&a.file()).unwrap().should_upload);
    let seals = |v: &TestVault| {
        let dek = v.mgr.get_vault_dek_clone(&v.id).unwrap();
        decrypt_envelope_payload(&v.envelope(), &dek).unwrap().key_slot_seals
    };
    assert_eq!(seals(&a), seals(&b));
    assert_eq!(seals(&a).len(), 4);
}

#[test]
fn right_password_is_tried_before_any_costlier_forged_slot() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    v.mgr.lock_vault(&v.id);
    // A file as a new device would download it: the forged slots come first
    let mut env = v.envelope();
    let model = env.key_slots[0].clone();
    env.key_slots.splice(0..0, (0..3).map(|i| forged_slot(&model, i)));
    v.write_file(&env);

    let started = std::time::Instant::now();
    assert!(v.opens_with(OLD_PASSWORD));
    let with_forged = started.elapsed();

    // Deriving even one forged slot costs more than ten ordinary ones
    let started = std::time::Instant::now();
    for _ in 0..10 {
        assert!(try_unwrap_key_slot(&model, OLD_PASSWORD).is_ok());
    }
    assert!(with_forged < started.elapsed(), "forged slots were derived first");
}

#[test]
fn a_vault_cannot_be_given_more_slots_than_the_limit() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let model = v.envelope().key_slots[0].clone();
    for i in 2..MAX_KEY_SLOTS {
        v.mgr.add_key_slot(&v.id, KeySlot { id: format!("extra-{}", i), ..model.clone() }).unwrap();
    }
    assert!(v.mgr.add_key_slot(&v.id, KeySlot { id: "demais".into(), ..model }).is_err());
    assert_eq!(v.envelope().key_slots.len(), MAX_KEY_SLOTS);
}

// ---------------------------------------------------------------------------
// 10. Encrypted vaults with no password
// ---------------------------------------------------------------------------

fn passwordless_vault() -> (TestVault, String) {
    let dir = std::env::temp_dir().join(format!("anote_sec_test_{}", Uuid::new_v4()));
    let mut mgr = VaultManager {
        registry: RegistryFile::default(),
        unlocked: HashMap::new(),
        own_copies_dir: None,
    };
    let created = mgr
        .create_vault_protected(
            "Sem senha".into(),
            Some(dir.to_string_lossy().into()),
            NewVaultProtection::RecoveryKeyOnly,
        )
        .unwrap();
    let recovery = created.recovery_key.unwrap();
    (TestVault { id: created.summary.id, mgr, dir }, recovery)
}

#[test]
fn passwordless_vault_is_encrypted_and_opens_only_with_its_recovery_key() {
    let (mut v, recovery) = passwordless_vault();
    let env = v.envelope();
    assert!(env.encrypted && env.plaintext_payload.is_none());
    let kinds: Vec<KeySlotKind> = env.key_slots.iter().map(|s| s.kind.clone()).collect();
    assert_eq!(kinds, [KeySlotKind::RecoveryKey]);

    assert!(v.opens_with(&recovery));
    for guess in ["", " ", "senha", "ANOTE-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA"] {
        assert!(!v.opens_with(guess));
    }
}

#[test]
fn a_password_can_still_be_set_later_on_a_passwordless_vault() {
    let (mut v, recovery) = passwordless_vault();
    v.mgr.change_password(&v.id, NEW_PASSWORD.into()).unwrap();
    assert!(v.opens_with(NEW_PASSWORD));
    assert!(v.opens_with(&recovery));
}

#[test]
fn the_last_method_left_is_never_one_tied_to_this_device() {
    let (mut v, _recovery) = passwordless_vault();
    let recovery_id = v.envelope().key_slots[0].id.clone();
    let model = v.envelope().key_slots[0].clone();
    let with_kind = |id: &str, kind: KeySlotKind| KeySlot { id: id.into(), kind, ..model.clone() };

    v.mgr.add_key_slot(&v.id, with_kind("hello", KeySlotKind::WindowsHello)).unwrap();
    // Only Windows Hello would remain
    assert!(v.mgr.remove_key_slot(&v.id, &recovery_id).is_err());
    assert_eq!(v.envelope().key_slots.len(), 2);

    // A security key goes anywhere: with it, the recovery key may go
    v.mgr.add_key_slot(&v.id, with_kind("chave", KeySlotKind::Fido2Hmac)).unwrap();
    v.mgr.remove_key_slot(&v.id, &recovery_id).unwrap();
    // ...but then the security key may not
    assert!(v.mgr.remove_key_slot(&v.id, "chave").is_err());
    v.mgr.remove_key_slot(&v.id, "hello").unwrap();
    assert_eq!(v.envelope().key_slots.len(), 1);
}

#[test]
fn an_open_vault_can_be_encrypted_without_a_password() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let blob = v.attach(&mut note, b"anexo em claro");
    let recovery = v
        .mgr
        .enable_encryption_protected(&v.id, NewVaultProtection::RecoveryKeyOnly)
        .unwrap();

    let env = v.envelope();
    assert!(env.encrypted && env.plaintext_payload.is_none());
    let kinds: Vec<KeySlotKind> = env.key_slots.iter().map(|s| s.kind.clone()).collect();
    assert_eq!(kinds, [KeySlotKind::RecoveryKey]);
    assert_ne!(fs::read(&blob).unwrap(), b"anexo em claro", "attachments are encrypted too");
    assert!(v.mgr.registry.vaults[0].encrypted);
    assert!(v.opens_with(&recovery));
    assert!(!v.opens_with(""));
}

#[test]
fn encrypting_needs_a_way_in_and_a_long_enough_password() {
    let mut v = TestVault::new(None);
    assert!(v.mgr.enable_encryption_protected(&v.id, NewVaultProtection::Open).is_err());
    assert!(v.mgr.enable_encryption(&v.id, "abc".into()).is_err());
    assert!(!v.envelope().encrypted);
}

// ---------------------------------------------------------------------------
// 11. A new Recovery Key replaces the old one everywhere
// ---------------------------------------------------------------------------

#[test]
fn new_recovery_key_revokes_the_old_one_and_keeps_the_other_methods() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let first = v.mgr.regenerate_recovery_key(&v.id).unwrap();
    let copy_with_first = v.file();
    let second = v.mgr.regenerate_recovery_key(&v.id).unwrap();
    assert_ne!(first, second);

    let kinds: Vec<KeySlotKind> = v.envelope().key_slots.iter().map(|s| s.kind.clone()).collect();
    assert_eq!(kinds, [KeySlotKind::Password, KeySlotKind::RecoveryKey]);
    assert!(!v.opens_with(&first));
    assert!(v.opens_with(OLD_PASSWORD));
    assert!(v.opens_with(&second));

    // An older copy from the cloud does not bring the old key back
    v.merge(&copy_with_first).unwrap();
    assert!(!v.opens_with(&first));
    assert!(v.opens_with(&second));
}

#[test]
fn new_recovery_key_reaches_other_devices() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let old = a.mgr.regenerate_recovery_key(&a.id).unwrap();
    let new = a.mgr.regenerate_recovery_key(&a.id).unwrap();

    b.merge(&a.file()).unwrap();
    assert!(b.opens_with(&new));
    assert!(!b.opens_with(&old));
    assert!(!a.merge(&b.file()).unwrap().should_upload, "must not ping-pong");
}

#[test]
fn an_open_vault_has_no_recovery_key_to_replace() {
    let mut v = TestVault::new(None);
    assert!(v.mgr.regenerate_recovery_key(&v.id).is_err());
}

// ---------------------------------------------------------------------------
// 12. Replacing the vault key: a new vault with a new key, the old one retired
// ---------------------------------------------------------------------------

/// A vault with a note and an attachment, replaced by a new one opened by `NEW_PASSWORD`.
/// Returns the old vault (whose manager also holds the new one), the answer, the note and the
/// attachment's content.
fn replaced_vault() -> (TestVault, ReplaceVaultKeyResponse, Note, Vec<u8>) {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut note = v.first_note();
    let content = b"anexo que precisa chegar ao cofre novo".to_vec();
    v.attach(&mut note, &content);
    let response = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();
    (v, response, note, content)
}

fn new_vault_of(response: &ReplaceVaultKeyResponse) -> VaultSummary {
    response.summary.clone().expect("a new vault was created")
}

fn remove_new_vault(response: &ReplaceVaultKeyResponse) {
    if let Some(new) = &response.summary {
        let _ = fs::remove_dir_all(&new.path);
    }
}

#[test]
fn a_retired_vault_is_not_taken_to_a_cloud_folder_it_is_not_in() {
    fn link(v: &mut TestVault, id: &str, folder: &str) -> Result<VaultSummary, VaultError> {
        v.mgr
            .link_cloud_folder(id, CloudProvider::GoogleDrive, folder.into(), folder.into())
    }
    fn linked_folder(v: &TestVault) -> Option<String> {
        let entry = v.mgr.registry.vaults.iter().find(|e| e.id == v.id).unwrap();
        entry.cloud_sync.as_ref().map(|c| c.remote_folder_id.clone())
    }

    // In no cloud when it was replaced: it enters none, open or locked
    let (mut v, response, _, _) = replaced_vault();
    let old = v.id.clone();
    assert!(link(&mut v, &old, "nova").is_err());
    v.mgr.lock_vault(&old);
    assert!(link(&mut v, &old, "nova").is_err());
    assert_eq!(linked_folder(&v), None);
    // The vault that replaced it is the one to be synced
    let new = new_vault_of(&response);
    assert!(link(&mut v, &new.id, "nova").is_ok());
    remove_new_vault(&response);

    // Already in a cloud: it stays there, so the other devices learn of the replacement, but
    // does not move
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    v.link_to_cloud();
    let old = v.id.clone();
    let response = v
        .mgr
        .replace_vault_key(&old, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();
    assert!(link(&mut v, &old, "folder").is_ok(), "the folder it is already in");
    assert!(link(&mut v, &old, "outra").is_err());
    assert_eq!(linked_folder(&v).as_deref(), Some("folder"));
    remove_new_vault(&response);
}

#[test]
fn replacing_the_key_gives_a_new_vault_that_the_old_key_and_password_cannot_open() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut note = v.first_note();
    let content = b"anexo que precisa chegar ao cofre novo".to_vec();
    let old_blob = v.attach(&mut note, &content);
    let old_dek = v.mgr.get_vault_dek_clone(&v.id).unwrap();
    v.mgr
        .upsert_sticky_state(StickyWindowState {
            vault_id: v.id.clone(),
            ..serde_json::from_value(serde_json::json!({ "vaultId": "", "noteId": note.id })).unwrap()
        })
        .unwrap();

    let response = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();
    let new = new_vault_of(&response);
    let recovery_key = response.recovery_key.clone().unwrap();
    assert_eq!(response.attachments_copied, 1);
    assert!(response.broken_attachments.is_empty());

    // Another vault, in another folder, already open and holding the same notes
    assert_ne!(new.id, v.id);
    assert_ne!(PathBuf::from(&new.path), v.dir);
    assert!(new.unlocked && new.encrypted && !new.retired);
    assert_eq!(new.name, "Teste");
    assert_eq!(v.mgr.registry.active_vault_id.as_deref(), Some(new.id.as_str()));
    let copied = v.mgr.get_note(&new.id, &note.id).unwrap();
    assert_eq!(copied, v.mgr.get_note(&v.id, &note.id).unwrap());
    assert_eq!(v.mgr.read_blob_bytes(&new.id, &note.attachments[0].hash).unwrap(), content);
    assert_eq!(v.mgr.get_sticky_state(&note.id).unwrap().vault_id, new.id, "post-its follow");

    // The old key reads neither the notes nor the attachments of the new vault
    let new_dir = PathBuf::from(&new.path);
    let new_env: VaultFileEnvelope =
        serde_json::from_slice(&fs::read(new_dir.join(VAULT_FILENAME)).unwrap()).unwrap();
    assert_ne!(new_env.vault_id, v.envelope().vault_id);
    assert!(decrypt_envelope_payload(&new_env, &old_dek).is_err());
    let new_blob = new_dir.join(BLOBS_DIRNAME).join(old_blob.file_name().unwrap());
    assert!(decrypt_blob(&old_dek, &fs::read(&new_blob).unwrap()).is_err());
    assert!(decrypt_blob(&old_dek, &fs::read(&old_blob).unwrap()).is_ok(), "the old file is untouched");

    // None of the old ways in was carried over
    assert_eq!(
        new_env.key_slots.iter().map(|s| s.kind.clone()).collect::<Vec<_>>(),
        vec![KeySlotKind::Password, KeySlotKind::RecoveryKey]
    );
    v.mgr.lock_vault(&new.id);
    assert!(v.mgr.unlock_vault(&new.id, Some(OLD_PASSWORD.into())).is_err());
    assert!(v.mgr.unlock_vault(&new.id, Some(recovery_key)).is_ok());
    v.mgr.lock_vault(&new.id);
    assert!(v.mgr.unlock_vault(&new.id, Some(NEW_PASSWORD.into())).is_ok());
    assert!(v.mgr.create_quick_note(&new.id).is_ok(), "the new vault is an ordinary vault");
    remove_new_vault(&response);
}

#[test]
fn the_replaced_vault_is_kept_to_be_read_but_takes_no_more_changes() {
    let (mut v, response, note, content) = replaced_vault();
    let new = new_vault_of(&response);

    let old = v.mgr.list_vaults().into_iter().find(|s| s.id == v.id).unwrap();
    assert!(old.retired);
    assert_eq!(old.replaced_by.as_deref(), Some(new.id.as_str()));
    assert_eq!(Some(old.name.clone()), response.old_vault_name);
    assert!(old.name.starts_with("Teste ("), "{}", old.name);

    // Still there to be checked
    assert_eq!(v.mgr.get_note(&v.id, &note.id).unwrap().title, note.title);
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &note.attachments[0].hash).unwrap(), content);

    // Nothing more goes into it
    assert!(v.mgr.save_note(&v.id, note.clone()).is_err());
    assert!(v.mgr.create_quick_note(&v.id).is_err());
    assert!(v.mgr.save_blob(&v.id, "b.txt".into(), "text/plain".into(), B64.encode(b"x")).is_err());
    assert!(v.mgr.delete_note_permanently(&v.id, &note.id).is_err());
    assert!(v.mgr.empty_trash(&v.id).is_err());
    assert!(v.mgr.change_password(&v.id, "mais-uma-senha".into()).is_err());
    assert!(v.mgr.regenerate_recovery_key(&v.id).is_err());
    assert!(v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password("ainda-outra".into()), false)
        .is_err());

    // Versions that do not know the mark refuse the file instead of dropping the mark
    assert_eq!(v.envelope().version, crate::models::VAULT_SCHEMA_RETIRED);
    assert!(v.envelope().version > VAULT_SCHEMA_VERSION);

    // Locked, the list still says so; opened again with the old password, it is still retired
    v.mgr.lock_vault(&v.id);
    assert!(v.mgr.list_vaults().into_iter().any(|s| s.id == v.id && s.retired));
    assert!(v.opens_with(OLD_PASSWORD));
    assert!(v.mgr.create_quick_note(&v.id).is_err());
    remove_new_vault(&response);
}

#[test]
fn the_password_in_use_is_refused_for_the_new_vault() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let before = v.file();
    let err = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(OLD_PASSWORD.into()), false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("igual") || err.contains("same"), "{err}");
    assert!(v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password("abc".into()), false)
        .is_err());
    assert_eq!(v.file(), before, "nothing was changed");
    assert_eq!(v.mgr.registry.vaults.len(), 1);
    assert!(v.mgr.create_quick_note(&v.id).is_ok());
}

#[test]
fn a_vault_without_encryption_has_no_key_to_replace() {
    let mut v = TestVault::new(None);
    assert!(v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .is_err());
    assert_eq!(v.mgr.registry.vaults.len(), 1);
}

#[test]
fn a_new_vault_without_password_starts_with_its_recovery_key_alone() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let response = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::RecoveryKeyOnly, false)
        .unwrap();
    let new = new_vault_of(&response);
    assert_eq!(new.key_slot_kinds, vec![KeySlotKind::RecoveryKey]);
    v.mgr.lock_vault(&new.id);
    assert!(v.mgr.unlock_vault(&new.id, Some(OLD_PASSWORD.into())).is_err());
    assert!(v.mgr.unlock_vault(&new.id, response.recovery_key.clone()).is_ok());
    remove_new_vault(&response);
}

#[test]
fn a_damaged_or_missing_attachment_stops_the_replacement_unless_allowed() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut note = v.first_note();
    let good = v.attach(&mut note, b"anexo bom");
    let swapped = v.attach(&mut note, b"anexo trocado por outro");
    let missing = v.attach(&mut note, b"anexo que sumiu");
    // Another attachment's file under this one's name, and a file that is gone
    fs::write(&swapped, fs::read(&good).unwrap()).unwrap();
    fs::remove_file(&missing).unwrap();
    // Folders the replacement would have made next to the vault's own
    let prefix = format!("{} ", v.dir.file_name().unwrap().to_string_lossy());
    let parent = v.dir.parent().unwrap().to_path_buf();
    let left_behind = || {
        fs::read_dir(&parent)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .count()
    };

    let refused = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();
    assert!(refused.summary.is_none() && refused.recovery_key.is_none());
    assert_eq!(refused.broken_attachments.len(), 2);
    assert!(refused.broken_attachments.iter().all(|b| b.filename == "a.txt" && b.note_title == note.title));
    // Nothing was created and the vault goes on as before
    assert_eq!(v.mgr.registry.vaults.len(), 1);
    assert_eq!(left_behind(), 0, "no folder left behind");
    assert!(!v.mgr.list_vaults()[0].retired);
    assert!(v.mgr.create_quick_note(&v.id).is_ok());

    let allowed = v
        .mgr
        .replace_vault_key(&v.id, NewVaultProtection::Password(NEW_PASSWORD.into()), true)
        .unwrap();
    let new = new_vault_of(&allowed);
    assert_eq!(allowed.attachments_copied, 1);
    assert_eq!(allowed.broken_attachments.len(), 2);
    assert_eq!(v.mgr.read_blob_bytes(&new.id, &note.attachments[0].hash).unwrap(), b"anexo bom");
    assert!(v.mgr.read_blob_bytes(&new.id, &note.attachments[1].hash).is_err());
    remove_new_vault(&allowed);
}

#[test]
fn other_devices_learn_that_the_vault_was_replaced_and_stop_writing_to_it() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let before_replacing = a.file();
    let response = a
        .mgr
        .replace_vault_key(&a.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();

    // Something written on B before it knew still reaches the old vault, where it can be seen
    let late = b.mgr.create_quick_note(&b.id).unwrap();
    let outcome = b.merge(&a.file()).unwrap();
    assert!(outcome.report.became_retired);
    assert!(outcome.should_upload, "B's late note has to reach the other copies");
    assert!(b.mgr.list_vaults()[0].retired);
    assert_eq!(b.mgr.list_vaults()[0].replaced_by, response.summary.as_ref().map(|s| s.id.clone()));
    assert!(b.mgr.create_quick_note(&b.id).is_err(), "from now on nothing is written here");
    assert_eq!(b.envelope().version, crate::models::VAULT_SCHEMA_RETIRED);
    assert!(a.merge(&b.file()).is_ok());
    assert!(a.mgr.get_note(&a.id, &late.id).is_ok());

    // No older copy brings the vault back into use
    let outcome = b.merge(&before_replacing).unwrap();
    assert!(!outcome.report.became_retired && outcome.should_upload);
    assert!(b.mgr.create_quick_note(&b.id).is_err());
    assert!(b.opens_with(OLD_PASSWORD));
    assert!(b.mgr.list_vaults()[0].retired);
    remove_new_vault(&response);
}

#[test]
fn a_replaced_vault_in_a_synced_folder_is_noticed_by_the_folder_watcher() {
    let mut a = TestVault::new(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    let response = a
        .mgr
        .replace_vault_key(&a.id, NewVaultProtection::Password(NEW_PASSWORD.into()), false)
        .unwrap();

    fs::write(b.dir.join(VAULT_FILENAME), a.file()).unwrap();
    let report = b.mgr.sync_external_disk_change(&b.id).unwrap().expect("the change is reported");
    assert!(report.became_retired);
    assert!(b.mgr.create_quick_note(&b.id).is_err());
    assert!(b.mgr.registry.vaults[0].retired, "remembered for when the vault is locked");
    remove_new_vault(&response);
}

#[test]
fn a_vault_can_be_replaced_again_and_its_folders_do_not_pile_up_names() {
    let (mut v, first, note, content) = replaced_vault();
    let new = new_vault_of(&first);
    let second = v
        .mgr
        .replace_vault_key(&new.id, NewVaultProtection::Password("terceira-senha".into()), false)
        .unwrap();
    let newest = new_vault_of(&second);
    assert_eq!(v.mgr.read_blob_bytes(&newest.id, &note.attachments[0].hash).unwrap(), content);
    assert!(v.mgr.list_vaults().into_iter().any(|s| s.id == new.id && s.retired));

    let folder = |path: &str| PathBuf::from(path).file_name().unwrap().to_string_lossy().to_string();
    let original = folder(&v.dir.to_string_lossy());
    for name in [folder(&new.path), folder(&newest.path)] {
        let stamp = name.strip_prefix(&format!("{original} ")).expect("same name plus a moment");
        assert!(is_replacement_stamp(&stamp[..15]), "{name}");
    }
    remove_new_vault(&first);
    remove_new_vault(&second);
}

// ---------------------------------------------------------------------------
// 13. What is in the folder is checked before it is trusted or written over
// ---------------------------------------------------------------------------

#[test]
fn an_attachment_put_in_the_place_of_another_is_refused_when_read() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut note = v.first_note();
    let one = v.attach(&mut note, b"conteudo UM");
    let two = v.attach(&mut note, b"conteudo DOIS, outro arquivo");
    let (h1, h2) = (note.attachments[0].hash.clone(), note.attachments[1].hash.clone());
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &h1).unwrap(), b"conteudo UM");

    // Both files are genuine and encrypted with the vault key: only their names were swapped
    let (b1, b2) = (fs::read(&one).unwrap(), fs::read(&two).unwrap());
    fs::write(&one, &b2).unwrap();
    fs::write(&two, &b1).unwrap();
    assert!(v.mgr.read_blob_bytes(&v.id, &h1).is_err());
    assert!(v.mgr.read_blob_b64(&v.id, &h2).is_err());

    fs::write(&one, &b1).unwrap();
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &h1).unwrap(), b"conteudo UM");
}

#[test]
fn a_damaged_attachment_of_a_vault_without_encryption_is_refused_when_read() {
    let mut v = TestVault::new(None);
    let mut note = v.first_note();
    let file = v.attach(&mut note, b"conteudo sem cifra");
    let hash = note.attachments[0].hash.clone();
    assert_eq!(v.mgr.read_blob_bytes(&v.id, &hash).unwrap(), b"conteudo sem cifra");
    fs::write(&file, b"conteudo sem cifrA").unwrap();
    assert!(v.mgr.read_blob_bytes(&v.id, &hash).is_err());
}

/// A complete `vault.snote` of this same vault that its key does not open: written with another
/// key, and holding a note that exists nowhere else.
fn file_under_another_key(v: &TestVault) -> Vec<u8> {
    let (env, mut payload) = {
        let uv = v.mgr.unlocked.get(&v.id).unwrap();
        (uv.envelope.clone(), uv.payload.clone())
    };
    let other_key = Dek::generate();
    let slot = create_key_slot(&other_key, NEW_PASSWORD, KeySlotKind::Password, "Senha".into()).unwrap();
    let mut only_there = payload.notes[0].clone();
    only_there.id = Uuid::new_v4().to_string();
    only_there.title = "so existe no arquivo com outra chave".into();
    payload.notes.push(only_there);
    payload.key_slot_seals = seal_key_slots(std::slice::from_ref(&slot), &[]);
    let (nonce, ciphertext) =
        encrypt_payload_bytes(&other_key, &serde_json::to_vec(&payload).unwrap()).unwrap();
    serde_json::to_vec(&VaultFileEnvelope {
        key_slots: vec![slot],
        nonce_b64: Some(nonce),
        ciphertext_b64: Some(ciphertext),
        ..env
    })
    .unwrap()
}

fn kept_unreadable(v: &TestVault) -> Vec<String> {
    v.mgr
        .refused_copies(&v.id)
        .into_iter()
        .filter(|name| name.starts_with("vault.snote.unreadable-"))
        .collect()
}

#[test]
fn a_vault_file_the_key_does_not_open_is_kept_instead_of_written_over_by_a_save() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let foreign = file_under_another_key(&v);
    fs::write(v.dir.join(VAULT_FILENAME), &foreign).unwrap();

    let mine = v.mgr.create_quick_note(&v.id).unwrap();
    let kept = kept_unreadable(&v);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(fs::read(v.dir.join(&kept[0])).unwrap(), foreign, "kept exactly as it came");
    assert_eq!(v.mgr.refused_copies(&v.id), kept, "and the user is told about it");

    // This device goes on with what it had
    assert!(v.opens_with(OLD_PASSWORD));
    assert!(v.mgr.get_note(&v.id, &mine.id).is_ok());
}

#[test]
fn the_folder_watcher_also_keeps_a_vault_file_the_key_does_not_open() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.mgr.get_notes(&v.id).unwrap();
    let foreign = file_under_another_key(&v);
    fs::write(v.dir.join(VAULT_FILENAME), &foreign).unwrap();

    v.mgr.sync_external_disk_change(&v.id).unwrap();
    let kept = kept_unreadable(&v);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(fs::read(v.dir.join(&kept[0])).unwrap(), foreign);
    assert_ne!(v.file(), foreign, "our vault is back in its place");
    assert!(v.opens_with(OLD_PASSWORD));
    assert_eq!(v.mgr.get_notes(&v.id).unwrap(), ours);

    // Nothing more happens while the folder stays as it is
    assert!(v.mgr.sync_external_disk_change(&v.id).unwrap().is_none());
    assert_eq!(kept_unreadable(&v), kept);
}

#[test]
fn a_conflict_copy_the_key_does_not_open_is_kept_under_the_name_the_user_is_warned_about() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.mgr.get_notes(&v.id).unwrap();
    let on_disk = v.file();
    let foreign = file_under_another_key(&v);
    let conflict = v.dir.join("vault (1).snote");
    fs::write(&conflict, &foreign).unwrap();
    assert!(v.mgr.refused_copies(&v.id).is_empty(), "not known to be unreadable before it is tried");

    v.mgr.sync_external_disk_change(&v.id).unwrap();
    let kept = kept_unreadable(&v);
    assert_eq!(kept.len(), 1, "the user is told: {:?}", v.mgr.refused_copies(&v.id));
    assert_eq!(fs::read(v.dir.join(&kept[0])).unwrap(), foreign, "kept exactly as it came");
    assert!(!conflict.exists());
    assert_eq!(v.mgr.get_notes(&v.id).unwrap(), ours);
    assert_eq!(v.file(), on_disk, "our vault file had nothing to do with it");

    // Nothing more happens while the folder stays as it is
    assert!(v.mgr.sync_external_disk_change(&v.id).unwrap().is_none());
    assert_eq!(kept_unreadable(&v), kept);

    // A copy saved by a newer app is not unreadable for good: it waits there for the update
    let newer = file_from_a_newer_app(&v, one_more_note);
    fs::write(&conflict, &newer).unwrap();
    let _ = v.mgr.sync_external_disk_change(&v.id);
    assert_eq!(fs::read(&conflict).unwrap(), newer);
    assert_eq!(kept_unreadable(&v), kept);
    assert_eq!(v.mgr.get_notes(&v.id).unwrap(), ours);
}

#[test]
fn a_file_cut_short_in_the_folder_is_still_just_replaced() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let whole = v.file();
    fs::write(v.dir.join(VAULT_FILENAME), &whole[..whole.len() / 2]).unwrap();
    assert!(v.mgr.create_quick_note(&v.id).is_ok());
    assert!(v.mgr.refused_copies(&v.id).is_empty(), "nothing in it to keep");
    assert!(v.opens_with(OLD_PASSWORD));
}

/// Makes every save of the vault file fail, as with a full disk or a file held by another
/// program. The file itself stays as it was.
fn block_saving(v: &TestVault) {
    fs::create_dir(v.dir.join(VAULT_FILENAME).with_extension("tmp")).unwrap();
}

fn allow_saving(v: &TestVault) {
    fs::remove_dir(v.dir.join(VAULT_FILENAME).with_extension("tmp")).unwrap();
}

#[test]
fn a_note_change_that_was_not_saved_does_not_stay_in_memory() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let notes = v.mgr.get_notes(&v.id).unwrap();
    let on_disk = v.file();
    let mut edited = v.first_note();
    edited.plain_text = "edited".into();
    edited.content_html = "<p>edited</p>".into();
    let mut pinned = v.first_note();
    pinned.pinned = !pinned.pinned;

    block_saving(&v);
    assert!(v.mgr.save_note(&v.id, edited).is_err());
    assert!(v.mgr.save_note(&v.id, pinned).is_err());
    assert!(v.mgr.create_quick_note(&v.id).is_err());
    assert!(v
        .mgr
        .reorder_notes(&v.id, vec![notes[0].id.clone()], Some((notes[0].id.clone(), !notes[0].pinned)))
        .is_err());
    assert_eq!(v.mgr.get_notes(&v.id).unwrap(), notes, "the user was told nothing changed");
    assert_eq!(v.file(), on_disk);

    // A save that works later writes its own change, and none of the refused ones
    allow_saving(&v);
    let added = v.mgr.create_quick_note(&v.id).unwrap();
    assert!(v.opens_with(OLD_PASSWORD));
    let after = v.mgr.get_notes(&v.id).unwrap();
    assert_eq!(after.len(), notes.len() + 1);
    for old in &notes {
        assert!(after.contains(old), "note {} came back as it was", old.id);
    }
    assert!(after.iter().any(|n| n.id == added.id));
}

#[test]
fn a_deletion_that_was_not_saved_does_not_stay_in_memory() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let mut trashed = v.first_note();
    trashed.deleted_at = Some(Utc::now().to_rfc3339());
    let trashed = v.mgr.save_note(&v.id, trashed).unwrap();

    block_saving(&v);
    assert!(v.mgr.delete_note_permanently(&v.id, &trashed.id).is_err());
    assert!(v.mgr.empty_trash(&v.id).is_err());
    assert_eq!(v.mgr.get_notes(&v.id).unwrap(), vec![trashed.clone()]);

    allow_saving(&v);
    v.mgr.create_quick_note(&v.id).unwrap();
    assert!(v.opens_with(OLD_PASSWORD));
    assert!(v.mgr.get_notes(&v.id).unwrap().contains(&trashed), "still in the trash");
    assert!(v.mgr.unlocked[&v.id].payload.deleted_notes.is_empty());
}

#[test]
fn a_password_change_that_was_not_saved_is_not_written_by_a_later_save() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));

    block_saving(&v);
    assert!(v.mgr.change_password(&v.id, NEW_PASSWORD.into()).is_err());

    allow_saving(&v);
    v.mgr.create_quick_note(&v.id).unwrap();
    assert!(v.opens_with(OLD_PASSWORD), "the user was told the password did not change");
    assert!(!v.opens_with(NEW_PASSWORD));
}

#[test]
fn ways_to_open_changed_without_being_saved_go_back_to_what_the_file_has() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let slots = |v: &TestVault| -> Vec<(String, String)> {
        v.mgr
            .list_key_slots(&v.id)
            .unwrap()
            .into_iter()
            .map(|s| (s.id, s.label))
            .collect()
    };
    let before = slots(&v);
    let recovery = v
        .envelope()
        .key_slots
        .into_iter()
        .find(|s| s.kind == KeySlotKind::RecoveryKey)
        .unwrap();

    block_saving(&v);
    assert!(v.mgr.regenerate_recovery_key(&v.id).is_err());
    assert!(v.mgr.remove_key_slot(&v.id, &recovery.id).is_err());
    assert!(v.mgr.rename_key_slot(&v.id, &recovery.id, "other name").is_err());
    assert_eq!(slots(&v), before);

    allow_saving(&v);
    v.mgr.create_quick_note(&v.id).unwrap();
    assert!(v.opens_with(OLD_PASSWORD));
    assert_eq!(slots(&v), before, "what a later save wrote");
    assert!(
        v.mgr.unlocked[&v.id].payload.revoked_key_slots.is_empty(),
        "the Recovery Key the user still has was not revoked"
    );
}

/// A `vault.snote` of this vault, under its own key, whose content says it was saved by a newer
/// version of the app while the version at the top of the file still says the current one.
/// `content` is what that version saved, given the vault as it is here.
fn file_from_a_newer_app(v: &TestVault, content: impl Fn(&VaultPayload) -> serde_json::Value) -> Vec<u8> {
    let uv = v.mgr.unlocked.get(&v.id).unwrap();
    let mut saved = content(&uv.payload);
    saved["version"] = (VAULT_SCHEMA_MAX + 1).into();
    let mut env = uv.envelope.clone();
    match &uv.dek {
        Some(dek) => {
            let (nonce, ciphertext) =
                encrypt_payload_bytes(dek, &serde_json::to_vec(&saved).unwrap()).unwrap();
            env.nonce_b64 = Some(nonce);
            env.ciphertext_b64 = Some(ciphertext);
            serde_json::to_vec(&env).unwrap()
        }
        None => {
            let mut whole = serde_json::to_value(&env).unwrap();
            whole["plaintextPayload"] = saved;
            serde_json::to_vec(&whole).unwrap()
        }
    }
}

/// The same notes plus one, in the shape this version knows.
fn one_more_note(payload: &VaultPayload) -> serde_json::Value {
    let mut payload = payload.clone();
    let mut only_there = payload.notes[0].clone();
    only_there.id = Uuid::new_v4().to_string();
    only_there.title = "gravada pelo app mais novo".into();
    payload.notes.push(only_there);
    serde_json::to_value(&payload).unwrap()
}

fn says_to_update(err: VaultError) -> bool {
    let text = err.to_string();
    text.contains("newer version") || text.contains("mais nova")
}

#[test]
fn a_file_saved_by_a_newer_app_is_left_alone_even_when_only_its_content_says_so() {
    for password in [Some(OLD_PASSWORD), None] {
        let mut v = TestVault::new(password);
        let notes = v.mgr.get_notes(&v.id).unwrap();
        let newer = file_from_a_newer_app(&v, one_more_note);
        assert_eq!(
            crate::models::peek_vault_format(&newer),
            VaultFormat::Supported,
            "the top of the file does not give it away"
        );
        fs::write(v.dir.join(VAULT_FILENAME), &newer).unwrap();

        // Folder watcher
        assert!(says_to_update(v.mgr.sync_external_disk_change(&v.id).unwrap_err()));
        // A save
        let mut edited = v.first_note();
        edited.plain_text = "edited".into();
        assert!(says_to_update(v.mgr.save_note(&v.id, edited).unwrap_err()));

        assert_eq!(v.file(), newer, "not written over");
        assert!(v.mgr.refused_copies(&v.id).is_empty(), "nor set aside as unreadable");
        assert_eq!(v.mgr.get_notes(&v.id).unwrap(), notes, "nor merged");
    }
}

#[test]
fn a_cloud_file_saved_by_a_newer_app_asks_for_the_update_instead_of_the_password() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.file();
    let newer = file_from_a_newer_app(&v, one_more_note);

    assert!(says_to_update(v.merge(&newer).err().unwrap()));
    assert_eq!(v.file(), ours);
}

#[test]
fn what_a_newer_app_saved_is_recognised_even_when_this_one_cannot_read_it() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    // A shape this version does not know: its notes are no longer a list
    let newer = file_from_a_newer_app(&v, |_| serde_json::json!({ "notes": { "by_id": {} } }));
    fs::write(v.dir.join(VAULT_FILENAME), &newer).unwrap();

    assert!(says_to_update(v.mgr.sync_external_disk_change(&v.id).unwrap_err()));
    assert!(says_to_update(v.mgr.create_quick_note(&v.id).unwrap_err()));
    assert_eq!(v.file(), newer);
    assert!(v.mgr.refused_copies(&v.id).is_empty());

    // Locked, it does not open either, and says why
    v.mgr.lock_vault(&v.id);
    assert!(says_to_update(v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).err().unwrap()));
}

// ---------------------------------------------------------------------------
// The device's own copy of the vault file, against a file put back to an older version
// ---------------------------------------------------------------------------

fn own_copy_file(v: &TestVault) -> PathBuf {
    let dir = v.mgr.own_copies_dir.as_ref().unwrap();
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|f| f.extension().is_some_and(|e| e == "snote"));
    assert!(files.len() <= 1, "one copy per vault");
    files.pop().unwrap_or_else(|| dir.join("none.snote"))
}

fn add_note(v: &mut TestVault, title: &str) -> Note {
    let note = v.mgr.create_quick_note(&v.id).unwrap();
    retitle(v, &note.id, title)
}

/// What someone able to write to the vault folder does while the vault is locked.
fn put_back(v: &mut TestVault, older_file: &[u8]) {
    v.mgr.lock_vault(&v.id);
    fs::write(v.dir.join(VAULT_FILENAME), older_file).unwrap();
}

#[test]
fn a_vault_file_put_back_to_an_older_version_gets_its_notes_back_on_unlock() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let edited = add_note(&mut v, "antes");
    let older = v.file();
    add_note(&mut v, "depois");
    let kept = retitle(&mut v, &edited.id, "editada depois");
    let before = titles(&v);

    put_back(&mut v, &older);
    let summary = v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();

    assert_eq!(titles(&v), before, "nothing this device had saved is missing");
    assert_eq!(v.mgr.get_note(&v.id, &kept.id).unwrap().title, "editada depois");
    let restored = summary.restored_from_own_copy.expect("the user is told");
    assert_eq!(restored.notes, 2, "one note back, one back to its later version");

    // The folder has the whole vault again: a device with no copy of its own reads it there
    let elsewhere = v.clone_to_other_device(Some(OLD_PASSWORD));
    assert_eq!(titles(&elsewhere), before);
    assert_eq!(fs::read(own_copy_file(&v)).unwrap(), v.file());

    // Told once: the next unlock finds the file as this device left it
    v.mgr.lock_vault(&v.id);
    let again = v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();
    assert!(again.restored_from_own_copy.is_none());
    assert_eq!(titles(&v), before);
}

#[test]
fn a_password_changed_since_does_not_open_a_file_put_back_to_an_older_version() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let older = v.file();
    v.mgr.change_password(&v.id, NEW_PASSWORD.into()).unwrap();
    add_note(&mut v, "depois da troca");
    let before = titles(&v);

    put_back(&mut v, &older);
    assert!(
        v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).is_err(),
        "the old password stays revoked"
    );
    assert_eq!(v.file(), older, "a refused unlock writes nothing");

    // The new password is not in the older file: it is known from the device's own copy
    v.mgr.unlock_vault(&v.id, Some(NEW_PASSWORD.into())).unwrap();
    assert_eq!(titles(&v), before);

    // And the file in the folder no longer opens with the old one, here or anywhere else
    assert!(!v.opens_with(OLD_PASSWORD));
    let mut elsewhere = v.clone_to_other_device(None);
    assert!(elsewhere.mgr.unlock_vault(&elsewhere.id, Some(OLD_PASSWORD.into())).is_err());
    assert!(elsewhere.mgr.unlock_vault(&elsewhere.id, Some(NEW_PASSWORD.into())).is_ok());
}

#[test]
fn a_locked_vault_lists_the_unlock_methods_of_its_own_copy_too() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let older = v.file();
    let keyfile = v.dir.join("chave.key");
    crate::keyslots::generate_keyfile_to_path(&keyfile).unwrap();
    let dek = v.mgr.get_vault_dek_clone(&v.id).unwrap();
    let slot = crate::keyslots::create_keyfile_slot(&dek, &keyfile, "Arquivo".into(), None).unwrap();
    v.mgr.add_key_slot(&v.id, slot).unwrap();

    put_back(&mut v, &older);
    let listed = v.mgr.list_vaults().into_iter().find(|s| s.id == v.id).unwrap();
    assert!(
        listed.key_slot_kinds.contains(&KeySlotKind::Keyfile),
        "the keyfile added since is still offered"
    );
}

#[test]
fn a_note_deleted_since_stays_deleted_when_the_file_is_put_back() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let gone = add_note(&mut v, "apagada depois");
    let older = v.file();
    v.mgr.delete_note_permanently(&v.id, &gone.id).unwrap();

    put_back(&mut v, &older);
    v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();
    assert!(v.mgr.get_note(&v.id, &gone.id).is_err());
}

#[test]
fn a_newer_file_from_another_device_is_taken_as_it_is() {
    let mut a = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    add_note(&mut a, "de A");
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    add_note(&mut b, "de B");
    let from_b = b.file();

    // The program that syncs the folder brings B's file while the vault is locked here
    put_back(&mut a, &from_b);
    let summary = a.mgr.unlock_vault(&a.id, Some(OLD_PASSWORD.into())).unwrap();

    assert!(summary.restored_from_own_copy.is_none(), "B's file had all that A had saved");
    assert_eq!(titles(&a), titles(&b));
    assert_eq!(a.file(), from_b, "nothing to write back");
    assert_eq!(fs::read(own_copy_file(&a)).unwrap(), from_b, "the copy follows the file");
}

#[test]
fn a_file_from_a_device_that_had_not_received_the_last_save_loses_nothing() {
    let mut a = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let mut b = a.clone_to_other_device(Some(OLD_PASSWORD));
    add_note(&mut a, "de A, que B não recebeu");
    add_note(&mut b, "de B");

    put_back(&mut a, &b.file());
    let summary = a.mgr.unlock_vault(&a.id, Some(OLD_PASSWORD.into())).unwrap();

    assert!(titles(&a).contains(&"de A, que B não recebeu".to_string()));
    assert!(titles(&a).contains(&"de B".to_string()));
    assert_eq!(summary.restored_from_own_copy.map(|r| r.notes), Some(1));
}

#[test]
fn an_open_vault_keeps_no_copy_and_the_copy_of_an_encrypted_one_is_encrypted() {
    let mut v = TestVault::keeping_own_copy(None);
    add_note(&mut v, "texto que não pode ficar em claro");
    assert!(!own_copy_file(&v).exists(), "an open vault has no second place with its notes");

    v.mgr.enable_encryption(&v.id, NEW_PASSWORD.into()).unwrap();
    let copy = fs::read(own_copy_file(&v)).unwrap();
    assert_eq!(copy, v.file());
    assert!(!String::from_utf8_lossy(&copy).contains("texto que não pode ficar em claro"));

    // A vault created encrypted has its copy from the start
    let created = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    assert_eq!(fs::read(own_copy_file(&created)).unwrap(), created.file());
}

#[test]
fn the_copy_goes_when_the_vault_leaves_the_list() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    let copy = own_copy_file(&v);
    assert!(copy.exists());
    v.mgr.remove_vault_from_registry(&v.id).unwrap();
    assert!(!copy.exists());
}

#[test]
fn a_copy_that_is_damaged_or_of_another_vault_is_not_used() {
    let mut v = TestVault::keeping_own_copy(Some(OLD_PASSWORD));
    add_note(&mut v, "nota");
    let before = titles(&v);
    let copy = own_copy_file(&v);

    // Damaged
    v.mgr.lock_vault(&v.id);
    fs::write(&copy, b"{ cortado").unwrap();
    let summary = v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();
    assert!(summary.restored_from_own_copy.is_none());
    assert_eq!(titles(&v), before);
    assert_eq!(fs::read(&copy).unwrap(), v.file(), "and is written again");

    // Of another vault, with another key
    let other = TestVault::new(Some(NEW_PASSWORD));
    v.mgr.lock_vault(&v.id);
    fs::write(&copy, other.file()).unwrap();
    assert!(v.mgr.unlock_vault(&v.id, Some(NEW_PASSWORD.into())).is_err());
    let summary = v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();
    assert!(summary.restored_from_own_copy.is_none());
    assert_eq!(titles(&v), before);

    // Of this vault's id, but encrypted with a key that is not this vault's
    v.mgr.lock_vault(&v.id);
    let mut forged = other.envelope();
    forged.vault_id = v.envelope().vault_id;
    fs::write(&copy, serde_json::to_vec(&forged).unwrap()).unwrap();
    assert!(v.mgr.unlock_vault(&v.id, Some(NEW_PASSWORD.into())).is_err());
    let summary = v.mgr.unlock_vault(&v.id, Some(OLD_PASSWORD.into())).unwrap();
    assert!(summary.restored_from_own_copy.is_none());
    assert_eq!(titles(&v), before);
}

#[test]
fn the_id_of_a_vault_never_names_a_file_outside_the_folder_of_the_copies() {
    let v = TestVault::keeping_own_copy(None);
    let dir = v.mgr.own_copies_dir.clone().unwrap();
    for id in ["../../fora", "C:\\Windows\\x", "a/b", ""] {
        let path = v.mgr.own_copy_path(id).unwrap();
        assert_eq!(path.parent(), Some(dir.as_path()), "{id}");
    }
}

// ---------------------------------------------------------------------------
// Bringing in, at the user's request, the notes of an unencrypted copy the app refused
// ---------------------------------------------------------------------------

const COPY: &str = "vault (1).snote";

/// A vault encrypted on device A while device B, which does not know it yet, goes on using its
/// unencrypted copy. Returns both and the note they had in common.
fn encrypted_here_and_still_open_elsewhere() -> (TestVault, TestVault, Note) {
    let mut a = TestVault::new(None);
    let first = a.first_note().id;
    let common = retitle(&mut a, &first, "comum");
    let b = a.clone_to_other_device(None);
    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
    (a, b, common)
}

/// The program that syncs the folder leaves B's file next to A's vault as a conflict copy.
fn leave_copy_of(b: &TestVault, a: &TestVault) {
    fs::write(a.dir.join(COPY), b.file()).unwrap();
    assert_eq!(a.mgr.refused_copies(&a.id), vec![COPY.to_string()]);
}

fn set_text(v: &mut TestVault, note_id: &str, text: &str) -> Note {
    let mut note = v.mgr.get_note(&v.id, note_id).unwrap();
    note.content_html = format!("<p>{text}</p>");
    note.plain_text = text.into();
    v.mgr.save_note(&v.id, note).unwrap()
}

#[test]
fn the_notes_of_a_refused_copy_come_in_without_replacing_anything() {
    let (mut a, mut b, common) = encrypted_here_and_still_open_elsewhere();
    add_note(&mut b, "nova em B");
    set_text(&mut b, &common.id, "texto de B");
    let ours = set_text(&mut a, &common.id, "texto de A");
    leave_copy_of(&b, &a);
    let before = titles(&a);

    // Looking first changes nothing
    let preview = a.mgr.preview_refused_copy(&a.id, COPY).unwrap();
    assert_eq!(preview.new_notes, vec!["nova em B".to_string()]);
    assert_eq!(preview.changed_notes, vec!["comum".to_string()]);
    assert_eq!(titles(&a), before);
    assert!(a.dir.join(COPY).exists());

    let done = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert_eq!(done.new_notes, preview.new_notes);
    assert_eq!(done.changed_notes, preview.changed_notes);
    assert!(done.copy_deleted);

    let notes = a.mgr.get_notes(&a.id).unwrap();
    assert_eq!(notes.len(), 3);
    assert_eq!(a.mgr.get_note(&a.id, &common.id).unwrap(), ours, "our text is untouched");
    assert!(notes.iter().any(|n| n.title == "nova em B"));
    let copy = notes.iter().find(|n| n.title == "comum (Conflito/Conflict)").unwrap();
    assert_eq!(copy.plain_text, "texto de B");

    // The copy, which held the notes unencrypted, is gone, and so is the warning
    assert!(!a.dir.join(COPY).exists());
    assert!(a.mgr.refused_copies(&a.id).is_empty());
    assert!(a.envelope().encrypted);
    assert!(!String::from_utf8_lossy(&a.file()).contains("texto de B"));

    // The same copy arriving again brings nothing twice
    leave_copy_of(&b, &a);
    let again = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert!(again.new_notes.is_empty() && again.changed_notes.is_empty());
    assert_eq!(again.already_there, 2);
    assert_eq!(a.mgr.get_notes(&a.id).unwrap().len(), 3);
    assert!(!a.dir.join(COPY).exists());
}

#[test]
fn an_older_version_of_a_note_in_a_refused_copy_is_not_brought_in() {
    let (mut a, b, common) = encrypted_here_and_still_open_elsewhere();
    set_text(&mut a, &common.id, "editada em A depois");
    leave_copy_of(&b, &a);

    let done = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert!(done.new_notes.is_empty() && done.changed_notes.is_empty());
    assert_eq!(done.already_there, 1);
    assert_eq!(titles(&a), vec!["comum".to_string()]);
}

#[test]
fn a_refused_copy_cannot_delete_notes_or_change_how_the_vault_opens() {
    let mut v = TestVault::new(Some(OLD_PASSWORD));
    let ours = v.first_note();
    let mut forged = forge_open_copy(&v.envelope(), vec![evil_note(&ours)]);
    let now = Utc::now().to_rfc3339();
    let payload = forged.plaintext_payload.as_mut().unwrap();
    payload.deleted_notes = vec![NoteTombstone {
        id: ours.id.clone(),
        deleted_at: "2999-01-01T00:00:00Z".into(),
        blob_hashes: vec![],
    }];
    payload.revoked_key_slots = v
        .envelope()
        .key_slots
        .iter()
        .map(|s| RevokedKeySlot { id: s.id.clone(), revoked_at: now.clone() })
        .collect();
    payload.retired = Some(RetiredVault { retired_at: now, replaced_by: None });
    forged.key_slots.clear();
    fs::write(v.dir.join(COPY), serde_json::to_vec(&forged).unwrap()).unwrap();

    let done = v.mgr.import_refused_copy(&v.id, COPY).unwrap();
    assert_eq!(done.new_notes.len(), 1, "its note comes in, as the user asked");
    assert_eq!(v.mgr.get_note(&v.id, &ours.id).unwrap(), ours);
    assert!(v.mgr.create_quick_note(&v.id).is_ok(), "the vault was not retired");
    assert_eq!(v.envelope().key_slots.len(), 2);
    assert!(v.opens_with(OLD_PASSWORD));
}

#[test]
fn a_note_deleted_from_the_vault_comes_back_from_a_refused_copy_only_as_a_copy() {
    let (mut a, b, common) = encrypted_here_and_still_open_elsewhere();
    a.mgr.delete_note_permanently(&a.id, &common.id).unwrap();
    leave_copy_of(&b, &a);

    let done = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert_eq!(done.changed_notes, vec!["comum".to_string()]);
    assert!(a.mgr.get_note(&a.id, &common.id).is_err(), "the deleted note stays deleted");
    let copy = a.first_note();
    assert_eq!(copy.title, "comum (Conflito/Conflict)");

    // Deleted in turn, it does not come back with the same copy
    a.mgr.delete_note_permanently(&a.id, &copy.id).unwrap();
    leave_copy_of(&b, &a);
    let again = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert!(again.new_notes.is_empty() && again.changed_notes.is_empty());
    assert!(a.mgr.get_notes(&a.id).unwrap().is_empty());
}

#[test]
fn attachments_of_a_refused_copy_come_in_only_if_their_file_is_what_its_name_says() {
    let (mut a, mut b, _) = encrypted_here_and_still_open_elsewhere();
    let mut note = add_note(&mut b, "com anexos");
    let good = b.attach(&mut note, b"anexo que chegou");
    let missing = b.attach(&mut note, b"anexo que nao chegou");
    let swapped = b.attach(&mut note, b"anexo trocado");
    assert_eq!(note.attachments.len(), 3);
    let in_a = |from: &Path| a.dir.join(BLOBS_DIRNAME).join(from.file_name().unwrap());
    let (good_in_a, missing_in_a, swapped_in_a) = (in_a(&good), in_a(&missing), in_a(&swapped));
    fs::create_dir_all(good_in_a.parent().unwrap()).unwrap();
    // B wrote them unencrypted; the program that syncs the folder brought two of them
    fs::copy(&good, &good_in_a).unwrap();
    fs::write(&swapped_in_a, b"outro conteudo").unwrap();
    leave_copy_of(&b, &a);

    let done = a.mgr.import_refused_copy(&a.id, COPY).unwrap();
    assert_eq!(done.attachments_left_out, 2);
    let brought = a.mgr.get_note(&a.id, &note.id).unwrap();
    assert_eq!(brought.attachments.len(), 1);
    let hash = &brought.attachments[0].hash;
    assert_eq!(a.mgr.read_blob_bytes(&a.id, hash).unwrap(), b"anexo que chegou");
    assert!(has_blob_header(&good_in_a), "encrypted now that a note of the vault uses it");
    assert!(!missing_in_a.exists());
}

#[test]
fn only_an_unencrypted_copy_of_this_very_vault_listed_as_refused_is_brought_in() {
    let (mut a, b, _) = encrypted_here_and_still_open_elsewhere();
    leave_copy_of(&b, &a);
    let refuses = |v: &mut TestVault, name: &str| {
        let before = v.mgr.get_notes(&v.id).unwrap();
        let refused = v.mgr.preview_refused_copy(&v.id, name).is_err()
            && v.mgr.import_refused_copy(&v.id, name).is_err();
        refused && v.mgr.get_notes(&v.id).unwrap() == before
    };

    // Not a name from the list of refused copies
    assert!(refuses(&mut a, VAULT_FILENAME));
    assert!(refuses(&mut a, "../vault (1).snote"));
    assert!(refuses(&mut a, "nao-existe.snote"));

    // A file this vault's key does not open: there is nothing in it this device can read
    let other = TestVault::new(Some(OLD_PASSWORD));
    let unreadable = "vault.snote.unreadable-12345678";
    fs::write(a.dir.join(unreadable), other.file()).unwrap();
    assert!(a.mgr.refused_copies(&a.id).contains(&unreadable.to_string()));
    assert!(refuses(&mut a, unreadable));
    assert!(a.dir.join(unreadable).exists(), "and it is kept");
    fs::remove_file(a.dir.join(unreadable)).unwrap();

    // The unencrypted copy of another vault
    let stranger = TestVault::new(None);
    fs::write(a.dir.join("vault (2).snote"), stranger.file()).unwrap();
    assert!(refuses(&mut a, "vault (2).snote"));
    assert!(a.dir.join("vault (2).snote").exists());

    // A locked vault
    a.mgr.lock_vault(&a.id);
    assert!(a.mgr.import_refused_copy(&a.id, COPY).is_err());
    assert!(a.dir.join(COPY).exists());
}

// ---------------------------------------------------------------------------
// The unencrypted copy taken in right after encryption is enabled replaces nothing either
// ---------------------------------------------------------------------------

/// A vault linked to a cloud, shared with a device B that keeps its unencrypted copy, and then
/// encrypted on A. Returns both and the note they had in common.
fn encrypted_here_with_the_open_copy_still_in_the_cloud() -> (TestVault, TestVault, Note) {
    let mut a = TestVault::new(None);
    a.link_to_cloud();
    let first = a.first_note().id;
    let common = retitle(&mut a, &first, "comum");
    let b = a.clone_to_other_device(None);
    a.mgr.enable_encryption(&a.id, NEW_PASSWORD.into()).unwrap();
    assert!(a.mgr.accepts_open_remote(&a.id, SyncLink::Cloud));
    (a, b, common)
}

#[test]
fn a_note_changed_in_the_open_cloud_copy_never_replaces_ours() {
    let (mut a, mut b, common) = encrypted_here_with_the_open_copy_still_in_the_cloud();
    // B, which does not know about the encryption yet, edits on top of what both had. With the
    // ordinary merge this version would take the place of A's note: B's edits cover A's.
    set_text(&mut b, &common.id, "texto vindo da nuvem");
    add_note(&mut b, "nova em B");
    let ours = a.mgr.get_note(&a.id, &common.id).unwrap();

    let outcome = a.merge(&b.file()).unwrap();
    assert!(outcome.should_upload && outcome.replace_remote);
    assert_eq!(outcome.report.notes_added, 1);
    assert_eq!(outcome.report.notes_updated, 0, "nothing of ours was changed");
    assert_eq!(outcome.report.conflicts_created, 1);

    assert_eq!(a.mgr.get_note(&a.id, &common.id).unwrap(), ours, "our note is as it was");
    let notes = a.mgr.get_notes(&a.id).unwrap();
    let copy = notes.iter().find(|n| n.title == "comum (Conflito/Conflict)").unwrap();
    assert_eq!(copy.plain_text, "texto vindo da nuvem", "and B's edit is kept next to it");
    assert!(notes.iter().any(|n| n.title == "nova em B"));
    assert!(a.envelope().encrypted);
    assert!(!String::from_utf8_lossy(&a.file()).contains("texto vindo da nuvem"));
}

#[test]
fn what_the_open_cloud_copy_has_unchanged_or_older_brings_nothing() {
    let (mut a, b, common) = encrypted_here_with_the_open_copy_still_in_the_cloud();
    set_text(&mut a, &common.id, "editada em A depois");
    let before = a.mgr.get_notes(&a.id).unwrap();

    let outcome = a.merge(&b.file()).unwrap();
    assert!(outcome.replace_remote, "the open copy still has to be replaced by the encrypted one");
    assert_eq!(outcome.report.notes_added + outcome.report.conflicts_created, 0);
    assert_eq!(a.mgr.get_notes(&a.id).unwrap(), before);
}

#[test]
fn the_same_open_cloud_copy_taken_twice_brings_its_notes_once() {
    let (mut a, mut b, common) = encrypted_here_with_the_open_copy_still_in_the_cloud();
    set_text(&mut b, &common.id, "texto vindo da nuvem");
    let cloud = b.file();

    a.merge(&cloud).unwrap();
    let after_first = a.mgr.get_notes(&a.id).unwrap();
    let again = a.merge(&cloud).unwrap();
    assert_eq!(again.report.notes_added + again.report.conflicts_created, 0);
    assert_eq!(a.mgr.get_notes(&a.id).unwrap(), after_first);
}

#[test]
fn attachments_listed_in_the_open_cloud_copy_are_kept_for_the_sync_to_download() {
    let (mut a, mut b, _) = encrypted_here_with_the_open_copy_still_in_the_cloud();
    let mut note = add_note(&mut b, "com anexo");
    b.attach(&mut note, b"anexo que a sincronizacao ainda vai baixar");

    a.merge(&b.file()).unwrap();
    let brought = a.mgr.get_note(&a.id, &note.id).unwrap();
    assert_eq!(brought.attachments.len(), 1, "its file is not here yet, and that is expected");
}
