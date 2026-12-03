use bstr::ByteSlice;

use crate::{RawSliceExt, primitives::align_len};
use std::{
    cmp::Ordering,
    fmt::{self, Display},
    io,
    iter::Sum,
    marker::PhantomData,
    ops::{Add, AddAssign},
    os::fd::RawFd,
    ptr::slice_from_raw_parts_mut,
};

pub trait Interface: Copy {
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
    type Interface: Interface;
    type Signature;
    type Direction;
    const VERSION: u32;
    const NAME: &'static str;
    const OPCODE: u16;
    const CTRL_LEN: usize;
}

pub trait Opcodes<Dir> {
    const COUNT: u16;
    type List;
}

#[derive(Debug, Clone, Copy)]
pub struct Request;
#[derive(Debug, Clone, Copy)]
pub struct Event;

pub trait InterfaceError: Interface {
    type Error;
}

impl Error {
    fn too_short(expected: BufLen, buf: &Buf) -> Self {
        Self::TooShort { expected, actual: buf.len() }
    }
}

#[derive(Debug)]
pub enum Error {
    InvalidObjId { val: u32 },
    InvalidEnum { val: u32, name: &'static str },
    TooShort { expected: BufLen, actual: BufLen },
    CustomMessage { msg: &'static str },
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidObjId { val } => write!(f, "invalid object id: {val}"),
            Error::InvalidEnum { val, name } => write!(f, "invalid enum value `{val}` for `{name}`"),
            Error::TooShort { expected, actual } => write!(
                f,
                "buffer is too short. Expected: `{expected:?}`, Actual: {actual:?}"
            ),
            Error::CustomMessage { msg } => f.write_str(msg),
        }
    }
}
impl std::error::Error for Error {}

impl From<Error> for io::Error {
    fn from(value: Error) -> Self {
        io::Error::other(value)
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

    pub const fn is_empty(&self) -> bool {
        self.data.is_empty() && self.ctrl.is_empty()
    }
    pub fn is_aligned(&self) -> bool {
        self.data.ptr().is_aligned() && self.ctrl.ptr().is_aligned()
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
    pub const EMPTY: Self = Self { data: 0, ctrl: 0 };
    /// `data` is in units of [`u32`]
    pub const fn with_data(data: usize) -> Self {
        Self { data, ..Self::EMPTY }
    }
    /// `ctrl` is in units of [`RawFd`]
    pub const fn with_ctrl(ctrl: usize) -> Self {
        Self { ctrl, ..Self::EMPTY }
    }

    pub const fn data_in_bytes(&self) -> usize {
        self.data * 4
    }

    pub const fn data_in_bytes_u16(&self) -> u16 {
        debug_assert!(self.data * 4 <= u16::MAX as _);
        (self.data * 4) as u16
    }
    pub const fn data_in_bytes_u32(&self) -> u32 {
        debug_assert!(self.data * 4 <= u32::MAX as _);
        (self.data * 4) as u32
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
impl Sum for BufLen {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(BufLen::EMPTY, |acc, len| acc + len)
    }
}

pub trait Encode<T = Self> {
    type Error;
    fn check_len(&self) -> BufLen;
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error>;
}

pub trait Decode<'buf, T = Self> {
    type Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized;
}

/// The value is the 32-bit value of the signed int.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[allow(non_camel_case_types)]
pub struct uint(pub u32);

#[derive(Debug, Clone, Copy)]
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
impl Encode<uint> for u32 {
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
            ptr.write(*self);
            Ok(())
        }
    }
}
impl Decode<'_, uint> for u32 {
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
            Ok(ptr.read())
        }
    }
}

/// Signed 24.8 decimal numbers.
/// It is a signed decimal type which offers a sign bit, 23 bits of
/// integer precision and 8 bits of decimal precision. This is exposed as an opaque struct with
/// conversion helpers to and from double and int on the C API side.
#[derive(Debug, Clone, Copy)]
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
#[derive(Debug, Clone, Copy)]
pub struct array<'a>(pub &'a [u8]);

impl<'a> Encode<array<'a>> for array<'_> {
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
impl<'a, 'buf> Decode<'buf, array<'a>> for array<'buf> {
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

impl<'a> fmt::Debug for string<'a> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("string").field(&self.0.as_bstr()).finish()
    }
}

impl<'a> Encode<string<'a>> for string<'_> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        array(self.0).check_len()
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        array(self.0).encode(buf)
    }
}
impl<'a, 'buf> Decode<'buf, string<'a>> for string<'buf> {
    type Error = Error;

    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        array::decode(buf).map(|array(buf)| string(buf))
    }
}

impl<'a> Encode<string<'a>> for &str {
    type Error = Error;

    fn check_len(&self) -> BufLen {
        BufLen::with_data(1 + (self.len() + 1).div_ceil(4))
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        unsafe {
            let len_ptr = buf
                .data
                .split_arr::<1>()
                .ok_or_else(|| Error::too_short(BufLen::with_data(1), buf))?
                .cast::<u32>();

            let len = self.len().div_ceil(4);
            let contents_ptr = buf
                .data
                .split_at(len)
                .ok_or_else(|| Error::too_short(BufLen::with_data(len), buf))?
                .cast::<u8>();
            let padding_ptr = contents_ptr.add(self.len());

            len_ptr
                .write(TryInto::<u32>::try_into(self.len() + 1).expect("slice has to be shorter than u32::MAX bytes"));
            contents_ptr.copy_from(self.as_ptr(), self.len());
            let padding_plus_nul = align_len::<4>(self.len() as u32 + 1) + 1;
            padding_ptr.write_bytes(0, padding_plus_nul as usize);

            Ok(())
        }
    }
}

impl<'a, 'buf> Decode<'buf, string<'a>> for &'buf str {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        let string(str) = string::decode(buf)?;
        let (Some(b'\0') | None) = str.last() else {
            return Err(Error::CustomMessage { msg: "expected null terminator at the end of the string" });
        };

        str::from_utf8(&str[..(str.len() - 1)]).map_err(|_| Error::CustomMessage { msg: "invalid UTF-8" })
    }
}

/// 32-bit object ID. A null value is represented with an ID of 0.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct object<I>(pub I, pub u32);
impl<I: Interface> object<I> {
    pub fn cast<T: Interface>(self) -> object<T> {
        object(T::DEFAULT, self.1)
    }
    pub fn to_newid(self) -> newid<I> {
        newid(self.0, self.1)
    }
}

impl<I: Interface> fmt::Debug for object<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("object").field(&I::NAME).field(&self.1).finish()
    }
}

impl<I> Eq for object<I> {}
impl<I> PartialEq for object<I> {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}
impl<I> Ord for object<I> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.1.cmp(&other.1)
    }
}
impl<I> PartialOrd for object<I> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<I: Interface> Display for object<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("object") //
            .field(&format_args!("{}", I::NAME))
            .field(&self.1)
            .finish()
    }
}

impl<I> Encode<Option<object<I>>> for Option<object<I>> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        BufLen::with_data(1)
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        uint(self.as_ref().map(|obj| obj.1).unwrap_or(0)).encode(buf)
    }
}
impl<I: Interface> Decode<'_, Option<object<I>>> for Option<object<I>> {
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
        uint(self.1).encode(buf)
    }
}
impl<I: Interface> Decode<'_, object<I>> for object<I> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        Ok(object(I::DEFAULT, uint::decode(buf)?.0))
    }
}

/// The 32-bit object ID.
/// Generally, the interface used for the new object is inferred from the xml,
/// but in the case where it’s not specified, a new_id is preceded by a string specifying the
/// interface name, and a uint specifying the version.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct newid<I>(pub I, pub u32);

impl<I: Interface> fmt::Debug for newid<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("newid").field(&I::NAME).field(&self.1).finish()
    }
}

impl<I: Interface> newid<I> {
    pub fn cast<O: Interface>(self) -> newid<O> {
        newid(O::DEFAULT, self.1)
    }
    pub fn to_obj(self) -> object<I> {
        object(self.0, self.1)
    }
}

impl<I> Eq for newid<I> {}
impl<I> PartialEq for newid<I> {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}
impl<I> Ord for newid<I> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.1.cmp(&other.1)
    }
}
impl<I> PartialOrd for newid<I> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<I: Interface> Display for newid<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("newid") //
            .field(&format_args!("{}", I::NAME))
            .field(&self.1)
            .finish()
    }
}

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
#[derive(Debug, Clone, Copy)]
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
impl<Interface, Version, Id> Encode<newid_dyn<'_>> for (Interface, Version, Id)
where
    Interface: Encode<string<'static>, Error: From<Version::Error> + From<Id::Error>>,
    Version: Encode<uint>,
    Id: Encode<newid<()>>,
{
    type Error = Interface::Error;
    fn check_len(&self) -> BufLen {
        BufLen::default() + self.0.check_len() + self.1.check_len() + self.2.check_len()
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        self.0.encode(buf)?;
        self.1.encode(buf)?;
        self.2.encode(buf)?;
        Ok(())
    }
}
impl<'a, Interface, Version, Id> Decode<'a, newid_dyn<'_>> for (Interface, Version, Id)
where
    Interface: Decode<'a, string<'static>, Error: From<Version::Error> + From<Id::Error>>,
    Version: Decode<'a, uint>,
    Id: Decode<'a, newid<()>>,
{
    type Error = Interface::Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        <(Interface, Version, Id) as Decode<(string, uint, newid<()>)>>::decode(buf)
    }
}

/// The file descriptor is not stored in the message buffer, but in the ancillary data of the UNIX
/// domain socket message (msg_control).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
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

macro_rules! impl_encode {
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
macro_rules! impl_decode {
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
impl_tuple_list!(impl_encode);
impl_tuple_list!(impl_decode);

#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct message_header<I = ()> {
    pub object_id: object<I>,
    pub datalen: u16,
    pub opcode: u16,
}

impl<I: Interface> fmt::Debug for message_header<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("message_header")
            .field("object_id", &self.object_id)
            .field("datalen", &self.datalen)
            .field("opcode", &self.opcode)
            .finish()
    }
}

impl<I: Interface> Encode for message_header<I> {
    type Error = Error;
    fn check_len(&self) -> BufLen {
        Self::LEN
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        self.object_id.encode(buf)?;
        let Self { datalen, opcode, .. } = self;
        uint((*datalen as u32) << 16 | (*opcode as u32)).encode(buf)
    }
}
impl<I: Interface> Decode<'_> for message_header<I> {
    type Error = Error;
    fn decode(buf: &mut Buf) -> Result<Self, Self::Error>
    where
        Self: Sized,
    {
        let object_id = <object<I> as Decode>::decode(buf)?;
        let val = <uint as Decode>::decode(buf)?.0;

        Ok(Self {
            //
            object_id,
            datalen: (val >> 16) as u16,
            opcode: (val & ((1 << 16) - 1)) as u16,
        })
    }
}

impl<I> message_header<I> {
    pub const LEN: BufLen = BufLen::with_data(2);

    pub fn content_len(&self) -> BufLen {
        assert!(self.datalen.is_multiple_of(4) && 8 <= self.datalen);
        let data = self.datalen / 4 - 2;

        BufLen::with_data(data as usize)
    }

    pub fn new_for_msg<M: Message<Interface = I> + Encode<M::Signature>>(object_id: object<I>, msg: &M) -> Self {
        message_header {
            object_id,
            datalen: <message_header>::LEN.data_in_bytes_u16() + msg.check_len().data_in_bytes_u16(),
            opcode: M::OPCODE,
        }
    }
}

impl message_header {
    pub fn cast<I: Interface>(self) -> message_header<I> {
        message_header { object_id: object(I::DEFAULT, self.object_id.1), datalen: self.datalen, opcode: self.opcode }
    }
}

#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct message<M: Message>(pub object<M::Interface>, pub M);

impl<M> Encode for message<M>
where
    M: Message + Encode<M::Signature, Error: From<Error>>,
{
    type Error = M::Error;

    fn check_len(&self) -> BufLen {
        <message_header>::LEN + self.1.check_len()
    }
    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        let hdr = message_header::new_for_msg(self.0, &self.1);

        hdr.encode(buf)?;
        self.1.encode(buf)
    }
}

#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
pub struct message_as<M: Message, T: Encode<M::Signature, Error: From<Error>>>(
    pub object<M::Interface>,
    pub T,
    pub PhantomData<M>,
);

impl<M, T> Encode<message<M>> for message_as<M, T>
where
    M: Message,
    T: Encode<M::Signature, Error: From<Error>>,
{
    type Error = T::Error;

    fn check_len(&self) -> BufLen {
        <message_header>::LEN + self.1.check_len()
    }

    fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
        let hdr = {
            let object_id = self.0;
            message_header {
                object_id,
                datalen: <message_header>::LEN.data_in_bytes_u16() + self.1.check_len().data_in_bytes_u16(),
                opcode: M::OPCODE,
            }
        };

        hdr.encode(buf)?;
        self.1.encode(buf)
    }
}
