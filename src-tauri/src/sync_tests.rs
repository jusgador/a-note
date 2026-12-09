//! Whole syncs against an in-memory storage provider: what reaches the cloud, in which order,
//! and what happens when a step fails or the vault changes halfway.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Mutex;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use uuid::Uuid;

use super::*;
use crate::cloud::RemoteBlob;
use crate::crypto::{sha256_hex, BLOB_MAGIC};
use crate::models::{
    CloudProvider, CloudSyncConfig, Note, RegistryFile, VaultFileEnvelope, VaultPayload,
};
use crate::vault::{SyncLink, BLOBS_DIRNAME, VAULT_FILENAME};

const ROOT: &str = "pasta-do-cofre";
const PASSWORD: &str = "senha-de-teste";

fn run<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

// ---------------------------------------------------------------------------
// In-memory provider
// ---------------------------------------------------------------------------

struct RemoteFile {
    folder: String,
    name: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct CloudState {
    next_id: u32,
    files: BTreeMap<String, RemoteFile>,
    folders: BTreeMap<String, (String, String)>,
    /// Every change made to the cloud, in order: "create x", "update x", "delete x".
    log: Vec<String>,
    fail_attachment_listing: bool,
    /// The vault's folder was deleted or is in the trash: it lists as empty.
    root_is_gone: bool,
}

#[derive(Default)]
struct FakeCloud {
    state: Mutex<CloudState>,
}

impl FakeCloud {
    fn put(&self, folder: &str, name: &str, bytes: &[u8]) {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = format!("f{}", s.next_id);
        s.files.insert(
            id,
            RemoteFile {
                folder: folder.into(),
                name: name.into(),
                bytes: bytes.to_vec(),
            },
        );
    }

    /// Replaces the content of the cloud `vault.snote`, as someone with access to the account could.
    fn overwrite_vault(&self, bytes: &[u8]) {
        let mut s = self.state.lock().unwrap();
        let file = s
            .files
            .values_mut()
            .find(|f| f.folder == ROOT && f.name == VAULT_FILENAME)
            .unwrap();
        file.bytes = bytes.to_vec();
    }

    /// Replaces the content of every cloud copy of the file called `name`.
    fn overwrite(&self, name: &str, bytes: &[u8]) {
        let mut s = self.state.lock().unwrap();
        for file in s.files.values_mut().filter(|f| f.name == name) {
            file.bytes = bytes.to_vec();
        }
    }

    fn copies(&self, name: &str) -> Vec<Vec<u8>> {
        let s = self.state.lock().unwrap();
        s.files
            .values()
            .filter(|f| f.name == name)
            .map(|f| f.bytes.clone())
            .collect()
    }

    fn vault(&self) -> VaultFileEnvelope {
        let copies = self.copies(VAULT_FILENAME);
        assert_eq!(copies.len(), 1, "exactly one vault.snote in the cloud");
        serde_json::from_slice(&copies[0]).unwrap()
    }

    fn log(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    fn contains_bytes(&self, needle: &[u8]) -> bool {
        let s = self.state.lock().unwrap();
        s.files
            .values()
            .any(|f| f.bytes.windows(needle.len()).any(|w| w == needle))
    }

    fn fail_attachment_listing(&self, fail: bool) {
        self.state.lock().unwrap().fail_attachment_listing = fail;
    }
}

impl RemoteFiles for FakeCloud {
    fn place(&self) -> String {
        "Google Drive".into()
    }

    fn folder_not_found(&self) -> String {
        crate::cloud_errors::folder_not_found(&CloudProvider::GoogleDrive)
    }

    async fn folder_name(&self, folder_id: &str) -> Result<Option<String>, String> {
        let s = self.state.lock().unwrap();
        if folder_id == ROOT {
            return Ok((!s.root_is_gone).then(|| "Pasta do cofre".to_string()));
        }
        Ok(s.folders.get(folder_id).map(|(_, name)| name.clone()))
    }

    async fn find_file(&self, folder_id: &str, name: &str) -> Result<Option<String>, String> {
        let s = self.state.lock().unwrap();
        Ok(s.files
            .iter()
            .find(|(_, f)| f.folder == folder_id && f.name == name)
            .map(|(id, _)| id.clone()))
    }

    async fn find_folder(&self, parent_id: &str, name: &str) -> Result<Option<String>, String> {
        let s = self.state.lock().unwrap();
        Ok(s.folders
            .iter()
            .find(|(_, (parent, n))| parent == parent_id && n == name)
            .map(|(id, _)| id.clone()))
    }

    async fn create_folder(&self, parent_id: &str, name: &str) -> Result<String, String> {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = format!("d{}", s.next_id);
        s.folders.insert(id.clone(), (parent_id.into(), name.into()));
        Ok(id)
    }

    async fn list_blobs(&self, folder_id: &str) -> Result<HashMap<String, Vec<RemoteBlob>>, String> {
        let s = self.state.lock().unwrap();
        if s.fail_attachment_listing {
            return Err("falha de rede simulada".into());
        }
        let mut by_name: HashMap<String, Vec<RemoteBlob>> = HashMap::new();
        for (id, f) in s.files.iter().filter(|(_, f)| f.folder == folder_id) {
            by_name.entry(f.name.clone()).or_default().push(RemoteBlob {
                id: id.clone(),
                size: Some(f.bytes.len() as u64),
            });
        }
        Ok(by_name)
    }

    async fn upload(
        &self,
        folder_id: &str,
        existing_id: Option<&str>,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String> {
        let mut s = self.state.lock().unwrap();
        if let Some(id) = existing_id {
            let file = s.files.get_mut(id).ok_or("arquivo inexistente")?;
            file.bytes = bytes;
            s.log.push(format!("update {}", name));
            return Ok(id.to_string());
        }
        s.next_id += 1;
        let id = format!("f{}", s.next_id);
        s.files.insert(
            id.clone(),
            RemoteFile {
                folder: folder_id.into(),
                name: name.into(),
                bytes,
            },
        );
        s.log.push(format!("create {}", name));
        Ok(id)
    }

    async fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        let s = self.state.lock().unwrap();
        s.files
            .get(id)
            .map(|f| f.bytes.clone())
            .ok_or_else(|| "arquivo inexistente".to_string())
    }

    async fn delete(&self, id: &str) -> Result<bool, String> {
        let mut s = self.state.lock().unwrap();
        match s.files.remove(id) {
            Some(f) => {
                s.log.push(format!("delete {}", f.name));
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

// ---------------------------------------------------------------------------
// A device: its own vault folder and app state
// ---------------------------------------------------------------------------

struct Device {
    mgr: Mutex<VaultManager>,
    id: String,
    dir: PathBuf,
}

impl Device {
    fn empty_manager() -> VaultManager {
        VaultManager {
            registry: RegistryFile::default(),
            unlocked: HashMap::new(),
            own_copies_dir: None,
        }
    }

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("anote_sync_test_{}", Uuid::new_v4()))
    }

    /// New vault, already linked to the cloud folder.
    fn new(password: Option<&str>) -> Self {
        let dir = Self::temp_dir();
        let mut mgr = Self::empty_manager();
        let created = mgr
            .create_vault(
                "Teste".into(),
                Some(dir.to_string_lossy().into()),
                password.is_some(),
                password.map(str::to_string),
            )
            .unwrap();
        let device = Self {
            mgr: Mutex::new(mgr),
            id: created.summary.id,
            dir,
        };
        device.link();
        device
    }

    /// Another device holding a copy of `other`'s vault as it is on disk right now.
    fn copy_of(other: &Device, password: Option<&str>) -> Self {
        let dir = Self::temp_dir();
        fs::create_dir_all(&dir).unwrap();
        fs::copy(other.dir.join(VAULT_FILENAME), dir.join(VAULT_FILENAME)).unwrap();
        let mut mgr = Self::empty_manager();
        let summary = mgr
            .register_existing_vault("Outro".into(), dir.to_string_lossy().into())
            .unwrap();
        if password.is_some() {
            mgr.unlock_vault(&summary.id, password.map(str::to_string))
                .unwrap();
        }
        let device = Self {
            mgr: Mutex::new(mgr),
            id: summary.id,
            dir,
        };
        device.link();
        device
    }

    fn link(&self) {
        let cfg = CloudSyncConfig {
            provider: CloudProvider::GoogleDrive,
            remote_folder_id: ROOT.into(),
            remote_folder_name: ROOT.into(),
            auto_sync: true,
            sync_interval_seconds: 300,
            sync_on_save: true,
            last_synced_at: None,
            last_sync_status: None,
            last_sync_failed: false,
            has_unsent_changes: false,
            remote_vault_file_id: None,
        };
        self.mgr
            .lock()
            .unwrap()
            .set_cloud_sync(&self.id, Some(cfg))
            .unwrap();
    }

    fn merge(&self, cloud: &FakeCloud) -> Result<MergePhase, String> {
        run(merge_phase(&self.mgr, &self.id, ROOT, cloud, "teste", SyncLink::Cloud))
    }

    fn transfer(&self, cloud: &FakeCloud, merged: &MergePhase) -> Result<TransferOutcome, String> {
        run(transfer_phase(&self.mgr, &self.id, ROOT, cloud, merged, SyncLink::Cloud))
    }

    fn sync(&self, cloud: &FakeCloud) -> Result<TransferOutcome, String> {
        let merged = self.merge(cloud)?;
        self.transfer(cloud, &merged)
    }

    fn notes(&self) -> Vec<Note> {
        self.mgr.lock().unwrap().get_notes(&self.id).unwrap()
    }

    /// Adds an attachment to the first note; returns its blob file name.
    fn attach(&self, content: &[u8]) -> String {
        let mut mgr = self.mgr.lock().unwrap();
        let meta = mgr
            .save_blob(&self.id, "a.txt".into(), "text/plain".into(), B64.encode(content))
            .unwrap();
        let name = format!("{}.sblob", meta.hash);
        let mut note = mgr.get_notes(&self.id).unwrap()[0].clone();
        note.attachments.push(meta);
        mgr.save_note(&self.id, note).unwrap();
        name
    }

    fn local_blob(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(BLOBS_DIRNAME).join(name)).ok()
    }

    fn encrypt(&self) {
        self.mgr
            .lock()
            .unwrap()
            .enable_encryption(&self.id, PASSWORD.into())
            .unwrap();
    }

    fn accepts_open_cloud_copy(&self) -> bool {
        self.mgr.lock().unwrap().registry.vaults[0].accept_open_remote
    }

    fn blob_is_valid(&self, name: &str) -> bool {
        let policy = self.mgr.lock().unwrap().blob_sync_policy(&self.id).unwrap();
        self.local_blob(name)
            .is_some_and(|bytes| policy.is_valid(name.trim_end_matches(".sblob"), &bytes))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// An unencrypted copy of the cloud vault holding one extra note, as someone able to write to
/// the cloud (but without any key) could forge.
fn forged_open_copy(cloud: &FakeCloud, template: &Note) -> Vec<u8> {
    let env = cloud.vault();
    let evil = Note {
        id: "evil".into(),
        title: "injetada".into(),
        attachments: vec![],
        ..template.clone()
    };
    let forged = VaultFileEnvelope {
        encrypted: false,
        nonce_b64: None,
        ciphertext_b64: None,
        plaintext_payload: Some(VaultPayload {
            version: env.version,
            vault_id: env.vault_id.clone(),
            updated_at: template.updated_at.clone(),
            notes: vec![evil],
            ..Default::default()
        }),
        ..env
    };
    serde_json::to_vec(&forged).unwrap()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn two_devices_exchange_notes_and_attachments_and_then_stay_quiet() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let b = Device::copy_of(&a, Some(PASSWORD));
    let blob = a.attach(b"anexo de A");

    let first = a.sync(&cloud).unwrap();
    assert_eq!(first.blobs_uploaded, 1);
    assert!(cloud.vault().encrypted);

    let got = b.sync(&cloud).unwrap();
    assert_eq!(got.blobs_downloaded, 1);
    assert_eq!(b.notes()[0].attachments.len(), 1);
    assert!(b.blob_is_valid(&blob));
    assert!(!cloud.contains_bytes(b"anexo de A"), "attachment content is never in clear");

    // Nothing new on either side: further syncs must not touch the cloud
    a.sync(&cloud).unwrap();
    let settled = cloud.log();
    for _ in 0..2 {
        a.sync(&cloud).unwrap();
        b.sync(&cloud).unwrap();
    }
    assert_eq!(cloud.log(), settled, "no upload ping-pong");
}

#[test]
fn enabling_encryption_replaces_every_unencrypted_file_in_the_cloud() {
    let cloud = FakeCloud::default();
    let a = Device::new(None);
    let blob = a.attach(b"anexo secreto");
    a.sync(&cloud).unwrap();
    assert!(!cloud.vault().encrypted);
    assert!(cloud.contains_bytes(b"anexo secreto"));
    let before = cloud.log().len();

    a.encrypt();
    assert!(a.accepts_open_cloud_copy());
    a.sync(&cloud).unwrap();

    assert!(cloud.vault().encrypted);
    assert!(!a.accepts_open_cloud_copy(), "window closed");
    let copies = cloud.copies(&blob);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].starts_with(BLOB_MAGIC));
    assert!(!cloud.contains_bytes(b"anexo secreto"), "nothing left in clear");

    // Deleted and created again, never updated in place: an update would keep the unencrypted
    // content in the provider's version history
    let changes = cloud.log()[before..].to_vec();
    for name in [VAULT_FILENAME.to_string(), blob] {
        let deleted = changes.iter().position(|c| c == &format!("delete {}", name));
        let created = changes.iter().position(|c| c == &format!("create {}", name));
        assert!(deleted.is_some() && deleted < created, "{name}: {changes:?}");
        assert!(!changes.contains(&format!("update {}", name)), "{name}: {changes:?}");
    }
}

#[test]
fn window_for_open_cloud_copies_closes_even_if_the_attachment_step_fails() {
    let cloud = FakeCloud::default();
    let a = Device::new(None);
    a.attach(b"anexo secreto");
    a.sync(&cloud).unwrap();
    let note = a.notes()[0].clone();

    a.encrypt();
    cloud.fail_attachment_listing(true);
    assert!(a.sync(&cloud).is_err());
    assert!(cloud.vault().encrypted, "the vault itself was already sent");
    assert!(!a.accepts_open_cloud_copy(), "so the window must be closed");

    // Someone swaps the cloud vault for an unencrypted one: refused from now on
    cloud.overwrite_vault(&forged_open_copy(&cloud, &note));
    cloud.fail_attachment_listing(false);
    assert!(a.sync(&cloud).is_err());
    assert!(a.notes().iter().all(|n| n.id != "evil"));
    assert!(!cloud.vault().encrypted, "and the forged file is not overwritten silently");
}

#[test]
fn attachment_that_is_not_properly_encrypted_is_never_uploaded() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let good = a.attach(b"anexo bom");
    // Leftover whose content does not match its name: cannot be repaired, must stay local
    let bad = format!("{}.sblob", "a".repeat(64));
    fs::write(a.dir.join(BLOBS_DIRNAME).join(&bad), b"conteudo em claro").unwrap();

    let outcome = a.sync(&cloud).unwrap();
    assert_eq!(outcome.blobs_uploaded, 1);
    assert_eq!(cloud.copies(&good).len(), 1);
    assert!(cloud.copies(&bad).is_empty());
    assert!(!cloud.contains_bytes(b"conteudo em claro"));
}

/// The same bytes with one of them changed: still the size the other devices compare.
fn damaged(bytes: &[u8]) -> Vec<u8> {
    let mut bad = bytes.to_vec();
    let last = bad.len() - 1;
    bad[last] ^= 0xff;
    bad
}

#[test]
fn damaged_cloud_attachment_of_the_same_size_is_removed_and_sent_again() {
    for password in [Some(PASSWORD), None] {
        let cloud = FakeCloud::default();
        let a = Device::new(password);
        let blob = a.attach(b"anexo de A");
        a.sync(&cloud).unwrap();
        let bad = damaged(&cloud.copies(&blob)[0]);
        cloud.overwrite(&blob, &bad);

        // The device that has the attachment compares name and size: nothing looks wrong
        let before = cloud.log();
        a.sync(&cloud).unwrap();
        assert_eq!(cloud.log(), before);

        // A device that needs it checks the content, and takes the damaged copy out of the way
        let b = Device::copy_of(&a, password);
        assert_eq!(b.sync(&cloud).unwrap().blobs_downloaded, 0);
        assert!(b.local_blob(&blob).is_none(), "the damaged copy is not stored");
        assert!(cloud.copies(&blob).is_empty(), "nor left in the cloud to be fetched forever");

        // So the device that has the good one sends it again
        assert_eq!(a.sync(&cloud).unwrap().blobs_uploaded, 1);
        assert_eq!(b.sync(&cloud).unwrap().blobs_downloaded, 1);
        assert!(b.blob_is_valid(&blob));

        let settled = cloud.log();
        a.sync(&cloud).unwrap();
        b.sync(&cloud).unwrap();
        assert_eq!(cloud.log(), settled, "and then everything stays quiet");
    }
}

#[test]
fn a_device_that_cannot_check_an_attachment_yet_removes_nothing_from_the_cloud() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let blob = a.attach(b"anexo de A");
    a.sync(&cloud).unwrap();
    // Without the header of an encrypted attachment: refused even without the key
    cloud.overwrite(&blob, b"isto nao e um anexo cifrado");
    let before = cloud.log();

    // Bringing the vault from the cloud happens before it is unlocked here
    let target = Device::temp_dir();
    let imported = run(cloud::download_cloud_vault_to_dir(&cloud, ROOT, &target, |_| None)).unwrap();
    assert_eq!(imported.blobs_downloaded, 0);
    assert_eq!(cloud.log(), before, "only a device holding the key may decide it is damaged");
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn unencrypted_leftover_with_the_right_content_is_encrypted_before_upload() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let name = format!("{}.sblob", sha256_hex(b"sobra de criptografia interrompida"));
    fs::create_dir_all(a.dir.join(BLOBS_DIRNAME)).unwrap();
    fs::write(a.dir.join(BLOBS_DIRNAME).join(&name), b"sobra de criptografia interrompida").unwrap();

    a.sync(&cloud).unwrap();
    assert!(a.blob_is_valid(&name), "repaired on disk");
    assert!(cloud.copies(&name)[0].starts_with(BLOB_MAGIC));
    assert!(!cloud.contains_bytes(b"sobra de criptografia interrompida"));
}

#[test]
fn unencrypted_vault_file_is_never_sent_for_an_encrypted_vault() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let merged = a.merge(&cloud).unwrap();
    assert!(merged.should_upload);

    // The local file is swapped for an unencrypted one right before the upload
    let open = br#"{"magic":"ANOTE_VAULT_V2","version":2,"vaultId":"v","encrypted":false,"keySlots":[]}"#;
    fs::write(a.dir.join(VAULT_FILENAME), open).unwrap();
    assert!(a.transfer(&cloud, &merged).is_err());
    assert!(cloud.copies(VAULT_FILENAME).is_empty());
}

#[test]
fn encryption_enabled_between_the_two_phases_never_leaves_attachments_in_clear() {
    let cloud = FakeCloud::default();
    let a = Device::new(None);
    let blob = a.attach(b"anexo secreto");
    a.sync(&cloud).unwrap();

    let merged = a.merge(&cloud).unwrap();
    a.encrypt(); // the app refuses this while a sync runs; the sync must be safe on its own too
    assert!(a.transfer(&cloud, &merged).is_err());
    assert!(a.blob_is_valid(&blob), "local attachment still encrypted");

    // The next sync finishes the job
    a.sync(&cloud).unwrap();
    assert!(a.blob_is_valid(&blob));
    assert!(cloud.vault().encrypted);
    assert!(!cloud.contains_bytes(b"anexo secreto"));
}

#[test]
fn vault_locked_between_the_two_phases_stops_before_the_attachments() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let blob = a.attach(b"anexo");
    let merged = a.merge(&cloud).unwrap();

    a.mgr.lock().unwrap().lock_vault(&a.id);
    assert!(a.transfer(&cloud, &merged).is_err());
    assert!(cloud.copies(&blob).is_empty());

    assert!(a.merge(&cloud).is_err(), "a locked vault does not sync");
}

#[test]
fn empty_cloud_file_left_by_a_broken_upload_is_repaired() {
    let cloud = FakeCloud::default();
    cloud.put(ROOT, VAULT_FILENAME, b"");
    let a = Device::new(Some(PASSWORD));

    a.sync(&cloud).unwrap();
    assert!(cloud.vault().encrypted);
    assert_eq!(cloud.log(), vec![format!("update {}", VAULT_FILENAME)]);
}

#[test]
fn attachments_of_permanently_deleted_notes_leave_the_cloud_and_do_not_come_back() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let b = Device::copy_of(&a, Some(PASSWORD));
    let blob = a.attach(b"anexo de nota excluida");
    a.sync(&cloud).unwrap();
    b.sync(&cloud).unwrap();
    assert!(b.local_blob(&blob).is_some());

    let note_id = a.notes()[0].id.clone();
    a.mgr
        .lock()
        .unwrap()
        .delete_note_permanently(&a.id, &note_id)
        .unwrap();
    a.sync(&cloud).unwrap();
    assert!(cloud.copies(&blob).is_empty());

    // B still had the attachment: it must drop it, not upload it again
    b.sync(&cloud).unwrap();
    assert!(b.local_blob(&blob).is_none());
    assert!(b.notes().iter().all(|n| n.id != note_id));
    assert!(cloud.copies(&blob).is_empty());
}

// ---------------------------------------------------------------------------
// Linking a vault to a folder, and importing one
// ---------------------------------------------------------------------------

/// What the window sends when the user picks a folder: checked against the provider first.
fn check_link(device: &Device, cloud: &FakeCloud, folder_id: &str) -> Result<String, String> {
    let id = device.mgr.lock().unwrap().envelope_vault_id(&device.id).unwrap();
    run(cloud::check_link_target(cloud, folder_id, &id))
}

#[test]
fn folder_of_another_provider_is_refused_before_the_link_is_saved() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    let err = check_link(&a, &cloud, "0123456789ABCDEF!s0123456789abcdef").unwrap_err();
    assert!(err.contains("Google Drive"), "{err}");
    assert_eq!(check_link(&a, &cloud, ROOT).unwrap(), "Pasta do cofre");
}

#[test]
fn folder_holding_another_vault_is_refused_but_the_vaults_own_folder_is_not() {
    for password in [None, Some(PASSWORD)] {
        let cloud = FakeCloud::default();
        let a = Device::new(password);
        a.sync(&cloud).unwrap();
        let same_vault = Device::copy_of(&a, password);
        let other_vault = Device::new(password);

        assert!(check_link(&same_vault, &cloud, ROOT).is_ok());
        assert_eq!(
            check_link(&other_vault, &cloud, ROOT).unwrap_err(),
            crate::cloud_errors::other_vault()
        );

        // Locked vaults are told apart too, from the file on disk
        same_vault.mgr.lock().unwrap().lock_vault(&same_vault.id);
        assert!(check_link(&same_vault, &cloud, ROOT).is_ok());
    }
}

#[test]
fn the_vault_in_a_cloud_folder_is_known_by_its_id_even_locked_and_never_fails_the_list() {
    for password in [None, Some(PASSWORD)] {
        let cloud = FakeCloud::default();
        let a = Device::new(password);
        a.sync(&cloud).unwrap();
        a.mgr.lock().unwrap().lock_vault(&a.id);
        let id = a.mgr.lock().unwrap().envelope_vault_id(&a.id).unwrap();
        assert_eq!(run(cloud::remote_vault_id(&cloud, ROOT)), Some(id));

        // A folder without a vault, or with a file that is not one, gives no id instead of an error
        assert_eq!(run(cloud::remote_vault_id(&cloud, "folder-without-vault")), None);
        cloud.put("folder-with-junk", crate::vault::VAULT_FILENAME, b"not a vault");
        assert_eq!(run(cloud::remote_vault_id(&cloud, "folder-with-junk")), None);
    }
}

fn folder(id: &str, name: &str, vault_id: Option<&str>) -> crate::models::CloudFolderInfo {
    crate::models::CloudFolderInfo {
        provider: crate::models::CloudProvider::GoogleDrive,
        id: id.into(),
        name: name.into(),
        has_vault_file: vault_id.is_some(),
        vault_id: vault_id.map(Into::into),
    }
}

fn linked(vault_id: &str, folder_id: &str, envelope_id: Option<&str>) -> cloud::LinkedVault {
    cloud::LinkedVault {
        vault_id: vault_id.into(),
        vault_name: format!("Cofre {vault_id}"),
        folder_id: folder_id.into(),
        envelope_id: envelope_id.map(Into::into),
    }
}

#[test]
fn only_vaults_whose_folder_the_account_lost_are_offered_to_reattach() {
    // A new Client ID or another account: the old folder is not there, and a folder in the trash
    // is not there either
    let cloud = FakeCloud::default();
    let reachable = linked("v1", ROOT, Some("e1"));
    let lost = linked("v2", "folder-of-the-old-client-id", Some("e2"));
    let missing = run(cloud::unreachable_links(&cloud, vec![reachable, lost.clone()])).unwrap();
    assert_eq!(missing.iter().map(|v| v.vault_id.as_str()).collect::<Vec<_>>(), ["v2"]);

    cloud.state.lock().unwrap().root_is_gone = true;
    let missing = run(cloud::unreachable_links(&cloud, vec![linked("v1", ROOT, None)])).unwrap();
    assert_eq!(missing.len(), 1);
}

#[test]
fn a_lost_vault_is_offered_the_folder_holding_the_same_vault_and_nothing_else() {
    let folders = [
        folder("other", "Trabalho", Some("e9")),
        folder("empty", "Vazia", None),
        folder("new", "A-Note", Some("e1")),
    ];
    let plan = cloud::reattach_plan(
        vec![
            linked("v1", "old", Some("e1")),
            linked("v2", "old2", Some("e2")),
            // A vault whose file could not be read is never matched, even to a folder without id
            linked("v3", "old3", None),
        ],
        &folders,
    );
    assert_eq!(plan[0].folder.as_ref().map(|f| f.id.as_str()), Some("new"));
    assert_eq!(plan[0].vault_name, "Cofre v1");
    assert!(plan[1].folder.is_none());
    assert!(plan[2].folder.is_none());
}

#[test]
fn a_new_folder_for_a_vault_never_takes_the_name_of_one_already_there() {
    let folders = [folder("a", "Ricardo_Notas", Some("e1")), folder("b", "ricardo_notas (2)", None)];
    assert_eq!(cloud::free_folder_name("Pessoal", &folders), "Pessoal");
    assert_eq!(cloud::free_folder_name("Ricardo_Notas", &folders), "Ricardo_Notas (3)");
    assert_eq!(cloud::free_folder_name("  ", &[]), "A Note");
}

#[test]
fn unencrypted_vaults_linked_to_the_same_folder_never_mix_their_notes() {
    let cloud = FakeCloud::default();
    let a = Device::new(None);
    let b = Device::new(None);
    a.sync(&cloud).unwrap();
    let (before, log) = (b.notes().len(), cloud.log());

    assert!(b.sync(&cloud).is_err());
    assert_eq!(b.notes().len(), before);
    assert_eq!(cloud.log(), log, "nothing was sent");
}

#[test]
fn vault_is_not_sent_to_a_folder_that_is_gone() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    cloud.state.lock().unwrap().root_is_gone = true;
    assert_eq!(
        a.sync(&cloud).err().unwrap(),
        crate::cloud_errors::folder_not_found(&CloudProvider::GoogleDrive)
    );
    assert!(cloud.log().is_empty());
}

#[test]
fn importing_a_vault_that_is_already_here_writes_nothing() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    a.sync(&cloud).unwrap();
    let known = vec![(a.id.clone(), "Meu cofre".to_string())];

    let target = Device::temp_dir();
    let import = |known: &[(String, String)]| {
        run(cloud::download_cloud_vault_to_dir(&cloud, ROOT, &target, |id| {
            cloud::already_on_this_device(id, known)
        }))
    };
    let err = import(&known).err().unwrap();
    assert!(err.contains("Meu cofre"), "{err}");
    assert!(!target.exists());

    let imported = import(&[]).unwrap();
    assert_eq!(imported.vault_id, a.id);
    assert!(target.join(VAULT_FILENAME).exists());
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn pinning_on_one_device_and_editing_on_the_other_leaves_no_conflict_copy() {
    let cloud = FakeCloud::default();
    let a = Device::new(Some(PASSWORD));
    a.sync(&cloud).unwrap();
    let b = Device::copy_of(&a, Some(PASSWORD));
    b.sync(&cloud).unwrap();
    let original = a.notes()[0].clone();

    // A pins it from the card (the whole note goes through save_note), B edits its text,
    // neither has seen the other's change
    {
        let mut mgr = a.mgr.lock().unwrap();
        let note = Note {
            pinned: !original.pinned,
            ..original.clone()
        };
        mgr.save_note(&a.id, note).unwrap();
    }
    {
        let mut mgr = b.mgr.lock().unwrap();
        let note = mgr
            .get_notes(&b.id)
            .unwrap()
            .into_iter()
            .find(|n| n.id == original.id)
            .unwrap();
        let note = Note {
            content_html: "<p>texto de B</p>".into(),
            plain_text: "texto de B".into(),
            ..note
        };
        mgr.save_note(&b.id, note).unwrap();
    }
    a.sync(&cloud).unwrap();
    b.sync(&cloud).unwrap();
    a.sync(&cloud).unwrap();

    for (name, device) in [("A", &a), ("B", &b)] {
        let notes = device.notes();
        assert_eq!(
            notes.len(),
            1,
            "{name}: no conflict copy, got {:?}",
            notes.iter().map(|n| &n.title).collect::<Vec<_>>()
        );
        assert_eq!(notes[0].pinned, !original.pinned, "{name}: A's pin is kept");
        assert_eq!(
            notes[0].content_html, "<p>texto de B</p>",
            "{name}: B's text is kept"
        );
    }
}
