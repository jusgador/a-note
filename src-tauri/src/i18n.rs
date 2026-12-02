use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
}

const LANG_PT: u8 = 0;
const LANG_EN: u8 = 1;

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

#[cfg(not(target_os = "windows"))]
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

pub fn resolve_lang(setting: &str) -> Lang {
    let lower = setting.trim().to_ascii_lowercase();
    if lower == "pt" || lower.starts_with("pt-") || lower.starts_with("pt_") {
        Lang::Pt
    } else if lower == "en" || lower.starts_with("en-") || lower.starts_with("en_") {
        Lang::En
    } else {
        system_lang()
    }
}

pub fn set_current_lang(setting: &str) -> Lang {
    let resolved = resolve_lang(setting);
    let val = match resolved {
        Lang::Pt => LANG_PT,
        Lang::En => LANG_EN,
    };
    CURRENT_LANG.store(val, Ordering::Relaxed);
    resolved
}

pub fn current_lang() -> Lang {
    match CURRENT_LANG.load(Ordering::Relaxed) {
        LANG_PT => Lang::Pt,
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
        assert_eq!(resolve_lang("pt-BR"), Lang::Pt);
        assert_eq!(resolve_lang("pt"), Lang::Pt);
        assert_eq!(resolve_lang("en"), Lang::En);
        assert_eq!(resolve_lang("en-US"), Lang::En);
    }
}
