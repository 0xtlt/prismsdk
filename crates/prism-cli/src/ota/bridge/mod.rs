//! Generate a private overlay of the current application in Cargo's target
//! directory. The working tree, manifest, build script and dependencies
//! remain in their normal locations. Ordinary projects need no wrapper.
mod discover;
mod rewrite;
#[cfg(test)]
mod tests;
mod wire;
mod wrapper;

use super::Plan;
use crate::config::Project;
use prism_ota::app::native;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) use wrapper::compiler;

fn folder(p: &Project) -> PathBuf {
    p.platform_out_dir("ota").join(&p.package)
}

fn save(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // Preserve mtimes for Cargo's incremental dependency checks.
    if fs::read(path).is_ok_and(|bytes| bytes == data) {
        return Ok(());
    }
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(data)?;
    file.persist(path)?;
    Ok(())
}

#[derive(Default)]
struct Overlay {
    sources: BTreeMap<PathBuf, String>,
    methods: BTreeSet<String>,
    issues: Vec<String>,
}

impl Overlay {
    fn prepare(p: &Project, guest: bool) -> Result<Self, String> {
        let manifest = fs::read_to_string(p.root.join("Cargo.toml")).map_err(|e| e.to_string())?;
        let cargo = toml::from_str::<toml::Value>(&manifest).map_err(|e| e.to_string())?;
        let dep = p
            .prism_dependency
            .as_deref()
            .ok_or("missing Prism dependency")?;
        let sdk =
            syn::parse_str::<syn::Ident>(&dep.replace('-', "_")).map_err(|e| e.to_string())?;
        let scope = discover::Scope {
            deps: discover::dependencies(&cargo),
            ..Default::default()
        };
        let mut files = BTreeSet::new();
        // Cargo's default and explicit library / binary roots.
        for default in ["src/lib.rs", "src/main.rs"] {
            files.insert(p.root.join(default));
        }
        let targets = cargo.get("lib").into_iter().chain(
            cargo
                .get("bin")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten(),
        );
        for t in targets {
            if let Some(path) = t.get("path").and_then(toml::Value::as_str) {
                files.insert(p.root.join(path));
            }
        }
        let mut overlay = Self::default();
        let root = p.root.canonicalize().map_err(|e| e.to_string())?;
        while let Some(file) = files.pop_first() {
            if !file.is_file() {
                continue;
            }
            let file = file.canonicalize().map_err(|e| e.to_string())?;
            let Ok(relative) = file.strip_prefix(&root) else {
                continue;
            };
            if overlay.sources.contains_key(relative) {
                continue;
            }
            let name = relative
                .to_str()
                .ok_or("non-UTF8 Rust module path")?
                .replace('\\', "/");
            let text = fs::read_to_string(&file).map_err(|e| format!("{name}: {e}"))?;
            let text = text
                .strip_prefix('\u{feff}')
                .unwrap_or(&text)
                .replace("\r\n", "\n");
            let ast = syn::parse_file(&text)
                .map_err(|e| format!("cannot inspect OTA module {name}: {e}"))?;
            let parent = file.parent().unwrap();
            let module_dir = match file.file_stem().and_then(|s| s.to_str()) {
                Some("lib" | "main" | "mod") => parent.to_owned(),
                _ => file.with_extension(""),
            };
            modules(&ast.items, parent, &module_dir, &mut files);
            let mut source = rewrite::Source {
                relative: &name,
                sdk: &sdk,
                guest,
                changes: Default::default(),
            };
            source.visit(&ast.items, &scope, "");
            overlay
                .methods
                .extend(std::mem::take(&mut source.changes.methods));
            overlay.issues.append(&mut source.changes.issues);
            let generated = source.changes.apply(text)?;
            overlay.sources.insert(relative.to_owned(), generated);
        }
        if overlay.methods.len() > native::MAX_METHODS {
            return Err(format!(
                "more than {} native OTA methods in the app",
                native::MAX_METHODS
            ));
        }
        Ok(overlay)
    }

    fn emit(&self, p: &Project, guest: bool) -> Result<Option<PathBuf>, String> {
        if self.methods.is_empty() && (!guest || self.issues.is_empty()) {
            return Ok(None);
        }
        // A removed source file must never be picked up from an older
        // overlay. Different module layouts have separate directories.
        let mut layout = ring::digest::Context::new(&ring::digest::SHA256);
        for path in self.sources.keys() {
            layout.update(path.as_os_str().as_encoded_bytes());
            layout.update(&[0]);
        }
        let key = layout.finish();
        let tree: String = key.as_ref()[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let base = folder(p)
            .join(if guest {
                "portable-src"
            } else {
                "installed-src"
            })
            .join(tree);
        for (rel, text) in &self.sources {
            let path = base.join(rel);
            let text = rewrite::includes(rel, text)?;
            save(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(Some(base))
    }

    fn describe(&self) {
        for method in &self.methods {
            let (name, _) = method.split_once('/').unwrap();
            eprintln!("prism: OTA calls the installed implementation of {name}");
        }
        for issue in &self.issues {
            eprintln!("prism: OTA: {issue}");
        }
    }
}

fn modules(items: &[syn::Item], parent: &Path, dir: &Path, files: &mut BTreeSet<PathBuf>) {
    for item in items {
        let syn::Item::Mod(m) = item else { continue };
        let name = m.ident.to_string();
        let name = name.trim_start_matches("r#");
        let sub = dir.join(name);
        if let Some((_, children)) = &m.content {
            modules(children, &sub, &sub, files);
        } else if let Some(custom) = m.attrs.iter().find_map(|attr| {
            if !attr.path().is_ident("path") {
                return None;
            }
            let syn::Meta::NameValue(path) = &attr.meta else {
                return None;
            };
            let syn::Expr::Lit(expr) = &path.value else {
                return None;
            };
            let syn::Lit::Str(path) = &expr.lit else {
                return None;
            };
            Some(path.value())
        }) {
            files.insert(parent.join(custom));
        } else {
            files.insert(sub.with_extension("rs"));
            files.insert(sub.join("mod.rs"));
        }
    }
}

pub(super) fn configure(p: &Project, cmd: &mut Command, guest: bool) -> Result<(), String> {
    let source = Overlay::prepare(p, guest)?;
    source.describe();
    if let Some(base) = source.emit(p, guest)? {
        wrapper::configure(p, cmd, &base)?;
    }
    Ok(())
}

pub(super) fn docker(p: &Project, args: &mut Vec<String>) -> Result<(), String> {
    let source = Overlay::prepare(p, false)?;
    source.describe();
    if let Some(base) = source.emit(p, false)? {
        wrapper::docker(p, args, &base)?;
    }
    Ok(())
}

// The local record helps a publisher catch an incompatible package before
// signing. The installed binary checks its actual linked methods independently.
fn receipt(p: &Project, plan: &Plan) -> Result<PathBuf, String> {
    let key = ring::digest::digest(&ring::digest::SHA256, plan.json()?.as_bytes());
    let hex: String = key.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    Ok(folder(p).join("installed").join(format!("{hex}.json")))
}

pub(crate) fn built(p: &Project, release: bool) -> Result<(), String> {
    let Some(plan) = Plan::load(p)? else {
        return Ok(());
    };
    let mut path = receipt(p, &plan)?;
    if !release {
        path.set_extension("dev.json");
    }
    let source = Overlay::prepare(p, false)?;
    let bytes = serde_json::to_vec_pretty(&source.methods).map_err(|e| e.to_string())?;
    save(&path, &bytes).map_err(|e| e.to_string())
}

pub(super) fn verify(p: &Project, plan: &Plan, required: &[String]) -> Result<(), String> {
    if required.is_empty() {
        return Ok(());
    }
    let mut path = receipt(p, plan)?;
    // A development run must never silently bless changes against an
    // existing distribution build of the same version and flavor.
    if !path.try_exists().map_err(|e| e.to_string())? {
        path.set_extension("dev.json");
    }
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "prism: no local native build record. Check these methods on the installed release before rollout."
            );
            return Ok(());
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let installed: BTreeSet<String> =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    for id in required {
        if !installed.contains(id) {
            let name = id.split_once('/').map_or(id.as_str(), |(name, _)| name);
            return Err(format!(
                "{name} was added or changed since the native build. Ship a new native release or restore the installed implementation before signing."
            ));
        }
    }
    Ok(())
}
