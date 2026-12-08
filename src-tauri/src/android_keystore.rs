//! Local secrets sealed with an AES-256-GCM key of the Android Keystore
//! (`LocalSecretCipher.kt`). Plays on Android the part DPAPI plays on Windows: a copy of the
//! app's files is of no use away from this device. No fingerprint is asked, so background sync
//! can read the cloud tokens.

#[cfg(target_os = "android")]
mod imp {
    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use jni::objects::{JString, JValue};

    const CLASS: &str = "com.ricardo.anote.LocalSecretCipher";

    fn call(method: &str, arg_b64: &str) -> Result<String, String> {
        let reply = crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let j_arg = env.new_string(arg_b64).map_err(|e| e.to_string())?;
            let obj = env
                .call_static_method(
                    cls,
                    method,
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&j_arg)],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    crate::trf!(
                        "Falha JNI ao chamar {}: {}",
                        "JNI failure calling {}: {}",
                        method,
                        e
                    )
                })?;
            let jstr = JString::from(obj);
            let s: String = env
                .get_string(&jstr)
                .map_err(|e| {
                    crate::trf!(
                        "Falha JNI ao ler resposta: {}",
                        "JNI failure reading the reply: {}",
                        e
                    )
                })?
                .into();
            Ok(s)
        })?;
        if let Some(ok) = reply.strip_prefix("OK:") {
            Ok(ok.to_string())
        } else if let Some(err) = reply.strip_prefix("ERR:") {
            Err(err.to_string())
        } else {
            Err(format!(
                "Resposta inesperada do Android Keystore: {}",
                reply
            ))
        }
    }

    /// Returns the sealed value (IV + ciphertext + tag) in base64.
    pub fn protect(plaintext: &[u8]) -> Result<String, String> {
        call("protect", &B64.encode(plaintext))
    }

    pub fn unprotect(sealed_b64: &str) -> Result<Vec<u8>, String> {
        let plain_b64 = call("unprotect", sealed_b64)?;
        B64.decode(plain_b64.trim()).map_err(|e| {
            crate::trf!(
                "Resposta do Android Keystore inválida: {}",
                "Invalid Android Keystore reply: {}",
                e
            )
        })
    }
}

#[cfg(target_os = "android")]
pub use imp::{protect, unprotect};
