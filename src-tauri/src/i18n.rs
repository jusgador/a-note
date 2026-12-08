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

/// `tr` for a text with values: `crate::trf!("Cofre \"{}\"", "Vault \"{}\"", name)`.
#[macro_export]
macro_rules! trf {
    ($pt:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_pt() {
            format!($pt $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn trf_formats_in_the_current_language() {
        // Tests run in English, the default; switching the language here would reach the tests
        // running at the same time
        let name = "Pessoal";
        assert_eq!(crate::trf!("Cofre {}", "Vault {}", name), "Vault Pessoal");
        assert_eq!(crate::trf!("Cofre {name}", "Vault {name}"), "Vault Pessoal");
    }

    #[test]
    fn vault_errors_are_shown_in_english() {
        use crate::vault::VaultError;
        assert_eq!(
            VaultError::Locked.to_string(),
            "The vault is locked. Unlock it first."
        );
        assert_eq!(
            VaultError::Invalid("x".into()).to_string(),
            "Invalid operation: x"
        );
        assert_eq!(
            VaultError::from(crate::crypto::CryptoError::DecryptionFailed).to_string(),
            "Wrong password or key, or a corrupted file."
        );
    }

    /// The app is also for people who only read English: every text the user can see needs an
    /// English version. A Portuguese text passes only as the first text of `tr`/`trf!`, in a
    /// branch for Portuguese (`if is_pt()`, `X if pt =>`), or in a log or a panic, which the user
    /// does not see. Tests are not checked.
    #[test]
    fn no_message_is_only_in_portuguese() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for file in rust_files(&src) {
            let rel = file
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel.ends_with("_tests.rs") || rel.ends_with("/tests.rs") || rel == "i18n.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&file)
                .unwrap()
                .replace("\r\n", "\n");
            let code = match text.find("#[cfg(test)]\nmod ") {
                Some(end) => &text[..end],
                None => &text[..],
            };
            for (start, content) in string_literals(code) {
                if looks_portuguese(content) && !has_english(code, start) {
                    let line = code[..start].matches('\n').count() + 1;
                    found.push(format!("{rel}:{line}: \"{content}\""));
                }
            }
        }
        assert!(
            found.is_empty(),
            "{} texts only in Portuguese (use tr or trf!):\n{}",
            found.len(),
            found.join("\n")
        );
    }

    fn rust_files(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(rust_files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
        files
    }

    /// String literals of Rust code, outside comments, with the offset where each starts.
    fn string_literals(code: &str) -> Vec<(usize, &str)> {
        let b = code.as_bytes();
        let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    i = code[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                }
                b'\'' => {
                    // A char literal ('x', '\n', '"') or a lifetime ('a)
                    if b.get(i + 1) == Some(&b'\\') {
                        let mut j = i + 3;
                        while j < b.len() && b[j] != b'\'' {
                            j += 1;
                        }
                        i = j + 1;
                    } else {
                        let after = code[i + 1..].chars().next().map_or(0, char::len_utf8) + i + 1;
                        i = if b.get(after) == Some(&b'\'') {
                            after + 1
                        } else {
                            i + 1
                        };
                    }
                }
                b'r' if matches!(b.get(i + 1), Some(b'"' | b'#'))
                    && (i == 0
                        || !ident(b[i - 1])
                        || (b[i - 1] == b'b' && (i < 2 || !ident(b[i - 2])))) =>
                {
                    let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                    let open = i + 1 + hashes;
                    if b.get(open) != Some(&b'"') {
                        i += 1;
                        continue;
                    }
                    let close = format!("\"{}", "#".repeat(hashes));
                    let end = code[open + 1..]
                        .find(&close)
                        .map_or(b.len(), |e| open + 1 + e);
                    out.push((i, &code[open + 1..end]));
                    i = end + close.len();
                }
                b'"' => {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != b'"' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    out.push((i, &code[i + 1..j.min(b.len())]));
                    i = j + 1;
                }
                _ => i += 1,
            }
        }
        out
    }

    fn looks_portuguese(text: &str) -> bool {
        const WORDS: &[&str] = &[
            "cofre",
            "cofres",
            "arquivo",
            "arquivos",
            "pasta",
            "senha",
            "nota",
            "notas",
            "chave",
            "erro",
            "falha",
            "nenhum",
            "nenhuma",
            "aparelho",
            "computador",
            "anexo",
            "anexos",
            "inválido",
            "inválida",
            "tente",
            "novo",
            "nuvem",
            "rede",
            "foi",
            "está",
            "sem",
            "para",
        ];
        // An identifier such as "rede-local" is data, not a text for the user
        let identifier = text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c));
        text.chars().any(|c| "ãõçáéíóúâêôàÃÕÇÁÉÍÓÚÂÊÔÀ".contains(c))
            || !identifier
                && text
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| WORDS.contains(&w.to_lowercase().as_str()))
    }

    /// Whether the literal starting at `start` has an English version or is never shown.
    fn has_english(code: &str, start: usize) -> bool {
        let before = code[..start].trim_end();
        let call = before.strip_suffix('(').map(str::trim_end).unwrap_or("");
        let name = call
            .rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '!'))
            .next()
            .unwrap_or("");
        if name == "tr" || name == "trf!" {
            return true;
        }
        const NOT_SHOWN: &[&str] = &[
            "println!",
            "eprintln!",
            "print!",
            "eprint!",
            "log::error!",
            "log::warn!",
            "log::info!",
            "log::debug!",
            "log::trace!",
            "panic!",
            "unreachable!",
            ".expect",
        ];
        if NOT_SHOWN.iter().any(|m| call.ends_with(m)) {
            return true;
        }
        // In a branch for Portuguese: after the test, before any `else`, other arm or statement
        const MARKERS: &[&str] = &["is_pt()", "if pt ", "if pt{"];
        let Some(marker) = MARKERS
            .iter()
            .filter_map(|m| before.rfind(m).map(|p| p + m.len()))
            .max()
        else {
            return false;
        };
        let between = &before[marker..];
        between.len() < 2000
            && !between.contains("else")
            && !between.contains(';')
            && between.matches("=>").count() <= 1
    }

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
