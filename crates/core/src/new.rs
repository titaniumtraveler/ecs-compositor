use crate::RawSliceExt;
use std::{
    ops::{Add, AddAssign},
    os::fd::RawFd,
    ptr::slice_from_raw_parts_mut,
};

pub trait Interface {
    const VERSION: u32;
    const NAME: &'static str;
    const DEFAULT: Self;
}

impl Interface for () {
    const VERSION: u32 = 1;
    const NAME: &'static str = "";
    const DEFAULT: Self = ();
}

pub trait Message {
    type Interface;
    type Signature;
    type Direction;
    const VERSION: u32;
    const NAME: &'static str;
    const OPCODE: u16;
    const CTRL_LEN: usize;
}

pub struct Request;
pub struct Event;

pub trait InterfaceError {
    type Error;
}

pub enum Error {
    InvalidObjId { val: u32 },
    InvalidEnum { val: u32, name: &'static str },
    TooShort { expected: BufLen, actual: BufLen },
}

impl Error {
    fn too_short(expected: BufLen, buf: &Buf) -> Self {
        Self::TooShort { expected, actual: buf.len() }
    }
}

#[derive(Debug, Clone)]
pub struct Buf {
    /// Assumed to be aligned to `size_of::<u32>()`
    pub data: *mut [u32],
    /// Assumed to be aligned to `size_of::<RawFd>()`
    pub ctrl: *mut [RawFd],
}

const fn null_slice<T>() -> *mut [T] {
    std::ptr::slice_from_raw_parts_mut(std::ptr::null_mut(), 0)
}
impl Buf {
    pub const NULL: Self = Self {
        //
        data: null_slice(),
        ctrl: null_slice(),
    };

    pub const fn len(&self) -> BufLen {
        BufLen { data: self.data.len(), ctrl: self.ctrl.len() }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BufLen {
    // in `size_of<u32>`s
    pub data: usize,
    // in `size_of<RawFd>`s
    pub ctrl: usize,
}
impl BufLen {
    pub fn with_data(data: usize) -> Self {
        Self { data, ..Self::default() }
    }
    pub fn with_ctrl(ctrl: usize) -> Self {
        Self { ctrl, ..Self::default() }
    }
}

impl Add for BufLen {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self { data: self.data + rhs.data, ctrl: self.ctrl + rhs.ctrl }
    }
}
impl AddAssign for BufLen {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

pub trait Encode<T> {
    type Error;
    fn check_len(&self) -> BufLen;
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error>;
}

pub trait Decode<'buf, T> {
    type Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized;
}

/// The value is the 32-bit value of the signed int.
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct int(pub i32);

impl Encode<int> for int {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen { data: 1, ctrl: 0 }
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<i32>();
            ptr.write(self.0);
            Ok(())
        }
    }
}
impl Decode<'_, int> for int {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<i32>();
            Ok(int(ptr.read()))
        }
    }
}

/// The value is the 32-bit value of the unsigned int.
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct uint(pub u32);

#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct enumeration<I, T>(I, T);

impl Encode<uint> for uint {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen { data: 1, ctrl: 0 }
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();
            ptr.write(self.0);
            Ok(())
        }
    }
}
impl Decode<'_, uint> for uint {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();
            Ok(uint(ptr.read()))
        }
    }
}

/// Signed 24.8 decimal numbers.
/// It is a signed decimal type which offers a sign bit, 23 bits of
/// integer precision and 8 bits of decimal precision. This is exposed as an opaque struct with
/// conversion helpers to and from double and int on the C API side.
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct fixed(pub u32);

impl Encode<fixed> for fixed {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen { data: 1, ctrl: 0 }
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();
            ptr.write(self.0);
            Ok(())
        }
    }
}
impl Decode<'_, fixed> for fixed {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        unsafe {
            let ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();
            Ok(fixed(ptr.read()))
        }
    }
}
/// Starts with 32-bit array size in bytes, followed by the array contents verbatim, and finally
/// padding to a 32-bit boundary.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct array<'a>(pub &'a [u8]);

impl Encode<array<'_>> for array<'_> {
    type Error = Error;

    fn check_len(&self) -> BufLen {
        BufLen::with_data(1 + self.0.len().div_ceil(size_of::<u32>()))
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            let len_ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();

            let len = self.0.len().div_ceil(4);
            let contents_ptr = buf
                .data
                .split_at(len)
                .ok_or_else(|| Error::too_short(BufLen::with_data(len), buf))?
                .cast::<u8>();
            let padding_ptr = contents_ptr.add(self.0.len());

            len_ptr.write(self.0.len().try_into().expect("slice has to be shorter than u32::MAX bytes"));
            contents_ptr.copy_from(self.0.as_ptr(), self.0.len());
            padding_ptr.write_bytes(0, len * 4 - self.0.len());

            Ok(())
        }
    }
}
impl<'buf> Decode<'buf, array<'buf>> for array<'buf> {
    type Error = Error;

    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        unsafe {
            let len = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>()
                .read();
            let len_in_u32 = len.div_ceil(4);
            let contents = slice_from_raw_parts_mut(
                buf.data
                    .split_at(len_in_u32 as usize)
                    .ok_or_else(|| Error::too_short(BufLen::with_data(len_in_u32 as usize), buf))?
                    .cast::<u8>(),
                len as usize,
            );

            Ok(array(contents.as_ref_unchecked()))
        }
    }
}

/// Starts with an unsigned 32-bit length (including null terminator), followed by the UTF-8 encoded
/// string contents, including terminating null byte, then padding to a 32-bit boundary. A null
/// value is represented with a length of 0.
/// Interior null bytes are not permitted.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct string<'a>(pub &'a [u8]);

impl Encode<string<'_>> for string<'_> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        array(self.0).check_len()
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        array(self.0).encode(buf)
    }
}
impl<'buf> Decode<'buf, string<'buf>> for string<'buf> {
    type Error = Error;

    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        array::decode(buf).map(|array(buf)| string(buf))
    }
}

/// 32-bit object ID. A null value is represented with an ID of 0.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct object<I>(pub I, pub u32);

impl<I> Encode<Option<object<I>>> for Option<object<I>> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::with_data(1)
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        uint(self.as_ref().map(|obj| obj.1).unwrap_or(0)).encode(buf)
    }
}
impl<I: Interface> Decode<'_, object<I>> for Option<object<I>> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        match uint::decode(buf)?.0 {
            0 => Ok(None),
            id => Ok(Some(object(I::DEFAULT, id))),
        }
    }
}
impl<I> Encode<object<I>> for object<I> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::with_data(1)
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        if self.1 == 0 {
            return Err(Error::InvalidObjId { val: 0 });
        }
        uint(self.1).encode(buf)
    }
}
impl<I: Interface> Decode<'_, object<I>> for object<I> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        match uint::decode(buf)?.0 {
            0 => Err(Error::InvalidObjId { val: 0 }),
            id => Ok(object(I::DEFAULT, id)),
        }
    }
}

/// The 32-bit object ID.
/// Generally, the interface used for the new object is inferred from the xml,
/// but in the case where it’s not specified, a new_id is preceded by a string specifying the
/// interface name, and a uint specifying the version.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct newid<I>(pub I, pub u32);

impl<I> Encode<newid<I>> for newid<I> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::with_data(1)
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        uint(self.1).encode(buf)
    }
}
impl<I: Interface> Decode<'_, newid<I>> for newid<I> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        object::decode(buf).map(|object(iface, id)| newid(iface, id))
    }
}

/// The 32-bit object ID.
/// Generally, the interface used for the new object is inferred from the xml,
/// but in the case where it’s not specified, a new_id is preceded by a string specifying the
/// interface name, and a uint specifying the version.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct newid_dyn<'buf> {
    pub interface: string<'buf>,
    pub version: uint,
    pub id: uint,
}

impl Encode<newid_dyn<'_>> for newid_dyn<'_> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::default() + self.interface.check_len() + self.version.check_len() + self.id.check_len()
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        self.interface.encode(buf)?;
        self.version.encode(buf)?;
        self.id.encode(buf)?;
        Ok(())
    }
}
impl<'buf> Decode<'buf, newid_dyn<'buf>> for newid_dyn<'buf> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        Ok(Self {
            //
            interface: <_>::decode(buf)?,
            version: <_>::decode(buf)?,
            id: <_>::decode(buf)?,
        })
    }
}

/// The file descriptor is not stored in the message buffer, but in the ancillary data of the UNIX
/// domain socket message (msg_control).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct fd(pub RawFd);

impl Encode<fd> for fd {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::with_ctrl(1)
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            buf.ctrl
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_ctrl(1), buf))?
                .write([self.0]);
            Ok(())
        }
    }
}
impl Decode<'_, fd> for fd {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        unsafe {
            let [val] = buf
                .ctrl
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_ctrl(1), buf))?
                .read();
            Ok(fd(val))
        }
    }
}

macro_rules! impl_tuple_list {
    ($callback:ident) => {
        $callback! {
            (S01, T01, t01),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11), (S12, T12, t12),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11), (S12, T12, t12),
            (S13, T13, t13),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11), (S12, T12, t12),
            (S13, T13, t13), (S14, T14, t14),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11), (S12, T12, t12),
            (S13, T13, t13), (S14, T14, t14), (S15, T15, t15),
        }
        $callback! {
            (S01, T01, t01), (S02, T02, t02), (S03, T03, t03), (S04, T04, t04),
            (S05, T05, t05), (S06, T06, t06), (S07, T07, t07), (S08, T08, t08),
            (S09, T09, t09), (S10, T10, t10), (S11, T11, t11), (S12, T12, t12),
            (S13, T13, t13), (S14, T14, t14), (S15, T15, t15), (S16, T16, t16),
        }
    };
}

macro_rules! callback_impl_encode {
    (($S01:ident, $T01:ident, $t01:ident), $(($signature:ident, $type:ident, $name:ident),)*) => {
        impl<$T01, $($type,)* $S01, $($signature,)* > Encode<($S01, $($signature,)*)> for ($T01, $($type,)*)
        where
            $T01: Encode<$S01>,
            $($type: Encode<$signature>,)*
            $($T01::Error: From<$type::Error>,)*
        {
            type Error = $T01::Error;
            fn check_len(&self) -> BufLen {
                let ($t01, $($name,)*) = self;
                $t01.check_len() $(+ $name.check_len())*
            }
            fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
                let ($t01, $($name,)*) = self;
                $t01.encode(buf)?;
                $($name.encode(buf)?;)*
                Ok(())
            }

        }
    };
}
macro_rules! callback_impl_decode {
    (($S01:ident, $T01:ident, $t01:ident), $(($signature:ident, $type:ident, $name:ident),)*) => {
        impl<'a, $T01, $($type,)* $S01, $($signature,)* > Decode<'a, ($S01, $($signature,)*)> for ($T01, $($type,)*)
        where
            $T01: Decode<'a, $S01>,
            $($type: Decode<'a, $signature>,)*
            $($T01::Error: From<$type::Error>,)*
        {
            type Error = $T01::Error;
            fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
            where
                Self: Sized,
            {
                Ok((
                    $T01::decode(buf)?,
                  $($type::decode(buf)?,)*
                ))
            }
        }

    };
}
impl_tuple_list!(callback_impl_encode);
impl_tuple_list!(callback_impl_decode);
