//! Turns what Google Drive and OneDrive answer into text that says what happened and what to do.
//!
//! The first line of every message is for the user. The lines after it, when there are any, are
//! the technical detail, which the window keeps collapsed (see `splitError` in `src/cloud.ts`).

use reqwest::StatusCode;

use crate::i18n::{is_pt, tr};
use crate::models::CloudProvider;

const MAX_DETAIL_CHARS: usize = 600;

pub fn provider_name(provider: &CloudProvider) -> &'static str {
    match provider {
        CloudProvider::GoogleDrive => "Google Drive",
        CloudProvider::OneDrive => "OneDrive",
    }
}

/// What the request that failed was about: decides what a "not found" answer means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The cloud folder of the vault.
    Folder,
    /// One file inside it, or the account as a whole.
    File,
    /// Sign-in, or renewing it.
    SignIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    FolderNotFound,
    FileNotFound,
    SessionExpired,
    ClientRejected,
    ApiDisabled,
    NoPermission,
    StorageFull,
    TooManyRequests,
    ProviderDown,
    Unknown,
}

fn classify(status: StatusCode, body: &str, target: Target) -> Failure {
    let has = |needles: &[&str]| needles.iter().any(|n| body.contains(n));

    if has(&["invalid_client", "unauthorized_client"]) {
        return Failure::ClientRejected;
    }
    if has(&["invalid_grant"]) {
        return Failure::SessionExpired;
    }
    if status == StatusCode::INSUFFICIENT_STORAGE
        || has(&["storageQuotaExceeded", "insufficientStorage", "quotaLimitReached"])
    {
        return Failure::StorageFull;
    }
    if status == StatusCode::TOO_MANY_REQUESTS
        || has(&["rateLimitExceeded", "userRateLimitExceeded", "activityLimitReached"])
    {
        return Failure::TooManyRequests;
    }
    if has(&["accessNotConfigured", "SERVICE_DISABLED"]) {
        return Failure::ApiDisabled;
    }
    match status {
        StatusCode::NOT_FOUND if target == Target::Folder => Failure::FolderNotFound,
        StatusCode::NOT_FOUND if target == Target::File => Failure::FileNotFound,
        StatusCode::UNAUTHORIZED => Failure::SessionExpired,
        StatusCode::FORBIDDEN => Failure::NoPermission,
        s if s.is_server_error() => Failure::ProviderDown,
        _ => Failure::Unknown,
    }
}

fn describe(failure: Failure, provider: &CloudProvider) -> String {
    let p = provider_name(provider);
    let pt = is_pt();
    match failure {
        Failure::FolderNotFound => return folder_not_found(provider),
        Failure::FileNotFound if pt => format!("Um arquivo deste cofre não foi encontrado no {p}; ele pode ter sido trocado por outro aparelho. Sincronize de novo."),
        Failure::FileNotFound => format!("A file of this vault was not found on {p}; another device may have replaced it. Sync again."),
        Failure::SessionExpired if pt => format!("A autorização do {p} expirou ou foi revogada. Suas notas neste aparelho estão intactas. Em Contas conectadas, desconecte o {p} e conecte de novo."),
        Failure::SessionExpired => format!("The {p} authorization expired or was revoked. Your notes on this device are intact. Under Connected accounts, disconnect {p} and connect it again."),
        Failure::ClientRejected if pt => format!("O {p} não aceitou o Client ID ou a chave secreta. Confira os dois em Avançado e conecte de novo."),
        Failure::ClientRejected => format!("{p} did not accept the Client ID or the client secret. Check both under Advanced and connect again."),
        Failure::ApiDisabled if pt => format!("A API do {p} não está ativada no projeto do seu Client ID. Ative-a no painel do provedor, espere alguns minutos e tente de novo."),
        Failure::ApiDisabled => format!("The {p} API is not enabled in your Client ID's project. Enable it in the provider's console, wait a few minutes and try again."),
        Failure::NoPermission if pt => format!("O {p} não deu permissão ao A Note. Em Contas conectadas, desconecte o {p}, conecte de novo e aceite todas as permissões pedidas."),
        Failure::NoPermission => format!("{p} did not give A Note permission. Under Connected accounts, disconnect {p}, connect again and accept every permission requested."),
        Failure::StorageFull if pt => format!("Não há espaço livre no seu {p}. Libere espaço na conta e sincronize de novo."),
        Failure::StorageFull => format!("There is no free space on your {p}. Free some space in the account and sync again."),
        Failure::TooManyRequests if pt => format!("O {p} pediu uma pausa por excesso de acessos. Espere alguns minutos e tente de novo."),
        Failure::TooManyRequests => format!("{p} asked for a pause because of too many requests. Wait a few minutes and try again."),
        Failure::ProviderDown if pt => format!("O {p} está com problemas no momento. Suas notas neste aparelho estão intactas. Tente de novo mais tarde."),
        Failure::ProviderDown => format!("{p} is having problems right now. Your notes on this device are intact. Try again later."),
        Failure::Unknown if pt => format!("O {p} recusou o pedido. Suas notas neste aparelho estão intactas. Tente de novo; se continuar, veja o detalhe técnico."),
        Failure::Unknown => format!("{p} refused the request. Your notes on this device are intact. Try again; if it continues, see the technical detail."),
    }
}

pub fn folder_not_found(provider: &CloudProvider) -> String {
    let p = provider_name(provider);
    if is_pt() {
        format!("A pasta deste cofre não foi encontrada no {p}. Suas notas neste aparelho estão intactas. Escolha a pasta de novo em Trocar de nuvem.")
    } else {
        format!("This vault's folder was not found on {p}. Your notes on this device are intact. Choose the folder again under Switch cloud.")
    }
}

fn with_detail(message: String, detail: &str) -> String {
    let detail = detail.trim();
    if detail.is_empty() {
        return message;
    }
    let short: String = detail.chars().take(MAX_DETAIL_CHARS).collect();
    format!("{message}\n{short}")
}

pub fn from_answer(
    provider: &CloudProvider,
    target: Target,
    status: StatusCode,
    body: &str,
) -> String {
    let detail = format!("HTTP {}: {}", status.as_u16(), body.trim());
    with_detail(describe(classify(status, body, target), provider), &detail)
}

/// Message for an answer that is not a success.
pub async fn from_response(
    provider: &CloudProvider,
    target: Target,
    resp: reqwest::Response,
) -> String {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    from_answer(provider, target, status, &body)
}

/// Message for a request that got no answer, or one that could not be read.
pub fn from_request(provider: &CloudProvider, err: reqwest::Error) -> String {
    use std::error::Error;
    let p = provider_name(provider);
    let unreadable = err.is_decode();
    // The address can carry an upload session id, which works as a credential
    let err = err.without_url();
    let mut detail = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        detail.push_str(" | ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    let message = match (unreadable, is_pt()) {
        (true, true) => format!("O {p} respondeu algo que o A Note não entendeu. Tente de novo mais tarde."),
        (true, false) => format!("{p} answered something A Note did not understand. Try again later."),
        (false, true) => format!("Não foi possível falar com o {p}. Suas notas neste aparelho estão intactas. Confira a internet e tente de novo."),
        (false, false) => format!("Could not reach {p}. Your notes on this device are intact. Check your internet connection and try again."),
    };
    with_detail(message, &detail)
}

pub fn not_connected(provider: &CloudProvider) -> String {
    let p = provider_name(provider);
    if is_pt() {
        format!("Nenhuma conta do {p} está conectada neste aparelho. Conecte em Contas conectadas.")
    } else {
        format!("No {p} account is connected on this device. Connect one under Connected accounts.")
    }
}

pub fn session_expired(provider: &CloudProvider) -> String {
    describe(Failure::SessionExpired, provider)
}

/// The folder holds the `vault.snote` of a different vault.
pub fn other_vault() -> String {
    tr(
        "Esta pasta da nuvem guarda outro cofre. Nada foi alterado. Escolha outra pasta ou crie uma nova.",
        "This cloud folder holds another vault. Nothing was changed. Choose another folder or create a new one.",
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOGLE: CloudProvider = CloudProvider::GoogleDrive;

    #[test]
    fn missing_folder_is_explained_without_json_in_the_first_line() {
        // What Google answered when the linked folder id was actually a OneDrive one
        let body = r#"{
  "error": { "code": 404, "message": "File not found: .",
    "errors": [{ "message": "File not found: .", "reason": "notFound", "location": "fileId" }] }
}"#;
        let msg = from_answer(&GOOGLE, Target::Folder, StatusCode::NOT_FOUND, body);
        let (first, detail) = msg.split_once('\n').unwrap();
        assert_eq!(first, folder_not_found(&GOOGLE));
        assert!(!first.contains('{') && !first.contains("404"));
        assert!(detail.starts_with("HTTP 404") && detail.contains("fileId"));
    }

    #[test]
    fn answers_are_told_apart_by_what_the_user_has_to_do() {
        let check = |status: u16, body: &str, target, expected| {
            let status = StatusCode::from_u16(status).unwrap();
            assert_eq!(classify(status, body, target), expected, "{status} {body}");
        };
        check(404, "", Target::Folder, Failure::FolderNotFound);
        check(404, "", Target::File, Failure::FileNotFound);
        check(401, "InvalidAuthenticationToken", Target::File, Failure::SessionExpired);
        check(400, r#"{"error":"invalid_grant"}"#, Target::SignIn, Failure::SessionExpired);
        check(401, r#"{"error":"invalid_client"}"#, Target::SignIn, Failure::ClientRejected);
        check(403, "accessNotConfigured", Target::Folder, Failure::ApiDisabled);
        check(403, "storageQuotaExceeded", Target::File, Failure::StorageFull);
        check(507, "", Target::File, Failure::StorageFull);
        check(403, "userRateLimitExceeded", Target::File, Failure::TooManyRequests);
        check(429, "", Target::File, Failure::TooManyRequests);
        check(403, "accessDenied", Target::Folder, Failure::NoPermission);
        check(503, "", Target::SignIn, Failure::ProviderDown);
        check(400, "", Target::File, Failure::Unknown);
    }

    #[test]
    fn every_message_is_a_single_line_naming_the_provider() {
        use Failure::*;
        for failure in [
            FolderNotFound, FileNotFound, SessionExpired, ClientRejected, ApiDisabled, NoPermission,
            StorageFull, TooManyRequests, ProviderDown, Unknown,
        ] {
            let msg = describe(failure, &CloudProvider::OneDrive);
            assert!(msg.contains("OneDrive") && !msg.contains('\n'), "{msg}");
        }
    }

    #[test]
    fn technical_detail_is_cut_short() {
        let msg = from_answer(&GOOGLE, Target::File, StatusCode::BAD_REQUEST, &"á".repeat(5000));
        let (_, detail) = msg.split_once('\n').unwrap();
        assert_eq!(detail.chars().count(), MAX_DETAIL_CHARS);
    }
}
