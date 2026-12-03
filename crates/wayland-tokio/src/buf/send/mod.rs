use crate::buf::{
    AsyncSend, IoCount,
    recv::{BufSpan, Info},
};
use ecs_compositor_core::{
    RawSliceExt,
    new::{Buf, BufLen, Encode, Message, message, message_header, object},
};
use libc::iovec;
use phasesync::{CarryingAdd, FreeReturn, chunk_iter::ChunkInfo, helpers::try_while};
use std::{
    cell::UnsafeCell,
    cmp::Ordering,
    collections::VecDeque,
    fmt::{self, Debug, Display},
    io,
    num::NonZero,
    os::fd::RawFd,
    pin::Pin,
    ptr,
    sync::{
        Mutex, TryLockError,
        atomic::{
            AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    task::{Context, Poll, Waker, ready},
};
use tracing::{instrument, trace};

const SLOT_CHUNK_MAX: usize = SLOT_CHUNK_LEN - 1;
const SLOT_CHUNK_LEN: usize = 1 << Info::FIELDS.slot_chunk.len as usize;

type Phasesync = phasesync::Phasesync<SLOT_CHUNK_MAX, SLOT_CHUNK_LEN>;
type Pos = phasesync::Pos<SLOT_CHUNK_MAX>;
type WrappingUsize = phasesync::WrappingUsize<SLOT_CHUNK_MAX>;

pub struct SendBuf {
    pub(crate) slot_buf: Phasesync,
    pub(crate) data: UnsafeCell<[u32; (1 << Info::FIELDS.data.len) / size_of::<u32>()]>,
    pub(crate) ctrl: UnsafeCell<[RawFd; 1 << Info::FIELDS.ctrl.len]>,
    pub(crate) shared: SharedState,
    pub(crate) send_state: Mutex<SendState>,
    pub(crate) wakers: Mutex<SendWakers>,
}

impl Debug for SendBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SendBuf")
            // .field("slot_buf", &self.slot_buf)
            .field("data", &self.data)
            .field("ctrl", &self.ctrl)
            .field("shared", &self.shared)
            // .field("unshared", &self.unshared)
            .finish()
    }
}

impl SendBuf {
    pub fn new() -> Self {
        Self {
            //
            slot_buf: Phasesync::new(),
            data: UnsafeCell::new([0; _]),
            ctrl: UnsafeCell::new([0; _]),
            shared: SharedState {
                //
                acquire: AtomicU64::new(
                    Info::new()
                        .with_slot_pos(<Pos as CarryingAdd>::ZERO)
                        .with_data(0)
                        .with_ctrl(0)
                        .with_all_slots_dead(true)
                        .0,
                ),
                commit: AtomicU64::new(
                    Info::new()
                        .with_slot_pos(<Pos as CarryingAdd>::ZERO)
                        .with_data(0)
                        .with_ctrl(0)
                        .with_all_slots_dead(false)
                        .0,
                ),
                free: AtomicU64::new(
                    Info::new()
                        .with_slot_pos(<Pos as CarryingAdd>::ZERO)
                        .with_data(0)
                        .with_ctrl(0)
                        .with_all_slots_dead(false)
                        .0,
                ),

                data_wrap: AtomicU64::new(0),
                ctrl_wrap: AtomicU64::new(0),
            },
            send_state: Mutex::new(SendState { is_sock_closed: false }),
            wakers: Mutex::new(SendWakers {
                //
                waiting_on_buf: VecDeque::new(),
                waiting_on_flush: VecDeque::new(),
            }),
        }
    }
}

impl Default for SendBuf {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl Send for SendBuf {}
unsafe impl Sync for SendBuf {}

pub struct SharedState {
    pub acquire: AtomicU64,
    pub data_wrap: AtomicU64,
    pub ctrl_wrap: AtomicU64,
    pub commit: AtomicU64,
    pub free: AtomicU64,
}

impl Debug for SharedState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedState")
            .field("acquire", &Info(self.acquire.load(Relaxed)))
            .field("commit", &Info(self.commit.load(Relaxed)))
            .field("free", &Info(self.free.load(Relaxed)))
            .field("data_wrap", &NonZero::new(self.data_wrap.load(Relaxed)))
            .field("ctrl_wrap", &NonZero::new(self.ctrl_wrap.load(Relaxed)))
            .finish()
    }
}

pub struct SendState {
    pub is_sock_closed: bool,
}

pub struct SendWakers {
    pub waiting_on_buf: VecDeque<(Len, Waker)>,
    pub waiting_on_flush: VecDeque<(Info, Waker)>,
}

#[derive(Debug)]
pub struct Handle<'a> {
    buf: &'a SendBuf,
    from: Pos,
    free: Info,
    span: BufSpan,
}

impl Handle<'_> {
    pub(crate) fn get_buf(&self) -> Buf {
        let BufSpan { data, data_len, ctrl, ctrl_len, count: _ } = self.span;
        Buf {
            data: self.buf.data_slice(data as _, data_len as _).cast_slice(),
            ctrl: self.buf.ctrl_slice(ctrl as _, ctrl_len as _),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Len {
    pub data: u32,
    pub ctrl: u16,
    pub slot_count: usize,
}

impl From<BufLen> for Len {
    fn from(BufLen { data, ctrl }: BufLen) -> Self {
        let data = data * size_of::<u32>();
        let data = match data < (1 << Info::FIELDS.data.len) {
            true => data as _,
            false => panic!(
                "Message data too long.\nShould be smaller than \n\t`{expected}`\nBut is\n\t`{actual}`\n",
                expected = (1 << Info::FIELDS.data.len),
                actual = data,
            ),
        };
        let ctrl = match ctrl < (1 << Info::FIELDS.ctrl.len) {
            true => ctrl as _,
            false => panic!(
                "Message ctrl too long.\nShould be smaller than \n\t`{expected}`\nBut is\n\t`{actual}`\n",
                expected = (1 << Info::FIELDS.ctrl.len),
                actual = ctrl,
            ),
        };

        Self { data, ctrl, slot_count: 1 }
    }
}

impl SendBuf {
    #[instrument(level = "trace", skip(self), ret)]
    pub fn poll_acquire(&self, size: Len, cx: &mut Context<'_>) -> Poll<Handle<'_>> {
        match self.acquire(size) {
            Some(handle) => Poll::Ready(handle),
            None => {
                trace!(?size, "waiting on buffer");
                self.wakers.lock().unwrap().waiting_on_buf.push_back((size, cx.waker().clone()));
                Poll::Pending
            }
        }
    }

    pub fn acquire(&self, size: Len) -> Option<Handle<'_>> {
        let free = Info(self.shared.free.load(Acquire));

        let mut old_acquire = Info(self.shared.acquire.load(Acquire));

        let mut new_acquire;
        let mut data_wrap;
        let mut ctrl_wrap;

        loop {
            data_wrap = None;
            ctrl_wrap = None;
            new_acquire = {
                // check data order
                // acquire.data + len.data
                let new_data = match free.data() <= old_acquire.data() {
                    true => {
                        let new_data = old_acquire.data() + size.data;
                        match new_data < (1 << Info::FIELDS.data.len) {
                            true => new_data,
                            false => match size.data < free.data() {
                                true => {
                                    data_wrap = Some(old_acquire.data());
                                    size.data
                                }
                                false => return None,
                            },
                        }
                    }
                    false => {
                        let new_data = old_acquire.data() + size.data;
                        match new_data < free.data() {
                            true => new_data,
                            false => return None,
                        }
                    }
                };

                // check ctrl order
                // acquire.ctrl + len.ctrl
                let new_ctrl = match free.ctrl() <= old_acquire.ctrl() {
                    true => {
                        let new_ctrl = old_acquire.ctrl() + size.ctrl;
                        match new_ctrl < (1 << Info::FIELDS.ctrl.len) {
                            true => new_ctrl,
                            false => match size.ctrl < free.ctrl() {
                                true => {
                                    ctrl_wrap = Some(old_acquire.ctrl());
                                    size.ctrl
                                }
                                false => return None,
                            },
                        }
                    }
                    false => {
                        let new_ctrl = old_acquire.ctrl() + size.ctrl;
                        match new_ctrl < free.ctrl() {
                            true => new_ctrl,
                            false => return None,
                        }
                    }
                };

                let new_pos = match free.slot_pos() <= old_acquire.slot_pos() {
                    true => {
                        let (new_pos, did_carry) =
                            old_acquire.slot_pos().carrying_add(WrappingUsize::new(size.slot_count), false);
                        match !did_carry {
                            true => new_pos,
                            false => {
                                let new_pos = <Pos as CarryingAdd>::ZERO + WrappingUsize::new(size.slot_count);
                                match new_pos < free.slot_pos() {
                                    true => new_pos,
                                    false => return None,
                                }
                            }
                        }
                    }
                    false => {
                        let (new_pos, did_carry) =
                            old_acquire.slot_pos().carrying_add(WrappingUsize::new(size.slot_count), false);
                        match !did_carry && new_pos < free.slot_pos() {
                            true => new_pos,
                            false => return None,
                        }
                    }
                };
                *Info::new()
                    .with_slot_pos(new_pos)
                    .with_data(new_data)
                    .with_ctrl(new_ctrl)
                    .with_all_slots_dead(false)
            };

            // update acquire
            match self
                .shared
                .acquire
                .compare_exchange(old_acquire.0, new_acquire.0, Release, Acquire)
            {
                Ok(_) => break,
                Err(err) => {
                    old_acquire = Info(err);
                    continue;
                }
            }
        }

        // commit data/ctrl wrap
        if let Some(data) = data_wrap {
            debug_assert_eq!(self.shared.data_wrap.load(Acquire), 0);
            self.shared.data_wrap.store(data.into(), Release);
        }
        if let Some(ctrl) = ctrl_wrap {
            debug_assert_eq!(self.shared.ctrl_wrap.load(Acquire), 0);
            self.shared.ctrl_wrap.store(ctrl.into(), Release);
        }

        // check `all_slots_dead`
        if old_acquire.all_slots_dead() {
            let chunk = self.slot_buf.load_chunk(ChunkInfo::from(old_acquire.slot_pos()));
            // set first bit of our slots to false
            try_while(chunk.chunk, chunk.val, |_| true, |val| val & !chunk.mask);
        }

        Some(Handle {
            buf: self,
            from: old_acquire.slot_pos(),
            free: new_acquire,
            span: BufSpan {
                data: match data_wrap.is_none() {
                    true => old_acquire.data() as usize,
                    false => 0,
                },
                data_len: size.data as usize,
                ctrl: match ctrl_wrap.is_none() {
                    true => old_acquire.ctrl() as usize,
                    false => 0,
                },
                ctrl_len: size.ctrl as usize,
                count: size.slot_count,
            },
        })
    }

    pub fn commit(&self, handle: Handle<'_>) {
        {
            let from = handle.from;
            let upto = handle.free.slot_pos();

            if self.slot_buf.fast_path(handle.from..=upto) {
                trace!("fast_path");
                return;
            }
            self.slot_buf.reset_slots(from..=upto);
        }

        let mut new_commit = handle.free;
        let mut old_acquire = Info(self.shared.acquire.load(Acquire));
        loop {
            if let FreeReturn::AllSlotsDead = self.slot_buf.set_in_search_range(
                (new_commit.slot_pos() + WrappingUsize::new(1))..=old_acquire.slot_pos(),
                |new_pos| {
                    new_commit = *new_commit.with_slot_pos(new_pos);
                    self.shared.commit.store(new_commit.0, Release);
                },
            ) {
                new_commit = *new_commit
                    .with_slot_pos(old_acquire.slot_pos())
                    .with_data(old_acquire.data())
                    .with_ctrl(old_acquire.ctrl())
                    .with_all_slots_dead(false);
                self.shared.commit.store(new_commit.0, Release);

                let new_acquire = *old_acquire.clone().with_all_slots_dead(true);
                match self
                    .shared
                    .acquire
                    .compare_exchange(old_acquire.0, new_acquire.0, Release, Acquire)
                {
                    Ok(_) => {
                        trace!("all_slots_dead");
                        return;
                    }
                    Err(err) => {
                        debug_assert!(old_acquire.slot_pos() != Info(err).slot_pos());
                        old_acquire = Info(err);
                    }
                }
            }
        }
    }
}

impl<'buf> Handle<'buf> {
    pub fn commit(self) {
        self.buf.commit(self);
    }
}

const IOVEC_NULL: iovec = iovec { iov_base: ptr::null_mut(), iov_len: 0 };
fn slice_into_iovec<T>(slice: *mut [T]) -> iovec {
    iovec { iov_base: slice.cast(), iov_len: slice.len() * size_of::<T>() }
}

#[derive(Debug)]
pub struct ErrorSocketWasClosed;

impl std::error::Error for ErrorSocketWasClosed {}
impl Display for ErrorSocketWasClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("socket was closed")
    }
}

impl SendBuf {
    fn data_slice(&self, data: u32, data_len: u32) -> *mut [u8] {
        unsafe { ptr::slice_from_raw_parts_mut(self.data.get().cast::<u8>().add(data as _), data_len as _) }
    }
    fn data_iovec(&self, data: u32, data_len: u32) -> iovec {
        slice_into_iovec(self.data_slice(data, data_len))
    }
    fn ctrl_slice(&self, ctrl: u16, ctrl_len: u16) -> *mut [RawFd] {
        unsafe {
            ptr::slice_from_raw_parts_mut(
                self.ctrl.get().cast::<RawFd>().add(ctrl as _),
                ctrl_len as _,
            )
        }
    }
    fn ctrl_iovec(&self, ctrl: u16, ctrl_len: u16) -> iovec {
        slice_into_iovec(self.ctrl_slice(ctrl, ctrl_len))
    }

    #[instrument(level = "trace", skip(sock), ret)]
    pub fn poll_send<Sock: AsyncSend>(&self, mut sock: Pin<&mut Sock>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut state = match self.send_state.try_lock() {
            Ok(lock) => lock,
            Err(TryLockError::WouldBlock) => {
                trace!("would block");
                return Poll::Ready(Ok(()));
            }
            Err(TryLockError::Poisoned(err)) => panic!("{err:?}"),
        };

        if state.is_sock_closed {
            return Poll::Ready(Err(io::Error::other(ErrorSocketWasClosed)));
        }

        match ready!(self.send(&mut state, sock.as_mut(), cx))? {
            false => Poll::Ready(Ok(())),
            true => {
                state.is_sock_closed = true;
                Poll::Ready(Err(io::Error::other(ErrorSocketWasClosed)))
            }
        }
    }

    pub fn send<Sock: AsyncSend>(
        &self,
        _state: &mut SendState,
        mut sock: Pin<&mut Sock>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<bool>> {
        // TODO: wrap this in a loop and re-load `commit` in case there are new messages to send
        let free = Info(self.shared.free.load(Acquire));
        let commit = Info(self.shared.commit.load(Acquire));

        let data_buf = &mut [IOVEC_NULL; 2];
        let ctrl_buf = &mut [IOVEC_NULL; 2];
        let mut data_wrap: Option<u32> = None;
        let mut ctrl_wrap: Option<u16> = None;

        let mut data = match free.data().cmp(&commit.data()) {
            Ordering::Equal => {
                return Poll::Ready(Ok(false));
            }

            // .. free °°° commit ..
            Ordering::Less => {
                let len = commit.data() - free.data();

                data_buf[0] = self.data_iovec(free.data(), len);
                &mut data_buf[..1]
            }
            // °° commit ... free °° wrap ..
            Ordering::Greater => {
                let wrap = self.shared.data_wrap.load(Acquire) as _;
                debug_assert!(wrap != 0 && commit.data() <= wrap);
                data_wrap = Some(wrap);

                match free.data() == wrap {
                    true => {
                        data_buf[0] = self.data_iovec(0, free.data());
                        &mut data_buf[..1]
                    }
                    false => {
                        data_buf[0] = self.data_iovec(free.data(), wrap - free.data());
                        data_buf[1] = self.data_iovec(0, commit.data());
                        &mut data_buf[..2]
                    }
                }
            }
        };

        let mut ctrl = match free.ctrl().cmp(&commit.ctrl()) {
            Ordering::Equal => &mut ctrl_buf[..0],

            // .. free °°° commit ..
            Ordering::Less => {
                let len = commit.ctrl() - free.ctrl();

                ctrl_buf[0] = self.ctrl_iovec(free.ctrl(), len);
                &mut ctrl_buf[..1]
            }
            // °° commit ... free °° wrap ..
            Ordering::Greater => {
                let wrap = self.shared.ctrl_wrap.load(Acquire) as _;
                debug_assert!(wrap != 0 && free.ctrl() <= wrap);
                ctrl_wrap = Some(wrap);

                match free.ctrl() == wrap {
                    true => {
                        ctrl_buf[0] = self.ctrl_iovec(0, commit.ctrl());
                        &mut ctrl_buf[..1]
                    }
                    false => {
                        ctrl_buf[0] = self.ctrl_iovec(free.ctrl(), wrap - free.ctrl());
                        ctrl_buf[1] = self.ctrl_iovec(0, commit.ctrl());
                        &mut ctrl_buf[..2]
                    }
                }
            }
        };

        let mut written = IoCount { data: 0, ctrl: 0 };
        let mut is_sock_closed = false;

        let mut err = None;
        while let Poll::Ready(res) = sock.as_mut().poll_send(&mut data, &mut ctrl, cx) {
            match res {
                Ok(IoCount { data: 0, ctrl: 0 }) => is_sock_closed = true,
                Ok(count) => written += count,
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
            if data.is_empty() {
                break;
            }
        }

        // commit back to free
        #[allow(clippy::identity_op)]
        match written {
            IoCount { data: 0, ctrl: 0 } => {}
            IoCount { data, ctrl } => {
                let data = data as u32;
                let ctrl = ctrl as u16;

                let new_data = match data_wrap {
                    // .. free °°° commit ..
                    None => {
                        let len = commit.data() - free.data();
                        debug_assert!(data <= len);
                        free.data() + data
                    }
                    // °° commit ... free °° wrap ..
                    Some(wrap) => {
                        let wrap_len = wrap - free.data();
                        match data < wrap_len {
                            true => free.data() + data,
                            // °° (data - len) .. commit .. free °° wrap ..
                            false => {
                                self.shared.data_wrap.store(0, Release);
                                let len = 0 + data - wrap_len;
                                debug_assert!(len <= commit.data());
                                len
                            }
                        }
                    }
                };

                let new_ctrl = match ctrl_wrap {
                    // .. free °°° commit ..
                    None => {
                        let len = commit.ctrl() - free.ctrl();
                        debug_assert!(ctrl <= len);
                        free.ctrl() + ctrl
                    }
                    // °° commit ... free °° wrap ..
                    Some(wrap) => {
                        let wrap_len = wrap - free.ctrl();
                        match ctrl < wrap_len {
                            true => free.ctrl() + ctrl,
                            // °° (ctrl - len) .. commit .. free °° wrap ..
                            false => {
                                self.shared.ctrl_wrap.store(0, Release);
                                let len = 0 + ctrl - wrap_len;
                                debug_assert!(len <= commit.ctrl());
                                len
                            }
                        }
                    }
                };

                let new_free = *free
                    .clone()
                    .with_slot_pos(commit.slot_pos())
                    .with_data(new_data)
                    .with_ctrl(new_ctrl);
                trace!(?free, ?new_free, "new free");
                self.shared.free.store(new_free.0, Release);
            }
        }

        // poll/err handling
        match err {
            Some(err) => Poll::Ready(Err(err)),
            None if is_sock_closed => Poll::Ready(Ok(true)),
            None => match data.is_empty() {
                true => Poll::Ready(Ok(false)),
                false => Poll::Pending,
            },
        }
    }
}

macro_rules! tuples {
    ($callback:ident) => {
        $callback! {
            M01,
        }
        $callback! {
            M01, M02,
        }
        $callback! {
            M01, M02, M03,
        }
        $callback! {
            M01, M02, M03, M04,
        }
        $callback! {
            M01, M02, M03, M04,
            M05,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11, M12,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11, M12,
            M13,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11, M12,
            M13, M14,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11, M12,
            M13, M14, M15,
        }
        $callback! {
            M01, M02, M03, M04,
            M05, M06, M07, M08,
            M09, M10, M11, M12,
            M13, M14, M15, M16,
        }
    };
}

pub trait MessageList: Encode + Sized {
    type Direction;
}
impl<M> MessageList for message<M>
where
    M: Message + Encode<M::Signature, Error: From<ecs_compositor_core::new::Error>>,
{
    type Direction = M::Direction;
}

macro_rules! impl_message_list {
    ($M01:ident, $($M_:ident,)*) => {
        impl<$M01, $($M_,)*> MessageList for ($M01, $($M_,)*)
        where
            Self: Encode,
            $M01: MessageList,
        $(
            $M_: MessageList<Direction = $M01::Direction>,
        )*
        {
            type Direction = $M01::Direction;
        }
    };
}
tuples! { impl_message_list }

#[allow(non_camel_case_types)]
pub struct messages<I, Msgs>(pub object<I>, pub Msgs);

macro_rules! impl_messages {
    ($M01:ident, $($M_:ident,)*) => {
        impl<$M01, $($M_,)*> Encode for messages<$M01::Interface, ($M01, $($M_,)*)>
        where
            $M01: Message + Encode<$M01::Signature, Error: From<<message_header as Encode>::Error>>,
        $(
            $M_: Message<Interface = $M01::Interface, Direction = $M01::Direction> + Encode<$M_::Signature>,
            $M01::Error: From<$M_::Error>,
        )*
        {
            type Error = $M01::Error;

            #[allow(non_snake_case)]
            fn check_len(&self) -> BufLen {
                let ($M01, $($M_,)*) = &self.1;
                <message_header>::LEN + $M01.check_len()
                $( + <message_header>::LEN + $M_.check_len() )*
            }

            #[allow(non_snake_case)]
            fn encode(&self, buf: &mut Buf) -> Result<(), Self::Error> {
                let messages(object_id, ($M01, $($M_,)*)) = self;
                let object_id = *object_id;

                let hdr = message_header::new_for_msg(object_id, $M01);
                hdr.encode(buf)?;
                $M01.encode(buf)?;

            $(
                let hdr = message_header::new_for_msg(object_id, $M_);
                hdr.encode(buf)?;
                $M_.encode(buf)?;
            )*

                Ok(())
            }
        }

        impl<$M01, $($M_,)*> MessageList for messages<$M01::Interface, ($M01, $($M_,)*)>
        where
            $M01: Message,
            Self: Encode,
        {
            type Direction = $M01::Direction;
        }
    };
}
tuples! { impl_messages }
