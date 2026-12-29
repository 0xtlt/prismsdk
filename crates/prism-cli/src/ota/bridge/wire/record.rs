//! Project same-module data records to their fields. This keeps private
//! types private and does not add any trait implementation to user code.
use super::value;
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{GenericArgument, Item, ItemStruct, Member, PathArguments, Type};

enum Container {
    Optional,
    Result(TokenStream),
}

pub(super) struct Record<'a> {
    item: &'a ItemStruct,
    members: Vec<Member>,
    container: Option<Container>,
}

impl<'a> Record<'a> {
    pub fn find(ty: &Type, items: &'a [Item], owner: Option<&Ident>) -> Option<Self> {
        let Type::Path(path) = ty else { return None };
        let segment = path.path.segments.last()?;
        let (ident, container) = match &segment.arguments {
            PathArguments::None => (path.path.get_ident()?, None),
            PathArguments::AngleBracketed(args) => {
                let mut args = args.args.iter();
                let GenericArgument::Type(Type::Path(inner)) = args.next()? else {
                    return None;
                };
                let wrap = match (segment.ident.to_string().as_str(), args.next()) {
                    ("Option", None) => Container::Optional,
                    ("Result", Some(GenericArgument::Type(e))) if value(e) => {
                        Container::Result(quote!(#e))
                    }
                    _ => return None,
                };
                if args.next().is_some() {
                    return None;
                }
                (inner.path.get_ident()?, Some(wrap))
            }
            _ => return None,
        };
        let ident = if ident == "Self" { owner? } else { ident };
        let item = items.iter().find_map(|i| match i {
            Item::Struct(s) if s.ident == *ident => Some(s),
            _ => None,
        })?;
        Self::new(item, container)
    }

    fn new(item: &'a ItemStruct, container: Option<Container>) -> Option<Self> {
        if !item.generics.params.is_empty()
            || item.fields.len() > 16
            || item.fields.iter().any(|field| {
                !value(&field.ty)
                    || field
                        .attrs
                        .iter()
                        .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
            })
        {
            return None;
        }
        let members = item.fields.members().collect();
        Some(Self {
            item,
            members,
            container,
        })
    }

    pub fn shape(&self) -> TokenStream {
        let name = &self.item.ident;
        let fields = &self.item.fields;
        quote!(#name #fields)
    }

    pub fn ty(&self) -> TokenStream {
        let types = self.item.fields.iter().map(|field| &field.ty);
        let tuple = quote!((#(#types,)*));
        match &self.container {
            Some(Container::Optional) => quote!(::std::option::Option<#tuple>),
            Some(Container::Result(error)) => quote!(::std::result::Result<#tuple, #error>),
            None => tuple,
        }
    }

    pub fn pack(&self, expr: TokenStream) -> TokenStream {
        let members = &self.members;
        if self.container.is_some() {
            quote!((#expr).as_ref().map(|__row| (#(&__row.#members,)*)))
        } else {
            quote!((#(&(#expr).#members,)*))
        }
    }

    pub fn unpack(&self, expr: TokenStream) -> TokenStream {
        let name = &self.item.ident;
        let value = if self.container.is_some() {
            quote!(__row)
        } else {
            expr.clone()
        };
        let construct = if matches!(self.item.fields, syn::Fields::Unit) {
            quote!(#name)
        } else {
            let fields = self.members.iter().enumerate().map(|(i, member)| {
                let index = syn::Index::from(i);
                quote!(#member: (#value).#index)
            });
            quote!(#name { #(#fields),* })
        };
        if self.container.is_some() {
            quote!((#expr).map(|__row| #construct))
        } else {
            construct
        }
    }
}
