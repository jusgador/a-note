use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
}

const LANG_PT: u8 = 0;
const LANG_EN: u8 = 1;
/// "Automatic" on Android: the system language is read on first use, through JNI, and not at
/// startup, when the Android context might not be ready yet (reading it then would abort).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const LANG_SYSTEM: u8 = 2;

static CURRENT_LANG: AtomicU8 = AtomicU8::new(LANG_EN);

#[cfg(target_os = "windows")]
pub fn detect_system_locale() -> Option<String> {
    extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        Some(String::from_utf16_lossy(&buf[..(len as usize - 1)]))
    } else {
        None
    }
}

#[cfg(target_os = "android")]
pub fn detect_system_locale() -> Option<String> {
    crate::android_biometric::default_locale_tag()
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn detect_system_locale() -> Option<String> {
    std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()))
}

pub fn system_lang() -> Lang {
    match detect_system_locale() {
        Some(loc) if loc.to_ascii_lowercase().starts_with("pt") => Lang::Pt,
        _ => Lang::En,
    }
}

/// The language a setting names, or None for "auto" (follow the system).
fn explicit_lang(setting: &str) -> Option<Lang> {
    let lower = setting.trim().to_ascii_lowercase();
    if lower == "pt" || lower.starts_with("pt-") || lower.starts_with("pt_") {
        Some(Lang::Pt)
    } else if lower == "en" || lower.starts_with("en-") || lower.starts_with("en_") {
        Some(Lang::En)
    } else {
        None
    }
}

pub fn set_current_lang(setting: &str) {
    let val = match explicit_lang(setting) {
        Some(Lang::Pt) => LANG_PT,
        Some(Lang::En) => LANG_EN,
        #[cfg(target_os = "android")]
        None => LANG_SYSTEM,
        #[cfg(not(target_os = "android"))]
        None => match system_lang() {
            Lang::Pt => LANG_PT,
            Lang::En => LANG_EN,
        },
    };
    CURRENT_LANG.store(val, Ordering::Relaxed);
}

pub fn current_lang() -> Lang {
    match CURRENT_LANG.load(Ordering::Relaxed) {
        LANG_PT => Lang::Pt,
        LANG_SYSTEM => {
            static SYSTEM: std::sync::OnceLock<Lang> = std::sync::OnceLock::new();
            *SYSTEM.get_or_init(system_lang)
        }
        _ => Lang::En,
    }
}

pub fn is_pt() -> bool {
    current_lang() == Lang::Pt
}

pub fn tr<'a>(pt: &'a str, en: &'a str) -> &'a str {
    if is_pt() {
        pt
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_explicit_languages() {
        assert_eq!(explicit_lang("pt-BR"), Some(Lang::Pt));
        assert_eq!(explicit_lang("pt"), Some(Lang::Pt));
        assert_eq!(explicit_lang("en"), Some(Lang::En));
        assert_eq!(explicit_lang("en-US"), Some(Lang::En));
        // "auto" follows the system, which Android can only tell once the app is running
        assert_eq!(explicit_lang("auto"), None);
    }
}
