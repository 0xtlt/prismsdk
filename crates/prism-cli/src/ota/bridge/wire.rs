//! Both sides use a tuple of ordinary values, never a copy of the Rust
//! object representation. A receiver is flattened into its declared fields.
mod record;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use record::Record;
use syn::{Fields, FnArg, ItemStruct, Pat, ReturnType, Signature, Type};

fn value(ty: &Type) -> bool {
    match ty {
        Type::Tuple(t) => t.elems.len() <= 16 && t.elems.iter().all(value),
        Type::Array(a) => value(&a.elem),
        Type::Path(p) if p.qself.is_none() => {
            let Some(s) = p.path.segments.last() else {
                return false;
            };
            let name = s.ident.to_string();
            match &s.arguments {
                syn::PathArguments::None => matches!(
                    name.as_str(),
                    "String"
                        | "char"
                        | "bool"
                        | "u8"
                        | "i8"
                        | "u16"
                        | "i16"
                        | "u32"
                        | "i32"
                        | "u64"
                        | "i64"
                        | "usize"
                        | "isize"
                        | "i128"
                        | "u128"
                        | "f32"
                        | "f64"
                        | "Duration"
                ),
                syn::PathArguments::AngleBracketed(a) => {
                    matches!(
                        name.as_str(),
                        "Vec" | "Option" | "Result" | "Box" | "BTreeMap" | "BTreeSet"
                    ) && a
                        .args
                        .iter()
                        .all(|arg| matches!(arg, syn::GenericArgument::Type(t) if value(t)))
                }
                _ => false,
            }
        }
        _ => false,
    }
}

pub(super) struct Wire {
    request: Vec<TokenStream>,
    types: Vec<TokenStream>,
    args: Vec<Ident>,
    writes: Vec<(TokenStream, TokenStream, TokenStream)>,
    setup: TokenStream,
    target: TokenStream,
    call: Vec<TokenStream>,
    result: TokenStream,
    pack: TokenStream,
    unpack: TokenStream,
    pub shapes: TokenStream,
}

impl Wire {
    fn push(&mut self, expr: TokenStream, ty: TokenStream) -> Ident {
        let ident = format_ident!("__prism_arg_{}", self.args.len());
        self.args.push(ident.clone());
        self.request.push(expr);
        self.types.push(ty);
        ident
    }

    fn receiver(&mut self, record: &ItemStruct, mutable: bool) -> Result<(), &'static str> {
        let name = &record.ident;
        if !record.generics.params.is_empty() {
            return Err("generic receiver");
        }
        let mut fields = Vec::new();
        for (i, field) in record.fields.iter().enumerate() {
            let ty = &field.ty;
            if !value(ty) || field.attrs.iter().any(|a| a.path().is_ident("cfg")) {
                return Err(
                    "receiver contains native handles, borrowed or application-specific fields",
                );
            }
            let member = field
                .ident
                .clone()
                .map(syn::Member::Named)
                .unwrap_or_else(|| syn::Member::Unnamed(syn::Index::from(i)));
            let arg = self.push(quote!(&self.#member), quote!(#ty));
            fields.push(quote!(#member: #arg));
            if mutable {
                self.writes.push((
                    quote!(self.#member),
                    quote!(&__prism_self.#member),
                    quote!(#ty),
                ));
            }
        }
        let construct = match record.fields {
            Fields::Unit => quote!(#name),
            _ => quote!(#name { #(#fields),* }),
        };
        let mutability = mutable.then(|| quote!(mut));
        self.setup = quote!(let #mutability __prism_self = #construct;);
        Ok(())
    }

    pub fn new(
        sig: &Signature,
        owner: Option<&Ident>,
        record: Option<&ItemStruct>,
        interface: Option<&syn::Path>,
        items: &[syn::Item],
    ) -> Result<Self, &'static str> {
        if sig.asyncness.is_some()
            || sig.unsafety.is_some()
            || sig.abi.is_some()
            || sig.variadic.is_some()
            || sig.constness.is_some()
            || !sig.generics.params.is_empty()
        {
            return Err("requires a safe synchronous non-generic Rust signature");
        }
        let name = &sig.ident;
        let mut shapes = TokenStream::new();
        let mut pack = quote!(__prism_result);
        let mut unpack = quote!(__prism_result);
        let result = match &sig.output {
            ReturnType::Default => quote!(()),
            ReturnType::Type(_, ty) if value(ty) => quote!(#ty),
            ReturnType::Type(_, ty) => {
                let record = Record::find(ty, items, owner)
                    .ok_or("return value cannot cross the native boundary")?;
                shapes.extend(record.shape());
                pack = record.pack(pack);
                unpack = record.unpack(unpack);
                record.ty()
            }
        };
        let mut wire = Self {
            request: vec![],
            types: vec![],
            args: vec![],
            writes: vec![],
            setup: TokenStream::new(),
            call: vec![],
            result,
            pack,
            unpack,
            shapes,
            // Qualify trait calls even when the owner has a different
            // inherent method with the same name.
            target: match (owner, interface) {
                (Some(owner), Some(path)) => quote!(<#owner as #path>::#name),
                (Some(owner), None) => quote!(#owner::#name),
                _ => quote!(#name),
            },
        };
        for param in &sig.inputs {
            match param {
                FnArg::Receiver(r) => {
                    if r.colon_token.is_some() {
                        return Err("explicit receiver type");
                    }
                    wire.receiver(
                        record.ok_or("could not resolve receiver fields")?,
                        r.reference.is_some() && r.mutability.is_some(),
                    )?;
                    let borrow = r.reference.as_ref().map(|_| {
                        let mutability = r.mutability;
                        quote!(&#mutability)
                    });
                    wire.call.push(quote!(#borrow __prism_self));
                }
                FnArg::Typed(p) => {
                    let Pat::Ident(pattern) = &*p.pat else {
                        return Err("destructured input");
                    };
                    let ident = &pattern.ident;
                    if pattern.by_ref.is_some() || pattern.subpat.is_some() || !p.attrs.is_empty() {
                        return Err("conditional or destructured input");
                    }
                    let ty = &*p.ty;
                    let (base, borrowed) = match ty {
                        Type::Reference(r) if r.mutability.is_none() => (&*r.elem, true),
                        _ => (ty, false),
                    };
                    if let Some(record) = Record::find(base, items, owner) {
                        wire.shapes.extend(record.shape());
                        let var = wire.push(record.pack(quote!(#ident)), record.ty());
                        let object = record.unpack(quote!(#var));
                        wire.call
                            .push(if borrowed { quote!(&#object) } else { object });
                        continue;
                    }
                    let arg = match ty {
                        Type::Reference(r) if r.mutability.is_none() => {
                            let owned = match &*r.elem {
                                Type::Path(p) if p.path.is_ident("str") => {
                                    quote!(::std::string::String)
                                }
                                Type::Slice(s) if value(&s.elem) => {
                                    let elem = &s.elem;
                                    quote!(::std::vec::Vec<#elem>)
                                }
                                t if value(t) => quote!(#t),
                                _ => return Err("borrowed input cannot cross the native boundary"),
                            };
                            let var = wire.push(quote!(#ident), owned);
                            quote!(&#var)
                        }
                        t if value(t) => {
                            let var = wire.push(quote!(&#ident), quote!(#ty));
                            quote!(#var)
                        }
                        _ => return Err("input cannot cross the native boundary"),
                    };
                    wire.call.push(arg);
                }
            }
        }
        if wire.args.len() > 16 {
            return Err("more than 16 arguments and receiver fields");
        }
        Ok(wire)
    }

    pub fn host(&self, sdk: &Ident, id: &str) -> TokenStream {
        let Self {
            args,
            types,
            setup,
            target,
            call,
            pack,
            ..
        } = self;
        let updates = self.writes.iter().map(|(_, v, _)| v);
        quote! {
            ::#sdk::ota::app::native::submit! {
                ::#sdk::ota::app::native::Method {
                    id: #id,
                    invoke: |__prism_request| {
                        let (#(#args,)*) : (#(#types,)*) =
                            ::#sdk::ota::app::native::decode(__prism_request)?;
                        #setup
                        let __prism_result = #target(#(#call),*);
                        ::#sdk::ota::app::native::encode(&(#pack, (#(#updates,)*)))
                    },
                }
            }
        }
    }

    pub fn guest(&self, sdk: &Ident, id: &str) -> TokenStream {
        let Self {
            request,
            result,
            unpack,
            ..
        } = self;
        let types = self.writes.iter().map(|(_, _, ty)| ty);
        let updates = self.writes.iter().enumerate().map(|(i, (dst, _, _))| {
            let member = syn::Index::from(i);
            quote!(#dst = __prism_updates.#member;)
        });
        quote! {{
            let (__prism_result, __prism_updates) : (#result, (#(#types,)*)) =
                ::#sdk::ota::__prism_native_call!(#id, (#(#request,)*));
            #(#updates)*
            #unpack
        }}
    }
}
