//! Whole syncs between a device and a computer over a real HTTPS connection on this machine:
//! pairing, what the computer accepts with its vault unlocked and locked, and what it refuses.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use uuid::Uuid;

use super::client::{self, LanError, LanFiles};
use super::server::{self, Host, Pairing, Running};
use super::{fingerprint, is_local_address, Identity, PairingCode, SOURCE_LABEL};
use crate::cloud::RemoteFiles;
use crate::crypto::sha256_hex;
use crate::models::{LanPeer, Note, RegistryFile, SyncMergeReport, VaultFileEnvelope};
use crate::sync::{merge_phase, transfer_phase, TransferOutcome};
use crate::vault::{SyncLink, VaultManager, BLOBS_DIRNAME, VAULT_FILENAME};

const PASSWORD: &str = "senha-de-teste";

fn run<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("anote_lan_test_{}", Uuid::new_v4()))
}

fn empty_manager() -> VaultManager {
    VaultManager {
        registry: RegistryFile::default(),
        unlocked: HashMap::new(),
        own_copies_dir: None,
    }
}

// ---------------------------------------------------------------------------
// The computer: a vault manager behind the real server
// ---------------------------------------------------------------------------

struct Computer {
    mgr: Mutex<VaultManager>,
    id: String,
    dir: PathBuf,
    /// What the server told the app, in order.
    events: Mutex<Vec<String>>,
}

impl Computer {
    fn new(password: Option<&str>) -> Arc<Self> {
        let dir = temp_dir();
        let mut mgr = empty_manager();
        let created = mgr
            .create_vault(
                "Do computador".into(),
                Some(dir.to_string_lossy().into()),
                password.is_some(),
                password.map(str::to_string),
            )
            .unwrap();
        Arc::new(Self {
            mgr: Mutex::new(mgr),
            id: created.summary.id,
            dir,
            events: Mutex::new(Vec::new()),
        })
    }

    fn notes(&self) -> Vec<Note> {
        self.mgr.lock().unwrap().get_notes(&self.id).unwrap()
    }

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = self.notes().into_iter().map(|n| n.title).collect();
        titles.sort();
        titles
    }

    fn lock(&self) {
        self.mgr.lock().unwrap().lock_vault(&self.id);
    }

    fn unlock(&self) {
        self.mgr
            .lock()
            .unwrap()
            .unlock_vault(&self.id, Some(PASSWORD.into()))
            .unwrap();
    }

    fn vault_bytes(&self) -> Vec<u8> {
        fs::read(self.dir.join(VAULT_FILENAME)).unwrap()
    }

    fn blob(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(BLOBS_DIRNAME).join(name)).ok()
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl Host for Computer {
    fn manager(&self) -> &Mutex<VaultManager> {
        &self.mgr
    }

    fn computer_name(&self) -> String {
        "PC de teste".into()
    }

    fn merged(&self, _vault_id: &str, report: &SyncMergeReport) {
        assert_eq!(report.source, SOURCE_LABEL);
        self.events.lock().unwrap().push(format!(
            "merged +{} ~{}",
            report.notes_added, report.notes_updated
        ));
    }

    fn vault_file_replaced(&self, vault_id: &str) {
        self.events.lock().unwrap().push("replaced".into());
        // What the app does: the same merge the folder watcher runs
        let _ = self.mgr.lock().unwrap().sync_external_disk_change(vault_id);
    }

    fn blob_received(&self, _vault_id: &str) {
        self.events.lock().unwrap().push("blob".into());
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The computer's server, running, with what a test needs to reach it.
struct Served {
    pairing: Arc<Pairing>,
    identity: Identity,
    running: Running,
}

impl Served {
    async fn start(computer: &Arc<Computer>) -> Self {
        let pairing = Arc::new(Pairing::default());
        let identity = server::new_identity().unwrap();
        let running = server::start(computer.clone(), pairing.clone(), &identity, 0)
            .await
            .unwrap();
        Self {
            pairing,
            identity,
            running,
        }
    }

    fn code(&self) -> PairingCode {
        PairingCode::new(
            "PC de teste".into(),
            vec!["127.0.0.1".into()],
            None,
            self.running.port,
            fingerprint(&self.identity.cert_der),
            self.pairing.offer(),
        )
    }

    async fn pair(&self, phone: &Phone) -> (LanPeer, String) {
        client::pair(&self.code(), &phone.device_id, "Celular de teste")
            .await
            .unwrap()
    }
}

// ---------------------------------------------------------------------------
// The device
// ---------------------------------------------------------------------------

struct Phone {
    mgr: Mutex<VaultManager>,
    id: String,
    dir: PathBuf,
    device_id: String,
}

impl Phone {
    /// A device holding a copy of the computer's vault as it is on disk right now.
    fn copy_of(computer: &Computer, password: Option<&str>) -> Self {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        fs::copy(computer.dir.join(VAULT_FILENAME), dir.join(VAULT_FILENAME)).unwrap();
        let mut mgr = empty_manager();
        let summary = mgr
            .register_existing_vault("No celular".into(), dir.to_string_lossy().into())
            .unwrap();
        if password.is_some() {
            mgr.unlock_vault(&summary.id, password.map(str::to_string))
                .unwrap();
        }
        Self {
            mgr: Mutex::new(mgr),
            id: summary.id,
            dir,
            device_id: Uuid::new_v4().simple().to_string(),
        }
    }

    fn remote_id(&self) -> String {
        self.mgr.lock().unwrap().envelope_vault_id(&self.id).unwrap()
    }

    async fn files(&self, peer: &LanPeer, token: &str) -> LanFiles {
        client::reach(peer, token)
            .await
            .unwrap()
            .files(&self.remote_id())
    }

    async fn sync(&self, peer: &LanPeer, token: &str) -> Result<TransferOutcome, String> {
        let files = self.files(peer, token).await;
        self.sync_through(&files).await
    }

    async fn sync_through(&self, files: &LanFiles) -> Result<TransferOutcome, String> {
        let remote = self.remote_id();
        let merged =
            merge_phase(&self.mgr, &self.id, &remote, files, SOURCE_LABEL, SyncLink::Lan).await?;
        transfer_phase(&self.mgr, &self.id, &remote, files, &merged, SyncLink::Lan).await
    }

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = self
            .mgr
            .lock()
            .unwrap()
            .get_notes(&self.id)
            .unwrap()
            .into_iter()
            .map(|n| n.title)
            .collect();
        titles.sort();
        titles
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_note(mgr: &Mutex<VaultManager>, vault_id: &str, title: &str) -> Note {
    let mut mgr = mgr.lock().unwrap();
    let mut note = mgr.create_quick_note(vault_id).unwrap();
    note.title = title.into();
    mgr.save_note(vault_id, note).unwrap()
}

/// Adds an attachment to `note`; returns its blob file name.
fn attach(mgr: &Mutex<VaultManager>, vault_id: &str, note: &Note, content: &[u8]) -> String {
    let mut mgr = mgr.lock().unwrap();
    let meta = mgr
        .save_blob(vault_id, "a.txt".into(), "text/plain".into(), B64.encode(content))
        .unwrap();
    let name = format!("{}.sblob", meta.hash);
    let mut note = mgr.get_note(vault_id, &note.id).unwrap();
    note.attachments.push(meta);
    mgr.save_note(vault_id, note).unwrap();
    name
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn pairing_code_survives_the_trip_and_garbage_is_refused() {
    let code = PairingCode::new(
        "PC".into(),
        vec!["192.168.0.10".into(), "10.0.0.2".into()],
        Some("pc.local".into()),
        50123,
        "impressao".into(),
        "token".into(),
    );
    let link = code.to_link();
    assert!(link.starts_with("anote://pair?d="));
    assert_eq!(PairingCode::parse(&link).unwrap(), code);
    // Copied with line breaks, or without the link's beginning
    let broken = format!(" {}\n{} ", &link[..40], &link[40..]);
    assert_eq!(PairingCode::parse(&broken).unwrap(), code);
    assert_eq!(PairingCode::parse(link.trim_start_matches("anote://pair?d=")).unwrap(), code);

    assert!(PairingCode::parse("").is_err());
    assert!(PairingCode::parse("https://example.com/").is_err());
    assert!(PairingCode::parse("anote://pair?d=e30").is_err(), "an empty object is no code");
}

#[test]
fn pairing_code_tells_where_it_points_and_what_is_outside_the_local_network() {
    let code = |addresses: &[&str], host: Option<&str>| {
        PairingCode::new(
            "PC".into(),
            addresses.iter().map(|a| a.to_string()).collect(),
            host.map(str::to_string),
            50123,
            "impressao".into(),
            "token".into(),
        )
    };

    // What the computer writes: its addresses on the network and `name.local`
    let own = code(&["192.168.0.10", "10.0.0.2"], Some("pc.local")).preview();
    assert_eq!(own.name, "PC");
    assert_eq!(own.addresses, ["192.168.0.10", "10.0.0.2", "pc.local"]);
    assert!(own.outside_local_network.is_empty());

    // A code made by someone else, whatever name it carries
    let forged = code(&["203.0.113.7", "192.168.0.10", "lixo"], Some("pc.example.com")).preview();
    assert_eq!(forged.addresses, ["203.0.113.7", "192.168.0.10", "pc.example.com"]);
    assert_eq!(forged.outside_local_network, ["203.0.113.7", "pc.example.com"]);

    let local = |text: &str| is_local_address(&text.parse().unwrap());
    for inside in [
        "10.1.2.3", "172.16.0.1", "172.31.255.254", "192.168.1.1", "169.254.10.10", "127.0.0.1",
        "100.64.0.1", "100.127.255.254", "fd12:3456::1", "fe80::1", "::1", "::ffff:192.168.0.1",
    ] {
        assert!(local(inside), "{inside}");
    }
    for outside in [
        "8.8.8.8", "172.32.0.1", "192.169.0.1", "100.63.255.255", "100.128.0.1", "2001:db8::1",
        "::ffff:8.8.8.8",
    ] {
        assert!(!local(outside), "{outside}");
    }
    // A bare name is looked up on the network the device is on; a name with a domain is not
    assert!(code(&["10.0.0.2"], Some("DESKTOP-ABC")).preview().outside_local_network.is_empty());
    assert!(code(&["10.0.0.2"], Some("PC.Local.")).preview().outside_local_network.is_empty());
    assert_eq!(code(&["10.0.0.2"], Some("local.example.com")).preview().outside_local_network.len(), 1);
}

#[test]
fn a_real_pairing_code_fits_a_qr_code_a_phone_can_read_from_a_screen() {
    let code = PairingCode::new(
        "DESKTOP-ABCDEFGHIJ".into(),
        vec!["192.168.100.200".into(), "10.100.100.200".into()],
        Some("desktop-abcdefghij.local".into()),
        65535,
        fingerprint(&server::new_identity().unwrap().cert_der),
        super::new_token(),
    );
    let rows = super::qr_rows(&code.to_link()).unwrap();
    assert!(rows.iter().all(|row| row.len() == rows.len()), "square");
    assert!(rows.len() <= 81, "{} modules a side is too fine for a camera", rows.len());
    // The finder pattern: a full dark row at the top left, then the light separator
    assert!(rows[0].starts_with("11111110"));
    assert!(rows[1].starts_with("10000010"));
}

#[test]
fn device_and_computer_exchange_notes_and_attachments_and_then_stay_quiet() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;
        assert_eq!(peer.name, "PC de teste");

        let from_phone = write_note(&phone.mgr, &phone.id, "do celular");
        let blob = attach(&phone.mgr, &phone.id, &from_phone, b"anexo do celular");
        write_note(&computer.mgr, &computer.id, "do computador");

        let first = phone.sync(&peer, &token).await.unwrap();
        assert_eq!(first.blobs_uploaded, 1);
        assert!(computer.titles().contains(&"do celular".to_string()));
        assert!(phone.titles().contains(&"do computador".to_string()));
        assert_eq!(computer.titles(), phone.titles());
        let policy = computer.mgr.lock().unwrap().blob_sync_policy(&computer.id).unwrap();
        let received = computer.blob(&blob).expect("attachment reached the computer");
        assert!(policy.is_valid(blob.trim_end_matches(".sblob"), &received));
        assert_eq!(computer.events(), vec!["merged +1 ~0", "blob"]);

        // Attachment made on the computer comes down to the device
        let pc_note = computer.notes().into_iter().find(|n| n.title == "do computador").unwrap();
        let pc_blob = attach(&computer.mgr, &computer.id, &pc_note, b"anexo do computador");
        let second = phone.sync(&peer, &token).await.unwrap();
        assert_eq!((second.blobs_uploaded, second.blobs_downloaded), (0, 1));
        assert!(phone.dir.join(BLOBS_DIRNAME).join(&pc_blob).exists());

        // Nothing new on either side: nothing is sent
        let before = computer.vault_bytes();
        let third = phone.sync(&peer, &token).await.unwrap();
        assert_eq!((third.blobs_uploaded, third.blobs_downloaded), (0, 0));
        assert_eq!(computer.vault_bytes(), before);
    });
}

#[test]
fn a_pairing_code_works_once_and_strangers_are_refused() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;

        let code = served.code();
        let (peer, token) = client::pair(&code, &phone.device_id, "Celular").await.unwrap();
        let again = client::pair(&code, "outro-aparelho", "Intruso").await;
        assert!(matches!(again, Err(LanError::Failed(_))), "the code was used up");
        assert_eq!(computer.mgr.lock().unwrap().registry.lan.devices.len(), 1);

        // A token the computer never issued
        let stranger = client::reach(&peer, "token-inventado").await.unwrap();
        assert!(stranger.list_vaults().await.is_err());
        let files = stranger.files(&phone.remote_id());
        assert!(files.download("vault").await.is_err());
        // ...and nothing sizeable is even read from whoever has no valid token
        let blob_name = format!("{}.sblob", sha256_hex(b"de um estranho"));
        let big = files.upload("blobs", None, &blob_name, vec![7u8; 64 * 1024]).await;
        assert!(big.is_err());
        let small = files.upload("blobs", None, &blob_name, vec![7u8; 16]).await;
        assert!(small.err().unwrap().contains("HTTP 401"));
        assert!(computer.blob(&blob_name).is_none());

        // The computer stops accepting the device: its token is worth nothing from then on
        assert!(phone.sync(&peer, &token).await.is_ok());
        computer.mgr.lock().unwrap().registry.lan.devices.clear();
        let refused = phone.sync(&peer, &token).await.err().unwrap();
        assert!(refused.contains("HTTP 401"), "{refused}");
    });
}

#[test]
fn only_the_paired_certificate_is_accepted() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;

        // Someone else answering at the computer's address, with a certificate of their own
        let impostor = Computer::new(Some(PASSWORD));
        let fake = Served::start(&impostor).await;
        let moved = LanPeer {
            port: fake.running.port,
            ..peer.clone()
        };
        assert!(matches!(
            client::reach(&moved, &token).await,
            Err(LanError::Unreachable)
        ));

        // A code whose fingerprint is not that of whoever answers pairs nothing
        let mut forged = fake.code();
        forged.f = fingerprint(&served.identity.cert_der);
        let result = client::pair(&forged, &phone.device_id, "Celular").await;
        assert!(matches!(result, Err(LanError::Failed(_))));
        assert!(impostor.mgr.lock().unwrap().registry.lan.devices.is_empty());
    });
}

#[test]
fn a_locked_computer_takes_the_merged_vault_only_if_its_own_did_not_change() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;

        write_note(&computer.mgr, &computer.id, "antes de trancar");
        computer.lock();
        write_note(&phone.mgr, &phone.id, "com o computador trancado");
        phone.sync(&peer, &token).await.unwrap();
        assert!(computer.events().is_empty(), "nothing is merged in a locked vault");
        computer.unlock();
        assert_eq!(computer.titles(), phone.titles());
        assert!(computer.titles().contains(&"antes de trancar".to_string()));

        // The computer's file changes between the device reading it and sending its own
        computer.lock();
        write_note(&phone.mgr, &phone.id, "mais uma");
        let files = phone.files(&peer, &token).await;
        let remote = phone.remote_id();
        let merged = merge_phase(&phone.mgr, &phone.id, &remote, &files, SOURCE_LABEL, SyncLink::Lan)
            .await
            .unwrap();
        computer.unlock();
        write_note(&computer.mgr, &computer.id, "feita no meio");
        computer.lock();
        let kept = computer.vault_bytes();
        let refused =
            transfer_phase(&phone.mgr, &phone.id, &remote, &files, &merged, SyncLink::Lan).await;
        assert!(refused.err().unwrap().contains("HTTP 412"));
        assert_eq!(computer.vault_bytes(), kept, "the computer's vault was not replaced");

        // The next sync reads the new file and both end up with everything
        phone.sync(&peer, &token).await.unwrap();
        computer.unlock();
        assert_eq!(computer.titles(), phone.titles());
        assert!(computer.titles().contains(&"feita no meio".to_string()));
        assert!(computer.titles().contains(&"mais uma".to_string()));
    });
}

#[test]
fn the_computer_refuses_what_is_not_this_vault() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;
        let original = computer.vault_bytes();
        let env: VaultFileEnvelope = serde_json::from_slice(&original).unwrap();

        let open_copy = serde_json::to_vec(&VaultFileEnvelope {
            encrypted: false,
            nonce_b64: None,
            ciphertext_b64: None,
            plaintext_payload: Some(Default::default()),
            key_slots: vec![],
            ..env.clone()
        })
        .unwrap();
        let other_vault = serde_json::to_vec(&VaultFileEnvelope {
            vault_id: "outro-cofre".into(),
            ..env.clone()
        })
        .unwrap();

        for locked in [false, true] {
            if locked {
                computer.lock();
            }
            for forged in [open_copy.clone(), other_vault.clone(), b"nada".to_vec()] {
                let files = phone.files(&peer, &token).await;
                files.download("vault").await.unwrap();
                let sent = files.upload("", None, VAULT_FILENAME, forged).await;
                assert!(sent.unwrap_err().contains("HTTP 422"), "locked: {locked}");
                assert_eq!(computer.vault_bytes(), original, "locked: {locked}");
            }
        }

        // An attachment can fill a gap in a locked vault, never take the place of one
        let blob_name = format!("{}.sblob", sha256_hex(b"conteudo"));
        let files = phone.files(&peer, &token).await;
        assert!(files.upload("blobs", None, &blob_name, b"sem cabecalho".to_vec()).await.is_err());
        let mut looks_right = crate::crypto::BLOB_MAGIC.to_vec();
        looks_right.extend_from_slice(b"primeiro");
        files.upload("blobs", None, &blob_name, looks_right.clone()).await.unwrap();
        let mut second = crate::crypto::BLOB_MAGIC.to_vec();
        second.extend_from_slice(b"segundo");
        files.upload("blobs", None, &blob_name, second).await.unwrap();
        assert_eq!(computer.blob(&blob_name).unwrap(), looks_right);
        // ...and is not removed on a device's word
        assert!(!files.delete(&format!("blob:{blob_name}")).await.unwrap());
        assert!(computer.blob(&blob_name).is_some());

        // Unlocked, the key decides: this one is not an attachment of the vault
        computer.unlock();
        let bogus = format!("{}.sblob", sha256_hex(b"outro"));
        let mut bytes = crate::crypto::BLOB_MAGIC.to_vec();
        bytes.extend_from_slice(b"lixo");
        assert!(files.upload("blobs", None, &bogus, bytes).await.is_err());
        assert!(computer.blob(&bogus).is_none());

        // Deleting the vault file is never an option for a device
        assert!(files.delete("vault").await.unwrap());
        assert_eq!(computer.vault_bytes(), original);
    });
}

#[test]
fn encrypting_on_the_device_locks_the_open_vault_on_the_computer() {
    run(async {
        let computer = Computer::new(None);
        let phone = Phone::copy_of(&computer, None);
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;
        write_note(&computer.mgr, &computer.id, "ainda aberto");
        phone.sync(&peer, &token).await.unwrap();

        {
            let mut mgr = phone.mgr.lock().unwrap();
            mgr.set_lan_sync(
                &phone.id,
                Some(crate::models::LanSyncConfig::new(peer.id.clone(), peer.name.clone())),
            )
            .unwrap();
            mgr.enable_encryption(&phone.id, PASSWORD.into()).unwrap();
            assert!(mgr.accepts_open_remote(&phone.id, SyncLink::Lan));
            assert!(!mgr.accepts_open_remote(&phone.id, SyncLink::Cloud));
        }
        write_note(&computer.mgr, &computer.id, "feita antes de saber");
        phone.sync(&peer, &token).await.unwrap();

        // The open copy's notes were rescued, and the computer now holds the encrypted vault
        assert!(phone.titles().contains(&"feita antes de saber".to_string()));
        let on_disk: VaultFileEnvelope = serde_json::from_slice(&computer.vault_bytes()).unwrap();
        assert!(on_disk.encrypted);
        assert_eq!(computer.events().last().map(String::as_str), Some("replaced"));
        {
            let mgr = computer.mgr.lock().unwrap();
            assert!(!mgr.unlocked.contains_key(&computer.id), "asks for the password now");
            assert!(mgr.registry.vaults[0].encrypted);
        }
        assert!(!phone.mgr.lock().unwrap().accepts_open_remote(&phone.id, SyncLink::Lan));
        computer.unlock();
        assert_eq!(computer.titles(), phone.titles());
    });
}

#[test]
fn connections_past_the_share_of_one_address_are_closed_until_a_place_is_free() {
    run(async {
        let computer = Computer::new(Some(PASSWORD));
        let phone = Phone::copy_of(&computer, Some(PASSWORD));
        let served = Served::start(&computer).await;
        let (peer, token) = served.pair(&phone).await;
        assert!(client::reach(&peer, &token).await.is_ok());

        // Someone at the same address opens connections and says nothing on them
        let mut idle = Vec::new();
        for _ in 0..server::MAX_CONNECTIONS_PER_ADDRESS {
            let stream = tokio::net::TcpStream::connect(("127.0.0.1", served.running.port)).await;
            idle.push(stream.unwrap());
        }
        assert!(matches!(
            client::reach(&peer, &token).await,
            Err(LanError::Unreachable)
        ));

        // When they go away the computer answers again
        drop(idle);
        let mut answered = false;
        for _ in 0..50 {
            if client::reach(&peer, &token).await.is_ok() {
                answered = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(answered, "the places of the closed connections were not given back");
    });
}
