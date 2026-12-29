//! The private key belongs only to the publisher. Cargo receives neither
//! its path nor its bytes from this command.
use super::{Plan, STANDARD, Settings};
use crate::config::{FlavorMode, Project};
use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const HELP: &str = "\
prism ota init --url <https-url> --key <new-file>
                                         Set up Prism.toml and create an external signing key
prism ota check [--flavor <name>] [--code-only]
                                         Test compilation and first render without a key or setup
prism ota build --revision <n> --key <file> [--flavor <name>] [--code-only]
                                         Build and sign a local package for [updates]
--code-only keeps the installed images and fonts from the assets folder.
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
    let mut flavor = None;
    let mut revision = None;
    let mut code_only = false;
    let compiling = matches!(action.as_str(), "build" | "check");
    let mut options = args[1..].iter();
    while let Some(flag) = options.next() {
        if flag == "--code-only" && compiling && !code_only {
            code_only = true;
            continue;
        }
        let value = options.next().ok_or(HELP)?;
        if value.is_empty() || value.starts_with('-') {
            return Err(HELP.into());
        }
        match flag.as_str() {
            "--key" if action != "check" && key.is_none() => key = Some(Path::new(value)),
            "--url" if action == "init" && url.is_none() => url = Some(value.clone()),
            "--revision" if action == "build" && revision.is_none() => {
                revision = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| "expected a positive revision")?,
                );
            }
            "--flavor" if compiling && flavor.is_none() => flavor = Some(value.as_str()),
            _ => return Err(format!("unknown or repeated option {flag:?}\n{HELP}")),
        }
    }
    match action.as_str() {
        "init" => {
            let key = key.ok_or(HELP)?;
            let url = url.ok_or(HELP)?;
            let project = Project::find_with_flavor(None, FlavorMode::Normal)?;
            init(&project, key, url)?;
        }
        "check" => {
            let project = Project::find_with_flavor(flavor, FlavorMode::Normal)?;
            let wasm = portable_app(&project, &super::feature(&project)?, code_only)?;
            let check = prism_ota::app::check_app(&wasm)
                .map_err(|e| format!("cannot start the portable application: {e}"))?;
            if let Some(plan) = Plan::load(&project)? {
                super::bridge::verify(&project, &plan, &check.methods)?;
            }
            if check.first_render {
                println!(
                    "Portable app built and rendered its first screen ({} bytes). No package signed.",
                    wasm.len()
                );
            } else {
                println!(
                    "Portable app built ({} bytes). First screen requires an installed native method. Test it on the device. No package signed.",
                    wasm.len()
                );
            }
        }
        "build" => {
            let key = key.ok_or(HELP)?;
            let revision = revision.ok_or(HELP)?;
            let project = Project::find_with_flavor(flavor, FlavorMode::Normal)?;
            println!("{}", package(&project, key, revision, code_only)?.display());
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

pub(super) fn init(p: &Project, key: &Path, url: String) -> Result<(), String> {
    let path = p.root.join("Prism.toml");
    let original = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if p.resolved_manifest.updates.is_some() {
        return Err("Prism.toml already configures [updates]. Its key was left untouched".into());
    }
    let mut settings = Settings {
        url: Some(url),
        ..Default::default()
    };
    settings.validate()?;
    super::feature(p)?;
    let parent = key
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Windows canonical paths use a verbatim prefix, while Cargo metadata
    // normally reports a drive path. Resolve both sides, including aliases.
    let workspace = p.workspace_root.canonicalize().map_err(|e| {
        format!(
            "cannot resolve workspace {}: {e}",
            p.workspace_root.display()
        )
    })?;
    if parent
        .canonicalize()
        .map_err(|e| format!("{}: {e}", parent.display()))?
        .starts_with(workspace)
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
        "Configured application updates. Back up the private key outside the workspace. Ship one native build with prism build before publishing updates."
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

pub(super) fn package(
    p: &Project,
    key_path: &Path,
    revision: u64,
    code_only: bool,
) -> Result<PathBuf, String> {
    let plan = Plan::load(p)?.ok_or("enable [updates] in Prism.toml first")?;
    if revision <= plan.config.native_revision {
        return Err("revision must be greater than [updates] native_revision".into());
    }
    let key = Ed25519KeyPair::from_pkcs8(&fs::read(key_path).map_err(|e| e.to_string())?)
        .map_err(|_| "expected an Ed25519 PKCS#8 key from prism ota init")?;
    if key.public_key().as_ref() != plan.config.public_key {
        return Err("signing key does not match [updates] public_key".into());
    }
    let wasm = portable_app(p, &plan.feature, code_only)?;
    let check = prism_ota::app::check_app(&wasm)
        .map_err(|e| format!("cannot start the portable application: {e}"))?;
    super::bridge::verify(p, &plan, &check.methods)?;
    if !check.first_render {
        eprintln!(
            "prism: the first screen needs installed code. Test first render on a device before rollout."
        );
    }
    let packet = plan
        .config
        .sign_app(revision, &check, |m| {
            key.sign(m).as_ref().try_into().unwrap()
        })
        .map_err(|e| format!("cannot package the application: {e}"))?;
    let out = p.platform_out_dir("ota").join(&p.package);
    let path = out.join(format!("{}-{revision}.prism", p.package));
    let mut file = tempfile::NamedTempFile::new_in(&out).map_err(|e| e.to_string())?;
    file.write_all(&packet).map_err(|e| e.to_string())?;
    file.persist(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn portable_app(p: &Project, feature: &str, code_only: bool) -> Result<Vec<u8>, String> {
    let out = p.platform_out_dir("ota").join(&p.package);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut wasm = compile(p, feature, &out.join("cargo"))?;
    if !code_only {
        super::assets::append(&p.root, &mut wasm)?;
    }
    Ok(wasm)
}

// Use Cargo's real target, including path dependencies, modules, generated
// strings and build scripts. Only native method bodies are substituted.
fn compile(p: &Project, feature: &str, target: &Path) -> Result<Vec<u8>, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut cmd = Command::new(cargo);
    p.apply_compile_env(&mut cmd);
    super::bridge::configure(p, &mut cmd, true)?;
    let mut features = p.permission_features();
    features.push(feature.into());
    // Keep independently built flavors apart through signing, including
    // when CI builds both with the same CARGO_TARGET_DIR.
    let status = cmd
        .current_dir(&p.root)
        .env_remove("PRISM_OTA_CONFIG")
        .args(["rustc", "--target-dir"])
        .arg(target)
        .args([
            "--release",
            "--package",
            &p.package,
            "--bin",
            &p.package,
            "--features",
            &features.join(","),
            "--target",
            "wasm32-wasip1",
            "--",
            "-C",
            "link-arg=--export=prism_app_input_v1",
            "-C",
            "link-arg=--export=prism_app_call_v1",
            "-C",
            "strip=symbols",
        ])
        .status()
        .map_err(|e| format!("cargo rustc: {e}"))?;
    if !status.success() {
        return Err("could not compile the app for wasm32-wasip1. Install the target with `rustup target add wasm32-wasip1` if missing and check that dependencies support it. No update was published.".into());
    }
    let path = target
        .join("wasm32-wasip1/release")
        .join(format!("{}.wasm", p.package));
    fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}
