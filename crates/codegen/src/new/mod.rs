use proc_macro2::{Literal, Span, TokenStream};
use quote::ToTokens;
use std::fmt::Display;
use syn::{
    AttrStyle, Attribute, Expr, Ident, Lit, MacroDelimiter, MetaList, MetaNameValue, Path, PathSegment, Result, Token,
    Type, TypePath, punctuated::Punctuated,
};
use wayland_scanner_lib::protocol as data;

use crate::new::builders::Builder;

pub use self::protocols::{Protocols as ProtocolStore, index};

pub mod builders;
mod v;

mod iter_map_fn;
mod protocols;
mod version_tree;

pub fn main(store: &mut ProtocolStore) -> Result<()> {
    // let wl_display_error = store
    //     .enums()
    //     .find(|item| {
    //         item.matcher() //
    //             .proto("wayland")
    //             // .iface("wl_display")
    //             .item("axis_source")
    //             .check()
    //     })
    //     .unwrap();

    let f = &mut std::fs::File::create("../helpers/src/gen.rs").map_err(display_err)?;
    v::main(f, store)?;
    // version_tree::main(f, store).map_err(display_err)?;
    // write(f, wl_display_error.enum_item()?)?;
    // write(f, wl_display_error.enum_impl_encode(6)?)?;

    Ok(())
}

fn display_err<Err: Display>(err: Err) -> syn::Error {
    syn::Error::new(Span::call_site(), err)
}

fn fmt(tokens: impl ToTokens, fmt: bool) -> Result<String> {
    let str = if fmt {
        prettyplease::unparse(&syn::parse_file(&tokens.into_token_stream().to_string())?)
    } else {
        tokens.into_token_stream().to_string()
    };
    Ok(str)
}

struct Ctx<'a> {
    pub store: &'a ProtocolStore,
}

impl Ctx<'static> {
    const EMPTY: Ctx<'static> = Ctx { store: &ProtocolStore { protocols: Vec::new() } };
}

struct C<T>(pub T);
impl<T> C<T> {
    fn map<F, U>(self, f: F) -> C<U>
    where
        F: FnOnce(T) -> U,
    {
        C(f(self.0))
    }
    fn to<U>(self) -> C<U>
    where
        U: From<T>,
    {
        C(self.0.into())
    }
}

impl C<Literal> {
    fn expr(self) -> C<Expr> {
        self.map(Lit::Verbatim)
            .map(|lit| syn::ExprLit { attrs: Vec::new(), lit })
            .to::<Expr>()
    }
}

impl C<Ident> {
    fn path(self) -> C<Path> {
        C(PathSegment::builder().ident(self.0).0.into())
    }
    fn ty(self) -> C<Type> {
        C(TypePath { qself: None, path: self.0.into() }.into())
    }
}

impl C<PathSegment> {
    fn ty(self) -> C<Type> {
        C(TypePath { qself: None, path: self.0.into() }.into())
    }
}

fn d<D: Default>() -> D {
    D::default()
}

#[derive(Debug)]
pub struct Request;
#[derive(Debug)]
pub struct Event;
pub struct ItemContext<'a, T> {
    ctx: Ctx<'a>,
    id: [usize; 3],
    proto: &'a data::Protocol,
    iface: &'a data::Interface,
    item: T,
    max_version: u16,
}

impl<'a, T: GetName> std::fmt::Debug for ItemContext<'a, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItemContext")
            .field("ctx", &self.ctx.store.protocols.len())
            .field("id", &self.id)
            .field("proto", &self.proto.name)
            .field("iface", &self.iface.name)
            .field("item", &self.item.name())
            .field("max_version", &self.max_version)
            .finish()
    }
}

trait GetName {
    fn name(&self) -> &str;
}
impl GetName for &data::Enum {
    fn name(&self) -> &str {
        &self.name
    }
}
impl GetName for (Request, &data::Message) {
    fn name(&self) -> &str {
        &self.1.name
    }
}
impl GetName for (Event, &data::Message) {
    fn name(&self) -> &str {
        &self.1.name
    }
}

/// # Panics
/// Panics on invalid idents
fn ident(str: &str) -> Ident {
    Ident::new(str, Span::call_site())
}

fn doc<'a>(
    summary: &'a Option<String>,
    description: &'a Option<(String, String)>,
    style: AttrStyle,
) -> impl Iterator<Item = syn::Result<Attribute>> {
    use std::fmt::Write;
    fn fmt_docs(line: &str, buf: &mut String, style: AttrStyle) -> Result<Attribute> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(attr_doc("", style));
        }

        buf.clear();
        buf.reserve(line.len() + 1);

        *buf += " ";

        const PATTERN: &[char] = &['[', ']'];
        for next in line.split_inclusive(PATTERN) {
            let mut segment = next.chars();
            match segment.next_back() {
                Some(char) => {
                    if PATTERN.contains(&char) {
                        *buf += segment.as_str();
                        *buf += "\\";
                        buf.write_char(char).unwrap();
                    } else {
                        *buf += next;
                    }
                }
                None => todo!(),
            }
        }

        Ok(attr_doc(buf, style))
    }

    match (summary, description) {
        (None, None) => ["", "", "", "", ""],
        (None, Some((summary, description))) => ["", "", summary, "\n", description],
        (Some(summary), None) => [summary, "", "", "", ""],
        (Some(title), Some((summary, description))) => [title, "\n", summary, "\n", description],
    }
    .into_iter()
    .filter(|str| !str.is_empty())
    .flat_map(str::lines)
    .map({
        let mut buf = String::new();
        move |line| fmt_docs(line, &mut buf, style)
    })
}

fn attr_doc(msg: &str, style: AttrStyle) -> Attribute {
    Attribute {
        meta: MetaNameValue { path: ident("doc").into(), value: C(Literal::string(msg)).expr().0, eq_token: d() }
            .into(),
        style,

        bracket_token: d(),
        pound_token: d(),
    }
}

fn attr_list(path: Path, list: impl IntoIterator<Item = TokenStream>, style: AttrStyle) -> Attribute {
    Attribute {
        meta: MetaList {
            path,
            delimiter: MacroDelimiter::Paren(syn::token::Paren::default()),
            tokens: list
                .into_iter()
                .collect::<Punctuated<TokenStream, Token![,]>>()
                .into_token_stream(),
        }
        .into(),
        style,

        bracket_token: d(),
        pound_token: d(),
    }
}

fn attr_derive_iter<'a>(list: impl IntoIterator<Item = &'a str>) -> Attribute {
    attr_list(
        ident("derive").into(),
        list.into_iter().map(|name| ident(name).into_token_stream()),
        AttrStyle::Outer,
    )
}
