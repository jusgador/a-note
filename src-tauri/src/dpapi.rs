use base64::{engine::general_purpose::STANDARD as B64, Engine};

#[cfg(target_os = "windows")]
const DPAPI_ENTROPY: &[u8] = b"ANote_DPAPI_Entropy_V1";

/// Encrypts `plaintext` bound to the current Windows user via DPAPI (`CryptProtectData`),
/// returning a base64-encoded blob safe to persist in `%APPDATA%\ANote\`.
#[cfg(target_os = "windows")]
pub fn protect_bytes_b64(plaintext: &[u8]) -> Result<String, String> {
    use std::ptr::null_mut;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut entropy = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    unsafe {
        CryptProtectData(
            &mut input,
            windows::core::PCWSTR::null(),
            Some(&mut entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| crate::trf!("Falha ao proteger segredo via Windows DPAPI: {}", "Failed to protect the secret with Windows DPAPI: {}", e))?;

        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let encoded = B64.encode(slice);
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(encoded)
    }
}

/// Decrypts a base64 DPAPI blob produced by `protect_bytes_b64`.
#[cfg(target_os = "windows")]
pub fn unprotect_bytes_b64(encoded: &str) -> Result<Vec<u8>, String> {
    use std::ptr::null_mut;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let mut raw = B64
        .decode(encoded.trim())
        .map_err(|e| crate::trf!("Blob DPAPI inválido: {}", "Invalid DPAPI blob: {}", e))?;

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: raw.len() as u32,
        pbData: raw.as_mut_ptr(),
    };
    let mut entropy = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    unsafe {
        CryptUnprotectData(
            &mut input,
            None,
            Some(&mut entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| crate::trf!("Falha ao decifrar segredo via Windows DPAPI: {}", "Failed to decrypt the secret with Windows DPAPI: {}", e))?;

        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(result)
    }
}

/// Marks a value sealed by the Android Keystore. Before it existed (up to v0.2.5) Android kept
/// these values in plain base64, which never contains ':'.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const ANDROID_KEYSTORE_PREFIX: &str = "aks1:";

/// The sealed part of a value written by the Android Keystore, or None for a legacy value.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn android_sealed_part(encoded: &str) -> Option<&str> {
    encoded.trim().strip_prefix(ANDROID_KEYSTORE_PREFIX)
}

/// Whether a stored value predates the current protection and should be written again.
pub fn needs_reprotect(encoded: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        android_sealed_part(encoded).is_none()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = encoded;
        false
    }
}

#[cfg(target_os = "android")]
pub fn protect_bytes_b64(plaintext: &[u8]) -> Result<String, String> {
    let sealed = crate::android_keystore::protect(plaintext)?;
    Ok(format!("{}{}", ANDROID_KEYSTORE_PREFIX, sealed))
}

#[cfg(target_os = "android")]
pub fn unprotect_bytes_b64(encoded: &str) -> Result<Vec<u8>, String> {
    match android_sealed_part(encoded) {
        Some(sealed) => crate::android_keystore::unprotect(sealed),
        // Written by v0.2.5 or earlier: read it so the caller can seal it again
        None => B64
            .decode(encoded.trim())
            .map_err(|e| crate::trf!("Erro ao decodificar segredo: {}", "Error decoding the secret: {}", e)),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn protect_bytes_b64(plaintext: &[u8]) -> Result<String, String> {
    Ok(B64.encode(plaintext))
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn unprotect_bytes_b64(encoded: &str) -> Result<Vec<u8>, String> {
    B64.decode(encoded.trim())
        .map_err(|e| crate::trf!("Erro ao decodificar segredo: {}", "Error decoding the secret: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_protects_and_unprotects_secret() {
        let secret = b"a-note-secret-key-32-bytes-test!!";
        let protected = protect_bytes_b64(secret).expect("DPAPI protect");
        assert_ne!(protected.as_bytes(), secret);
        let recovered = unprotect_bytes_b64(&protected).expect("DPAPI unprotect");
        assert_eq!(recovered, secret);
        assert!(!needs_reprotect(&protected));
    }

    #[test]
    fn android_keystore_values_are_told_apart_from_legacy_base64() {
        assert_eq!(android_sealed_part("aks1:QUJD"), Some("QUJD"));
        assert_eq!(android_sealed_part(" aks1:QUJD\n"), Some("QUJD"));
        // What v0.2.5 and earlier wrote on Android: the JSON in plain base64
        let legacy = B64.encode(br#"{"googleDrive":null,"onedrive":null}"#);
        assert_eq!(android_sealed_part(&legacy), None);
    }
}
