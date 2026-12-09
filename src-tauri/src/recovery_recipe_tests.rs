//! The recovery guide (docs/recovery.md) explains how to open an encrypted vault without A Note.
//! These tests follow that recipe step by step: the file is read as plain JSON and decrypted
//! with the crypto crates alone, never with A Note's own functions. A change to the format
//! that would leave the guide and the recovery tools behind fails here first.

use std::io::Read;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;
use crate::keyslots::{create_keyfile_slot, generate_keyfile_to_path};

const PASSWORD: &str = "exemplo de recuperação";
const KEYFILE_2FA_PASSWORD: &str = "senha do 2FA";
const ATTACHMENT: &[u8] = b"Conteudo do anexo de exemplo.\n";

fn b64(v: &Value) -> Vec<u8> {
    B64.decode(v.as_str().expect("campo base64 ausente")).unwrap()
}

/// Steps 3 and 4 of the guide: Argon2id over the secret, then XChaCha20-Poly1305 over the slot.
fn recipe_unwrap(slot: &Value, secret: &[u8]) -> Option<Vec<u8>> {
    let (m, t, p) = match slot.get("kdf") {
        Some(k) => (
            k["memoryKib"].as_u64().unwrap() as u32,
            k["iterations"].as_u64().unwrap() as u32,
            k["parallelism"].as_u64().unwrap() as u32,
        ),
        // Slots written up to A Note 0.2.4 carry no `kdf`: 32 MiB, 3 passes, 1 lane
        None => (32 * 1024, 3, 1),
    };
    let params = Params::new(m, t, p, Some(32)).unwrap();
    let mut kek = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret, &b64(&slot["saltB64"]), &mut kek)
        .unwrap();
    XChaCha20Poly1305::new((&kek).into())
        .decrypt(
            XNonce::from_slice(&b64(&slot["nonceB64"])),
            b64(&slot["wrappedDekB64"]).as_slice(),
        )
        .ok()
}

/// Step 5: the notes.
fn recipe_payload(env: &Value, dek: &[u8]) -> Value {
    let plain = XChaCha20Poly1305::new(dek.into())
        .decrypt(
            XNonce::from_slice(&b64(&env["nonceB64"])),
            b64(&env["ciphertextB64"]).as_slice(),
        )
        .unwrap();
    serde_json::from_slice(&plain).unwrap()
}

/// Step 6: an attachment, `ANOBLOB1` + 24-byte nonce + ciphertext.
fn recipe_blob(data: &[u8], dek: &[u8]) -> Vec<u8> {
    assert_eq!(&data[..8], b"ANOBLOB1");
    XChaCha20Poly1305::new(dek.into())
        .decrypt(XNonce::from_slice(&data[8..32]), &data[32..])
        .unwrap()
}

fn recipe_keyfile_secret(keyfile: &[u8], password: Option<&str>) -> Vec<u8> {
    let digest = Sha256::digest(keyfile);
    let mut h = Sha256::new();
    match password {
        Some(pwd) => {
            h.update(b"ANOTE_KEYFILE_PLUS_PASSWORD_V1\0");
            h.update(digest);
            h.update(b"\0");
            h.update(pwd.as_bytes());
        }
        None => {
            h.update(b"ANOTE_KEYFILE_ONLY_V1\0");
            h.update(digest);
        }
    }
    h.finalize().to_vec()
}

/// What the recovery key looks like once typed: upper case, only letters, digits and dashes.
fn recipe_recovery_secret(typed: &str) -> String {
    typed
        .trim()
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

fn slots_of_kind<'a>(env: &'a Value, kind: &str) -> Vec<&'a Value> {
    env["keySlots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == kind)
        .collect()
}

struct Sample {
    dir: PathBuf,
    recovery_key: String,
    keyfile: Vec<u8>,
}

/// A vault the way the app writes it: password, recovery key, a keyfile alone, a keyfile with
/// a password, and one note with an attachment.
fn make_sample(dir: &Path) -> Sample {
    let mut mgr = VaultManager {
        registry: RegistryFile::default(),
        unlocked: HashMap::new(),
        own_copies_dir: None,
    };
    let created = mgr
        .create_vault(
            "Exemplo".into(),
            Some(dir.to_string_lossy().into()),
            true,
            Some(PASSWORD.into()),
        )
        .unwrap();
    let id = created.summary.id;

    let meta = mgr
        .save_blob(&id, "anexo.txt".into(), "text/plain".into(), B64.encode(ATTACHMENT))
        .unwrap();
    let mut note = mgr.create_quick_note(&id).unwrap();
    note.title = "Nota com anexo".into();
    note.content_html = "<p>Texto da <strong>nota</strong> de exemplo.</p>".into();
    note.plain_text = "Texto da nota de exemplo.".into();
    note.tags = vec!["exemplo".into()];
    note.attachments.push(meta);
    mgr.save_note(&id, note).unwrap();

    let keyfile_path = dir.join("exemplo.skey");
    generate_keyfile_to_path(&keyfile_path).unwrap();
    let dek = mgr.get_vault_dek_clone(&id).unwrap();
    let solo = create_keyfile_slot(&dek, &keyfile_path, "Arquivo-chave".into(), None).unwrap();
    mgr.add_key_slot(&id, solo).unwrap();
    let combo = create_keyfile_slot(
        &dek,
        &keyfile_path,
        "Arquivo-chave + senha".into(),
        Some(KEYFILE_2FA_PASSWORD),
    )
    .unwrap();
    mgr.add_key_slot(&id, combo).unwrap();

    Sample {
        dir: dir.to_path_buf(),
        recovery_key: created.recovery_key.unwrap(),
        keyfile: fs::read(&keyfile_path).unwrap(),
    }
}

fn assert_recipe_opens(vault_bytes: &[u8], blob: impl Fn(&str) -> Vec<u8>, s: &Sample) {
    let env: Value = serde_json::from_slice(vault_bytes).unwrap();
    assert_eq!(env["magic"], "ANOTE_VAULT_V2");
    assert_eq!(env["encrypted"], true);

    let typed_recovery = format!("  {}  ", s.recovery_key.to_lowercase());
    let attempts: Vec<(&str, Vec<u8>)> = vec![
        ("password", PASSWORD.as_bytes().to_vec()),
        ("recoveryKey", recipe_recovery_secret(&typed_recovery).into_bytes()),
        ("keyfile", recipe_keyfile_secret(&s.keyfile, None)),
        ("keyfile", recipe_keyfile_secret(&s.keyfile, Some(KEYFILE_2FA_PASSWORD))),
    ];
    let mut dek: Option<Vec<u8>> = None;
    for (kind, secret) in &attempts {
        let opened: Vec<Vec<u8>> = slots_of_kind(&env, kind)
            .into_iter()
            .filter_map(|slot| recipe_unwrap(slot, secret))
            .collect();
        assert_eq!(opened.len(), 1, "um slot {kind} deve abrir com o segredo certo");
        assert_eq!(opened[0].len(), 32);
        if let Some(d) = &dek {
            assert_eq!(d, &opened[0], "todos os slots guardam a mesma chave do cofre");
        }
        dek = Some(opened[0].clone());
    }
    let dek = dek.unwrap();
    assert!(slots_of_kind(&env, "password")
        .iter()
        .all(|slot| recipe_unwrap(slot, b"senha errada").is_none()));

    let payload = recipe_payload(&env, &dek);
    let note = payload["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["title"] == "Nota com anexo")
        .expect("nota de exemplo");
    assert_eq!(note["plainText"], "Texto da nota de exemplo.");
    assert_eq!(note["tags"][0], "exemplo");
    let att = &note["attachments"][0];
    assert_eq!(att["filename"], "anexo.txt");
    let hash = att["hash"].as_str().unwrap();
    let plain = recipe_blob(&blob(hash), &dek);
    assert_eq!(plain, ATTACHMENT);
    // The file name is the SHA-256 of the decrypted content, so a recovered file can be checked
    assert_eq!(hex::encode(Sha256::digest(&plain)), hash);
}

#[test]
fn recovery_guide_recipe_opens_a_vault_folder() {
    let dir = std::env::temp_dir().join(format!("anote_recipe_{}", Uuid::new_v4()));
    let s = make_sample(&dir);
    let bytes = fs::read(dir.join(VAULT_FILENAME)).unwrap();
    assert_recipe_opens(
        &bytes,
        |hash| fs::read(dir.join(BLOBS_DIRNAME).join(format!("{hash}.sblob"))).unwrap(),
        &s,
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recovery_guide_recipe_opens_a_sbackup() {
    let dir = std::env::temp_dir().join(format!("anote_recipe_{}", Uuid::new_v4()));
    let s = make_sample(&dir);
    let backup = std::env::temp_dir().join(format!("anote_recipe_{}.sbackup", Uuid::new_v4()));
    crate::backup::export_vault_to_sbackup(&dir, "Exemplo", &backup).unwrap();

    // A .sbackup is an ordinary ZIP: manifest.json, vault.snote and blobs/<hash>.sblob
    let read_entry = |name: &str| {
        let mut zip = zip::ZipArchive::new(fs::File::open(&backup).unwrap()).unwrap();
        let mut out = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
        out
    };
    let manifest: Value = serde_json::from_slice(&read_entry("manifest.json")).unwrap();
    assert_eq!(manifest["magic"], "ANOTE_BACKUP_V1");
    let vault_bytes = read_entry(VAULT_FILENAME);
    assert_eq!(hex::encode(Sha256::digest(&vault_bytes)), manifest["vaultSha256"]);
    assert_recipe_opens(
        &vault_bytes,
        |hash| read_entry(&format!("blobs/{hash}.sblob")),
        &s,
    );
    let _ = fs::remove_dir_all(&s.dir);
    let _ = fs::remove_file(&backup);
}

/// Writes `recovery/sample/`, used to try the recovery page and script by hand and by their
/// own tests. Run with `cargo test write_recovery_sample -- --ignored` after a format change.
#[test]
#[ignore]
fn write_recovery_sample() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../recovery/sample");
    let _ = fs::remove_dir_all(&out);
    let vault_dir = out.join("vault");
    let s = make_sample(&vault_dir);
    fs::rename(vault_dir.join("exemplo.skey"), out.join("exemplo.skey")).unwrap();
    crate::backup::export_vault_to_sbackup(&vault_dir, "Exemplo", &out.join("exemplo.sbackup"))
        .unwrap();
    // Intermediate values of the recipe, so someone writing their own tool can see which step
    // goes wrong (docs/recovery.md, section 5)
    let env: Value = serde_json::from_slice(&fs::read(vault_dir.join(VAULT_FILENAME)).unwrap()).unwrap();
    let pass_slot = slots_of_kind(&env, "password")[0];
    let kdf = &pass_slot["kdf"];
    let mut kek = [0u8; 32];
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(
            kdf["memoryKib"].as_u64().unwrap() as u32,
            kdf["iterations"].as_u64().unwrap() as u32,
            kdf["parallelism"].as_u64().unwrap() as u32,
            Some(32),
        )
        .unwrap(),
    )
    .hash_password_into(PASSWORD.as_bytes(), &b64(&pass_slot["saltB64"]), &mut kek)
    .unwrap();
    let dek = recipe_unwrap(pass_slot, PASSWORD.as_bytes()).unwrap();
    let credentials = serde_json::json!({
        "password": PASSWORD,
        "recoveryKey": s.recovery_key,
        "keyfile": "exemplo.skey",
        "keyfilePassword": KEYFILE_2FA_PASSWORD,
        "attachmentText": String::from_utf8_lossy(ATTACHMENT),
        "expected": {
            "passwordSlotId": pass_slot["id"],
            "passwordKekHex": hex::encode(kek),
            "keyfileSecretHex": hex::encode(recipe_keyfile_secret(&s.keyfile, None)),
            "keyfilePlusPasswordSecretHex":
                hex::encode(recipe_keyfile_secret(&s.keyfile, Some(KEYFILE_2FA_PASSWORD))),
            "vaultKeyHex": hex::encode(&dek),
            "noteTitle": "Nota com anexo",
            "attachmentFilename": "anexo.txt",
            "attachmentSha256": hex::encode(Sha256::digest(ATTACHMENT)),
        },
    });
    fs::write(
        out.join("credentials.json"),
        serde_json::to_vec_pretty(&credentials).unwrap(),
    )
    .unwrap();
}
