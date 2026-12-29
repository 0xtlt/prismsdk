//! One ordinary Rust module, compiled into the app and into its corrections.
mod generate;
mod publish;
#[cfg(test)]
mod tests;

use crate::config::Project;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use generate::Module;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

pub use publish::run;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    public_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_revision: Option<u64>,
}

impl Settings {
    fn module(&self) -> &str {
        self.module.as_deref().unwrap_or("logic")
    }

    fn key(&self) -> Result<[u8; 32], String> {
        self.public_key
            .as_deref()
            .and_then(|s| STANDARD.decode(s).ok())
            .and_then(|v| v.try_into().ok())
            .ok_or_else(|| {
                "[updates] public_key must be a base64 Ed25519 public key (prism ota init)".into()
            })
    }

    pub fn validate(&self) -> Result<(), String> {
        if syn::parse_str::<syn::Ident>(self.module()).is_err()
            || !self
                .module()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(
                "[updates] module must be a Rust identifier, e.g. login for src/login.rs".into(),
            );
        }
        if self.enabled || self.url.is_some() {
            let url = self.url.as_deref().unwrap_or_default();
            if !prism_ota::allowed_endpoint(url)
                || url.contains(['#', '@'])
                || !url
                    .parse::<ureq::http::Uri>()
                    .is_ok_and(|uri| uri.host().is_some_and(|h| !h.is_empty()))
            {
                return Err(
                    "[updates] url must use HTTPS or a loopback socket address for local tests"
                        .into(),
                );
            }
        }
        if self.enabled || self.public_key.is_some() {
            self.key()?;
        }
        Ok(())
    }
}

fn hash(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::new(), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}

struct Plan<'a> {
    settings: &'a Settings,
    app: &'a str,
    channel: String,
    runtime: String,
    module: Module,
    key: [u8; 32],
}

impl<'a> Plan<'a> {
    fn load(p: &'a Project) -> Result<Option<Self>, String> {
        let Some(settings) = p.resolved_manifest.updates.as_ref().filter(|s| s.enabled) else {
            return Ok(None);
        };
        let path = p.root.join("src").join(format!("{}.rs", settings.module()));
        let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let module = generate::generate(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let channel = p
            .flavor
            .as_ref()
            .map_or_else(|| "base".into(), |f| format!("flavor:{f}"));
        let runtime = format!("{}:{}", p.version, module.contract);
        eprintln!(
            "prism: OTA {} [{}] · {} · {}",
            settings.module(),
            module.functions.join(", "),
            channel,
            &module.contract[..12]
        );
        Ok(Some(Self {
            settings,
            app: &p.bundle_id,
            channel,
            runtime,
            module,
            key: settings.key()?,
        }))
    }

    fn host(&self) -> String {
        let app = self.app;
        let channel = &self.channel;
        let screen = self.settings.module();
        let runtime = &self.runtime;
        let key = self.key;
        let revision = self.settings.native_revision.unwrap_or_default();
        let url = self.settings.url.as_deref().unwrap();
        let name = syn::parse_str::<syn::Ident>(screen).unwrap();
        let setup = quote::quote! {
            __prism_require_module!(#name);
            static __PRISM_LOGIC: __prism_ota::Logic = __prism_ota::Logic::new();
            pub(super) fn start_updates(cx: &mut __PrismApp) {
                __PRISM_LOGIC.start(cx, __prism_ota::Target {
                    application: #app, channel: #channel, screen: #screen,
                    runtime: #runtime, schema: 1, native_revision: #revision,
                    public_key: [#(#key),*],
                }, #url);
            }
        };
        format!("{setup}\n{}\n", self.module.native)
    }
}

// Content addressing keeps parallel flavors separate and makes Cargo
// invalidate the include on edits.
fn host_file(p: &Project) -> Result<Option<(PathBuf, String)>, String> {
    let Some(plan) = Plan::load(p)? else {
        return Ok(None);
    };
    let dep = p
        .prism_dependency
        .as_ref()
        .ok_or("[updates] needs a prismsdk dependency")?;
    let code = plan.host();
    let dir = p.target_dir.join("prism/ota");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.rs", hash(code.as_bytes())));
    if fs::read(&path).as_deref().ok() != Some(code.as_bytes()) {
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
        tmp.write_all(code.as_bytes()).map_err(|e| e.to_string())?;
        tmp.persist(&path).map_err(|e| e.to_string())?;
    }
    Ok(Some((path, format!("{dep}/ota"))))
}

pub fn configure(p: &Project, cmd: &mut Command, features: &mut Vec<String>) -> Result<(), String> {
    cmd.env_remove("PRISM_OTA_HOST")
        .env_remove("PRISM_OTA_PACKAGE");
    if let Some((path, feature)) = host_file(p)? {
        cmd.env("PRISM_OTA_HOST", path)
            .env("PRISM_OTA_PACKAGE", &p.package);
        features.push(feature);
    }
    Ok(())
}

// A custom target directory may be outside the mounted workspace.
pub fn docker(p: &Project, args: &mut Vec<String>) -> Result<Option<String>, String> {
    let Some((path, feature)) = host_file(p)? else {
        return Ok(None);
    };
    args.extend([
        "-v".into(),
        format!("{}:/prism-ota.rs:ro", path.display()),
        "-e".into(),
        "PRISM_OTA_HOST=/prism-ota.rs".into(),
        "-e".into(),
        format!("PRISM_OTA_PACKAGE={}", p.package),
    ]);
    Ok(Some(feature))
}
