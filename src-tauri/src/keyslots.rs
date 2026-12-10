use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use zeroize::Zeroize;

use crate::crypto::{
    create_key_slot_bytes, derive_keyfile_secret, generate_keyfile_content, generate_random_32,
    try_unwrap_key_slot_bytes, unlock_order, Dek,
};
use crate::dpapi;
use crate::models::{AuthCapabilities, KeySlot, KeySlotKind, VaultFileEnvelope};

/// A vault key recovered through a key slot, plus which slot released it, so the caller can
/// refuse slots that were revoked on another device.
pub struct UnwrappedKey {
    pub dek: Dek,
    pub slot_id: String,
}

const HELLO_STORE_FILENAME: &str = "hello_slots.json";

pub fn device_name() -> String {
    #[cfg(target_os = "android")]
    {
        return crate::android_biometric::get_device_model();
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Este PC".to_string())
    }
}

pub fn get_auth_capabilities() -> AuthCapabilities {
    AuthCapabilities {
        windows_hello_available: is_windows_hello_available(),
        fido2_available: is_fido2_available(),
        device_name: device_name(),
    }
}

// ============================================================================
// 1. KEYFILE (Arquivo-Chave — sozinho ou combinado com senha-mestra)
// ============================================================================

pub fn generate_keyfile_to_path(dest_path: &Path) -> Result<String, String> {
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| crate::trf!("Erro ao criar pasta: {}", "Error creating the folder: {}", e))?;
    }
    let content = generate_keyfile_content();
    fs::write(dest_path, &content)
        .map_err(|e| crate::trf!("Erro ao salvar arquivo-chave (.skey): {}", "Error saving the keyfile (.skey): {}", e))?;
    Ok(dest_path.to_string_lossy().to_string())
}

pub fn create_keyfile_slot(
    dek: &Dek,
    keyfile_path: &Path,
    label: String,
    password_for_2fa: Option<&str>,
) -> Result<KeySlot, String> {
    let bytes = fs::read(keyfile_path)
        .map_err(|e| crate::trf!("Não foi possível ler o arquivo-chave: {}", "Could not read the keyfile: {}", e))?;
    if bytes.is_empty() {
        return Err(crate::i18n::tr("O arquivo-chave selecionado está vazio.", "The selected keyfile is empty.").into());
    }

    let requires_password = match password_for_2fa {
        Some(p) if !p.is_empty() => {
            if p.len() < 4 {
                return Err(
                    crate::i18n::tr("Para combinar arquivo-chave + senha, informe uma senha de pelo menos 4 caracteres.", "To combine a keyfile with a password, enter a password of at least 4 characters.")
                        .into(),
                );
            }
            true
        }
        _ => false,
    };

    let mut secret = derive_keyfile_secret(
        &bytes,
        if requires_password {
            password_for_2fa
        } else {
            None
        },
    );

    let default_label = keyfile_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| crate::i18n::tr("Arquivo-Chave", "Keyfile").to_string());
    let final_label = if label.trim().is_empty() {
        if requires_password {
            crate::trf!("{} + Senha", "{} + Password", default_label)
        } else {
            default_label
        }
    } else {
        label.trim().to_string()
    };

    let mut slot = create_key_slot_bytes(dek, &secret, KeySlotKind::Keyfile, final_label)
        .map_err(|e| e.to_string())?;
    secret.zeroize();
    slot.requires_password = requires_password;
    Ok(slot)
}

pub fn try_unwrap_with_keyfile(
    envelope: &VaultFileEnvelope,
    keyfile_path: &Path,
    password: Option<&str>,
) -> Result<UnwrappedKey, String> {
    let bytes = fs::read(keyfile_path)
        .map_err(|e| crate::trf!("Não foi possível ler o arquivo-chave: {}", "Could not read the keyfile: {}", e))?;
    if bytes.is_empty() {
        return Err(crate::i18n::tr("O arquivo-chave selecionado está vazio.", "The selected keyfile is empty.").into());
    }

    let keyfile_slots: Vec<&KeySlot> = unlock_order(
        envelope
            .key_slots
            .iter()
            .filter(|s| s.kind == KeySlotKind::Keyfile),
    );

    if keyfile_slots.is_empty() {
        return Err(crate::i18n::tr("Este cofre não possui nenhum Arquivo-Chave cadastrado.", "This vault has no keyfile.").into());
    }

    let pwd = password.filter(|p| !p.is_empty());
    let mut solo_secret = derive_keyfile_secret(&bytes, None);
    let mut combo_secret = pwd.map(|p| derive_keyfile_secret(&bytes, Some(p)));

    let mut found: Option<UnwrappedKey> = None;
    let mut saw_2fa_without_pwd = false;

    for slot in &keyfile_slots {
        if slot.requires_password {
            if let Some(ref c) = combo_secret {
                if let Ok(dek) = try_unwrap_key_slot_bytes(slot, c) {
                    found = Some(UnwrappedKey {
                        dek,
                        slot_id: slot.id.clone(),
                    });
                    break;
                }
            } else {
                saw_2fa_without_pwd = true;
            }
        } else if let Ok(dek) = try_unwrap_key_slot_bytes(slot, &solo_secret) {
            found = Some(UnwrappedKey {
                dek,
                slot_id: slot.id.clone(),
            });
            break;
        }
    }

    solo_secret.zeroize();
    if let Some(ref mut c) = combo_secret {
        c.zeroize();
    }

    if let Some(key) = found {
        return Ok(key);
    }

    if saw_2fa_without_pwd {
        return Err(
            crate::i18n::tr("Este arquivo-chave exige também a senha que foi combinada com ele no cadastro (não a senha-mestra). Digite essa senha e tente novamente.", "This keyfile also needs the password it was combined with when it was added (not the master password). Enter that password and try again.")
                .into(),
        );
    }

    Err(crate::i18n::tr("Arquivo-chave (ou senha combinada) incorreto para este cofre.", "Wrong keyfile (or combined password) for this vault.").into())
}

// ============================================================================
// 2. WINDOWS HELLO (Biometria / PIN nativo + DPAPI local)
// ============================================================================

fn hello_store_path() -> PathBuf {
    crate::paths::app_config_dir().join(HELLO_STORE_FILENAME)
}

fn load_hello_store() -> HashMap<String, String> {
    let path = hello_store_path();
    let Ok(raw) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_hello_store(store: &HashMap<String, String>) -> Result<(), String> {
    let path = hello_store_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    // A cut file would lose every Windows Hello / biometrics link of this device
    crate::vault::atomic_write(&path, json.as_bytes()).map_err(|e| e.to_string())
}

pub fn has_local_biometric_slot_for(slots: &[crate::models::KeySlotInfo]) -> bool {
    let store = load_hello_store();
    if store.is_empty() {
        return false;
    }
    slots
        .iter()
        .any(|s| s.kind == KeySlotKind::WindowsHello && store.contains_key(&s.id))
}

pub fn cleanup_windows_hello_local_secret(slot_id: &str) {
    #[cfg(target_os = "android")]
    crate::android_biometric::delete_key(slot_id);

    let mut store = load_hello_store();
    if store.remove(slot_id).is_some() {
        let _ = save_hello_store(&store);
    }
}

#[cfg(target_os = "windows")]
pub fn is_windows_hello_available() -> bool {
    use windows::Security::Credentials::UI::{
        UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

    let res = (|| -> windows::core::Result<bool> {
        let op = UserConsentVerifier::CheckAvailabilityAsync()?;
        let avail = op.get()?;
        Ok(avail == UserConsentVerifierAvailability::Available)
    })();

    res.unwrap_or(false)
}

#[cfg(target_os = "android")]
pub fn is_windows_hello_available() -> bool {
    crate::android_biometric::is_available()
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn is_windows_hello_available() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn request_windows_hello_verification(
    hwnd_raw: Option<isize>,
    prompt_message: &str,
) -> Result<(), String> {
    use std::ffi::c_void;
    use windows::core::{factory, HSTRING};
    use windows::Foundation::IAsyncOperation;
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::{
        IUserConsentVerifierInterop, RoInitialize, RO_INIT_MULTITHREADED,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

    let hwnd = match hwnd_raw {
        Some(h) if h != 0 => HWND(h as *mut c_void),
        _ => unsafe { GetForegroundWindow() },
    };

    let msg = HSTRING::from(prompt_message);
    let interop: IUserConsentVerifierInterop = factory::<
        UserConsentVerifier,
        IUserConsentVerifierInterop,
    >()
    .map_err(|e| crate::trf!("Falha ao inicializar interface Windows Hello (Interop): {}", "Failed to start the Windows Hello interface (Interop): {}", e))?;

    let op: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        interop
            .RequestVerificationForWindowAsync(hwnd, &msg)
            .map_err(|e| crate::trf!("Erro ao abrir diálogo do Windows Hello: {}", "Error opening the Windows Hello dialog: {}", e))?
    };

    let result = op
        .get()
        .map_err(|e| crate::trf!("Falha ao aguardar confirmação do Windows Hello: {}", "Failed while waiting for Windows Hello confirmation: {}", e))?;

    if result == UserConsentVerificationResult::Verified {
        Ok(())
    } else if result == UserConsentVerificationResult::Canceled {
        Err(crate::i18n::tr("Verificação do Windows Hello cancelada pelo usuário.", "Windows Hello verification was canceled.").into())
    } else if result == UserConsentVerificationResult::DeviceNotPresent
        || result == UserConsentVerificationResult::NotConfiguredForUser
    {
        Err(crate::i18n::tr("Windows Hello (PIN ou biometria) não está configurado neste computador.", "Windows Hello (PIN or biometrics) is not set up on this computer.").into())
    } else if result == UserConsentVerificationResult::RetriesExhausted {
        Err("Muitas tentativas incorretas no Windows Hello.".into())
    } else {
        Err(crate::i18n::tr("Verificação do Windows Hello não foi aprovada.", "Windows Hello verification was not approved.").into())
    }
}

#[cfg(not(target_os = "windows"))]
pub fn request_windows_hello_verification(
    _hwnd_raw: Option<isize>,
    _prompt_message: &str,
) -> Result<(), String> {
    Err(crate::i18n::tr("Windows Hello está disponível apenas no Windows.", "Windows Hello is only available on Windows.").into())
}

pub fn enroll_windows_hello_slot(
    hwnd_raw: Option<isize>,
    dek: &Dek,
    vault_name: &str,
    label: Option<String>,
) -> Result<KeySlot, String> {
    #[cfg(target_os = "android")]
    {
        let _ = hwnd_raw;
        if !crate::android_biometric::is_available() {
            return Err(
                crate::i18n::tr("Biometria forte (impressão digital) não está configurada neste aparelho Android.", "Strong biometrics (fingerprint) is not set up on this Android device.")
                    .into(),
            );
        }

        let dev = device_name();
        let final_label = label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| {
                if crate::i18n::is_pt() {
                    format!("Biometria ({})", dev)
                } else {
                    format!("Biometrics ({})", dev)
                }
            });

        let mut raw_secret = generate_random_32();
        let mut slot =
            create_key_slot_bytes(dek, &raw_secret, KeySlotKind::WindowsHello, final_label)
                .map_err(|e| e.to_string())?;
        slot.device_name = Some(dev);

        let title = crate::i18n::tr("Ativar Biometria", "Enable Biometrics");
        let subtitle = if crate::i18n::is_pt() {
            format!("Cofre \"{}\"", vault_name)
        } else {
            format!("Vault \"{}\"", vault_name)
        };
        let cancel = crate::i18n::tr("Cancelar", "Cancel");

        let sealed_res = crate::android_biometric::encrypt_with_biometric(
            &slot.id,
            &raw_secret,
            title,
            &subtitle,
            cancel,
        );
        raw_secret.zeroize();
        let sealed_b64 = sealed_res?;

        let mut store = load_hello_store();
        store.insert(slot.id.clone(), sealed_b64);
        save_hello_store(&store)?;

        return Ok(slot);
    }

    #[cfg(not(target_os = "android"))]
    {
        if !is_windows_hello_available() {
            return Err(
                crate::i18n::tr("Windows Hello não está disponível ou configurado neste PC. Configure PIN ou biometria nas Configurações do Windows.", "Windows Hello is not available or not set up on this PC. Set up a PIN or biometrics in Windows Settings.")
                    .into(),
            );
        }

        request_windows_hello_verification(
            hwnd_raw,
            &crate::trf!(
                "Confirme sua identidade para ativar o Windows Hello no cofre \"{}\"", "Confirm your identity to turn on Windows Hello for the vault \"{}\"",
                vault_name
            ),
        )?;

        let mut raw_secret = generate_random_32();
        let sealed_b64 = dpapi::protect_bytes_b64(&raw_secret)?;

        let dev = device_name();
        let final_label = label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| format!("Windows Hello ({})", dev));

        let mut slot =
            create_key_slot_bytes(dek, &raw_secret, KeySlotKind::WindowsHello, final_label)
                .map_err(|e| e.to_string())?;
        raw_secret.zeroize();
        slot.device_name = Some(dev);

        let mut store = load_hello_store();
        store.insert(slot.id.clone(), sealed_b64);
        save_hello_store(&store)?;

        Ok(slot)
    }
}

pub fn try_unwrap_with_windows_hello(
    hwnd_raw: Option<isize>,
    envelope: &VaultFileEnvelope,
    vault_name: &str,
) -> Result<UnwrappedKey, String> {
    let store = load_hello_store();
    let matching_slots: Vec<(&KeySlot, &String)> = envelope
        .key_slots
        .iter()
        .filter(|s| s.kind == KeySlotKind::WindowsHello)
        .filter_map(|s| store.get(&s.id).map(|sealed| (s, sealed)))
        .collect();

    #[cfg(target_os = "android")]
    {
        let _ = hwnd_raw;
        if matching_slots.is_empty() {
            return Err(
                crate::i18n::tr("Nenhuma biometria vinculada neste aparelho para este cofre. Destrave com a senha-mestra ou a Chave de Recuperação e ative a biometria em Configurações > Proteção.", "No biometrics is linked to this vault on this device. Unlock it with the master password or the Recovery Key and turn on biometrics in Settings > Protection.")
                    .into(),
            );
        }

        let title = crate::i18n::tr("Desbloquear A Note", "Unlock A Note");
        let subtitle = if crate::i18n::is_pt() {
            format!("Cofre \"{}\"", vault_name)
        } else {
            format!("Vault \"{}\"", vault_name)
        };
        let cancel = crate::i18n::tr("Usar outro método", "Use another method");

        let mut last_err =
            crate::i18n::tr("Não foi possível destravar o cofre com a biometria deste aparelho.", "Could not unlock the vault with this device's biometrics.").to_string();
        for (slot, sealed_b64) in matching_slots {
            match crate::android_biometric::decrypt_with_biometric(
                &slot.id,
                sealed_b64,
                title,
                &subtitle,
                cancel,
            ) {
                Ok(mut secret) => {
                    let res = try_unwrap_key_slot_bytes(slot, &secret);
                    secret.zeroize();
                    if let Ok(dek) = res {
                        return Ok(UnwrappedKey {
                            dek,
                            slot_id: slot.id.clone(),
                        });
                    }
                }
                Err(failure) => {
                    // The key behind this link is gone: forget the link, so the app stops
                    // offering biometrics for a slot this device can no longer open
                    if failure.key_gone {
                        cleanup_windows_hello_local_secret(&slot.id);
                    }
                    last_err = failure.message;
                    // If user explicitly canceled, stop immediately without prompting again
                    if last_err.contains("cancelada") || last_err.contains("canceled") {
                        break;
                    }
                }
            }
        }
        return Err(last_err);
    }

    #[cfg(not(target_os = "android"))]
    {
        if matching_slots.is_empty() {
            return Err(
                crate::i18n::tr("Nenhum vínculo do Windows Hello encontrado neste computador para este cofre. Destrave com sua senha-mestra e ative o Windows Hello nas Configurações.", "Windows Hello is not linked to this vault on this computer. Unlock it with your master password and turn on Windows Hello in Settings.")
                    .into(),
            );
        }

        request_windows_hello_verification(
            hwnd_raw,
            &if crate::i18n::is_pt() {
                format!("Desbloquear cofre \"{}\" no A Note", vault_name)
            } else {
                format!("Unlock vault \"{}\" in A Note", vault_name)
            },
        )?;

        for (slot, sealed_b64) in matching_slots {
            if let Ok(mut secret) = dpapi::unprotect_bytes_b64(sealed_b64) {
                let res = try_unwrap_key_slot_bytes(slot, &secret);
                secret.zeroize();
                if let Ok(dek) = res {
                    return Ok(UnwrappedKey {
                        dek,
                        slot_id: slot.id.clone(),
                    });
                }
            }
        }

        Err(crate::i18n::tr("Não foi possível destravar o cofre com o Windows Hello deste dispositivo.", "Could not unlock the vault with this device's Windows Hello.").into())
    }
}

// ============================================================================
// 3. FIDO2 / YubiKey (hmac-secret 100% offline via webauthn.dll nativo)
// ============================================================================

/// RP of every FIDO2 credential of A Note, on Windows and Android alike: the hmac-secret of a
/// credential is tied to it, so it can never change.
#[cfg_attr(not(any(target_os = "windows", target_os = "android")), allow(dead_code))]
const FIDO2_RP_ID: &str = "a-note.local";
#[cfg_attr(not(any(target_os = "windows", target_os = "android")), allow(dead_code))]
const FIDO2_RP_NAME: &str = "A Note";

#[cfg(target_os = "windows")]
mod win_webauthn {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE, HWND};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    const RP_ID: &str = super::FIDO2_RP_ID;
    const RP_NAME: &str = super::FIDO2_RP_NAME;
    const WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM: u32 = 2;
    const WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED: u32 = 1;
    const WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED: u32 = 2;
    const WEBAUTHN_USER_VERIFICATION_REQUIREMENT_DISCOURAGED: u32 = 3;

    /// How to ask for the key's PIN, from what the slot recorded (`KeySlot::fido2_requires_pin`).
    /// hmac-secret answers with one secret when the user was verified and another when not, so
    /// a slot only opens if it is asked the way it was enrolled. "Preferred" depends on whether
    /// the key has a PIN that day; it is kept only for slots enrolled before the choice existed.
    pub fn user_verification(requires_pin: Option<bool>) -> u32 {
        match requires_pin {
            Some(true) => WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            Some(false) => WEBAUTHN_USER_VERIFICATION_REQUIREMENT_DISCOURAGED,
            None => WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED,
        }
    }
    const WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE: u32 = 1;
    const WEBAUTHN_AUTHENTICATOR_HMAC_SECRET_VALUES_FLAG: u32 = 0x0010_0000;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[repr(C)]
    struct RpEntityInformation {
        dw_version: u32,
        pwsz_id: *const u16,
        pwsz_name: *const u16,
        pwsz_icon: *const u16,
    }

    #[repr(C)]
    struct UserEntityInformation {
        dw_version: u32,
        cb_id: u32,
        pb_id: *const u8,
        pwsz_name: *const u16,
        pwsz_icon: *const u16,
        pwsz_display_name: *const u16,
    }

    #[repr(C)]
    struct ClientData {
        dw_version: u32,
        cb_client_data_json: u32,
        pb_client_data_json: *const u8,
        pwsz_hash_alg_id: *const u16,
    }

    #[repr(C)]
    struct CoseCredentialParameter {
        dw_version: u32,
        pwsz_credential_type: *const u16,
        l_alg: i32,
    }

    #[repr(C)]
    struct CoseCredentialParameters {
        c_credential_parameters: u32,
        p_credential_parameters: *const CoseCredentialParameter,
    }

    #[repr(C)]
    struct Credential {
        dw_version: u32,
        cb_id: u32,
        pb_id: *const u8,
        pwsz_credential_type: *const u16,
    }

    #[repr(C)]
    struct Credentials {
        c_credentials: u32,
        p_credentials: *const Credential,
    }

    #[repr(C)]
    struct Extension {
        pwsz_extension_identifier: *const u16,
        cb_extension: u32,
        pv_extension: *mut c_void,
    }

    #[repr(C)]
    struct Extensions {
        c_extensions: u32,
        p_extensions: *const Extension,
    }

    #[repr(C)]
    struct HmacSecretSalt {
        cb_first: u32,
        pb_first: *const u8,
        cb_second: u32,
        pb_second: *const u8,
    }

    // Matches WEBAUTHN_CRED_WITH_HMAC_SECRET_SALT (webauthn.h)
    #[repr(C)]
    struct CredWithHmacSecretSalt {
        cb_cred_id: u32,
        pb_cred_id: *const u8,
        p_hmac_secret_salt: *const HmacSecretSalt,
    }

    #[repr(C)]
    struct HmacSecretSaltValues {
        p_global_hmac_salt: *const HmacSecretSalt,
        c_cred_with_hmac_secret_salt_list: u32,
        p_cred_with_hmac_secret_salt_list: *const CredWithHmacSecretSalt,
    }

    // Matches WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_1 (webauthn.h)
    #[repr(C)]
    struct MakeCredentialOptionsV1 {
        dw_version: u32,
        dw_timeout_milliseconds: u32,
        credential_list: Credentials,
        extensions: Extensions,
        dw_authenticator_attachment: u32,
        b_require_resident_key: i32,
        dw_user_verification_requirement: u32,
        dw_attestation_conveyance_preference: u32,
        dw_flags: u32,
    }

    // Matches WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_6 (webauthn.h lines 896-964)
    #[repr(C)]
    struct GetAssertionOptionsV6 {
        dw_version: u32,
        dw_timeout_milliseconds: u32,
        credential_list: Credentials,
        extensions: Extensions,
        dw_authenticator_attachment: u32,
        dw_user_verification_requirement: u32,
        dw_flags: u32,
        pwsz_u2f_app_id: *const u16,
        pb_u2f_app_id: *mut i32,
        p_cancellation_id: *const [u8; 16],
        p_allow_credential_list: *const c_void,
        dw_cred_large_blob_operation: u32,
        cb_cred_large_blob: u32,
        pb_cred_large_blob: *const u8,
        p_hmac_secret_salt_values: *const HmacSecretSaltValues,
        b_browser_in_private_mode: i32,
    }

    // Prefix of WEBAUTHN_CREDENTIAL_ATTESTATION (matches V1..V8 in webauthn.h lines 1090-1135)
    #[repr(C)]
    struct CredentialAttestationPrefix {
        dw_version: u32,
        pwsz_format_type: *const u16,
        cb_authenticator_data: u32,
        pb_authenticator_data: *const u8,
        cb_attestation: u32,
        pb_attestation: *const u8,
        dw_attestation_decode_type: u32,
        pv_attestation_decode: *const c_void,
        cb_attestation_object: u32,
        pb_attestation_object: *const u8,
        cb_credential_id: u32,
        pb_credential_id: *const u8,
        extensions: Extensions,
    }

    // Prefix of WEBAUTHN_ASSERTION up to V3 (matches webauthn.h lines 1218-1258)
    #[repr(C)]
    struct AssertionPrefixV3 {
        dw_version: u32,
        cb_authenticator_data: u32,
        pb_authenticator_data: *const u8,
        cb_signature: u32,
        pb_signature: *const u8,
        credential: Credential,
        cb_user_id: u32,
        pb_user_id: *const u8,
        extensions: Extensions,
        cb_cred_large_blob: u32,
        pb_cred_large_blob: *const u8,
        dw_cred_large_blob_status: u32,
        p_hmac_secret: *const HmacSecretSalt,
    }

    type FnGetApiVersion = unsafe extern "system" fn() -> u32;
    type FnMakeCredential = unsafe extern "system" fn(
        HWND,
        *const RpEntityInformation,
        *const UserEntityInformation,
        *const CoseCredentialParameters,
        *const ClientData,
        *const MakeCredentialOptionsV1,
        *mut *mut CredentialAttestationPrefix,
    ) -> i32;
    type FnGetAssertion = unsafe extern "system" fn(
        HWND,
        *const u16,
        *const ClientData,
        *const GetAssertionOptionsV6,
        *mut *mut AssertionPrefixV3,
    ) -> i32;
    type FnFreeAttestation = unsafe extern "system" fn(*mut CredentialAttestationPrefix);
    type FnFreeAssertion = unsafe extern "system" fn(*mut AssertionPrefixV3);

    struct WebAuthnDll {
        module: HMODULE,
        get_api_version: FnGetApiVersion,
        make_credential: FnMakeCredential,
        get_assertion: FnGetAssertion,
        free_attestation: FnFreeAttestation,
        free_assertion: FnFreeAssertion,
    }

    impl Drop for WebAuthnDll {
        fn drop(&mut self) {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }

    impl WebAuthnDll {
        fn load() -> Result<Self, String> {
            let dll_name = to_wide("webauthn.dll");
            // Only from the Windows system folder: by its bare name the library would be looked
            // for in the app's own folder first, where a file with that name would be loaded
            // into the app.
            let module = unsafe {
                LoadLibraryExW(PCWSTR(dll_name.as_ptr()), HANDLE::default(), LOAD_LIBRARY_SEARCH_SYSTEM32)
            }
                .map_err(|_| crate::i18n::tr("API nativa webauthn.dll não disponível neste Windows.", "The native webauthn.dll API is not available on this Windows.").to_string())?;

            unsafe {
                let p_ver = GetProcAddress(module, PCSTR(b"WebAuthNGetApiVersionNumber\0".as_ptr()))
                    .ok_or_else(|| "WebAuthNGetApiVersionNumber ausente.".to_string())?;
                let p_mc = GetProcAddress(
                    module,
                    PCSTR(b"WebAuthNAuthenticatorMakeCredential\0".as_ptr()),
                )
                .ok_or_else(|| "WebAuthNAuthenticatorMakeCredential ausente.".to_string())?;
                let p_ga = GetProcAddress(
                    module,
                    PCSTR(b"WebAuthNAuthenticatorGetAssertion\0".as_ptr()),
                )
                .ok_or_else(|| "WebAuthNAuthenticatorGetAssertion ausente.".to_string())?;
                let p_fa = GetProcAddress(
                    module,
                    PCSTR(b"WebAuthNFreeCredentialAttestation\0".as_ptr()),
                )
                .ok_or_else(|| "WebAuthNFreeCredentialAttestation ausente.".to_string())?;
                let p_fas = GetProcAddress(module, PCSTR(b"WebAuthNFreeAssertion\0".as_ptr()))
                    .ok_or_else(|| "WebAuthNFreeAssertion ausente.".to_string())?;

                Ok(Self {
                    module,
                    get_api_version: std::mem::transmute(p_ver),
                    make_credential: std::mem::transmute(p_mc),
                    get_assertion: std::mem::transmute(p_ga),
                    free_attestation: std::mem::transmute(p_fa),
                    free_assertion: std::mem::transmute(p_fas),
                })
            }
        }

        fn api_version(&self) -> u32 {
            unsafe { (self.get_api_version)() }
        }
    }

    pub fn is_available() -> bool {
        WebAuthnDll::load()
            .map(|dll| dll.api_version() >= 4)
            .unwrap_or(false)
    }

    /// Why an assertion failed. Asking again, in another way, only makes sense for `Other`.
    pub enum AssertionError {
        /// The user cancelled, the wait ran out, or the key holds none of the credentials.
        Final(String),
        Other(String),
    }

    impl AssertionError {
        pub fn message(self) -> String {
            match self {
                AssertionError::Final(m) | AssertionError::Other(m) => m,
            }
        }
    }

    fn assertion_error(hr: i32, action: &str) -> AssertionError {
        let message = format_hresult_err(hr, action);
        match hr as u32 {
            0x8007_04C7 | 0x8009_0011 | 0x8007_05B4 => AssertionError::Final(message),
            _ => AssertionError::Other(message),
        }
    }

    fn format_hresult_err(hr: i32, action: &str) -> String {
        let code = hr as u32;
        match code {
            0x8007_04C7 => crate::trf!("Operação FIDO2 cancelada pelo usuário ({}).", "FIDO2 operation canceled ({}).", action),
            0x8009_0011 => crate::i18n::tr("Chave de segurança não corresponde a este cofre.", "This security key does not match this vault.").to_string(),
            0x8009_0029 => {
                crate::i18n::tr("Sua chave de segurança não suporta a extensão hmac-secret necessária.", "Your security key does not support the required hmac-secret extension.").to_string()
            }
            0x8007_05B4 => crate::i18n::tr("Tempo esgotado aguardando o toque na chave FIDO2 / YubiKey.", "Timed out waiting for a touch on the FIDO2 / YubiKey.").to_string(),
            _ => crate::trf!(
                "Erro na chave FIDO2 / YubiKey durante {} (HRESULT 0x{:08X}). Verifique se a chave está conectada e suporta FIDO2 hmac-secret.", "FIDO2 / YubiKey error during {} (HRESULT 0x{:08X}). Check that the key is connected and supports FIDO2 hmac-secret.",
                action, code
            ),
        }
    }

    pub fn create_credential_with_hmac_secret(
        hwnd_raw: Option<isize>,
        vault_name: &str,
        user_id: &[u8; 32],
        user_verification: u32,
    ) -> Result<Vec<u8>, String> {
        let dll = WebAuthnDll::load()?;
        if dll.api_version() < 4 {
            return Err(
                crate::i18n::tr("Esta versão do Windows não suporta FIDO2 hmac-secret nativo (requer Windows 10 20H1+ ou Windows 11).", "This version of Windows does not support native FIDO2 hmac-secret (it requires Windows 10 20H1+ or Windows 11).")
                    .into(),
            );
        }

        let hwnd = match hwnd_raw {
            Some(h) if h != 0 => HWND(h as *mut c_void),
            _ => unsafe { GetForegroundWindow() },
        };

        let rp_id_w = to_wide(RP_ID);
        let rp_name_w = to_wide(RP_NAME);
        let user_name_w = to_wide(vault_name);
        let user_display_w = to_wide(&crate::trf!("Cofre: {}", "Vault: {}", vault_name));
        let cred_type_w = to_wide("public-key");
        let sha256_w = to_wide("SHA-256");
        let hmac_ext_id_w = to_wide("hmac-secret");

        let challenge_b64 = B64URL.encode(crate::crypto::generate_random_32());
        let client_json = format!(
            r#"{{"type":"webauthn.create","challenge":"{}","origin":"https://{}"}}"#,
            challenge_b64, RP_ID
        );

        let rp_info = RpEntityInformation {
            dw_version: 1,
            pwsz_id: rp_id_w.as_ptr(),
            pwsz_name: rp_name_w.as_ptr(),
            pwsz_icon: null(),
        };
        let user_info = UserEntityInformation {
            dw_version: 1,
            cb_id: user_id.len() as u32,
            pb_id: user_id.as_ptr(),
            pwsz_name: user_name_w.as_ptr(),
            pwsz_icon: null(),
            pwsz_display_name: user_display_w.as_ptr(),
        };
        let cose_params_arr = [
            CoseCredentialParameter {
                dw_version: 1,
                pwsz_credential_type: cred_type_w.as_ptr(),
                l_alg: -7, // ES256
            },
            CoseCredentialParameter {
                dw_version: 1,
                pwsz_credential_type: cred_type_w.as_ptr(),
                l_alg: -257, // RS256
            },
        ];
        let cose_params = CoseCredentialParameters {
            c_credential_parameters: cose_params_arr.len() as u32,
            p_credential_parameters: cose_params_arr.as_ptr(),
        };
        let client_data = ClientData {
            dw_version: 1,
            cb_client_data_json: client_json.len() as u32,
            pb_client_data_json: client_json.as_ptr(),
            pwsz_hash_alg_id: sha256_w.as_ptr(),
        };

        let mut enable_hmac_secret: i32 = 1; // TRUE
        let ext_arr = [Extension {
            pwsz_extension_identifier: hmac_ext_id_w.as_ptr(),
            cb_extension: std::mem::size_of::<i32>() as u32,
            pv_extension: (&mut enable_hmac_secret as *mut i32) as *mut c_void,
        }];
        let options = MakeCredentialOptionsV1 {
            dw_version: 1,
            dw_timeout_milliseconds: 60_000,
            credential_list: Credentials {
                c_credentials: 0,
                p_credentials: null(),
            },
            extensions: Extensions {
                c_extensions: ext_arr.len() as u32,
                p_extensions: ext_arr.as_ptr(),
            },
            dw_authenticator_attachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
            b_require_resident_key: 0,
            dw_user_verification_requirement: user_verification,
            dw_attestation_conveyance_preference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
            dw_flags: 0,
        };

        let mut attestation_ptr: *mut CredentialAttestationPrefix = null_mut();
        let hr = unsafe {
            (dll.make_credential)(
                hwnd,
                &rp_info,
                &user_info,
                &cose_params,
                &client_data,
                &options,
                &mut attestation_ptr,
            )
        };

        if hr < 0 || attestation_ptr.is_null() {
            return Err(format_hresult_err(hr, crate::i18n::tr("cadastro da chave FIDO2", "FIDO2 key registration")));
        }

        let cred_id = unsafe {
            let att = &*attestation_ptr;
            let slice = std::slice::from_raw_parts(att.pb_credential_id, att.cb_credential_id as usize);
            let vec = slice.to_vec();
            (dll.free_attestation)(attestation_ptr);
            vec
        };

        if cred_id.is_empty() {
            return Err(crate::i18n::tr("A chave FIDO2 não retornou um identificador de credencial válido.", "The FIDO2 key did not return a valid credential id.").into());
        }
        Ok(cred_id)
    }

    /// Asks whichever key is plugged in for the hmac-secret of the credential it holds, in a
    /// single Windows prompt. `credentials` pairs each credential id with its own salt; the
    /// answer says which one the key had (its index) and the secret for that salt.
    ///
    /// Asking credential by credential instead would show one prompt per key registered in the
    /// vault, each failing with "this key doesn't look familiar" until the right one comes up.
    pub fn evaluate_hmac_secret(
        hwnd_raw: Option<isize>,
        credentials: &[(Vec<u8>, [u8; 32])],
        user_verification: u32,
    ) -> Result<(usize, [u8; 32]), AssertionError> {
        let dll = WebAuthnDll::load().map_err(AssertionError::Final)?;
        if dll.api_version() < 4 || credentials.is_empty() {
            return Err(AssertionError::Final(
                crate::i18n::tr("API WebAuthn do Windows não suporta avaliação hmac-secret.", "The Windows WebAuthn API does not support hmac-secret evaluation.").into(),
            ));
        }

        let hwnd = match hwnd_raw {
            Some(h) if h != 0 => HWND(h as *mut c_void),
            _ => unsafe { GetForegroundWindow() },
        };

        let rp_id_w = to_wide(RP_ID);
        let cred_type_w = to_wide("public-key");
        let sha256_w = to_wide("SHA-256");

        let challenge_b64 = B64URL.encode(crate::crypto::generate_random_32());
        let client_json = format!(
            r#"{{"type":"webauthn.get","challenge":"{}","origin":"https://{}"}}"#,
            challenge_b64, RP_ID
        );

        let client_data = ClientData {
            dw_version: 1,
            cb_client_data_json: client_json.len() as u32,
            pb_client_data_json: client_json.as_ptr(),
            pwsz_hash_alg_id: sha256_w.as_ptr(),
        };

        let creds: Vec<Credential> = credentials
            .iter()
            .map(|(id, _)| Credential {
                dw_version: 1,
                cb_id: id.len() as u32,
                pb_id: id.as_ptr(),
                pwsz_credential_type: cred_type_w.as_ptr(),
            })
            .collect();

        let salts: Vec<HmacSecretSalt> = credentials
            .iter()
            .map(|(_, salt)| HmacSecretSalt {
                cb_first: salt.len() as u32,
                pb_first: salt.as_ptr(),
                cb_second: 0,
                pb_second: null(),
            })
            .collect();
        // One credential: its salt goes as the global one, exactly as before. Several: each
        // gets its own, and the global one only stands in for a credential missing from the list.
        let per_credential: Vec<CredWithHmacSecretSalt> = if credentials.len() > 1 {
            credentials
                .iter()
                .zip(&salts)
                .map(|((id, _), salt)| CredWithHmacSecretSalt {
                    cb_cred_id: id.len() as u32,
                    pb_cred_id: id.as_ptr(),
                    p_hmac_secret_salt: salt,
                })
                .collect()
        } else {
            Vec::new()
        };
        let hmac_salt_values = HmacSecretSaltValues {
            p_global_hmac_salt: &salts[0],
            c_cred_with_hmac_secret_salt_list: per_credential.len() as u32,
            p_cred_with_hmac_secret_salt_list: if per_credential.is_empty() {
                null()
            } else {
                per_credential.as_ptr()
            },
        };

        let options = GetAssertionOptionsV6 {
            dw_version: 6,
            dw_timeout_milliseconds: 60_000,
            credential_list: Credentials {
                c_credentials: creds.len() as u32,
                p_credentials: creds.as_ptr(),
            },
            extensions: Extensions {
                c_extensions: 0,
                p_extensions: null(),
            },
            dw_authenticator_attachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
            dw_user_verification_requirement: user_verification,
            dw_flags: WEBAUTHN_AUTHENTICATOR_HMAC_SECRET_VALUES_FLAG,
            pwsz_u2f_app_id: null(),
            pb_u2f_app_id: null_mut(),
            p_cancellation_id: null(),
            p_allow_credential_list: null(),
            dw_cred_large_blob_operation: 0,
            cb_cred_large_blob: 0,
            pb_cred_large_blob: null(),
            p_hmac_secret_salt_values: &hmac_salt_values,
            b_browser_in_private_mode: 0,
        };

        let mut assertion_ptr: *mut AssertionPrefixV3 = null_mut();
        let hr = unsafe {
            (dll.get_assertion)(
                hwnd,
                rp_id_w.as_ptr(),
                &client_data,
                &options,
                &mut assertion_ptr,
            )
        };

        if hr < 0 || assertion_ptr.is_null() {
            return Err(assertion_error(hr, "desbloqueio FIDO2 hmac-secret"));
        }

        let secret_res = unsafe {
            let assertion = &*assertion_ptr;
            let used: &[u8] = if assertion.credential.pb_id.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(
                    assertion.credential.pb_id,
                    assertion.credential.cb_id as usize,
                )
            };
            let index = match credentials.iter().position(|(id, _)| id.as_slice() == used) {
                Some(i) => Some(i),
                // A single credential was asked for: the answer can only be about it
                None if credentials.len() == 1 => Some(0),
                None => None,
            };
            let res = if assertion.dw_version >= 3 && !assertion.p_hmac_secret.is_null() {
                let hs = &*assertion.p_hmac_secret;
                if hs.cb_first == 32 && !hs.pb_first.is_null() {
                    let slice = std::slice::from_raw_parts(hs.pb_first, 32);
                    let mut out = [0u8; 32];
                    out.copy_from_slice(slice);
                    Ok(out)
                } else {
                    Err(crate::i18n::tr("A chave FIDO2 não retornou um segredo hmac-secret de 32 bytes.", "The FIDO2 key did not return a 32-byte hmac-secret.").to_string())
                }
            } else {
                Err(
                    crate::i18n::tr("Sua chave de segurança não retornou o segredo hmac-secret. Certifique-se de usar uma YubiKey 5 ou chave FIDO2 compatível com hmac-secret.", "Your security key did not return the hmac-secret. Use a YubiKey 5 or another FIDO2 key that supports hmac-secret.")
                        .to_string(),
                )
            };
            (dll.free_assertion)(assertion_ptr);
            match (index, res) {
                (Some(i), Ok(secret)) => Ok((i, secret)),
                (None, Ok(_)) => Err(
                    crate::i18n::tr("A chave FIDO2 respondeu por uma credencial que este cofre não conhece.", "The FIDO2 key answered for a credential this vault does not know.")
                        .to_string(),
                ),
                (_, Err(e)) => Err(e),
            }
        };

        secret_res.map_err(AssertionError::Other)
    }
}

#[cfg(target_os = "windows")]
pub fn is_fido2_available() -> bool {
    win_webauthn::is_available()
}

#[cfg(target_os = "android")]
pub fn is_fido2_available() -> bool {
    crate::android_fido2::is_available()
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn is_fido2_available() -> bool {
    false
}

pub fn enroll_fido2_slot(
    hwnd_raw: Option<isize>,
    dek: &Dek,
    vault_name: &str,
    label: Option<String>,
    require_pin: bool,
) -> Result<KeySlot, String> {
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        let _ = (hwnd_raw, dek, vault_name, label, require_pin);
        return Err(crate::i18n::tr("Chave FIDO2 / YubiKey não está disponível nesta plataforma.", "FIDO2 / YubiKey is not available on this platform.").into());
    }

    #[cfg(any(target_os = "windows", target_os = "android"))]
    {
        let user_id = generate_random_32();
        // Derive the deterministic 32-byte hmac-secret output offline with a fresh salt
        let hmac_salt = generate_random_32();

        #[cfg(target_os = "windows")]
        let (cred_id, mut hmac_secret) = {
            let uv = win_webauthn::user_verification(Some(require_pin));
            let cred_id = win_webauthn::create_credential_with_hmac_secret(
                hwnd_raw, vault_name, &user_id, uv,
            )?;
            let (_, secret) =
                win_webauthn::evaluate_hmac_secret(hwnd_raw, &[(cred_id.clone(), hmac_salt)], uv)
                    .map_err(win_webauthn::AssertionError::message)?;
            (cred_id, secret)
        };

        // Same RP, user entity and salt handling as Windows: the slot opens on either
        #[cfg(target_os = "android")]
        let (cred_id, mut hmac_secret) = {
            let _ = hwnd_raw;
            crate::android_fido2::enroll(
                FIDO2_RP_ID,
                FIDO2_RP_NAME,
                &user_id,
                vault_name,
                &crate::trf!("Cofre: {}", "Vault: {}", vault_name),
                require_pin,
                &hmac_salt,
                crate::i18n::tr("Cadastrar chave física", "Register security key"),
            )?
        };

        let final_label = label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| crate::i18n::tr("Chave FIDO2 / YubiKey", "FIDO2 / YubiKey").to_string());

        let mut slot = create_key_slot_bytes(dek, &hmac_secret, KeySlotKind::Fido2Hmac, final_label)
            .map_err(|e| e.to_string())?;
        hmac_secret.zeroize();

        slot.credential_id_b64 = Some(B64.encode(&cred_id));
        slot.hmac_salt_b64 = Some(B64.encode(hmac_salt));
        slot.device_name = Some("FIDO2 hmac-secret".to_string());
        slot.fido2_requires_pin = Some(require_pin);
        Ok(slot)
    }
}

pub fn try_unwrap_with_fido2(
    hwnd_raw: Option<isize>,
    envelope: &VaultFileEnvelope,
    slot_id_hint: Option<&str>,
) -> Result<UnwrappedKey, String> {
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        let _ = (hwnd_raw, envelope, slot_id_hint);
        return Err(crate::i18n::tr("Chave FIDO2 / YubiKey não está disponível nesta plataforma.", "FIDO2 / YubiKey is not available on this platform.").into());
    }

    #[cfg(any(target_os = "windows", target_os = "android"))]
    {
        let fido_slots: Vec<&KeySlot> = envelope
            .key_slots
            .iter()
            .filter(|s| s.kind == KeySlotKind::Fido2Hmac)
            .filter(|s| match slot_id_hint {
                Some(id) if !id.is_empty() => s.id == id,
                _ => true,
            })
            .collect();

        if fido_slots.is_empty() {
            return Err(crate::i18n::tr("Este cofre não possui nenhuma chave física FIDO2 / YubiKey cadastrada.", "This vault has no FIDO2 / YubiKey security key.").into());
        }

        // Slots whose credential and salt can be read, with what the key needs to answer
        let usable: Vec<(&KeySlot, (Vec<u8>, [u8; 32]))> = fido_slots
            .into_iter()
            .filter_map(|slot| {
                let cred_id = B64.decode(slot.credential_id_b64.as_deref()?).ok()?;
                let salt: [u8; 32] = B64
                    .decode(slot.hmac_salt_b64.as_deref()?)
                    .ok()?
                    .try_into()
                    .ok()?;
                Some((slot, (cred_id, salt)))
            })
            .collect();
        if usable.is_empty() {
            return Err(crate::i18n::tr("Falha ao autenticar com a chave FIDO2 / YubiKey.", "Failed to authenticate with the FIDO2 / YubiKey.").into());
        }

        // Android: the key held up says which credential it holds before anything is asked,
        // so each slot is asked its own way at once (Fido2Helper.kt)
        #[cfg(target_os = "android")]
        {
            use crate::android_fido2::{hmac_secret, PinUse};
            let _ = hwnd_raw;
            let title = crate::i18n::tr("Desbloquear com chave física", "Unlock with security key");
            let open = |slot: &KeySlot, mut secret: [u8; 32]| {
                let res = try_unwrap_key_slot_bytes(slot, &secret);
                secret.zeroize();
                res.ok().map(|dek| UnwrappedKey {
                    dek,
                    slot_id: slot.id.clone(),
                })
            };
            let wrong_secret = || {
                crate::i18n::tr("O segredo retornado pela chave FIDO2 não corresponde ao cofre. Se você criou ou removeu o PIN dela depois de cadastrá-la, cadastre-a de novo; até lá, use a Chave de Recuperação.", "The secret returned by the FIDO2 key does not match the vault. If you set or removed its PIN after adding it, add it again; until then, use the Recovery Key.")
                    .to_string()
            };
            let request: Vec<(Vec<u8>, [u8; 32], PinUse)> = usable
                .iter()
                .map(|(slot, (cred, salt))| {
                    (cred.clone(), *salt, PinUse::as_windows_asks(slot.fido2_requires_pin))
                })
                .collect();
            let (index, secret) = hmac_secret(FIDO2_RP_ID, &request, title)?;
            let slot = usable[index].0;
            if let Some(key) = open(slot, secret) {
                return Ok(key);
            }
            // A slot that does not require the PIN is asked with it when the key has one, as
            // Windows does. Should that slot have been enrolled without it, ask that way too.
            if slot.fido2_requires_pin == Some(true) {
                return Err(wrong_secret());
            }
            let (cred, salt) = &usable[index].1;
            let (_, secret) =
                hmac_secret(FIDO2_RP_ID, &[(cred.clone(), *salt, PinUse::Never)], title)?;
            open(slot, secret).ok_or_else(wrong_secret)
        }

        #[cfg(target_os = "windows")]
        win_fido2_unwrap(hwnd_raw, usable)
    }
}

/// Windows: one prompt for every key of the vault, then each slot its own way if needed.
#[cfg(target_os = "windows")]
fn win_fido2_unwrap(
    hwnd_raw: Option<isize>,
    usable: Vec<(&KeySlot, (Vec<u8>, [u8; 32]))>,
) -> Result<UnwrappedKey, String> {
    use win_webauthn::{evaluate_hmac_secret, user_verification, AssertionError};
    {
        let open = |slot: &KeySlot, mut secret: [u8; 32]| {
            let res = try_unwrap_key_slot_bytes(slot, &secret);
            secret.zeroize();
            res.ok().map(|dek| UnwrappedKey {
                dek,
                slot_id: slot.id.clone(),
            })
        };
        let wrong_secret =
            || crate::i18n::tr("O segredo retornado pela chave FIDO2 não corresponde ao cofre.", "The secret returned by the FIDO2 key does not match the vault.").to_string();

        // One prompt for every key registered in the vault: the key plugged in answers for
        // its own credential.
        let shared = shared_pin_choice(usable.iter().map(|(slot, _)| slot.fido2_requires_pin));
        let credentials: Vec<(Vec<u8>, [u8; 32])> =
            usable.iter().map(|(_, c)| c.clone()).collect();
        match evaluate_hmac_secret(hwnd_raw, &credentials, user_verification(shared)) {
            Ok((index, secret)) => {
                let (slot, credential) = &usable[index];
                if let Some(key) = open(slot, secret) {
                    return Ok(key);
                }
                // Asked in a way this slot was not enrolled with (slots with different PIN
                // choices share the prompt): ask again its own way
                if slot.fido2_requires_pin == shared {
                    return Err(wrong_secret());
                }
                let own = user_verification(slot.fido2_requires_pin);
                let (_, secret) =
                    evaluate_hmac_secret(hwnd_raw, std::slice::from_ref(credential), own)
                        .map_err(AssertionError::message)?;
                open(slot, secret).ok_or_else(wrong_secret)
            }
            Err(AssertionError::Final(message)) => Err(message),
            Err(AssertionError::Other(message)) if usable.len() == 1 => Err(message),
            // The joint request was not accepted: fall back to one key at a time
            Err(AssertionError::Other(mut last_err)) => {
                for (slot, credential) in &usable {
                    let own = user_verification(slot.fido2_requires_pin);
                    match evaluate_hmac_secret(hwnd_raw, std::slice::from_ref(credential), own) {
                        Ok((_, secret)) => match open(slot, secret) {
                            Some(key) => return Ok(key),
                            None => last_err = wrong_secret(),
                        },
                        Err(e) => last_err = e.message(),
                    }
                }
                Err(last_err)
            }
        }
    }
}

/// The PIN choice to ask with when several FIDO2 slots share one prompt: theirs if they all
/// agree, otherwise none, which leaves it to the key ("preferred").
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn shared_pin_choice(choices: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut choices = choices.into_iter();
    let first = choices.next()?;
    choices.all(|c| c == first).then_some(first).flatten()
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::shared_pin_choice;
    use super::win_webauthn::user_verification;

    #[test]
    fn keys_sharing_a_prompt_are_asked_their_common_pin_choice_or_left_to_the_key() {
        assert_eq!(shared_pin_choice([Some(true), Some(true)]), Some(true));
        assert_eq!(shared_pin_choice([Some(false)]), Some(false));
        assert_eq!(shared_pin_choice([Some(true), Some(false)]), None);
        assert_eq!(shared_pin_choice([Some(true), None]), None);
        assert_eq!(shared_pin_choice([None, None]), None);
        assert_eq!(shared_pin_choice([]), None);
    }

    /// Values of WEBAUTHN_USER_VERIFICATION_REQUIREMENT_* in webauthn.h.
    #[test]
    fn a_slot_is_always_asked_for_the_pin_the_way_it_was_enrolled() {
        assert_eq!(user_verification(Some(true)), 1); // required
        assert_eq!(user_verification(Some(false)), 3); // discouraged
        // Enrolled before the choice existed: left to the key, as it was then
        assert_eq!(user_verification(None), 2); // preferred
    }
}
