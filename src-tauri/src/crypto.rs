use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use chrono::Utc;
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::models::{KdfParams, KeySlot, KeySlotKind};

pub const BLOB_MAGIC: &[u8; 8] = b"ANOBLOB1";
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;

/// Cost of every slot written before schema 3 (A Note 0.2.4 and earlier).
pub const KDF_LEGACY: KdfParams = KdfParams {
    memory_kib: 32 * 1024,
    iterations: 3,
    parallelism: 1,
};

/// Cost of new slots: 64 MiB, 3 passes (RFC 9106, second recommendation, with 1 lane so phones
/// stay quick). Raising it later only needs a new constant: slots record their own cost.
pub const KDF_CURRENT: KdfParams = KdfParams {
    memory_kib: 64 * 1024,
    iterations: 3,
    parallelism: 1,
};

/// Costs accepted from a vault file. The key slots are not authenticated, so anyone able to
/// write to the vault's folder can add one with any cost: the ceiling is what a phone can
/// still derive (4 times the memory of `KDF_CURRENT`), not what a desktop could.
/// Versions with these limits refuse slots above them, so raising `KDF_CURRENT` beyond the
/// ceiling needs a new schema version.
const KDF_MAX_MEMORY_KIB: u32 = 256 * 1024;
const KDF_MIN_MEMORY_KIB: u32 = 8 * 1024;
const KDF_MAX_ITERATIONS: u32 = 8;
const KDF_MAX_PARALLELISM: u32 = 4;

/// Most key slots a vault may hold, and most derivations one unlock attempt may run. Far above
/// what a person registers.
pub const MAX_KEY_SLOTS: usize = 32;

/// Most Argon2id work (memory times passes, as `slot_kdf_cost`) one unlock attempt may spend:
/// twice the dearest slot a file may hold, about 21 derivations at `KDF_CURRENT`. Anyone able
/// to write to the vault's folder can add slots that never open; without this, a mistyped
/// password would derive all of them (32 at the ceiling: about 35 s on a phone, minutes on a
/// slow PC, with the app waiting). Twice, not once, so a slot at the ceiling written by a later
/// version still opens after a cheaper slot was tried first. The right secret never comes near
/// it: its slot is among the cheapest and is tried first.
pub const UNLOCK_BUDGET: u64 = 2 * KDF_MAX_MEMORY_KIB as u64 * KDF_MAX_ITERATIONS as u64;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("{}", crate::trf!("Erro na derivação de chave Argon2id: {}", "Argon2id key derivation error: {}", .0))]
    Kdf(String),
    #[error("{}", crate::i18n::tr("Senha ou chave incorreta, ou arquivo corrompido.", "Wrong password or key, or a corrupted file."))]
    DecryptionFailed,
    #[error("{}", crate::i18n::tr("Erro ao cifrar dados.", "Error encrypting data."))]
    EncryptionFailed,
    #[error("{}", crate::trf!("Formato binário inválido: {}", "Invalid binary format: {}", .0))]
    InvalidFormat(String),
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Dek([u8; KEY_LEN]);

impl Dek {
    pub fn generate() -> Self {
        let mut key = [0u8; KEY_LEN];
        OsRng.fill_bytes(&mut key);
        Self(key)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        if bytes.len() != KEY_LEN {
            return Err(CryptoError::InvalidFormat(crate::i18n::tr("DEK com tamanho inválido", "DEK with an invalid length").into()));
        }
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(bytes);
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

fn slot_kdf(slot: &KeySlot) -> KdfParams {
    slot.kdf.unwrap_or(KDF_LEGACY)
}

/// Whether the slot was wrapped with a lower cost than this version uses for new slots.
pub fn slot_kdf_is_outdated(slot: &KeySlot) -> bool {
    let kdf = slot_kdf(slot);
    kdf.memory_kib < KDF_CURRENT.memory_kib || kdf.iterations < KDF_CURRENT.iterations
}

/// Work one derivation of this slot costs: memory times passes.
pub fn slot_kdf_cost(slot: &KeySlot) -> u64 {
    let kdf = slot_kdf(slot);
    u64::from(kdf.memory_kib) * u64::from(kdf.iterations)
}

/// The slots an unlock attempt will try: cheapest first, at most `MAX_KEY_SLOTS`, and only
/// while their summed cost fits `UNLOCK_BUDGET`. A slot forged with the highest accepted cost
/// is then derived only after every ordinary one failed, so it cannot delay the right password,
/// and a file full of them cannot hold up a wrong one. Slots whose cost is outside the accepted
/// limits are left out: they could never open, and leaving them in would spend the budget.
pub fn unlock_order<'a>(slots: impl IntoIterator<Item = &'a KeySlot>) -> Vec<&'a KeySlot> {
    let mut ordered: Vec<&KeySlot> = slots
        .into_iter()
        .filter(|slot| kdf_within_limits(slot_kdf(slot)))
        .collect();
    ordered.sort_by_key(|slot| slot_kdf_cost(slot));
    ordered.truncate(MAX_KEY_SLOTS);
    let mut spent = 0u64;
    ordered
        .into_iter()
        .take_while(|slot| {
            spent += slot_kdf_cost(slot);
            spent <= UNLOCK_BUDGET
        })
        .collect()
}

fn kdf_within_limits(kdf: KdfParams) -> bool {
    (KDF_MIN_MEMORY_KIB..=KDF_MAX_MEMORY_KIB).contains(&kdf.memory_kib)
        && (1..=KDF_MAX_ITERATIONS).contains(&kdf.iterations)
        && (1..=KDF_MAX_PARALLELISM).contains(&kdf.parallelism)
}

fn derive_kek(secret: &[u8], salt: &[u8], kdf: KdfParams) -> Result<[u8; KEY_LEN], CryptoError> {
    if !kdf_within_limits(kdf) {
        return Err(CryptoError::InvalidFormat(
            crate::i18n::tr("Parâmetros de Argon2id fora dos limites aceitos", "Argon2id parameters outside the accepted limits").into(),
        ));
    }
    let params = Params::new(kdf.memory_kib, kdf.iterations, kdf.parallelism, Some(KEY_LEN))
        .map_err(|e| CryptoError::Kdf(e.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon2
        .hash_password_into(secret, salt, &mut out)
        .map_err(|e| CryptoError::Kdf(e.to_string()))?;
    Ok(out)
}

pub fn generate_recovery_key() -> String {
    // 32 symbols from a 32-symbol alphabet = 160 bits of entropy (256 is a multiple of 32, so
    // `% 32` adds no bias), formatted as ANOTE- followed by eight groups of four. Keys made
    // up to 0.2.4 have six groups (120 bits) and keep working: any length is accepted.
    // 160 bits leave 80 against a quantum search, where 120 left 60.
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let chars: Vec<char> = raw
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect();
    let groups: Vec<String> = chars
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect();
    format!("ANOTE-{}", groups.join("-"))
}

pub fn normalize_recovery_key(input: &str) -> String {
    input
        .trim()
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

pub fn create_key_slot(
    dek: &Dek,
    secret: &str,
    kind: KeySlotKind,
    label: String,
) -> Result<KeySlot, CryptoError> {
    create_key_slot_bytes(dek, secret.as_bytes(), kind, label)
}

pub fn create_key_slot_bytes(
    dek: &Dek,
    secret_bytes: &[u8],
    kind: KeySlotKind,
    label: String,
) -> Result<KeySlot, CryptoError> {
    wrap_key_slot(dek, secret_bytes, kind, label, KDF_CURRENT)
}

/// A slot as A Note 0.2.4 and earlier wrote it: legacy cost, no `kdf` field.
#[cfg(test)]
pub fn create_legacy_key_slot(
    dek: &Dek,
    secret: &str,
    kind: KeySlotKind,
    label: String,
) -> Result<KeySlot, CryptoError> {
    let mut slot = wrap_key_slot(dek, secret.as_bytes(), kind, label, KDF_LEGACY)?;
    slot.kdf = None;
    Ok(slot)
}

fn wrap_key_slot(
    dek: &Dek,
    secret_bytes: &[u8],
    kind: KeySlotKind,
    label: String,
    kdf: KdfParams,
) -> Result<KeySlot, CryptoError> {
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);

    let mut kek = derive_kek(secret_bytes, &salt, kdf)?;
    let cipher = XChaCha20Poly1305::new((&kek).into());
    kek.zeroize();

    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let wrapped = cipher
        .encrypt(nonce, dek.as_bytes().as_slice())
        .map_err(|_| CryptoError::EncryptionFailed)?;

    Ok(KeySlot {
        id: Uuid::new_v4().to_string(),
        kind,
        label,
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        wrapped_dek_b64: B64.encode(wrapped),
        created_at: Utc::now().to_rfc3339(),
        requires_password: false,
        credential_id_b64: None,
        hmac_salt_b64: None,
        device_name: None,
        fido2_requires_pin: None,
        kdf: Some(kdf),
    })
}

/// The same slot (id, kind, label, device data) wrapped again at `KDF_CURRENT`, with a fresh
/// salt and nonce. Keeping the id keeps revocations and merges between devices working.
pub fn rewrap_key_slot_bytes(
    slot: &KeySlot,
    dek: &Dek,
    secret_bytes: &[u8],
) -> Result<KeySlot, CryptoError> {
    let fresh = create_key_slot_bytes(dek, secret_bytes, slot.kind.clone(), slot.label.clone())?;
    Ok(KeySlot {
        salt_b64: fresh.salt_b64,
        nonce_b64: fresh.nonce_b64,
        wrapped_dek_b64: fresh.wrapped_dek_b64,
        kdf: fresh.kdf,
        ..slot.clone()
    })
}

pub fn try_unwrap_key_slot(slot: &KeySlot, secret: &str) -> Result<Dek, CryptoError> {
    try_unwrap_key_slot_bytes(slot, secret.as_bytes())
}

pub fn try_unwrap_key_slot_bytes(slot: &KeySlot, secret_bytes: &[u8]) -> Result<Dek, CryptoError> {
    let salt = B64
        .decode(&slot.salt_b64)
        .map_err(|e| CryptoError::InvalidFormat(e.to_string()))?;
    let nonce_bytes = B64
        .decode(&slot.nonce_b64)
        .map_err(|e| CryptoError::InvalidFormat(e.to_string()))?;
    let wrapped = B64
        .decode(&slot.wrapped_dek_b64)
        .map_err(|e| CryptoError::InvalidFormat(e.to_string()))?;

    if nonce_bytes.len() != NONCE_LEN {
        return Err(CryptoError::InvalidFormat(crate::i18n::tr("Nonce inválido no KeySlot", "Invalid nonce in the key slot").into()));
    }

    let mut kek = derive_kek(secret_bytes, &salt, slot_kdf(slot))?;
    let cipher = XChaCha20Poly1305::new((&kek).into());
    kek.zeroize();

    let nonce = XNonce::from_slice(&nonce_bytes);
    let mut dek_bytes = cipher
        .decrypt(nonce, wrapped.as_slice())
        .map_err(|_| CryptoError::DecryptionFailed)?;

    let dek = Dek::from_bytes(&dek_bytes);
    dek_bytes.zeroize();
    dek
}

/// Derives a domain-separated 32-byte secret from a keyfile (alone or combined with master password).
pub fn derive_keyfile_secret(keyfile_bytes: &[u8], password: Option<&str>) -> [u8; KEY_LEN] {
    let mut file_hasher = Sha256::new();
    file_hasher.update(keyfile_bytes);
    let file_digest = file_hasher.finalize();

    let mut hasher = Sha256::new();
    match password {
        Some(pwd) => {
            hasher.update(b"ANOTE_KEYFILE_PLUS_PASSWORD_V1\0");
            hasher.update(file_digest);
            hasher.update(b"\0");
            hasher.update(pwd.as_bytes());
        }
        None => {
            hasher.update(b"ANOTE_KEYFILE_ONLY_V1\0");
            hasher.update(file_digest);
        }
    }
    let out = hasher.finalize();
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&out);
    key
}

/// Generates a fresh 256-bit `.skey` file payload for Keyfile authentication.
pub fn generate_keyfile_content() -> Vec<u8> {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let json = serde_json::json!({
        "magic": "ANOTE_KEYFILE_V1",
        "version": 1,
        "createdAt": Utc::now().to_rfc3339(),
        "keyB64": B64.encode(raw),
    });
    raw.zeroize();
    serde_json::to_vec_pretty(&json).unwrap_or_default()
}

pub fn generate_random_32() -> [u8; 32] {
    let mut buf = [0u8; 32];
    OsRng.fill_bytes(&mut buf);
    buf
}

pub fn encrypt_payload_bytes(dek: &Dek, plaintext: &[u8]) -> Result<(String, String), CryptoError> {
    let cipher = XChaCha20Poly1305::new(dek.as_bytes().into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| CryptoError::EncryptionFailed)?;

    Ok((B64.encode(nonce_bytes), B64.encode(ciphertext)))
}

pub fn decrypt_payload_bytes(
    dek: &Dek,
    nonce_b64: &str,
    ciphertext_b64: &str,
) -> Result<Vec<u8>, CryptoError> {
    let nonce_bytes = B64
        .decode(nonce_b64)
        .map_err(|e| CryptoError::InvalidFormat(e.to_string()))?;
    let ciphertext = B64
        .decode(ciphertext_b64)
        .map_err(|e| CryptoError::InvalidFormat(e.to_string()))?;

    if nonce_bytes.len() != NONCE_LEN {
        return Err(CryptoError::InvalidFormat(crate::i18n::tr("Nonce com tamanho inválido", "Nonce with an invalid length").into()));
    }

    let cipher = XChaCha20Poly1305::new(dek.as_bytes().into());
    let nonce = XNonce::from_slice(&nonce_bytes);

    cipher
        .decrypt(nonce, ciphertext.as_slice())
        .map_err(|_| CryptoError::DecryptionFailed)
}

pub fn encrypt_blob(dek: &Dek, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(dek.as_bytes().into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| CryptoError::EncryptionFailed)?;

    let mut out = Vec::with_capacity(BLOB_MAGIC.len() + NONCE_LEN + ciphertext.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn decrypt_blob(dek: &Dek, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let header_len = BLOB_MAGIC.len() + NONCE_LEN;
    if data.len() < header_len || &data[..BLOB_MAGIC.len()] != BLOB_MAGIC {
        return Err(CryptoError::InvalidFormat(
            crate::i18n::tr("Cabeçalho de anexo criptografado inválido", "Invalid encrypted attachment header").into(),
        ));
    }
    let nonce = XNonce::from_slice(&data[BLOB_MAGIC.len()..header_len]);
    let ciphertext = &data[header_len..];

    let cipher = XChaCha20Poly1305::new(dek.as_bytes().into());
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| CryptoError::DecryptionFailed)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_password_and_recovery_key() {
        let dek = Dek::generate();
        let pass_slot = create_key_slot(
            &dek,
            "MinhaSenhaForte123!",
            KeySlotKind::Password,
            "Senha Mestra".into(),
        )
        .unwrap();
        let rec_key = generate_recovery_key();
        let rec_slot = create_key_slot(
            &dek,
            &rec_key,
            KeySlotKind::RecoveryKey,
            "Chave de Recuperação".into(),
        )
        .unwrap();

        let dek_from_pass = try_unwrap_key_slot(&pass_slot, "MinhaSenhaForte123!").unwrap();
        assert_eq!(dek.as_bytes(), dek_from_pass.as_bytes());

        let dek_from_rec = try_unwrap_key_slot(&rec_slot, &rec_key).unwrap();
        assert_eq!(dek.as_bytes(), dek_from_rec.as_bytes());

        assert!(try_unwrap_key_slot(&pass_slot, "SenhaErrada").is_err());
    }

    #[test]
    fn roundtrip_payload_and_blob_tamper_detection() {
        let dek = Dek::generate();
        let secret_msg = b"Confidential A Note payload";
        let (nonce, ct) = encrypt_payload_bytes(&dek, secret_msg).unwrap();
        let plain = decrypt_payload_bytes(&dek, &nonce, &ct).unwrap();
        assert_eq!(plain, secret_msg);

        let mut blob = encrypt_blob(&dek, b"PNG_IMAGE_BYTES").unwrap();
        assert_eq!(decrypt_blob(&dek, &blob).unwrap(), b"PNG_IMAGE_BYTES");

        // Tamper last byte
        let last = blob.len() - 1;
        blob[last] ^= 0xFF;
        assert!(decrypt_blob(&dek, &blob).is_err());
    }

    #[test]
    fn slots_record_their_cost_and_old_slots_still_open() {
        let dek = Dek::generate();
        let new_slot =
            create_key_slot(&dek, "senha", KeySlotKind::Password, "Senha".into()).unwrap();
        assert_eq!(new_slot.kdf, Some(KDF_CURRENT));
        assert!(!slot_kdf_is_outdated(&new_slot));

        let old_slot =
            create_legacy_key_slot(&dek, "senha", KeySlotKind::Password, "Senha".into()).unwrap();
        assert_eq!(old_slot.kdf, None);
        assert!(slot_kdf_is_outdated(&old_slot));
        let from_old = try_unwrap_key_slot(&old_slot, "senha").unwrap();
        assert_eq!(dek.as_bytes(), from_old.as_bytes());

        // Written without `kdf`, a slot must not be readable at the new cost by mistake
        let mut stripped = new_slot.clone();
        stripped.kdf = None;
        assert!(try_unwrap_key_slot(&stripped, "senha").is_err());
    }

    #[test]
    fn rewrap_keeps_identity_and_raises_cost() {
        let dek = Dek::generate();
        let mut old_slot =
            create_legacy_key_slot(&dek, "senha", KeySlotKind::Password, "Minha".into()).unwrap();
        old_slot.device_name = Some("PC".into());

        let new_slot = rewrap_key_slot_bytes(&old_slot, &dek, b"senha").unwrap();
        assert_eq!(new_slot.id, old_slot.id);
        assert_eq!(new_slot.label, old_slot.label);
        assert_eq!(new_slot.created_at, old_slot.created_at);
        assert_eq!(new_slot.device_name, old_slot.device_name);
        assert_ne!(new_slot.salt_b64, old_slot.salt_b64);
        assert_eq!(new_slot.kdf, Some(KDF_CURRENT));
        let reopened = try_unwrap_key_slot(&new_slot, "senha").unwrap();
        assert_eq!(dek.as_bytes(), reopened.as_bytes());
    }

    #[test]
    fn absurd_cost_from_a_tampered_file_is_refused_before_deriving() {
        let dek = Dek::generate();
        let mut slot = create_key_slot(&dek, "senha", KeySlotKind::Password, "S".into()).unwrap();
        for kdf in [
            KdfParams { memory_kib: 64 * 1024 * 1024, ..KDF_CURRENT },
            KdfParams { iterations: 1_000_000, ..KDF_CURRENT },
            KdfParams { parallelism: 0, ..KDF_CURRENT },
            KdfParams { memory_kib: 1, ..KDF_CURRENT },
            // Just above each ceiling
            KdfParams { memory_kib: 256 * 1024 + 1, ..KDF_CURRENT },
            KdfParams { iterations: 9, ..KDF_CURRENT },
            KdfParams { parallelism: 5, ..KDF_CURRENT },
        ] {
            slot.kdf = Some(kdf);
            assert!(matches!(
                try_unwrap_key_slot(&slot, "senha"),
                Err(CryptoError::InvalidFormat(_))
            ));
        }
    }

    #[test]
    fn unlock_tries_cheap_slots_first_and_a_bounded_number() {
        let dek = Dek::generate();
        let slot = create_key_slot(&dek, "senha", KeySlotKind::Password, "S".into()).unwrap();
        let with = |id: &str, kdf: Option<KdfParams>| KeySlot {
            id: id.into(),
            kdf,
            ..slot.clone()
        };
        let costly = KdfParams { memory_kib: 256 * 1024, iterations: 8, parallelism: 4 };
        let slots = vec![
            with("forjado", Some(costly)),
            with("atual", Some(KDF_CURRENT)),
            with("antigo", None),
        ];
        let ids: Vec<&str> = unlock_order(&slots).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["antigo", "atual", "forjado"]);

        // The ceiling itself is still a valid cost: a later version may use it
        assert!(Params::new(costly.memory_kib, costly.iterations, costly.parallelism, Some(KEY_LEN)).is_ok());

        let many: Vec<KeySlot> = (0..MAX_KEY_SLOTS + 5).map(|i| with(&i.to_string(), None)).collect();
        assert_eq!(unlock_order(&many).len(), MAX_KEY_SLOTS);
    }

    fn slot_with_kdf(id: &str, kdf: KdfParams) -> KeySlot {
        // Only the cost matters to the order: no derivation, no real key material
        KeySlot {
            id: id.into(),
            kind: KeySlotKind::Password,
            label: id.into(),
            salt_b64: String::new(),
            nonce_b64: String::new(),
            wrapped_dek_b64: String::new(),
            created_at: String::new(),
            requires_password: false,
            credential_id_b64: None,
            hmac_salt_b64: None,
            device_name: None,
            fido2_requires_pin: None,
            kdf: Some(kdf),
        }
    }

    const CEILING: KdfParams = KdfParams {
        memory_kib: KDF_MAX_MEMORY_KIB,
        iterations: KDF_MAX_ITERATIONS,
        parallelism: KDF_MAX_PARALLELISM,
    };

    #[test]
    fn a_file_full_of_costly_forged_slots_spends_at_most_the_budget() {
        let mut slots = vec![slot_with_kdf("senha", KDF_CURRENT)];
        slots.extend((0..MAX_KEY_SLOTS - 1).map(|i| slot_with_kdf(&format!("forjado{i}"), CEILING)));

        let order = unlock_order(&slots);
        assert_eq!(order[0].id, "senha", "the real slot is still tried first");
        let spent: u64 = order.iter().map(|s| slot_kdf_cost(s)).sum();
        assert!(spent <= UNLOCK_BUDGET);
        // The real slot and one forged slot fit; without the budget all 32 would be derived
        assert_eq!(order.len(), 2);
        // About 21 derivations at today's cost: a wrong password costs a bounded time
        assert_eq!(UNLOCK_BUDGET / slot_kdf_cost(&slots[0]), 21);
    }

    #[test]
    fn a_slot_at_the_ceiling_still_opens_after_a_cheaper_one() {
        // A later version may write slots at the ceiling; one tried after the recovery key's slot
        // must still be derived
        let slots = vec![
            slot_with_kdf("teto", CEILING),
            slot_with_kdf("recuperacao", KDF_CURRENT),
            slot_with_kdf("antigo", KDF_LEGACY),
        ];
        let ids: Vec<&str> = unlock_order(&slots).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["antigo", "recuperacao", "teto"]);
    }

    #[test]
    fn slots_outside_the_limits_are_not_tried_and_spend_nothing() {
        let too_big = KdfParams { memory_kib: KDF_MAX_MEMORY_KIB + 1, ..KDF_CURRENT };
        let too_small = KdfParams { memory_kib: 1, ..KDF_CURRENT };
        let no_passes = KdfParams { iterations: 0, ..KDF_CURRENT };
        let slots = vec![
            slot_with_kdf("grande", too_big),
            slot_with_kdf("pequeno", too_small),
            slot_with_kdf("zero", no_passes),
            slot_with_kdf("senha", KDF_CURRENT),
        ];
        let ids: Vec<&str> = unlock_order(&slots).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["senha"]);
    }

    #[test]
    fn recovery_key_has_160_bits_in_eight_groups_and_older_ones_still_open() {
        let key = generate_recovery_key();
        let groups: Vec<&str> = key.trim_start_matches("ANOTE-").split('-').collect();
        assert_eq!(groups.len(), 8);
        assert!(groups.iter().all(|g| g.len() == 4));

        // A key as generated up to 0.2.4
        let dek = Dek::generate();
        let old_key = "ANOTE-AAAA-BBBB-CCCC-DDDD-EEEE-FFFF";
        let slot = create_key_slot(&dek, old_key, KeySlotKind::RecoveryKey, "R".into()).unwrap();
        let typed = normalize_recovery_key(" anote-aaaa-bbbb-cccc-dddd-eeee-ffff ");
        assert!(try_unwrap_key_slot(&slot, &typed).is_ok());
    }

    #[test]
    fn roundtrip_keyfile_standalone_and_with_password() {
        let dek = Dek::generate();
        let keyfile = generate_keyfile_content();

        // Standalone keyfile slot
        let solo_secret = derive_keyfile_secret(&keyfile, None);
        let solo_slot = create_key_slot_bytes(
            &dek,
            &solo_secret,
            KeySlotKind::Keyfile,
            "Pendrive Chave".into(),
        )
        .unwrap();
        let unwrapped_solo = try_unwrap_key_slot_bytes(&solo_slot, &solo_secret).unwrap();
        assert_eq!(dek.as_bytes(), unwrapped_solo.as_bytes());

        // 2FA Keyfile + Password slot
        let combo_secret = derive_keyfile_secret(&keyfile, Some("SenhaSecreta!99"));
        let mut combo_slot = create_key_slot_bytes(
            &dek,
            &combo_secret,
            KeySlotKind::Keyfile,
            "Chave + Senha".into(),
        )
        .unwrap();
        combo_slot.requires_password = true;

        let unwrapped_combo = try_unwrap_key_slot_bytes(&combo_slot, &combo_secret).unwrap();
        assert_eq!(dek.as_bytes(), unwrapped_combo.as_bytes());

        // Wrong password or standalone secret must fail on 2FA slot
        assert!(try_unwrap_key_slot_bytes(&combo_slot, &solo_secret).is_err());
        let wrong_combo = derive_keyfile_secret(&keyfile, Some("SenhaErrada"));
        assert!(try_unwrap_key_slot_bytes(&combo_slot, &wrong_combo).is_err());
    }
}
