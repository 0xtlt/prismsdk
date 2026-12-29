//! Build the native host once. All subsequent launches use a detached copy.
//! The application spans a router, screens, a private async method and a
//! nested module. No source file or annotation is reserved for updates.
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const APP: &str = r#"
#![deny(unused_imports)]
use prism::prelude::*;
mod account;
mod sign_in;
pub fn root(cx: &mut App) -> Entity<Router> {
    let db = prism::db::Db::open(cx, "login.db", &[
        "CREATE TABLE profiles (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
         INSERT INTO profiles (label) VALUES ('installed');",
    ]).unwrap();
    cx.set_global(db);
    Router::new()
        .route("/", |cx, _| cx.new_entity(|cx| sign_in::Form::new(cx)))
        .route("/account", |cx, _| cx.new_entity(|_| account::Account))
        .build(cx)
}
pub fn run() {
    Application::new().assets(concat!(env!("CARGO_MANIFEST_DIR"), "/assets")).run(root);
}
"#;

const FORM: &str = r#"
use prism::prelude::*;
use prism::http::{Fetch, Request};
use std::thread as pool;
mod policy;
mod device;
pub struct Form { taps: u32 }
impl Form {
    pub fn new(cx: &mut App) -> Self {
        let taps = cx.storage().get("taps").and_then(|v| v.parse().ok()).unwrap_or(99);
        Self { taps }
    }
    // Both the original binary and a later OTA callback use this private,
    // unannotated method. A WASI build cannot spawn the thread directly.
    fn advance(&mut self, step: u32, label: &str) -> String {
        let current = self.taps;
        let label = label.to_owned();
        let (next, message) = pool::spawn(move || {
            assert_ne!(std::env::consts::ARCH, "wasm32");
            (current + step, format!("{label} {}", current + step))
        }).join().unwrap();
        self.taps = next;
        message
    }
    async fn submit(cx: prism::AsyncApp, url: &str) {
        let response = cx.fetch(Request::get(url)).await.unwrap();
        if policy::accepted(response.status) {
            // The closure and this private type stay in the application.
            // The installed pool performs the job and the blocking request.
            struct Profile(String);
            let endpoint = url.replace("/login", "/profile");
            let profile = cx.background(move || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                assert_eq!(device::label("profile").as_deref(), Ok("installed:profile"));
                Profile(Request::get(endpoint).send_blocking().unwrap().text())
            }).await;
            assert_eq!(profile.0, "ok");
            let (label,): (String,) = prism::db::Db::of(&cx).run(&cx, |pool| async move {
                prism::db::sqlx::query_as("SELECT label FROM profiles WHERE id = ?")
                    .bind(1_i64).fetch_one(&pool).await.unwrap()
            }).await;
            assert_eq!(label, "installed");
            cx.update(|app| {
                assert_eq!(app.cloud_storage().get("locale").as_deref(), Some("fr"));
                assert!(app.storage().keys().iter().any(|k| k == "taps"));
                app.storage().remove("taps");
                assert_eq!(app.storage().get("taps"), None);
                app.storage().set("signed-in", "yes");
                assert_eq!(app.storage().get("signed-in").as_deref(), Some("yes"));
                app.navigate("/account");
            });
        }
    }
}
impl Render for Form {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        screen("Login").child(div()
            .child(text(format!("Sign in {}", self.taps)))
            .child(picture("badges/prism.png"))
            .child(text("badges/prism.png"))
            .child(button("Count").id("count").on_click(cx.listener(|me, _, _| {
                let label = me.advance(1, "résultat");
                assert_eq!(label, format!("résultat {}", me.taps));
            })))
            .child(button("Continue").id("submit").on_click(cx.listener(|_, _, cx| {
                cx.spawn(async move |_, cx| Form::submit(cx, "ENDPOINT").await);
            }))))
    }
}
"#;

const ACCOUNT: &str = r#"
use prism::prelude::*;
pub struct Account;
impl Render for Account {
    fn render(&mut self, _: &mut Context<Self>) -> impl IntoElement {
        screen("Account").child(text("Old account").id("account"))
    }
}
"#;

// This test adapter replaces the OS's GUI loop on the runner. The WASI
// package is built from the unmodified main() created by prism new.
const TEST_BACKEND: &str = r#"
fn main() {
    use prism::{MemoryStorage, Patch, Runtime, RuntimeOptions, Storage, UiEvent};
    let Ok(mode) = std::env::var("TEST_MODE") else { return };
    let init = prism::ota::app::wrap(std::sync::Arc::new(|cx| {
        let root = ota_login::root(cx);
        cx.set_root(root);
    }));
    let mut local = MemoryStorage::default();
    local.set("taps", "0");
    // Unrelated data larger than the maximum frame must not prevent boot.
    local.set("unrelated", &"x".repeat(5 * 1024 * 1024));
    let mut cloud = MemoryStorage::default();
    cloud.set("locale", "fr");
    let mut rt = Runtime::with_options(&init, RuntimeOptions {
        storage: Some(Box::new(local)),
        cloud_storage: Some(Box::new(cloud)),
        data_dir: Some(std::env::current_dir().unwrap().join("data")),
        viewport: Some((390., 844.)),
        platform: Some(prism::Platform::Ios),
        ..Default::default()
    });
    let text_is = |patches: &[Patch], want: &str| {
        patches.iter().any(|p| matches!(p, Patch::SetText { text, .. } if text == want))
    };
    let settle = std::time::Duration::from_secs(15);
    let initial = rt.render_settled(settle);
    let label = match mode.as_str() {
        "native" => "Sign in 0",
        "trap" => "Broken 0",
        _ => "Bonjour 0",
    };
    assert!(text_is(&initial, label), "expected {label} at launch");
    assert!(text_is(&initial, "badges/prism.png"), "plain text remains plain text");
    let image = initial.iter().any(|p| matches!(p, Patch::SetText { text, .. } if text.starts_with("data:image/png;base64,iVBOR")));
    assert_eq!(image, mode != "native", "an updated picture uses the signed image bytes");
    let count = rt.node_named("count").unwrap();
    let patches = rt.dispatch(UiEvent::Click(count));
    if mode == "trap" {
        assert!(text_is(&patches, "Bonjour 0"), "restore previous without replaying click");
        assert_eq!(rt.app.storage().get("partial"), None);
        assert_ne!(rt.node_named("count"), Some(count));
        assert!(!text_is(&rt.dispatch(UiEvent::Click(count)), "Bonjour 2"));
        return;
    }
    let next = if mode == "native" { "Sign in 1" } else { "Bonjour 2" };
    assert!(text_is(&patches, next), "expected {next} after click");
    if mode == "offline" {
        return;
    }
    let submit = rt.node_named("submit").unwrap();
    let mut patches = rt.dispatch(UiEvent::Click(submit));
    patches.extend(rt.render_settled(settle));
    if mode == "native" {
        assert!(rt.node_named("account").is_none());
    } else {
        assert!(text_is(&patches, "Bienvenue"));
        assert!(rt.node_named("account").is_some());
        assert_eq!(rt.app.storage().get("signed-in").as_deref(), Some("yes"));
        assert_eq!(rt.app.storage().get("taps"), None);
    }
}
"#;

#[test]
#[ignore = "mise run test-ota builds a native app and whole Rust updates"]
fn same_source_signed_update() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("ota_login");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| repo.join("target"))
        .canonicalize()
        .unwrap();
    let cli = |root: &Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(root)
            .args(args)
            .env("CARGO_TARGET_DIR", &target)
            .env_remove("TEST_MODE")
            .env_remove("PRISM_FLAVOR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    cli(
        dir.path(),
        &["new", "ota_login", "--prism", repo.to_str().unwrap()],
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // Avoid a display, GTK and other platform build dependencies on CI.
    let cargo = app.join("Cargo.toml");
    let manifest = fs::read_to_string(&cargo)
        .unwrap()
        .replace("native = [\"prism/native\"]", "native = [\"prism/db\"]")
        + r#"
[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
platform-impl = { path = "../platform-impl" }
"#;
    // This dependency cannot be compiled for the portable target. The
    // native build already has it and an ordinary app function calls it.
    let platform_lib = dir.path().join("platform-impl");
    fs::create_dir_all(platform_lib.join("src")).unwrap();
    fs::write(
        platform_lib.join("Cargo.toml"),
        r#"
[package]
name = "platform-impl"
version = "0.1.0"
edition = "2024"
"#,
    )
    .unwrap();
    fs::write(
        platform_lib.join("src/lib.rs"),
        r#"
#[cfg(target_arch = "wasm32")]
compile_error!("native-only platform crate");
pub fn prefix() -> &'static str { "installed" }
"#,
    )
    .unwrap();
    fs::write(&cargo, &manifest).unwrap();
    fs::copy(repo.join("Cargo.lock"), app.join("Cargo.lock")).unwrap();
    let source = app.join("src");
    let main = fs::read(source.join("main.rs")).unwrap();
    let lib = fs::read(source.join("lib.rs")).unwrap();
    let before = fs::read(app.join("Prism.toml")).unwrap();
    let checked = cli(&app, &["ota", "check"]);
    assert!(checked.contains("rendered its first screen"));
    assert_eq!(fs::read(app.join("Prism.toml")).unwrap(), before);
    assert!(!dir.path().join("test.der").exists());
    cli(
        &app,
        &[
            "ota",
            "init",
            "--key",
            "../test.der",
            "--url",
            &format!("{base}/latest"),
        ],
    );
    let setup = fs::read(app.join("Prism.toml")).unwrap();
    assert_eq!(fs::read(source.join("main.rs")).unwrap(), main);
    assert_eq!(fs::read(source.join("lib.rs")).unwrap(), lib);
    assert_eq!(fs::read_to_string(&cargo).unwrap(), manifest);
    assert!(!source.join("logic.rs").exists());

    let platform = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(windows) {
        "windows"
    } else {
        "macos"
    };
    let example = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&app)
        .args(["run", platform])
        .env("CARGO_TARGET_DIR", &target)
        .env("PRISM_DESCRIBE", "all")
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    assert!(
        example.status.success(),
        "{}",
        String::from_utf8_lossy(&example.stderr)
    );
    assert!(String::from_utf8_lossy(&example.stdout).contains("assets"));

    let form = FORM.replace("ENDPOINT", &format!("{base}/login"));
    fs::create_dir(source.join("sign_in")).unwrap();
    fs::write(source.join("lib.rs"), APP).unwrap();
    fs::write(source.join("sign_in/mod.rs"), &form).unwrap();
    fs::write(source.join("sign_in/delimiter.txt"), ":").unwrap();
    // Keep a portable sibling of a native import in the same use group.
    // Even an unused import of the host vector type fails to resolve on WASI.
    let vector = match std::env::consts::ARCH {
        "x86_64" => "use std::arch::x86_64::__m128i as Bits;",
        "aarch64" => "use std::arch::aarch64::uint8x16_t as Bits;",
        _ => "type Bits = [u8; 16];",
    };
    let device = r#"
use {platform_impl as sdk, std::mem::size_of};
struct Query(String);
struct Answer { label: String, ready: bool }
trait Login { fn submit(&mut self, step: u32) -> u32; }
struct Attempt(u32);
impl Attempt { fn submit(&mut self, _: u32) -> u32 { 0 } }
impl Login for Attempt {
    fn submit(&mut self, step: u32) -> u32 {
        self.0 += std::thread::spawn(move || step).join().unwrap();
        self.0
    }
}
pub(super) fn label(value: &str) -> Result<String, String> {
    assert_eq!(size_of::<u8>(), 1);
    assert_eq!(native_width(), 16);
    let mut attempt = Attempt(40);
    assert_eq!(attempt.submit(2), 0);
    assert_eq!(Login::submit(&mut attempt, 2), 42);
    assert_eq!(attempt.0, 42);
    let answer = native_label(&Query(value.to_owned()))?;
    assert!(answer.ready);
    Ok(answer.label)
}
fn native_width() -> u32 {
    size_of::<Bits>() as u32
}
fn native_label(query: &Query) -> Result<Answer, String> {
    let separator = include_str!("delimiter.txt");
    Ok(Answer { label: format!("{}{separator}{}", sdk::prefix(), query.0), ready: true })
}
"#;
    fs::write(
        source.join("sign_in/device.rs"),
        format!("{vector}\n{device}"),
    )
    .unwrap();
    fs::write(
        source.join("sign_in/policy.rs"),
        "pub(super) fn accepted(status: u16) -> bool { status == 204 }",
    )
    .unwrap();
    fs::write(source.join("account.rs"), ACCOUNT).unwrap();
    fs::write(source.join("main.rs"), TEST_BACKEND).unwrap();
    cli(&app, &["run", platform]);
    let installed = dir
        .path()
        .join(format!("installed{}", std::env::consts::EXE_SUFFIX));
    fs::copy(
        target
            .join("debug")
            .join(format!("ota_login{}", std::env::consts::EXE_SUFFIX)),
        &installed,
    )
    .unwrap();
    fs::write(source.join("main.rs"), &main).unwrap();
    let badges = app.join("assets/badges");
    fs::create_dir_all(&badges).unwrap();
    fs::copy(
        repo.join("examples/counter/assets/prism.png"),
        badges.join("prism.png"),
    )
    .unwrap();
    // Ordinary edits, including a new private generic helper.
    let fix = form
        .replace("Sign in", "Bonjour")
        .replace("advance(1,", "advance(2,");
    fs::write(source.join("sign_in/mod.rs"), &fix).unwrap();
    fs::write(
        source.join("sign_in/policy.rs"),
        r#"
        fn same<T: PartialEq>(actual: &T, expected: &T) -> bool { actual == expected }
        pub(super) fn accepted(status: u16) -> bool { same(&status, &200) }
    "#,
    )
    .unwrap();
    fs::write(
        source.join("account.rs"),
        ACCOUNT.replace("Old account", "Bienvenue"),
    )
    .unwrap();
    let build = |revision: &str| {
        let path = cli(
            &app,
            &[
                "ota",
                "build",
                "--revision",
                revision,
                "--key",
                "../test.der",
            ],
        );
        assert_eq!(fs::read(app.join("Prism.toml")).unwrap(), setup);
        fs::read(path.trim()).unwrap()
    };
    let run = |mode: &str| {
        let status = Command::new(&installed)
            .env("TEST_MODE", mode)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "installed app, mode {mode}");
    };
    let check = |packet: &[u8], mode: &str| {
        std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                let paths: &[&str] = if mode == "trap" {
                    &["latest"]
                } else if mode == "native" {
                    &["latest", "login"]
                } else {
                    &["latest", "login", "profile"]
                };
                for path in paths {
                    let deadline = std::time::Instant::now() + Duration::from_secs(25);
                    let (mut client, _) = loop {
                        match listener.accept() {
                            Ok(pair) => break pair,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                assert!(
                                    std::time::Instant::now() < deadline,
                                    "timed out waiting for {path}"
                                );
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Err(e) => panic!("accept: {e}"),
                        }
                    };
                    client.set_nonblocking(false).unwrap();
                    client
                        .set_read_timeout(Some(Duration::from_secs(15)))
                        .unwrap();
                    let mut lines = BufReader::new(&client).lines();
                    assert_eq!(
                        lines.next().unwrap().unwrap(),
                        format!("GET /{path} HTTP/1.1")
                    );
                    let mut conditional = None;
                    for line in lines {
                        let header = line.unwrap();
                        if header.is_empty() {
                            break;
                        }
                        if let Some((name, value)) = header.split_once(':')
                            && name.eq_ignore_ascii_case("if-none-match")
                        {
                            conditional = Some(value.trim().to_owned());
                        }
                    }
                    use base64::{Engine as _, engine::general_purpose::STANDARD};
                    let tag = format!("\"{}\"", STANDARD.encode(&packet[..128]));
                    if *path == "latest" {
                        // The damaged first download must not cache its tag.
                        assert_eq!(conditional.is_some(), mode != "native");
                        if conditional.as_ref() == Some(&tag) {
                            write!(client, "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n").unwrap();
                            continue;
                        }
                    } else {
                        assert!(conditional.is_none());
                    }
                    let data = if *path == "latest" { packet } else { b"ok" };
                    write!(
                        client,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: {tag}\r\nConnection: close\r\n\r\n",
                        data.len()
                    )
                    .unwrap();
                    client.write_all(data).unwrap();
                }
            });
            run(mode);
            server.join().unwrap();
        });
    };
    let packet = build("1");
    assert!(packet.windows(b"label/".len()).any(|s| s == b"label/"));
    assert!(
        packet
            .windows(b"prism_native_v1".len())
            .any(|s| s == b"prism_native_v1")
    );
    assert!(
        packet
            .windows(b"Form::advance/".len())
            .any(|s| s == b"Form::advance/")
    );
    assert_eq!(
        fs::read_to_string(source.join("sign_in/mod.rs")).unwrap(),
        fix
    );
    // A changed native body must fail at publication, without overwriting
    // the last valid package or routing to a same-named older function.
    fs::write(
        source.join("sign_in/mod.rs"),
        fix.replace("current + step", "current + step + 3"),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&app)
        .args(["ota", "build", "--revision", "1", "--key", "../test.der"])
        .env("CARGO_TARGET_DIR", &target)
        .env_remove("PRISM_FLAVOR")
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && error.contains("Form::advance was added or changed"),
        "{error}"
    );
    fs::write(source.join("sign_in/mod.rs"), &fix).unwrap();
    let mut damaged = packet.clone();
    damaged[99] ^= 1;
    check(&damaged, "native");
    check(&packet, "native"); // Staged on the installed native binary.
    check(&packet, "fixed"); // Activated on cold start. A replay is ignored.
    let broken = fix.replace("Bonjour", "Broken").replace(
        "|me, _, _| {",
        "|me, _, cx| { cx.storage().set(\"partial\", \"bad\"); panic!(\"bad edit\");",
    );
    fs::write(source.join("sign_in/mod.rs"), broken).unwrap();
    let trial = build("2");
    check(&trial, "fixed");
    check(&trial, "trap");
    check(&trial, "fixed"); // No reactivation of the retired revision.
    // A package requesting a different schema is rejected before the app
    // can render or change the database installed by the native binary.
    fs::write(source.join("lib.rs"), APP.replace("installed", "different")).unwrap();
    let incompatible = build("3");
    check(&incompatible, "fixed");
    check(&incompatible, "fixed");
    drop(listener);
    run("offline");
}
