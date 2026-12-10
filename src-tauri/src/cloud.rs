use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::cloud_errors::{self, provider_name, Target};
use crate::crypto::generate_random_32;
use crate::dpapi;
use crate::i18n::{is_pt, tr};
use crate::models::{
    CloudAccountStatus, CloudFolderInfo, CloudProvider, CloudSyncConfig, OAuthClientSettings,
    VaultToReattach,
};
use crate::models::{VaultFileEnvelope, VaultFormat};
use crate::vault::{BlobSyncPolicy, BLOBS_DIRNAME, VAULT_FILENAME};

const CLOUD_TOKENS_FILENAME: &str = "cloud_tokens.dat";
const APP_CLOUD_ROOT_FOLDER: &str = "A Note";

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const GOOGLE_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v2/userinfo";
const GOOGLE_DRIVE_API: &str = "https://www.googleapis.com/drive/v3";
const GOOGLE_DRIVE_UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3";

const MS_AUTH_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const MS_TOKEN_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
const MS_GRAPH_API: &str = "https://graph.microsoft.com/v1.0";

const GOOGLE: CloudProvider = CloudProvider::GoogleDrive;
const ONEDRIVE: CloudProvider = CloudProvider::OneDrive;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuthTokenRecord {
    access_token: String,
    refresh_token: Option<String>,
    expires_at_epoch: u64,
    account_email: Option<String>,
    account_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CloudTokenStore {
    google_drive: Option<OAuthTokenRecord>,
    onedrive: Option<OAuthTokenRecord>,
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn token_store_path() -> PathBuf {
    crate::paths::app_config_dir().join(CLOUD_TOKENS_FILENAME)
}

fn load_token_store() -> CloudTokenStore {
    let path = token_store_path();
    let Ok(encoded) = fs::read_to_string(path) else {
        return CloudTokenStore::default();
    };
    let Ok(raw) = dpapi::unprotect_bytes_b64(&encoded) else {
        return CloudTokenStore::default();
    };
    let Ok(store) = serde_json::from_slice::<CloudTokenStore>(&raw) else {
        return CloudTokenStore::default();
    };
    // Android up to v0.2.5 kept the tokens in plain base64: seal them now. If that fails they
    // stay as they were and the next read tries again.
    if dpapi::needs_reprotect(&encoded) {
        let _ = save_token_store(&store);
    }
    store
}

fn save_token_store(store: &CloudTokenStore) -> Result<(), String> {
    let path = token_store_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec(store).map_err(|e| e.to_string())?;
    let protected = dpapi::protect_bytes_b64(&json)?;
    // A cut file would read as "no account connected"
    crate::vault::atomic_write(&path, protected.as_bytes()).map_err(|e| e.to_string())
}

fn effective_google_client(oauth: &OAuthClientSettings) -> (String, String) {
    let id = if !oauth.google_client_id.trim().is_empty() {
        oauth.google_client_id.trim().to_string()
    } else {
        option_env!("ANOTE_GDRIVE_CLIENT_ID")
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let secret = if !oauth.google_client_secret.trim().is_empty() {
        oauth.google_client_secret.trim().to_string()
    } else {
        option_env!("ANOTE_GDRIVE_CLIENT_SECRET")
            .unwrap_or("")
            .trim()
            .to_string()
    };
    (id, secret)
}

fn effective_onedrive_client_id(oauth: &OAuthClientSettings) -> String {
    if !oauth.onedrive_client_id.trim().is_empty() {
        oauth.onedrive_client_id.trim().to_string()
    } else {
        option_env!("ANOTE_ONEDRIVE_CLIENT_ID")
            .unwrap_or("")
            .trim()
            .to_string()
    }
}

pub fn get_account_statuses(oauth: &OAuthClientSettings) -> Vec<CloudAccountStatus> {
    let store = load_token_store();
    let (g_id, _) = effective_google_client(oauth);
    let m_id = effective_onedrive_client_id(oauth);

    vec![
        CloudAccountStatus {
            provider: CloudProvider::GoogleDrive,
            connected: store.google_drive.is_some(),
            account_email: store
                .google_drive
                .as_ref()
                .and_then(|r| r.account_email.clone()),
            account_name: store
                .google_drive
                .as_ref()
                .and_then(|r| r.account_name.clone()),
            has_client_id: !g_id.is_empty(),
        },
        CloudAccountStatus {
            provider: CloudProvider::OneDrive,
            connected: store.onedrive.is_some(),
            account_email: store
                .onedrive
                .as_ref()
                .and_then(|r| r.account_email.clone()),
            account_name: store.onedrive.as_ref().and_then(|r| r.account_name.clone()),
            has_client_id: !m_id.is_empty(),
        },
    ]
}

/// Forgets the account on this device and, where the provider allows it, cancels the
/// authorization itself, so a copy of the tokens taken earlier stops working. Returns whether
/// the provider confirmed that. The tokens are forgotten here either way.
pub async fn disconnect_provider(provider: &CloudProvider) -> Result<bool, String> {
    let mut store = load_token_store();
    let record = match provider {
        CloudProvider::GoogleDrive => store.google_drive.take(),
        CloudProvider::OneDrive => store.onedrive.take(),
    };
    save_token_store(&store)?;

    match (provider, record) {
        (CloudProvider::GoogleDrive, Some(rec)) => {
            Ok(revoke_google_token(&build_http_client(), GOOGLE_REVOKE_URL, &rec).await)
        }
        // Microsoft has no endpoint for a public client to revoke its own refresh token: the
        // user removes the app's access in the account page.
        _ => Ok(false),
    }
}

/// Revoking the refresh token also ends the access tokens issued from it.
async fn revoke_google_token(http: &Client, url: &str, rec: &OAuthTokenRecord) -> bool {
    let token = rec.refresh_token.as_deref().unwrap_or(&rec.access_token);
    match http.post(url).form(&[("token", token)]).send().await {
        // 400 is Google's answer for a token that is already expired or revoked
        Ok(resp) => resp.status().is_success() || resp.status() == reqwest::StatusCode::BAD_REQUEST,
        Err(_) => false,
    }
}

/// Generates a PKCE `(code_verifier, code_challenge_s256)` pair per RFC 7636.
pub fn generate_pkce_pair() -> (String, String) {
    let verifier_bytes = generate_random_32();
    let verifier = B64URL.encode(verifier_bytes);
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let challenge = B64URL.encode(hasher.finalize());
    (verifier, challenge)
}

fn open_system_browser(app: &tauri::AppHandle, url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(wide_url.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(crate::trf!(
                "Não foi possível abrir o navegador padrão (código ShellExecuteW: {}).", "Could not open the default browser (ShellExecuteW code: {}).",
                res.0 as isize
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| crate::trf!("Não foi possível abrir o navegador: {}", "Could not open the browser: {}", e))
    }
}

fn parse_oauth_callback_request(request_line: &str) -> Result<(String, String), String> {
    let path_part = request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| crate::i18n::tr("Requisição de callback OAuth inválida.", "Invalid OAuth callback request.").to_string())?;
    let parsed = Url::parse(&format!("http://127.0.0.1{}", path_part))
        .map_err(|e| crate::trf!("URL de callback inválida: {}", "Invalid callback URL: {}", e))?;

    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut err: Option<String> = None;

    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "error" => err = Some(v.into_owned()),
            _ => {}
        }
    }

    if let Some(e) = err {
        return Err(format!(
            "{}\n{}",
            tr(
                "A autorização foi recusada ou cancelada no navegador. Nada foi alterado.",
                "The authorization was refused or cancelled in the browser. Nothing was changed.",
            ),
            e
        ));
    }
    match (code, state) {
        (Some(c), Some(s)) if !c.is_empty() && !s.is_empty() => Ok((c, s)),
        _ => Err(crate::i18n::tr("Código de autorização OAuth não recebido no callback.", "The OAuth callback brought no authorization code.").into()),
    }
}

async fn post_oauth_token_with_retry<T: Serialize + ?Sized>(
    http: &Client,
    url: &str,
    form: &T,
    provider: &CloudProvider,
) -> Result<reqwest::Response, String> {
    #[cfg(target_os = "android")]
    let max_attempts: u32 = 30;
    #[cfg(not(target_os = "android"))]
    let max_attempts: u32 = 1;

    let mut attempt = 1;
    loop {
        match http.post(url).form(form).send().await {
            Ok(resp) => return Ok(resp),
            Err(e) if attempt >= max_attempts => return Err(cloud_errors::from_request(provider, e)),
            // Android 15/16 blocks outbound sockets while the browser is still
            // in foreground during OAuth loopback; wait briefly for foreground return.
            Err(_) => tokio::time::sleep(Duration::from_millis(800)).await,
        }
        attempt += 1;
    }
}

fn build_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// For transfers: no limit on the whole request, since a large attachment can take long, but
/// not being able to connect fails soon instead of holding the vault's sync.
fn build_transfer_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn oauth_success_html() -> &'static str {
    #[cfg(target_os = "android")]
    {
        crate::i18n::tr(
            "<!doctype html><html lang='pt-BR'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>A Note</title></head><body style='font-family:sans-serif;background:#faf7f2;color:#292524;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:20px'><div style='background:#fef08a;border:1px solid #eab308;border-radius:14px;padding:24px;max-width:380px;width:100%;text-align:center;box-shadow:0 8px 24px rgba(0,0,0,.1)'><h2 style='margin:0 0 8px;color:#422006'>Autorizado!</h2><p style='margin:0 0 18px;font-size:14px;color:#44403c'>Voltando para o <strong>A Note</strong> para concluir a conexão...</p><a id='back' href='intent://oauth-done#Intent;scheme=anote;package=com.ricardo.anote;end' style='display:inline-block;background:#422006;color:#fef08a;text-decoration:none;font-weight:700;padding:12px 20px;border-radius:10px;font-size:14px'>Voltar para o A Note</a></div><script>setTimeout(function(){window.location.href='intent://oauth-done#Intent;scheme=anote;package=com.ricardo.anote;end';},150);</script></body></html>",
            "<!doctype html><html lang='en'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>A Note</title></head><body style='font-family:sans-serif;background:#faf7f2;color:#292524;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:20px'><div style='background:#fef08a;border:1px solid #eab308;border-radius:14px;padding:24px;max-width:380px;width:100%;text-align:center;box-shadow:0 8px 24px rgba(0,0,0,.1)'><h2 style='margin:0 0 8px;color:#422006'>Authorized!</h2><p style='margin:0 0 18px;font-size:14px;color:#44403c'>Returning to <strong>A Note</strong> to finish connecting...</p><a id='back' href='intent://oauth-done#Intent;scheme=anote;package=com.ricardo.anote;end' style='display:inline-block;background:#422006;color:#fef08a;text-decoration:none;font-weight:700;padding:12px 20px;border-radius:10px;font-size:14px'>Return to A Note</a></div><script>setTimeout(function(){window.location.href='intent://oauth-done#Intent;scheme=anote;package=com.ricardo.anote;end';},150);</script></body></html>",
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        crate::i18n::tr(
            "<!doctype html><html lang='pt-BR'><head><meta charset='utf-8'><title>A Note</title></head><body style='font-family:Segoe UI,sans-serif;background:#faf7f2;color:#292524;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='background:#fef08a;border:1px solid #eab308;border-radius:12px;padding:28px 32px;max-width:420px;box-shadow:0 8px 24px rgba(0,0,0,.1)'><h2 style='margin:0 0 8px;color:#422006'>Conta conectada com sucesso!</h2><p style='margin:0;font-size:14px;color:#44403c'>Você já pode fechar esta aba e voltar para o <strong>A Note</strong>.</p></div></body></html>",
            "<!doctype html><html lang='en'><head><meta charset='utf-8'><title>A Note</title></head><body style='font-family:Segoe UI,sans-serif;background:#faf7f2;color:#292524;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='background:#fef08a;border:1px solid #eab308;border-radius:12px;padding:28px 32px;max-width:420px;box-shadow:0 8px 24px rgba(0,0,0,.1)'><h2 style='margin:0 0 8px;color:#422006'>Account connected successfully!</h2><p style='margin:0;font-size:14px;color:#44403c'>You can close this tab and return to <strong>A Note</strong>.</p></div></body></html>",
        )
    }
}

fn sign_in_timed_out() -> String {
    tr(
        "O login no navegador não foi concluído em 3 minutos. Tente conectar de novo.",
        "The browser sign-in was not finished within 3 minutes. Try connecting again.",
    )
    .into()
}

async fn run_loopback_oauth_flow(
    app: &tauri::AppHandle,
    auth_url: &str,
    expected_state: &str,
    listener: TcpListener,
) -> Result<String, String> {
    open_system_browser(app, auth_url)?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(sign_in_timed_out());
        }
        let remaining = deadline - now;

        let accept_res = tokio::time::timeout(remaining, listener.accept())
            .await
            .map_err(|_| sign_in_timed_out())?
            .map_err(|e| crate::trf!("Erro ao receber callback OAuth local: {}", "Error receiving the local OAuth callback: {}", e))?;

        let (mut stream, _addr) = accept_res;
        let mut buf = vec![0u8; 8192];
        let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => continue,
        };
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or_default();
        let req_path = first_line.split_whitespace().nth(1).unwrap_or_default();

        // Ignore speculative connections or /favicon.ico requests and keep waiting for /callback
        if !req_path.starts_with("/callback") {
            let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(not_found.as_bytes()).await;
            let _ = stream.flush().await;
            continue;
        }

        let parsed = parse_oauth_callback_request(first_line);

        let (status_line, body_html) = match &parsed {
            Ok((_, st)) if st == expected_state => ("HTTP/1.1 200 OK", oauth_success_html()),
            _ => (
                "HTTP/1.1 400 Bad Request",
                crate::i18n::tr(
                    "<!doctype html><html lang='pt-BR'><head><meta charset='utf-8'><title>A Note</title></head><body style='font-family:Segoe UI,sans-serif;background:#faf7f2;color:#991b1b;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='background:#fee2e2;border:1px solid #f87171;border-radius:12px;padding:28px 32px;max-width:420px'><h2 style='margin:0 0 8px'>Não foi possível concluir o login</h2><p style='margin:0;font-size:14px'>Feche esta aba e tente novamente pelo A Note.</p></div></body></html>",
                    "<!doctype html><html lang='en'><head><meta charset='utf-8'><title>A Note</title></head><body style='font-family:Segoe UI,sans-serif;background:#faf7f2;color:#991b1b;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='background:#fee2e2;border:1px solid #f87171;border-radius:12px;padding:28px 32px;max-width:420px'><h2 style='margin:0 0 8px'>Could not complete sign-in</h2><p style='margin:0;font-size:14px'>Close this tab and try again from A Note.</p></div></body></html>",
                ),
            ),
        };

        let response = format!(
            "{}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            status_line,
            body_html.len(),
            body_html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;

        let (code, returned_state) = parsed?;
        if returned_state != expected_state {
            return Err(crate::i18n::tr("Validação de segurança OAuth (state) falhou. Tente novamente.", "The OAuth security check (state) failed. Try again.").into());
        }
        return Ok(code);
    }
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

fn missing_client_id(provider: &CloudProvider) -> String {
    let p = provider_name(provider);
    if is_pt() {
        format!("Falta o Client ID do {p}. Cole-o em Avançado, no fim da tela, e conecte de novo.")
    } else {
        format!("The {p} Client ID is missing. Paste it under Advanced, at the end of the screen, and connect again.")
    }
}

pub async fn connect_cloud_account(
    app: &tauri::AppHandle,
    provider: CloudProvider,
    oauth: &OAuthClientSettings,
) -> Result<CloudAccountStatus, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| crate::trf!("Não foi possível abrir porta loopback local: {}", "Could not open a local loopback port: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{}/callback", port);

    let (verifier, challenge) = generate_pkce_pair();
    let state = B64URL.encode(generate_random_32());
    let http = build_http_client();

    match provider {
        CloudProvider::GoogleDrive => {
            let (client_id, client_secret) = effective_google_client(oauth);
            if client_id.is_empty() {
                return Err(missing_client_id(&GOOGLE));
            }

            let mut auth_url = Url::parse(GOOGLE_AUTH_URL).map_err(|e| e.to_string())?;
            auth_url
                .query_pairs_mut()
                .append_pair("client_id", &client_id)
                .append_pair("redirect_uri", &redirect_uri)
                .append_pair("response_type", "code")
                .append_pair(
                    "scope",
                    "https://www.googleapis.com/auth/drive.file openid email profile",
                )
                .append_pair("access_type", "offline")
                .append_pair("prompt", "consent")
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", &state);

            let code = run_loopback_oauth_flow(app, auth_url.as_str(), &state, listener).await?;

            let mut form: Vec<(&str, String)> = vec![
                ("client_id", client_id.clone()),
                ("code", code),
                ("code_verifier", verifier),
                ("grant_type", "authorization_code".to_string()),
                ("redirect_uri", redirect_uri),
            ];
            if !client_secret.is_empty() {
                form.push(("client_secret", client_secret));
            }

            let resp = post_oauth_token_with_retry(
                &http,
                GOOGLE_TOKEN_URL,
                &form,
                &GOOGLE,
            )
            .await?;
            if !resp.status().is_success() {
                return Err(cloud_errors::from_response(&GOOGLE, Target::SignIn, resp).await);
            }
            let tok: OAuthTokenResponse = resp
                .json()
                .await
                .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;

            let (email, name) = fetch_google_profile(&http, &tok.access_token).await;
            let expires_at = now_epoch_secs() + tok.expires_in.unwrap_or(3600);

            let mut store = load_token_store();
            store.google_drive = Some(OAuthTokenRecord {
                access_token: tok.access_token,
                refresh_token: tok.refresh_token,
                expires_at_epoch: expires_at,
                account_email: email.clone(),
                account_name: name.clone(),
            });
            save_token_store(&store)?;

            Ok(CloudAccountStatus {
                provider: CloudProvider::GoogleDrive,
                connected: true,
                account_email: email,
                account_name: name,
                has_client_id: true,
            })
        }
        CloudProvider::OneDrive => {
            let client_id = effective_onedrive_client_id(oauth);
            if client_id.is_empty() {
                return Err(missing_client_id(&ONEDRIVE));
            }

            let mut auth_url = Url::parse(MS_AUTH_URL).map_err(|e| e.to_string())?;
            auth_url
                .query_pairs_mut()
                .append_pair("client_id", &client_id)
                .append_pair("redirect_uri", &redirect_uri)
                .append_pair("response_type", "code")
                .append_pair("scope", "Files.ReadWrite User.Read offline_access")
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", &state);

            let code = run_loopback_oauth_flow(app, auth_url.as_str(), &state, listener).await?;

            let form = [
                ("client_id", client_id.as_str()),
                ("code", code.as_str()),
                ("code_verifier", verifier.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri.as_str()),
                ("scope", "Files.ReadWrite User.Read offline_access"),
            ];

            let resp = post_oauth_token_with_retry(
                &http,
                MS_TOKEN_URL,
                &form,
                &ONEDRIVE,
            )
            .await?;
            if !resp.status().is_success() {
                return Err(cloud_errors::from_response(&ONEDRIVE, Target::SignIn, resp).await);
            }
            let tok: OAuthTokenResponse = resp
                .json()
                .await
                .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;

            let (email, name) = fetch_onedrive_profile(&http, &tok.access_token).await;
            let expires_at = now_epoch_secs() + tok.expires_in.unwrap_or(3600);

            let mut store = load_token_store();
            store.onedrive = Some(OAuthTokenRecord {
                access_token: tok.access_token,
                refresh_token: tok.refresh_token,
                expires_at_epoch: expires_at,
                account_email: email.clone(),
                account_name: name.clone(),
            });
            save_token_store(&store)?;

            Ok(CloudAccountStatus {
                provider: CloudProvider::OneDrive,
                connected: true,
                account_email: email,
                account_name: name,
                has_client_id: true,
            })
        }
    }
}

async fn fetch_google_profile(http: &Client, access_token: &str) -> (Option<String>, Option<String>) {
    #[derive(Deserialize)]
    struct GoogleUser {
        email: Option<String>,
        name: Option<String>,
    }
    let Ok(resp) = http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(access_token)
        .send()
        .await
    else {
        return (None, None);
    };
    let Ok(u) = resp.json::<GoogleUser>().await else {
        return (None, None);
    };
    (u.email, u.name)
}

async fn fetch_onedrive_profile(
    http: &Client,
    access_token: &str,
) -> (Option<String>, Option<String>) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct MsUser {
        mail: Option<String>,
        user_principal_name: Option<String>,
        display_name: Option<String>,
    }
    let Ok(resp) = http
        .get(format!("{}/me", MS_GRAPH_API))
        .bearer_auth(access_token)
        .send()
        .await
    else {
        return (None, None);
    };
    let Ok(u) = resp.json::<MsUser>().await else {
        return (None, None);
    };
    (u.mail.or(u.user_principal_name), u.display_name)
}

async fn get_valid_access_token(
    http: &Client,
    provider: &CloudProvider,
    oauth: &OAuthClientSettings,
) -> Result<String, String> {
    let mut store = load_token_store();
    let rec = match provider {
        CloudProvider::GoogleDrive => store.google_drive.clone(),
        CloudProvider::OneDrive => store.onedrive.clone(),
    }
    .ok_or_else(|| cloud_errors::not_connected(provider))?;

    if rec.expires_at_epoch > now_epoch_secs() + 60 {
        return Ok(rec.access_token);
    }

    let refresh_token = rec
        .refresh_token
        .clone()
        .ok_or_else(|| cloud_errors::session_expired(provider))?;

    match provider {
        CloudProvider::GoogleDrive => {
            let (client_id, client_secret) = effective_google_client(oauth);
            let mut form: Vec<(&str, String)> = vec![
                ("client_id", client_id),
                ("refresh_token", refresh_token.clone()),
                ("grant_type", "refresh_token".to_string()),
            ];
            if !client_secret.is_empty() {
                form.push(("client_secret", client_secret));
            }
            let resp = http
                .post(GOOGLE_TOKEN_URL)
                .form(&form)
                .send()
                .await
                .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
            if !resp.status().is_success() {
                return Err(cloud_errors::from_response(&GOOGLE, Target::SignIn, resp).await);
            }
            let tok: OAuthTokenResponse = resp
                .json()
                .await
                .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
            let updated = OAuthTokenRecord {
                access_token: tok.access_token.clone(),
                refresh_token: tok.refresh_token.or(Some(refresh_token)),
                expires_at_epoch: now_epoch_secs() + tok.expires_in.unwrap_or(3600),
                account_email: rec.account_email,
                account_name: rec.account_name,
            };
            store.google_drive = Some(updated);
            save_token_store(&store)?;
            Ok(tok.access_token)
        }
        CloudProvider::OneDrive => {
            let client_id = effective_onedrive_client_id(oauth);
            let form = [
                ("client_id", client_id.as_str()),
                ("refresh_token", refresh_token.as_str()),
                ("grant_type", "refresh_token"),
                ("scope", "Files.ReadWrite User.Read offline_access"),
            ];
            let resp = http
                .post(MS_TOKEN_URL)
                .form(&form)
                .send()
                .await
                .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
            if !resp.status().is_success() {
                return Err(cloud_errors::from_response(&ONEDRIVE, Target::SignIn, resp).await);
            }
            let tok: OAuthTokenResponse = resp
                .json()
                .await
                .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
            let updated = OAuthTokenRecord {
                access_token: tok.access_token.clone(),
                refresh_token: tok.refresh_token.or(Some(refresh_token)),
                expires_at_epoch: now_epoch_secs() + tok.expires_in.unwrap_or(3600),
                account_email: rec.account_email,
                account_name: rec.account_name,
            };
            store.onedrive = Some(updated);
            save_token_store(&store)?;
            Ok(tok.access_token)
        }
    }
}

// ============================================================================
// GOOGLE DRIVE API v3 HELPERS
// ============================================================================

#[derive(Deserialize)]
struct GDriveFile {
    id: String,
    name: String,
    /// Drive sends int64 values as strings; absent for folders and when not requested.
    #[serde(default)]
    size: Option<String>,
}

#[derive(Deserialize)]
struct GDriveFileList {
    files: Vec<GDriveFile>,
    #[serde(default, rename = "nextPageToken")]
    next_page_token: Option<String>,
}

/// Upper bound on pages followed in one listing, so a provider that keeps handing back a
/// continuation can not hold a sync forever.
const MAX_LIST_PAGES: usize = 500;

fn unfinished_listing(provider: &CloudProvider) -> String {
    let p = provider_name(provider);
    if is_pt() {
        format!("O {p} não terminou de listar a pasta. Tente de novo mais tarde.")
    } else {
        format!("{p} did not finish listing the folder. Try again later.")
    }
}

/// Runs a Drive `files.list` query to the end, following `nextPageToken`. A single answer holds
/// at most 1000 files, and Drive may return fewer than asked even when more exist.
/// `Ok(None)` when Drive answers 404 for the first page.
async fn gdrive_list_paged(
    http: &Client,
    token: &str,
    q: &str,
    file_fields: &str,
) -> Result<Option<Vec<GDriveFile>>, String> {
    let fields = format!("nextPageToken,files({})", file_fields);
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    for page in 0..MAX_LIST_PAGES {
        let mut query: Vec<(&str, &str)> =
            vec![("q", q), ("pageSize", "1000"), ("fields", fields.as_str())];
        if let Some(pt) = page_token.as_deref() {
            query.push(("pageToken", pt));
        }
        let resp = http
            .get(format!("{}/files", GOOGLE_DRIVE_API))
            .bearer_auth(token)
            .query(&query)
            .send()
            .await
            .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
        if page == 0 && resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(cloud_errors::from_response(&GOOGLE, Target::Folder, resp).await);
        }
        let list: GDriveFileList = resp.json().await.map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
        out.extend(list.files);
        match list.next_page_token {
            Some(next) if !next.is_empty() => page_token = Some(next),
            _ => return Ok(Some(out)),
        }
    }
    Err(unfinished_listing(&GOOGLE))
}

/// A name as it goes between quotes in a Drive search. The backslash first: it is the escape
/// character, so one left as it is would undo the escaping of a quote, or of the closing one.
fn gdrive_query_text(name: &str) -> String {
    name.replace('\\', "\\\\").replace('\'', "\\'")
}

async fn gdrive_find_child(
    http: &Client,
    token: &str,
    parent_id: Option<&str>,
    name: &str,
    folder_only: bool,
) -> Result<Option<GDriveFile>, String> {
    let mut q = format!("name='{}' and trashed=false", gdrive_query_text(name));
    if let Some(pid) = parent_id {
        q.push_str(&format!(" and '{}' in parents", pid));
    }
    if folder_only {
        q.push_str(" and mimeType='application/vnd.google-apps.folder'");
    }
    let resp = http
        .get(format!("{}/files", GOOGLE_DRIVE_API))
        .bearer_auth(token)
        .query(&[("q", q.as_str()), ("fields", "files(id,name)")])
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::Folder, resp).await);
    }
    let list: GDriveFileList = resp.json().await.map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    Ok(list.files.into_iter().next())
}

async fn gdrive_create_folder(
    http: &Client,
    token: &str,
    parent_id: Option<&str>,
    name: &str,
) -> Result<GDriveFile, String> {
    let mut body = serde_json::json!({
        "name": name,
        "mimeType": "application/vnd.google-apps.folder",
    });
    if let Some(pid) = parent_id {
        body["parents"] = serde_json::json!([pid]);
    }
    let resp = http
        .post(format!("{}/files?fields=id,name", GOOGLE_DRIVE_API))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::Folder, resp).await);
    }
    resp.json::<GDriveFile>().await.map_err(|e| cloud_errors::from_request(&GOOGLE, e))
}

async fn gdrive_ensure_app_root(http: &Client, token: &str) -> Result<String, String> {
    if let Some(f) = gdrive_find_child(http, token, None, APP_CLOUD_ROOT_FOLDER, true).await? {
        return Ok(f.id);
    }
    let created = gdrive_create_folder(http, token, None, APP_CLOUD_ROOT_FOLDER).await?;
    Ok(created.id)
}

async fn gdrive_list_children(
    http: &Client,
    token: &str,
    parent_id: &str,
    folders_only: bool,
) -> Result<Vec<GDriveFile>, String> {
    let mut q = format!("'{}' in parents and trashed=false", parent_id);
    if folders_only {
        q.push_str(" and mimeType='application/vnd.google-apps.folder'");
    } else {
        q.push_str(" and mimeType!='application/vnd.google-apps.folder'");
    }
    gdrive_list_paged(http, token, &q, "id,name,size")
        .await?
        .ok_or_else(|| cloud_errors::folder_not_found(&GOOGLE))
}

async fn gdrive_download_bytes(http: &Client, token: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let resp = http
        .get(format!("{}/files/{}?alt=media", GOOGLE_DRIVE_API, file_id))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::File, resp).await);
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))
}

/// Sends a file with Drive's resumable upload: one request opens the upload session (carrying
/// the name and folder when the file is new), a second one sends the content. Unlike the simple
/// upload it has no size ceiling, and a new file only comes to exist once its content arrived.
async fn gdrive_upload_bytes(
    http: &Client,
    token: &str,
    parent_id: &str,
    existing_file_id: Option<&str>,
    filename: &str,
    bytes: Vec<u8>,
) -> Result<String, String> {
    let start = match existing_file_id {
        Some(fid) => http
            .patch(format!(
                "{}/files/{}?uploadType=resumable&fields=id,name",
                GOOGLE_DRIVE_UPLOAD_API, fid
            ))
            .json(&serde_json::json!({})),
        None => http
            .post(format!(
                "{}/files?uploadType=resumable&fields=id,name",
                GOOGLE_DRIVE_UPLOAD_API
            ))
            .json(&serde_json::json!({
                "name": filename,
                "parents": [parent_id],
            })),
    };
    let start_resp = start
        .bearer_auth(token)
        .header("X-Upload-Content-Type", "application/octet-stream")
        .header("X-Upload-Content-Length", bytes.len().to_string())
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if !start_resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::File, start_resp).await);
    }
    let session_url = start_resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .filter(|u| is_google_upload_url(u))
        .map(str::to_string)
        .ok_or(crate::i18n::tr("Google Drive não informou o endereço de envio.", "Google Drive did not give the upload address."))?;

    let upload_resp = http
        .put(&session_url)
        .bearer_auth(token)
        .header("Content-Type", "application/octet-stream")
        .body(bytes)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if !upload_resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::File, upload_resp).await);
    }
    let f: GDriveFile = upload_resp.json().await.map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    Ok(f.id)
}

/// The upload session address comes from a response header and the content request carries the
/// access token, so it is only used when it points back to Google's API host.
fn is_google_upload_url(raw: &str) -> bool {
    Url::parse(raw)
        .map(|u| {
            u.scheme() == "https"
                && u.host_str()
                    .is_some_and(|h| h == "googleapis.com" || h.ends_with(".googleapis.com"))
        })
        .unwrap_or(false)
}

/// Name of the folder, or `None` when there is no such folder in this account (or it is in the
/// trash).
async fn gdrive_folder_name(
    http: &Client,
    token: &str,
    file_id: &str,
) -> Result<Option<String>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        name: String,
        mime_type: String,
        #[serde(default)]
        trashed: bool,
    }
    let resp = http
        .get(format!("{}/files/{}", GOOGLE_DRIVE_API, file_id))
        .bearer_auth(token)
        .query(&[("fields", "name,mimeType,trashed")])
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::File, resp).await);
    }
    let meta: Meta = resp.json().await.map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    let is_folder = meta.mime_type == "application/vnd.google-apps.folder";
    Ok((is_folder && !meta.trashed).then_some(meta.name))
}

async fn gdrive_list_all_children(
    http: &Client,
    token: &str,
    parent_id: &str,
) -> Result<Vec<GDriveFile>, String> {
    let q = format!("'{}' in parents and trashed=false", parent_id);
    Ok(gdrive_list_paged(http, token, &q, "id,name")
        .await?
        .unwrap_or_default())
}

async fn gdrive_delete_item(http: &Client, token: &str, file_id: &str) -> Result<bool, String> {
    let resp = http
        .delete(format!("{}/files/{}", GOOGLE_DRIVE_API, file_id))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&GOOGLE, e))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&GOOGLE, Target::File, resp).await);
    }
    Ok(true)
}

// ============================================================================
// ONEDRIVE / MICROSOFT GRAPH API HELPERS
// ============================================================================

#[derive(Deserialize)]
struct OneDriveItem {
    id: String,
    name: String,
    folder: Option<serde_json::Value>,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Deserialize)]
struct OneDriveChildren {
    value: Vec<OneDriveItem>,
    #[serde(default, rename = "@odata.nextLink")]
    next_link: Option<String>,
}

async fn onedrive_ensure_app_root(http: &Client, token: &str) -> Result<String, String> {
    let check_url = format!("{}/me/drive/root:/{}", MS_GRAPH_API, APP_CLOUD_ROOT_FOLDER);
    let resp = http
        .get(&check_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if resp.status().is_success() {
        let item: OneDriveItem = resp.json().await.map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
        return Ok(item.id);
    }
    if resp.status() != reqwest::StatusCode::NOT_FOUND {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::File, resp).await);
    }

    let body = serde_json::json!({
        "name": APP_CLOUD_ROOT_FOLDER,
        "folder": {},
        "@microsoft.graph.conflictBehavior": "fail"
    });
    let create_resp = http
        .post(format!("{}/me/drive/root/children", MS_GRAPH_API))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if !create_resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::File, create_resp).await);
    }
    let item: OneDriveItem = create_resp.json().await.map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    Ok(item.id)
}

async fn onedrive_create_subfolder(
    http: &Client,
    token: &str,
    parent_id: &str,
    name: &str,
) -> Result<OneDriveItem, String> {
    let body = serde_json::json!({
        "name": name,
        "folder": {},
        "@microsoft.graph.conflictBehavior": "replace"
    });
    let resp = http
        .post(format!("{}/me/drive/items/{}/children", MS_GRAPH_API, parent_id))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::Folder, resp).await);
    }
    resp.json::<OneDriveItem>().await.map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))
}

async fn onedrive_list_children(
    http: &Client,
    token: &str,
    parent_id: &str,
) -> Result<Vec<OneDriveItem>, String> {
    onedrive_list_children_opt(http, token, parent_id)
        .await?
        .ok_or_else(|| cloud_errors::folder_not_found(&ONEDRIVE))
}

/// Name of the folder, or `None` when there is no such folder in this account.
async fn onedrive_folder_name(
    http: &Client,
    token: &str,
    item_id: &str,
) -> Result<Option<String>, String> {
    let resp = http
        .get(format!(
            "{}/me/drive/items/{}?$select=id,name,folder",
            MS_GRAPH_API, item_id
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    // Graph answers 400 to an id that is not in its own format, such as one from Google Drive
    if matches!(
        resp.status(),
        reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::BAD_REQUEST
    ) {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::Folder, resp).await);
    }
    let item: OneDriveItem = resp
        .json()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    Ok(item.folder.is_some().then_some(item.name))
}

async fn onedrive_download_bytes(
    http: &Client,
    token: &str,
    item_id: &str,
) -> Result<Vec<u8>, String> {
    let resp = http
        .get(format!("{}/me/drive/items/{}/content", MS_GRAPH_API, item_id))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::File, resp).await);
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))
}

async fn onedrive_upload_bytes(
    http: &Client,
    token: &str,
    parent_id: &str,
    filename: &str,
    bytes: Vec<u8>,
) -> Result<String, String> {
    let resp = http
        .put(format!(
            "{}/me/drive/items/{}:/{}:/content",
            MS_GRAPH_API, parent_id, filename
        ))
        .bearer_auth(token)
        .header("Content-Type", "application/octet-stream")
        .body(bytes)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::File, resp).await);
    }
    let item: OneDriveItem = resp.json().await.map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    Ok(item.id)
}

/// Lists a folder to the end, following `@odata.nextLink`: Graph returns a folder in pages.
/// `Ok(None)` when the folder does not exist.
async fn onedrive_list_children_opt(
    http: &Client,
    token: &str,
    parent_id: &str,
) -> Result<Option<Vec<OneDriveItem>>, String> {
    let mut url = format!(
        "{}/me/drive/items/{}/children?$top=999&$select=id,name,folder,size",
        MS_GRAPH_API, parent_id
    );
    let mut out = Vec::new();
    for page in 0..MAX_LIST_PAGES {
        let resp = http
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
        if page == 0 && resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(cloud_errors::from_response(&ONEDRIVE, Target::Folder, resp).await);
        }
        let list: OneDriveChildren = resp.json().await.map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
        out.extend(list.value);
        match list.next_link {
            // The link comes from the response body and the request carries the access token,
            // so it is only followed back to Graph itself.
            Some(next) if is_graph_url(&next) => url = next,
            Some(_) => {
                return Err(unfinished_listing(&ONEDRIVE));
            }
            None => return Ok(Some(out)),
        }
    }
    Err(unfinished_listing(&ONEDRIVE))
}

fn is_graph_url(raw: &str) -> bool {
    Url::parse(raw)
        .map(|u| u.scheme() == "https" && u.host_str() == Some("graph.microsoft.com"))
        .unwrap_or(false)
}

async fn onedrive_delete_item(http: &Client, token: &str, item_id: &str) -> Result<bool, String> {
    let resp = http
        .delete(format!("{}/me/drive/items/{}", MS_GRAPH_API, item_id))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| cloud_errors::from_request(&ONEDRIVE, e))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    if !resp.status().is_success() {
        return Err(cloud_errors::from_response(&ONEDRIVE, Target::File, resp).await);
    }
    Ok(true)
}

// ============================================================================
// PUBLIC CLOUD FOLDER & SYNC API
// ============================================================================

pub async fn list_cloud_folders(
    provider: &CloudProvider,
    oauth: &OAuthClientSettings,
) -> Result<Vec<CloudFolderInfo>, String> {
    let mut out = list_cloud_folders_plain(provider, oauth).await?;
    if out.iter().any(|f| f.has_vault_file) {
        // The same vault may be on this device linked to another folder (a new Client ID, for
        // instance, cannot see the folders the old one made): only its id tells it apart
        let files = CloudFiles::connect(provider, oauth).await?;
        for folder in out.iter_mut().filter(|f| f.has_vault_file) {
            folder.vault_id = remote_vault_id(&files, &folder.id).await;
        }
    }
    Ok(out)
}

/// The id of the vault kept in a cloud folder. `None` when the folder has no vault or its file
/// cannot be read: a list of folders must not fail because of one of them.
pub async fn remote_vault_id(files: &impl RemoteFiles, folder_id: &str) -> Option<String> {
    let (_, bytes) = fetch_remote_vault(files, folder_id).await.ok()??;
    read_remote_envelope(&bytes).ok().map(|e| e.vault_id)
}

/// A vault of this device linked to a folder of one provider.
#[derive(Debug, Clone)]
pub struct LinkedVault {
    pub vault_id: String,
    pub vault_name: String,
    pub folder_id: String,
    /// The id written in the vault's file, which is what a cloud folder's `vault_id` holds.
    /// `None` when the file could not be read: such a vault is never matched to a folder.
    pub envelope_id: Option<String>,
}

/// The linked vaults whose folder this account does not have: another account was connected,
/// or a new Client ID, which only sees the folders it made itself. A folder in the trash counts
/// as missing too.
pub async fn unreachable_links(
    files: &impl RemoteFiles,
    linked: Vec<LinkedVault>,
) -> Result<Vec<LinkedVault>, String> {
    let mut missing = Vec::new();
    for v in linked {
        if files.folder_name(&v.folder_id).await?.is_none() {
            missing.push(v);
        }
    }
    Ok(missing)
}

/// For each vault whose folder is gone, the folder of the account that already holds the same
/// vault (sent there by another device), if there is one.
pub fn reattach_plan(missing: Vec<LinkedVault>, folders: &[CloudFolderInfo]) -> Vec<VaultToReattach> {
    missing
        .into_iter()
        .map(|v| {
            let folder = v.envelope_id.as_deref().and_then(|id| {
                folders
                    .iter()
                    .find(|f| f.id != v.folder_id && f.vault_id.as_deref() == Some(id))
                    .cloned()
            });
            VaultToReattach {
                vault_id: v.vault_id,
                vault_name: v.vault_name,
                folder,
            }
        })
        .collect()
}

/// A name for a new folder of the vault `base`, different from every folder already there:
/// creating one with a taken name would give back that folder instead.
pub fn free_folder_name(base: &str, folders: &[CloudFolderInfo]) -> String {
    let base = match base.trim() {
        "" => "A Note",
        b => b,
    };
    let taken = |name: &str| folders.iter().any(|f| f.name.eq_ignore_ascii_case(name));
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !taken(name))
        .expect("an unbounded range always has a free name")
}

pub(crate) async fn list_cloud_folders_plain(
    provider: &CloudProvider,
    oauth: &OAuthClientSettings,
) -> Result<Vec<CloudFolderInfo>, String> {
    let http = build_transfer_client();
    let token = get_valid_access_token(&http, provider, oauth).await?;

    match provider {
        CloudProvider::GoogleDrive => {
            let root_id = gdrive_ensure_app_root(&http, &token).await?;
            let folders = gdrive_list_children(&http, &token, &root_id, true).await?;
            let mut out = Vec::with_capacity(folders.len());
            for f in folders {
                let has_vault = gdrive_find_child(&http, &token, Some(&f.id), VAULT_FILENAME, false)
                    .await?
                    .is_some();
                out.push(CloudFolderInfo {
                    provider: provider.clone(),
                    id: f.id,
                    name: f.name,
                    has_vault_file: has_vault,
                    vault_id: None,
                });
            }
            Ok(out)
        }
        CloudProvider::OneDrive => {
            let root_id = onedrive_ensure_app_root(&http, &token).await?;
            let items = onedrive_list_children(&http, &token, &root_id).await?;
            let mut out = Vec::new();
            for item in items {
                if item.folder.is_some() {
                    let children = onedrive_list_children(&http, &token, &item.id).await?;
                    let has_vault = children.iter().any(|c| c.name == VAULT_FILENAME);
                    out.push(CloudFolderInfo {
                        provider: provider.clone(),
                        id: item.id,
                        name: item.name,
                        has_vault_file: has_vault,
                        vault_id: None,
                    });
                }
            }
            Ok(out)
        }
    }
}

pub async fn create_cloud_vault_folder(
    provider: &CloudProvider,
    oauth: &OAuthClientSettings,
    folder_name: &str,
) -> Result<CloudFolderInfo, String> {
    let clean = folder_name.trim();
    if clean.is_empty() {
        return Err(tr(
            "Digite um nome para a pasta na nuvem.",
            "Type a name for the cloud folder.",
        )
        .into());
    }
    let http = build_transfer_client();
    let token = get_valid_access_token(&http, provider, oauth).await?;

    match provider {
        CloudProvider::GoogleDrive => {
            let root_id = gdrive_ensure_app_root(&http, &token).await?;
            if let Some(existing) =
                gdrive_find_child(&http, &token, Some(&root_id), clean, true).await?
            {
                let has_vault =
                    gdrive_find_child(&http, &token, Some(&existing.id), VAULT_FILENAME, false)
                        .await?
                        .is_some();
                return Ok(CloudFolderInfo {
                    provider: provider.clone(),
                    id: existing.id,
                    name: existing.name,
                    has_vault_file: has_vault,
                    vault_id: None,
                });
            }
            let created = gdrive_create_folder(&http, &token, Some(&root_id), clean).await?;
            Ok(CloudFolderInfo {
                provider: provider.clone(),
                id: created.id,
                name: created.name,
                has_vault_file: false,
                vault_id: None,
            })
        }
        CloudProvider::OneDrive => {
            let root_id = onedrive_ensure_app_root(&http, &token).await?;
            let children = onedrive_list_children(&http, &token, &root_id).await?;
            if let Some(existing) = children
                .into_iter()
                .find(|c| c.folder.is_some() && c.name.eq_ignore_ascii_case(clean))
            {
                let inner = onedrive_list_children(&http, &token, &existing.id).await?;
                return Ok(CloudFolderInfo {
                    provider: provider.clone(),
                    id: existing.id,
                    name: existing.name,
                    has_vault_file: inner.iter().any(|c| c.name == VAULT_FILENAME),
                    vault_id: None,
                });
            }
            let created = onedrive_create_subfolder(&http, &token, &root_id, clean).await?;
            Ok(CloudFolderInfo {
                provider: provider.clone(),
                id: created.id,
                name: created.name,
                has_vault_file: false,
                vault_id: None,
            })
        }
    }
}

/// Step 1 of bidirectional cloud sync: downloads the remote `vault.snote`, if there is one.
/// Returns its file id and content.
pub async fn fetch_remote_vault(
    files: &impl RemoteFiles,
    folder_id: &str,
) -> Result<Option<(String, Vec<u8>)>, String> {
    match files.find_file(folder_id, VAULT_FILENAME).await? {
        Some(id) => {
            let bytes = files.download(&id).await?;
            Ok(Some((id, bytes)))
        }
        None => Ok(None),
    }
}

/// Checks, before a vault is linked to a cloud folder, that the folder exists in that provider
/// and does not hold some other vault. Returns the folder's name there.
pub async fn check_link_target(
    files: &impl RemoteFiles,
    folder_id: &str,
    envelope_vault_id: &str,
) -> Result<String, String> {
    let Some(name) = files.folder_name(folder_id).await? else {
        let p = files.place();
        return Err(if is_pt() {
            format!("Esta pasta não existe no {p}. Nada foi alterado. Atualize a lista de pastas e escolha de novo.")
        } else {
            format!("This folder does not exist on {p}. Nothing was changed. Refresh the folder list and choose again.")
        });
    };
    if let Some((_, bytes)) = fetch_remote_vault(files, folder_id).await? {
        // An empty or cut short file is replaced by the first sync
        if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() {
            let envelope = read_remote_envelope(&bytes)?;
            if envelope.vault_id != envelope_vault_id {
                return Err(cloud_errors::other_vault());
            }
        }
    }
    Ok(name)
}

fn read_remote_envelope(bytes: &[u8]) -> Result<VaultFileEnvelope, String> {
    let not_a_vault = || {
        tr(
            "O arquivo vault.snote desta pasta da nuvem não é um cofre do A Note. Nada foi alterado.",
            "The vault.snote file in this cloud folder is not an A Note vault. Nothing was changed.",
        )
        .to_string()
    };
    match crate::models::peek_vault_format(bytes) {
        VaultFormat::Supported => serde_json::from_slice(bytes).map_err(|_| not_a_vault()),
        VaultFormat::TooNew => Err(tr(
            "Este cofre foi gravado por uma versão mais nova do A Note. Atualize o aplicativo neste dispositivo.",
            "This vault was saved by a newer version of A Note. Update the app on this device.",
        )
        .into()),
        VaultFormat::NotAVault => Err(not_a_vault()),
    }
}

pub struct RemoteBlob {
    pub id: String,
    pub size: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
enum BlobAction {
    /// Local blob missing in the cloud.
    Upload { name: String },
    /// Cloud blob missing locally.
    Download { name: String, id: String },
    /// Same name but different content size: one side is an unencrypted leftover or is corrupt.
    Reconcile {
        name: String,
        mismatched: Vec<String>,
        has_match: bool,
    },
    /// Attachment of a permanently deleted note.
    DeleteRemote { id: String },
}

/// Decides what to do with each blob. Names alone are not enough: they are the hash of the plain
/// content, so enabling encryption changes the bytes (and the size) but not the name.
fn plan_blob_sync(
    local: &HashMap<String, u64>,
    remote: &HashMap<String, Vec<RemoteBlob>>,
    dead: &HashSet<String>,
) -> Vec<BlobAction> {
    let is_dead = |name: &str| dead.contains(name.trim_end_matches(".sblob"));
    let mut actions = Vec::new();

    for (name, copies) in remote {
        if is_dead(name) {
            actions.extend(copies.iter().map(|c| BlobAction::DeleteRemote { id: c.id.clone() }));
            continue;
        }
        let Some(local_size) = local.get(name) else {
            actions.extend(copies.first().map(|c| BlobAction::Download {
                name: name.clone(),
                id: c.id.clone(),
            }));
            continue;
        };
        let (matching, mismatched): (Vec<&RemoteBlob>, Vec<&RemoteBlob>) = copies
            .iter()
            .partition(|c| c.size.is_none_or(|s| s == *local_size));
        if !mismatched.is_empty() {
            actions.push(BlobAction::Reconcile {
                name: name.clone(),
                mismatched: mismatched.iter().map(|c| c.id.clone()).collect(),
                has_match: !matching.is_empty(),
            });
        }
    }
    for name in local.keys() {
        if !remote.contains_key(name) && !is_dead(name) {
            actions.push(BlobAction::Upload { name: name.clone() });
        }
    }
    actions
}

/// What cloud sync needs from a storage provider. Everything sync does goes through this, so
/// its rules can be tested against an in-memory provider (see `sync.rs`).
#[allow(async_fn_in_trait)]
pub trait RemoteFiles {
    /// Name of the place for messages: "Google Drive", or the computer's name.
    fn place(&self) -> String;
    /// Message for a vault folder that is not there (deleted, or in the trash).
    fn folder_not_found(&self) -> String;
    /// Name of the folder, or `None` when this account has no such folder.
    async fn folder_name(&self, folder_id: &str) -> Result<Option<String>, String>;
    /// Id of the file (not folder) called `name` directly inside `folder_id`.
    async fn find_file(&self, folder_id: &str, name: &str) -> Result<Option<String>, String>;
    async fn find_folder(&self, parent_id: &str, name: &str) -> Result<Option<String>, String>;
    async fn create_folder(&self, parent_id: &str, name: &str) -> Result<String, String>;
    /// Blob files inside `folder_id`, by name. A name can have more than one copy.
    async fn list_blobs(&self, folder_id: &str) -> Result<HashMap<String, Vec<RemoteBlob>>, String>;
    /// Updates `existing_id` when given and supported, otherwise creates the file.
    async fn upload(
        &self,
        folder_id: &str,
        existing_id: Option<&str>,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String>;
    async fn download(&self, id: &str) -> Result<Vec<u8>, String>;
    async fn delete(&self, id: &str) -> Result<bool, String>;
}

/// The real providers (Google Drive and OneDrive), over HTTP.
pub struct CloudFiles {
    http: Client,
    token: String,
    provider: CloudProvider,
}

impl CloudFiles {
    pub async fn connect(
        provider: &CloudProvider,
        oauth: &OAuthClientSettings,
    ) -> Result<Self, String> {
        let http = build_transfer_client();
        let token = get_valid_access_token(&http, provider, oauth).await?;
        Ok(Self {
            http,
            token,
            provider: provider.clone(),
        })
    }
}

impl RemoteFiles for CloudFiles {
    fn place(&self) -> String {
        provider_name(&self.provider).to_string()
    }

    fn folder_not_found(&self) -> String {
        cloud_errors::folder_not_found(&self.provider)
    }

    async fn folder_name(&self, folder_id: &str) -> Result<Option<String>, String> {
        match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_folder_name(&self.http, &self.token, folder_id).await
            }
            CloudProvider::OneDrive => {
                onedrive_folder_name(&self.http, &self.token, folder_id).await
            }
        }
    }

    async fn find_file(&self, folder_id: &str, name: &str) -> Result<Option<String>, String> {
        Ok(match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_find_child(&self.http, &self.token, Some(folder_id), name, false)
                    .await?
                    .map(|f| f.id)
            }
            CloudProvider::OneDrive => onedrive_list_children(&self.http, &self.token, folder_id)
                .await?
                .into_iter()
                .find(|i| i.folder.is_none() && i.name == name)
                .map(|i| i.id),
        })
    }

    async fn find_folder(&self, parent_id: &str, name: &str) -> Result<Option<String>, String> {
        Ok(match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_find_child(&self.http, &self.token, Some(parent_id), name, true)
                    .await?
                    .map(|f| f.id)
            }
            CloudProvider::OneDrive => onedrive_list_children(&self.http, &self.token, parent_id)
                .await?
                .into_iter()
                .find(|i| i.folder.is_some() && i.name == name)
                .map(|i| i.id),
        })
    }

    async fn create_folder(&self, parent_id: &str, name: &str) -> Result<String, String> {
        Ok(match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_create_folder(&self.http, &self.token, Some(parent_id), name)
                    .await?
                    .id
            }
            CloudProvider::OneDrive => {
                onedrive_create_subfolder(&self.http, &self.token, parent_id, name)
                    .await?
                    .id
            }
        })
    }

    async fn list_blobs(&self, folder_id: &str) -> Result<HashMap<String, Vec<RemoteBlob>>, String> {
        let files: Vec<(String, RemoteBlob)> = match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_list_children(&self.http, &self.token, folder_id, false)
                    .await?
                    .into_iter()
                    .map(|f| {
                        let size = f.size.and_then(|s| s.parse().ok());
                        (f.name, RemoteBlob { id: f.id, size })
                    })
                    .collect()
            }
            CloudProvider::OneDrive => onedrive_list_children(&self.http, &self.token, folder_id)
                .await?
                .into_iter()
                .filter(|i| i.folder.is_none())
                .map(|i| {
                    (
                        i.name,
                        RemoteBlob {
                            id: i.id,
                            size: i.size,
                        },
                    )
                })
                .collect(),
        };
        let mut by_name: HashMap<String, Vec<RemoteBlob>> = HashMap::new();
        for (name, blob) in files {
            if is_safe_blob_filename(&name) {
                by_name.entry(name).or_default().push(blob);
            }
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
        match self.provider {
            CloudProvider::GoogleDrive => {
                gdrive_upload_bytes(&self.http, &self.token, folder_id, existing_id, name, bytes)
                    .await
            }
            CloudProvider::OneDrive => {
                onedrive_upload_bytes(&self.http, &self.token, folder_id, name, bytes).await
            }
        }
    }

    async fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        match self.provider {
            CloudProvider::GoogleDrive => gdrive_download_bytes(&self.http, &self.token, id).await,
            CloudProvider::OneDrive => onedrive_download_bytes(&self.http, &self.token, id).await,
        }
    }

    async fn delete(&self, id: &str) -> Result<bool, String> {
        match self.provider {
            CloudProvider::GoogleDrive => gdrive_delete_item(&self.http, &self.token, id).await,
            CloudProvider::OneDrive => onedrive_delete_item(&self.http, &self.token, id).await,
        }
    }
}

fn blob_hash(name: &str) -> &str {
    name.trim_end_matches(".sblob")
}

/// Step 2 of bidirectional cloud sync: uploads the merged `vault.snote`, returning its file id.
///
/// `replace_remote` deletes the cloud `vault.snote` before sending ours, instead of overwriting
/// it, so an unencrypted copy does not survive in the provider's version history.
pub async fn upload_vault_file(
    files: &impl RemoteFiles,
    folder_id: &str,
    local_vault_dir: &Path,
    remote_vault_file_id: Option<&str>,
    replace_remote: bool,
    must_be_encrypted: bool,
) -> Result<String, String> {
    let local_bytes = fs::read(local_vault_dir.join(VAULT_FILENAME))
        .map_err(|e| crate::trf!("Erro ao ler vault.snote local: {}", "Error reading the local vault.snote: {}", e))?;
    ensure_uploadable_vault(&local_bytes, must_be_encrypted)?;

    let mut existing_id = remote_vault_file_id;
    if replace_remote {
        if let Some(old_id) = existing_id.take() {
            files.delete(old_id).await?;
        }
    }
    files
        .upload(folder_id, existing_id, VAULT_FILENAME, local_bytes)
        .await
}

/// Step 3 of bidirectional cloud sync: incremental bidirectional sync of `blobs/*.sblob` under
/// `policy`. Returns how many blobs were uploaded and downloaded.
pub async fn sync_blobs(
    files: &impl RemoteFiles,
    folder_id: &str,
    local_vault_dir: &Path,
    policy: &BlobSyncPolicy,
) -> Result<(usize, usize), String> {
    let local_blobs_dir = local_vault_dir.join(BLOBS_DIRNAME);
    encrypt_local_leftovers(&local_blobs_dir, policy);
    let local_blobs = list_local_blobs(&local_blobs_dir);

    let mut blobs_uploaded = 0usize;
    let mut blobs_downloaded = 0usize;

    let remote_folder_id = match files.find_folder(folder_id, BLOBS_DIRNAME).await? {
        Some(id) => id,
        None if !local_blobs.is_empty() => files.create_folder(folder_id, BLOBS_DIRNAME).await?,
        None => return Ok((0, 0)),
    };
    let remote_blobs = files.list_blobs(&remote_folder_id).await?;

    for action in plan_blob_sync(&local_blobs, &remote_blobs, &policy.dead) {
        match action {
            BlobAction::DeleteRemote { id } => {
                files.delete(&id).await?;
            }
            BlobAction::Upload { name } => {
                let bytes = read_local_blob(&local_blobs_dir, &name)?;
                // Never send an unencrypted or corrupt attachment
                if policy.is_valid(blob_hash(&name), &bytes) {
                    files.upload(&remote_folder_id, None, &name, bytes).await?;
                    blobs_uploaded += 1;
                }
            }
            BlobAction::Download { name, id } => {
                let bytes = files.download(&id).await?;
                match policy.accept_download(blob_hash(&name), bytes) {
                    Some(bytes) => {
                        write_local_blob(&local_blobs_dir, &name, &bytes)?;
                        blobs_downloaded += 1;
                    }
                    // Checked against the content: not this attachment. The devices that hold
                    // the good copy compare only names and sizes, so left there it would never
                    // be replaced and would be fetched again at every sync. Once it is gone,
                    // one of them sends the good copy. Best effort: a place that keeps its own
                    // files (a paired computer) refuses, and nothing changes.
                    None if policy.can_check_content() => {
                        let _ = files.delete(&id).await;
                    }
                    None => {}
                }
            }
            BlobAction::Reconcile {
                name,
                mismatched,
                has_match,
            } => {
                let bytes = read_local_blob(&local_blobs_dir, &name)?;
                if policy.is_valid(blob_hash(&name), &bytes) {
                    // Ours is verified, so the cloud copy is the bad one. Delete instead of
                    // overwriting to keep it out of the version history.
                    for id in &mismatched {
                        files.delete(id).await?;
                    }
                    if !has_match {
                        files.upload(&remote_folder_id, None, &name, bytes).await?;
                        blobs_uploaded += 1;
                    }
                } else {
                    for id in &mismatched {
                        let remote_bytes = files.download(id).await?;
                        if let Some(good) = policy.accept_download(blob_hash(&name), remote_bytes) {
                            write_local_blob(&local_blobs_dir, &name, &good)?;
                            blobs_downloaded += 1;
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok((blobs_uploaded, blobs_downloaded))
}

/// Last check before `vault.snote` leaves the device: an encrypted vault is never sent in clear.
fn ensure_uploadable_vault(bytes: &[u8], must_be_encrypted: bool) -> Result<(), String> {
    let env: VaultFileEnvelope = serde_json::from_slice(bytes)
        .map_err(|e| crate::trf!("vault.snote local inválido: {}", "Invalid local vault.snote: {}", e))?;
    if must_be_encrypted && !env.encrypted {
        return Err(crate::i18n::tr(
            "Envio bloqueado: o vault.snote local está sem criptografia, mas o cofre é criptografado.",
            "Upload blocked: the local vault.snote is not encrypted, but the vault is.",
        )
        .into());
    }
    Ok(())
}

pub(crate) fn list_local_blobs(dir: &Path) -> HashMap<String, u64> {
    let Ok(entries) = fs::read_dir(dir) else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let size = e.metadata().ok()?.len();
            is_safe_blob_filename(&name).then_some((name, size))
        })
        .collect()
}

/// Encrypts attachments left unencrypted on disk inside an encrypted vault. Comparing sizes
/// with the cloud cannot catch them when the cloud copy is unencrypted too, and the app cannot
/// open them. Only the 8-byte header of each file is read unless it looks wrong.
fn encrypt_local_leftovers(dir: &Path, policy: &BlobSyncPolicy) -> usize {
    match &policy.dek {
        Some(dek) if policy.encrypted => crate::vault::encrypt_open_attachments(dir, dek, false),
        _ => 0,
    }
}

fn read_local_blob(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    fs::read(dir.join(name)).map_err(|e| crate::trf!("Erro ao ler anexo local {}: {}", "Error reading the local attachment {}: {}", name, e))
}

fn write_local_blob(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::write(dir.join(name), bytes).map_err(|e| e.to_string())
}

/// Message refusing to bring from the cloud a vault that is already listed here: importing it
/// again would leave a second copy on disk and change where the first one syncs.
/// `known` holds the id and name of the vaults on this device.
pub fn already_on_this_device(vault_id: &str, known: &[(String, String)]) -> Option<String> {
    let (_, name) = known.iter().find(|(id, _)| id == vault_id)?;
    Some(if is_pt() {
        format!("O cofre \"{name}\" já está neste aparelho. Nada foi alterado. Para guardá-lo nesta nuvem, abra o cofre e use Trocar de nuvem. Se os arquivos dele sumiram daqui, remova-o da lista antes.")
    } else {
        format!("The vault \"{name}\" is already on this device. Nothing was changed. To keep it in this cloud, open the vault and use Switch cloud. If its files are gone from here, remove it from the list first.")
    })
}

pub struct ImportedVault {
    pub vault_id: String,
    pub remote_vault_file_id: String,
    pub blobs_downloaded: usize,
}

/// Downloads an entire existing cloud vault (`vault.snote` + `blobs/*.sblob`) into `target_dir`.
/// `refuse` gets the vault's id before anything is written and may stop the import with a message.
pub async fn download_cloud_vault_to_dir(
    files: &impl RemoteFiles,
    remote_folder_id: &str,
    target_dir: &Path,
    refuse: impl FnOnce(&str) -> Option<String>,
) -> Result<ImportedVault, String> {
    if target_dir.join(VAULT_FILENAME).exists() {
        return Err(tr(
            "A pasta escolhida neste computador já contém um cofre.",
            "The chosen folder on this computer already holds a vault.",
        )
        .into());
    }
    let (vault_file_id, vault_bytes) = fetch_remote_vault(files, remote_folder_id)
        .await?
        .ok_or_else(|| {
            tr(
                "Esta pasta da nuvem ainda não tem um cofre. Sincronize primeiro o aparelho onde o cofre está.",
                "This cloud folder has no vault yet. First sync the device where the vault is.",
            )
            .to_string()
        })?;

    let envelope = read_remote_envelope(&vault_bytes)?;
    if let Some(reason) = refuse(&envelope.vault_id) {
        return Err(reason);
    }

    fs::create_dir_all(target_dir).map_err(|e| e.to_string())?;
    fs::write(target_dir.join(VAULT_FILENAME), &vault_bytes).map_err(|e| e.to_string())?;

    // Not unlocked yet: encrypted blobs can only be checked by their header. Anything skipped
    // here is fetched and fully verified by the first sync after unlocking.
    let policy = BlobSyncPolicy {
        encrypted: envelope.encrypted,
        dek: None,
        dead: HashSet::new(),
    };
    let (_up, downloaded_blobs) =
        sync_blobs(files, remote_folder_id, target_dir, &policy).await?;

    Ok(ImportedVault {
        vault_id: envelope.vault_id,
        remote_vault_file_id: vault_file_id,
        blobs_downloaded: downloaded_blobs,
    })
}

#[derive(Debug, Clone, Default)]
pub struct CloudDeleteReport {
    pub files_deleted: usize,
    pub folder_removed: bool,
    pub kept_other_files: bool,
}

/// Safely deletes vault files (`vault.snote` + `blobs/*.sblob`) from the linked cloud folder.
/// Removes the `blobs` subfolder and the linked cloud folder itself only if no unrelated files remain.
pub async fn delete_cloud_vault_files(
    cfg: &CloudSyncConfig,
    oauth: &OAuthClientSettings,
) -> Result<CloudDeleteReport, String> {
    let http = build_transfer_client();
    let token = get_valid_access_token(&http, &cfg.provider, oauth).await?;
    let mut report = CloudDeleteReport::default();

    match cfg.provider {
        CloudProvider::GoogleDrive => {
            if gdrive_folder_name(&http, &token, &cfg.remote_folder_id)
                .await?
                .is_none()
            {
                return Ok(report);
            }

            // 1. Delete vault.snote (by name in folder + fallback to cached remote_vault_file_id)
            let mut deleted_vault_ids = HashSet::new();
            let root_files = gdrive_list_children(&http, &token, &cfg.remote_folder_id, false).await?;
            for f in root_files {
                if f.name == VAULT_FILENAME {
                    if gdrive_delete_item(&http, &token, &f.id).await? {
                        report.files_deleted += 1;
                    }
                    deleted_vault_ids.insert(f.id);
                }
            }
            if let Some(ref cached_fid) = cfg.remote_vault_file_id {
                if !deleted_vault_ids.contains(cached_fid)
                    && gdrive_delete_item(&http, &token, cached_fid).await?
                {
                    report.files_deleted += 1;
                }
            }

            // 2. Delete blobs/*.sblob and remove blobs folder if empty
            if let Some(blobs_folder) = gdrive_find_child(
                &http,
                &token,
                Some(&cfg.remote_folder_id),
                BLOBS_DIRNAME,
                true,
            )
            .await?
            {
                let blob_files = gdrive_list_children(&http, &token, &blobs_folder.id, false).await?;
                for bf in blob_files {
                    if is_safe_blob_filename(&bf.name) {
                        if gdrive_delete_item(&http, &token, &bf.id).await? {
                            report.files_deleted += 1;
                        }
                    }
                }
                let remaining_in_blobs =
                    gdrive_list_all_children(&http, &token, &blobs_folder.id).await?;
                if remaining_in_blobs.is_empty() {
                    let _ = gdrive_delete_item(&http, &token, &blobs_folder.id).await?;
                }
            }

            // 3. Delete the vault cloud folder itself only if empty
            let remaining = gdrive_list_all_children(&http, &token, &cfg.remote_folder_id).await?;
            if remaining.is_empty() {
                if gdrive_delete_item(&http, &token, &cfg.remote_folder_id).await? {
                    report.folder_removed = true;
                }
            } else {
                report.kept_other_files = true;
            }
        }
        CloudProvider::OneDrive => {
            let Some(children) =
                onedrive_list_children_opt(&http, &token, &cfg.remote_folder_id).await?
            else {
                return Ok(report);
            };

            let mut blobs_folder_id: Option<String> = None;
            let mut other_root_items = 0usize;

            for item in children {
                if item.folder.is_none() && item.name == VAULT_FILENAME {
                    if onedrive_delete_item(&http, &token, &item.id).await? {
                        report.files_deleted += 1;
                    }
                } else if item.folder.is_some() && item.name == BLOBS_DIRNAME {
                    blobs_folder_id = Some(item.id);
                } else {
                    other_root_items += 1;
                }
            }

            let mut blobs_folder_kept = false;
            if let Some(bf_id) = blobs_folder_id {
                if let Some(blob_children) =
                    onedrive_list_children_opt(&http, &token, &bf_id).await?
                {
                    let mut other_blob_items = 0usize;
                    for bc in blob_children {
                        if bc.folder.is_none() && is_safe_blob_filename(&bc.name) {
                            if onedrive_delete_item(&http, &token, &bc.id).await? {
                                report.files_deleted += 1;
                            }
                        } else {
                            other_blob_items += 1;
                        }
                    }
                    if other_blob_items == 0 {
                        let _ = onedrive_delete_item(&http, &token, &bf_id).await?;
                    } else {
                        blobs_folder_kept = true;
                    }
                }
            }

            if other_root_items == 0 && !blobs_folder_kept {
                if onedrive_delete_item(&http, &token, &cfg.remote_folder_id).await? {
                    report.folder_removed = true;
                }
            } else {
                report.kept_other_files = true;
            }
        }
    }

    Ok(report)
}

pub(crate) fn is_safe_blob_filename(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".sblob") else {
        return false;
    };
    stem.len() >= 16 && stem.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_a_drive_search_cannot_end_its_own_quotes() {
        assert_eq!(gdrive_query_text("Meu cofre"), "Meu cofre");
        assert_eq!(gdrive_query_text("d'Avila"), "d\\'Avila");
        // A backslash at the end would otherwise escape the closing quote of the search
        assert_eq!(gdrive_query_text("notas\\"), "notas\\\\");
        // ... and one before a quote would otherwise leave that quote unescaped
        assert_eq!(gdrive_query_text("a\\' or name contains 'b"), "a\\\\\\' or name contains \\'b");
    }

    /// One-request HTTP server that answers `status` and hands back what it received.
    async fn revoke_against(status: &str, rec: &OAuthTokenRecord) -> (bool, String) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/revoke", listener.local_addr().unwrap());
        let reply = format!(
            "HTTP/1.1 {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            status
        );
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap();
            stream.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        let revoked = revoke_google_token(&build_http_client(), &url, rec).await;
        (revoked, server.await.unwrap())
    }

    #[test]
    fn disconnecting_revokes_the_refresh_token_at_google() {
        let rec = OAuthTokenRecord {
            access_token: "acesso".into(),
            refresh_token: Some("renovacao".into()),
            expires_at_epoch: 0,
            account_email: None,
            account_name: None,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (revoked, request) = revoke_against("200 OK", &rec).await;
            assert!(revoked);
            assert!(request.starts_with("POST /revoke"));
            assert!(request.ends_with("token=renovacao"));

            // Already expired or revoked: nothing left to cancel
            assert!(revoke_against("400 Bad Request", &rec).await.0);
            // Not confirmed: the user is told to remove the access by hand
            assert!(!revoke_against("503 Service Unavailable", &rec).await.0);

            let only_access = OAuthTokenRecord { refresh_token: None, ..rec.clone() };
            assert!(revoke_against("200 OK", &only_access).await.1.ends_with("token=acesso"));
        });
    }

    #[test]
    fn listing_pages_carry_their_continuation() {
        let more: GDriveFileList =
            serde_json::from_str(r#"{"nextPageToken":"abc","files":[{"id":"1","name":"a"}]}"#)
                .unwrap();
        assert_eq!(more.next_page_token.as_deref(), Some("abc"));
        let last: GDriveFileList = serde_json::from_str(r#"{"files":[]}"#).unwrap();
        assert!(last.next_page_token.is_none());

        let more: OneDriveChildren = serde_json::from_str(
            r#"{"value":[{"id":"1","name":"a"}],"@odata.nextLink":"https://graph.microsoft.com/v1.0/next"}"#,
        )
        .unwrap();
        assert_eq!(
            more.next_link.as_deref(),
            Some("https://graph.microsoft.com/v1.0/next")
        );
        let last: OneDriveChildren = serde_json::from_str(r#"{"value":[]}"#).unwrap();
        assert!(last.next_link.is_none());
    }

    #[test]
    fn token_is_only_sent_back_to_the_provider() {
        assert!(is_graph_url("https://graph.microsoft.com/v1.0/me/drive/items/x/children?$skiptoken=1"));
        assert!(!is_graph_url("http://graph.microsoft.com/v1.0/x"));
        assert!(!is_graph_url("https://graph.microsoft.com.evil.example/x"));
        assert!(!is_graph_url("not a url"));

        assert!(is_google_upload_url(
            "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&upload_id=x"
        ));
        assert!(!is_google_upload_url("http://www.googleapis.com/upload"));
        assert!(!is_google_upload_url("https://evilgoogleapis.com/upload"));
        assert!(!is_google_upload_url("https://www.googleapis.com.evil.example/upload"));
    }

    #[test]
    fn pkce_pair_generates_valid_rfc7636_challenge() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!(verifier.len() >= 43);
        assert!(challenge.len() >= 43);
        assert!(!verifier.contains('='));
        assert!(!challenge.contains('='));
        // Re-verify S256
        let mut hasher = Sha256::new();
        hasher.update(verifier.as_bytes());
        assert_eq!(challenge, B64URL.encode(hasher.finalize()));
    }

    #[test]
    fn parses_oauth_callback_request_line() {
        let (code, state) =
            parse_oauth_callback_request("GET /callback?code=abc123&state=xyz789 HTTP/1.1")
                .expect("valid callback");
        assert_eq!(code, "abc123");
        assert_eq!(state, "xyz789");

        let err =
            parse_oauth_callback_request("GET /callback?error=access_denied HTTP/1.1").unwrap_err();
        assert!(err.contains("access_denied"));
    }

    fn remote(list: &[(&str, &str, u64)]) -> HashMap<String, Vec<RemoteBlob>> {
        let mut map: HashMap<String, Vec<RemoteBlob>> = HashMap::new();
        for (name, id, size) in list {
            map.entry(name.to_string()).or_default().push(RemoteBlob {
                id: id.to_string(),
                size: Some(*size),
            });
        }
        map
    }

    #[test]
    fn blob_with_same_name_but_other_size_is_not_considered_synced() {
        // Encrypting a blob adds 48 bytes and keeps its name
        let local = HashMap::from([("aa.sblob".to_string(), 148u64)]);
        let plan = plan_blob_sync(&local, &remote(&[("aa.sblob", "old", 100)]), &HashSet::new());
        assert_eq!(
            plan,
            vec![BlobAction::Reconcile {
                name: "aa.sblob".into(),
                mismatched: vec!["old".into()],
                has_match: false,
            }]
        );

        // A leftover next to an already correct copy must go too, without another upload
        let plan = plan_blob_sync(
            &local,
            &remote(&[("aa.sblob", "old", 100), ("aa.sblob", "new", 148)]),
            &HashSet::new(),
        );
        assert_eq!(
            plan,
            vec![BlobAction::Reconcile {
                name: "aa.sblob".into(),
                mismatched: vec!["old".into()],
                has_match: true,
            }]
        );

        let synced = plan_blob_sync(&local, &remote(&[("aa.sblob", "new", 148)]), &HashSet::new());
        assert!(synced.is_empty());
    }

    #[test]
    fn blobs_of_deleted_notes_are_removed_from_cloud_and_never_transferred() {
        let dead = HashSet::from(["aa".to_string(), "bb".to_string()]);
        let local = HashMap::from([("bb.sblob".to_string(), 10u64), ("cc.sblob".to_string(), 10)]);
        let plan = plan_blob_sync(&local, &remote(&[("aa.sblob", "ra", 10)]), &dead);
        assert_eq!(plan.len(), 2);
        assert!(plan.contains(&BlobAction::DeleteRemote { id: "ra".into() }));
        assert!(plan.contains(&BlobAction::Upload { name: "cc.sblob".into() }));
    }

    #[test]
    fn missing_blobs_are_still_uploaded_and_downloaded() {
        let local = HashMap::from([("aa.sblob".to_string(), 10u64)]);
        let plan = plan_blob_sync(&local, &remote(&[("bb.sblob", "rb", 10)]), &HashSet::new());
        assert_eq!(plan.len(), 2);
        assert!(plan.contains(&BlobAction::Upload { name: "aa.sblob".into() }));
        assert!(plan.contains(&BlobAction::Download {
            name: "bb.sblob".into(),
            id: "rb".into()
        }));
    }

    #[test]
    fn unencrypted_vault_file_is_never_uploaded_for_an_encrypted_vault() {
        let open = br#"{"magic":"ANOTE_VAULT_V1","version":1,"vaultId":"v","encrypted":false,"keySlots":[]}"#;
        assert!(ensure_uploadable_vault(open, true).is_err());
        assert!(ensure_uploadable_vault(open, false).is_ok());
        assert!(ensure_uploadable_vault(b"truncated", false).is_err());
    }

    #[test]
    fn unencrypted_leftovers_inside_an_encrypted_vault_are_encrypted_in_place() {
        use crate::crypto::{decrypt_blob, encrypt_blob, sha256_hex, Dek};

        let dir = std::env::temp_dir().join(format!("anote_leftover_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let dek = Dek::generate();
        let policy = BlobSyncPolicy {
            encrypted: true,
            dek: Some(dek.clone()),
            dead: HashSet::new(),
        };

        // Same size as an unencrypted cloud copy would have: size comparison sees nothing wrong
        let leftover = dir.join(format!("{}.sblob", sha256_hex(b"anexo secreto")));
        fs::write(&leftover, b"anexo secreto").unwrap();
        let healthy = dir.join(format!("{}.sblob", sha256_hex(b"outro anexo")));
        let healthy_bytes = encrypt_blob(&dek, b"outro anexo").unwrap();
        fs::write(&healthy, &healthy_bytes).unwrap();
        let tampered = dir.join(format!("{}.sblob", "a".repeat(64)));
        fs::write(&tampered, b"conteudo que nao bate com o nome").unwrap();

        assert_eq!(encrypt_local_leftovers(&dir, &policy), 1);
        assert_eq!(
            decrypt_blob(&dek, &fs::read(&leftover).unwrap()).unwrap(),
            b"anexo secreto"
        );
        assert_eq!(fs::read(&healthy).unwrap(), healthy_bytes);
        assert_eq!(fs::read(&tampered).unwrap(), b"conteudo que nao bate com o nome");
        assert_eq!(encrypt_local_leftovers(&dir, &policy), 0, "nothing left to repair");
        assert_eq!(list_local_blobs(&dir).len(), 3, "no temporary file left behind");

        // Open vaults and vaults not unlocked yet are never touched
        let plain = dir.join(format!("{}.sblob", sha256_hex(b"aberto")));
        fs::write(&plain, b"aberto").unwrap();
        for (encrypted, dek) in [(false, None), (true, None)] {
            let other = BlobSyncPolicy {
                encrypted,
                dek,
                dead: HashSet::new(),
            };
            assert_eq!(encrypt_local_leftovers(&dir, &other), 0);
        }
        assert_eq!(fs::read(&plain).unwrap(), b"aberto");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_listings_expose_file_sizes() {
        let g: GDriveFileList = serde_json::from_str(
            r#"{"files":[{"id":"1","name":"a.sblob","size":"148"},{"id":"2","name":"pasta"}]}"#,
        )
        .unwrap();
        assert_eq!(g.files[0].size.as_deref(), Some("148"));
        assert!(g.files[1].size.is_none());
        let o: OneDriveChildren =
            serde_json::from_str(r#"{"value":[{"id":"1","name":"a.sblob","size":148}]}"#).unwrap();
        assert_eq!(o.value[0].size, Some(148));
    }

    #[test]
    fn safe_blob_filename_rejects_traversal() {
        assert!(is_safe_blob_filename("0123456789abcdef0123456789abcdef.sblob"));
        assert!(!is_safe_blob_filename("../evil.sblob"));
        assert!(!is_safe_blob_filename("short.sblob"));
        assert!(!is_safe_blob_filename("notes.txt"));
    }
}
