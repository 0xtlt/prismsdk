use super::{Settings, configure, generate::generate, publish};
use crate::config::{FlavorMode, Project};
use std::fs;
use std::process::Command;

#[test]
fn only_the_contract_affects_compatibility() {
    let source = r#"
        pub enum View { Retry, Wait }
        pub struct Input { pub seconds: u32 }
        const MIN: u32 = 1;
        fn ready(t: u32) -> bool { t > MIN }
        pub fn view(i: Input) -> View {
            if ready(i.seconds) { View::Retry } else { View::Wait }
        }
        pub fn delay() -> (u32, bool) { (MIN, false) }
        #[cfg(test)] mod tests { #[test] fn native() {} }
    "#;
    let module = generate(source).unwrap();
    assert_eq!(module.functions, ["view", "delay"]);
    assert!(!module.guest.contains("__PRISM_LOGIC"));
    assert!(!module.guest.contains("fn native"));
    assert_eq!(module.native.matches("__PRISM_LOGIC").count(), 2);
    for fix in [
        source.replace("t > MIN", "t >= MIN"),
        source.replace("= 1;", "= 5;"),
    ] {
        assert_eq!(module.contract, generate(&fix).unwrap().contract);
    }
    for change in [
        source.replace("seconds: u32", "seconds: u64"),
        source.replace("Retry, Wait", "Retry, Wait, Error"),
        source.replace("fn delay", "fn pause"),
        source.replace("u32, bool", "u32, u32"),
        source.replace("i: Input", "i: String"),
    ] {
        assert_ne!(module.contract, generate(&change).unwrap().contract);
    }
}

#[test]
fn unsupported_interfaces_are_never_silently_skipped() {
    for s in [
        "pub async fn check() -> bool { true }",
        "pub fn check(cx: &mut App) -> bool { true }",
        "pub fn check(email: &'static str) -> bool { true }",
        "pub fn check(input: &str) -> &str { input }",
        "pub fn check(n: usize) -> bool { true }",
        "pub fn check(n: String) {}",
        "pub fn check<T>(n: T) -> bool { true }",
        "pub fn check(n: SomeHandle) -> bool { true }",
        "#[cfg(unix)] pub fn check() -> bool { true }",
        "pub fn check(#[cfg(unix)] n: u32) -> u32 { n }",
        "pub struct Msg { #[cfg(unix)] n: u32 }",
        "pub struct Msg { n: Vec<&'static str> }",
        "pub fn start_updates() -> bool { true }",
        "pub mod child;",
    ] {
        assert!(
            generate(&format!("pub fn other() -> bool {{ true }}\n{s}")).is_err(),
            "{s}"
        );
    }
    assert!(generate("fn private() {}").is_err());
}

#[test]
fn read_only_inputs_use_the_same_contract_as_owned_values() {
    let borrowed =
        generate("pub fn label(text: &str, data: &[u8]) -> String { text.into() }").unwrap();
    let owned = generate("pub fn label(text: String, data: Vec<u8>) -> String { text }").unwrap();
    assert_eq!(borrowed.contract, owned.contract);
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
    crate::new::create(app.to_str().unwrap(), crate::new::default_prism()).unwrap();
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
            .find(|(k, _)| k == &"PRISM_OTA_HOST")
            .unwrap()
            .1
            .map(|path| fs::read_to_string(path).unwrap());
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
    assert!(args.iter().any(|arg| arg.ends_with(":/prism-ota.rs:ro")));
    assert!(args.iter().any(|arg| arg == "PRISM_OTA_PACKAGE=sample"));
    assert!(!host.contains("test.der"));
    assert!(!host.contains("staging"));
    let (_, features, host) = config(Some("off"));
    assert!(features.is_empty() && host.is_none());
    let wrong = dir.join("other.der");
    publish::keygen(&wrong).unwrap();
    assert!(
        publish::package(&p, &wrong, 4)
            .unwrap_err()
            .contains("does not match")
    );
    assert!(
        publish::package(&p, &key, 3)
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
    crate::new::create(app.to_str().unwrap(), crate::new::default_prism()).unwrap();
    let manifest = app.join("Prism.toml");
    let before = fs::read_to_string(&manifest).unwrap();
    let p = Project::load(&app).unwrap();
    assert!(publish::init(&p, &key, url.clone(), Some("../x".into())).is_err());
    assert!(publish::init(&p, &app.join("key.der"), url.clone(), None).is_err());
    assert!(publish::init(&p, &key, "http://example.org".into(), None).is_err());
    assert!(!key.exists() && !app.join("key.der").exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), before);
    publish::init(&p, &key, url.clone(), None).unwrap();
    let configured = fs::read_to_string(&manifest).unwrap();
    assert!(configured.starts_with(&before));
    assert!(!configured.contains("sign.der"));
    let p = Project::load(&app).unwrap();
    assert!(p.resolved_manifest.updates.as_ref().unwrap().enabled);
    let other = temp.path().join("other.der");
    assert!(publish::init(&p, &other, url, None).is_err());
    assert!(!other.exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), configured);
}
