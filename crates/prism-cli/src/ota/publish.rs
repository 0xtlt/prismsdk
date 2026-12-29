//! The private key belongs only to the publisher. Cargo receives neither
//! its path nor its bytes from this command.
use super::{Plan, STANDARD, Settings, generate, hash};
use crate::config::{FlavorMode, Project};
use base64::Engine as _;
use prism_ota::Target;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const HELP: &str = "\
prism ota init --url <https-url> --key <new-file> [--module <name>]
                                         Set up Prism.toml and create an external signing key
prism ota build --revision <n> --key <file> [--flavor <name>]
                                         Build and sign a local package for [updates]
Serve the resulting file at [updates] url. No upload is performed.";

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(action) = args.first() else {
        return Err(HELP.into());
    };
    if matches!(action.as_str(), "-h" | "--help") {
        println!("{HELP}");
        return Ok(());
    }
    let mut key = None;
    let mut url = None;
    let mut module = None;
    let mut flavor = None;
    let mut revision = None;
    for pair in args[1..].chunks(2) {
        let [flag, value] = pair else {
            return Err(HELP.into());
        };
        if value.is_empty() || value.starts_with('-') {
            return Err(HELP.into());
        }
        match flag.as_str() {
            "--key" if key.is_none() => key = Some(Path::new(value)),
            "--url" if action == "init" && url.is_none() => url = Some(value.clone()),
            "--module" if action == "init" && module.is_none() => module = Some(value.clone()),
            "--revision" if action == "build" && revision.is_none() => {
                revision = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| "expected a positive revision")?,
                );
            }
            "--flavor" if action == "build" && flavor.is_none() => flavor = Some(value.as_str()),
            _ => return Err(format!("unknown or repeated option {flag:?}\n{HELP}")),
        }
    }
    let key = key.ok_or(HELP)?;
    match action.as_str() {
        "init" => {
            let project = Project::find_with_flavor(None, FlavorMode::Normal)?;
            init(&project, key, url.ok_or(HELP)?, module)?;
        }
        "build" => {
            let revision = revision.ok_or(HELP)?;
            let project = Project::find_with_flavor(flavor, FlavorMode::Normal)?;
            println!("{}", package(&project, key, revision)?.display());
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

pub(super) fn init(
    p: &Project,
    key: &Path,
    url: String,
    module: Option<String>,
) -> Result<(), String> {
    let path = p.root.join("Prism.toml");
    let original = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if p.resolved_manifest.updates.is_some() {
        return Err("Prism.toml already configures [updates]. Its key was left untouched".into());
    }
    let mut settings = Settings {
        module,
        url: Some(url),
        ..Default::default()
    };
    settings.validate()?;
    let name = settings.module().to_owned();
    let file = p.root.join("src").join(format!("{name}.rs"));
    let source = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    generate::generate(&source)?;
    let parent = key
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if parent
        .canonicalize()
        .map_err(|e| format!("{}: {e}", parent.display()))?
        .starts_with(&p.workspace_root)
    {
        return Err("choose a new key file outside the Cargo workspace".into());
    }
    settings.public_key = Some(keygen(key)?);
    settings.enabled = true;
    let section = toml::to_string(&settings).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(&p.root).map_err(|e| e.to_string())?;
    tmp.as_file()
        .set_permissions(
            fs::metadata(&path)
                .map_err(|e| e.to_string())?
                .permissions(),
        )
        .map_err(|e| e.to_string())?;
    write!(tmp, "{original}\n[updates]\n{section}").map_err(|e| e.to_string())?;
    tmp.persist(&path)
        .map_err(|e| format!("could not save Prism.toml: {e}. The key file was created"))?;
    println!(
        "Configured src/{name}.rs. Keep the signing key private and back it up.\nExisting apps need prism::logic!({name}) and {name}::start_updates(cx) at launch. New projects include both for logic."
    );
    Ok(())
}

pub(super) fn keygen(path: &Path) -> Result<String, String> {
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|e| e.to_string())?;
    let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).map_err(|e| e.to_string())?;
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes.as_ref())
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(STANDARD.encode(key.public_key().as_ref()))
}

pub(super) fn package(p: &Project, key_path: &Path, revision: u64) -> Result<PathBuf, String> {
    let plan = Plan::load(p)?.ok_or("enable [updates] in Prism.toml first")?;
    let native_revision = plan.settings.native_revision.unwrap_or_default();
    if revision <= native_revision {
        return Err("revision must be greater than [updates] native_revision".into());
    }
    let key = Ed25519KeyPair::from_pkcs8(&fs::read(key_path).map_err(|e| e.to_string())?)
        .map_err(|_| "expected an Ed25519 PKCS#8 key from prism ota init")?;
    if key.public_key().as_ref() != plan.key {
        return Err("signing key does not match [updates] public_key".into());
    }
    let out = p.platform_out_dir("ota").join(&p.package);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let wasm = compile(&out, &plan.module.guest)?;
    // The configuration lives for this one-shot CLI invocation, just like
    // the string literals compiled into the corresponding native app.
    let target = Target {
        application: plan.app.to_owned().leak(),
        channel: plan.channel.leak(),
        screen: plan.settings.module().to_owned().leak(),
        runtime: plan.runtime.leak(),
        schema: 1,
        native_revision,
        public_key: plan.key,
    };
    let packet = target
        .package(revision, &wasm, |m| {
            key.sign(m).as_ref().try_into().unwrap()
        })
        .map_err(|e| e.to_string())?;
    target.prepare(packet.clone()).map_err(|e| e.to_string())?;
    let path = out.join(format!("{}-{revision}.prism", target.screen));
    let mut file = tempfile::NamedTempFile::new_in(&out).map_err(|e| e.to_string())?;
    file.write_all(&packet).map_err(|e| e.to_string())?;
    file.persist(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn compile(out: &Path, source: &str) -> Result<Vec<u8>, String> {
    let temp = tempfile::tempdir_in(out).map_err(|e| e.to_string())?;
    let name = format!("prism_update_{}", hash(source.as_bytes()));
    let dep = match crate::new::default_prism() {
        Some(repo) => {
            let path = crate::new::toml_path(&repo.join("crates/prism-ota"));
            format!("path = {}", toml::Value::String(path))
        }
        None => format!("version = \"={}\"", env!("CARGO_PKG_VERSION")),
    };
    let manifest = format!(
        r#"[package]
name = "{name}"
version = "0.0.0"
edition = "2024"
publish = false
[workspace]
[lib]
path = "lib.rs"
crate-type = ["cdylib"]
[dependencies]
prism-ota = {{ package = "prismsdk-ota", {dep} }}
[profile.release]
strip = "symbols"
"#
    );
    fs::write(temp.path().join("Cargo.toml"), manifest).map_err(|e| e.to_string())?;
    fs::write(temp.path().join("lib.rs"), source).map_err(|e| e.to_string())?;
    let target = out.join("build");
    let status = Command::new("cargo")
        .current_dir(temp.path())
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err("could not compile logic. Install wasm32-unknown-unknown for this Rust toolchain and keep the module self-contained".into());
    }
    fs::read(
        target
            .join("wasm32-unknown-unknown/release")
            .join(format!("{name}.wasm")),
    )
    .map_err(|e| e.to_string())
}
