//! The Kotlin methods Rust calls through JNI must survive R8 in the Android release build. R8 sees
//! no caller for them and strips or renames them; a debug build (the test copy of the app) has no
//! R8, so it works there and fails only in the installed app, in silence. That is how 0.2.16 lost
//! `MainActivity.setHandwritingSheetOpen` (the S Pen's side button stopped erasing). This test
//! fails instead: every app class named in the Rust code needs a keep rule for its public static
//! methods in `proguard-rules.pro`.

use std::collections::BTreeSet;
use std::path::Path;

const PACKAGE: &str = "com.ricardo.anote.";

fn rust_sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("src folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("Rust source");
            out.push((path.display().to_string(), text));
        }
    }
}

/// The app's own classes named in a string literal of the Rust code: the ones it calls by JNI.
fn classes_called_from_rust() -> BTreeSet<String> {
    let mut sources = Vec::new();
    rust_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut sources);
    let quoted = format!("\"{PACKAGE}");
    let mut classes = BTreeSet::new();
    for (_, text) in &sources {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(&quoted) {
            rest = &rest[at + quoted.len()..];
            let end = rest.find('"').expect("closing quote");
            // Empty: this file's own `PACKAGE`
            if end > 0 {
                classes.insert(rest[..end].to_string());
            }
            rest = &rest[end..];
        }
    }
    classes
}

/// Classes whose public static methods a `-keep` or `-keepclassmembers` rule keeps.
fn classes_kept() -> BTreeSet<String> {
    let rules = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("gen/android/app/proguard-rules.pro"),
    )
    .expect("proguard-rules.pro");
    let mut kept = BTreeSet::new();
    let mut rest = rules.as_str();
    while let Some(at) = rest.find("\n-keep") {
        rest = &rest[at + 1..];
        let open = rest.find('{').expect("rule body");
        let close = open + rest[open..].find('}').expect("end of rule body");
        let head = rest[..open].trim();
        let body = &rest[open + 1..close];
        let class = head.rsplit(' ').next().unwrap_or_default();
        let applies = head.starts_with("-keep class ") || head.starts_with("-keepclassmembers class ");
        let keeps_statics = body.lines().any(|line| line.trim() == "public static *;");
        if applies && keeps_statics {
            if let Some(name) = class.strip_prefix(PACKAGE) {
                kept.insert(name.to_string());
            }
        }
        rest = &rest[close..];
    }
    kept
}

#[test]
fn every_class_rust_calls_keeps_its_static_methods_in_the_release_build() {
    let called = classes_called_from_rust();
    // The scan itself must find them, or the test would pass on nothing
    for expected in ["BiometricHelper", "Fido2Helper", "MainActivity", "QrScanner"] {
        assert!(called.contains(expected), "{expected} not found in the Rust code");
    }
    let kept = classes_kept();
    let missing: Vec<_> = called.difference(&kept).collect();
    assert!(
        missing.is_empty(),
        "no keep rule with `public static *;` in proguard-rules.pro for: {missing:?}"
    );
}
