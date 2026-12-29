//! Generate only the native registration or guest body. Preserve everything
//! outside the affected spans, including inner attributes and raw literals.
use super::{discover::Scope, wire::Wire};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use ring::digest::{self, SHA256};
use std::ops::Range;
use syn::{Attribute, Block, ImplItem, Item, ItemImpl, Signature, Type, spanned::Spanned};

struct Edit(Range<usize>, String);

#[derive(Default)]
pub(super) struct Changes {
    edits: Vec<Edit>,
    pub methods: Vec<String>,
    pub issues: Vec<String>,
}

impl Changes {
    pub fn apply(self, mut text: String) -> Result<String, String> {
        let mut edits = self.edits;
        edits.sort_by_key(|e| e.0.start);
        let mut next = text.len();
        for Edit(range, fragment) in edits.into_iter().rev() {
            if range.end > next || text.get(range.clone()).is_none() {
                return Err("overlapping or invalid OTA source spans".into());
            }
            next = range.start;
            text.replace_range(range, &fragment);
        }
        Ok(text)
    }
}

pub(super) struct Source<'a> {
    pub relative: &'a str,
    pub sdk: &'a Ident,
    pub guest: bool,
    pub changes: Changes,
}

struct Function<'a> {
    sig: &'a Signature,
    body: &'a Block,
    attrs: &'a [Attribute],
    container: Option<&'a ItemImpl>,
    after: Span,
}

fn cfg(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|a| a.path().is_ident("cfg"))
}

pub(super) fn native_only(attr: &Attribute) -> bool {
    matches!(
        attr.meta
            .to_token_stream()
            .to_string()
            .replace(' ', "")
            .as_str(),
        "cfg(not(target_arch=\"wasm32\"))"
            | "cfg(not(target_os=\"wasi\"))"
            | "cfg(not(target_family=\"wasm\"))"
            | "cfg(unix)"
            | "cfg(windows)"
    )
}

impl Source<'_> {
    pub fn visit(&mut self, items: &[Item], outer: &Scope, module: &str) {
        let scope = outer.child(items);
        for item in items {
            match item {
                Item::Mod(m) if m.content.is_some() => {
                    let child = format!("{module}{}::", m.ident);
                    self.visit(&m.content.as_ref().unwrap().1, &scope, &child);
                }
                Item::Use(u) if self.guest => {
                    // A native crate is absent from Cargo's guest dependency
                    // graph. Imports gated by the application remain gated.
                    let import = scope.guest_import(&u.tree);
                    if import.changed
                        && let Some(tree) = &import.retained
                    {
                        self.changes.edits.push(Edit(
                            u.tree.span().byte_range(),
                            tree.to_token_stream().to_string(),
                        ));
                    }
                    let prefix = match import.retained {
                        None if import.changed => "#[cfg(any())] ",
                        Some(_) if import.maybe_unused => "#[allow(unused_imports)] ",
                        _ => continue,
                    };
                    let start = if matches!(u.vis, syn::Visibility::Inherited) {
                        u.use_token.span.byte_range().start
                    } else {
                        u.vis.span().byte_range().start
                    };
                    self.changes.edits.push(Edit(start..start, prefix.into()));
                }
                Item::Fn(f) if !f.attrs.iter().any(|a| a.path().is_ident("test")) => {
                    // Preserve explicit, mutually exclusive implementations.
                    // Removing one cfg here could shadow a real WASI fallback.
                    if cfg(&f.attrs).next().is_some() && items.iter().any(|item| {
                        matches!(item, Item::Fn(other) if other.sig.ident == f.sig.ident && !std::ptr::eq(f, other))
                    }) {
                        continue;
                    }
                    self.function(
                        &scope,
                        module,
                        items,
                        Function {
                            sig: &f.sig,
                            attrs: &f.attrs,
                            body: &f.block,
                            container: None,
                            after: f.block.brace_token.span.close(),
                        },
                    );
                }
                Item::Impl(i) => {
                    for member in &i.items {
                        if let ImplItem::Fn(f) = member {
                            if cfg(&f.attrs).next().is_some() && i.items.iter().any(|item| {
                                matches!(item, ImplItem::Fn(other) if other.sig.ident == f.sig.ident && !std::ptr::eq(f, other))
                            }) {
                                continue;
                            }
                            self.function(
                                &scope,
                                module,
                                items,
                                Function {
                                    sig: &f.sig,
                                    attrs: &f.attrs,
                                    body: &f.block,
                                    container: Some(i),
                                    after: i.brace_token.span.close(),
                                },
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn function(&mut self, scope: &Scope, module: &str, items: &[Item], f: Function<'_>) {
        let Some(reason) = scope.detect(f.body) else {
            return;
        };
        let owner = f.container.and_then(|i| match &*i.self_ty {
            Type::Path(path) if i.generics.params.is_empty() => path.path.get_ident(),
            _ => None,
        });
        let record = owner.and_then(|owner| {
            items.iter().find_map(|item| match item {
                Item::Struct(s) if s.ident == *owner => Some(s),
                _ => None,
            })
        });
        let interface = f
            .container
            .and_then(|i| i.trait_.as_ref().map(|(_, path, _)| path));
        let name = &f.sig.ident;
        let label = match (owner, interface.and_then(|path| path.segments.last())) {
            (Some(owner), Some(t)) => format!("{owner}::{}::{name}", t.ident),
            (Some(owner), _) => format!("{owner}::{name}"),
            _ => name.to_string(),
        }
        .replace("r#", "");
        let binding = if f.container.is_some() && owner.is_none() {
            Err("requires a concrete implementation in the same module")
        } else if name == "drop"
            && interface.is_some_and(|p| p.segments.last().is_some_and(|s| s.ident == "Drop"))
        {
            Err("a destructor cannot be called explicitly")
        } else if owner.is_none() && name == "main" {
            Err("the application entry point must run on the portable target")
        } else {
            Wire::new(f.sig, owner, record, interface, items)
        };
        let wire = match binding {
            Ok(wire) => wire,
            Err(error) => {
                let message = format!(
                    "{}: cannot delegate {label} ({reason}): {error}. Keep the native operation in a synchronous function using transferable values.",
                    self.relative
                );
                self.changes.issues.push(message.clone());
                if self.guest {
                    self.changes.edits.push(Edit(
                        f.body.span().byte_range(),
                        quote!({ compile_error!(#message) }).to_string(),
                    ));
                }
                return;
            }
        };
        let sig = f.sig;
        let body = f.body;
        let shape = record
            .filter(|_| sig.receiver().is_some())
            .map(|r| &r.fields);
        let fields = &wire.shapes;
        let tokens = quote!(#interface #reason #shape #fields #sig #body);
        let digest = fingerprint(self.relative, module, &label, tokens);
        let id = format!("{label}/{digest}");
        self.changes.methods.push(id.clone());
        let sdk = self.sdk;
        if self.guest {
            for attr in cfg(f.attrs).filter(|a| native_only(a)) {
                self.changes
                    .edits
                    .push(Edit(attr.span().byte_range(), String::new()));
            }
            self.changes.edits.push(Edit(
                f.body.span().byte_range(),
                wire.guest(sdk, &id).to_string(),
            ));
        } else {
            let guards = f
                .container
                .into_iter()
                .flat_map(|i| cfg(&i.attrs))
                .chain(cfg(f.attrs));
            let registration = wire.host(sdk, &id);
            let at = f.after.byte_range().end;
            let block = quote!(#(#guards)* #registration);
            self.changes
                .edits
                .push(Edit(at..at, format!("\n{block}\n")));
        }
    }
}

fn fingerprint(path: &str, module: &str, label: &str, tokens: TokenStream) -> String {
    // Whitespace, comments and changes to other handlers do not affect a
    // method's identity. A changed implementation must not call an old one.
    let key = format!("prism-native-v1\0{path}\0{module}\0{label}\0{tokens}");
    let digest = digest::digest(&SHA256, key.as_bytes());
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

// Resolve relative includes against the original module. No assets, keys,
// headers or other non-source files need to be copied into the overlay.
pub(super) fn includes(path: &std::path::Path, text: &str) -> Result<String, String> {
    // On Windows a rooted path without a drive (e.g. /usr/data) is
    // considered relative by Path::is_relative. Neither rooted nor
    // drive-prefixed names should be joined to the module directory.
    fn module_relative(path: &str) -> bool {
        use std::path::Component::{CurDir, Normal, ParentDir};
        matches!(
            std::path::Path::new(path).components().next(),
            Some(CurDir | ParentDir | Normal(_))
        )
    }

    fn rebase(stream: TokenStream, parent: &str, changes: &mut Changes) {
        let mut name = false;
        let mut bang = false;
        for token in stream {
            use proc_macro2::TokenTree;
            if let TokenTree::Group(g) = &token {
                if bang {
                    let mut tokens = g.stream().into_iter();
                    if let Some(TokenTree::Literal(lit)) = tokens.next()
                        && let Ok(value) = syn::parse_str::<syn::LitStr>(&lit.to_string())
                        && module_relative(&value.value())
                    {
                        let span = lit.span().byte_range();
                        let expr =
                            quote!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #parent, "/", #lit));
                        changes.edits.push(Edit(span, expr.to_string()));
                    }
                } else {
                    rebase(g.stream(), parent, changes);
                }
            }
            bang = name && matches!(&token, TokenTree::Punct(p) if p.as_char() == '!');
            name = matches!(token, TokenTree::Ident(i) if i == "include_bytes" || i == "include_str" || i == "include");
        }
    }
    let parent = path
        .parent()
        .unwrap_or(std::path::Path::new(""))
        .to_string_lossy()
        .replace('\\', "/");
    let mut changes = Changes::default();
    let tokens = text
        .parse::<TokenStream>()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    rebase(tokens, &parent, &mut changes);
    changes.apply(text.to_owned())
}
