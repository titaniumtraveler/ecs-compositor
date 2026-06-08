use crate::buf::recv::{
    RecvHandle,
    recv_handle::{Buf, Cursor, Offset},
};
use ecs_compositor_core::{Interface, Message, message_header, object};
use std::marker::PhantomData;

pub mod prelude {
    pub use super::{
        Interface1, Interface2, Interface3, Interface4, Interface5, Interface6, Interface7, Interface8, Interface9,
        Interface10, Interface11, Interface12, Interface13, Interface14, Interface15, Interface16,
    };
    pub use super::{
        Opcode1, Opcode2, Opcode3, Opcode4, Opcode5, Opcode6, Opcode7, Opcode8, Opcode9, Opcode10, Opcode11, Opcode12,
        Opcode13, Opcode14, Opcode15, Opcode16,
    };
}

pub fn receive_stream<'buf, 'a, S: SelectList>(
    handle: &'a mut RecvHandle<'buf>,
    select: &'a S,
) -> ReceiveStream<'buf, 'a, S> {
    ReceiveStream { handle: handle.cursor(), select }
}
pub struct ReceiveStream<'buf, 'inner, S: SelectList> {
    pub(crate) handle: Cursor<'buf, 'inner>,
    pub(crate) select: &'inner S,
}

impl<S: SelectList> ReceiveStream<'_, '_, S> {
    pub fn offset(&self) -> Offset {
        self.handle.offset
    }
}

impl<S: SelectList> Iterator for ReceiveStream<'_, '_, S> {
    type Item = ecs_compositor_core::primitives::Result<S::Output>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut index = None;
        match self.handle.read_msg(|hdr| match self.select.hdr_fdcount(hdr) {
            Some((count, idx)) => {
                index = Some(idx);
                Ok(count)
            }
            None => Err(ecs_compositor_core::wl_display::enumeration::error::invalid_object.msg("invalid_object")),
        }) {
            Ok(Some(msg_buf)) => Some(self.select.parse_msg(index.take().unwrap(), msg_buf.hdr(), msg_buf.buf())),
            Ok(None) => None,
            Err(err) => Some(Err(err)),
        }
    }
}

pub fn interface<'a, T: OpcodeList>(list: impl ObjectIdList) -> (PhantomData<(&'a (), T)>, impl ObjectIdList) {
    (PhantomData::<(&(), T)>, list)
}

pub trait Select {
    type Opcodes: OpcodeList;
    type Ids: ObjectIdList;
    fn list(&self) -> &Self::Ids;
}

impl<O: OpcodeList, L: ObjectIdList> Select for (PhantomData<(&(), O)>, L) {
    type Opcodes = O;
    type Ids = L;
    fn list(&self) -> &Self::Ids {
        &self.1
    }
}

pub trait SelectList {
    type Index;
    type Output;
    fn hdr_fdcount(&self, hdr: message_header) -> Option<(usize, Self::Index)>;
    fn parse_msg(
        &self,
        index: Self::Index,
        hdr: message_header,
        buf: Buf,
    ) -> ecs_compositor_core::primitives::Result<Self::Output>;
}

pub trait ObjectIdList {
    fn contains_object(&self, hdr: message_header) -> bool;
}
impl<const N: usize, I: Interface> ObjectIdList for [object<I>; N] {
    fn contains_object(&self, hdr: message_header) -> bool {
        self.iter().any(|obj| obj.id() == hdr.object_id.id())
    }
}
impl<I: Interface> ObjectIdList for [object<I>] {
    fn contains_object(&self, hdr: message_header) -> bool {
        self.iter().any(|obj| obj.id() == hdr.object_id.id())
    }
}

pub trait OpcodeList {
    type Index;
    type Output;
    fn fd_count(hdr: message_header) -> Option<(usize, Self::Index)>;
    fn parse(
        index: Self::Index,
        hdr: message_header,
        msg: Buf,
    ) -> ecs_compositor_core::primitives::Result<Self::Output>;
}

#[rustfmt::skip]
macro_rules! all_the_tuples {
    ($name:ident
     for
    (
        $list_0:ident, $list_1:ident, $list_2:ident, $list_3:ident,
        $list_4:ident, $list_5:ident, $list_6:ident, $list_7:ident,
        $list_8:ident, $list_9:ident, $list_a:ident, $list_b:ident,
        $list_c:ident, $list_d:ident, $list_e:ident, $list_f:ident,
    )
    (
        $type_0:ident, $type_1:ident, $type_2:ident, $type_3:ident,
        $type_4:ident, $type_5:ident, $type_6:ident, $type_7:ident,
        $type_8:ident, $type_9:ident, $type_a:ident, $type_b:ident,
        $type_c:ident, $type_d:ident, $type_e:ident, $type_f:ident,
    )
    { $($tt_0:tt)*   }
    { $($tt_else:tt)*}
    ) => {
        $name!{
            (0x0, $list_0):
            ( 0, $type_0 $($tt_0)*),   
        }
        $name!{
            (0x1, $list_1):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*),
        }
        $name!{
            (0x2, $list_2):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*),
        }
        $name!{
            (0x3, $list_3):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
        }
        $name!{
            (0x4, $list_4):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*),
        }
        $name!{
            (0x5, $list_5):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*),
        }
        $name!{
            (0x6, $list_6):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*),
        }
        $name!{
            (0x7, $list_7):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
        }
        $name!{
            (0x8, $list_8):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*),
        }
        $name!{
            (0x9, $list_9):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*),
        }
        $name!{
            (0xa, $list_a):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*),
        }
        $name!{
            (0xb, $list_b):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*), (11, $type_b $($tt_else)*),
        }
        $name!{
            (0xc, $list_c):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*), (11, $type_b $($tt_else)*),
            (12, $type_c $($tt_else)*),
        }
        $name!{
            (0xd, $list_d):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*), (11, $type_b $($tt_else)*),
            (12, $type_c $($tt_else)*), (13, $type_d $($tt_else)*),
        }
        $name!{
            (0xe, $list_e):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*), (11, $type_b $($tt_else)*),
            (12, $type_c $($tt_else)*), (13, $type_d $($tt_else)*), (14, $type_e $($tt_else)*),
        }
        $name!{
            (0xf, $list_f):
            ( 0, $type_0 $($tt_0)*),    ( 1, $type_1 $($tt_else)*), ( 2, $type_2 $($tt_else)*), ( 3, $type_3 $($tt_else)*),
            ( 4, $type_4 $($tt_else)*), ( 5, $type_5 $($tt_else)*), ( 6, $type_6 $($tt_else)*), ( 7, $type_7 $($tt_else)*),
            ( 8, $type_8 $($tt_else)*), ( 9, $type_9 $($tt_else)*), (10, $type_a $($tt_else)*), (11, $type_b $($tt_else)*),
            (12, $type_c $($tt_else)*), (13, $type_d $($tt_else)*), (14, $type_e $($tt_else)*), (15, $type_f $($tt_else)*),
        }
    };
}
#[rustfmt::skip]
macro_rules! ignore { ($ident:ident) => { () }; }
macro_rules! impl_opcode {
    (($max:expr, $list:ident): $(($idx:expr, $name:ident $($tt:tt)*)),+,) => {
        pub enum $list<$($name,)+> {
          $( $name($name), )+
        }

        impl<'a, $($name: Message<'a>,)+> OpcodeList for ($($name,)+)
        {
          type Index = $list<$(ignore!($name),)+>;
          type Output = $list<$($name,)+>;
          fn fd_count(hdr: message_header) -> Option<(usize,Self::Index)> {
              $( const $name: usize = $idx;)+
              match [$(<$name>::OP,)+].into_iter().position(|val| val == hdr.opcode)? {
                  $($name => Some(($name::FDS, $list::$name(()))),)+
                  _ => unreachable!(),
              }
          }
          fn parse(index: Self::Index, _: message_header, msg: Buf) -> ecs_compositor_core::primitives::Result<Self::Output> {
              let Buf { data, ctrl } = msg;
              let mut data = data.cast_const();
              let mut ctrl = ctrl.cast_const();

              let ret = match index {
                  $($list::$name(()) => Ok(Self::Output::$name(unsafe { $name::read(&mut data, &mut ctrl) }?)),)+
              };

              debug_assert!(data.is_empty());
              debug_assert!(ctrl.is_empty());

              ret
          }
        }
    }
}

all_the_tuples! {
    impl_opcode for
    (
         Opcode1,  Opcode2,  Opcode3,  Opcode4,
         Opcode5,  Opcode6,  Opcode7,  Opcode8,
         Opcode9, Opcode10, Opcode11, Opcode12,
        Opcode13, Opcode14, Opcode15, Opcode16,
    )
    (
          O1,  O2,  O3,   O4,
          O5,  O6,  O7,   O8,
          O9, O10, O11,  O12,
         O13, O14, O15,  O16,
    )
    { (Message<'a>) } { (Message<'a, Opcode = O1::Opcode>) }
}

macro_rules! impl_interface {
    (($max:expr, $list:ident): $(($idx:tt, $name:ident)),+,) => {
        pub enum $list<$($name,)+> {
            $($name($name),)+
        }
        impl<$($name: Select,)+> SelectList for ($($name,)+) {
            type Index = $list<$(<$name::Opcodes as OpcodeList>::Index,)+>;
            type Output = $list<$(<$name::Opcodes as OpcodeList>::Output,)+>;
            fn hdr_fdcount(&self, hdr: message_header) -> Option<(usize, Self::Index)> {
                fn check_object<S, Index>(
                    fd_count: &mut Option<(usize, Index)>,
                    list: &S::Ids,
                    fn_index: impl FnOnce(<S::Opcodes as OpcodeList>::Index) -> Index,
                    hdr: message_header,
                ) -> bool
                where
                    S: Select,
                {
                    if list.contains_object(hdr)
                        && let Some((count, index)) = S::Opcodes::fd_count(hdr)
                    {
                        *fd_count = Some((count, fn_index(index)));
                        true
                    } else {
                        false
                    }
                }
                let mut fd_count: Option<(usize, Self::Index)> = None;
                match () {
                    $(_ if check_object::<$name, _>(&mut fd_count, self.$idx.list(), $list::$name, hdr) => fd_count,)+
                    _ => None,
                }
            }
            fn parse_msg(
                &self,
                index: Self::Index,
                hdr: message_header,
                msg: Buf,
            ) -> ecs_compositor_core::primitives::Result<Self::Output> {
                Ok(match index {
                    $(Self::Index::$name(index) => $list::$name($name::Opcodes::parse(index, hdr, msg)?),)*
                })
            }
        }
    };
}

all_the_tuples! {
    impl_interface for
    (
         Interface1,  Interface2,  Interface3,  Interface4,
         Interface5,  Interface6,  Interface7,  Interface8,
         Interface9, Interface10, Interface11, Interface12,
        Interface13, Interface14, Interface15, Interface16,
    )
    (
          I1,  I2,  I3,   I4,
          I5,  I6,  I7,   I8,
          I9, I10, I11,  I12,
         I13, I14, I15,  I16,
    )
    {} {}
}
