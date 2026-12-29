//! One project configuration, shared by the installed app and its publisher.
mod assets;
mod bridge;
mod publish;
#[cfg(test)]
mod tests;

use crate::config::Project;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use prism_ota::app::Config;
use serde::{Deserialize, Serialize};
use std::process::Command;

pub(crate) use bridge::{built, compiler};
pub use publish::run;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    public_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_revision: Option<u64>,
}

impl Settings {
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

pub(super) fn feature(p: &Project) -> Result<String, String> {
    let dep = p
        .prism_dependency
        .as_deref()
        .ok_or("[updates] needs a prismsdk dependency")?;
    Ok(format!("{dep}/ota"))
}

struct Plan {
    config: Config,
    feature: String,
}

impl Plan {
    fn load(p: &Project) -> Result<Option<Self>, String> {
        let Some(settings) = p.resolved_manifest.updates.as_ref().filter(|s| s.enabled) else {
            return Ok(None);
        };
        let mut permissions: Vec<_> = p
            .permissions
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        permissions.sort_unstable();
        let config = Config {
            url: settings.url.clone().ok_or("missing [updates] url")?,
            application: p.bundle_id.clone(),
            channel: p
                .flavor
                .as_ref()
                .map_or_else(|| "base".into(), |f| format!("flavor:{f}")),
            runtime: format!("{}:{}", p.version, permissions.join(",")),
            public_key: settings.key()?,
            native_revision: settings.native_revision.unwrap_or_default(),
        };
        Ok(Some(Self {
            config,
            feature: feature(p)?,
        }))
    }

    fn json(&self) -> Result<String, String> {
        serde_json::to_string(&self.config).map_err(|e| e.to_string())
    }
}

// Cargo tracks the SDK's option_env! and recompiles it when the public
// configuration changes. Only methods that require an installed
// implementation receive a registration in the temporary source tree.
pub fn configure(p: &Project, cmd: &mut Command, features: &mut Vec<String>) -> Result<(), String> {
    cmd.env_remove("PRISM_OTA_CONFIG");
    if let Some(plan) = Plan::load(p)? {
        bridge::configure(p, cmd, false)?;
        cmd.env("PRISM_OTA_CONFIG", plan.json()?);
        features.push(plan.feature);
    }
    Ok(())
}

pub fn docker(p: &Project, args: &mut Vec<String>) -> Result<Option<String>, String> {
    let Some(plan) = Plan::load(p)? else {
        return Ok(None);
    };
    args.extend(["-e".into(), format!("PRISM_OTA_CONFIG={}", plan.json()?)]);
    bridge::docker(p, args)?;
    Ok(Some(plan.feature))
}
