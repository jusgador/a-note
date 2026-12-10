//! Sync over the local network, without any cloud.
//!
//! A computer running A Note is the server (`server.rs`, desktop only): it answers, over HTTPS,
//! the devices that were paired with it. A paired device is the client (`client.rs`): to the sync
//! rules in `sync.rs` the computer is one more place that keeps a copy of the vault, like a cloud
//! folder, reached through the same `RemoteFiles` trait.
//!
//! Pairing: the computer shows a code (as a QR code and as text) that carries its addresses, the
//! fingerprint of its certificate and a token that works once, for a few minutes. The device
//! accepts only that certificate from then on, and the computer keeps only a hash of the token.
//! Nothing here depends on the network being trusted.

use std::collections::BTreeMap;
use std::fs;
use std::net::IpAddr;
use std::path::PathBuf;

use base64::{
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL},
    Engine,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::crypto::{generate_random_32, sha256_hex};
use crate::dpapi;
use crate::i18n::tr;

pub mod client;
pub mod commands;
pub mod qr;
#[cfg(desktop)]
pub mod server;
#[cfg(all(test, desktop))]
mod tests;

/// Name the computer's certificate is issued to. Devices connect to the computer's address but
/// check the certificate against this name, so a change of address does not matter.
pub const TLS_NAME: &str = "a-note.lan";
/// A pairing code is this link. Opening it on a phone (from the camera, for instance) starts
/// the pairing in the app.
pub const PAIR_LINK_PREFIX: &str = "anote://pair?d=";
/// `source` of the merges that come from the local network (see `VaultNotesReloadedEvent`).
pub const SOURCE_LABEL: &str = "rede-local";
const PAIRING_VERSION: u8 = 1;
const SECRETS_FILENAME: &str = "lan_secrets.dat";

/// What the computer shows for a device to pair with it. Field names are short because all of
/// it goes into a QR code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingCode {
    pub v: u8,
    /// Name of the computer.
    pub n: String,
    /// Its addresses on the local network.
    pub a: Vec<String>,
    /// Its name on the network, for when the addresses change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<String>,
    pub p: u16,
    /// Fingerprint of its certificate (`fingerprint`).
    pub f: String,
    /// Token that pairs one device, once.
    pub t: String,
}

impl PairingCode {
    #[cfg_attr(not(desktop), allow(dead_code))]
    pub fn new(
        name: String,
        addresses: Vec<String>,
        host: Option<String>,
        port: u16,
        fingerprint: String,
        token: String,
    ) -> Self {
        Self {
            v: PAIRING_VERSION,
            n: name,
            a: addresses,
            h: host,
            p: port,
            f: fingerprint,
            t: token,
        }
    }

    #[cfg_attr(not(desktop), allow(dead_code))]
    pub fn to_link(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{}{}", PAIR_LINK_PREFIX, B64URL.encode(json))
    }

    /// Reads a code as shown by the computer: the whole link, or only what follows `d=`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || {
            tr(
                "Este não é um código de pareamento do A Note. Copie o código inteiro mostrado no computador.",
                "This is not an A Note pairing code. Copy the whole code shown on the computer.",
            )
            .to_string()
        };
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let data = compact.strip_prefix(PAIR_LINK_PREFIX).unwrap_or(&compact);
        let json = B64URL.decode(data.trim_end_matches('=')).map_err(|_| invalid())?;
        let code: PairingCode = serde_json::from_slice(&json).map_err(|_| invalid())?;
        if code.v > PAIRING_VERSION {
            return Err(tr(
                "Este código foi gerado por uma versão mais nova do A Note. Atualize o aplicativo neste aparelho.",
                "This code was made by a newer version of A Note. Update the app on this device.",
            )
            .into());
        }
        if code.p == 0 || code.f.is_empty() || code.t.is_empty() || code.a.is_empty() {
            return Err(invalid());
        }
        Ok(code)
    }
}

/// What a pairing code says about the computer it is from, shown before pairing. The name is
/// whatever the code carries, so it proves nothing by itself: the addresses are what tells a
/// code of the user's own computer from one that points somewhere else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingPreview {
    pub name: String,
    /// Where the device will look for the computer: its addresses, then its network name.
    pub addresses: Vec<String>,
    /// Those of them that are not on a local network. A code shown by A Note has none.
    pub outside_local_network: Vec<String>,
}

impl PairingCode {
    pub fn preview(&self) -> PairingPreview {
        // Only what parses as an address is ever tried (`client::candidates`)
        let ips: Vec<IpAddr> = self.a.iter().filter_map(|a| a.parse().ok()).collect();
        let host = self.h.as_deref().filter(|h| !h.is_empty());
        let mut outside: Vec<String> = ips
            .iter()
            .filter(|ip| !is_local_address(ip))
            .map(IpAddr::to_string)
            .collect();
        outside.extend(host.filter(|h| !is_local_name(h)).map(str::to_string));
        let mut addresses: Vec<String> = ips.iter().map(IpAddr::to_string).collect();
        addresses.extend(host.map(str::to_string));
        PairingPreview {
            name: self.n.clone(),
            addresses,
            outside_local_network: outside,
        }
    }
}

/// Whether an address belongs to a local network: the private ranges of home and office
/// networks, the link-local ones, this very device, and the range carriers and VPNs hand out
/// (100.64.0.0/10), which is not reachable from the internet either.
pub fn is_local_address(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_link_local() || v4.is_loopback() || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_address(&IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
    }
}

/// Whether a network name is one only a local network answers for: `name.local`, which is what
/// A Note writes in a code, or a bare name with no domain.
fn is_local_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    !host.contains('.') || host.ends_with(".local")
}

/// Fingerprint of a certificate: SHA-256 of its DER, in URL-safe base64.
pub fn fingerprint(cert_der: &[u8]) -> String {
    B64URL.encode(Sha256::digest(cert_der))
}

/// What the computer keeps of a device's token.
pub fn token_digest(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

pub fn new_token() -> String {
    B64URL.encode(generate_random_32())
}

// ---------------------------------------------------------------------------
// What goes over the wire (JSON, camelCase)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub device_id: String,
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponse {
    pub name: String,
}

/// A vault kept on the computer. `id` is the one written inside `vault.snote`, the same on
/// every device.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteVault {
    pub id: String,
    pub name: String,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBlobEntry {
    pub name: String,
    pub size: u64,
}

/// Why the computer refused a request. The device turns `code` into a message in its own
/// language; `message` is the computer's own wording, kept as technical detail.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Refusal {
    pub code: String,
    #[serde(default)]
    pub message: String,
}

pub mod refusal {
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const VAULT_NOT_FOUND: &str = "vaultNotFound";
    pub const NOT_FOUND: &str = "notFound";
    /// The vault changed on the computer after the device read it.
    pub const CHANGED: &str = "changed";
    /// The computer's rules for vault files did not accept what was sent.
    pub const REJECTED: &str = "rejected";
    pub const BAD_REQUEST: &str = "badRequest";
    pub const FAILED: &str = "failed";
}

// ---------------------------------------------------------------------------
// Secrets: the computer's certificate key, and the tokens of the computers paired with
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Secrets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    server_cert_der_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    server_key_der_b64: Option<String>,
    /// By `LanPeer::id`.
    #[serde(default)]
    peer_tokens: BTreeMap<String, String>,
}

fn secrets_path() -> PathBuf {
    crate::paths::app_config_dir().join(SECRETS_FILENAME)
}

/// `Err` when the file is there but cannot be read: writing a new one over it would throw away
/// the certificate every paired device trusts.
fn load_secrets() -> Result<Secrets, String> {
    let unreadable = || {
        tr(
            "Não foi possível ler as chaves da rede local deste aparelho.",
            "Could not read this device's local network keys.",
        )
        .to_string()
    };
    let encoded = match fs::read_to_string(secrets_path()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Secrets::default()),
        Err(_) => return Err(unreadable()),
    };
    let raw = dpapi::unprotect_bytes_b64(&encoded).map_err(|_| unreadable())?;
    serde_json::from_slice(&raw).map_err(|_| unreadable())
}

fn save_secrets(secrets: &Secrets) -> Result<(), String> {
    // Unit tests must never touch the real keys of whoever runs them.
    if cfg!(test) {
        return Ok(());
    }
    let path = secrets_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec(secrets).map_err(|e| e.to_string())?;
    let protected = dpapi::protect_bytes_b64(&json)?;
    crate::vault::atomic_write(&path, protected.as_bytes()).map_err(|e| e.to_string())
}

pub fn peer_token(peer_id: &str) -> Option<String> {
    load_secrets().ok()?.peer_tokens.get(peer_id).cloned()
}

pub fn store_peer_token(peer_id: &str, token: &str) -> Result<(), String> {
    let mut secrets = load_secrets()?;
    secrets.peer_tokens.insert(peer_id.to_string(), token.to_string());
    save_secrets(&secrets)
}

pub fn forget_peer_token(peer_id: &str) {
    if let Ok(mut secrets) = load_secrets() {
        if secrets.peer_tokens.remove(peer_id).is_some() {
            let _ = save_secrets(&secrets);
        }
    }
}

/// The computer's certificate and its private key, both in DER.
#[cfg_attr(not(desktop), allow(dead_code))]
#[derive(Clone)]
pub struct Identity {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

/// This computer's identity, created the first time it is needed. It never changes afterwards:
/// it is what paired devices recognize the computer by.
#[cfg(desktop)]
pub fn server_identity() -> Result<Identity, String> {
    let mut secrets = load_secrets()?;
    let stored = secrets
        .server_cert_der_b64
        .as_deref()
        .zip(secrets.server_key_der_b64.as_deref())
        .and_then(|(cert, key)| Some((B64.decode(cert).ok()?, B64.decode(key).ok()?)));
    if let Some((cert_der, key_der)) = stored {
        return Ok(Identity { cert_der, key_der });
    }
    let identity = server::new_identity()?;
    secrets.server_cert_der_b64 = Some(B64.encode(&identity.cert_der));
    secrets.server_key_der_b64 = Some(B64.encode(&identity.key_der));
    save_secrets(&secrets)?;
    Ok(identity)
}

/// The fingerprint of this computer's certificate, if it already has one.
#[cfg(desktop)]
pub fn own_fingerprint() -> Option<String> {
    let secrets = load_secrets().ok()?;
    let cert = B64.decode(secrets.server_cert_der_b64?).ok()?;
    Some(fingerprint(&cert))
}

#[cfg(not(desktop))]
pub fn own_fingerprint() -> Option<String> {
    let _ = B64;
    None
}

/// `text` as a QR code: one string per row, '1' for a dark module. Lowest error correction, to
/// keep the code coarse enough to read from a screen at arm's length.
#[cfg(desktop)]
pub fn qr_rows(text: &str) -> Result<Vec<String>, String> {
    let qr = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::L)
        .map_err(|e| e.to_string())?;
    Ok(qr
        .to_colors()
        .chunks(qr.width())
        .map(|row| {
            row.iter()
                .map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' })
                .collect()
        })
        .collect())
}

/// What the app keeps running for the local network while it is open.
#[derive(Default)]
pub struct LanRuntime {
    #[cfg(desktop)]
    pub(crate) server: tokio::sync::Mutex<Option<server::Running>>,
    #[cfg(desktop)]
    pub(crate) pairing: std::sync::Arc<server::Pairing>,
    /// Why the server is not running although it is enabled.
    #[cfg(desktop)]
    pub(crate) server_error: std::sync::Mutex<Option<String>>,
}

/// This device's addresses on the local network, the one used to reach the internet first.
/// No packet is sent: connecting a UDP socket only asks the system which interface it would use.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn local_addresses() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for probe in ["8.8.8.8:9", "192.168.255.254:9", "10.255.255.254:9", "172.31.255.254:9"] {
        let ip = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|socket| {
                socket.connect(probe)?;
                socket.local_addr()
            })
            .map(|addr| addr.ip());
        if let Ok(ip) = ip {
            let text = ip.to_string();
            if !ip.is_loopback() && !ip.is_unspecified() && !found.contains(&text) {
                found.push(text);
            }
        }
    }
    found
}
