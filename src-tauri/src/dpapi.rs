use base64::{engine::general_purpose::STANDARD as B64, Engine};

#[cfg(target_os = "windows")]
const DPAPI_ENTROPY: &[u8] = b"AnoteENote_DPAPI_Entropy_V1";

/// Encrypts `plaintext` bound to the current Windows user via DPAPI (`CryptProtectData`),
/// returning a base64-encoded blob safe to persist in `%APPDATA%\AnoteENote\`.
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
        .map_err(|e| format!("Falha ao proteger segredo via Windows DPAPI: {}", e))?;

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
        .map_err(|e| format!("Blob DPAPI inválido: {}", e))?;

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
        .map_err(|e| format!("Falha ao decifrar segredo via Windows DPAPI: {}", e))?;

        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(result)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn protect_bytes_b64(plaintext: &[u8]) -> Result<String, String> {
    Ok(B64.encode(plaintext))
}

#[cfg(not(target_os = "windows"))]
pub fn unprotect_bytes_b64(encoded: &str) -> Result<Vec<u8>, String> {
    B64.decode(encoded.trim())
        .map_err(|e| format!("Erro ao decodificar segredo: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_protects_and_unprotects_secret() {
        let secret = b"anote-e-note-secret-key-32-bytes!";
        let protected = protect_bytes_b64(secret).expect("DPAPI protect");
        assert_ne!(protected.as_bytes(), secret);
        let recovered = unprotect_bytes_b64(&protected).expect("DPAPI unprotect");
        assert_eq!(recovered, secret);
    }
}
