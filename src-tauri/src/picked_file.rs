//! Files the user picks with the system dialog: a backup to restore or save, a keyfile to read
//! or create.
//!
//! On Windows the dialog answers with a path. On Android it answers with a `content://` address,
//! which `std::fs` cannot open: there the picked file is copied into a private folder of the app
//! (`PickedFile.kt`) for reading, or written there first and then copied into the picked
//! document. The copy is removed as soon as it is no longer needed.
//!
//! The dialog is opened by this side of the app (`commands::pick_path`), never by the page, and
//! what the user picked stays here (`Picks`): the page gets a token and a name to show. No
//! command takes a path from the page, so a script running in a window cannot have a keyfile
//! or a backup written over a file of its choice, nor a vault created or read where it says.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a pick is for. A token only works with the commands that take that kind of pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickPurpose {
    /// Folder for a vault about to be created.
    NewVaultFolder,
    /// Folder that already holds a `vault.snote`.
    ExistingVaultFolder,
    /// Folder a backup is restored into.
    RestoreFolder,
    KeyfileToRead,
    /// A keyfile about to be generated: once written, it can also be read.
    KeyfileToSave,
    BackupToRead,
    BackupToSave,
}

impl PickPurpose {
    pub fn is_folder(self) -> bool {
        matches!(
            self,
            Self::NewVaultFolder | Self::ExistingVaultFolder | Self::RestoreFolder
        )
    }

    pub fn is_save(self) -> bool {
        matches!(self, Self::KeyfileToSave | Self::BackupToSave)
    }
}

/// What the page gets for a pick: the token to hand back, and what to show the user (the path
/// on a computer, the file's name for an Android address).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    pub token: String,
    pub label: String,
}

/// The files and folders the user picked since the app started, most recent last. Kept in
/// memory only; the oldest go when there are more than `MAX_HELD`.
#[derive(Default)]
pub struct Picks {
    held: Mutex<VecDeque<Held>>,
}

struct Held {
    token: String,
    purpose: PickPurpose,
    /// A path, or on Android a `content://` address.
    target: String,
}

const MAX_HELD: usize = 32;

impl Picks {
    /// Keeps what the dialog answered and returns what the page may know of it.
    pub fn hold(&self, purpose: PickPurpose, target: String) -> Picked {
        let picked = Picked {
            token: uuid::Uuid::new_v4().to_string(),
            label: if is_content_uri(&target) {
                display_name(&target)
            } else {
                target.clone()
            },
        };
        if let Ok(mut held) = self.held.lock() {
            held.push_back(Held {
                token: picked.token.clone(),
                purpose,
                target,
            });
            while held.len() > MAX_HELD {
                held.pop_front();
            }
        }
        picked
    }

    /// The path or address behind `token`, if it was picked for one of `purposes`. A token
    /// keeps working until the app closes: the same keyfile serves several unlock attempts.
    pub fn target(&self, token: &str, purposes: &[PickPurpose]) -> Result<String, String> {
        let held = self.held.lock().map_err(|e| e.to_string())?;
        held.iter()
            .find(|h| h.token == token && purposes.contains(&h.purpose))
            .map(|h| h.target.clone())
            .ok_or_else(|| {
                crate::i18n::tr(
                    "Escolha o arquivo ou a pasta de novo.",
                    "Choose the file or folder again.",
                )
                .to_string()
            })
    }
}

/// Whether `picked` is an Android document address rather than a path.
pub fn is_content_uri(picked: &str) -> bool {
    picked.starts_with("content://")
}

/// A picked file ready to be read from a path. For a `content://` address, a private copy that is
/// deleted when this value is dropped.
pub struct PickedInput {
    path: PathBuf,
    temp_dir: Option<PathBuf>,
}

impl PickedInput {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PickedInput {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp_dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Makes the picked file readable from a path.
pub fn open_input(picked: &str) -> Result<PickedInput, String> {
    if !is_content_uri(picked) {
        return Ok(PickedInput {
            path: PathBuf::from(picked),
            temp_dir: None,
        });
    }
    let (dir, path) = new_temp_file(&display_name(picked))?;
    let input = PickedInput {
        path,
        temp_dir: Some(dir),
    };
    platform::copy_to_file(picked, &input.path)?;
    Ok(input)
}

/// Runs `write` on a path and leaves its result in the picked file. Returns what `write` returned.
pub fn write_output<T>(
    picked: &str,
    write: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    if !is_content_uri(picked) {
        return write(Path::new(picked));
    }
    let (dir, path) = new_temp_file(&display_name(picked))?;
    let result = write(&path).and_then(|value| {
        platform::copy_from_file(&path, picked)?;
        Ok(value)
    });
    let _ = fs::remove_dir_all(&dir);
    result
}

/// The file name the user knows for the picked file (for a path, its last part).
pub fn display_name(picked: &str) -> String {
    let name = if is_content_uri(picked) {
        platform::display_name(picked)
    } else {
        Path::new(picked)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    safe_file_name(&name)
}

/// A name usable as one file name: no folders, nothing hidden, never empty.
pub(crate) fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    let cleaned: String = cleaned.chars().take(200).collect();
    if cleaned.is_empty() {
        crate::i18n::tr("arquivo", "file").to_string()
    } else {
        cleaned
    }
}

/// A new empty folder for one copy, with the file path inside it. The file keeps the picked
/// name, so whatever reads it (a keyfile's default label, for example) sees the real name.
fn new_temp_file(name: &str) -> Result<(PathBuf, PathBuf), String> {
    let dir = crate::paths::app_config_dir()
        .join("picked-tmp")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(&dir).map_err(|e| {
        crate::trf!(
            "Não foi possível preparar a cópia do arquivo: {}",
            "Could not prepare the copy of the file: {}",
            e
        )
    })?;
    let path = dir.join(name);
    Ok((dir, path))
}

/// Removes copies left by an earlier run that ended before cleaning up (the app was killed).
pub fn remove_leftover_copies() {
    let _ = fs::remove_dir_all(crate::paths::app_config_dir().join("picked-tmp"));
}

#[cfg(target_os = "android")]
mod platform {
    use std::path::Path;

    use jni::objects::{JString, JValue};

    const CLASS: &str = "com.ricardo.anote.PickedFile";

    fn call(method: &str, a: &str, b: &str) -> Result<String, String> {
        crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let ja = env.new_string(a).map_err(|e| e.to_string())?;
            let jb = env.new_string(b).map_err(|e| e.to_string())?;
            let obj = env
                .call_static_method(
                    cls,
                    method,
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&ja), JValue::Object(&jb)],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    let _ = env.exception_clear();
                    crate::trf!(
                        "Falha JNI em PickedFile.{}: {}",
                        "JNI failure in PickedFile.{}: {}",
                        method,
                        e
                    )
                })?;
            let s: String = env
                .get_string(&JString::from(obj))
                .map_err(|e| e.to_string())?
                .into();
            Ok(s)
        })
    }

    fn reply(raw: String, reading: bool) -> Result<(), String> {
        if raw.starts_with("OK:") {
            Ok(())
        } else {
            let detail = raw.strip_prefix("ERR:").unwrap_or(&raw);
            Err(if reading {
                crate::trf!(
                    "Não foi possível ler o arquivo escolhido: {}",
                    "Could not read the chosen file: {}",
                    detail
                )
            } else {
                crate::trf!(
                    "Não foi possível gravar o arquivo escolhido: {}",
                    "Could not write the chosen file: {}",
                    detail
                )
            })
        }
    }

    pub fn copy_to_file(uri: &str, dest: &Path) -> Result<(), String> {
        reply(call("copyToFile", uri, &dest.to_string_lossy())?, true)
    }

    pub fn copy_from_file(src: &Path, uri: &str) -> Result<(), String> {
        reply(call("copyFromFile", &src.to_string_lossy(), uri)?, false)
    }

    pub fn display_name(uri: &str) -> String {
        crate::android_biometric::with_app_class(CLASS, |env, cls| {
            let ju = env.new_string(uri).map_err(|e| e.to_string())?;
            let obj = env
                .call_static_method(
                    cls,
                    "displayName",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&ju)],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    let _ = env.exception_clear();
                    e.to_string()
                })?;
            let s: String = env
                .get_string(&JString::from(obj))
                .map_err(|e| e.to_string())?
                .into();
            Ok(s)
        })
        .unwrap_or_default()
    }
}

/// Only Android's dialog answers with `content://`; elsewhere such an address is refused.
#[cfg(not(target_os = "android"))]
mod platform {
    use std::path::Path;

    fn unsupported() -> String {
        crate::i18n::tr(
            "Endereço content:// só existe no Android.",
            "A content:// address only exists on Android.",
        )
        .into()
    }

    pub fn copy_to_file(_uri: &str, _dest: &Path) -> Result<(), String> {
        Err(unsupported())
    }

    pub fn copy_from_file(_src: &Path, _uri: &str) -> Result<(), String> {
        Err(unsupported())
    }

    pub fn display_name(_uri: &str) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_used_as_it_is() {
        let input = open_input("C:\\Backups\\cofre.sbackup").unwrap();
        assert_eq!(input.path(), Path::new("C:\\Backups\\cofre.sbackup"));
        let got = write_output("C:\\Backups\\novo.sbackup", |p| Ok(p.to_path_buf())).unwrap();
        assert_eq!(got, PathBuf::from("C:\\Backups\\novo.sbackup"));
    }

    #[test]
    fn names_never_leave_their_folder() {
        assert_eq!(safe_file_name("cofre.sbackup"), "cofre.sbackup");
        assert_eq!(safe_file_name("../../registry.json"), "_.._registry.json");
        assert_eq!(safe_file_name("a/b\\c"), "a_b_c");
        assert_eq!(safe_file_name(".oculto"), "oculto");
        assert_eq!(safe_file_name("  "), "file");
        assert_eq!(safe_file_name(".."), "file");
    }

    #[test]
    fn a_pick_is_found_only_by_its_token_and_for_what_it_was_picked() {
        let picks = Picks::default();
        let folder = picks.hold(PickPurpose::NewVaultFolder, "D:\\Cofres\\Novo".into());
        let backup = picks.hold(PickPurpose::BackupToSave, "D:\\Backups\\a.sbackup".into());
        assert_eq!(folder.label, "D:\\Cofres\\Novo");
        assert_ne!(folder.token, backup.token);

        assert_eq!(
            picks.target(&folder.token, &[PickPurpose::NewVaultFolder]).unwrap(),
            "D:\\Cofres\\Novo"
        );
        // More than once: the token is not spent by being used
        assert!(picks.target(&folder.token, &[PickPurpose::NewVaultFolder]).is_ok());

        // A folder picked for a new vault is not a place to write a backup or a keyfile
        assert!(picks
            .target(&folder.token, &[PickPurpose::BackupToSave, PickPurpose::KeyfileToSave])
            .is_err());
        assert!(picks.target(&backup.token, &[PickPurpose::KeyfileToSave]).is_err());

        // What the page could try instead of a token
        for forged in ["", "D:\\Backups\\a.sbackup", "C:\\Windows\\win.ini", "../x"] {
            assert!(picks.target(forged, &[PickPurpose::BackupToSave]).is_err(), "{forged}");
        }
    }

    #[test]
    fn only_the_most_recent_picks_are_kept() {
        let picks = Picks::default();
        let first = picks.hold(PickPurpose::KeyfileToRead, "primeiro".into());
        let mut last = first.clone();
        for i in 0..MAX_HELD {
            last = picks.hold(PickPurpose::KeyfileToRead, format!("arquivo {i}"));
        }
        assert!(picks.target(&first.token, &[PickPurpose::KeyfileToRead]).is_err());
        assert!(picks.target(&last.token, &[PickPurpose::KeyfileToRead]).is_ok());
    }

    #[test]
    fn content_address_is_recognized() {
        assert!(is_content_uri(
            "content://com.android.providers.downloads.documents/document/msf%3A1000"
        ));
        assert!(!is_content_uri("D:\\content\\x.skey"));
    }
}
