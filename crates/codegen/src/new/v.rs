use crate::new::{
    C, ItemContext, ProtocolStore, attr_derive_iter, attr_list,
    builders::{
        Builder, BuilderIntoInner, ExprBuilderExt, ExprCallBuilder, ImplItemFnBuilder, ItemImplBuilder, PathBuilder,
        PathSegmentBuilder, TypeBuilderExt,
    },
    d, display_err, doc, ident,
    iter_map_fn::IteratorExt,
};
use proc_macro2::{Delimiter, Group, Literal, Punct, Spacing, TokenStream, TokenTree};
use quote::{ToTokens, format_ident};
use std::{fmt::Debug, io::Write};
use syn::{
    AngleBracketedGenericArguments, Arm, AttrStyle, BinOp, Block, Expr, ExprPath, ExprTuple, Field, FieldValue, Fields,
    FieldsNamed, FnArg, GenericArgument, GenericParam, Generics, Ident, ImplItem, ImplItemConst, ImplItemFn,
    ImplItemType, Item, ItemEnum, ItemImpl, ItemMacro, ItemMod, ItemStruct, ItemUse, Lifetime, LifetimeParam, Lit,
    Macro, MacroDelimiter, Member, PatIdent, PatLit, PatType, Path, PathArguments, PathSegment, QSelf, Receiver,
    Result, ReturnType, Signature, Stmt, Token, Type, TypePath, TypeReference, TypeTuple, UseTree, Variant,
    punctuated::Punctuated,
};
use wayland_scanner_lib::protocol::{self as data, Arg, Entry, Interface, Message, Protocol, Type as ArgType};

pub fn main(mut w: impl Write, store: &mut ProtocolStore) -> Result<()> {
    let tokens = DefaultConfig { store }.protocols()?.into_token_stream();
    w.write_all(crate::new::fmt(tokens, true)?.as_bytes()).map_err(display_err)?;

    Ok(())
}

pub trait IntoIdent {
    fn into_ident(self) -> Ident;
}

impl IntoIdent for &str {
    fn into_ident(self) -> Ident {
        ident(self)
    }
}
impl IntoIdent for Ident {
    fn into_ident(self) -> Ident {
        self
    }
}

mod use_tree {
    use crate::new::{d, v::IntoIdent};
    use syn::{Token, UseGlob, UseGroup, UseTree, punctuated::Punctuated};

    pub fn p(ident: impl IntoIdent, tree: UseTree) -> UseTree {
        UseTree::Path(syn::UsePath { ident: ident.into_ident(), colon2_token: d(), tree: Box::new(tree) })
    }
    pub fn n(ident: impl IntoIdent) -> UseTree {
        UseTree::Name(syn::UseName { ident: ident.into_ident() })
    }
    pub fn g(items: impl IntoIterator<Item = UseTree>) -> UseTree {
        UseTree::Group(UseGroup { brace_token: d(), items: items.into_iter().collect() })
    }
    pub fn g_items(items: Punctuated<UseTree, Token![,]>) -> UseTree {
        UseTree::Group(UseGroup { brace_token: d(), items })
    }
    #[allow(dead_code)]
    pub fn glob() -> UseTree {
        UseTree::Glob(UseGlob { star_token: d() })
    }
}

pub struct DefaultConfig<'a> {
    pub store: &'a ProtocolStore,
}

impl<'a> CodegenInterface<'a> for DefaultConfig<'a> {
    fn store(&self) -> &'a ProtocolStore {
        self.store
    }
}
pub trait CodegenInterface<'store> {
    fn store(&self) -> &'store ProtocolStore;
    fn protocols(&mut self) -> Result<ItemMod> {
        Ok(ItemMod::builder()
            .vis_pub()
            .ident(ident("protocols"))
            .content(Some((
                d(),
                self.store()
                    .protocols
                    .iter()
                    .map(|protocol| self.protocol_mod(protocol).map(Item::Mod))
                    .collect::<Result<_>>()?,
            )))
            .0)
    }

    fn protocol_mod(&mut self, protocol: &Protocol) -> Result<ItemMod> {
        Ok(ItemMod::builder()
            .vis_pub()
            .attrs(
                [attr_list(
                    ident("allow").into(),
                    [Path::builder()
                        .segments(
                            ["clippy", "doc_lazy_continuation"]
                                .map(|name| PathSegment::builder().ident(ident(name)).0)
                                .into_iter()
                                .collect(),
                        )
                        .0
                        .to_token_stream()],
                    AttrStyle::Inner(d()),
                )]
                .to_vec(),
            )
            .ident(self.ident(&protocol.name))
            .content(Some((d(), self.protocol_mod_items(protocol)?)))
            .0)
    }
    fn protocol_mod_items(&mut self, protocol: &Protocol) -> Result<Vec<Item>> {
        protocol
            .interfaces
            .iter()
            .map(|iface| self.interface_mod(iface).map(Item::Mod))
            .collect::<Result<_>>()
    }

    fn interface_mod(&mut self, interface: &Interface) -> Result<ItemMod> {
        Ok(ItemMod::builder()
            .vis_pub()
            .ident(self.ident(&interface.name))
            .content(Some((d(), self.interface_mod_items(interface)?)))
            .0)
    }
    fn interface_mod_items(&mut self, iface: &Interface) -> Result<Vec<Item>> {
        Ok([]
            .into_iter()
            .chain([
                Item::Use(self.interface_imports(iface)?),
                Item::Struct(self.interface_struct(iface)?),
                Item::Impl(self.interface_impl(iface)?),
            ])
            .chain(
                match iface.enums.iter().any(|enum_| enum_.name == "error") {
                    true => Some(Item::Impl(self.interface_error(iface)?)),
                    false => None,
                },
            )
            .chain([
                Item::Mod(self.message_mod_event(iface)?),
                Item::Mod(self.message_mod_request(iface)?),
                Item::Mod(self.enum_mod(iface)?),
            ])
            .collect())
    }

    fn interface_imports(&mut self, iface: &Interface) -> Result<ItemUse> {
        use use_tree::*;

        let imports = match iface.enums.iter().any(|enum_| enum_.name == "error") {
            true => g([n("Interface"), n("InterfaceError")]),
            false => n("Interface"),
        };
        Ok(ItemUse::builder().tree(p("ecs_compositor_core", p("new", imports))).0)
    }
    fn interface_struct(&mut self, interface: &Interface) -> Result<ItemStruct> {
        Ok(ItemStruct::builder()
            .attrs(
                doc(&None, &interface.description, AttrStyle::Outer)
                    .chain(
                        [
                            attr_list(
                                ident("allow").into(),
                                [ident("non_camel_case_types").to_token_stream()],
                                AttrStyle::Outer,
                            ),
                            attr_derive_iter(["Clone", "Copy"]),
                        ]
                        .into_iter()
                        .map(Ok),
                    )
                    .collect::<Result<_>>()?,
            )
            .vis_pub()
            .ident(self.ident(&interface.name))
            .0)
    }
    fn interface_impl(&mut self, iface: &Interface) -> Result<ItemImpl> {
        Ok(ItemImpl::builder()
            .impl_trait(self.trait_interface(iface), self.type_interface(iface))
            .items(
                [
                    impl_item_const("NAME", type_ref_str(), Literal::string(&iface.name)),
                    impl_item_const(
                        "VERSION",
                        C(ident("u32")).ty().0,
                        Literal::u32_unsuffixed(iface.version),
                    ),
                    ImplItem::Const(
                        ImplItemConst::builder()
                            .ident(ident("DEFAULT"))
                            .ty(C(ident("Self")).ty().0)
                            .expr(Expr::Path(
                                ExprPath::builder().path(self.ident(&iface.name).into()).0,
                            ))
                            .0,
                    ),
                ]
                .to_vec(),
            )
            .0)
    }
    fn interface_error(&mut self, iface: &Interface) -> Result<ItemImpl> {
        Ok(ItemImpl::builder()
            .impl_trait(
                self.trait_interface_error(iface),
                self.type_interface(iface),
            )
            .items(
                [impl_item_type(
                    "Error",
                    path(["enumeration", "error"].map(path_segment))
                        .into_builder()
                        .type_path()
                        .into_type(),
                )]
                .to_vec(),
            )
            .0)
    }

    fn message_mod_event(&mut self, iface: &Interface) -> Result<ItemMod> {
        let dir = self.type_dir_event();
        let imports = self.message_imports(iface, &iface.events, "Event")?;
        Ok(ItemMod::builder()
            .vis_pub()
            .ident(ident("event"))
            .content(Some((
                d(),
                self.message_mod_items(iface, imports, &iface.events, dir)?,
            )))
            .0)
    }
    fn message_mod_request(&mut self, iface: &Interface) -> Result<ItemMod> {
        let dir = self.type_dir_request();
        let imports = self.message_imports(iface, &iface.requests, "Request")?;
        Ok(ItemMod::builder()
            .vis_pub()
            .ident(ident("request"))
            .content(Some((
                d(),
                self.message_mod_items(iface, imports, &iface.requests, dir)?,
            )))
            .0)
    }

    fn message_mod_items<'a>(
        &mut self,
        iface: &Interface,
        imports: Option<ItemUse>,
        messages: impl IntoIterator<Item = &'a Message>,
        direction: Type,
    ) -> Result<Vec<Item>> {
        [imports.map(|imports| Ok(Item::Use(imports)))]
            .into_iter()
            .flatten()
            .chain(
                messages
                    .into_iter()
                    .enumerate()
                    .map(|(opcode, msg)| {
                        syn::Result::Ok([
                            Item::Struct(self.message_struct(msg)?),
                            Item::Impl(self.message_impl(iface, msg, opcode.try_into().unwrap(), direction.clone())?),
                            Item::Impl(self.message_impl_encode(msg)?),
                            Item::Impl(self.message_impl_decode(msg)?),
                        ])
                    })
                    .iter_flat_map(iter_flatten_or_err()),
            )
            .collect()
    }
    fn message_imports(&mut self, iface: &Interface, messages: &[Message], direction: &str) -> Result<Option<ItemUse>> {
        use use_tree::*;
        let primitives = |items: Punctuated<UseTree, Token![,]>| {
            if !items.is_empty() {
                Some(p("ecs_compositor_core", p("new", g_items(items))))
            } else {
                None
            }
        };
        let interfaces = |items: Punctuated<UseTree, Token![,]>| {
            if !items.is_empty() {
                Some(p("super", p("super", p("super", g_items(items)))))
            } else {
                None
            }
        };
        let traits = match messages.is_empty() {
            true => [].as_slice(),
            false => ["Message", "Buf", "BufLen", "Error", "Encode", "Decode"].as_slice(),
        };

        let imports: Punctuated<UseTree, Token![,]> = [
            Some(&*iface.name).filter(|_| !messages.is_empty()).map(|name| {
                let ident = self.ident(name);
                p("super", n(ident))
            }),
            primitives(
                UsedArgTypes::find(messages)
                    .iter()
                    .chain(Some(direction).filter(|_| !messages.is_empty()).map(ident))
                    .chain(traits.iter().map(|str| ident(str)))
                    .map(n)
                    .collect(),
            ),
            interfaces(
                iter_used_interfaces(|| messages, self.store())
                    .map(|(_, proto, iface)| p(&*proto.name, p(&*iface.name, n(&*iface.name))))
                    .collect(),
            ),
        ]
        .into_iter()
        .flatten()
        .collect();

        Ok(match imports.is_empty() {
            true => None,
            false => Some(ItemUse::builder().tree(g_items(imports)).0),
        })
    }
    fn message_struct(&mut self, msg: &Message) -> Result<ItemStruct> {
        Ok(ItemStruct::builder()
            .attrs(
                doc(&None, &msg.description, AttrStyle::Outer)
                    .chain(
                        [attr_list(
                            ident("allow").into(),
                            [ident("nonstandard_style").to_token_stream()],
                            AttrStyle::Outer,
                        )]
                        .map(Ok),
                    )
                    .collect::<Result<_>>()?,
            )
            .vis_pub()
            .generics(
                Generics::builder()
                    .params(
                        [GenericParam::Lifetime(
                            LifetimeParam::builder().lifetime(Lifetime::builder().ident(ident("a")).0).0,
                        )]
                        .into_iter()
                        .filter(|_| self.message_struct_has_lifetime(&msg.args))
                        .collect(),
                    )
                    .0,
            )
            .ident(self.ident(&msg.name))
            .fields(Fields::Named(
                FieldsNamed::builder()
                    .named(msg.args.iter().map(|v| self.message_struct_field(v)).collect::<Result<_>>()?)
                    .0,
            ))
            .0)
    }

    fn message_struct_has_lifetime<'a>(&mut self, fields: impl IntoIterator<Item = &'a Arg>) -> bool {
        fields.into_iter().any(|arg| {
            use wayland_scanner_lib::protocol::Type::*;
            matches!(
                arg,
                Arg { typ: Array | String, .. } | Arg { typ: NewId, interface: None, .. }
            )
        })
    }

    fn message_arg_type(&mut self, arg: &Arg, static_lifetime: bool) -> Type {
        use wayland_scanner_lib::protocol::Type;
        match &arg.typ {
            typ @ (Type::Int | Type::Uint | Type::Fixed | Type::Fd) => {
                C(ident(match typ {
                    Type::Int => "int",
                    Type::Uint => "uint",
                    Type::Fixed => "fixed",
                    Type::Fd => "fd",
                    _ => unreachable!(),
                }))
                .ty()
                .0
            }

            typ @ (Type::NewId | Type::Object) if let Some(iface) = &arg.interface => TypePath::builder()
                .path(
                    PathSegment::builder()
                        .ident(ident(match typ {
                            Type::NewId => "newid",
                            Type::Object => "object",
                            _ => unreachable!(),
                        }))
                        .arguments(PathArguments::AngleBracketed(
                            AngleBracketedGenericArguments::builder()
                                .args([GenericArgument::Type(C(self.ident(iface)).ty().0)].into_iter().collect())
                                .0,
                        ))
                        .0
                        .into(),
                )
                .0
                .into(),
            Type::Object => TypePath::builder()
                .path(
                    PathSegment::builder()
                        .ident(ident("object"))
                        .arguments(PathArguments::AngleBracketed(
                            AngleBracketedGenericArguments::builder()
                                .args([GenericArgument::Type(type_tuple([]))].into_iter().collect())
                                .0,
                        ))
                        .0
                        .into(),
                )
                .0
                .into(),
            typ @ (Type::NewId | Type::Array | Type::String) => TypePath::builder()
                .path(
                    PathSegment::builder()
                        .ident(ident(match typ {
                            Type::NewId => "newid_dyn",
                            Type::String => "string",
                            Type::Array => "array",
                            _ => unreachable!(),
                        }))
                        .arguments(PathArguments::AngleBracketed(
                            AngleBracketedGenericArguments::builder()
                                .args(
                                    [GenericArgument::Lifetime(
                                        Lifetime::builder()
                                            .ident(ident(if static_lifetime { "static" } else { "a" }))
                                            .0,
                                    )]
                                    .into_iter()
                                    .collect(),
                                )
                                .0,
                        ))
                        .0
                        .into(),
                )
                .0
                .into(),

            Type::Destructor => unimplemented!(),
        }
    }

    fn message_struct_field(&mut self, arg: &Arg) -> Result<Field> {
        Ok(Field::builder()
            .attrs(doc(&arg.summary, &arg.description, AttrStyle::Outer).collect::<Result<_>>()?)
            .vis_pub()
            .ident(Some(self.ident(&arg.name)))
            .ty(self.message_arg_type(arg, false))
            .0)
    }
    fn message_impl_builder(&mut self, msg: &Message, explicit_lifetime: bool) -> ItemImplBuilder {
        ItemImpl::builder()
            .generics(
                Generics::builder()
                    .params(
                        [match explicit_lifetime {
                            true if self.message_struct_has_lifetime(&msg.args) => Some(GenericParam::Lifetime(
                                LifetimeParam::new(Lifetime::builder().ident(ident("a")).0),
                            )),
                            _ => None,
                        }]
                        .into_iter()
                        .flatten()
                        .collect(),
                    )
                    .0,
            )
            .self_ty(Box::new(self.message_impl_self_ty(msg, explicit_lifetime)))
    }
    fn message_impl_self_ty(&mut self, msg: &Message, explicit_lifetime: bool) -> Type {
        C(PathSegment::builder()
            .ident(self.ident(&msg.name))
            .arguments(match self.message_struct_has_lifetime(&msg.args) {
                false => PathArguments::None,
                true => PathArguments::AngleBracketed(
                    AngleBracketedGenericArguments::builder()
                        .args(
                            [GenericArgument::Lifetime(
                                Lifetime::builder()
                                    .ident(ident(match explicit_lifetime {
                                        true => "a",
                                        false => "_",
                                    }))
                                    .0,
                            )]
                            .into_iter()
                            .collect(),
                        )
                        .0,
                ),
            })
            .0)
        .ty()
        .0
    }

    fn message_impl(&mut self, iface: &Interface, msg: &Message, opcode: u16, direction: Type) -> Result<ItemImpl> {
        Ok(self
            .message_impl_builder(msg, false)
            .trait_(Some((None, self.trait_message(iface), d())))
            .items(
                [
                    impl_item_type("Interface", C(self.ident(&iface.name)).ty().0),
                    impl_item_type(
                        "Signature",
                        type_tuple(msg.args.iter().map(|arg| self.message_arg_type(arg, true))),
                    ),
                    impl_item_type("Direction", direction),
                    impl_item_const("NAME", type_ref_str(), Literal::string(&msg.name)),
                    impl_item_const(
                        "VERSION",
                        C(ident("u32")).ty().0,
                        Literal::u32_unsuffixed(msg.since),
                    ),
                    impl_item_const(
                        "OPCODE",
                        C(ident("u16")).ty().0,
                        Literal::u16_unsuffixed(opcode),
                    ),
                    impl_item_const(
                        "CTRL_LEN",
                        C(ident("usize")).ty().0,
                        Literal::usize_unsuffixed(
                            msg.args.iter().filter(|arg| matches!(arg.typ, data::Type::Fd,)).count(),
                        ),
                    ),
                ]
                .to_vec(),
            )
            .0)
    }
    fn message_impl_encode(&mut self, msg: &Message) -> Result<ItemImpl> {
        let qself = self.message_impl_self_ty(msg, false);
        Ok(self
            .message_impl_builder(msg, true)
            .trait_(Some((
                None,
                self.trait_encode(Type::Path(TypePath {
                    qself: Some(QSelf::builder().ty(Box::new(qself)).position(1).0),
                    path: Path::builder()
                        .segments(
                            ["Message", "Signature"]
                                .into_iter()
                                .map(|name| PathSegment::builder().ident(ident(name)).0)
                                .collect(),
                        )
                        .0,
                })),
                d(),
            )))
            .items(
                [
                    impl_item_type("Error", self.type_error(msg)),
                    fn_check_len(self)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        msg.args.iter().fold(
                                            expr_path(path(["BufLen", "default"].map(path_segment)))
                                                .into_builder()
                                                .expr_call()
                                                .0
                                                .into(),
                                            |left, arg| {
                                                left.into_builder()
                                                    .expr_binary(BinOp::Add(d()))
                                                    .right(
                                                        trait_call(
                                                            "Encode",
                                                            self.message_arg_type(arg, false),
                                                            "check_len",
                                                        )
                                                        .args(expr_args([segment("self")
                                                            .into_path()
                                                            .expr_path()
                                                            .expr_field()
                                                            .member(Member::Named(self.ident(&arg.name)))
                                                            .expr_ref()
                                                            .into_expr()]))
                                                        .into_expr_box(),
                                                    )
                                                    .0
                                                    .into()
                                            },
                                        ),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                    fn_encode(self, !msg.args.is_empty())
                        .block(
                            Block::builder()
                                .stmts(
                                    msg.args
                                        .iter()
                                        .map(|arg| {
                                            Stmt::Expr(
                                                trait_call("Encode", self.message_arg_type(arg, false), "encode")
                                                    .args(expr_args([
                                                        expr_ident("self")
                                                            .into_builder()
                                                            .expr_field()
                                                            .member(Member::Named(self.ident(&arg.name)))
                                                            .expr_ref()
                                                            .into_expr(),
                                                        expr_ident("buf"),
                                                    ]))
                                                    .expr_try()
                                                    .into_expr(),
                                                Some(d()),
                                            )
                                        })
                                        .chain([Stmt::Expr(
                                            segment("Ok")
                                                .into_path()
                                                .expr_path()
                                                .expr_call()
                                                .args([ExprTuple::builder().into_expr()].into_iter().collect())
                                                .into_expr(),
                                            None,
                                        )])
                                        .collect(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .into_iter()
                .collect(),
            )
            .0)
    }
    fn message_impl_decode(&mut self, msg: &Message) -> Result<ItemImpl> {
        Ok(self
            .message_impl_builder(msg, true)
            .trait_(Some((
                None,
                self.trait_decode(
                    Lifetime::builder().ident(ident("_")).0,
                    Type::Path(TypePath {
                        qself: Some(
                            QSelf::builder()
                                .ty(Box::new(segment("Self").into_path().type_path().0.into()))
                                .position(1)
                                .0,
                        ),
                        path: Path::builder()
                            .segments(
                                ["Message", "Signature"]
                                    .into_iter()
                                    .map(|name| PathSegment::builder().ident(ident(name)).0)
                                    .collect(),
                            )
                            .0,
                    }),
                ),
                d(),
            )))
            .items(
                [
                    impl_item_type("Error", self.type_error(msg)),
                    fn_decode(self, !msg.args.is_empty())
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        segment("Ok")
                                            .into_path()
                                            .expr_path()
                                            .expr_call()
                                            .args(
                                                [segment(self.ident(&msg.name))
                                                    .into_path()
                                                    .expr_struct()
                                                    .fields(
                                                        msg.args
                                                            .iter()
                                                            .map(|arg| {
                                                                FieldValue::builder()
                                                                    .member(Member::Named(self.ident(&arg.name)))
                                                                    .colon_token(Some(d()))
                                                                    .expr(
                                                                        trait_call(
                                                                            "Decode",
                                                                            self.message_arg_type(arg, false),
                                                                            "decode",
                                                                        )
                                                                        .args(expr_args([expr_ident("buf")]))
                                                                        .expr_try()
                                                                        .into_expr(),
                                                                    )
                                                                    .0
                                                            })
                                                            .collect(),
                                                    )
                                                    .into_expr()]
                                                .into_iter()
                                                .collect(),
                                            )
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }

    fn enum_mod(&mut self, iface: &Interface) -> Result<ItemMod> {
        Ok(ItemMod::builder()
            .vis_pub()
            .ident(ident("enumeration"))
            .content(Some((d(), self.enum_mod_items(iface)?)))
            .0)
    }
    fn enum_mod_items(&mut self, iface: &Interface) -> Result<Vec<Item>> {
        self.enum_mod_imports(iface)?
            .into_iter()
            .map(Item::Use)
            .map(Ok)
            .chain(
                iface
                    .enums
                    .iter()
                    .map(|enum_| {
                        Ok([
                            match enum_.bitfield {
                                false => Item::Enum(self.enum_variant(enum_)?),
                                true => Item::Macro(self.enum_bitfield(enum_)?),
                            },
                            match enum_.bitfield {
                                false => Item::Impl(
                                    self.enum_impl_encode(
                                        enum_,
                                        segment("self")
                                            .into_path()
                                            .expr_path()
                                            .expr_unary(syn::UnOp::Deref(d()))
                                            .expr_cast(segment("u32").into_path().type_path().into_type())
                                            .into_expr(),
                                    )?,
                                ),
                                true => Item::Impl(
                                    self.enum_impl_encode(
                                        enum_,
                                        segment("self")
                                            .into_path()
                                            .expr_path()
                                            .expr_method_call()
                                            .method(ident("bits"))
                                            .into_expr(),
                                    )?,
                                ),
                            },
                            Item::Impl(self.enum_impl_encode_uint(enum_)?),
                            match enum_.bitfield {
                                false => Item::Impl(self.enum_variant_impl_decode(enum_)?),
                                true => Item::Impl(self.enum_bitfield_impl_decode(enum_)?),
                            },
                            Item::Impl(self.enum_impl_decode_uint(enum_)?),
                        ])
                    })
                    .iter_flat_map(iter_flatten_or_err()),
            )
            .collect::<Result<_>>()
    }
    fn enum_mod_imports(&mut self, iface: &Interface) -> Result<Option<ItemUse>> {
        use use_tree::*;

        let ecs_compositor_core = || {
            p(
                "ecs_compositor_core",
                p(
                    "new",
                    g(["Encode", "Decode", "Error", "Buf", "BufLen", "uint"].map(n)),
                ),
            )
        };
        let tree = match (
            !iface.enums.is_empty(),
            iface.enums.iter().any(|enum_| enum_.bitfield),
        ) {
            (true, false) => (ecs_compositor_core)(),
            (true, true) => g([
                //
                (ecs_compositor_core)(),
                p("bitflags", n("bitflags")),
            ]),
            _ => return Ok(None),
        };

        Ok(Some(ItemUse::builder().tree(tree).0))
    }
    fn enum_variant(&mut self, enum_: &data::Enum) -> Result<ItemEnum> {
        Ok(ItemEnum::builder()
            .vis_pub()
            .attrs(
                doc(&None, &enum_.description, AttrStyle::Outer)
                    .chain(
                        [
                            attr_list(
                                ident("allow").into(),
                                [ident("non_camel_case_types").to_token_stream()],
                                AttrStyle::Outer,
                            ),
                            attr_derive_iter(["Clone", "Copy"]),
                            attr_list(
                                ident("repr").into(),
                                [ident("u32").into_token_stream()],
                                AttrStyle::Outer,
                            ),
                        ]
                        .into_iter()
                        .map(Ok),
                    )
                    .collect::<Result<_>>()?,
            )
            .ident(self.ident(&enum_.name))
            .variants(
                enum_
                    .entries
                    .iter()
                    .map(|entry| self.enum_variant_entry(entry))
                    .collect::<Result<_>>()?,
            )
            .0)
    }
    fn enum_variant_entry(&mut self, entry: &Entry) -> Result<Variant> {
        Ok(Variant::builder()
            .attrs(
                doc(&entry.summary, &entry.description, AttrStyle::Outer) //
                    .collect::<Result<_>>()?,
            )
            .ident(self.ident(&entry.name))
            .discriminant(Some((d(), C(Literal::u32_suffixed(entry.value)).expr().0)))
            .0)
    }
    fn enum_impl_encode(&mut self, enum_: &data::Enum, expr: Expr) -> Result<ItemImpl> {
        let signature = segment(self.ident(&enum_.name)).into_path().type_path().into_type();
        Ok(ItemImpl::builder()
            .trait_(Some((None, self.trait_encode(signature), d())))
            .self_ty(segment(self.ident(&enum_.name)).into_path().type_path().into_type_box())
            .items(
                [
                    impl_item_type(
                        "Error",
                        segment("Error").into_path().type_path().into_type(),
                    ),
                    fn_check_len(self)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        path(["BufLen", "with_data"].map(path_segment))
                                            .into_builder()
                                            .expr_path()
                                            .expr_call()
                                            .args(
                                                [PatLit::builder()
                                                    .lit(Lit::new(Literal::usize_unsuffixed(1)))
                                                    .into_expr()]
                                                .into_iter()
                                                .collect(),
                                            )
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                    fn_encode(self, true)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        trait_call("Encode", "uint", "encode")
                                            .args(
                                                [
                                                    segment("uint")
                                                        .into_path()
                                                        .expr_path()
                                                        .expr_call()
                                                        .args([expr].into_iter().collect())
                                                        .expr_ref()
                                                        .into_expr(),
                                                    segment("buf").into_path().expr_path().into_expr(),
                                                ]
                                                .into_iter()
                                                .collect(),
                                            )
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }
    fn enum_impl_encode_uint(&mut self, enum_: &data::Enum) -> Result<ItemImpl> {
        let signature = segment(self.ident(&enum_.name)).into_path().type_path().into_type();
        Ok(ItemImpl::builder()
            .trait_(Some((None, self.trait_encode(signature), d())))
            .self_ty(segment("uint").into_path().type_path().into_type_box())
            .items(
                [
                    impl_item_type("Error", "Error"),
                    fn_check_len(self)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        trait_call("Encode", "uint", "check_len")
                                            .args([expr_ident("self")].into_iter().collect())
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                    fn_encode(self, true)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        trait_call("Encode", "uint", "encode")
                                            .args([expr_ident("self"), expr_ident("buf")].into_iter().collect())
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }
    fn enum_variant_impl_decode(&mut self, enum_: &data::Enum) -> Result<ItemImpl> {
        let signature = segment(self.ident(&enum_.name)).into_path().type_path().into_type();
        Ok(ItemImpl::builder()
            .trait_(Some((
                None,
                self.trait_decode(Lifetime::builder().ident(ident("_")).0, signature),
                d(),
            )))
            .self_ty(segment(self.ident(&enum_.name)).into_path().type_path().into_type_box())
            .items(
                [
                    impl_item_type("Error", "Error"),
                    fn_decode(self, true)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        segment("uint") //
                                            .into_path()
                                            .type_path()
                                            .qualify_as()
                                            .position(1)
                                            .expr_path()
                                            .path(trait_call_path("Decode", "uint", "decode"))
                                            .expr_call()
                                            .args(expr_args([expr_ident("buf")]))
                                            .expr_try()
                                            .expr_field()
                                            .member(Member::Unnamed(0.into()))
                                            .expr_match()
                                            .arms(
                                                enum_
                                                    .entries
                                                    .iter()
                                                    .map(|entry| {
                                                        Arm::builder()
                                                            .pat(
                                                                PatLit::builder()
                                                                    .lit(Lit::new(Literal::u32_unsuffixed(entry.value)))
                                                                    .0
                                                                    .into(),
                                                            )
                                                            .body(
                                                                segment("Ok")
                                                                    .into_path()
                                                                    .expr_path()
                                                                    .expr_call()
                                                                    .args(expr_args([path([
                                                                        path_segment("Self"),
                                                                        path_segment(self.ident(&entry.name)),
                                                                    ])
                                                                    .into_builder()
                                                                    .expr_path()
                                                                    .into_expr()]))
                                                                    .into_expr_box(),
                                                            )
                                                            .0
                                                    })
                                                    .chain([Arm::builder()
                                                        .pat(PatIdent::builder().ident(ident("val")).0.into())
                                                        .body(
                                                            segment("Err")
                                                                .into_path()
                                                                .expr_path()
                                                                .expr_call()
                                                                .args(expr_args([path(
                                                                    ["Error", "InvalidEnum"].map(path_segment),
                                                                )
                                                                .into_builder()
                                                                .expr_struct()
                                                                .fields(
                                                                    [
                                                                        FieldValue::builder()
                                                                            .member(Member::Named(ident("name")))
                                                                            .colon_token(Some(d()))
                                                                            .expr(
                                                                                PatLit::builder()
                                                                                    .lit(Lit::new(Literal::string(
                                                                                        &enum_.name,
                                                                                    )))
                                                                                    .0
                                                                                    .into(),
                                                                            )
                                                                            .0,
                                                                        FieldValue::builder()
                                                                            .member(Member::Named(ident("val")))
                                                                            .expr(
                                                                                segment("val")
                                                                                    .into_path()
                                                                                    .expr_path()
                                                                                    .into_expr(),
                                                                            )
                                                                            .0,
                                                                    ]
                                                                    .into_iter()
                                                                    .collect(),
                                                                )
                                                                .into_expr()]))
                                                                .into_expr_box(),
                                                        )
                                                        .0])
                                                    .collect(),
                                            )
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }
    fn enum_bitfield_impl_decode(&mut self, enum_: &data::Enum) -> Result<ItemImpl> {
        let signature = segment(self.ident(&enum_.name)).into_path().type_path().into_type();
        Ok(ItemImpl::builder()
            .trait_(Some((
                None,
                self.trait_decode(Lifetime::builder().ident(ident("_")).0, signature),
                d(),
            )))
            .self_ty(segment(self.ident(&enum_.name)).into_path().type_path().into_type_box())
            .items(
                [
                    impl_item_type("Error", "Error"),
                    fn_decode(self, true)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        segment("Ok")
                                            .into_path()
                                            .expr_path()
                                            .expr_call()
                                            .args(expr_args([path(
                                                ["Self", "from_bits_retain"].map(path_segment),
                                            )
                                            .into_builder()
                                            .expr_path()
                                            .expr_call()
                                            .args(expr_args([segment("uint")
                                                .into_path()
                                                .type_path()
                                                .qualify_as()
                                                .position(1)
                                                .expr_path()
                                                .path(trait_call_path("Decode", "uint", "decode"))
                                                .expr_call()
                                                .args(expr_args([expr_ident("buf")]))
                                                .expr_try()
                                                .expr_field()
                                                .member(Member::Unnamed(0.into()))
                                                .into_expr()]))
                                            .into_expr()]))
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }
    fn enum_impl_decode_uint(&mut self, enum_: &data::Enum) -> Result<ItemImpl> {
        let signature = segment(self.ident(&enum_.name)).into_path().type_path().into_type();
        Ok(ItemImpl::builder()
            .trait_(Some((
                None,
                self.trait_decode(Lifetime::builder().ident(ident("_")).0, signature),
                d(),
            )))
            .self_ty(segment("uint").into_path().type_path().into_type_box())
            .items(
                [
                    impl_item_type("Error", "Error"),
                    fn_decode(self, true)
                        .block(
                            Block::builder()
                                .stmts(
                                    [Stmt::Expr(
                                        trait_call("Decode", "uint", "decode")
                                            .args(expr_args([expr_ident("buf")]))
                                            .into_expr(),
                                        None,
                                    )]
                                    .to_vec(),
                                )
                                .0,
                        )
                        .0
                        .into(),
                ]
                .to_vec(),
            )
            .0)
    }
    fn enum_bitfield(&mut self, enum_: &data::Enum) -> Result<ItemMacro> {
        Ok(segment("bitflags") //
            .into_path()
            .macro_call()
            .delimiter(MacroDelimiter::Brace(d()))
            .tokens({
                let mut tokens = TokenStream::new();

                {
                    let tokens = &mut tokens;

                    attr_list(
                        ident("allow").into(),
                        [ident("non_camel_case_types").to_token_stream()],
                        AttrStyle::Outer,
                    )
                    .to_tokens(tokens);
                    attr_derive_iter(["Clone", "Copy"]).to_tokens(tokens);

                    tokens.extend([
                        TokenTree::Ident(ident("pub")),
                        TokenTree::Ident(ident("struct")),
                        TokenTree::Ident(self.ident(&enum_.name)),
                        TokenTree::Punct(Punct::new(':', Spacing::Alone)),
                        TokenTree::Ident(ident("u32")),
                        TokenTree::Group(Group::new(Delimiter::Brace, {
                            let mut stream = TokenStream::new();
                            stream.extend(enum_.entries.iter().flat_map(|entry| {
                                [
                                    TokenTree::Ident(ident("const")),
                                    TokenTree::Ident(self.ident(&entry.name)),
                                    TokenTree::Punct(Punct::new('=', Spacing::Alone)),
                                    TokenTree::Literal(Literal::u32_unsuffixed(entry.value)),
                                    TokenTree::Punct(Punct::new(';', Spacing::Alone)),
                                ]
                            }));
                            stream
                        })),
                    ]);
                }

                tokens
            })
            .macro_item()
            .0)
    }

    fn ident(&mut self, name: &str) -> Ident {
        fn typ_name(name: &str) -> Ident {
            format_ident!(
                "{prefix}{name}",
                prefix = match () {
                    _ if is_numeric(name) => "_",
                    _ if is_keyword(name) => "_",
                    _ => "",
                }
            )
        }

        fn is_numeric(str: &str) -> bool {
            str.chars().next().unwrap().is_numeric()
        }

        fn is_keyword(str: &str) -> bool {
            matches!(str, "move")
        }

        typ_name(name)
    }

    fn trait_interface(&mut self, _iface: &Interface) -> Path {
        ident("Interface").into()
    }
    fn trait_interface_error(&mut self, _iface: &Interface) -> Path {
        ident("InterfaceError").into()
    }
    fn trait_message(&mut self, _iface: &Interface) -> Path {
        ident("Message").into()
    }
    fn trait_encode(&mut self, signature: Type) -> Path {
        PathSegment {
            ident: ident("Encode"),
            arguments: PathArguments::AngleBracketed(
                AngleBracketedGenericArguments::builder()
                    .args([GenericArgument::Type(signature)].into_iter().collect())
                    .0,
            ),
        }
        .into()
    }
    fn trait_decode(&mut self, lifetime: Lifetime, signature: Type) -> Path {
        PathSegment {
            ident: ident("Decode"),
            arguments: PathArguments::AngleBracketed(
                AngleBracketedGenericArguments::builder()
                    .args(
                        [
                            //
                            GenericArgument::Lifetime(lifetime),
                            GenericArgument::Type(signature),
                        ]
                        .into_iter()
                        .collect(),
                    )
                    .0,
            ),
        }
        .into()
    }

    fn type_interface(&mut self, iface: &Interface) -> Type {
        C(ident(&iface.name)).ty().0
    }
    fn type_buflen(&mut self) -> Type {
        C(ident("BufLen")).ty().0
    }
    fn type_error(&mut self, _msg: &Message) -> Type {
        C(ident("Error")).ty().0
    }
    fn type_dir_request(&mut self) -> Type {
        C(ident("Request")).ty().0
    }
    fn type_dir_event(&mut self) -> Type {
        C(ident("Event")).ty().0
    }
}

#[derive(Debug, Default)]
struct UsedArgTypes {
    int: bool,
    uint: bool,
    fixed: bool,
    string: bool,
    object: bool,
    newid: bool,
    newid_dyn: bool,
    array: bool,
    fd: bool,
}
impl UsedArgTypes {
    fn find<'a, I: IntoIterator<Item = &'a Message>>(messages: I) -> Self {
        let mut acc = Self::default();
        messages.into_iter().flat_map(|msg| &msg.args).find(|arg| {
            match arg.typ {
                ArgType::Int => acc.int = true,
                ArgType::Uint => acc.uint = true,
                ArgType::Fixed => acc.fixed = true,
                ArgType::String => acc.string = true,
                ArgType::Object => acc.object = true,
                ArgType::NewId if arg.interface.is_none() => acc.newid_dyn = true,
                ArgType::NewId => acc.newid = true,
                ArgType::Array => acc.array = true,
                ArgType::Fd => acc.fd = true,
                ArgType::Destructor => unreachable!(),
            };
            acc.int
                && acc.uint
                && acc.fixed
                && acc.string
                && acc.object
                && acc.newid
                && acc.newid_dyn
                && acc.array
                && acc.fd
        });
        acc
    }

    fn iter(&self) -> impl Iterator<Item = Ident> {
        [
            Some(ident("int")).filter(|_| self.int),
            Some(ident("uint")).filter(|_| self.uint),
            Some(ident("fixed")).filter(|_| self.fixed),
            Some(ident("string")).filter(|_| self.string),
            Some(ident("object")).filter(|_| self.object),
            Some(ident("newid")).filter(|_| self.newid),
            Some(ident("newid_dyn")).filter(|_| self.newid_dyn),
            Some(ident("array")).filter(|_| self.array),
            Some(ident("fd")).filter(|_| self.fd),
        ]
        .into_iter()
        .flatten()
    }
}

fn iter_used_interfaces<'a, 'store, F, I>(
    f: F,
    store: &ProtocolStore,
) -> impl Iterator<Item = ([usize; 2], &Protocol, &Interface)> + use<'_, F, I>
where
    F: Fn() -> I,
    I: IntoIterator<Item = &'a Message>,
{
    store.interfaces().filter(move |(_, _, iface)| {
        f().into_iter()
            .flat_map(|msg| &msg.args)
            .filter_map(|arg| arg.interface.as_deref())
            .any(|name| iface.name == name)
    })
}
#[allow(dead_code)]
fn iter_used_enums<'a, 'store, F, I>(f: F, store: &ProtocolStore) -> impl Iterator<Item = ItemContext<'_, &data::Enum>>
where
    F: Fn() -> I,
    I: IntoIterator<Item = &'a Message>,
{
    store.enums().filter(move |item_context| {
        f().into_iter()
            .flat_map(|msg| &msg.args)
            .filter_map(|arg| arg.interface.as_deref())
            .any(|name| item_context.item.name == name)
    })
}

pub(crate) fn expr_path(path: Path) -> Expr {
    ExprPath::builder().path(path).0.into()
}
pub(crate) fn path_segment(ident: impl IntoIdent) -> PathSegment {
    PathSegment::builder().ident(ident.into_ident()).0
}
pub(crate) fn segment(ident: impl IntoIdent) -> PathSegmentBuilder {
    PathSegment::builder().ident(ident.into_ident())
}
pub(crate) fn path(iter: impl IntoIterator<Item = PathSegment>) -> Path {
    Path::builder().segments(iter.into_iter().collect()).0
}
impl PathSegmentBuilder {
    pub fn into_path(self) -> PathBuilder {
        Path::builder().segments([self.into_inner()].into_iter().collect())
    }
}

fn fn_block_todo() -> Block {
    Block::builder()
        .stmts(
            [Stmt::Expr(
                Expr::Macro(
                    syn::ExprMacro::builder()
                        .mac(Macro::builder().path(segment("todo").into_path().0).0)
                        .0,
                ),
                None,
            )]
            .to_vec(),
        )
        .0
}

fn fn_check_len<'store, C: CodegenInterface<'store> + ?Sized>(s: &mut C) -> ImplItemFnBuilder {
    ImplItemFn::builder()
        .sig(
            Signature::builder()
                .ident(ident("check_len"))
                .inputs(
                    [FnArg::Receiver(
                        Receiver::builder()
                            .reference(Some((d(), None)))
                            .ty(Box::new(type_ref(C(ident("Self")).ty().0)))
                            .0,
                    )]
                    .into_iter()
                    .collect(),
                )
                .output(ReturnType::Type(d(), Box::new(s.type_buflen())))
                .0,
        )
        .block(fn_block_todo())
}
fn fn_encode<'store, C: CodegenInterface<'store> + ?Sized>(_s: &mut C, buf_used: bool) -> ImplItemFnBuilder {
    ImplItemFn::builder()
        .sig(
            Signature::builder()
                .ident(ident("encode"))
                .inputs(
                    [
                        FnArg::Receiver(
                            Receiver::builder()
                                .reference(Some((d(), None)))
                                .ty(Box::new(type_ref(C(ident("Self")).ty().0)))
                                .0,
                        ),
                        FnArg::Typed(
                            PatType::builder()
                                .pat(Box::new(
                                    segment(match buf_used {
                                        true => "buf",
                                        false => "_buf",
                                    })
                                    .into_path()
                                    .expr_path()
                                    .0
                                    .into(),
                                ))
                                .ty(segment("Buf")
                                    .into_path()
                                    .type_path()
                                    .type_reference()
                                    .mutability(Some(d()))
                                    .into_type_box())
                                .0,
                        ),
                    ]
                    .into_iter()
                    .collect(),
                )
                .output(ReturnType::Type(
                    d(),
                    segment("Result")
                        .arguments(PathArguments::AngleBracketed(
                            AngleBracketedGenericArguments::builder()
                                .args(
                                    [
                                        GenericArgument::Type(type_tuple([])),
                                        GenericArgument::Type(Type::Path(
                                            path(["Self", "Error"].map(path_segment)).into_builder().type_path().0,
                                        )),
                                    ]
                                    .into_iter()
                                    .collect(),
                                )
                                .0,
                        ))
                        .into_path()
                        .type_path()
                        .into_type_box(),
                ))
                .0,
        )
        .block(fn_block_todo())
}
fn fn_decode<'store, C: CodegenInterface<'store> + ?Sized>(_s: &mut C, buf_used: bool) -> ImplItemFnBuilder {
    ImplItemFn::builder()
        .sig(
            Signature::builder()
                .ident(ident("decode"))
                .inputs(
                    [FnArg::Typed(
                        PatType::builder()
                            .pat(Box::new(
                                segment(match buf_used {
                                    true => "buf",
                                    false => "_buf",
                                })
                                .into_path()
                                .expr_path()
                                .0
                                .into(),
                            ))
                            .ty(segment("Buf")
                                .into_path()
                                .type_path()
                                .type_reference()
                                .mutability(Some(d()))
                                .into_type_box())
                            .0,
                    )]
                    .into_iter()
                    .collect(),
                )
                .output(ReturnType::Type(
                    d(),
                    segment("Result")
                        .arguments(PathArguments::AngleBracketed(
                            AngleBracketedGenericArguments::builder()
                                .args(
                                    [
                                        GenericArgument::Type(Type::Path(segment("Self").into_path().type_path().0)),
                                        GenericArgument::Type(Type::Path(
                                            path(["Self", "Error"].map(path_segment)).into_builder().type_path().0,
                                        )),
                                    ]
                                    .into_iter()
                                    .collect(),
                                )
                                .0,
                        ))
                        .into_path()
                        .type_path()
                        .into_type_box(),
                ))
                .0,
        )
        .block(fn_block_todo())
}
fn impl_item_const(name: &str, ty: Type, val: Literal) -> ImplItem {
    ImplItem::Const(
        ImplItemConst::builder() //
            .ident(ident(name))
            .ty(ty)
            .expr(C(val).expr().0)
            .0,
    )
}
fn impl_item_type(name: &str, ty: impl IntoType) -> ImplItem {
    ImplItem::Type(
        ImplItemType::builder() //
            .ident(ident(name))
            .ty(ty.into_type())
            .0,
    )
}
trait IntoType {
    fn into_type(self) -> Type;
}
impl IntoType for &str {
    fn into_type(self) -> Type {
        segment(self).into_path().type_path().into_type()
    }
}
impl IntoType for Ident {
    fn into_type(self) -> Type {
        segment(self).into_path().type_path().into_type()
    }
}
impl IntoType for Type {
    fn into_type(self) -> Type {
        self
    }
}

fn trait_call_path(trait_: &str, arg: impl IntoType, method: &str) -> Path {
    path([
        segment(trait_)
            .arguments(PathArguments::AngleBracketed(
                AngleBracketedGenericArguments::builder()
                    .colon2_token(Some(d()))
                    .args([GenericArgument::Type(arg.into_type())].into_iter().collect())
                    .0,
            ))
            .0,
        path_segment(method),
    ])
}
fn trait_call(trait_: &str, arg: impl IntoType, method: &str) -> ExprCallBuilder {
    trait_call_path(trait_, arg, method).into_builder().expr_path().expr_call()
}
fn expr_args(iter: impl IntoIterator<Item = Expr>) -> Punctuated<Expr, syn::token::Comma> {
    iter.into_iter().collect()
}

fn type_ref(ty: Type) -> Type {
    TypeReference::builder().elem(Box::new(ty)).0.into()
}
fn type_ref_str() -> Type {
    {
        let ty = C(ident("str")).ty().0;
        TypeReference::builder()
            .lifetime(Some(Lifetime::builder().ident(ident("static")).0))
            .elem(Box::new(ty))
            .0
            .into()
    }
}
fn type_tuple(iter: impl IntoIterator<Item = Type>) -> Type {
    TypeTuple::builder().elems(iter.into_iter().collect()).0.into()
}
fn expr_ident(name: &str) -> Expr {
    segment(name).into_path().expr_path().into_expr()
}

fn iter_flatten_or_err<Iter, List, Item, Error>() -> impl FnMut(&mut Iter) -> Option<std::result::Result<Item, Error>>
where
    Iter: Iterator<Item = std::result::Result<List, Error>>,
    List: IntoIterator<Item = Item>,
{
    let mut iter = None;
    move |v| loop {
        break match &mut iter {
            None => match v.next() {
                Some(Ok(items)) => {
                    iter = Some(items.into_iter());
                    continue;
                }
                Some(Err(err)) => Some(Err(err)),
                None => None,
            },
            Some(it) => match it.next() {
                Some(item) => Some(Ok(item)),
                None => {
                    iter = None;
                    continue;
                }
            },
        };
    }
}
