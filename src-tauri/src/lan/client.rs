//! The device's side of the local network sync: finds the paired computer, checks that it is
//! the same one (by its certificate) and exchanges the vault's files with it.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::{header, Client, RequestBuilder, Response, StatusCode};

use super::{
    fingerprint, refusal, PairRequest, PairResponse, PairingCode, Refusal, RemoteBlobEntry,
    RemoteVault, TLS_NAME,
};
use crate::cloud::{is_safe_blob_filename, RemoteBlob, RemoteFiles};
use crate::i18n::is_pt;
use crate::models::LanPeer;
use crate::vault::{BLOBS_DIRNAME, VAULT_FILENAME};

/// How long to wait for the computer to accept a connection. On the same network it answers
/// in milliseconds; away from it, nothing answers and this is all the wait there is.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(2000);
/// For the whole first exchange (connection, TLS and the answer to "hello").
const HELLO_TIMEOUT: Duration = Duration::from_millis(4000);
const LOOKUP_TIMEOUT: Duration = Duration::from_millis(1500);
/// How many addresses are tried for one computer.
const MAX_CANDIDATES: usize = 3;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);

const VAULT_ID: &str = "vault";
const BLOBS_ID: &str = "blobs";
const BLOB_ID_PREFIX: &str = "blob:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanError {
    /// Nothing answered at the computer's addresses: this device is on another network, or
    /// A Note is closed there. Expected, not a failure.
    Unreachable,
    Failed(String),
}

impl LanError {
    pub fn message(&self, peer_name: &str) -> String {
        match self {
            LanError::Failed(msg) => msg.clone(),
            LanError::Unreachable if is_pt() => format!(
                "O computador \"{peer_name}\" não foi encontrado nesta rede. Confira se o A Note está aberto nele e se os dois estão na mesma rede."
            ),
            LanError::Unreachable => format!(
                "The computer \"{peer_name}\" was not found on this network. Check that A Note is open on it and that both are on the same network."
            ),
        }
    }
}

fn with_detail(message: String, detail: &str) -> String {
    let detail = detail.trim();
    if detail.is_empty() {
        message
    } else {
        format!("{message}\n{detail}")
    }
}

fn error_chain(err: &reqwest::Error) -> String {
    use std::error::Error;
    let mut detail = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        detail.push_str(" | ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    detail
}

/// A client that accepts one certificate only, and reaches the computer at `addr` whatever
/// name that certificate carries.
fn pinned_client(cert_der: &[u8], addr: SocketAddr) -> Result<Client, String> {
    let cert = reqwest::Certificate::from_der(cert_der).map_err(|e| e.to_string())?;
    Client::builder()
        .tls_built_in_root_certs(false)
        .add_root_certificate(cert)
        .https_only(true)
        .resolve(TLS_NAME, addr)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TRANSFER_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())
}

fn base_url(port: u16) -> String {
    format!("https://{}:{}/v1", TLS_NAME, port)
}

/// Where the computer may be: its known addresses first, then whatever its network name
/// resolves to now.
async fn candidates(addresses: &[String], host: Option<&str>, port: u16) -> Vec<SocketAddr> {
    let mut list: Vec<SocketAddr> = addresses
        .iter()
        .filter_map(|a| a.parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, port))
        .collect();
    if let Some(host) = host.filter(|h| !h.is_empty()) {
        let lookup = tokio::time::timeout(LOOKUP_TIMEOUT, tokio::net::lookup_host((host, port)));
        if let Ok(Ok(found)) = lookup.await {
            for addr in found {
                if !list.contains(&addr) {
                    list.push(addr);
                }
            }
        }
    }
    list.truncate(MAX_CANDIDATES);
    list
}

/// A connection to the paired computer that already answered once.
pub struct Reached {
    http: Client,
    base: String,
    token: String,
    peer_name: String,
    /// The address that answered.
    pub address: String,
}

/// Finds the computer among its possible addresses. Only a computer holding the paired
/// certificate's key can answer, so a stranger at the same address counts as "not found".
pub async fn reach(peer: &LanPeer, token: &str) -> Result<Reached, LanError> {
    let cert_der = B64
        .decode(&peer.cert_der_b64)
        .map_err(|e| LanError::Failed(e.to_string()))?;
    let base = base_url(peer.port);
    for addr in candidates(&peer.addresses, peer.host.as_deref(), peer.port).await {
        let http = pinned_client(&cert_der, addr).map_err(LanError::Failed)?;
        let hello = http.get(format!("{base}/hello")).timeout(HELLO_TIMEOUT);
        let answered = hello.send().await;
        if answered.is_ok_and(|r| r.status().is_success()) {
            return Ok(Reached {
                http,
                base,
                token: token.to_string(),
                peer_name: peer.name.clone(),
                address: addr.ip().to_string(),
            });
        }
    }
    Err(LanError::Unreachable)
}

impl Reached {
    fn dropped(&self, err: &reqwest::Error) -> String {
        let p = &self.peer_name;
        let message = if is_pt() {
            format!("A conexão com o computador \"{p}\" caiu durante a sincronização. Suas notas neste aparelho estão intactas. Tente de novo.")
        } else {
            format!("The connection to the computer \"{p}\" dropped during the sync. Your notes on this device are intact. Try again.")
        };
        with_detail(message, &error_chain(err))
    }

    async fn refused(&self, resp: Response) -> String {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let refusal: Refusal = serde_json::from_str(&body).unwrap_or(Refusal {
            code: String::new(),
            message: body.chars().take(300).collect(),
        });
        let p = &self.peer_name;
        let pt = is_pt();
        let message = match refusal.code.as_str() {
            refusal::UNAUTHORIZED if pt => format!("O computador \"{p}\" não reconhece mais este aparelho. Pareie de novo em Configurações > Contas e aparelhos > Rede local."),
            refusal::UNAUTHORIZED => format!("The computer \"{p}\" no longer recognizes this device. Pair again under Settings > Accounts & devices > Local network."),
            refusal::VAULT_NOT_FOUND if pt => format!("Este cofre não está no computador \"{p}\". Suas notas neste aparelho estão intactas."),
            refusal::VAULT_NOT_FOUND => format!("This vault is not on the computer \"{p}\". Your notes on this device are intact."),
            refusal::CHANGED if pt => format!("O cofre mudou no computador \"{p}\" durante a sincronização. Nada se perdeu; a próxima sincronização junta as duas versões."),
            refusal::CHANGED => format!("The vault changed on the computer \"{p}\" during the sync. Nothing was lost; the next sync merges both versions."),
            refusal::REJECTED if pt => format!("O computador \"{p}\" não aceitou os dados deste aparelho. Suas notas aqui estão intactas. Veja o detalhe técnico."),
            refusal::REJECTED => format!("The computer \"{p}\" did not accept this device's data. Your notes here are intact. See the technical detail."),
            _ if pt => format!("O computador \"{p}\" recusou o pedido. Suas notas neste aparelho estão intactas. Tente de novo."),
            _ => format!("The computer \"{p}\" refused the request. Your notes on this device are intact. Try again."),
        };
        with_detail(message, &format!("HTTP {}: {}", status.as_u16(), refusal.message))
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, String> {
        let resp = request
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| self.dropped(&e))?;
        if resp.status().is_success() {
            Ok(resp)
        } else {
            Err(self.refused(resp).await)
        }
    }

    /// Like `send`, but a "not found" answer is `None` instead of an error.
    async fn send_optional(&self, request: RequestBuilder) -> Result<Option<Response>, String> {
        let resp = request
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| self.dropped(&e))?;
        if resp.status() == StatusCode::NOT_FOUND {
            Ok(None)
        } else if resp.status().is_success() {
            Ok(Some(resp))
        } else {
            Err(self.refused(resp).await)
        }
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, resp: Response) -> Result<T, String> {
        resp.json::<T>().await.map_err(|e| self.dropped(&e))
    }

    /// The vaults kept on the computer.
    pub async fn list_vaults(&self) -> Result<Vec<RemoteVault>, String> {
        let resp = self.send(self.http.get(format!("{}/vaults", self.base))).await?;
        self.json(resp).await
    }

    /// One vault of the computer, or `None` if it is not there.
    pub async fn vault(&self, vault_id: &str) -> Result<Option<RemoteVault>, String> {
        let url = format!("{}/vaults/{}", self.base, vault_id);
        match self.send_optional(self.http.get(url)).await? {
            Some(resp) => Ok(Some(self.json(resp).await?)),
            None => Ok(None),
        }
    }

    /// The files of one vault of the computer, for the sync rules.
    pub fn files(self, vault_id: &str) -> LanFiles {
        LanFiles {
            vault_url: format!("{}/vaults/{}", self.base, vault_id),
            link: self,
            seen_vault: Mutex::new(None),
        }
    }
}

/// Pairs this device with the computer that showed `code`. The certificate that answers must be
/// the one the code announces; only then is the token sent.
pub async fn pair(
    code: &PairingCode,
    device_id: &str,
    device_name: &str,
) -> Result<(LanPeer, String), LanError> {
    let request = PairRequest {
        device_id: device_id.to_string(),
        device_name: device_name.to_string(),
    };
    let base = base_url(code.p);
    for addr in candidates(&code.a, code.h.as_deref(), code.p).await {
        // The certificate is not known yet, only its fingerprint: read it without trusting it,
        // on a request that carries nothing secret.
        let probe = Client::builder()
            .danger_accept_invalid_certs(true)
            .tls_info(true)
            .https_only(true)
            .resolve(TLS_NAME, addr)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(HELLO_TIMEOUT)
            .build()
            .map_err(|e| LanError::Failed(e.to_string()))?;
        let Ok(resp) = probe.get(format!("{base}/hello")).send().await else {
            continue;
        };
        let cert_der = resp
            .extensions()
            .get::<reqwest::tls::TlsInfo>()
            .and_then(|info| info.peer_certificate())
            .map(|der| der.to_vec());
        let Some(cert_der) = cert_der.filter(|der| fingerprint(der) == code.f) else {
            return Err(LanError::Failed(
                crate::i18n::tr(
                    "Quem respondeu no endereço do código não é o computador que o gerou. Nada foi pareado. Confira a rede e gere um código novo.",
                    "What answered at the code's address is not the computer that made it. Nothing was paired. Check the network and make a new code.",
                )
                .into(),
            ));
        };

        let http = pinned_client(&cert_der, addr).map_err(LanError::Failed)?;
        let link = Reached {
            http,
            base: base.clone(),
            token: code.t.clone(),
            peer_name: code.n.clone(),
            address: addr.ip().to_string(),
        };
        let resp = link
            .http
            .post(format!("{base}/pair"))
            .bearer_auth(&code.t)
            .json(&request)
            .send()
            .await
            .map_err(|e| LanError::Failed(link.dropped(&e)))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(LanError::Failed(
                crate::i18n::tr(
                    "Este código já foi usado ou venceu. Gere um código novo no computador.",
                    "This code was already used or has expired. Make a new code on the computer.",
                )
                .into(),
            ));
        }
        if !resp.status().is_success() {
            return Err(LanError::Failed(link.refused(resp).await));
        }
        let answer: PairResponse = link.json(resp).await.map_err(LanError::Failed)?;

        let mut addresses = vec![link.address.clone()];
        addresses.extend(code.a.iter().filter(|a| **a != link.address).cloned());
        let peer = LanPeer {
            id: code.f.clone(),
            name: answer.name,
            addresses,
            host: code.h.clone(),
            port: code.p,
            cert_der_b64: B64.encode(&cert_der),
            paired_at: chrono::Utc::now().to_rfc3339(),
        };
        return Ok((peer, code.t.clone()));
    }
    Err(LanError::Unreachable)
}

/// One vault on the paired computer, seen as a folder with `vault.snote` and `blobs/`.
pub struct LanFiles {
    link: Reached,
    vault_url: String,
    /// Version of the computer's `vault.snote` this device last read. Sent back with ours, so
    /// the computer can tell whether its file changed in between.
    seen_vault: Mutex<Option<String>>,
}

impl LanFiles {
    fn blob_url(&self, name: &str) -> Result<String, String> {
        if !is_safe_blob_filename(name) {
            return Err(crate::trf!("Nome de anexo inválido: {name}", "Invalid attachment name: {name}"));
        }
        Ok(format!("{}/blobs/{}", self.vault_url, name))
    }
}

impl RemoteFiles for LanFiles {
    fn place(&self) -> String {
        self.link.peer_name.clone()
    }

    fn folder_not_found(&self) -> String {
        let p = &self.link.peer_name;
        if is_pt() {
            format!("Este cofre não está mais no computador \"{p}\". Suas notas neste aparelho estão intactas. Em Configurações > Sincronização, deixe de sincronizar com ele ou traga o cofre de volta para lá.")
        } else {
            format!("This vault is no longer on the computer \"{p}\". Your notes on this device are intact. Under Settings > Sync, stop syncing with it or put the vault back there.")
        }
    }

    async fn folder_name(&self, _folder_id: &str) -> Result<Option<String>, String> {
        let resp = self.link.send_optional(self.link.http.get(&self.vault_url)).await?;
        match resp {
            Some(resp) => Ok(Some(self.link.json::<RemoteVault>(resp).await?.name)),
            None => Ok(None),
        }
    }

    async fn find_file(&self, _folder_id: &str, name: &str) -> Result<Option<String>, String> {
        if name != VAULT_FILENAME {
            return Ok(None);
        }
        let url = format!("{}/vault", self.vault_url);
        let found = self.link.send_optional(self.link.http.head(url)).await?;
        Ok(found.map(|_| VAULT_ID.to_string()))
    }

    async fn find_folder(&self, _parent_id: &str, name: &str) -> Result<Option<String>, String> {
        Ok((name == BLOBS_DIRNAME).then(|| BLOBS_ID.to_string()))
    }

    async fn create_folder(&self, _parent_id: &str, _name: &str) -> Result<String, String> {
        Ok(BLOBS_ID.to_string())
    }

    async fn list_blobs(&self, _folder_id: &str) -> Result<HashMap<String, Vec<RemoteBlob>>, String> {
        let url = format!("{}/blobs", self.vault_url);
        let resp = self.link.send(self.link.http.get(url)).await?;
        let entries: Vec<RemoteBlobEntry> = self.link.json(resp).await?;
        Ok(entries
            .into_iter()
            .filter(|e| is_safe_blob_filename(&e.name))
            .map(|e| {
                let blob = RemoteBlob {
                    id: format!("{BLOB_ID_PREFIX}{}", e.name),
                    size: Some(e.size),
                };
                (e.name, vec![blob])
            })
            .collect())
    }

    async fn upload(
        &self,
        _folder_id: &str,
        _existing_id: Option<&str>,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String> {
        if name != VAULT_FILENAME {
            let url = self.blob_url(name)?;
            self.link.send(self.link.http.put(url).body(bytes)).await?;
            return Ok(format!("{BLOB_ID_PREFIX}{name}"));
        }
        let seen = self.seen_vault.lock().map_err(|e| e.to_string())?.clone();
        let request = self.link.http.put(format!("{}/vault", self.vault_url));
        let request = match seen {
            Some(etag) => request.header(header::IF_MATCH, etag),
            None => request.header(header::IF_NONE_MATCH, "*"),
        };
        self.link.send(request.body(bytes)).await?;
        Ok(VAULT_ID.to_string())
    }

    async fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        let is_vault = id == VAULT_ID;
        let url = match id.strip_prefix(BLOB_ID_PREFIX) {
            Some(name) => self.blob_url(name)?,
            None if is_vault => format!("{}/vault", self.vault_url),
            None => return Err(crate::trf!("Arquivo desconhecido: {id}", "Unknown file: {id}")),
        };
        let resp = self.link.send(self.link.http.get(url)).await?;
        let etag = resp
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = resp.bytes().await.map_err(|e| self.link.dropped(&e))?;
        if is_vault {
            *self.seen_vault.lock().map_err(|e| e.to_string())? = etag;
        }
        Ok(bytes.to_vec())
    }

    async fn delete(&self, id: &str) -> Result<bool, String> {
        // The computer's `vault.snote` is never deleted, only replaced: it is that computer's
        // own vault, not a spare copy, and it keeps no version history to clean.
        let Some(name) = id.strip_prefix(BLOB_ID_PREFIX) else {
            return Ok(true);
        };
        let url = self.blob_url(name)?;
        Ok(self.link.send_optional(self.link.http.delete(url)).await?.is_some())
    }
}
