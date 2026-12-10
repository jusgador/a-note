//! The computer's side of the local network sync: an HTTPS server that answers paired devices.
//!
//! A device sees each vault of this computer as a folder holding `vault.snote` and `blobs/`.
//! What a device sends is never trusted for being paired:
//! - with the vault unlocked, its `vault.snote` is merged note by note by the same code that
//!   merges a cloud copy, and each attachment is checked with the vault's key before it is kept;
//! - with the vault locked nothing can be checked, so the file only takes the place of ours if
//!   ours is still the one the device read (it merged on top of it), and attachments are only
//!   added, never replaced or removed.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

use super::{
    new_token, refusal, token_digest, Identity, PairRequest, PairResponse, Refusal,
    RemoteBlobEntry, RemoteVault, SOURCE_LABEL, TLS_NAME,
};
use crate::cloud::{is_safe_blob_filename, list_local_blobs};
use crate::crypto::{sha256_hex, BLOB_MAGIC};
use crate::models::{
    peek_vault_format, LanDevice, SyncMergeReport, VaultFileEnvelope, VaultFormat,
};
use crate::vault::{atomic_write, VaultManager, BLOBS_DIRNAME, VAULT_FILENAME};

/// Largest file a paired device may send: an attachment, held in memory while it is checked.
const MAX_BODY_BYTES: usize = 256 * 1024 * 1024;
/// All that is read from anyone else: enough for a pairing request.
const MAX_UNPAIRED_BODY_BYTES: usize = 4096;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the body of a request may take to arrive. A paired device gets what it allows itself
/// for a whole transfer (`TRANSFER_TIMEOUT` in client.rs); anyone else only sends a pairing
/// request, a few hundred bytes.
const BODY_TIMEOUT: Duration = Duration::from_secs(300);
const UNPAIRED_BODY_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections served at once, in all and from one address. A device syncing a vault keeps one
/// or two open; past these numbers a new connection is closed as it arrives, so that whoever is
/// on the network cannot take every socket and task of the app, nor one address the place of
/// all the others.
pub(super) const MAX_CONNECTIONS: usize = 64;
pub(super) const MAX_CONNECTIONS_PER_ADDRESS: usize = 16;
/// How long a pairing code works.
pub const PAIRING_TTL: Duration = Duration::from_secs(600);

/// What the server needs from the app around it. The app implements it over its own state; the
/// tests, over a vault manager of their own.
pub trait Host: Send + Sync + 'static {
    fn manager(&self) -> &Mutex<VaultManager>;
    /// Name this computer shows to the devices paired with it.
    fn computer_name(&self) -> String;
    /// A device's `vault.snote` was merged into an unlocked vault.
    fn merged(&self, _vault_id: &str, _report: &SyncMergeReport) {}
    /// A device's `vault.snote` took the place of the file of a vault that is open in memory.
    fn vault_file_replaced(&self, _vault_id: &str) {}
    /// A device sent an attachment this computer did not have.
    fn blob_received(&self, _vault_id: &str) {}
    fn device_paired(&self, _device: &LanDevice) {}
}

/// The pairing code on offer, if any. One at a time, used once.
#[derive(Default)]
pub struct Pairing {
    pending: Mutex<Option<(String, Instant)>>,
}

impl Pairing {
    /// Starts offering a new code and returns its token. The previous one stops working.
    pub fn offer(&self) -> String {
        let token = new_token();
        if let Ok(mut pending) = self.pending.lock() {
            *pending = Some((token_digest(&token), Instant::now() + PAIRING_TTL));
        }
        token
    }

    pub fn cancel(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = None;
        }
    }

    /// Whether `token` is the one on offer. If so it is used up.
    fn redeem(&self, token: &str) -> bool {
        let Ok(mut pending) = self.pending.lock() else {
            return false;
        };
        let valid = pending
            .as_ref()
            .is_some_and(|(digest, expires)| *digest == token_digest(token) && Instant::now() < *expires);
        if valid {
            *pending = None;
        }
        valid
    }
}

/// The connections being served, counted by the address they came from.
#[derive(Default)]
struct Connections {
    by_address: Mutex<HashMap<IpAddr, usize>>,
}

/// The place one connection holds. Dropping it gives the place back.
struct Admitted {
    connections: Arc<Connections>,
    address: IpAddr,
}

impl Connections {
    /// A place for one more connection from `address`, if there is one left.
    fn admit(self: &Arc<Self>, address: IpAddr) -> Option<Admitted> {
        let mut by_address = self.by_address.lock().ok()?;
        let total: usize = by_address.values().sum();
        let from_here = by_address.get(&address).copied().unwrap_or(0);
        if total >= MAX_CONNECTIONS || from_here >= MAX_CONNECTIONS_PER_ADDRESS {
            return None;
        }
        by_address.insert(address, from_here + 1);
        Some(Admitted {
            connections: Arc::clone(self),
            address,
        })
    }
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let Ok(mut by_address) = self.connections.by_address.lock() else {
            return;
        };
        if let Some(count) = by_address.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                by_address.remove(&self.address);
            }
        }
    }
}

pub fn new_identity() -> Result<Identity, String> {
    let failed = |e: rcgen::Error| crate::trf!("Falha ao criar o certificado da rede local: {e}", "Failed to create the local network certificate: {e}");
    let key = rcgen::KeyPair::generate().map_err(failed)?;
    let mut params = rcgen::CertificateParams::new(vec![TLS_NAME.to_string()]).map_err(failed)?;
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "A Note");
    let cert = params.self_signed(&key).map_err(failed)?;
    Ok(Identity {
        cert_der: cert.der().to_vec(),
        key_der: key.serialize_der(),
    })
}

/// The server while it runs. Dropping it stops the server.
pub struct Running {
    pub port: u16,
    stop: watch::Sender<bool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

struct Ctx {
    host: Arc<dyn Host>,
    pairing: Arc<Pairing>,
}

/// Starts answering on `port` (0 = any free port; the one taken is in the result).
pub async fn start(
    host: Arc<dyn Host>,
    pairing: Arc<Pairing>,
    identity: &Identity,
    port: u16,
) -> Result<Running, String> {
    let cert = CertificateDer::from(identity.cert_der.clone());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_der.clone()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)
    .map_err(|e| e.to_string())?;
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))
        .await
        .map_err(|e| {
            if crate::i18n::is_pt() {
                format!("Não foi possível abrir a porta {port} da rede local neste computador.\n{e}")
            } else {
                format!("Could not open the local network port {port} on this computer.\n{e}")
            }
        })?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();

    let (stop, mut stopped) = watch::channel(false);
    let ctx = Arc::new(Ctx { host, pairing });
    let connections = Arc::new(Connections::default());
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                _ = stopped.changed() => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((stream, from)) = accepted else {
                // Out of sockets, most likely: give the open connections time to end
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            // No place left: dropping the stream closes the connection, and the device tries again
            // later as it does when the computer is away
            let Some(admitted) = connections.admit(from.ip()) else {
                continue;
            };
            let acceptor = acceptor.clone();
            let ctx = Arc::clone(&ctx);
            let mut stopped = stopped.clone();
            tokio::spawn(async move {
                // Held until this connection ends, however it ends
                let _admitted = admitted;
                let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream));
                let Ok(Ok(tls)) = handshake.await else {
                    return;
                };
                let service = service_fn(move |req| serve(Arc::clone(&ctx), req));
                let connection = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADER_TIMEOUT)
                    .serve_connection(TokioIo::new(tls), service);
                tokio::select! {
                    _ = connection => {}
                    _ = stopped.changed() => {}
                }
            });
        }
    });

    Ok(Running { port, stop })
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

struct Reply {
    status: StatusCode,
    etag: Option<String>,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn json<T: serde::Serialize>(value: &T) -> Self {
        Self {
            status: StatusCode::OK,
            etag: None,
            content_type: "application/json",
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }

    fn bytes(body: Vec<u8>) -> Self {
        Self {
            status: StatusCode::OK,
            etag: None,
            content_type: "application/octet-stream",
            body,
        }
    }

    fn done() -> Self {
        Self::json(&serde_json::json!({ "ok": true }))
    }

    fn refuse(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        let refusal = Refusal {
            code: code.to_string(),
            message: message.into(),
        };
        Self {
            status,
            ..Self::json(&refusal)
        }
    }

    fn not_found() -> Self {
        Self::refuse(StatusCode::NOT_FOUND, refusal::NOT_FOUND, "")
    }

    fn failed(err: impl std::fmt::Display) -> Self {
        Self::refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            refusal::FAILED,
            err.to_string(),
        )
    }

    fn with_etag(mut self, etag: String) -> Self {
        self.etag = Some(etag);
        self
    }
}

/// What a request carries besides its body.
struct Head {
    method: Method,
    path: String,
    token: Option<String>,
    if_match: Option<String>,
    if_none_match: bool,
}

async fn serve(ctx: Arc<Ctx>, req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let header_text = |name: header::HeaderName| {
        req.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let head = Head {
        method: req.method().clone(),
        path: req.uri().path().to_string(),
        token: header_text(header::AUTHORIZATION)
            .and_then(|v| v.strip_prefix("Bearer ").map(str::to_string)),
        if_match: header_text(header::IF_MATCH),
        if_none_match: header_text(header::IF_NONE_MATCH).is_some(),
    };
    let is_head = head.method == Method::HEAD;
    let (limit, patience) = if is_paired(&ctx, head.token.as_deref()) {
        (MAX_BODY_BYTES, BODY_TIMEOUT)
    } else {
        (MAX_UNPAIRED_BODY_BYTES, UNPAIRED_BODY_TIMEOUT)
    };

    let reply = match read_body(req.into_body(), limit, patience).await {
        Ok(body) => {
            // Files and key derivations: off the threads that serve every connection
            tokio::task::spawn_blocking(move || handle(&ctx, &head, &body))
                .await
                .unwrap_or_else(Reply::failed)
        }
        Err(status) => Reply::refuse(status, refusal::BAD_REQUEST, ""),
    };

    let mut response = Response::new(Full::new(Bytes::from(if is_head {
        Vec::new()
    } else {
        reply.body
    })));
    *response.status_mut() = reply.status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(reply.content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(etag) = reply.etag.and_then(|e| HeaderValue::from_str(&e).ok()) {
        headers.insert(header::ETAG, etag);
    }
    Ok(response)
}

/// The whole body of a request, if it is no larger than `limit` and arrives within `patience`.
/// Without the wait, a connection that sent its headers and then nothing would stay open for
/// as long as the other side wished.
async fn read_body<B>(body: B, limit: usize, patience: Duration) -> Result<Bytes, StatusCode>
where
    B: Body,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    match tokio::time::timeout(patience, Limited::new(body, limit).collect()).await {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(_)) => Err(StatusCode::PAYLOAD_TOO_LARGE),
        Err(_) => Err(StatusCode::REQUEST_TIMEOUT),
    }
}

/// Whether `token` belongs to a device paired with this computer.
fn is_paired(ctx: &Ctx, token: Option<&str>) -> bool {
    let Some(token) = token else {
        return false;
    };
    let digest = token_digest(token);
    ctx.host
        .manager()
        .lock()
        .is_ok_and(|mgr| mgr.registry.lan.devices.iter().any(|d| d.token_sha256 == digest))
}

/// A vault of this computer, found by the id written inside its `vault.snote`.
struct Found {
    /// Id in this computer's list, which differs in a copy restored from a backup.
    registry_id: String,
    name: String,
    dir: PathBuf,
    encrypted: bool,
}

impl Found {
    fn vault_file(&self) -> PathBuf {
        self.dir.join(VAULT_FILENAME)
    }

    fn blobs_dir(&self) -> PathBuf {
        self.dir.join(BLOBS_DIRNAME)
    }
}

fn shared_vaults(mgr: &VaultManager) -> Vec<(String, Found)> {
    mgr.registry
        .vaults
        .iter()
        .filter_map(|entry| {
            let id = mgr.envelope_vault_id(&entry.id).ok()?;
            let found = Found {
                registry_id: entry.id.clone(),
                name: entry.name.clone(),
                dir: PathBuf::from(&entry.path),
                encrypted: entry.encrypted,
            };
            Some((id, found))
        })
        .collect()
}

/// Ids and names come from the address: only what the app itself would write is accepted.
fn is_plain_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !text.starts_with('.')
}

fn handle(ctx: &Ctx, head: &Head, body: &[u8]) -> Reply {
    let segments: Vec<&str> = head.path.trim_matches('/').split('/').collect();
    if segments.first() != Some(&"v1") || !segments.iter().all(|s| is_plain_name(s)) {
        return Reply::not_found();
    }
    let method = if head.method == Method::HEAD {
        &Method::GET
    } else {
        &head.method
    };

    // Says nothing about this computer: it is how a device checks the certificate
    if segments[1..] == ["hello"] && method == Method::GET {
        return Reply::json(&serde_json::json!({ "app": "a-note", "v": 1 }));
    }
    let Some(token) = head.token.as_deref() else {
        return Reply::refuse(StatusCode::UNAUTHORIZED, refusal::UNAUTHORIZED, "");
    };
    if segments[1..] == ["pair"] && method == Method::POST {
        return pair(ctx, token, body);
    }

    let Ok(mgr) = ctx.host.manager().lock() else {
        return Reply::failed(crate::i18n::tr("estado indisponível", "state unavailable"));
    };
    let digest = token_digest(token);
    if !mgr.registry.lan.devices.iter().any(|d| d.token_sha256 == digest) {
        return Reply::refuse(StatusCode::UNAUTHORIZED, refusal::UNAUTHORIZED, "");
    }

    let vaults = shared_vaults(&mgr);
    if segments[1..] == ["vaults"] && method == Method::GET {
        let list: Vec<RemoteVault> = vaults
            .into_iter()
            .filter(|(_, v)| v.vault_file().exists())
            .map(|(id, v)| RemoteVault {
                id,
                name: v.name,
                encrypted: v.encrypted,
            })
            .collect();
        return Reply::json(&list);
    }
    if segments.len() < 3 || segments[1] != "vaults" {
        return Reply::not_found();
    }
    let vault_id = segments[2];
    let Some((_, vault)) = vaults.into_iter().find(|(id, _)| id == vault_id) else {
        return Reply::refuse(StatusCode::NOT_FOUND, refusal::VAULT_NOT_FOUND, "");
    };

    match (method, &segments[3..]) {
        (&Method::GET, []) => Reply::json(&RemoteVault {
            id: vault_id.to_string(),
            name: vault.name,
            encrypted: vault.encrypted,
        }),
        (&Method::GET, ["vault"]) => match fs::read(vault.vault_file()) {
            Ok(bytes) => {
                let etag = sha256_hex(&bytes);
                Reply::bytes(bytes).with_etag(etag)
            }
            Err(_) => Reply::not_found(),
        },
        (&Method::PUT, ["vault"]) => put_vault(ctx, mgr, &vault, vault_id, head, body),
        (&Method::GET, ["blobs"]) => {
            let mut list: Vec<RemoteBlobEntry> = list_local_blobs(&vault.blobs_dir())
                .into_iter()
                .map(|(name, size)| RemoteBlobEntry { name, size })
                .collect();
            list.sort_by(|a, b| a.name.cmp(&b.name));
            Reply::json(&list)
        }
        (m, ["blobs", name]) if is_safe_blob_filename(name) => {
            let path = vault.blobs_dir().join(name);
            let hash = name.trim_end_matches(".sblob");
            // Decrypting an attachment to check it takes a while: not while holding the lock
            // every other part of the app waits on
            let policy = mgr.blob_sync_policy(&vault.registry_id).ok();
            drop(mgr);
            match *m {
                Method::GET => fs::read(&path).map(Reply::bytes).unwrap_or_else(|_| Reply::not_found()),
                Method::PUT => {
                    let kept = match &policy {
                        Some(policy) if policy.dead.contains(hash) => return Reply::done(),
                        Some(policy) => {
                            let ours_is_good =
                                fs::read(&path).is_ok_and(|ours| policy.is_valid(hash, &ours));
                            if ours_is_good {
                                return Reply::done();
                            }
                            policy.accept_download(hash, body.to_vec())
                        }
                        // Locked: only fill a gap, with something that at least looks right
                        None if path.exists() => return Reply::done(),
                        None => (!vault.encrypted || body.starts_with(BLOB_MAGIC))
                            .then(|| body.to_vec()),
                    };
                    let Some(bytes) = kept else {
                        return Reply::refuse(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            refusal::REJECTED,
                            "attachment does not match this vault",
                        );
                    };
                    match write_blob(&path, &bytes) {
                        Ok(()) => {
                            ctx.host.blob_received(&vault.registry_id);
                            Reply::done()
                        }
                        Err(e) => Reply::failed(e),
                    }
                }
                Method::DELETE => {
                    // Only what this computer itself knows to belong to a deleted note
                    let dead = policy.is_some_and(|p| p.dead.contains(hash));
                    if dead && fs::remove_file(&path).is_ok() {
                        Reply::done()
                    } else {
                        Reply::not_found()
                    }
                }
                _ => Reply::not_found(),
            }
        }
        _ => Reply::not_found(),
    }
}

fn pair(ctx: &Ctx, token: &str, body: &[u8]) -> Reply {
    let Ok(request) = serde_json::from_slice::<PairRequest>(body) else {
        return Reply::refuse(StatusCode::BAD_REQUEST, refusal::BAD_REQUEST, "");
    };
    let id: String = request.device_id.chars().take(64).collect();
    let name: String = request.device_name.chars().take(80).collect();
    if id.trim().is_empty() {
        return Reply::refuse(StatusCode::BAD_REQUEST, refusal::BAD_REQUEST, "");
    }
    if !ctx.pairing.redeem(token) {
        return Reply::refuse(StatusCode::UNAUTHORIZED, refusal::UNAUTHORIZED, "");
    }
    let device = LanDevice {
        id,
        name: if name.trim().is_empty() { "?".into() } else { name },
        token_sha256: token_digest(token),
        paired_at: chrono::Utc::now().to_rfc3339(),
    };
    {
        let Ok(mut mgr) = ctx.host.manager().lock() else {
            return Reply::failed(crate::i18n::tr("estado indisponível", "state unavailable"));
        };
        // Pairing again replaces the device's earlier token
        mgr.registry.lan.devices.retain(|d| d.id != device.id);
        mgr.registry.lan.devices.push(device.clone());
        if let Err(e) = mgr.save_registry() {
            return Reply::failed(e);
        }
    }
    ctx.host.device_paired(&device);
    Reply::json(&PairResponse {
        name: ctx.host.computer_name(),
    })
}

fn put_vault(
    ctx: &Ctx,
    mut mgr: std::sync::MutexGuard<'_, VaultManager>,
    vault: &Found,
    vault_id: &str,
    head: &Head,
    body: &[u8],
) -> Reply {
    let rejected =
        |why: &str| Reply::refuse(StatusCode::UNPROCESSABLE_ENTITY, refusal::REJECTED, why);
    match peek_vault_format(body) {
        VaultFormat::Supported => {}
        VaultFormat::TooNew => {
            return rejected(crate::i18n::tr(
                "O A Note do computador é mais antigo que o deste aparelho. Atualize-o no computador.",
                "A Note on the computer is older than on this device. Update it on the computer.",
            ))
        }
        VaultFormat::NotAVault => return rejected("not a vault file"),
    }
    let Ok(sent) = serde_json::from_slice::<VaultFileEnvelope>(body) else {
        return rejected("not a vault file");
    };
    if sent.vault_id != vault_id {
        return rejected("another vault");
    }

    let open_in_memory = mgr.unlocked_is_encrypted(&vault.registry_id);
    // An open vault that a device has just encrypted cannot merge the encrypted copy (it has no
    // key yet). It is handled like a locked one: the file takes the place of ours, and the app
    // then locks the vault and asks for the password.
    let becomes_encrypted = open_in_memory == Some(false) && sent.encrypted;

    if open_in_memory.is_some() && !becomes_encrypted {
        return match mgr.merge_remote_envelope_bytes(&vault.registry_id, body, SOURCE_LABEL, false) {
            Ok(outcome) => {
                drop(mgr);
                ctx.host.merged(&vault.registry_id, &outcome.report);
                Reply::done()
            }
            Err(e) => rejected(&e.to_string()),
        };
    }

    if vault.encrypted && !sent.encrypted {
        return rejected("unencrypted copy of an encrypted vault");
    }
    let file = vault.vault_file();
    let ours = fs::read(&file).ok().map(|bytes| sha256_hex(&bytes));
    let still_what_the_device_read = match (&ours, &head.if_match) {
        (Some(ours), Some(seen)) => ours == seen,
        (None, _) => head.if_none_match,
        (Some(_), None) => false,
    };
    if !still_what_the_device_read {
        return Reply::refuse(StatusCode::PRECONDITION_FAILED, refusal::CHANGED, "");
    }
    if let Err(e) = atomic_write(&file, body) {
        return Reply::failed(e);
    }
    if sent.encrypted && !vault.encrypted && open_in_memory.is_none() {
        if let Some(entry) = mgr.registry.vaults.iter_mut().find(|v| v.id == vault.registry_id) {
            entry.encrypted = true;
        }
        let _ = mgr.save_registry();
    }
    drop(mgr);
    if open_in_memory.is_some() {
        ctx.host.vault_file_replaced(&vault.registry_id);
    }
    Reply::done().with_etag(sha256_hex(body))
}

fn write_blob(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Temporary name without `.sblob`, so a half-written file is never taken for an attachment
    let tmp = path.with_extension("lan-tmp");
    let written = fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    /// A body whose sender went quiet after the headers.
    struct Silent;

    impl Body for Silent {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
            Poll::Pending
        }
    }

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn a_body_is_read_whole_or_refused_for_its_size_or_its_delay() {
        run(async {
            let patience = Duration::from_millis(50);
            let whole = read_body(Full::new(Bytes::from_static(b"12345")), 5, patience).await;
            assert_eq!(whole.unwrap(), Bytes::from_static(b"12345"));

            let too_large = read_body(Full::new(Bytes::from_static(b"123456")), 5, patience).await;
            assert_eq!(too_large.unwrap_err(), StatusCode::PAYLOAD_TOO_LARGE);

            let started = Instant::now();
            let too_slow = read_body(Silent, 5, patience).await;
            assert_eq!(too_slow.unwrap_err(), StatusCode::REQUEST_TIMEOUT);
            assert!(started.elapsed() < Duration::from_secs(5));
        });
    }

    #[test]
    fn connections_are_counted_in_all_and_by_address() {
        let connections = Arc::new(Connections::default());
        let address = |n: usize| IpAddr::from([10, 0, (n / 250) as u8, (n % 250) as u8]);

        // One address fills its own share and no more
        let mut held: Vec<Admitted> = (0..MAX_CONNECTIONS_PER_ADDRESS)
            .map(|_| connections.admit(address(1)).expect("within the share of one address"))
            .collect();
        assert!(connections.admit(address(1)).is_none());
        // ...which leaves room for the others, up to the total
        let others = MAX_CONNECTIONS - MAX_CONNECTIONS_PER_ADDRESS;
        held.extend((0..others).map(|n| connections.admit(address(100 + n)).expect("within the total")));
        assert!(connections.admit(address(2)).is_none());

        // A connection that ends gives its place back, to its address and to the total
        held.pop();
        assert!(connections.admit(address(2)).is_some());
        held.clear();
        assert!(connections.by_address.lock().unwrap().is_empty());
        assert!(connections.admit(address(1)).is_some());
    }
}
