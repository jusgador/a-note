//! Reading the pairing QR code with the phone's camera (`QrScanner.kt`: CameraX + zxing-cpp,
//! decoded on the device, without Google Play services).

use serde::Serialize;

/// What a reading came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum QrScan {
    Read { text: String },
    Cancelled,
    /// The camera permission was refused.
    Denied,
}

/// Turns `QrScanner.scan`'s reply into a result.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn from_reply(reply: &str) -> Result<QrScan, String> {
    if let Some(text) = reply.strip_prefix("OK:") {
        Ok(QrScan::Read { text: text.to_string() })
    } else if reply.starts_with("CANCEL:") {
        Ok(QrScan::Cancelled)
    } else if reply.starts_with("DENIED:") {
        Ok(QrScan::Denied)
    } else if let Some(err) = reply.strip_prefix("ERR:") {
        Err(err.to_string())
    } else {
        Err(format!("Resposta inesperada do leitor de QR code: {reply}"))
    }
}

#[cfg(target_os = "android")]
mod imp {
    use jni::objects::{JString, JValue};

    const CLASS: &str = "com.ricardo.anote.QrScanner";

    fn call(method: &str, sig: &str, args: &[JValue<'_, '_>]) -> Result<String, String> {
        crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let obj = env
                .call_static_method(cls, method, sig, args)
                .and_then(|v| v.l())
                .map_err(|e| crate::trf!("Falha JNI ao chamar {method}: {e}", "JNI failure calling {method}: {e}"))?;
            let text: String = env
                .get_string(&JString::from(obj))
                .map_err(|e| crate::trf!("Falha JNI ao ler resposta: {e}", "JNI failure reading the reply: {e}"))?
                .into();
            Ok(text)
        })
    }

    /// Opens the camera and waits for the user: blocks the calling thread.
    pub fn scan() -> Result<super::QrScan, String> {
        let pt = crate::i18n::is_pt();
        super::from_reply(&call("scan", "(Z)Ljava/lang/String;", &[JValue::Bool(u8::from(pt))])?)
    }

    pub fn open_app_settings() -> Result<(), String> {
        call("openAppSettings", "()Ljava/lang/String;", &[]).map(|_| ())
    }
}

#[cfg(target_os = "android")]
pub use imp::{open_app_settings, scan};

#[cfg(not(target_os = "android"))]
fn only_on_phones() -> String {
    crate::i18n::tr(
        "O leitor de QR code só existe no celular. Aqui, cole o código.",
        "The QR code reader only exists on the phone. Here, paste the code.",
    )
    .into()
}

#[cfg(not(target_os = "android"))]
pub fn scan() -> Result<QrScan, String> {
    Err(only_on_phones())
}

#[cfg(not(target_os = "android"))]
pub fn open_app_settings() -> Result<(), String> {
    Err(only_on_phones())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_from_the_reader_are_told_apart() {
        assert_eq!(
            from_reply("OK:anote://pair?d=abc").unwrap(),
            QrScan::Read { text: "anote://pair?d=abc".into() }
        );
        // A code may itself contain the separator
        assert_eq!(
            from_reply("OK:a:b").unwrap(),
            QrScan::Read { text: "a:b".into() }
        );
        assert_eq!(from_reply("CANCEL:").unwrap(), QrScan::Cancelled);
        assert_eq!(from_reply("DENIED:").unwrap(), QrScan::Denied);
        assert_eq!(from_reply("ERR:sem câmera").unwrap_err(), "sem câmera");
        assert!(from_reply("???").is_err());

        let json = serde_json::to_string(&QrScan::Read { text: "x".into() }).unwrap();
        assert_eq!(json, r#"{"kind":"read","text":"x"}"#);
        assert_eq!(serde_json::to_string(&QrScan::Denied).unwrap(), r#"{"kind":"denied"}"#);
    }
}
