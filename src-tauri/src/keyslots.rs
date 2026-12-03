use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use zeroize::Zeroize;

use crate::crypto::{
    create_key_slot_bytes, derive_keyfile_secret, generate_keyfile_content, generate_random_32,
    try_unwrap_key_slot_bytes, Dek,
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
        fs::create_dir_all(parent).map_err(|e| format!("Erro ao criar pasta: {}", e))?;
    }
    let content = generate_keyfile_content();
    fs::write(dest_path, &content)
        .map_err(|e| format!("Erro ao salvar arquivo-chave (.skey): {}", e))?;
    Ok(dest_path.to_string_lossy().to_string())
}

pub fn create_keyfile_slot(
    dek: &Dek,
    keyfile_path: &Path,
    label: String,
    password_for_2fa: Option<&str>,
) -> Result<KeySlot, String> {
    let bytes = fs::read(keyfile_path)
        .map_err(|e| format!("Não foi possível ler o arquivo-chave: {}", e))?;
    if bytes.is_empty() {
        return Err("O arquivo-chave selecionado está vazio.".into());
    }

    let requires_password = match password_for_2fa {
        Some(p) if !p.is_empty() => {
            if p.len() < 4 {
                return Err(
                    "Para combinar arquivo-chave + senha, informe uma senha de pelo menos 4 caracteres."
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
        .unwrap_or_else(|| "Arquivo-Chave".to_string());
    let final_label = if label.trim().is_empty() {
        if requires_password {
            format!("{} + Senha", default_label)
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
        .map_err(|e| format!("Não foi possível ler o arquivo-chave: {}", e))?;
    if bytes.is_empty() {
        return Err("O arquivo-chave selecionado está vazio.".into());
    }

    let keyfile_slots: Vec<&KeySlot> = envelope
        .key_slots
        .iter()
        .filter(|s| s.kind == KeySlotKind::Keyfile)
        .collect();

    if keyfile_slots.is_empty() {
        return Err("Este cofre não possui nenhum Arquivo-Chave cadastrado.".into());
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
            "Este arquivo-chave exige também a senha-mestra combinada. Digite a senha e tente novamente."
                .into(),
        );
    }

    Err("Arquivo-chave (ou senha combinada) incorreto para este cofre.".into())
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
    fs::write(path, json).map_err(|e| e.to_string())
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
    .map_err(|e| format!("Falha ao inicializar interface Windows Hello (Interop): {}", e))?;

    let op: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        interop
            .RequestVerificationForWindowAsync(hwnd, &msg)
            .map_err(|e| format!("Erro ao abrir diálogo do Windows Hello: {}", e))?
    };

    let result = op
        .get()
        .map_err(|e| format!("Falha ao aguardar confirmação do Windows Hello: {}", e))?;

    if result == UserConsentVerificationResult::Verified {
        Ok(())
    } else if result == UserConsentVerificationResult::Canceled {
        Err("Verificação do Windows Hello cancelada pelo usuário.".into())
    } else if result == UserConsentVerificationResult::DeviceNotPresent
        || result == UserConsentVerificationResult::NotConfiguredForUser
    {
        Err("Windows Hello (PIN ou biometria) não está configurado neste computador.".into())
    } else if result == UserConsentVerificationResult::RetriesExhausted {
        Err("Muitas tentativas incorretas no Windows Hello.".into())
    } else {
        Err("Verificação do Windows Hello não foi aprovada.".into())
    }
}

#[cfg(not(target_os = "windows"))]
pub fn request_windows_hello_verification(
    _hwnd_raw: Option<isize>,
    _prompt_message: &str,
) -> Result<(), String> {
    Err("Windows Hello está disponível apenas no Windows.".into())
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
                "Biometria forte (impressão digital) não está configurada neste aparelho Android."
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
                "Windows Hello não está disponível ou configurado neste PC. Configure PIN ou biometria nas Configurações do Windows."
                    .into(),
            );
        }

        request_windows_hello_verification(
            hwnd_raw,
            &format!(
                "Confirme sua identidade para ativar o Windows Hello no cofre \"{}\"",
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
                "Nenhuma biometria vinculada neste aparelho para este cofre. Destrave com sua senha-mestra e ative a biometria em Configurações > Segurança."
                    .into(),
            );
        }

        let title = crate::i18n::tr("Desbloquear A Note", "Unlock A Note");
        let subtitle = if crate::i18n::is_pt() {
            format!("Cofre \"{}\"", vault_name)
        } else {
            format!("Vault \"{}\"", vault_name)
        };
        let cancel = crate::i18n::tr("Usar senha", "Use password");

        let mut last_err =
            "Não foi possível destravar o cofre com a biometria deste aparelho.".to_string();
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
                Err(e) => {
                    last_err = e;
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
                "Nenhum vínculo do Windows Hello encontrado neste computador para este cofre. Destrave com sua senha-mestra e ative o Windows Hello nas Configurações."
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

        Err("Não foi possível destravar o cofre com o Windows Hello deste dispositivo.".into())
    }
}

// ============================================================================
// 3. FIDO2 / YubiKey (hmac-secret 100% offline via webauthn.dll nativo)
// ============================================================================

#[cfg(target_os = "windows")]
mod win_webauthn {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, HMODULE, HWND};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    const RP_ID: &str = "a-note.local";
    const RP_NAME: &str = "A Note";
    const WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM: u32 = 2;
    const WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED: u32 = 2;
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

    #[repr(C)]
    struct HmacSecretSaltValues {
        p_global_hmac_salt: *const HmacSecretSalt,
        c_cred_with_hmac_secret_salt_list: u32,
        p_cred_with_hmac_secret_salt_list: *const c_void,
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
            let module = unsafe { LoadLibraryW(PCWSTR(dll_name.as_ptr())) }
                .map_err(|_| "API nativa webauthn.dll não disponível neste Windows.".to_string())?;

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

    fn format_hresult_err(hr: i32, action: &str) -> String {
        let code = hr as u32;
        match code {
            0x8007_04C7 => format!("Operação FIDO2 cancelada pelo usuário ({}).", action),
            0x8009_0011 => "Chave de segurança não corresponde a este cofre.".to_string(),
            0x8009_0029 => {
                "Sua chave de segurança não suporta a extensão hmac-secret necessária.".to_string()
            }
            0x8007_05B4 => "Tempo esgotado aguardando o toque na chave FIDO2 / YubiKey.".to_string(),
            _ => format!(
                "Erro na chave FIDO2 / YubiKey durante {} (HRESULT 0x{:08X}). Verifique se a chave está conectada e suporta FIDO2 hmac-secret.",
                action, code
            ),
        }
    }

    pub fn create_credential_with_hmac_secret(
        hwnd_raw: Option<isize>,
        vault_name: &str,
        user_id: &[u8; 32],
    ) -> Result<Vec<u8>, String> {
        let dll = WebAuthnDll::load()?;
        if dll.api_version() < 4 {
            return Err(
                "Esta versão do Windows não suporta FIDO2 hmac-secret nativo (requer Windows 10 20H1+ ou Windows 11)."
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
        let user_display_w = to_wide(&format!("Cofre: {}", vault_name));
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
            dw_user_verification_requirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED,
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
            return Err(format_hresult_err(hr, "cadastro da chave FIDO2"));
        }

        let cred_id = unsafe {
            let att = &*attestation_ptr;
            let slice = std::slice::from_raw_parts(att.pb_credential_id, att.cb_credential_id as usize);
            let vec = slice.to_vec();
            (dll.free_attestation)(attestation_ptr);
            vec
        };

        if cred_id.is_empty() {
            return Err("A chave FIDO2 não retornou um identificador de credencial válido.".into());
        }
        Ok(cred_id)
    }

    pub fn evaluate_hmac_secret(
        hwnd_raw: Option<isize>,
        credential_id: &[u8],
        salt_32: &[u8; 32],
    ) -> Result<[u8; 32], String> {
        let dll = WebAuthnDll::load()?;
        if dll.api_version() < 4 {
            return Err("API WebAuthn do Windows não suporta avaliação hmac-secret.".into());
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

        let cred = Credential {
            dw_version: 1,
            cb_id: credential_id.len() as u32,
            pb_id: credential_id.as_ptr(),
            pwsz_credential_type: cred_type_w.as_ptr(),
        };

        let hmac_salt = HmacSecretSalt {
            cb_first: salt_32.len() as u32,
            pb_first: salt_32.as_ptr(),
            cb_second: 0,
            pb_second: null(),
        };
        let hmac_salt_values = HmacSecretSaltValues {
            p_global_hmac_salt: &hmac_salt,
            c_cred_with_hmac_secret_salt_list: 0,
            p_cred_with_hmac_secret_salt_list: null(),
        };

        let options = GetAssertionOptionsV6 {
            dw_version: 6,
            dw_timeout_milliseconds: 60_000,
            credential_list: Credentials {
                c_credentials: 1,
                p_credentials: &cred,
            },
            extensions: Extensions {
                c_extensions: 0,
                p_extensions: null(),
            },
            dw_authenticator_attachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
            dw_user_verification_requirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED,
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
            return Err(format_hresult_err(hr, "desbloqueio FIDO2 hmac-secret"));
        }

        let secret_res = unsafe {
            let assertion = &*assertion_ptr;
            let res = if assertion.dw_version >= 3 && !assertion.p_hmac_secret.is_null() {
                let hs = &*assertion.p_hmac_secret;
                if hs.cb_first == 32 && !hs.pb_first.is_null() {
                    let slice = std::slice::from_raw_parts(hs.pb_first, 32);
                    let mut out = [0u8; 32];
                    out.copy_from_slice(slice);
                    Ok(out)
                } else {
                    Err("A chave FIDO2 não retornou um segredo hmac-secret de 32 bytes.".to_string())
                }
            } else {
                Err(
                    "Sua chave de segurança não retornou o segredo hmac-secret. Certifique-se de usar uma YubiKey 5 ou chave FIDO2 compatível com hmac-secret."
                        .to_string(),
                )
            };
            (dll.free_assertion)(assertion_ptr);
            res
        };

        secret_res
    }
}

#[cfg(target_os = "windows")]
pub fn is_fido2_available() -> bool {
    win_webauthn::is_available()
}

#[cfg(not(target_os = "windows"))]
pub fn is_fido2_available() -> bool {
    false
}

pub fn enroll_fido2_slot(
    hwnd_raw: Option<isize>,
    dek: &Dek,
    vault_name: &str,
    label: Option<String>,
) -> Result<KeySlot, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, dek, vault_name, label);
        return Err("Chave FIDO2 / YubiKey nativa está disponível no Windows (Android na Fase 4).".into());
    }

    #[cfg(target_os = "windows")]
    {
        let user_id = generate_random_32();
        let cred_id = win_webauthn::create_credential_with_hmac_secret(hwnd_raw, vault_name, &user_id)?;

        // Derive the deterministic 32-byte hmac-secret output offline with a fresh salt
        let hmac_salt = generate_random_32();
        let mut hmac_secret = win_webauthn::evaluate_hmac_secret(hwnd_raw, &cred_id, &hmac_salt)?;

        let final_label = label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "Chave FIDO2 / YubiKey".to_string());

        let mut slot = create_key_slot_bytes(dek, &hmac_secret, KeySlotKind::Fido2Hmac, final_label)
            .map_err(|e| e.to_string())?;
        hmac_secret.zeroize();

        slot.credential_id_b64 = Some(B64.encode(&cred_id));
        slot.hmac_salt_b64 = Some(B64.encode(hmac_salt));
        slot.device_name = Some("FIDO2 hmac-secret".to_string());
        Ok(slot)
    }
}

pub fn try_unwrap_with_fido2(
    hwnd_raw: Option<isize>,
    envelope: &VaultFileEnvelope,
    slot_id_hint: Option<&str>,
) -> Result<UnwrappedKey, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, envelope, slot_id_hint);
        return Err("Chave FIDO2 / YubiKey nativa está disponível no Windows.".into());
    }

    #[cfg(target_os = "windows")]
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
            return Err("Este cofre não possui nenhuma chave física FIDO2 / YubiKey cadastrada.".into());
        }

        let mut last_err = "Falha ao autenticar com a chave FIDO2 / YubiKey.".to_string();
        for slot in fido_slots {
            let (Some(cred_b64), Some(salt_b64)) =
                (slot.credential_id_b64.as_deref(), slot.hmac_salt_b64.as_deref())
            else {
                continue;
            };
            let Ok(cred_id) = B64.decode(cred_b64) else {
                continue;
            };
            let Ok(salt_vec) = B64.decode(salt_b64) else {
                continue;
            };
            if salt_vec.len() != 32 {
                continue;
            }
            let mut salt_32 = [0u8; 32];
            salt_32.copy_from_slice(&salt_vec);

            match win_webauthn::evaluate_hmac_secret(hwnd_raw, &cred_id, &salt_32) {
                Ok(mut hmac_secret) => {
                    let res = try_unwrap_key_slot_bytes(slot, &hmac_secret);
                    hmac_secret.zeroize();
                    if let Ok(dek) = res {
                        return Ok(UnwrappedKey {
                            dek,
                            slot_id: slot.id.clone(),
                        });
                    }
                    last_err = "O segredo retornado pela chave FIDO2 não corresponde ao cofre.".into();
                }
                Err(e) => {
                    last_err = e;
                }
            }
        }

        Err(last_err)
    }
}
