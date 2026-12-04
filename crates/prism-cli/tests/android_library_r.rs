//! #346: the libraries' R classes (`aapt2 link --extra-packages`, written to
//! `$OUT/rjava`) are compiled whenever a library brings resources: Firebase
//! and Play services (`PRISM_GOOGLE_SERVICES`) and Play Billing
//! (`PRISM_STORE`) read their resource ids from them, as the car library
//! does. Without them, an app with FCM crashed at launch
//! (`NoClassDefFoundError: com.google.android.gms.base.R$string`).
//!
//! Runs the script's Java sources section with each set of libraries.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

/// From `SOURCES=(` to the line adding the billing sources, included.
fn section() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("platform/scripts/android-run.sh");
    let script = std::fs::read_to_string(path).unwrap();
    let lines: Vec<&str> = script.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("SOURCES=("))
        .expect("SOURCES");
    let end = start
        + lines[start..]
            .iter()
            .position(|l| l.contains("android/billing"))
            .expect("billing");
    lines[start..=end].join("\n")
}

/// The Java sources for `CAR`, `GSERVICES`, `STORE` and `LIB_PKGS`.
fn sources(car: &str, gservices: &str, store: &str, lib_pkgs: &str) -> Vec<String> {
    let script = format!(
        "set -euo pipefail\nPLATFORM=/p OUT=/o CAR='{car}' GSERVICES='{gservices}' STORE='{store}' LIB_PKGS='{lib_pkgs}'\n{}\nprintf '%s\\n' \"${{SOURCES[@]}}\"\n",
        section()
    );
    let out = Command::new("bash").arg("-c").arg(script).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn library_r_classes_are_compiled_with_any_library() {
    let fcm = sources(
        "0",
        "google-services.json",
        "",
        "com.google.android.gms.base:com.google.firebase.messaging",
    );
    assert!(fcm.contains(&"/o/rjava".into()), "{fcm:?}");
    assert!(fcm.contains(&"/p/android/fcm".into()), "{fcm:?}");

    let store = sources("0", "", "1", "com.android.billingclient");
    assert!(store.contains(&"/o/rjava".into()), "{store:?}");

    let car = sources("1", "", "", "androidx.car.app");
    assert!(car.contains(&"/o/rjava".into()), "{car:?}");
    assert!(car.contains(&"/p/android/car".into()), "{car:?}");
}

#[test]
fn no_library_no_r_classes() {
    assert_eq!(sources("0", "", "", ""), ["/p/android/java", "/o/gen"]);
}
