use libc::iovec;
use std::{
    io,
    ops::{Add, AddAssign},
    pin::Pin,
    task::{Context, Poll},
};

pub mod macros;
pub mod recv;
pub mod send;
pub mod span;

pub trait AsyncRecv {
    fn poll_recv(
        self: Pin<&mut Self>,
        data_buf: &mut &mut [iovec],
        ctrl_buf: &mut &mut [iovec],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<IoCount>>;
}

pub trait AsyncSend {
    fn poll_send(
        self: Pin<&mut Self>,
        data_buf: &mut &mut [iovec],
        ctrl_buf: &mut &mut [iovec],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<IoCount>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct IoCount {
    /// bytes read/written
    pub data: usize,
    /// file descriptors read/written
    pub ctrl: usize,
}

impl Add for IoCount {
    type Output = IoCount;
    fn add(self, rhs: Self) -> Self::Output {
        IoCount { data: self.data + rhs.data, ctrl: self.ctrl + rhs.ctrl }
    }
}
impl AddAssign for IoCount {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}
