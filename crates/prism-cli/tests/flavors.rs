//! End-to-end CLI tests for build flavors (`--flavor`, `PRISM_FLAVOR`,
//! `[flavor.<name>]`, `[env]`, `prism config`, store safety, and artifact
//! isolation).

use std::path::Path;
use std::process::Command;

#[path = "../src/temp_dir.rs"]
mod temp_dir;
use temp_dir::TempDir;

fn prism_bin() -> &'static str {
    env!("CARGO_BIN_EXE_prism")
}

fn host_target() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "windows"
    }
}

fn write(dir: &Path, rel: &str, contents: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, contents).unwrap();
}

fn setup_flavor_app(dir: &Path, prism_toml: &str) {
    write(
        dir,
        "Cargo.toml",
        r#"[package]
name = "flavor_demo"
version = "0.1.0"
edition = "2024"

[workspace]
"#,
    );
    write(
        dir,
        "src/main.rs",
        r#"fn main() {
    println!("FLAVOR={:?}", option_env!("PRISM_FLAVOR"));
    println!("API_URL={:?}", option_env!("API_URL"));
    println!("SHARED={:?}", option_env!("SHARED_KEY"));
}
"#,
    );
    write(dir, "Prism.toml", prism_toml);
}

#[test]
fn prism_config_prints_valid_merged_toml_and_honors_precedence() {
    let dir = TempDir::new("cli-config");
    setup_flavor_app(
        &dir,
        r#"[app]
name = "Demo Dev"
bundle_id = "com.example.demo.dev"
default_store_flavor = "prod"

[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]

[env]
API_URL = "http://localhost:8080"
SHARED_KEY = "base"

[flavor.prod]
app.name = "Demo"
app.bundle_id = "com.example.demo"
push.apns_environment = "production"
network.allow_http_dev = []

[flavor.prod.env]
API_URL = "https://api.example.com"
API_SECRET = "should-warn-not-block"

[flavor.staging]
app.name = "Demo Staging"
app.bundle_id = "com.example.demo.staging"
"#,
    );

    // 1. Base config (no flavor).
    let out = Command::new(prism_bin())
        .arg("config")
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .env_remove("API_URL")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("bundle_id = \"com.example.demo.dev\""),
        "{stdout}"
    );
    assert!(
        stdout.contains("apns_environment = \"development\""),
        "{stdout}"
    );
    assert!(!stdout.contains("[flavor"), "{stdout}");
    assert!(!stdout.contains("default_store_flavor"), "{stdout}");
    // Output must parse as valid TOML.
    let parsed: toml::Table = toml::from_str(&stdout).unwrap();
    assert_eq!(
        parsed["env"]["API_URL"].as_str(),
        Some("http://localhost:8080")
    );

    // 2. --flavor prod merges overrides and emits non-blocking secret warning to stderr.
    let out = Command::new(prism_bin())
        .args(["config", "--flavor", "prod"])
        .current_dir(&*dir)
        .env("PRISM_FLAVOR", "staging")
        .env("API_URL", "http://ambient-shell.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed: toml::Table = toml::from_str(&stdout).unwrap();
    assert_eq!(
        parsed["app"]["bundle_id"].as_str(),
        Some("com.example.demo")
    );
    assert_eq!(
        parsed["push"]["apns_environment"].as_str(),
        Some("production")
    );
    assert_eq!(
        parsed["network"]["allow_http_dev"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        parsed["env"]["API_URL"].as_str(),
        Some("https://api.example.com")
    );
    assert_eq!(parsed["env"]["SHARED_KEY"].as_str(), Some("base"));
    assert!(
        stderr.contains("API_URL") && stderr.contains("overrides"),
        "{stderr}"
    );
    assert!(
        stderr.contains("API_SECRET") && stderr.contains("looks like a secret"),
        "{stderr}"
    );
    assert!(!stderr.contains("should-warn-not-block"), "{stderr}");

    // 3. PRISM_FLAVOR fallback works when --flavor is omitted.
    let out = Command::new(prism_bin())
        .arg("config")
        .current_dir(&*dir)
        .env("PRISM_FLAVOR", "staging")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("bundle_id = \"com.example.demo.staging\""),
        "{stdout}"
    );
}

#[test]
fn compile_time_env_and_prism_flavor_reach_cargo_and_recompile_on_switch() {
    let dir = TempDir::new("cli-compile-env");
    setup_flavor_app(
        &dir,
        r#"[app]
name = "Demo"
bundle_id = "com.example.demo.dev"

[env]
API_URL = "http://localhost:8080"
SHARED_KEY = "from-base"

[flavor.prod]
app.bundle_id = "com.example.demo"

[flavor.prod.env]
API_URL = "https://api.example.com"
"#,
    );

    // 1. No flavor selected: option_env!("PRISM_FLAVOR") must be None.
    let out = Command::new(prism_bin())
        .args(["run", host_target()])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .env_remove("API_URL")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("FLAVOR=None"), "{stdout}");
    assert!(
        stdout.contains("API_URL=Some(\"http://localhost:8080\")"),
        "{stdout}"
    );
    assert!(stdout.contains("SHARED=Some(\"from-base\")"), "{stdout}");
    assert!(
        stderr.contains("bundle_id=com.example.demo.dev"),
        "{stderr}"
    );

    // 2. With --flavor prod and an ambient shell API_URL: manifest wins and PRISM_FLAVOR=Some("prod").
    let out = Command::new(prism_bin())
        .args(["run", host_target(), "--flavor", "prod"])
        .current_dir(&*dir)
        .env("API_URL", "http://shell-should-lose.local")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("FLAVOR=Some(\"prod\")"), "{stdout}");
    assert!(
        stdout.contains("API_URL=Some(\"https://api.example.com\")"),
        "{stdout}"
    );
    assert!(stdout.contains("SHARED=Some(\"from-base\")"), "{stdout}");
    assert!(
        stderr.contains("flavor=prod") && stderr.contains("bundle_id=com.example.demo"),
        "{stderr}"
    );
    assert!(
        stderr.contains("API_URL") && stderr.contains("overrides"),
        "{stderr}"
    );

    // 3. Switching back to no flavor must NOT reuse stale prod binary: PRISM_FLAVOR returns to None.
    let out = Command::new(prism_bin())
        .args(["run", host_target()])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .env_remove("API_URL")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("FLAVOR=None"), "{stdout}");
    assert!(
        stdout.contains("API_URL=Some(\"http://localhost:8080\")"),
        "{stdout}"
    );
}

#[test]
fn store_and_publish_enforce_flavor_and_semantic_safety_checks() {
    let dir = TempDir::new("cli-store-checks");
    setup_flavor_app(
        &dir,
        r#"[app]
name = "Demo"
bundle_id = "com.example.demo"

[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]

[flavor.dev]
app.name = "Demo Dev"

[flavor.leaky]
push.apns_environment = "production"

[flavor.prod]
push.apns_environment = "production"
network.allow_http_dev = []
"#,
    );

    // build ios --store without --flavor or default_store_flavor -> hard error.
    let out = Command::new(prism_bin())
        .args(["build", "ios", "--store"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("dev, leaky, prod") && stderr.contains("default_store_flavor"),
        "{stderr}"
    );

    // publish ios --dry-run without flavor -> hard error.
    let out = Command::new(prism_bin())
        .args(["publish", "ios", "--dry-run"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("dev, leaky, prod"), "{stderr}");

    // build ios --store --flavor dev -> hard error on apns_environment = "development".
    let out = Command::new(prism_bin())
        .args(["build", "ios", "--store", "--flavor", "dev"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("apns_environment"), "{stderr}");

    // build ios --store --flavor leaky -> hard error on non-empty allow_http_dev.
    let out = Command::new(prism_bin())
        .args(["build", "ios", "--store", "--flavor", "leaky"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("allow_http_dev"), "{stderr}");

    // publish android --flavor leaky --dry-run -> hard error on non-empty allow_http_dev.
    let out = Command::new(prism_bin())
        .args(["publish", "android", "--flavor", "leaky", "--dry-run"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("allow_http_dev"), "{stderr}");

    // run android --aab without flavor -> hard error (store flavor gate applies to --aab on run).
    let out = Command::new(prism_bin())
        .args(["run", "android", "--aab"])
        .current_dir(&*dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("dev, leaky, prod") && stderr.contains("default_store_flavor"),
        "{stderr}"
    );
}

#[test]
fn zero_flavor_runs_stay_quiet_and_config_warns_on_inherited_platform_bundle_id() {
    // 1. Zero-flavor, zero-[env] project prints no startup flavor/env banner on normal run.
    let quiet_dir = TempDir::new("cli-quiet-run");
    setup_flavor_app(
        &quiet_dir,
        r#"[app]
name = "Quiet Demo"
bundle_id = "com.example.quiet"
"#,
    );
    let out = Command::new(prism_bin())
        .args(["run", host_target()])
        .current_dir(&*quiet_dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("FLAVOR=None"), "{stdout}");
    assert!(
        !stderr.contains("prism: bundle_id="),
        "zero-flavor run should not emit startup banner: {stderr}"
    );

    // 2. prism config warns when a flavor overrides [app] bundle_id while inheriting base [android] package.
    let warn_dir = TempDir::new("cli-inherited-id-warn");
    setup_flavor_app(
        &warn_dir,
        r#"[app]
name = "Demo Dev"
bundle_id = "com.example.demo.dev"

[android]
package = "com.example.demo_dev"

[flavor.prod]
app.bundle_id = "com.example.demo"
"#,
    );
    let out = Command::new(prism_bin())
        .args(["config", "--flavor", "prod"])
        .current_dir(&*warn_dir)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("warning:")
            && stderr.contains("[android] package")
            && stderr.contains("com.example.demo_dev"),
        "{stderr}"
    );
}

#[test]
fn platform_scripts_isolate_output_directories_by_flavor() {
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("platform/scripts");
    for (name, expected_out) in [
        ("ios-run.sh", r#"OUT="$TARGET_DIR/$OS$FLAVOR_DIR/$SDK""#),
        ("macos-app.sh", r#"OUT="$TARGET_DIR/macos$FLAVOR_DIR""#),
        (
            "android-run.sh",
            r#"OUT="$TARGET_DIR/android$FLAVOR_DIR/$PROFILE_DIR""#,
        ),
    ] {
        let text = std::fs::read_to_string(scripts.join(name)).unwrap();
        assert!(
            text.contains(r#"[[ -n "${PRISM_FLAVOR:-}" ]] && FLAVOR_DIR="/flavors/$PRISM_FLAVOR""#),
            "{name}: missing FLAVOR_DIR isolation"
        );
        assert!(
            text.contains(expected_out),
            "{name}: missing {expected_out}"
        );
    }
}
