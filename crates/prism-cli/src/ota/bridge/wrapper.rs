//! Cargo gives the workspace wrapper the original rustc command. Change
//! only the selected app's input file and preserve any existing wrapper.
use crate::config::Project;
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const DIR: &str = "PRISM_OTA_SOURCE_DIR";
const APP: &str = "PRISM_OTA_APP_DIR";
const ORIGINAL: &str = "PRISM_OTA_ORIGINAL_WRAPPER";

pub fn configure(p: &Project, command: &mut Command, base: &Path) -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    if let Some(wrapper) = env::var_os("RUSTC_WORKSPACE_WRAPPER")
        && !wrapper.is_empty()
        && Path::new(&wrapper) != exe
    {
        command.env(ORIGINAL, wrapper);
    }
    command
        .env("RUSTC_WORKSPACE_WRAPPER", exe)
        .env(APP, &p.root)
        .env(DIR, base);
    Ok(())
}

pub(crate) fn compiler() -> Option<ExitCode> {
    let dir = PathBuf::from(env::var_os(DIR)?);
    let root = PathBuf::from(env::var_os(APP)?);
    let mut args = env::args_os().skip(1);
    let rustc = args.next()?;
    let mut args: Vec<_> = args.collect();
    let mut command = if let Some(wrapper) = env::var_os(ORIGINAL) {
        let mut cmd = Command::new(wrapper);
        cmd.arg(rustc);
        cmd
    } else {
        Command::new(rustc)
    };
    command.env_remove(DIR).env_remove(APP).env_remove(ORIGINAL);
    // Also called for version queries, workspace dependencies, proc macros
    // and build scripts. None of those should receive an app overlay.
    if let Ok(root) = root.canonicalize()
        && env::var_os("CARGO_MANIFEST_DIR").is_some_and(|p| {
            Path::new(&p)
                .canonicalize()
                .is_ok_and(|manifest| manifest == root)
        })
    {
        for arg in &mut args {
            let path = Path::new(arg);
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let Ok(path) = path.canonicalize() else {
                continue;
            };
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let generated = dir.join(rel);
            if generated.is_file() {
                *arg = generated.into_os_string();
                command.arg("--remap-path-prefix").arg(format!(
                    "{}={}",
                    dir.display(),
                    root.display()
                ));
                break;
            }
        }
    }
    let status = command.args(args).status();
    Some(match status {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(e) => {
            eprintln!("prism: could not invoke rustc: {e}");
            ExitCode::FAILURE
        }
    })
}

// A macOS or Windows CLI cannot itself run inside the Linux cross-builder.
pub(super) fn docker(p: &Project, args: &mut Vec<String>, base: &Path) -> Result<(), String> {
    let wrapper = base.join("rustc.sh");
    super::save(
        &wrapper,
        br#"#!/bin/bash
set -eu
args=("$@")
if [[ "${CARGO_MANIFEST_DIR-}" == "$PRISM_OTA_APP_DIR" ]]; then
    for i in "${!args[@]}"; do
        [[ ${args[i]} == *.rs ]] || continue
        path=$(realpath -- "${args[i]}") || continue
        [[ $path == "$PRISM_OTA_APP_DIR/"* ]] || continue
        src="/prism-ota/${path#"$PRISM_OTA_APP_DIR/"}"
        [[ -f "$src" ]] || continue
        args[i]=$src
        args+=(--remap-path-prefix "/prism-ota=$PRISM_OTA_APP_DIR")
        break
    done
fi
exec "${args[@]}"
"#,
    )
    .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    let root = crate::linux::in_container(&p.workspace_root, &p.root)?;
    args.extend([
        "-v".into(),
        format!("{}:/prism-ota:ro", base.display()),
        "-e".into(),
        format!("{APP}={root}"),
        "-e".into(),
        "RUSTC_WORKSPACE_WRAPPER=/prism-ota/rustc.sh".into(),
    ]);
    Ok(())
}
