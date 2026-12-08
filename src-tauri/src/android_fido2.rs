//! FIDO2 security keys on Android, over NFC and USB (`Fido2Helper.kt`, CTAP2 through
//! yubikit-android). Gives the same hmac-secret as webauthn.dll on Windows, so a key registered
//! on one opens the vault on the other.

#[cfg(target_os = "android")]
mod imp {
    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use jni::objects::{JObject, JString, JValue};
    use zeroize::Zeroize;

    const CLASS: &str = "com.ricardo.anote.Fido2Helper";

    /// When the key's PIN is verified, which changes the secret it gives (hmac-secret has one
    /// secret with verification and another without).
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum PinUse {
        Never = 0,
        Required = 1,
        /// What webauthn.dll does unless the PIN is required: verify it if the key has one.
        IfKeyHasOne = 2,
    }

    impl PinUse {
        /// How Windows asks a slot, from what it recorded (`fido2RequiresPin`).
        pub fn as_windows_asks(requires_pin: Option<bool>) -> Self {
            match requires_pin {
                Some(true) => PinUse::Required,
                Some(false) | None => PinUse::IfKeyHasOne,
            }
        }
    }

    pub fn is_available() -> bool {
        crate::android_biometric::with_app_class(CLASS, |env, cls| {
            env.call_static_method(cls, "isAvailable", "()Z", &[])
                .and_then(|v| v.z())
                .map_err(|e| e.to_string())
        })
        .unwrap_or(false)
    }

    enum Arg<'a> {
        Str(&'a str),
        Bool(bool),
    }

    /// Calls a static `String` method; "OK:" gives the rest, "ERR:"/"CANCEL:" the message.
    fn call(method: &str, sig: &str, args: &[Arg<'_>]) -> Result<String, String> {
        let reply = crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let mut objects: Vec<JObject<'_>> = Vec::new();
            for arg in args {
                if let Arg::Str(s) = arg {
                    objects.push(JObject::from(env.new_string(s).map_err(|e| e.to_string())?));
                }
            }
            let mut strings = objects.iter();
            let values: Vec<JValue<'_, '_>> = args
                .iter()
                .map(|arg| match arg {
                    Arg::Str(_) => JValue::Object(strings.next().expect("one object per string")),
                    Arg::Bool(b) => JValue::Bool(u8::from(*b)),
                })
                .collect();
            let obj = env
                .call_static_method(cls, method, sig, &values)
                .and_then(|v| v.l())
                .map_err(|e| crate::trf!("Falha JNI ao chamar {}: {}", "JNI failure calling {}: {}", method, e))?;
            let jstr = JString::from(obj);
            let s: String = env
                .get_string(&jstr)
                .map_err(|e| crate::trf!("Falha JNI ao ler resposta: {}", "JNI failure reading the reply: {}", e))?
                .into();
            Ok(s)
        })?;
        if let Some(ok) = reply.strip_prefix("OK:") {
            Ok(ok.to_string())
        } else if let Some(msg) = reply
            .strip_prefix("ERR:")
            .or_else(|| reply.strip_prefix("CANCEL:"))
        {
            Err(msg.to_string())
        } else {
            Err(crate::trf!("Resposta inesperada da chave física: {}", "Unexpected reply from the security key: {}", reply))
        }
    }

    fn secret_from_b64(s: &str) -> Result<[u8; 32], String> {
        let mut raw = B64
            .decode(s.trim())
            .map_err(|e| crate::trf!("Segredo da chave física inválido: {}", "Invalid security key secret: {}", e))?;
        let out: Result<[u8; 32], _> = raw.as_slice().try_into();
        raw.zeroize();
        out.map_err(|_| crate::i18n::tr("A chave física não devolveu um segredo de 32 bytes.", "The security key did not return a 32-byte secret.").to_string())
    }

    /// Creates the credential and reads its secret for `salt`. Returns (credential id, secret).
    #[allow(clippy::too_many_arguments)]
    pub fn enroll(
        rp_id: &str,
        rp_name: &str,
        user_id: &[u8],
        user_name: &str,
        user_display_name: &str,
        require_pin: bool,
        salt: &[u8; 32],
        title: &str,
    ) -> Result<(Vec<u8>, [u8; 32]), String> {
        let user_id_b64 = B64.encode(user_id);
        let salt_b64 = B64.encode(salt);
        let mut reply = call(
            "enroll",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZLjava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
            &[
                Arg::Str(rp_id),
                Arg::Str(rp_name),
                Arg::Str(&user_id_b64),
                Arg::Str(user_name),
                Arg::Str(user_display_name),
                Arg::Bool(require_pin),
                Arg::Str(&salt_b64),
                Arg::Str(title),
                Arg::Bool(crate::i18n::is_pt()),
            ],
        )?;
        let parsed = (|| {
            let (cred_b64, secret_b64) = reply
                .split_once(':')
                .ok_or_else(|| crate::i18n::tr("Resposta da chave física sem credencial.", "The security key's reply has no credential.").to_string())?;
            let cred = B64
                .decode(cred_b64)
                .map_err(|e| crate::trf!("Credencial inválida: {}", "Invalid credential: {}", e))?;
            if cred.is_empty() {
                return Err(
                    crate::i18n::tr("A chave FIDO2 não retornou um identificador de credencial válido.", "The FIDO2 key did not return a valid credential id.").into(),
                );
            }
            Ok((cred, secret_from_b64(secret_b64)?))
        })();
        reply.zeroize();
        parsed
    }

    /// Asks the key held up or plugged in for the secret of the credential it holds among
    /// `slots` (credential id, salt, when to verify the PIN). Returns its index and the secret.
    pub fn hmac_secret(
        rp_id: &str,
        slots: &[(Vec<u8>, [u8; 32], PinUse)],
        title: &str,
    ) -> Result<(usize, [u8; 32]), String> {
        let spec = slots
            .iter()
            .map(|(cred, salt, pin)| {
                format!(
                    "{} {} {}",
                    B64.encode(cred),
                    B64.encode(salt),
                    *pin as u8
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut reply = call(
            "getHmacSecret",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
            &[
                Arg::Str(rp_id),
                Arg::Str(&spec),
                Arg::Str(title),
                Arg::Bool(crate::i18n::is_pt()),
            ],
        )?;
        let parsed = (|| {
            let (index, secret_b64) = reply
                .split_once(':')
                .ok_or_else(|| crate::i18n::tr("Resposta da chave física sem índice.", "The security key's reply has no index.").to_string())?;
            let index: usize = index
                .parse()
                .map_err(|_| crate::i18n::tr("Resposta da chave física com índice inválido.", "The security key's reply has an invalid index.").to_string())?;
            if index >= slots.len() {
                return Err(
                    crate::i18n::tr("A chave FIDO2 respondeu por uma credencial que este cofre não conhece.", "The FIDO2 key answered for a credential this vault does not know.").into(),
                );
            }
            Ok((index, secret_from_b64(secret_b64)?))
        })();
        reply.zeroize();
        parsed
    }
}

#[cfg(target_os = "android")]
pub use imp::{enroll, hmac_secret, is_available, PinUse};
