use crate::buf::recv::{
    Info, Pos, RecvBuf, SharedState,
    positions::FieldKind,
    recv_stream::{ReceiveStream, SelectList},
};
use ecs_compositor_core::{
    Message, RawSliceExt, Value, message_header,
    new::{self, BufLen},
};
use std::{
    marker::PhantomData,
    ops::{Add, AddAssign},
    os::fd::RawFd,
    ptr::slice_from_raw_parts_mut,
};
use tracing::{info, info_span, instrument};

pub struct RecvHandle<'buf> {
    pub(crate) buf: &'buf RecvBuf,
    pub(crate) from: Pos,
    pub(crate) free: Info,
    pub(crate) span: BufSpan,
}

impl<'buf> std::fmt::Debug for RecvHandle<'buf> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecvHandle")
            // .field("buf", &self.buf)
            .field("from", &self.from)
            .field("free", &self.free)
            .field("span", &self.span)
            .finish()
    }
}

impl RecvHandle<'_> {
    // pub fn slot(&self) -> RangeInclusive<Pos> {
    //     self.slot.clone()
    // }
    //
    pub fn span(&self) -> BufSpan {
        self.span
    }

    pub fn data(&self) -> *mut [u8] {
        self.data_slice(self.span.data)
    }

    pub fn ctrl(&self) -> *mut [RawFd] {
        self.ctrl_slice(self.span.ctrl)
    }

    pub fn free(&self) -> Info {
        self.free
    }
}

#[allow(unused_imports)]
use super::RecvState;

#[derive(Debug, Clone, Copy)]
pub struct Offset {
    pub data: usize,
    pub ctrl: usize,
}

#[derive(Debug, Clone, Copy)]
struct Len {
    data: usize,
    ctrl: usize,
}

impl Len {
    const HDR: Self = Self { data: message_header::DATA_LEN as usize, ctrl: message_header::CTRL_LEN };
}

impl From<BufLen> for Len {
    fn from(BufLen { data, ctrl }: BufLen) -> Self {
        Self { data: data * 4, ctrl }
    }
}

impl From<Len> for BufLen {
    fn from(Len { data, ctrl }: Len) -> Self {
        debug_assert!(data.is_multiple_of(4));

        Self { data: data / 4, ctrl }
    }
}

impl Add<Len> for Offset {
    type Output = Self;
    fn add(self, len: Len) -> Self::Output {
        Self { data: self.data + len.data, ctrl: self.ctrl + len.ctrl }
    }
}

impl AddAssign<Len> for Offset {
    fn add_assign(&mut self, len: Len) {
        *self = *self + len
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Buf {
    pub data: *mut [u8],
    pub ctrl: *mut [RawFd],
}

impl From<Buf> for ecs_compositor_core::new::Buf {
    fn from(Buf { data, ctrl }: Buf) -> Self {
        let (data, data_len) = (data.cast::<u32>(), data.len());
        let (ctrl, ctrl_len) = (ctrl.cast::<RawFd>(), ctrl.len());

        assert!(data.is_aligned() && data_len.is_multiple_of(4));
        assert!(ctrl.is_aligned() && ctrl_len.is_multiple_of(4));

        let data = slice_from_raw_parts_mut(data, data_len / 4);
        let ctrl = slice_from_raw_parts_mut(ctrl, ctrl_len / 4);
        ecs_compositor_core::new::Buf { data, ctrl }
    }
}

impl<'buf> RecvHandle<'buf> {
    fn data_len(&self, offset: usize) -> usize {
        let BufSpan { data, data_len, .. } = self.span;
        data_len - (offset - data)
    }
    fn ctrl_len(&self, offset: usize) -> usize {
        let BufSpan { ctrl, ctrl_len, .. } = self.span;
        ctrl_len - (offset - ctrl)
    }

    fn data_slice(&self, offset: usize) -> *mut [u8] {
        self.buf.data_slice(offset, self.data_len(offset))
    }

    fn ctrl_slice(&self, offset: usize) -> *mut [RawFd] {
        self.buf.ctrl_slice(offset, self.ctrl_len(offset))
    }

    fn peek_buf(&self, offset: Offset, len: Len) -> Option<Buf> {
        unsafe {
            if !(self.span.data <= offset.data
                && offset.data + len.data <= self.span.data + self.span.data_len
                && self.span.ctrl <= offset.ctrl
                && offset.ctrl + len.ctrl <= self.span.ctrl + self.span.ctrl_len)
            {
                return None;
            }

            let data = self.data_slice(offset.data).split_at(len.data)?;
            let ctrl = self.ctrl_slice(offset.ctrl).split_at(len.ctrl)?;

            Some(Buf { data, ctrl })
        }
    }
    fn peek_hdr(&self, offset: Offset) -> ecs_compositor_core::primitives::Result<Option<message_header>> {
        unsafe {
            let Some(Buf { data, ctrl }) = self.peek_buf(offset, Len::HDR) else {
                return Ok(None);
            };

            Ok(Some(message_header::read(
                &mut data.cast_const(),
                &mut ctrl.cast_const(),
            )?))
        }
    }
    fn peek_msg(&self, mut offset: Offset, len: Len) -> Option<Buf> {
        offset += Len::HDR;
        let buf = self.peek_buf(offset, len)?;

        Some(buf)
    }
    fn read_msg(
        &self,
        offset: &mut Offset,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
        advance: bool,
    ) -> ecs_compositor_core::primitives::Result<Option<(message_header, Buf)>> {
        let Some(hdr) = self.peek_hdr(*offset)? else {
            return Ok(None);
        };

        let len = Len { data: hdr.content_len() as _, ctrl: ctrl_len(hdr)? };
        let Some(buf) = self.peek_msg(*offset, len) else {
            return Ok(None);
        };

        if advance {
            *offset += Len::HDR;
            *offset += len;
        }

        Ok(Some((hdr, buf)))
    }

    pub fn cursor<'a>(&'a mut self) -> Cursor<'buf, 'a> {
        Cursor { offset: Offset { data: self.span.data, ctrl: self.span.ctrl }, handle: self }
    }
    pub fn cursor_owned(self) -> CursorOwned<'buf> {
        CursorOwned { offset: Offset { data: self.span.data, ctrl: self.span.ctrl }, handle: self }
    }

    pub fn receive_stream<'inner, S: SelectList>(
        &'inner mut self,
        select: &'inner S,
    ) -> ReceiveStream<'buf, 'inner, S> {
        ReceiveStream { handle: self.cursor(), select }
    }
    pub fn receive_stream_with_offset<'inner, S: SelectList>(
        &'inner mut self,
        select: &'inner S,
        offset: Offset,
    ) -> ReceiveStream<'buf, 'inner, S> {
        ReceiveStream { handle: Cursor { handle: self, offset }, select }
    }
}

pub struct Cursor<'buf, 'handle> {
    pub(crate) handle: &'handle mut RecvHandle<'buf>,
    pub(crate) offset: Offset,
}

impl<'buf, 'handle> Cursor<'buf, 'handle> {
    fn msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
        advance: bool,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        let Self { handle, offset } = self;
        let Some((header, buf)) = handle.read_msg(offset, ctrl_len, advance)? else {
            return Ok(None);
        };

        Ok(Some(MsgBuf { header, buf, _marker: PhantomData }))
    }

    pub fn peek_msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        self.msg(ctrl_len, false)
    }

    pub fn read_msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        self.msg(ctrl_len, true)
    }
}

#[derive(Debug)]
pub struct CursorOwned<'a> {
    handle: RecvHandle<'a>,
    pub(crate) offset: Offset,
}

impl<'a> CursorOwned<'a> {
    pub fn is_empty(&self) -> bool {
        const TRUE_: bool = true;
        TRUE_
            && self.offset.data == self.handle.span.data + self.handle.span.data_len
            && self.offset.ctrl == self.handle.span.ctrl + self.handle.span.ctrl_len
    }

    fn msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
        advance: bool,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        let Self { handle, offset } = self;
        let Some((header, buf)) = handle.read_msg(offset, ctrl_len, advance)? else {
            return Ok(None);
        };

        Ok(Some(MsgBuf { header, buf, _marker: PhantomData }))
    }

    pub fn peek_msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        self.msg(ctrl_len, false)
    }

    pub fn read_msg(
        &mut self,
        ctrl_len: impl FnOnce(message_header) -> ecs_compositor_core::primitives::Result<usize>,
    ) -> ecs_compositor_core::primitives::Result<Option<MsgBuf<'_>>> {
        self.msg(ctrl_len, true)
    }

    pub fn peek_buf(&mut self, buf_len: BufLen) -> Option<new::Buf> {
        self.handle.peek_buf(self.offset, buf_len.into()).map(Into::into)
    }
    #[instrument(level = "trace", fields(handle = ?self.handle, offset = ?self.offset, span = ?self.handle.span, buf_len = ?Len::from(buf_len)), skip_all, ret)]
    pub fn read_buf(&mut self, buf_len: BufLen) -> Result<new::Buf, new::Error> {
        let len = buf_len.into();
        let buf = self
            .handle
            .peek_buf(self.offset, len)
            .ok_or_else(|| new::Error::TooShort {
                expected: buf_len,
                actual: Len {
                    //
                    data: self.handle.span.data_len - (self.offset.data - self.handle.span.data),
                    ctrl: self.handle.span.ctrl_len - (self.offset.ctrl - self.handle.span.ctrl),
                }
                .into(),
            })?
            .into();
        self.offset += len;
        Ok(buf)
    }
}

pub struct MsgBuf<'a> {
    header: message_header,
    buf: Buf,
    _marker: PhantomData<&'a RecvHandle<'a>>,
}

impl MsgBuf<'_> {
    pub fn hdr(&self) -> message_header {
        self.header
    }
    pub fn buf(&self) -> Buf {
        self.buf
    }
    pub fn msg<'a, M: Message<'a>>(&mut self) -> ecs_compositor_core::primitives::Result<M> {
        unsafe {
            M::read(
                &mut self.buf.data.cast_const(),
                &mut self.buf.ctrl.cast_const(),
            )
        }
    }
}

/// Note:
/// This races with [`RecvState::commit_buf_state()`] when setting `atomic_wait`.
impl Drop for RecvHandle<'_> {
    fn drop(&mut self) {
        let _span = info_span!(
            "RecvHandle::drop()",
            ?self.from,
            ?self.free
        )
        .entered();

        info!("dropping handle");
        let RecvHandle { buf, from, free: new_value, span: _ } = &self;
        let SharedState { wait, free } = &self.buf.shared;
        let mut value = Info(0);
        free.advance(wait, wait, buf, &mut value, *from, *new_value);
        info!(?value, "dropped handle");
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BufSpan {
    pub data: usize,
    pub data_len: usize,

    pub ctrl: usize,
    pub ctrl_len: usize,

    pub count: usize,
}

impl BufSpan {
    pub fn new(data: usize, ctrl: usize) -> Self {
        Self {
            //
            data,
            data_len: 0,

            ctrl,
            ctrl_len: 0,

            count: 0,
        }
    }
}
