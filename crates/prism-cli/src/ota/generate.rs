//! Derive the native call sites, the guest dispatcher and the compatibility
//! digest from the very same Rust file. Never rewrite the developer's source.

use quote::{ToTokens, quote};
use syn::{Attribute, FnArg, Item, Pat, ReturnType, Type, Visibility, parse_quote};

pub(super) struct Module {
    pub native: String,
    pub guest: String,
    pub contract: String,
    pub functions: Vec<String>,
}

pub(super) fn generate(source: &str) -> Result<Module, String> {
    let mut file = syn::parse_file(source).map_err(|e| e.to_string())?;
    if !file.attrs.is_empty() || file.shebang.is_some() {
        return Err("use outer attributes or comments in an included logic module".into());
    }
    let mut functions = Vec::new();
    let mut declarations = Vec::new();
    let mut methods = Vec::new();
    let mut guest = Vec::new();
    let mut native = Vec::new();
    let types: Vec<_> = file
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Enum(t) => Some(t.ident.to_string()),
            Item::Struct(t) => Some(t.ident.to_string()),
            _ => None,
        })
        .collect();
    for item in &mut file.items {
        match item {
            Item::Fn(f) if !matches!(f.vis, Visibility::Inherited) => {
                let sig = &f.sig;
                let id = &sig.ident;
                let name = id.to_string();
                let message = || format!(
                    "{name}: expected a plain public fn with named inputs and an owned result. Keep async, mutation of arguments and native effects outside the logic module"
                );
                if name == "start_updates" || name.starts_with("__prism") {
                    return Err(format!("{name} is reserved by Prism"));
                }
                if sig.asyncness.is_some() || sig.abi.is_some() || sig.unsafety.is_some()
                    || sig.constness.is_some() || !sig.generics.params.is_empty()
                    || sig.generics.where_clause.is_some() || sig.variadic.is_some()
                    || f.attrs.iter().any(conditional) {
                    return Err(message());
                }
                let ReturnType::Type(_, result) = &sig.output else { return Err(message()) };
                check_type(result, &types).map_err(|e| format!("{name}: {e}"))?;
                let mut args = Vec::new();
                let mut inputs = Vec::new();
                let mut pass = Vec::new();
                for arg in &sig.inputs {
                    let FnArg::Typed(arg) = arg else { return Err(message()) };
                    let Pat::Ident(pat) = &*arg.pat else { return Err(message()) };
                    if pat.by_ref.is_some() || pat.subpat.is_some() || !arg.attrs.is_empty() {
                        return Err(message());
                    }
                    let ident = &pat.ident;
                    let (wire, borrowed) = wire_input(&arg.ty).map_err(|e| format!("{name}: {e}"))?;
                    check_type(&wire, &types).map_err(|e| format!("{name}: {e}"))?;
                    pass.push(if borrowed { quote!(&#ident) } else { quote!(#ident) });
                    args.push(ident);
                    inputs.push(wire);
                }
                declarations.push(quote!(fn #id (#(#args: #inputs),*) -> #result).to_string());
                methods.push(quote! {
                    #name => {
                        let (#(#args,)*) : (#(#inputs,)*) =
                            __prism_ota::serde_json::from_value(input).unwrap();
                        __prism_ota::serde_json::to_value(self::#id(#(#pass),*)).unwrap()
                    }
                });
                functions.push(name.clone());
                guest.push(f.to_token_stream());
                f.block.stmts.insert(0, parse_quote! {
                    if let Some(value) = __PRISM_LOGIC.call(&(#name, (#(&#args,)*))) {
                        return value;
                    }
                });
                native.push(f.to_token_stream());
                continue;
            }
            Item::Struct(s) => {
                check_fields(&s.fields, &types)?;
                let (ident, fields) = (&s.ident, &s.fields);
                declarations.push(quote!(struct #ident #fields).to_string());
                add_codec(&mut s.attrs)?;
            }
            Item::Enum(e) => {
                for v in &e.variants {
                    check_fields(&v.fields, &types)?;
                    if v.attrs.iter().any(conditional) {
                        return Err("conditional enum variants are not portable".into());
                    }
                }
                let (ident, variants) = (&e.ident, &e.variants);
                declarations.push(quote!(enum #ident { #variants }).to_string());
                add_codec(&mut e.attrs)?;
            }
            Item::Fn(_) | Item::Const(_) => {}
            Item::Mod(m) if m.attrs.iter().any(|a| a.path().is_ident("cfg")
                && a.parse_args::<syn::Ident>().is_ok_and(|id| id == "test")) => continue,
            _ => return Err("keep only functions, constants, structs and enums in the logic file. Put platform APIs and state in the app".into()),
        }
        let tokens = item.to_token_stream();
        native.push(tokens.clone());
        guest.push(tokens);
    }
    if functions.is_empty() {
        return Err("no public functions found. Expose a pure function with pub fn".into());
    }
    declarations.sort();
    let contract = super::hash(declarations.join("\n").as_bytes());
    let guest = quote! {
        mod __logic {
            use prism_ota as __prism_ota;
            #(#guest)*
            fn __prism_dispatch((method, input): (String, __prism_ota::serde_json::Value))
                -> __prism_ota::serde_json::Value
            {
                match method.as_str() {
                    #(#methods,)*
                    _ => panic!(),
                }
            }
            __prism_ota::export!(__prism_dispatch);
        }
    }
    .to_string();
    Ok(Module {
        native: quote!(#(#native)*).to_string(),
        guest,
        contract,
        functions,
    })
}

fn conditional(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr")
}

// Only the guest needs to own the decoded data. Keeping the original
// references in native code makes an inactive update allocation-free.
fn wire_input(ty: &Type) -> Result<(Type, bool), String> {
    let Type::Reference(r) = ty else {
        return Ok((ty.clone(), false));
    };
    if r.mutability.is_some() || r.lifetime.is_some() {
        return Err("only read-only inputs with an elided lifetime can cross the boundary".into());
    }
    let owned = match r.elem.as_ref() {
        Type::Path(p) if p.path.is_ident("str") => parse_quote!(String),
        Type::Slice(slice) => {
            let item = &slice.elem;
            parse_quote!(Vec<#item>)
        }
        other => other.clone(),
    };
    Ok((owned, true))
}

fn add_codec(attrs: &mut Vec<Attribute>) -> Result<(), String> {
    if attrs.iter().any(conditional) {
        return Err("conditional message types are not portable".into());
    }
    attrs.push(
        parse_quote!(#[derive(__prism_ota::serde::Serialize, __prism_ota::serde::Deserialize)]),
    );
    attrs.push(parse_quote!(#[serde(crate = "__prism_ota::serde")]));
    Ok(())
}

fn check_fields(fields: &syn::Fields, types: &[String]) -> Result<(), String> {
    for field in fields {
        if field.attrs.iter().any(conditional) {
            return Err("conditional fields are not portable".into());
        }
        check_type(&field.ty, types)?;
    }
    Ok(())
}

// The wire format must have the same meaning on 32-bit Wasm and native
// targets. In particular do not silently narrow usize or accept handles.
fn check_type(ty: &Type, types: &[String]) -> Result<(), String> {
    match ty {
        Type::Tuple(t) => return t.elems.iter().try_for_each(|t| check_type(t, types)),
        Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            let part = &p.path.segments[0];
            let name = part.ident.to_string();
            match &part.arguments {
                syn::PathArguments::None
                    if types.contains(&name)
                        || matches!(
                            name.as_str(),
                            "bool"
                                | "char"
                                | "String"
                                | "i8"
                                | "u8"
                                | "i16"
                                | "u16"
                                | "i32"
                                | "u32"
                                | "i64"
                                | "u64"
                        ) =>
                {
                    return Ok(());
                }
                syn::PathArguments::AngleBracketed(g)
                    if matches!(name.as_str(), "Option" | "Result" | "Vec" | "Box") =>
                {
                    for arg in &g.args {
                        if let syn::GenericArgument::Type(t) = arg {
                            check_type(t, types)?;
                        } else {
                            return Err("expected owned data in generic arguments".into());
                        }
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        _ => {}
    }
    Err(format!(
        "{} is not a portable message type. Use owned data, fixed-width integers or a struct or enum declared in this module",
        ty.to_token_stream()
    ))
}
