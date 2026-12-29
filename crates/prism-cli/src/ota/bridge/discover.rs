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

// A grouped import can contain both an unavailable CPU intrinsic and an
// ordinary item that the portable code still needs.
#[derive(Default)]
pub(super) struct GuestImport {
    pub changed: bool,
    pub retained: Option<UseTree>,
    pub maybe_unused: bool,
}

fn cpu(path: &[String]) -> bool {
    matches!(path, [root, module, arch, ..]
        if matches!(root.as_str(), "std" | "core") && module == "arch"
        && matches!(arch.as_str(), "x86" | "x86_64" | "arm" | "aarch64"))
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

    fn unavailable(&self, path: &[String]) -> bool {
        cpu(path) || path.first().is_some_and(|name| self.deps.contains(name))
    }

    pub fn guest_import(&self, tree: &UseTree) -> GuestImport {
        let mut result = GuestImport::default();
        let mut tree = tree.clone();
        if self.filter(&mut tree, &mut Vec::new(), &mut result) {
            result.retained = Some(tree);
        }
        result
    }

    fn filter(&self, tree: &mut UseTree, path: &mut Vec<String>, result: &mut GuestImport) -> bool {
        match tree {
            UseTree::Group(group) => {
                group.items = std::mem::take(&mut group.items)
                    .into_iter()
                    .filter_map(|mut item| self.filter(&mut item, path, result).then_some(item))
                    .collect();
                !group.items.is_empty()
            }
            UseTree::Path(p) => {
                path.push(p.ident.to_string());
                let keep = self.filter(&mut p.tree, path, result);
                path.pop();
                keep
            }
            leaf => {
                let mut full = path.clone();
                let ident = match leaf {
                    UseTree::Name(n) => Some(&n.ident),
                    UseTree::Rename(n) => Some(&n.ident),
                    _ => None,
                };
                if let Some(name) = ident.filter(|n| *n != "self") {
                    full.push(name.to_string());
                }
                if let Some(import) = full.first().and_then(|n| self.imports.get(n)) {
                    full.splice(..1, import.iter().cloned());
                }
                if self.unavailable(&full) {
                    result.changed = true;
                    return false;
                }
                result.maybe_unused |= matches!(&full[..], [root, module, ..]
                    if matches!(root.as_str(), "std" | "core")
                    && matches!(module.as_str(), "arch" | "thread"));
                true
            }
        }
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
    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        // Respect explicit portable branches inside a method as well as
        // separate cfg-gated definitions of the same method.
        use syn::{Expr, Stmt};
        let attrs = match stmt {
            Stmt::Local(local) => &local.attrs,
            Stmt::Macro(mac) => &mac.attrs,
            Stmt::Expr(Expr::Block(expr), _) => &expr.attrs,
            Stmt::Expr(Expr::Call(expr), _) => &expr.attrs,
            Stmt::Expr(Expr::MethodCall(expr), _) => &expr.attrs,
            Stmt::Expr(Expr::Return(expr), _) => &expr.attrs,
            _ => return syn::visit::visit_stmt(self, stmt),
        };
        if !attrs.iter().any(super::rewrite::native_only) {
            syn::visit::visit_stmt(self, stmt);
        }
    }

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
            ]
        ) || self.scope.unavailable(&parts)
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
