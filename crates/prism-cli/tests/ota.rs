//! Exercise the real CLI and the *already built* app. The second version of
//! src/logic.rs must never be linked into the native executable.
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const LOGIC: &str = r#"
#[derive(Debug, PartialEq)]
pub enum Notice { Cancelled, Retry }
pub struct Outcome { pub cancelled: bool }
pub fn notice(outcome: &Outcome) -> Notice {
    if outcome.cancelled { Notice::Retry } else { Notice::Retry }
}
pub fn retry_delay(attempt: u32, limit: u32) -> u32 {
    attempt.min(limit)
}
pub fn hint(status: &str, steps: &[u32]) -> String {
    format!("{}:{}", status, steps.len())
}
"#;

const HOST: &str = r#"
prism::logic!(logic);

pub fn run() {
    use logic::{notice, Notice, Outcome, retry_delay};
    assert_eq!(notice(&Outcome { cancelled: true }), Notice::Retry);
    assert_eq!(logic::hint("annulé", &[3, 5]), "annulé:2");
    assert_eq!(retry_delay(2, 5), 2);
    let Ok(mode) = std::env::var("PRISM_TEST_CHECK") else { return };
    prism::set_background_threads(1);
    let init: prism::AppInit = std::sync::Arc::new(|cx| {
        logic::start_updates(cx);
    });
    let mut rt = prism::Runtime::with_options(&init, prism::RuntimeOptions {
        data_dir: Some(std::env::current_dir().unwrap().join("data")),
        ..Default::default()
    });
    rt.render_settled(std::time::Duration::from_secs(10));
    if mode == "untouched" {
        assert_eq!(notice(&Outcome { cancelled: true }), Notice::Retry);
        return;
    }
    if mode == "trap" {
        // A failed pure calculation uses the native answer for this
        // invocation. Further calls use the previously confirmed module.
        assert_eq!(retry_delay(2, 5), 2);
    }
    assert_eq!(notice(&Outcome { cancelled: true }), Notice::Cancelled);
    assert_eq!(notice(&Outcome { cancelled: false }), Notice::Retry);
    assert_eq!(logic::hint("annulé", &[3, 5]), "annulé:3");
    std::thread::scope(|s| {
        for i in 1..=4 {
            s.spawn(move || assert_eq!(retry_delay(i, 5), (i * 2).min(5)));
        }
    });
    // Drain queued writes in the single-worker FIFO before process exit.
    rt.app.spawn(async |cx| cx.background(|| ()).await);
    rt.render_settled(std::time::Duration::from_secs(10));
}
"#;

#[test]
#[ignore = "mise run test-ota builds a native app and a Rust correction"]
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
            .env_remove("PRISM_TEST_CHECK")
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
    cli(
        &app,
        &[
            "ota",
            "init",
            "--key",
            "../test.der",
            "--url",
            &format!("http://{}/latest", listener.local_addr().unwrap()),
        ],
    );
    // Exercise the generated module in the same Runtime as the backends
    // without depending on GTK, a display, or a particular operating system.
    let cargo = app.join("Cargo.toml");
    let manifest = fs::read_to_string(&cargo)
        .unwrap()
        .replace("native = [\"prism/native\"]", "native = []");
    fs::write(cargo, manifest).unwrap();
    fs::copy(repo.join("Cargo.lock"), app.join("Cargo.lock")).unwrap();
    let platform = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(windows) {
        "windows"
    } else {
        "macos"
    };
    // The Rust sources from prism new must work with just ota init. A
    // metadata query lets this run even on machines without a GUI.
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
    fs::write(app.join("src/logic.rs"), LOGIC).unwrap();
    fs::write(app.join("src/lib.rs"), HOST).unwrap();
    cli(&app, &["run", platform]);
    let binary = target
        .join("debug")
        .join(format!("ota_login{}", std::env::consts::EXE_SUFFIX));
    let installed = dir
        .path()
        .join(format!("installed{}", std::env::consts::EXE_SUFFIX));
    fs::copy(&binary, &installed).unwrap();

    let fix = LOGIC
        .replace("cancelled { Notice::Retry", "cancelled { Notice::Cancelled")
        .replace("steps.len()", "steps.len() + 1")
        .replace("attempt.min", "attempt.saturating_mul(2).min");
    let build = |revision: &str, body: &str| {
        fs::write(app.join("src/logic.rs"), body).unwrap();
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
        fs::read(path.trim()).unwrap()
    };
    let run = |mode: &str| {
        let status = Command::new(&installed)
            .env("PRISM_TEST_CHECK", mode)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "installed app, mode {mode}");
    };
    let check = |packet: Vec<u8>, mode: &str| {
        let socket = listener.try_clone().unwrap();
        let server = std::thread::spawn(move || {
            let (mut client, _) = socket.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut lines = BufReader::new(&client).lines();
            assert_eq!(lines.next().unwrap().unwrap(), "GET /latest HTTP/1.1");
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                packet.len()
            )
            .unwrap();
            client.write_all(&packet).unwrap();
        });
        run(mode);
        server.join().unwrap();
    };

    let packet = build("1", &fix);
    let mut damaged = packet.clone();
    damaged[99] ^= 1;
    check(damaged, "untouched");
    check(
        build(
            "2",
            &fix.replace("Cancelled, Retry", "Cancelled, Retry, Busy"),
        ),
        "untouched",
    );
    check(packet, "fixed");
    let broken = build(
        "3",
        &fix.replace("attempt.saturating_mul(2).min(limit)", "panic!()"),
    );
    check(broken.clone(), "trap");
    check(broken, "quarantined");
    drop(listener);
    run("offline");
}
