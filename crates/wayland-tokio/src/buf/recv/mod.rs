use crate::buf::{
    macros::gen_bitfield,
    recv::positions::{Borrowed, Field, FieldStorage, FieldValue, Ringbuf, Shared},
    span::Span,
};
use bitfield::{bitfield, bitfield_fields};
use ecs_compositor_core::message_header;
use phasesync::WrappingU6;
use std::{
    cell::UnsafeCell,
    fmt::{self, Debug},
    num::NonZero,
    os::fd::RawFd,
    ptr::slice_from_raw_parts_mut,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

pub use self::{
    io::RecvState,
    recv_handle::{BufSpan, RecvHandle},
};

const SLOT_CHUNK_MAX: usize = SLOT_CHUNK_LEN - 1;
const SLOT_CHUNK_LEN: usize = 1 << Info::FIELDS.slot_chunk.len as usize;

type Phasesync = phasesync::Phasesync<SLOT_CHUNK_MAX, SLOT_CHUNK_LEN>;
type Pos = phasesync::Pos<SLOT_CHUNK_MAX>;
type WrappingUsize = phasesync::WrappingUsize<SLOT_CHUNK_MAX>;

pub mod io;
pub mod positions;
pub mod recv_handle;
pub mod recv_stream;

pub struct RecvBuf {
    pub slot_buf: Phasesync,
    pub data: UnsafeCell<[u32; (1 << Info::FIELDS.data.len) / size_of::<u32>()]>,
    pub ctrl: UnsafeCell<[RawFd; 1 << Info::FIELDS.ctrl.len]>,
    pub shared: SharedState,
    pub unshared: Mutex<RecvState>,
}

unsafe impl Send for RecvBuf {}
unsafe impl Sync for RecvBuf {}

impl Debug for RecvBuf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct Display<T>(T);
        impl<T: fmt::Display> Debug for Display<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let s = &self.0;
                match f.alternate() {
                    false => write!(f, "{s}"),
                    true => write!(f, "{s:#}"),
                }
            }
        }

        f.debug_struct("RecvBuf")
            .field("slot_buf", &Display(&self.slot_buf))
            .field("data", &self.data)
            .field("ctrl", &self.ctrl)
            .field("shared", &self.shared)
            .field("unshared", &self.unshared)
            .finish()
    }
}

type RecvRef<'a> = &'a RecvBuf;

impl Ringbuf for RecvBuf {
    type Phasesync = Phasesync;
    type Pos = Pos;
    type WrappingUsize = WrappingUsize;

    fn phasesync(&self) -> &Phasesync {
        &self.slot_buf
    }
}

pub struct SharedState {
    pub wait: Borrowed<RecvBuf, Wait, AtomicU64>,
    pub free: Shared<RecvBuf, Free, AtomicU64>,
}

impl Debug for SharedState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedState")
            .field("wait", &Info(self.wait.value.load(Relaxed)))
            .field("free", &Info(self.free.value.load(Relaxed)))
            .finish()
    }
}

#[derive(Debug)]
pub struct Wait;

#[derive(Debug)]
pub struct Free;

impl<Buf: Ringbuf<Phasesync = Phasesync, Pos = Pos>, Storage: FieldStorage<Value = u64>> FieldValue<Buf, Storage>
    for Info
{
    fn from_storage(val: <Storage as FieldStorage>::Value) -> Self {
        Info(val)
    }

    fn to_storage(self) -> <Storage as FieldStorage>::Value {
        self.0
    }

    fn get_pos(self) -> Buf::Pos {
        self.slot_pos()
    }

    fn set_pos(mut self, pos: Buf::Pos) -> Self {
        self.set_slot_pos(pos);
        self
    }

    fn get_all_slots_dead(self) -> bool {
        self.all_slots_dead()
    }

    fn set_all_slots_dead(mut self, all_slots_dead: bool) -> Self {
        Info::set_all_slots_dead(&mut self, all_slots_dead);
        self
    }
}

impl Field<RecvBuf> for Wait {
    type Storage = AtomicU64;
    type Value = Info;
    type Next = Free;

    fn get_ref(buf: &RecvBuf) -> &AtomicU64 {
        &buf.shared.wait.value
    }
}
impl Field<RecvBuf> for Free {
    type Storage = AtomicU64;
    type Value = Info;
    type Next = Wait;

    fn get_ref(buf: &RecvBuf) -> &AtomicU64 {
        &buf.shared.free.value
    }
}

// pub struct RecvBuf {
//     slot_buf: Phasesync,
//     data_buf: [u32; (1 << Info::FIELDS.data.len as usize) / size_of::<u32>()],
//     ctrl_buf: [RawFd; 1 << Info::FIELDS.ctrl.len as usize],
//
//     atomic_state: AtomicState,
// }

impl Default for RecvBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl RecvBuf {
    pub fn new() -> Self {
        Self {
            slot_buf: Phasesync::new(),
            data: UnsafeCell::new([0; _]),
            ctrl: UnsafeCell::new([0; _]),
            shared: SharedState {
                free: Shared::new(AtomicU64::new(Info(0).0)),
                wait: Borrowed::new(AtomicU64::new(Info(0).with_all_slots_dead(true).0)),
            },
            unshared: Mutex::new(RecvState::new()),
        }
    }
}

// impl Default for RecvBuf {
//     fn default() -> Self {
//         Self::new()
//     }
// }
//
// impl RecvBuf {
//     pub fn new() -> Self {
//         Self {
//             slot_buf: Phasesync::new(),
//             data_buf: [0; _],
//             ctrl_buf: [0; _],
//             atomic_state: AtomicState {
//                 free: AtomicInfo::new(Info(0).0),
//                 wait: AtomicInfo::new(Info(0).with_all_slots_dead(true).0),
//             },
//         }
//     }
// }
//
// /// # Invariant
// /// It guaranteed that `*mut RecvBuf` is always valid.
// #[derive(Debug, Clone, Copy)]
// pub struct RecvRef(*mut RecvBuf);
//
// pub struct AtomicState {
//     pub free: AtomicInfo,
//     pub wait: AtomicInfo,
// }
//
// impl Debug for AtomicState {
//     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
//         f.debug_struct("AtomicState")
//             .field("free", &Info(self.free.load(Relaxed)))
//             .field("wait", &Info(self.wait.load(Relaxed)))
//             .finish()
//     }
// }

fn buf_slice<T>(buf: *mut T, offset: usize, len: usize) -> *mut [T] {
    unsafe { slice_from_raw_parts_mut(buf.add(offset), len) }
}

impl RecvBuf {
    fn data(&self) -> *mut u8 {
        self.ctrl.get().cast()
    }

    fn data_slice(&self, data: usize, data_len: usize) -> *mut [u8] {
        buf_slice(self.data(), data, data_len)
    }

    fn ctrl(&self) -> *mut RawFd {
        self.data.get().cast()
    }

    fn ctrl_slice(&self, ctrl: usize, ctrl_len: usize) -> *mut [i32] {
        buf_slice(self.ctrl(), ctrl, ctrl_len)
    }
}
// impl RecvRef {
//     /// # Safety
//     /// Caller has to guarantee that the [`RecvBuf`] is valid and all derived [`RecvHandle`] are
//     /// dropped **before** its resources are released!
//     ///
//     /// Read as: All [`RecvHandle`]s contain a reference to [`RecvBuf`], so dropping it before the
//     /// handles is instant undefined behavior!
//     pub unsafe fn new(buf: *mut RecvBuf) -> Self {
//         Self(buf)
//     }
//
//     pub fn atomic_state<'a>(self) -> &'a AtomicState {
//         unsafe { &(*self.0).atomic_state }
//     }
//
//     fn slot_buf<'a>(self) -> &'a Phasesync {
//         unsafe { &(*self.0).slot_buf }
//     }
//
//     fn data(self) -> *mut u8 {
//         unsafe { &raw mut (*self.0).data_buf as _ }
//     }
//
//     fn data_slice(&self, data: usize, data_len: usize) -> *mut [u8] {
//         buf_slice(self.data(), data, data_len)
//     }
//
//     fn ctrl(self) -> *mut RawFd {
//         unsafe { &raw mut (*self.0).ctrl_buf as _ }
//     }
//
//     fn ctrl_slice(&self, ctrl: usize, ctrl_len: usize) -> *mut [i32] {
//         buf_slice(self.ctrl(), ctrl, ctrl_len)
//     }
// }
//
// type AtomicInfo = AtomicU64;

bitfield! {
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Info(u64);
    impl new;
}

gen_bitfield! {
    struct Info

    {
        let wayland_min_len = message_header::DATA_LEN as usize;
        let wayland_max_len = 1 << 16;

        let data_buf_len = wayland_max_len * 4;
    }

    pub u32, slot_chunk, set_slot_chunk, with_slot_chunk = data_buf_len / wayland_min_len / 64;
    pub u8,  slot_index, set_slot_index, with_slot_index = 64;

    pub u32, data,       set_data,       with_data       = data_buf_len;
    pub u16, ctrl,       set_ctrl,       with_ctrl       = 1024;
}

impl ::std::fmt::Debug for Info {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        f.debug_struct("Info") //
            .field("slot_chunk", &self.slot_chunk())
            .field("slot_index", &self.slot_index())
            .field("data", &self.data())
            .field("ctrl", &self.ctrl())
            .field("all_slots_dead", &self.all_slots_dead())
            .finish()
    }
}

impl Info {
    pub fn slot_pos(&self) -> Pos {
        Pos {
            //
            chunk: WrappingUsize::new(self.slot_chunk() as usize),
            index: WrappingU6::new(self.slot_index()),
        }
    }
    pub fn set_slot_pos(&mut self, pos: Pos) {
        self.set_slot_chunk(*pos.chunk as u32);
        self.set_slot_index(*pos.index);
    }
    pub fn with_slot_pos(&mut self, pos: Pos) -> &mut Self {
        self.set_slot_pos(pos);
        self
    }

    bitfield_fields! {
        pub u8, all_slots_dead, set_all_slots_dead: Info::FIELDS.ctrl.msb as usize + 1;
    }

    pub fn with_all_slots_dead(&mut self, value: bool) -> &mut Self {
        self.set_all_slots_dead(value);
        self
    }
}

const DATA_HOLD: u32 = (1 << Info::FIELDS.data.len) - (1 << 16);
const CTRL_HOLD: u16 = (1 << Info::FIELDS.ctrl.len) - 16;

#[derive(Debug)]
struct Spans {
    data: Span<{ DATA_HOLD as usize }, u8>,
    ctrl: Span<{ CTRL_HOLD as usize }, RawFd>,
}

impl Spans {
    pub fn new(free: Info, next: Info, data_hold: Option<NonZero<u32>>, ctrl_hold: Option<NonZero<u16>>) -> Self {
        Self {
            data: Span {
                free: free.data() as usize,
                next: next.data() as usize,
                hold: data_hold.map(NonZero::get).unwrap_or(0) as usize,
                ..Default::default()
            },
            ctrl: Span {
                free: free.ctrl() as usize,
                next: next.ctrl() as usize,
                hold: ctrl_hold.map(NonZero::get).unwrap_or(0) as usize,
                ..Default::default()
            },
        }
    }
}

// #[test]
// fn list_consts() {
//     println!("{:#?}", Info::FIELDS);
//     println!("{:#X}", size_of::<usize>());
//     println!("{:#X}", size_of::<RecvBuf>());
//
//     println!(
//         "page count: {0:}, {0:#x}",
//         size_of::<RecvBuf>().div_ceil(0x1000)
//     );
//
//     println!("fields: {:?}", Info::FIELDS);
// }
