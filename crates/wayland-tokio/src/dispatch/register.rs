use crate::buf::recv::{io::MessageInfo, recv_handle::CursorOwned, recv_stream::list};
use ecs_compositor_core::{
    message_header,
    new::{self, Buf, BufLen, Decode, Event, Interface, InterfaceError, Message, Opcodes, object},
};
use std::{
    fmt::{self, Debug},
    marker::PhantomData,
};
use tracing::{error, instrument};

pub trait RegisterListeners<'a> {
    fn register_obj_list(&mut self) -> impl Iterator<Item = object<()>>;
    fn deregister_obj_list(&mut self) -> impl Iterator<Item = object<()>>;
    fn should_refresh_registration(&self) -> bool {
        false
    }
    fn cleanup_registration_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.deregister_obj_list()
    }

    fn should_include(&mut self, hdr: message_header) -> Option<usize>;
    fn should_include_post(&mut self, _hdr: message_header, _buf: Buf) -> bool {
        true
    }

    type Direction;
    type Output;
    type Error;
    fn parse(&mut self, hdr: new::message_header, handle: &mut CursorOwned<'a>) -> Result<Self::Output, Self::Error>;
}

pub trait ClientCallback {
    fn should_include(&mut self, hdr: message_header) -> Option<MessageInfo>;
    fn should_include_post(&mut self, _hdr: message_header, _buf: Buf) -> bool {
        true
    }
}

impl<'a, T: RegisterListeners<'a>> ClientCallback for T {
    fn should_include(&mut self, hdr: message_header) -> Option<MessageInfo> {
        RegisterListeners::should_include(self, hdr).map(|fd_count| MessageInfo { fd_count })
    }
    fn should_include_post(&mut self, hdr: message_header, buf: Buf) -> bool {
        RegisterListeners::should_include_post(self, hdr, buf)
    }
}

#[instrument(level = "trace", skip_all, fields(?hdr, list = ?std::any::type_name_of_val(list), dir = ?std::any::type_name::<Dir>()), ret)]
fn should_include_res<'a, List, Opcodes, Dir>(
    list: &mut List,
    hdr: message_header,
) -> Result<Option<usize>, ErrorInvalidOpcode>
where
    List: ObjList<Interface: self::Opcodes<Dir>>,
    Opcodes: OpcodeList<'a>,
{
    match list.contains_obj(object((), hdr.object_id.id().get())) {
        true if hdr.opcode < <List::Interface as self::Opcodes<Dir>>::COUNT => Ok(Opcodes::fd_count(hdr)),
        true => Err(ErrorInvalidOpcode {
            hdr,
            interface: List::Interface::NAME,
            expected_one_of: std::any::type_name::<<List::Interface as self::Opcodes<Dir>>::List>(),
        }),
        false => Ok(None),
    }
}

fn should_include<'a, List, Opcodes, Dir>(list: &mut List, hdr: message_header) -> Option<usize>
where
    List: ObjList<Interface: self::Opcodes<Dir>>,
    Opcodes: OpcodeList<'a>,
{
    match should_include_res::<List, Opcodes, Dir>(list, hdr) {
        Ok(ok) => ok,
        Err(ErrorInvalidOpcode { hdr, interface, expected_one_of }) => {
            error!(
                ?hdr,
                interface,
                expected_one_of,
                "invalid opcode: {}.{}()",
                List::Interface::NAME,
                hdr.opcode,
            );
            None
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ErrorInvalidOpcode {
    pub hdr: message_header,
    pub interface: &'static str,
    pub expected_one_of: &'static str,
}

pub struct Obj<L, Dir> {
    pub list: L,
    pub _marker: PhantomData<Dir>,
}

impl<L: Clone, Dir> Clone for Obj<L, Dir> {
    fn clone(&self) -> Self {
        Self { list: self.list.clone(), _marker: PhantomData }
    }
}

impl<L: Debug, Dir> Debug for Obj<L, Dir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Obj")
            .field("list", &self.list)
            .field("_marker", &self._marker)
            .finish()
    }
}

pub trait ObjList {
    type Interface: Interface;
    fn sort_objects(&mut self);
    fn list(&mut self) -> impl Iterator<Item = object<Self::Interface>>;
    fn contains_obj(&mut self, obj: object<()>) -> bool;

    fn should_refresh_registration(&self) -> bool {
        false
    }
}

impl<I: Interface> ObjList for object<I> {
    type Interface = I;
    fn sort_objects(&mut self) {}
    fn list(&mut self) -> impl Iterator<Item = object<Self::Interface>> {
        [*self].into_iter()
    }

    fn contains_obj(&mut self, obj: object<()>) -> bool {
        self.1 == obj.1
    }
}
impl<const N: usize, I: Interface> ObjList for [object<I>; N] {
    type Interface = I;
    fn sort_objects(&mut self) {
        self.sort_by_key(|object(_, id)| *id);
    }
    fn list(&mut self) -> impl Iterator<Item = object<Self::Interface>> {
        self.iter().copied()
    }

    fn contains_obj(&mut self, obj: object<()>) -> bool {
        self.binary_search_by_key(&obj.1, |obj| obj.1).is_ok()
    }
}
impl<I: Interface> ObjList for &mut [object<I>] {
    type Interface = I;
    fn sort_objects(&mut self) {
        self.sort_by_key(|object(_, id)| *id);
    }
    fn list(&mut self) -> impl Iterator<Item = object<Self::Interface>> {
        self.iter().copied()
    }

    fn contains_obj(&mut self, obj: object<()>) -> bool {
        self.binary_search_by_key(&obj.1, |obj| obj.1).is_ok()
    }
}

impl<'a, List, Dir> RegisterListeners<'a> for Obj<List, Dir>
where
    List: ObjList,
    List::Interface: Opcodes<Dir>,
    <List::Interface as Opcodes<Dir>>::List: OpcodeList<'a>,
{
    fn register_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn deregister_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn should_refresh_registration(&self) -> bool {
        self.list.should_refresh_registration()
    }

    fn should_include(&mut self, hdr: message_header) -> Option<usize> {
        should_include::<List, <List::Interface as Opcodes<Dir>>::List, Dir>(&mut self.list, hdr)
    }

    type Direction = Dir;
    type Output = <<List::Interface as Opcodes<Dir>>::List as OpcodeList<'a>>::Output;
    type Error = <<List::Interface as Opcodes<Dir>>::List as OpcodeList<'a>>::Error;
    fn parse(&mut self, hdr: new::message_header, handle: &mut CursorOwned<'a>) -> Result<Self::Output, Self::Error> {
        <List::Interface as Opcodes<Dir>>::List::parse(hdr.cast(), handle)
    }
}

pub struct ObjOpcodes<List, Opcodes, Dir> {
    pub list: List,
    pub _marker: PhantomData<(Opcodes, Dir)>,
}

impl<List: Debug, Opcodes, Dir> Debug for ObjOpcodes<List, Opcodes, Dir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObjOpcodes")
            .field("list", &self.list)
            .field("_marker", &self._marker)
            .finish()
    }
}

impl<List: Clone, Opcodes, Dir> Clone for ObjOpcodes<List, Opcodes, Dir> {
    fn clone(&self) -> Self {
        Self { list: self.list.clone(), _marker: PhantomData }
    }
}

impl<'a, List, Opcodes, Dir> RegisterListeners<'a> for ObjOpcodes<List, Opcodes, Dir>
where
    List: ObjList<Interface: self::Opcodes<Dir>>,
    Opcodes: OpcodeList<'a>,
{
    fn register_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn deregister_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn should_refresh_registration(&self) -> bool {
        self.list.should_refresh_registration()
    }

    fn should_include(&mut self, hdr: message_header) -> Option<usize> {
        should_include::<List, Opcodes, Dir>(&mut self.list, hdr)
    }

    type Direction = Dir;
    type Output = Opcodes::Output;
    type Error = Opcodes::Error;
    fn parse(&mut self, hdr: new::message_header, handle: &mut CursorOwned<'a>) -> Result<Self::Output, Self::Error> {
        Opcodes::parse(hdr.cast(), handle)
    }
}

#[derive(Debug, Clone)]
pub struct ObjErr<List, ObjIds> {
    pub list: List,
    pub object_ids: ObjIds,
}

use ecs_helpers::protocols::new::protocols::wayland::wl_display;

impl<'a, List, ObjIds> RegisterListeners<'a> for ObjErr<List, ObjIds>
where
    List: ObjList<Interface = wl_display::wl_display>,
    ObjIds: ObjList<Interface: InterfaceError<Error: Decode<'a, Error = new::Error>>>,
{
    fn register_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn deregister_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
        self.list.list().map(|object(_, id)| object((), id))
    }
    fn should_include(&mut self, hdr: message_header) -> Option<usize> {
        match self.list.contains_obj(object((), hdr.object_id.id().get()))
            && wl_display::event::error::OPCODE == hdr.opcode
        {
            true => Some(wl_display::event::error::CTRL_LEN),
            false => None,
        }
    }
    fn should_include_post(&mut self, _hdr: message_header, mut buf: Buf) -> bool {
        let wl_display::event::error { object_id, .. } = Decode::decode(&mut buf).unwrap();
        self.object_ids.contains_obj(object_id)
    }

    type Direction = Event;
    type Output = ErrorEvent<'a, ObjIds::Interface>;
    type Error = new::Error;

    fn parse(&mut self, hdr: new::message_header, handle: &mut CursorOwned<'a>) -> Result<Self::Output, Self::Error> {
        let buf = &mut handle.read_buf(hdr.content_len())?;
        let res = ErrorEvent::decode(buf)?;
        debug_assert!(buf.is_empty() && buf.is_aligned());
        Ok(res)
    }
}

#[derive(Debug, Clone)]
pub struct ErrorEvent<'a, I: Interface + InterfaceError> {
    /// object where the error occurred
    pub object_id: object<I>,
    /// error code
    pub code: I::Error,
    /// error description
    pub message: &'a str,
}

impl<'a, I: InterfaceError> Message for ErrorEvent<'a, I> {
    type Interface = <wl_display::event::error<'a> as Message>::Interface;
    type Signature = <wl_display::event::error<'a> as Message>::Signature;
    type Direction = <wl_display::event::error<'a> as Message>::Direction;

    const VERSION: u32 = <wl_display::event::error<'a> as Message>::VERSION;
    const NAME: &'static str = <wl_display::event::error<'a> as Message>::NAME;
    const OPCODE: u16 = <wl_display::event::error<'a> as Message>::OPCODE;
    const CTRL_LEN: usize = <wl_display::event::error<'a> as Message>::CTRL_LEN;
}

impl<'a, I> Decode<'a, I> for ErrorEvent<'a, I>
where
    I: InterfaceError<Error: Decode<'a, Error = new::Error>>,
{
    type Error = new::Error;

    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        let object_id = Decode::decode(buf)?;
        let code = Decode::decode(buf)?;
        let message = Decode::decode(buf)?;
        Ok(Self { object_id, code, message })
    }
}

#[derive(Debug, Clone)]
pub enum List<T01, T02, T03, T04, T05, T06, T07, T08, T09, T10, T11, T12, T13, T14, T15, T16> {
    L01(T01),
    L02(T02),
    L03(T03),
    L04(T04),
    L05(T05),
    L06(T06),
    L07(T07),
    L08(T08),
    L09(T09),
    L10(T10),
    L11(T11),
    L12(T12),
    L13(T13),
    L14(T14),
    L15(T15),
    L16(T16),
}

macro_rules! tuples {
    ($callback:ident) => {
        $callback! {
            ( 0, T00, L01),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11), (11, T11, L12),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11), (11, T11, L12),
            (12, T12, L13),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11), (11, T11, L12),
            (12, T12, L13), (13, T13, L14),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11), (11, T11, L12),
            (12, T12, L13), (13, T13, L14), (14, T14, L15),
        }
        $callback! {
            ( 0, T00, L01), ( 1, T01, L02), ( 2, T02, L03), ( 3, T03, L04),
            ( 4, T04, L05), ( 5, T05, L06), ( 6, T06, L07), ( 7, T07, L08),
            ( 8, T08, L09), ( 9, T09, L10), (10, T10, L11), (11, T11, L12),
            (12, T12, L13), (13, T13, L14), (14, T14, L15), (15, T15, L16),
        }
    };
}

#[derive(Debug, Clone)]
pub struct ObjMulti<Multi> {
    pub multi: Multi,
    pub is_initial: bool,
}

macro_rules! impl_obj_multi {
    (($idx0:tt, $T0:ident, $I0:ident), $(($idx_:tt, $T_:ident, $L_:ident),)*) => {
        impl<'a, $T0, $($T_,)*> RegisterListeners<'a> for ObjMulti<($T0, $($T_,)*)>
        where
            $T0: RegisterListeners<'a>,
        $(
            $T_: RegisterListeners<'a, Direction = $T0::Direction>,
            $T0::Error: From<$T_::Error>,
        )*
        {
            fn register_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
                fn iter<'a>(listener: &mut impl RegisterListeners<'a>, is_initial: bool) -> impl Iterator<Item = object<()>> {
                    match is_initial || listener.should_refresh_registration() {
                        true => Some(listener.register_obj_list()),
                        false => None,
                    }
                    .into_iter()
                    .flatten()
                }

                let is_initial = self.is_initial;
                self.is_initial = false;
                iter(&mut self.multi.$idx0, is_initial)
                $(
                    .chain(iter(&mut self.multi.$idx_, is_initial))
                )*
            }

            fn deregister_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
                fn iter<'a>(listener: &mut impl RegisterListeners<'a>) -> impl Iterator<Item = object<()>> {
                    match listener.should_refresh_registration() {
                        true => Some(listener.register_obj_list()),
                        false => None,
                    }
                    .into_iter()
                    .flatten()
                }

                iter(&mut self.multi.$idx0)
                $(
                    .chain(iter(&mut self.multi.$idx_))
                )*
            }

            fn should_refresh_registration(&self) -> bool {
                self.multi.$idx0.should_refresh_registration()
                $(
                    || self.multi.$idx_.should_refresh_registration()
                )*
            }

            fn cleanup_registration_obj_list(&mut self) -> impl Iterator<Item = object<()>> {
                fn iter<'a>(listener: &mut impl RegisterListeners<'a>) -> impl Iterator<Item = object<()>> {
                    listener.cleanup_registration_obj_list()
                }
                iter(&mut self.multi.$idx0)
                $(
                    .chain(iter(&mut self.multi.$idx_))
                )*
            }

            fn should_include(&mut self, hdr: message_header) -> Option<usize> {
                None.or_else(|| self.multi.$idx0.should_include(hdr))
                $(
                    .or_else(|| self.multi.$idx_.should_include(hdr))
                )*
            }

            fn should_include_post(&mut self, hdr: message_header, buf: Buf) -> bool {
                self.multi.$idx0.should_include_post(hdr, buf.clone())
                $(
                    || self.multi.$idx_.should_include_post(hdr, buf.clone())
                )*
            }

            type Direction = $T0::Direction;
            #[allow(unused_parens)]
            type Output = list!(List <($T0::Output), $(($T_::Output),)*>);
            type Error = $T0::Error;
            fn parse(&mut self, hdr: new::message_header, handle: &mut CursorOwned<'a>) -> Result<Self::Output, Self::Error> {
                fn parse<'a, T: RegisterListeners<'a>, O, E: From<T::Error>, F: FnOnce(T::Output) -> O>(
                    listener: &mut T,
                    hdr: new::message_header,
                    handle: &mut CursorOwned<'a>,
                    f: F,
                ) -> Option<Result<O, E>> {
                    let ctrl_len = listener.should_include(hdr.into())?;
                    let buf = handle.peek_buf(hdr.content_len() + BufLen::with_ctrl(ctrl_len))?;
                    listener.should_include_post(hdr.into(), buf).then_some(())?;
                    Some(listener.parse(hdr, handle).map(f).map_err(Into::into))
                }

                parse(&mut self.multi.$idx0, hdr, handle, Self::Output::$I0)
                $(
                    .or_else(|| parse(&mut self.multi.$idx_, hdr, handle, Self::Output::$L_))
                )*
                    .expect("caller has to guarantee that it is *actually* one of these listeners")
            }
        }

        impl<'a, $T0, $($T_,)* Dir> IntoRegisterListeners<'a, Dir> for ($T0, $($T_,)*)
        where
            ObjMulti<($T0::Listener, $($T_::Listener,)*)>: RegisterListeners<'a, Direction = Dir>,
            $T0: IntoRegisterListeners<'a, Dir>,
        $(
            $T_: IntoRegisterListeners<'a, Dir>,
        )*
        {
            type Listener = ObjMulti<($T0::Listener, $($T_::Listener,)*)>;

            fn into_register_listeners(self) -> Self::Listener {
                ObjMulti {
                    multi: (
                        self.$idx0.into_register_listeners(),
                    $(
                        self.$idx_.into_register_listeners(),
                    )*
                    ),
                    is_initial: true,
                }
            }
        }
    };
}

tuples! { impl_obj_multi }

pub trait OpcodeList<'a> {
    type Interface: Interface;
    fn fd_count(hdr: message_header) -> Option<usize>;

    type Output;
    type Error;
    fn parse(
        hdr: new::message_header<Self::Interface>,
        handle: &mut CursorOwned<'a>,
    ) -> Result<Self::Output, Self::Error>;
}

macro_rules! impl_opcode_list {
    (($idx0:tt, $T0:ident, $L0:ident), $(($idx_:tt, $T_:ident, $L_:ident),)*) => {
        impl<'a, $T0, $($T_,)*> OpcodeList<'a> for ($T0, $($T_,)*)
        where
            $T0: Message + Decode<'a, $T0::Signature>,
        $(
            $T_: Message<Direction = $T0::Direction, Interface = $T0::Interface>,
            // $T_: Decode<'a, $T_::Signature, Error = <$T0 as Decode<'a, $T0::Signature>>::Error>,
            $T_: Decode<'a, $T_::Signature>,
            $T0::Error: From<<$T_ as Decode<'a, $T_::Signature>>::Error>,
        )*
        {
            type Interface = $T0::Interface;
            fn fd_count(hdr: message_header) -> Option<usize> {
                fn fd_count<M: Message>(hdr: message_header) -> Option<usize> {
                    (hdr.opcode == M::OPCODE).then_some(M::CTRL_LEN)
                }

                fd_count::<$T0>(hdr)
                $(
                    .or_else(|| fd_count::<$T_>(hdr))
                )*
            }

            type Output = list!(List<$T0,$($T_,)*>);
            type Error = <$T0 as Decode<'a, $T0::Signature>>::Error;

            fn parse(
                hdr: new::message_header<Self::Interface>,
                handle: &mut CursorOwned<'a>,
            ) -> Result<Self::Output, Self::Error> {
                fn parse<'a, M: Message + Decode<'a, M::Signature>, F: FnOnce(M) -> T, T>(
                    hdr: new::message_header<M::Interface>,
                    handle: &mut CursorOwned<'a>,
                    f: F,
                ) -> Option<Result<T, M::Error>> {
                    if M::OPCODE != hdr.opcode {
                        return None;
                    }

                    let mut buf = handle
                        .read_buf(hdr.content_len() + BufLen::with_ctrl(M::CTRL_LEN))
                        .expect("caller needs to guarantee we have enough buffer len");

                    let res = M::decode(&mut buf);
                    debug_assert!(buf.data.is_empty() && buf.ctrl.is_empty());
                    Some(res.map(f))
                }

                parse::<$T0, _, _>(hdr, handle, Self::Output::$L0)
                $(
                    .or_else(|| parse::<$T_, _, _>(hdr, handle, Self::Output::$L_).map(|res|res.map_err(Into::into)))
                )*
                    .expect("caller has to guarantee that it is *actually* one of these opcodes")
            }
        }
    };
}

tuples! { impl_opcode_list }

pub trait IntoRegisterListeners<'a, Dir> {
    type Listener: RegisterListeners<'a, Direction = Dir>;
    fn into_register_listeners(self) -> Self::Listener;
}

impl<'a, I: Interface + Opcodes<Dir>, Dir> IntoRegisterListeners<'a, Dir> for object<I>
where
    Self: ObjList,
    <Self as ObjList>::Interface: Opcodes<Dir>,
    <<Self as ObjList>::Interface as Opcodes<Dir>>::List: OpcodeList<'a>,
{
    type Listener = Obj<Self, Dir>;

    fn into_register_listeners(self) -> Self::Listener {
        Obj { list: self, _marker: PhantomData }
    }
}
impl<'a, const N: usize, I: Interface + Opcodes<Dir>, Dir> IntoRegisterListeners<'a, Dir> for [object<I>; N]
where
    Self: ObjList,
    <Self as ObjList>::Interface: Opcodes<Dir>,
    <<Self as ObjList>::Interface as Opcodes<Dir>>::List: OpcodeList<'a>,
{
    type Listener = Obj<Self, Dir>;

    fn into_register_listeners(self) -> Self::Listener {
        Obj { list: self, _marker: PhantomData }
    }
}
impl<'a, I: Interface + Opcodes<Dir>, Dir> IntoRegisterListeners<'a, Dir> for &mut [object<I>]
where
    Self: ObjList,
    <Self as ObjList>::Interface: Opcodes<Dir>,
    <<Self as ObjList>::Interface as Opcodes<Dir>>::List: OpcodeList<'a>,
{
    type Listener = Obj<Self, Dir>;

    fn into_register_listeners(self) -> Self::Listener {
        Obj { list: self, _marker: PhantomData }
    }
}

impl<'a, List, Opcodes, Dir> IntoRegisterListeners<'a, Dir> for ObjOpcodes<List, Opcodes, Dir>
where
    Self: RegisterListeners<'a, Direction = Dir>,
{
    type Listener = Self;
    fn into_register_listeners(self) -> Self::Listener {
        self
    }
}
impl<'a, List, ObjIds> IntoRegisterListeners<'a, Event> for ObjErr<List, ObjIds>
where
    Self: RegisterListeners<'a, Direction = Event>,
{
    type Listener = Self;
    fn into_register_listeners(self) -> Self::Listener {
        self
    }
}

pub trait RecvObjectExt: Sized + ObjList {
    type Interface: Interface;
    fn opcodes<Opcodes, Dir>(self) -> ObjOpcodes<Self, Opcodes, Dir> {
        ObjOpcodes { list: self, _marker: PhantomData }
    }
    fn error(self) -> ObjErr<object<wl_display::wl_display>, Self> {
        RecvObjectExt::error_from(object(wl_display::wl_display, 1), self)
    }
    fn error_from<List>(self, list: List) -> ObjErr<Self, List>
    where
        Self: RecvObjectExt<Interface = wl_display::wl_display>,
    {
        ObjErr { list: self, object_ids: list }
    }
}

impl<I: Interface> RecvObjectExt for object<I> {
    type Interface = I;
}
impl<const N: usize, I: Interface> RecvObjectExt for [object<I>; N] {
    type Interface = I;
}
impl<I: Interface> RecvObjectExt for &mut [object<I>] {
    type Interface = I;
}
