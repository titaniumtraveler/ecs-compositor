use crate::{
    Interface, RawSliceExt,
    primitives::{Result, Value},
    string, uint,
    wl_display::{self, enumeration::error},
};
use std::{marker::PhantomData, num::NonZero, os::unix::prelude::RawFd};

/// 32-bit object ID.
/// A null value is represented with an ID of 0.
///
/// Note that the Rust impl uses [`Option<Object<Object>>`] instead.
/// (And makes sure to provide a niche using [`NonZero<u32>`] to make sure that doesn't have any
/// runtime impact)
#[derive(Debug)]
pub struct object<I = ()> {
    pub id: NonZero<u32>,
    pub _marker: PhantomData<I>,
}

impl<I: Interface> PartialEq for object<I> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<I: Interface> Eq for object<I> {}
impl<I: Interface> PartialOrd for object<I> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.id.partial_cmp(&other.id)
    }
}
impl<I: Interface + Ord> Ord for object<I> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id().cmp(&other.id)
    }
}
impl<I: Interface + std::hash::Hash> std::hash::Hash for object<I> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}
impl<I: Interface> Copy for object<I> {}
impl<I: Interface> Clone for object<I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I: Interface> object<I> {
    pub const fn from_id(id: NonZero<u32>) -> Self {
        Self { id, _marker: PhantomData }
    }

    pub const fn cast<To: Interface>(self) -> object<To> {
        let object { id, _marker: _ } = self;

        object { id, _marker: PhantomData }
    }

    pub fn id(&self) -> NonZero<u32> {
        self.id
    }

    pub fn to_new_id(self) -> new_id<I> {
        new_id { id: self.id, _marker: self._marker }
    }

    pub fn err(self, err: I::Error, msg: &'static str) -> wl_display::event::error<I> {
        wl_display::event::error::new(self, err, msg)
    }
}

impl<I: Interface> Value<'_> for object<I> {
    const FDS: usize = 0;
    fn len(&self) -> u32 {
        4
    }

    unsafe fn read(data: &mut *const [u8], _: &mut *const [RawFd]) -> Result<Self> {
        let id = unsafe { read_id(data)? }.ok_or(error::invalid_method.msg("null object not allowed here"))?;

        Ok(Self { id, _marker: PhantomData })
    }

    unsafe fn write<'a>(&self, data: &mut *mut [u8], _: &mut *mut [RawFd]) -> Result<()> {
        unsafe { write_id(data, self.id.get())? }
        Ok(())
    }
}

impl<I: Interface> Value<'_> for Option<object<I>> {
    const FDS: usize = 0;
    fn len(&self) -> u32 {
        4
    }

    unsafe fn read(data: &mut *const [u8], _: &mut *const [RawFd]) -> Result<Self> {
        match unsafe { read_id(data)? } {
            None => Ok(None),
            Some(id) => Ok(Some(object { id, _marker: PhantomData })),
        }
    }

    unsafe fn write<'a>(&self, data: &mut *mut [u8], _: &mut *mut [RawFd]) -> Result<()> {
        unsafe {
            write_id(
                data,
                self.as_ref().map(|object| object.id.get()).unwrap_or(0),
            )?;
        }
        Ok(())
    }
}

/// The 32-bit object ID. Generally, the interface used for the new object is inferred from the
/// xml, but in the case where it's not specified, a new_id is preceded by a string specifying the
/// interface name, and a uint specifying the version.
#[derive(Debug)]
pub struct new_id<I = ()> {
    pub id: NonZero<u32>,
    pub _marker: PhantomData<I>,
}

impl<I: Interface> PartialEq for new_id<I> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<I: Interface> Eq for new_id<I> {}
impl<I: Interface> PartialOrd for new_id<I> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.id.partial_cmp(&other.id)
    }
}
impl<I: Interface + Ord> Ord for new_id<I> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id().cmp(&other.id)
    }
}
impl<I: Interface + std::hash::Hash> std::hash::Hash for new_id<I> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}
impl<I: Interface> Copy for new_id<I> {}
impl<I: Interface> Clone for new_id<I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I: Interface> new_id<I> {
    pub fn cast<To: Interface>(&self) -> new_id<To> {
        let new_id { id, _marker: _ } = *self;

        new_id { id, _marker: PhantomData }
    }

    pub fn id(&self) -> NonZero<u32> {
        self.id
    }

    pub fn to_object(&self) -> object<I> {
        object { id: self.id, _marker: self._marker }
    }

    pub fn err(self, err: I::Error, msg: &'static str) -> wl_display::event::error<I> {
        wl_display::event::error::new(self.to_object(), err, msg)
    }
}

impl<I: Interface> Value<'_> for new_id<I> {
    const FDS: usize = 0;
    fn len(&self) -> u32 {
        4
    }

    unsafe fn read(data: &mut *const [u8], _: &mut *const [RawFd]) -> Result<Self> {
        Ok(new_id {
            id: unsafe { read_id(data)?.ok_or(error::implementation.msg("id with value 0 is not allowed here"))? },
            _marker: PhantomData,
        })
    }

    unsafe fn write<'a>(&self, data: &mut *mut [u8], _: &mut *mut [RawFd]) -> Result<()> {
        unsafe { write_id(data, self.id.get())? }
        Ok(())
    }
}

pub struct new_id_dyn<'data> {
    pub name: string<'data>,
    pub version: uint,
    pub id: new_id,
}

impl<'data> Value<'data> for new_id_dyn<'data> {
    const FDS: usize = 0;
    fn len(&self) -> u32 {
        self.name.len() + self.version.len() + self.id.len()
    }

    unsafe fn read(data: &mut *const [u8], fds: &mut *const [RawFd]) -> Result<Self> {
        unsafe {
            Ok(Self { name: string::read(data, fds)?, version: uint::read(data, fds)?, id: new_id::read(data, fds)? })
        }
    }

    unsafe fn write(&self, data: &mut *mut [u8], fds: &mut *mut [RawFd]) -> Result<()> {
        unsafe {
            self.name.write(data, fds)?;
            self.version.write(data, fds)?;
            self.id.write(data, fds)?;
        }
        Ok(())
    }
}

unsafe fn read_id(data: &mut *const [u8]) -> Result<Option<NonZero<u32>>> {
    let u32 = unsafe {
        data.split_at(4)
            .ok_or(error::invalid_method.msg("failed to read object id"))?
            .cast::<u32>()
            .read()
    };

    Ok(NonZero::new(u32))
}

unsafe fn write_id(data: &mut *mut [u8], id: u32) -> Result<()> {
    unsafe {
        data.split_at(4)
            .ok_or(error::implementation.msg("not enough write buffer space"))?
            .cast::<u32>()
            .write(id);
    }
    Ok(())
}
