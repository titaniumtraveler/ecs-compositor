use ecs_compositor_core::{Message, RawSliceExt, Value, message_header, new_id, object};
use ecs_compositor_tokio::{
    buf::{
        AsyncRecv, IoCount,
        recv::{
            self, Info, RecvBuf, RecvHandle,
            io::RecvState,
            positions::FieldStorage,
            recv_handle::Offset,
            recv_stream::{SelectList, interface, prelude::*},
        },
    },
    msg_io::cmsg_cursor::{self, CmsgCursor},
};
use ecs_helpers::{
    protocols::{
        self,
        wayland::{wl_display, wl_registry},
    },
    tracing::setup_tracing,
};
use futures::{Stream, TryStreamExt};
use libc::{CMSG_SPACE, MSG_DONTWAIT, SCM_RIGHTS, SOL_SOCKET, cmsghdr, msghdr};
use std::{
    cmp, env,
    fmt::Debug,
    io::{self, Write},
    marker::{PhantomData, PhantomPinned},
    mem,
    num::NonZero,
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    pin::{Pin, pin},
    ptr::null_mut,
    task::{Context, Poll, ready},
};
use tokio::io::unix::AsyncFd;
use tracing::{debug, info, trace, warn};

#[tokio::main]
async fn main() -> io::Result<()> {
    inner().await
}

trait ConnectionRecvBuf<'buf> {
    type Sock: AsyncRecv;
    type Callback<'c>: recv::io::Callback
    where
        Self: 'c;
    fn access(
        self: Pin<&'_ mut Self>,
    ) -> (
        &'_ mut RecvState,
        Pin<&'_ mut Self::Sock>,
        &'buf RecvBuf,
        Self::Callback<'_>,
    );
    fn recv(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<(
        Option<RecvHandle<'buf>>,
        Option<io::Error>,
        Option<io::Error>,
    )> {
        let (state, sock, buf, mut callback) = self.access();
        state.recv(sock, buf, &mut callback, cx)
    }
}

struct Receiver<'buf, 'a, Sock: AsyncRecv> {
    sock: Pin<&'a mut Sock>,
    buf: &'buf RecvBuf,
    state: &'a mut RecvState,
}

impl<'buf, 'a, Sock: AsyncRecv> Receiver<'buf, 'a, Sock> {
    fn new(sock: Pin<&'a mut Sock>, buf: &'buf RecvBuf, state: &'a mut RecvState) -> Self {
        Self { sock, buf, state }
    }

    fn stream<List: SelectList>(self, list: List) -> RecvStream<'buf, (Self, List)> {
        RecvStream { recv: (self, list), err: None, handle: None }
    }
}

struct ReceiverCb<'a, List: SelectList> {
    list: &'a mut List,
}

impl<'a, List: SelectList> recv::io::Callback for ReceiverCb<'a, List> {
    fn fd_count(&mut self, hdr: message_header) -> usize {
        self.list.hdr_fdcount(hdr).expect("unknown object").0
    }
    fn should_include(&mut self, _: message_header) -> bool {
        true
    }
    fn slot_count(&mut self, _count: usize) -> usize {
        1
    }
}

impl<'buf, Sock, List> ConnectionRecvBuf<'buf> for (Receiver<'buf, '_, Sock>, List)
where
    Sock: AsyncRecv,
    List: SelectList,
{
    type Sock = Sock;
    type Callback<'c>
        = ReceiverCb<'c, List>
    where
        Self: 'c;
    fn access(
        self: Pin<&mut Self>,
    ) -> (
        &mut RecvState,
        Pin<&mut Sock>,
        &'buf RecvBuf,
        Self::Callback<'_>,
    ) {
        let (Receiver { sock, buf, state }, list) = unsafe { self.get_unchecked_mut() };
        (state, sock.as_mut(), buf, ReceiverCb { list })
    }
}

trait GetList {
    type List: SelectList;
    fn list(&self) -> &Self::List;
}

impl<Sock, List> GetList for (Receiver<'_, '_, Sock>, List)
where
    Sock: AsyncRecv,
    List: SelectList,
{
    type List = List;

    fn list(&self) -> &Self::List {
        &self.1
    }
}

struct RecvStream<'buf, Recv: ConnectionRecvBuf<'buf> + GetList> {
    recv: Recv,
    err: Option<io::Error>,
    handle: Option<(Offset, RecvHandle<'buf>)>,
}

impl<'buf, Recv: ConnectionRecvBuf<'buf> + GetList> Stream for RecvStream<'buf, Recv> {
    type Item = io::Result<<Recv::List as SelectList>::Output>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            let (mut s_recv, s_err, s_handle) = unsafe {
                let Self { recv, err, handle } = self.as_mut().get_unchecked_mut();
                (Pin::new_unchecked(recv), err, handle)
            };

            if let Some(err) = s_err.take() {
                return Poll::Ready(Some(Err(err)));
            }

            let (offset, handle) = match s_handle {
                None => {
                    let (h, io_err, parse_err) = ready!(s_recv.as_mut().recv(cx));
                    if let Some(err) = io_err {
                        *s_err = parse_err;
                        return Poll::Ready(Some(Err(err)));
                    } else if let Some(err) = parse_err {
                        return Poll::Ready(Some(Err(err)));
                    }

                    match h {
                        Some(mut h) => {
                            let stream = h.receive_stream(s_recv.list());

                            s_handle.insert((stream.offset(), h))
                        }
                        None => return Poll::Ready(None),
                    }
                }
                Some(handle) => handle,
            };

            let mut stream = handle.receive_stream_with_offset(s_recv.list(), *offset);
            let res = stream.next();
            *offset = stream.offset();

            match res {
                Some(val) => break Poll::Ready(Some(val.map_err(Into::into))),
                None => {
                    *s_handle = None;
                    continue;
                }
            };
        }
    }
}

#[allow(clippy::await_holding_lock)]
async fn inner() -> io::Result<()> {
    setup_tracing();

    let buf = RecvBuf::new();
    let state = &mut buf.unshared.lock().unwrap();
    let sock = pin!(Sock::new());

    send_get_registry(sock.fd.get_ref())?;

    info!(
        buf.free = ?Info(buf.shared.free.load()),
        buf.wait = ?Info(buf.shared.wait.load()),
        // buf.recv = ?state.recv,
        "initial state",
    );

    let receiver = Receiver::new(sock, &buf, state);

    let wl_display = object::<wl_display::wl_display>::from_id(1.try_into().unwrap());
    let wl_registry = object::<wl_registry::wl_registry>::from_id(2.try_into().unwrap());

    let stream = {
        use wl_display::event as wl_display;
        use wl_registry::event as wl_registry;
        pin!(receiver.stream((
            interface::<(wl_display::error, wl_display::delete_id)>([wl_display]),
            interface::<(wl_registry::global, wl_registry::global_remove)>([wl_registry]),
        )))
    };
    stream
        .try_for_each(|res| async {
            match res {
                Interface2::I1(Opcode2::O1(msg)) => println!("{msg}\n"),
                Interface2::I1(Opcode2::O2(msg)) => println!("{msg}"),
                Interface2::I2(Opcode2::O1(msg)) => println!("{msg}"),
                Interface2::I2(Opcode2::O2(msg)) => println!("{msg}"),
            }
            Ok(())
        })
        .await?;

    Ok(())
}

fn send_get_registry(mut sock: &UnixStream) -> io::Result<()> {
    use protocols::wayland::wl_display::request as wl_display;
    let display: new_id = new_id { id: NonZero::new(1).unwrap(), _marker: PhantomData };
    let registry = new_id { id: NonZero::new(2).unwrap(), _marker: PhantomData };

    let mut data = [0u8; 0x1000];

    let msg = wl_display::get_registry { registry };
    let datalen = message_header::DATA_LEN + msg.len() as u16;
    let hdr = message_header { object_id: display.to_object(), datalen, opcode: wl_display::get_registry::OP };

    unsafe {
        let mut data: *mut [u8] = data.as_mut_slice();
        let mut ctrl: *mut [RawFd] = &mut [];
        hdr.write(&mut data, &mut ctrl)?;
        msg.write(&mut data, &mut ctrl)?;
    }

    info!(data = ?data[..datalen as usize]);
    sock.write_all(&data[..datalen as usize])?;
    let invalid_wayland_val: &[u8] = &[
        0, 0, 0, 0, //
        0, 0, 0, 0,
    ];
    sock.write_all(invalid_wayland_val)?;
    Ok(())
}

struct Sock {
    fd: AsyncFd<UnixStream>,
    cmsg_buf: [u8; unsafe { CMSG_SPACE(4 * 252) as usize }],

    cmsg_cursor: Option<CmsgCursor>,
    ctrl_cursor: Option<cmsg_cursor::ReadData>,

    _pinned: PhantomPinned,
}

impl Debug for Sock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { fd, cmsg_buf: _, cmsg_cursor, ctrl_cursor, _pinned: _ } = self;
        f.debug_struct("Sock")
            .field("fd", &fd)
            // .field("cmsg_buf", &"<omitted>")
            .field("cmsg_cursor", &cmsg_cursor)
            .field("ctrl_cursor", &ctrl_cursor)
            // .field("_pinned", &"<omitted>")
            .finish()
    }
}

impl Sock {
    fn new() -> Self {
        let sock = UnixStream::connect(PathBuf::from_iter([
            env::var_os("XDG_RUNTIME_DIR").unwrap(),
            env::var_os("WAYLAND_DISPLAY").unwrap(),
        ]))
        .unwrap();
        let fd = AsyncFd::new(sock).unwrap();

        Self { fd, cmsg_buf: [0; _], cmsg_cursor: None, ctrl_cursor: None, _pinned: PhantomPinned }
    }
}

impl AsyncRecv for Sock {
    fn poll_recv(
        self: std::pin::Pin<&mut Self>,
        data_buf: &mut &mut [libc::iovec],
        ctrl_buf: &mut &mut [libc::iovec],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<IoCount>> {
        let Self { fd, cmsg_buf, cmsg_cursor, ctrl_cursor, .. } = unsafe { self.get_unchecked_mut() };
        // info!(fd = ?fd.get_ref(), ?cmsg_cursor, ?ctrl_cursor, "Sock::poll_recv()");
        'recv: loop {
            let mut guard = ready!({
                let poll = fd.poll_read_ready(cx);
                debug!(?fd, ?poll);
                poll
            })?;
            let (data_count, cursor) = match &mut *cmsg_cursor {
                cursor @ None => {
                    match guard.try_io(|fd| {
                        let mut msg = msghdr {
                            msg_name: null_mut(),
                            msg_namelen: 0,
                            msg_iov: data_buf.as_mut_ptr(),
                            msg_iovlen: data_buf.len(),
                            msg_control: cmsg_buf.as_mut_ptr().cast(),
                            msg_controllen: cmsg_buf.len(),
                            msg_flags: 0,
                        };
                        let res = unsafe {
                            match libc::recvmsg(fd.as_raw_fd(), &mut msg, MSG_DONTWAIT) {
                                0 => {
                                    trace!("fd closed");
                                    Ok(None)
                                }
                                ret @ 1.. => Ok(Some((ret as usize, msg))),
                                -1 => {
                                    let code = *libc::__errno_location();
                                    Err(io::Error::from_raw_os_error(code))
                                }
                                ..-1 => unreachable!(),
                            }
                        };
                        debug!(?res);

                        res
                    }) {
                        Ok(Ok(None)) => return Poll::Ready(Ok(IoCount { data: 0, ctrl: 0 })),
                        Ok(Ok(Some((count, msg)))) => (count, cursor.insert(CmsgCursor::new(msg))),
                        Ok(Err(err)) => return Poll::Ready(Err(err)),
                        Err(_) => return Poll::Pending,
                    }
                }
                Some(cursor) => (0, cursor),
            };

            let empty_read_data = &mut cmsg_cursor::ReadData { data: &mut [] };
            let duplicate_scm_rights = false;
            let ctrl = match &mut *ctrl_cursor {
                Some(data) => data,
                ctrl @ None => loop {
                    match cursor.read_cmsg() {
                        Some((cmsghdr { cmsg_type: SOL_SOCKET, cmsg_level: SCM_RIGHTS, .. }, ctrl_data))
                            if !duplicate_scm_rights =>
                        {
                            break ctrl.insert(ctrl_data);
                        }
                        Some((cmsghdr { cmsg_type: SOL_SOCKET, cmsg_level: SCM_RIGHTS, .. }, ctrl_data)) => {
                            warn!("duplicate SCM_RIGHTS control message");
                            break ctrl.insert(ctrl_data);
                        }
                        Some((cmsghdr { cmsg_type, cmsg_level, cmsg_len }, _ctrl_data)) => {
                            trace!(
                                fd = guard.get_inner().as_raw_fd(),
                                cmsg_type, cmsg_level, cmsg_len, "unknown cmsg type, discarding"
                            );
                        }
                        None if 0 < data_count => {
                            *cmsg_cursor = None;
                            *ctrl = None;
                            break empty_read_data;
                        }
                        None => {
                            *cmsg_cursor = None;
                            *ctrl = None;
                            continue 'recv;
                        }
                    }
                },
            };

            {
                let mut remove = 0;
                let mut left = data_count;
                for buf in data_buf.iter_mut() {
                    if let Some(remainder) = left.checked_sub(buf.iov_len) {
                        left = remainder;
                        remove += 1;
                    } else {
                        buf.iov_base = unsafe { buf.iov_base.cast::<u8>().add(left).cast() };
                        buf.iov_len -= left;

                        *data_buf = &mut mem::take(data_buf)[remove..];

                        break;
                    }
                }
            }

            let mut ctrl_count = 0;
            'ctrl: {
                if ctrl.data.is_empty() {
                    break 'ctrl;
                }
                let mut remove = 0;
                for buf in ctrl_buf.iter_mut() {
                    unsafe {
                        let len = cmp::min(ctrl.data.len(), buf.iov_len);
                        assert_eq!(len & 0b11, 0);
                        let src = ctrl.data.split_at(len).expect("length should never be too small!");
                        buf.iov_base.copy_from(src.cast(), len);
                        ctrl_count += len / 4;

                        if ctrl.data.is_empty() {
                            buf.iov_base = buf.iov_base.cast::<u8>().add(len).cast();
                            buf.iov_len -= len;

                            *ctrl_cursor = None;
                            break;
                        }

                        remove += 1;
                    }
                }

                *ctrl_buf = &mut mem::take(ctrl_buf)[remove..];
            }

            debug!(data_count, ctrl_count, "return");
            break Poll::Ready(Ok(IoCount { data: data_count, ctrl: ctrl_count }));
        }
    }
}
