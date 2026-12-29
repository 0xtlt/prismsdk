//! Resolve conventional Rust paths and aliases in the enclosing module.
//! Only known native operations trigger a bridge. A portable wrapper calling
//! such an operation remains portable unless it makes the native call itself.
use std::collections::{BTreeMap, BTreeSet};
use syn::{Block, Item, UseTree, visit::Visit};

#[derive(Default, Clone)]
pub(super) struct Scope {
    pub(super) imports: BTreeMap<String, Vec<String>>,
    pub deps: BTreeSet<String>,
}

fn aliases(tree: &UseTree, prefix: &mut Vec<String>, map: &mut BTreeMap<String, Vec<String>>) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            aliases(&p.tree, prefix, map);
            prefix.pop();
        }
        UseTree::Group(g) => {
            for t in &g.items {
                aliases(t, prefix, map);
            }
        }
        UseTree::Glob(_) => {}
        _ => {
            let (ident, rename) = match tree {
                UseTree::Name(v) => (&v.ident, None),
                UseTree::Rename(v) => (&v.ident, Some(&v.rename)),
                _ => unreachable!(),
            };
            let mut path = prefix.clone();
            if ident != "self" {
                path.push(ident.to_string());
            }
            if let Some(name) = rename
                .map(ToString::to_string)
                .or_else(|| path.last().cloned())
            {
                map.insert(name, path);
            }
        }
    }
}

impl Scope {
    pub fn record(&mut self, tree: &UseTree) {
        aliases(tree, &mut Vec::new(), &mut self.imports);
    }

    pub fn child(&self, items: &[Item]) -> Self {
        let mut inner = Self {
            deps: self.deps.clone(),
            ..Self::default()
        };
        for item in items {
            if let Item::Use(u) = item {
                inner.record(&u.tree);
            }
        }
        // `use super::foo` is common when a parent imports a native crate.
        for path in inner.imports.values_mut() {
            if path.first().is_some_and(|s| s == "super")
                && let Some(base) = path.get(1).and_then(|name| self.imports.get(name))
            {
                path.splice(..2, base.iter().cloned());
            }
        }
        inner
    }

    pub fn native_use(&self, tree: &UseTree) -> bool {
        let mut paths = BTreeMap::new();
        aliases(tree, &mut Vec::new(), &mut paths);
        !paths.is_empty()
            && paths
                .values()
                .all(|p| p.first().is_some_and(|name| self.deps.contains(name)))
    }

    pub fn host_import(tree: &UseTree) -> bool {
        let mut paths = BTreeMap::new();
        aliases(tree, &mut Vec::new(), &mut paths);
        paths.values().any(|path| {
            matches!(path.first().map(String::as_str), Some("std" | "core"))
                && matches!(path.get(1).map(String::as_str), Some("arch" | "thread"))
        })
    }

    pub fn detect(&self, block: &Block) -> Option<String> {
        let mut detector = Detection {
            scope: self.clone(),
            trigger: None,
        };
        detector.visit_block(block);
        detector.trigger
    }
}

struct Detection {
    scope: Scope,
    trigger: Option<String>,
}

impl<'ast> Visit<'ast> for Detection {
    fn visit_item(&mut self, item: &'ast Item) {
        // A nested item has its own signature and is not the enclosing call.
        if let Item::Use(u) = item {
            self.scope.record(&u.tree);
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let mut parts: Vec<_> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        if let Some(import) = parts.first().and_then(|name| self.scope.imports.get(name)) {
            parts.splice(..1, import.iter().cloned());
        }
        let segments: Vec<_> = parts.iter().map(String::as_str).collect();
        if matches!(
            segments.as_slice(),
            [
                "std",
                "thread",
                "spawn" | "scope" | "Builder" | "current" | "available_parallelism",
                ..
            ] | [
                "std" | "core",
                "arch",
                "x86" | "x86_64" | "arm" | "aarch64",
                ..
            ]
        ) || parts
            .first()
            .is_some_and(|name| self.scope.deps.contains(name))
        {
            self.trigger = Some(parts.join("::"));
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // Inspect expression arguments (e.g. format!), never strings, comments
        // or the token bodies of unrelated declarative macros.
        use syn::parse::Parser;
        let args = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        if let Ok(expressions) = args.parse2(mac.tokens.clone()) {
            for value in &expressions {
                self.visit_expr(value);
            }
        }
    }
}

// Dependencies already restricted by the app to native platforms. Unconditional
// dependencies must continue to compile for the guest target as usual.
pub(super) fn dependencies(cargo: &toml::Value) -> BTreeSet<String> {
    let mut native = BTreeSet::new();
    let mut portable = BTreeSet::new();
    let keys = |table: &toml::Value, out: &mut BTreeSet<String>| {
        if let Some(deps) = table.get("dependencies").and_then(toml::Value::as_table) {
            out.extend(deps.keys().map(|s| s.replace('-', "_")));
        }
    };
    keys(cargo, &mut portable);
    if let Some(targets) = cargo.get("target").and_then(toml::Value::as_table) {
        for (target, table) in targets {
            let target = target
                .split_whitespace()
                .collect::<String>()
                .replace('\'', "\"");
            if matches!(
                target.as_str(),
                "cfg(not(target_arch=\"wasm32\"))"
                    | "cfg(not(target_os=\"wasi\"))"
                    | "cfg(not(target_family=\"wasm\"))"
                    | "cfg(unix)"
                    | "cfg(windows)"
            ) || ["ios", "macos", "android", "linux", "windows"]
                .iter()
                .any(|os| target == format!("cfg(target_os=\"{os}\")"))
            {
                keys(table, &mut native);
            } else {
                keys(table, &mut portable);
            }
        }
    }
    native.retain(|d| !portable.contains(d));
    native
}
