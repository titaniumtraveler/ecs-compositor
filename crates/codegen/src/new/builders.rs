use crate::new::{
    C, d, ident,
    v::{expr_path, path, path_segment},
};
use proc_macro2::{Literal, Span, TokenStream};
use syn::{
    Abi, AngleBracketedGenericArguments, Arm, AttrStyle, Attribute, BinOp, Block, Expr, ExprBinary, ExprCall, ExprCast,
    ExprField, ExprMatch, ExprMethodCall, ExprPath, ExprReference, ExprStruct, ExprTry, ExprTuple, ExprUnary, Field,
    FieldMutability, FieldValue, Fields, FieldsNamed, FnArg, GenericArgument, GenericParam, Generics, Ident, ImplItem,
    ImplItemConst, ImplItemFn, ImplItemType, Item, ItemEnum, ItemImpl, ItemMacro, ItemMod, ItemStruct, ItemUse,
    Lifetime, LifetimeParam, Lit, LitStr, Macro, MacroDelimiter, Member, Meta, MetaList, Pat, PatIdent, PatLit,
    PatMacro, PatReference, PatType, Path, PathArguments, PathSegment, QSelf, Receiver, ReturnType, Signature, Stmt,
    Token, Type, TypeInfer, TypePath, TypeReference, TypeTuple, UnOp, UseGroup, UseTree, Variadic, Variant, Visibility,
    WhereClause, punctuated::Punctuated,
};

pub trait Builder {
    type Builder: Default;
    fn into_builder(self) -> Self::Builder;
    fn builder() -> Self::Builder {
        Self::Builder::default()
    }
}
pub trait BuilderIntoInner {
    type Inner;
    fn into_inner(self) -> Self::Inner;
}

macro_rules! builder {
    (  $self:ident: $builder:ident;
    $( $field:ident: $type:ty = $default:expr, )*
    ) => {
        pub struct $builder(pub $self);
        impl Default for $builder {
            fn default() -> Self {
                Self($self { $($field: $default,)* })
            }
        }

        impl Builder for $self {
            type Builder = $builder;
            fn into_builder(self) -> Self::Builder {
                $builder(self)
            }
        }

        impl BuilderIntoInner for $builder {
            type Inner = $self;
            fn into_inner(self) -> Self::Inner {
                self.0
            }
        }


        impl $builder {
        $(
            pub fn $field(mut self, $field: $type) -> Self {
                self.0.$field = $field;
                self
            }
        )*
        }
    };
}

fn missing() -> Ident {
    ident("__MISSING__")
}
fn expr_missing() -> Expr {
    expr_path(path([path_segment(missing())]))
}
fn expr_missing_box() -> Box<Expr> {
    Box::new(expr_missing())
}

builder! {
    Generics: GenericsBuilder;
    lt_token:     Option<Token![<]>                   = None,
    params:       Punctuated<GenericParam, Token![,]> = Default::default(),
    gt_token:     Option<Token![>]>                   = None,
    where_clause: Option<WhereClause>                 = None,
}

builder! {
    ItemImpl: ItemImplBuilder;
     attrs:       Vec<Attribute>                                 = d(),
     defaultness: Option<Token![default]>                        = None,
     unsafety:    Option<Token![unsafe]>                         = None,
     impl_token:  Token![impl]                                   = d(),
     generics:    Generics                                       = d(),
     trait_:      Option<(Option<Token![!]>, Path, Token![for])> = None,
     self_ty:     Box<Type>                                      = Box::new(C(missing()).ty().0),
     brace_token: syn::token::Brace                              = d(),
     items:       Vec<ImplItem>                                  = Vec::new(),
}

pub struct Impl {
    pub trait_: Path,
    pub for_: Type,
}

impl ItemImplBuilder {
    pub fn impl_trait(self, trait_: Path, for_: Type) -> Self {
        self //
            .trait_(Some((None, trait_, d())))
            .self_ty(Box::new(for_))
    }
}

builder! {
    ImplItemConst: ImplItemConstBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    defaultness: Option<Token![default]> = None,
    const_token: Token![const] = d(),
    ident: Ident = ident("NAME"),
    generics: Generics = d(),
    colon_token: Token![:] = d(),
    ty: Type = C(missing()).ty().0,
    eq_token: Token![=] = d(),
    expr: Expr = C(Literal::string("__MISSING__")).expr().0,
    semi_token: Token![;] = d(),
}

builder! {
    ItemStruct: ItemStructBuilder;
    attrs: Vec<Attribute> = Vec::new(),
    vis: Visibility = Visibility::Inherited,
    struct_token: Token![struct] = d(),
    ident: Ident = missing(),
    generics: Generics = d(),
    fields: Fields = Fields::Unit,
    semi_token: Option<Token![;]> = None,
}
impl ItemStructBuilder {
    pub fn vis_pub(self) -> Self {
        self.vis(Visibility::Public(d()))
    }
}

builder! {
    Field: FieldBuilder;
    mutability: FieldMutability    = FieldMutability::None,
    attrs: Vec<Attribute>          = d(),
    vis: Visibility                = Visibility::Inherited,
    ident: Option<Ident>           = Some(missing()),
    colon_token: Option<Token![:]> = Some(d()),
    ty: Type                       = C(missing()).ty().0,
}
impl FieldBuilder {
    pub fn vis_pub(self) -> Self {
        self.vis(Visibility::Public(d()))
    }
}

builder! {
    AngleBracketedGenericArguments: AngleBracketedGenericArgumentsBuilder;
    colon2_token: Option<Token![::]> = None,
    args: Punctuated<GenericArgument, Token![,]> = d(),
    lt_token: Token![<] = d(),
    gt_token: Token![>] = d(),
}

builder! {
    TypePath: TypePathBuilder;
    qself: Option<QSelf> = None,
    path: Path = missing().into(),
}

builder! {
    PathSegment: PathSegmentBuilder;
    ident: Ident = missing(),
    arguments: PathArguments = PathArguments::None,
}

builder! {
    Lifetime: LifetimeBuilder;
    apostrophe: Span  = Span::call_site(),
    ident:      Ident = missing(),
}
impl LifetimeBuilder {
    pub fn into_generic(self) -> GenericArgument {
        GenericArgument::Lifetime(self.0)
    }
}

builder! {
    TypeTuple: TypeTupleBuilder;
    paren_token: syn::token::Paren = d(),
    elems: Punctuated<Type, Token![,]> = d(),
}

builder! {
    LifetimeParam: LifetimeParamBuilder;
    attrs: Vec<Attribute> = d(),
    lifetime: Lifetime = Lifetime::builder().ident(missing()).0,
    colon_token: Option<Token![:]> = None,
    bounds: Punctuated<Lifetime, Token![+]> = d(),
}

builder! {
    ItemEnum: ItemEnumBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    enum_token: Token![enum] = d(),
    ident: Ident = missing(),
    generics: Generics = d(),
    brace_token: syn::token::Brace = d(),
    variants: Punctuated<Variant, Token![,]> = d(),
}
impl ItemEnumBuilder {
    pub fn vis_pub(self) -> Self {
        self.vis(Visibility::Public(d()))
    }
}
builder! {
    Variant: VariantBuilder;
    attrs: Vec<Attribute> = d(),
    ident: Ident = missing(),
    fields: Fields = Fields::Unit,
    discriminant: Option<(Token![=], Expr)> = None,
}

builder! {
    ImplItemType: ImplItemTypeBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    defaultness: Option<Token![default]> = None,
    type_token: Token![type] = d(),
    ident: Ident = missing(),
    generics: Generics = d(),
    eq_token: Token![=] = d(),
    ty: Type = C(missing()).ty().0,
    semi_token: Token![;] = d(),
}

builder! {
    Path: PathBuilder;
    leading_colon: Option<Token![::]> = None,
    segments: Punctuated<PathSegment, Token![::]> = Punctuated::new(),
}
impl PathBuilder {
    pub fn expr_path(self) -> <ExprPath as Builder>::Builder {
        ExprPath::builder().path(self.0)
    }
    pub fn expr_struct(self) -> <ExprStruct as Builder>::Builder {
        ExprStruct::builder().path(self.0)
    }
    pub fn type_path(self) -> <TypePath as Builder>::Builder {
        TypePath::builder().path(self.0)
    }
    pub fn into_type(self) -> Type {
        self.type_path().into_type()
    }
    pub fn macro_call(self) -> <Macro as Builder>::Builder {
        Macro::builder().path(self.0)
    }
}

builder! {
    ItemMacro: ItemMacroBuilder;
    attrs: Vec<Attribute> = d(),
    ident: Option<Ident> = None,
    mac: Macro = Macro::builder().0,
    semi_token: Option<Token![;]> = None,
}
impl MacroBuilder {
    pub fn macro_item(self) -> ItemMacroBuilder {
        ItemMacro::builder().mac(self.0)
    }
}

builder! {
    FieldValue: FieldValueBuilder;
    attrs: Vec<Attribute> = d(),
    member: Member = Member::Named(missing()),
    colon_token: Option<Token![:]> = None,
    expr: Expr = expr_missing(),
}
builder! {
    TypeReference: TypeReferenceBuilder;
    and_token: Token![&] = d(),
    lifetime: Option<Lifetime> = None,
    mutability: Option<Token![mut]> = None,
    elem: Box<Type> = Box::new(C(missing()).ty().0),
}
builder! {
    Attribute: AttributeBuilder;
    pound_token:   Token![#] = d(),
    style:         AttrStyle = AttrStyle::Outer,
    bracket_token: syn::token::Bracket = d(),
    meta:          Meta = Meta::Path(missing().into()),
}
builder! {
     MetaList: MetaListBuilder;
     path: Path = missing().into(),
     delimiter: MacroDelimiter = MacroDelimiter::Bracket(d()),
     tokens: TokenStream = TokenStream::new(),
}
builder! {
    ItemUse: ItemUseBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    use_token: Token![use] = d(),
    leading_colon: Option<Token![::]> = None,
    tree: UseTree = UseTree::Group(UseGroup::builder().0),
    semi_token: Token![;] = d(),
}
builder! {
    UseGroup: UseGroupBuilder;
    brace_token: syn::token::Brace              = d(),
    items:       Punctuated<UseTree, Token![,]> = d(),
}
builder! {
    ExprStruct: ExprStructBuilder;
    attrs: Vec<Attribute> = d(),
    qself: Option<QSelf> = None,
    path: Path = C(missing()).path().0,
    brace_token: syn::token::Brace = d(),
    fields: Punctuated<FieldValue, Token![,]> = d(),
    dot2_token: Option<Token![..]> = None,
    rest: Option<Box<Expr>> = None,
}
builder! {
    ExprCast: ExprCastBuilder;
    attrs: Vec<Attribute> = d(),
    expr: Box<Expr> = expr_missing_box(),
    as_token: Token![as] = d(),
    ty: Box<Type> = Box::new(C(ident("__MISSING__")).ty().0),
}
builder! {
    ExprPath: ExprPathBuilder;
    attrs: Vec<Attribute> = d(),
    qself: Option<QSelf> = None,
    path: Path = missing().into(),
}
builder! {
    ExprTuple: ExprTupleBuilder;
    attrs: Vec<Attribute> = d(),
    paren_token: syn::token::Paren = d(),
    elems: Punctuated<Expr, Token![,]> = d(),
}
builder! {
    ItemMod: ItemModBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    unsafety: Option<Token![unsafe]> = None,
    mod_token: Token![mod] = d(),
    ident: Ident = missing(),
    content: Option<(syn::token::Brace, Vec<Item>)> = None,
    semi: Option<Token![;]> = None,
}
impl ItemModBuilder {
    pub fn vis_pub(self) -> Self {
        self.vis(Visibility::Public(d()))
    }
}
builder! {
    FieldsNamed: FieldsNamedBuilder;
    brace_token: syn::token::Brace = d(),
    named: Punctuated<Field, Token![,]> = d(),
}
builder! {
    QSelf: QSelfBuilder;
    lt_token: Token![<] = d(),
    ty: Box<Type> = Box::new(C(missing()).ty().0),
    position: usize = 0,
    as_token: Option<Token![as]> = None,
    gt_token: Token![>] = d(),
}
impl QSelfBuilder {
    pub fn type_path(self) -> TypePathBuilder {
        TypePath::builder().qself(Some(self.0))
    }
    pub fn expr_path(self) -> ExprPathBuilder {
        ExprPath::builder().qself(Some(self.0))
    }
}
builder! {
    Arm: ArmBuilder;
    attrs: Vec<Attribute> = d(),
    pat: Pat = Pat::Ident(PatIdent::builder().0),
    guard: Option<(Token![if], Box<Expr>)> = None,
    fat_arrow_token: Token![=>] = d(),
    body: Box<Expr> = expr_missing_box(),
    comma: Option<Token![,]> = Some(d()),
}
builder! {
    PatIdent: PatIdentBuilder;
    attrs: Vec<Attribute> = d(),
    by_ref: Option<Token![ref]> = None,
    mutability: Option<Token![mut]> = None,
    ident: Ident = missing(),
    subpat: Option<(Token![@], Box<Pat>)> = None,
}
builder! {
    ImplItemFn: ImplItemFnBuilder;
    attrs: Vec<Attribute> = d(),
    vis: Visibility = Visibility::Inherited,
    defaultness: Option<Token![default]> = None,
    sig: Signature = Signature::builder().0,
    block: Block = Block::builder().0,
}
builder! {
    Signature: SignatureBuilder;
    constness: Option<Token![const]> = None,
    asyncness: Option<Token![async]> = None,
    unsafety: Option<Token![unsafe]> = None,
    abi: Option<Abi> = None,
    fn_token: Token![fn] = d(),
    ident: Ident = missing(),
    generics: Generics = Generics::builder().0,
    paren_token: syn::token::Paren = d(),
    inputs: Punctuated<FnArg, Token![,]> = d(),
    variadic: Option<Variadic> = None,
    output: ReturnType = ReturnType::Default,
}
builder! {
    Block: BlockBuilder;
    brace_token: syn::token::Brace = d(),
    stmts: Vec<Stmt> = d(),
}
builder! {
    Receiver: ReceiverBuilder;
    attrs:       Vec<Attribute>                        = d(),
    reference:   Option<(Token![&], Option<Lifetime>)> = d(),
    mutability:  Option<Token![mut]>                   = d(),
    self_token:  Token![self]                          = d(),
    colon_token: Option<Token![:]>                     = d(),
    ty:          Box<Type>                             = Box::new(C(missing()).ty().0),
}

builder! {
    ExprCall: ExprCallBuilder;
    attrs: Vec<Attribute> = d(),
    func: Box<Expr> = expr_missing_box(),
    paren_token: syn::token::Paren = d(),
    args: Punctuated<Expr, Token![,]> = d(),
}
builder! {
    ExprField: ExprFieldBuilder;
    attrs: Vec<Attribute> = d(),
    base: Box<Expr> = expr_missing_box(),
    dot_token: Token![.] = d(),
    member: Member = Member::Named(missing()),
}
builder! {
    ExprMethodCall: ExprMethodCallBuilder;
    attrs:       Vec<Attribute>                         = d(),
    receiver:    Box<Expr>                              = expr_missing_box(),
    dot_token:   Token![.]                              = d(),
    method:      Ident                                  = missing(),
    turbofish:   Option<AngleBracketedGenericArguments> = None,
    paren_token: syn::token::Paren                      = d(),
    args:        Punctuated<Expr, Token![,]>            = d(),
}
builder! {
    ExprBinary: ExprBinaryBuilder;
    attrs: Vec<Attribute> = d(),
    left: Box<Expr> = expr_missing_box(),
    op: BinOp = BinOp::Add(d()),
    right: Box<Expr> = expr_missing_box(),
}
builder! {
    ExprUnary: ExprUnaryBinaryBuilder;
    attrs: Vec<Attribute> = d(),
    op: UnOp = UnOp::Deref(d()),
    expr: Box<Expr> = expr_missing_box(),
}
builder! {
    ExprReference: ExprReferenceBuilder;
    attrs: Vec<Attribute> = d(),
    and_token: Token![&] = d(),
    mutability: Option<Token![mut]> = d(),
    expr: Box<Expr> = expr_missing_box(),
}
builder! {
    ExprMatch: ExprMatchBuilder;
    attrs: Vec<Attribute> = d(),
    match_token: Token![match] = d(),
    expr: Box<Expr> = expr_missing_box(),
    brace_token: syn::token::Brace = d(),
    arms: Vec<Arm> = Vec::new(),
}
builder! {
    ExprTry: ExprTryBuilder;
    attrs: Vec<Attribute> = d(),
    question_token: Token![?] = d(),
    expr: Box<Expr> = expr_missing_box(),
}
builder! {
    PatType: PatTypeBuilder;
    attrs: Vec<Attribute> = d(),
    pat: Box<Pat> = Box::new(ExprPath::builder().0.into()),
    colon_token: Token![:] = d(),
    ty: Box<Type> = Box::new(C(missing()).ty().0),
}
builder! {
    PatReference: PatReferenceBuilder;
    attrs: Vec<Attribute> = d(),
    and_token: Token![&] = d(),
    mutability: Option<Token![mut]> = None,
    pat: Box<Pat> = Box::new(Pat::Path(ExprPath::builder().path(C(missing()).path().0).0)),
}

pub struct ExprBuilder(pub Expr);
impl Default for ExprBuilder {
    fn default() -> Self {
        Self(expr_missing())
    }
}
impl From<ExprBuilder> for Expr {
    fn from(ExprBuilder(val): ExprBuilder) -> Self {
        val
    }
}
impl Builder for Expr {
    type Builder = ExprBuilder;
    fn into_builder(self) -> Self::Builder {
        ExprBuilder(self)
    }
}
impl BuilderIntoInner for ExprBuilder {
    type Inner = Expr;
    fn into_inner(self) -> Self::Inner {
        self.0
    }
}
pub trait ExprBuilderExt: BuilderIntoInner + Sized
where
    Expr: From<<Self as BuilderIntoInner>::Inner>,
{
    fn into_expr(self) -> Expr {
        Expr::from(self.into_inner())
    }
    fn into_expr_box(self) -> Box<Expr> {
        Box::new(self.into_expr())
    }

    fn expr_call(self) -> <ExprCall as Builder>::Builder {
        ExprCall::builder().func(self.into_expr_box())
    }
    fn expr_field(self) -> <ExprField as Builder>::Builder {
        ExprField::builder().base(self.into_expr_box())
    }
    fn expr_method_call(self) -> <ExprMethodCall as Builder>::Builder {
        ExprMethodCall::builder().receiver(self.into_expr_box())
    }
    fn expr_ref(self) -> <ExprReference as Builder>::Builder {
        ExprReference::builder().expr(self.into_expr_box())
    }
    fn expr_unary(self, op: UnOp) -> <ExprUnary as Builder>::Builder {
        ExprUnary::builder().expr(self.into_expr_box()).op(op)
    }
    fn expr_cast(self, into: Type) -> <ExprCast as Builder>::Builder {
        ExprCast::builder().expr(self.into_expr_box()).ty(Box::new(into))
    }
    fn expr_binary(self, op: BinOp) -> <ExprBinary as Builder>::Builder {
        ExprBinary::builder().left(self.into_expr_box()).op(op)
    }
    fn expr_try(self) -> <ExprTry as Builder>::Builder {
        ExprTry::builder().expr(self.into_expr_box())
    }
    fn expr_match(self) -> <ExprMatch as Builder>::Builder {
        ExprMatch::builder().expr(self.into_expr_box())
    }
}
impl<B> ExprBuilderExt for B
where
    Expr: From<<B as BuilderIntoInner>::Inner>,
    B: BuilderIntoInner,
{
}

pub struct TypeBuilder(pub Type);
impl Default for TypeBuilder {
    fn default() -> Self {
        Self(C(missing()).ty().0)
    }
}
impl From<TypeBuilder> for Type {
    fn from(TypeBuilder(val): TypeBuilder) -> Self {
        val
    }
}
impl Builder for Type {
    type Builder = TypeBuilder;
    fn into_builder(self) -> Self::Builder {
        TypeBuilder(self)
    }
}
impl BuilderIntoInner for TypeBuilder {
    type Inner = Type;
    fn into_inner(self) -> Self::Inner {
        self.0
    }
}
pub trait TypeBuilderExt: BuilderIntoInner + Sized
where
    Type: From<<Self as BuilderIntoInner>::Inner>,
{
    fn into_type(self) -> Type {
        Type::from(self.into_inner())
    }
    fn into_type_box(self) -> Box<Type> {
        Box::new(self.into_type())
    }

    // fn type_array(self) -> <TypeArray as Builder>::Builder;
    // fn type_paren(self) -> <TypeParen as Builder>::Builder;
    // fn type_ptr(self) -> <TypePtr as Builder>::Builder;
    // fn type_slice(self) -> <TypeSlice as Builder>::Builder;
    fn type_reference(self) -> <TypeReference as Builder>::Builder {
        TypeReference::builder().elem(self.into_type_box())
    }
    fn qualify_as(self) -> <QSelf as Builder>::Builder {
        QSelf::builder().ty(self.into_type_box())
    }
}
impl<B> TypeBuilderExt for B
where
    Type: From<<Self as BuilderIntoInner>::Inner>,
    B: BuilderIntoInner,
{
}
builder! {
    TypeInfer: TypeInferBuilder;
    underscore_token: Token![_] = d(),
}
builder! {
    PatMacro: PatMacroBuilder;
    attrs: Vec<Attribute> = d(),
    mac: Macro = Macro::builder().0,
}
builder! {
    PatLit: PatLitBuilder;
    attrs: Vec<Attribute> = d(),
    lit: Lit = Lit::Str(LitStr::new("__MISSING__", Span::call_site())),
}
builder! {
    Macro: MacroBuilder;
    path: Path = C(missing()).path().0,
    bang_token: Token![!] = d(),
    delimiter: MacroDelimiter = MacroDelimiter::Paren(d()),
    tokens: TokenStream = TokenStream::new(),
}
