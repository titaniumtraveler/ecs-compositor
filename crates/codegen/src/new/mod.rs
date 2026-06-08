use proc_macro2::{Literal, Span, TokenStream};
use quote::ToTokens;
use std::{fmt::Display, fs::File, io::Write};
use syn::{
    AngleBracketedGenericArguments, AttrStyle, Attribute, ConstParam, Expr, Fields, GenericArgument, GenericParam,
    Generics, Ident, ImplItem, ItemEnum, ItemImpl, Lit, MacroDelimiter, MetaList, MetaNameValue, Path, PathArguments,
    PathSegment, Result, Token, Type, TypePath, Variant, Visibility, WhereClause, punctuated::Punctuated,
};
use wayland_scanner_lib::protocol as data;

use crate::new::builders::Builder;

pub use self::protocols::Protocols as ProtocolStore;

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

fn write(f: &mut File, tokens: impl ToTokens) -> Result<()> {
    f.write_all(fmt(tokens, true)?.as_bytes()).map_err(display_err)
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
impl C<Expr> {
    fn const_arg(self) -> C<GenericArgument> {
        self.map(GenericArgument::Const)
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

impl C<Path> {
    fn ty(self) -> C<Type> {
        C(TypePath { qself: None, path: self.0 }.into())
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

impl<'a, T> ItemContext<'a, T> {
    fn assert_version(&self, since: &u16) {
        assert!(*since <= self.max_version)
    }

    fn matcher(&'a self) -> ItemMatcher<'a, T> {
        ItemMatcher { cx: self, proto: None, iface: None, item: None }
    }
}

struct ItemMatcher<'a, T> {
    cx: &'a ItemContext<'a, T>,
    proto: Option<&'a str>,
    iface: Option<&'a str>,
    item: Option<&'a str>,
}

impl<'a, T: GetName> ItemMatcher<'a, T> {
    fn proto(mut self, proto: &'a str) -> Self {
        self.proto = Some(proto);
        self
    }
    fn iface(mut self, iface: &'a str) -> Self {
        self.iface = Some(iface);
        self
    }
    fn item(mut self, item: &'a str) -> Self {
        self.item = Some(item);
        self
    }

    fn check(self) -> bool {
        [self.proto, self.iface, self.item]
            .into_iter()
            .zip([&self.cx.proto.name, &self.cx.iface.name, self.cx.item.name()])
            .all(|(expected, actual)| match expected {
                None => true,
                Some(expected) => expected == actual,
            })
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

impl ItemContext<'_, &data::Enum> {
    fn enum_item(&self) -> Result<ItemEnum> {
        let data::Enum { name, since, description, entries, bitfield } = &self.item;
        assert!(!bitfield);
        self.assert_version(since);

        Ok(ItemEnum {
            attrs: doc(&None, description, AttrStyle::Outer)
                .chain([attr_repr_u32(), attr_derive_iter(["Clone", "Copy"])].into_iter().map(Ok))
                .collect::<Result<_>>()?,
            vis: Visibility::Public(Default::default()),
            ident: self.ident()?,
            generics: generics([generic_param_version(None)], None),
            variants: entries
                .iter()
                .filter(|v| v.since <= self.max_version)
                .map(|v| self.enum_item_variant(v))
                .collect::<Result<_>>()?,

            enum_token: d(),
            brace_token: d(),
        })
    }

    fn enum_item_variant(
        &self,
        data::Entry { name, value, since, summary, description }: &data::Entry,
    ) -> Result<Variant> {
        self.assert_version(since);
        Ok(Variant {
            attrs: doc(summary, description, AttrStyle::Outer).collect::<Result<_>>()?,
            ident: syn::parse_str(name)?,
            fields: Fields::Unit,
            discriminant: self.enum_item_variant_discriminant(Literal::u32_suffixed(*value)),
        })
    }

    fn enum_item_variant_discriminant(&self, literal: Literal) -> Option<(syn::token::Eq, Expr)> {
        Some((Default::default(), C(literal).expr().0))
    }

    fn ident(&self) -> Result<Ident> {
        syn::parse_str(self.item.name())
    }

    fn self_ty(&self, version: u16) -> Result<Type> {
        Ok(C(PathSegment {
            //
            ident: self.ident()?,
            arguments: generic_arglist_angle(
                [C(Literal::u16_unsuffixed(version)).expr().map(GenericArgument::Const).0],
                false,
            ),
        })
        .ty()
        .0)
    }

    fn enum_impl_encode(&self, version: u16) -> Result<ItemImpl> {
        Ok(ItemImpl {
            attrs: Vec::new(),
            defaultness: None,
            unsafety: None,
            generics: d(),

            trait_: Some((
                None,
                PathSegment {
                    ident: ident("Encode"),
                    arguments: generic_arglist_angle(
                        [C(PathSegment {
                            ident: ident("uint"),
                            arguments: generic_arglist_angle(
                                [C(self.self_ty(version)?).map(GenericArgument::Type).0],
                                false,
                            ),
                        })
                        .ty()
                        .map(GenericArgument::Type)
                        .0],
                        false,
                    ),
                }
                .into(),
                d(),
            )),
            self_ty: Box::new(self.self_ty(version)?),
            items: Vec::new(),

            impl_token: d(),
            brace_token: d(),
        })
    }
    fn enum_impl_decode(&self) -> Result<ImplItem> {
        todo!()
    }
}

/// # Panics
/// Panics on invalid idents
fn ident(str: &str) -> Ident {
    Ident::new(str, Span::call_site())
}

fn generics(params: impl IntoIterator<Item = GenericParam>, where_clause: Option<WhereClause>) -> Generics {
    Generics {
        //
        params: params.into_iter().collect(),
        where_clause,

        lt_token: d(),
        gt_token: d(),
    }
}

fn generic_param_version(default: Option<u16>) -> GenericParam {
    let ident = syn::parse_str("VERSION").expect("static ident should never error");
    let ty = C(syn::parse_str::<Ident>("u16").expect("static ident should never error"))
        .to::<Path>()
        .map(|path| TypePath { qself: None, path })
        .0
        .into();

    ConstParam {
        ident,
        attrs: d(),
        ty,
        default: default.map(|val| C(Literal::u16_suffixed(val)).expr().0),

        eq_token: d(),
        colon_token: d(),
        const_token: d(),
    }
    .into()
}

fn generic_arglist_angle(list: impl IntoIterator<Item = GenericArgument>, with_leading_colon: bool) -> PathArguments {
    PathArguments::AngleBracketed(AngleBracketedGenericArguments {
        args: list.into_iter().collect(),

        colon2_token: match with_leading_colon {
            true => Some(d()),
            false => None,
        },
        lt_token: d(),
        gt_token: d(),
    })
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

fn attr_repr_u32() -> Attribute {
    attr_list(
        ident("repr").into(),
        [ident("u32").into_token_stream()],
        AttrStyle::Outer,
    )
}

fn attr_derive_iter<'a>(list: impl IntoIterator<Item = &'a str>) -> Attribute {
    attr_list(
        ident("derive").into(),
        list.into_iter().map(|name| ident(name).into_token_stream()),
        AttrStyle::Outer,
    )
}
