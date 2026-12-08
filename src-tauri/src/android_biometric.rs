#[cfg(target_os = "android")]
mod imp {
    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

    fn with_helper_class<F, R>(f: F) -> Result<R, String>
    where
        F: FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> Result<R, String>,
    {
        with_app_class("com.ricardo.anote.BiometricHelper", f)
    }

    /// The app's current locale as a BCP 47 tag ("pt-BR"), from `java.util.Locale`. Android sets
    /// no LANG or LC_* variables, so this is the only way to know the system language.
    pub(crate) fn default_locale_tag() -> Option<String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let res = (|| -> jni::errors::Result<String> {
            let locale = env
                .call_static_method("java/util/Locale", "getDefault", "()Ljava/util/Locale;", &[])?
                .l()?;
            let tag = env
                .call_method(&locale, "toLanguageTag", "()Ljava/lang/String;", &[])?
                .l()?;
            let tag: String = env.get_string(&JString::from(tag))?.into();
            Ok(tag)
        })();
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        res.ok()
    }

    /// Runs `f` with one of the app's own Kotlin classes, on a thread attached to the JVM.
    pub(crate) fn with_app_class<F, R>(class_name: &str, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> Result<R, String>,
    {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| crate::trf!("Falha ao acessar JavaVM Android: {}", "Failed to reach the Android JavaVM: {}", e))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| crate::trf!("Falha ao anexar thread JNI: {}", "Failed to attach the JNI thread: {}", e))?;

        let context_obj = unsafe { JObject::from_raw(ctx.context().cast()) };
        // IMPORTANT: Call `Context.getClassLoader()` on the Context INSTANCE (not on its Class,
        // because `android.app.Application.class.getClassLoader()` is the system BootClassLoader
        // and cannot see app classes like `com.ricardo.anote.BiometricHelper`).
        let loader = env
            .call_method(
                &context_obj,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| {
                let _ = env.exception_clear();
                format!("JNI Context.getClassLoader falhou: {}", e)
            })?;
        let cls_name = env
            .new_string(class_name)
            .map_err(|e| format!("JNI new_string falhou: {}", e))?;
        let helper_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&cls_name)],
            )
            .and_then(|v| v.l())
            .map_err(|e| {
                let _ = env.exception_clear();
                format!("JNI loadClass({}) falhou: {}", class_name, e)
            })?;
        let helper_cls = JClass::from(helper_obj);

        let res = f(&mut env, &helper_cls);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        res
    }

    pub fn is_available() -> bool {
        with_helper_class(|env, cls| {
            env.call_static_method(cls, "isAvailable", "()Z", &[])
                .and_then(|v| v.z())
                .map_err(|e| e.to_string())
        })
        .unwrap_or(false)
    }

    pub fn get_device_model() -> String {
        with_helper_class(|env, cls| {
            let obj = env
                .call_static_method(cls, "getDeviceModel", "()Ljava/lang/String;", &[])
                .and_then(|v| v.l())
                .map_err(|e| e.to_string())?;
            let jstr = JString::from(obj);
            let s: String = env
                .get_string(&jstr)
                .map_err(|e| e.to_string())?
                .into();
            Ok(s)
        })
        .unwrap_or_else(|_| "Android".to_string())
    }

    pub fn delete_key(slot_id: &str) {
        let _ = with_helper_class(|env, cls| {
            let j_slot = env.new_string(slot_id).map_err(|e| e.to_string())?;
            env.call_static_method(
                cls,
                "deleteKey",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&j_slot)],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        });
    }

    /// Why a biometric operation failed.
    pub struct BiometricFailure {
        pub message: String,
        /// The Keystore key of the slot is gone for good (deleted, or invalidated by a new
        /// fingerprint): this device's link to the slot can no longer open anything.
        pub key_gone: bool,
    }

    fn call_bio_crypto(
        method: &str,
        slot_id: &str,
        payload_b64: &str,
        title: &str,
        subtitle: &str,
        cancel_label: &str,
    ) -> Result<String, BiometricFailure> {
        let failure = |message: String, key_gone: bool| BiometricFailure { message, key_gone };
        let raw_reply = with_helper_class(|env, cls| {
            let j_slot = env.new_string(slot_id).map_err(|e| e.to_string())?;
            let j_payload = env.new_string(payload_b64).map_err(|e| e.to_string())?;
            let j_title = env.new_string(title).map_err(|e| e.to_string())?;
            let j_subtitle = env.new_string(subtitle).map_err(|e| e.to_string())?;
            let j_cancel = env.new_string(cancel_label).map_err(|e| e.to_string())?;

            let obj = env
                .call_static_method(
                    cls,
                    method,
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[
                        JValue::Object(&j_slot),
                        JValue::Object(&j_payload),
                        JValue::Object(&j_title),
                        JValue::Object(&j_subtitle),
                        JValue::Object(&j_cancel),
                    ],
                )
                .and_then(|v| v.l())
                .map_err(|e| crate::trf!("Falha JNI ao chamar {}: {}", "JNI failure calling {}: {}", method, e))?;

            let jstr = JString::from(obj);
            let reply: String = env
                .get_string(&jstr)
                .map_err(|e| crate::trf!("Falha JNI ao ler resposta: {}", "JNI failure reading the reply: {}", e))?
                .into();
            Ok(reply)
        })
        .map_err(|e| failure(e, false))?;

        if let Some(ok_val) = raw_reply.strip_prefix("OK:") {
            Ok(ok_val.to_string())
        } else if let Some(err_val) = raw_reply.strip_prefix("ERR:") {
            Err(failure(err_val.to_string(), false))
        } else if let Some(gone) = raw_reply.strip_prefix("GONE:") {
            Err(failure(gone.to_string(), true))
        } else {
            Err(failure(
                crate::trf!("Resposta biométrica inesperada: {}", "Unexpected biometric reply: {}", raw_reply),
                false,
            ))
        }
    }

    pub fn encrypt_with_biometric(
        slot_id: &str,
        plaintext: &[u8],
        title: &str,
        subtitle: &str,
        cancel_label: &str,
    ) -> Result<String, String> {
        let b64 = B64.encode(plaintext);
        call_bio_crypto(
            "encryptWithBiometric",
            slot_id,
            &b64,
            title,
            subtitle,
            cancel_label,
        )
        .map_err(|f| f.message)
    }

    pub fn decrypt_with_biometric(
        slot_id: &str,
        sealed_b64: &str,
        title: &str,
        subtitle: &str,
        cancel_label: &str,
    ) -> Result<Vec<u8>, BiometricFailure> {
        let b64 = call_bio_crypto(
            "decryptWithBiometric",
            slot_id,
            sealed_b64,
            title,
            subtitle,
            cancel_label,
        )?;
        B64.decode(b64.trim()).map_err(|e| BiometricFailure {
            message: crate::trf!("Segredo biométrico decifrado inválido: {}", "Invalid decrypted biometric secret: {}", e),
            key_gone: false,
        })
    }
}

#[cfg(target_os = "android")]
pub(crate) use imp::{default_locale_tag, with_app_class};
#[cfg(target_os = "android")]
pub use imp::{
    decrypt_with_biometric, delete_key, encrypt_with_biometric, get_device_model, is_available,
};
