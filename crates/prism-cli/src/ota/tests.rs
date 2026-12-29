use super::{Settings, configure, publish};
use crate::config::{FlavorMode, Project};
use std::fs;
use std::process::Command;

#[test]
fn invalid_ota_options_fail_before_project_discovery() {
    for args in [
        &["init", "--key", "release.der"][..],
        &["check", "--key", "release.der"],
        &["check", "--revision", "1"],
        &["check", "--code-only", "--code-only"],
        &["build", "--key", "release.der"],
        &["build", "--revision", "1"],
    ] {
        let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
        let err = publish::run(&args).unwrap_err();
        assert!(err.contains("prism ota init"), "{args:?} returned {err}");
    }
}

#[test]
fn signed_updates_require_a_pinned_key_and_safe_transport() {
    for url in [
        "http://updates.example.org/latest",
        "https://",
        "file:///tmp/x",
        "http://localhost:80",
    ] {
        let config = Settings {
            enabled: true,
            url: Some(url.into()),
            ..Default::default()
        };
        assert!(config.validate().unwrap_err().contains("url"), "{url}");
    }
    let missing = Settings {
        enabled: true,
        url: Some("https://updates.example.org".into()),
        ..Default::default()
    };
    assert!(missing.validate().unwrap_err().contains("public_key"));
    assert!(toml::from_str::<Settings>("enabld = true").is_err());
    Settings::default().validate().unwrap();
}

#[test]
fn keys_flavors_and_disabled_builds_are_isolated() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let key = dir.join("test.der");
    let public = publish::keygen(&key).unwrap();
    let original = fs::read(&key).unwrap();
    assert!(publish::keygen(&key).is_err());
    assert_eq!(original, fs::read(&key).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&key).unwrap().permissions().mode() & 0o077, 0);
    }
    let app = dir.join("sample");
    crate::new::create(app.to_str().unwrap(), None).unwrap();
    let manifest = format!(
        r#"
        [app]
        bundle_id = "demo.example.app"
        [updates]
        enabled = true
        public_key = "{public}"
        url = "https://updates.example.org/latest"
        native_revision = 3
        [flavor.staging.updates]
        url = "https://staging.example.org/latest"
        [flavor.off.updates]
        enabled = false
    "#
    );
    fs::write(app.join("Prism.toml"), manifest).unwrap();
    let config = |flavor| {
        let mut p = Project::load_with_options(&app, flavor, None, FlavorMode::Normal).unwrap();
        p.target_dir = dir.join("out");
        let mut cmd = Command::new("cargo");
        let mut features = Vec::new();
        configure(&p, &mut cmd, &mut features).unwrap();
        let host = cmd
            .get_envs()
            .find(|(k, _)| k == &"PRISM_OTA_CONFIG")
            .unwrap()
            .1
            .map(|json| json.to_str().unwrap().to_owned());
        (p, features, host)
    };
    let (p, features, host) = config(None);
    assert_eq!(features, ["prism/ota"]);
    let host = host.unwrap();
    let staging = config(Some("staging")).2.unwrap();
    assert!(host.contains("updates.example.org"));
    assert!(staging.contains("staging.example.org") && staging.contains("flavor:staging"));
    let mut args = Vec::new();
    assert_eq!(
        super::docker(&p, &mut args).unwrap().as_deref(),
        Some("prism/ota")
    );
    assert_eq!(args, ["-e", &format!("PRISM_OTA_CONFIG={host}")]);
    assert!(!host.contains("test.der"));
    assert!(!host.contains("staging"));
    let (_, features, host) = config(Some("off"));
    assert!(features.is_empty() && host.is_none());
    let wrong = dir.join("other.der");
    publish::keygen(&wrong).unwrap();
    assert!(
        publish::package(&p, &wrong, 4, false)
            .unwrap_err()
            .contains("does not match")
    );
    assert!(
        publish::package(&p, &key, 3, false)
            .unwrap_err()
            .contains("revision")
    );
}

#[test]
fn init_preserves_existing_files_and_keeps_the_private_key_outside_the_app() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("login");
    let key = temp.path().join("sign.der");
    let url = "https://updates.example.org/latest".to_string();
    crate::new::create(app.to_str().unwrap(), None).unwrap();
    let manifest = app.join("Prism.toml");
    let before = fs::read_to_string(&manifest).unwrap();
    let p = Project::load(&app).unwrap();
    assert!(!app.join("src/logic.rs").exists());
    let source = fs::read(app.join("src/lib.rs")).unwrap();
    assert!(publish::init(&p, &app.join("key.der"), url.clone()).is_err());
    assert!(publish::init(&p, &app.join("src/secret.der"), url.clone()).is_err());
    assert!(!app.join("src/secret.der").exists());
    #[cfg(unix)]
    {
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&app, &alias).unwrap();
        assert!(publish::init(&p, &alias.join("key.der"), url.clone()).is_err());
    }
    assert!(publish::init(&p, &key, "http://example.org".into()).is_err());
    assert!(!key.exists() && !app.join("key.der").exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), before);
    publish::init(&p, &key, url.clone()).unwrap();
    let configured = fs::read_to_string(&manifest).unwrap();
    assert!(configured.starts_with(&before));
    assert_eq!(fs::read(app.join("src/lib.rs")).unwrap(), source);
    assert!(!configured.contains("module ="));
    assert!(!configured.contains("sign.der"));
    let p = Project::load(&app).unwrap();
    assert!(p.resolved_manifest.updates.as_ref().unwrap().enabled);
    let other = temp.path().join("other.der");
    assert!(publish::init(&p, &other, url).is_err());
    assert!(!other.exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), configured);
}
