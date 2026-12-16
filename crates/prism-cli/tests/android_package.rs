//! #358: `android-run.sh` and `android-manifest-merge.py` use `PRISM_BUNDLE_ID`
//! (populated from `[android] bundle_id` / `[android] package` when set, else
//! `[app] bundle_id`) for `google-services.json` lookup, merged `${applicationId}`
//! placeholders, `AndroidManifest.xml` (`package` and `PrismFiles` authority),
//! and `adb` launch commands.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[path = "../src/temp_dir.rs"]
mod temp_dir;
use temp_dir::TempDir;

fn script() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("platform/scripts/android-run.sh");
    std::fs::read_to_string(path).unwrap()
}

/// Extracts the single assignment line starting with `prefix`.
fn extract_line(script: &str, prefix: &str) -> String {
    script
        .lines()
        .find(|l| l.trim_start().starts_with(prefix))
        .expect(prefix)
        .to_string()
}

/// Extracts a balanced bash `if ... fi` block starting at the line containing
/// `header`, skipping lines inside heredocs.
fn extract_if_block(script: &str, header: &str) -> String {
    let lines: Vec<&str> = script.lines().collect();
    let start = lines.iter().position(|l| l.contains(header)).expect(header);
    let mut depth = 0usize;
    let mut heredoc_end: Option<String> = None;
    for (idx, line) in lines[start..].iter().enumerate() {
        let trimmed = line.trim();
        if let Some(delim) = &heredoc_end {
            if trimmed == delim {
                heredoc_end = None;
            }
            continue;
        }
        if let Some((_, rest)) = trimmed.split_once("<<") {
            let delim = rest
                .trim_start_matches('-')
                .trim()
                .trim_matches(|c| c == '\'' || c == '"');
            if !delim.is_empty()
                && delim
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                heredoc_end = Some(delim.to_string());
            }
        }
        if trimmed.starts_with("if ") && trimmed.ends_with("then") {
            depth += 1;
        } else if trimmed == "fi" {
            depth = depth.checked_sub(1).expect("balanced if/fi");
            if depth == 0 {
                return lines[start..=start + idx].join("\n");
            }
        }
    }
    panic!("unterminated if block for {header}");
}

/// Extracts a heredoc from the line containing `header` through its `delimiter` line.
fn extract_heredoc(script: &str, header: &str, delimiter: &str) -> String {
    let lines: Vec<&str> = script.lines().collect();
    let start = lines.iter().position(|l| l.contains(header)).expect(header);
    let end = start
        + lines[start + 1..]
            .iter()
            .position(|l| l.trim() == delimiter)
            .expect(delimiter)
        + 1;
    lines[start..=end].join("\n")
}

#[test]
fn google_services_matches_android_package_id() {
    let dir = TempDir::new("android-pkg-fcm");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let gservices = dir.join("google-services.json");
    std::fs::write(
        &gservices,
        r#"{
  "project_info": {
    "project_number": "1234567890",
    "project_id": "example-proj",
    "storage_bucket": "example-proj.appspot.com"
  },
  "client": [
    {
      "client_info": {
        "mobilesdk_app_id": "1:1234567890:android:abcdef",
        "android_client_info": { "package_name": "com.example.my_app" }
      },
      "api_key": [{ "current_key": "AIzaTestKey" }]
    }
  ]
}"#,
    )
    .unwrap();

    let s = script();
    let app_id_line = extract_line(&s, "APP_ID=");
    let step = extract_if_block(&s, "if [[ -n \"$GSERVICES\" ]]; then");

    // Matches when `PRISM_BUNDLE_ID` is the Android package override.
    let ok_harness = format!(
        "set -euo pipefail\nOUT=\"{}\"\nGSERVICES=\"{}\"\nLIB=my_app\nPRISM_BUNDLE_ID=com.example.my_app\n{app_id_line}\n{step}\n",
        dir.join("out").display(),
        gservices.display(),
    );
    let out = Command::new("bash")
        .arg("-c")
        .arg(&ok_harness)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let xml = std::fs::read_to_string(dir.join("out/res/values/google_services.xml")).unwrap();
    assert!(xml.contains("1:1234567890:android:abcdef"), "{xml}");
    assert!(xml.contains("example-proj"), "{xml}");

    // Fails when `PRISM_BUNDLE_ID` does not match the package in google-services.json.
    let bad_harness = format!(
        "set -euo pipefail\nOUT=\"{}\"\nGSERVICES=\"{}\"\nLIB=my_app\nPRISM_BUNDLE_ID=com.example.myApp\n{app_id_line}\n{step}\n",
        dir.join("out").display(),
        gservices.display(),
    );
    let bad = Command::new("bash")
        .arg("-c")
        .arg(&bad_harness)
        .output()
        .unwrap();
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("google-services.json has no Android app for com.example.myApp"),
        "{stderr}"
    );
}

#[test]
fn manifest_merge_replaces_application_id_with_android_package() {
    let dir = TempDir::new("android-pkg-merge");
    let aar = dir.join("aar");
    std::fs::create_dir_all(&aar).unwrap();
    std::fs::write(
        aar.join("AndroidManifest.xml"),
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.google.firebase.messaging">
  <permission android:name="${applicationId}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION" android:protectionLevel="signature"/>
  <uses-permission android:name="${applicationId}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"/>
  <application>
    <provider android:name="com.google.firebase.provider.FirebaseInitProvider" android:authorities="${applicationId}.firebaseinitprovider" android:exported="false"/>
  </application>
</manifest>"#,
    )
    .unwrap();

    let merger =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("platform/scripts/android-manifest-merge.py");
    let out = Command::new("python3")
        .arg(&merger)
        .arg("com.example.my_app")
        .arg(&aar)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("com.example.my_app.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"),
        "{stdout}"
    );
    assert!(
        stdout.contains("android:authorities=\"com.example.my_app.firebaseinitprovider\""),
        "{stdout}"
    );
    assert!(!stdout.contains("${applicationId}"), "{stdout}");
}

#[test]
fn manifest_and_adb_launch_use_android_package_id() {
    let dir = TempDir::new("android-pkg-manifest");
    std::fs::create_dir_all(dir.join("out")).unwrap();

    let s = script();
    let app_id_line = extract_line(&s, "APP_ID=");
    let manifest_step = extract_heredoc(&s, "cat > \"$OUT/AndroidManifest.xml\" <<XML", "XML");
    let launch_step = extract_if_block(&s, "if [[ $LAUNCH == 1 ]]; then");

    let adb_log = dir.join("adb.log");
    let fake_adb = dir.join("adb");
    std::fs::write(
        &fake_adb,
        format!(
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> \"{}\"\n",
            adb_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();

    let harness = format!(
        r#"set -euo pipefail
OUT="{out}"
LIB="my_app"
PRISM_BUNDLE_ID="com.example.my_app"
{app_id_line}
APP_NAME="My App"
SCHEME="prism-my-app"
PERMS="" PUSH_PERMS="" CAR_FEATURES="" PUSH_QUERIES=""
ICON_ATTR="" NET_ATTR="" SCREEN_ORIENTATION=""
LAUNCHER="" RECEIVERS="" CAR_APP="" PUSH_APP=""
{manifest_step}
ADB="{adb}"
SERIAL="emulator-5554"
LAUNCH=1
AUTOMOTIVE=0
CAR=0
PRISM_PATH=""
{launch_step}
PRISM_PATH="/settings"
{launch_step}
PRISM_PATH=""
AUTOMOTIVE=1
CAR=1
{launch_step}
"#,
        out = dir.join("out").display(),
        adb = fake_adb.display(),
    );
    let out = Command::new("bash")
        .arg("-c")
        .arg(&harness)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let manifest = std::fs::read_to_string(dir.join("out/AndroidManifest.xml")).unwrap();
    assert!(
        manifest.contains("package=\"com.example.my_app\""),
        "{manifest}"
    );
    assert!(
        manifest.contains("android:authorities=\"com.example.my_app.prism.files\""),
        "{manifest}"
    );

    let launches = std::fs::read_to_string(&adb_log).unwrap();
    let lines: Vec<&str> = launches.lines().collect();
    assert_eq!(lines.len(), 3, "{launches}");
    assert!(
        lines[0].contains("com.example.my_app/dev.prism.PrismActivity"),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("-d prism-my-app:/settings com.example.my_app"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].contains("com.example.my_app/androidx.car.app.activity.CarAppActivity"),
        "{}",
        lines[2]
    );
}
