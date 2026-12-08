//! Saves a decrypted attachment in the phone's Download folder (`AttachmentExport.kt`). In the
//! Android WebView a link with `download` does nothing, so the attachment "Download" button
//! needs this path; on Windows the WebView saves the file itself.

#[cfg(target_os = "android")]
mod imp {
    use jni::objects::{JObject, JString, JValue};

    const CLASS: &str = "com.ricardo.anote.AttachmentExport";

    /// Returns where the file was saved, as the user would look for it (`Download/name.ext`).
    pub fn save_to_downloads(file_name: &str, mime_type: &str, data: &[u8]) -> Result<String, String> {
        let reply = crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let j_name = env.new_string(file_name).map_err(|e| e.to_string())?;
            let j_mime = env.new_string(mime_type).map_err(|e| e.to_string())?;
            let j_data = env.byte_array_from_slice(data).map_err(|e| e.to_string())?;
            let obj = env
                .call_static_method(
                    cls,
                    "saveToDownloads",
                    "(Ljava/lang/String;Ljava/lang/String;[B)Ljava/lang/String;",
                    &[
                        JValue::Object(&j_name),
                        JValue::Object(&j_mime),
                        JValue::Object(&JObject::from(j_data)),
                    ],
                )
                .and_then(|v| v.l())
                .map_err(|e| crate::trf!("Falha JNI ao salvar o anexo: {}", "JNI failure saving the attachment: {}", e))?;
            let jstr = JString::from(obj);
            let s: String = env
                .get_string(&jstr)
                .map_err(|e| crate::trf!("Falha JNI ao ler resposta: {}", "JNI failure reading the reply: {}", e))?
                .into();
            Ok(s)
        })?;
        if let Some(ok) = reply.strip_prefix("OK:") {
            Ok(ok.to_string())
        } else if let Some(err) = reply.strip_prefix("ERR:") {
            Err(err.to_string())
        } else {
            Err(format!("Resposta inesperada do Android: {}", reply))
        }
    }
}

#[cfg(target_os = "android")]
pub use imp::save_to_downloads;
