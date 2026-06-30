use crate::{
    buf::{
        AsyncRecv, IoCount,
        recv::{RecvBuf, RecvHandle, RecvState},
    },
    dispatch::{CallbackState, ClientId, Dispatch, GetDispatchClient, Listener, register::RegisterListeners},
    msg_io::cmsg_cursor::{self, CmsgCursor},
};
use ecs_compositor_core::{RawSliceExt, new::Event};
use libc::{CMSG_SPACE, MSG_DONTWAIT, SCM_RIGHTS, SOL_SOCKET, cmsghdr, msghdr};
use std::{
    cmp,
    fmt::{self, Debug, Formatter},
    io,
    marker::PhantomPinned,
    mem,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    pin::Pin,
    ptr,
    sync::{Arc, Mutex},
    task::{Context, Poll, ready},
};
use tokio::io::unix::AsyncFd;
use tracing::{debug, instrument, trace, warn};

#[derive(Debug, Clone)]
pub struct Client(pub(crate) Arc<ClientInner>);

fn open_wayland_sock() -> io::Result<UnixStream> {
    if let Some(sock) = std::env::var_os("WAYLAND_SOCKET") {
        let fd = sock
            .to_str()
            .and_then(|sock| sock.parse::<RawFd>().ok())
            .ok_or_else(|| io::Error::other(format!("invalid value for WAYLAND_SOCKET: {sock:?}")))?;
        return Ok(unsafe { UnixStream::from_raw_fd(fd) });
    }

    let Some(wayland_display) = std::env::var_os("WAYLAND_DISPLAY").map(PathBuf::from) else {
        return Err(io::Error::other(
            "Missing `WAYLAND_DISPLAY` environment variable",
        ));
    };

    if wayland_display.is_absolute() {
        return UnixStream::connect(wayland_display);
    }

    let Some(mut xdg_runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return Err(io::Error::other(
            "Missing `XDG_RUNTIME_DIR` environment variable",
        ));
    };

    xdg_runtime_dir.extend(&wayland_display);
    UnixStream::connect(&xdg_runtime_dir)
}

impl Client {
    pub fn connect_to_sock() -> io::Result<Self> {
        let fd = open_wayland_sock()?;
        Ok(Self(Arc::new(ClientInner {
            recv_state: Mutex::new(Receiver::new(&fd)?),
            recv_dispatch: Default::default(),
            recv_buf: RecvBuf::new(),
            sock: fd,
        })))
    }

    pub fn sock(&self) -> &UnixStream {
        &self.0.sock
    }

    pub fn recv<'a, C: RegisterListeners<'a, Direction = Event> + Clone>(&'a self, listener: C) -> Listener<'a, C> {
        Listener::new(self, listener)
    }
}

#[derive(Debug)]
pub(crate) struct ClientInner {
    pub(crate) recv_state: Mutex<Receiver>,
    pub(crate) recv_dispatch: Mutex<Dispatch>,
    pub(crate) sock: UnixStream,
    pub(crate) recv_buf: RecvBuf,
}

impl ClientInner {
    pub(crate) fn do_recv(&self, id: ClientId) -> FutRecv<'_> {
        FutRecv { id, client: self }
    }
}

#[derive(Debug)]
pub(crate) struct FutRecv<'a> {
    id: ClientId,
    client: &'a ClientInner,
}

impl Future for FutRecv<'_> {
    type Output = io::Result<bool>;

    #[instrument(level = "trace", ret)]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Self { id, client } = unsafe { self.get_unchecked_mut() };
        let mut state = client.recv_state.lock().unwrap();
        let mut state = unsafe { Pin::new_unchecked(&mut *state) };
        let mut dispatch = client.recv_dispatch.lock().unwrap();
        let buf = &client.recv_buf;

        if let Some((client_id, handle)) = dispatch.old_handle.take() {
            let client = dispatch.dispatch.get_dispatch_client(client_id);
            if let Err(handle) = client.queue.push(handle) {
                dispatch.old_handle = Some((client_id, handle));
                debug!(?client_id, "waiting on client to process its queue");
                return Poll::Pending;
            }
        }
        let mut clients = heapless::Vec::<_, 16>::new();
        let mut did_wake_self = false;

        let res = (|| {
            loop {
                if clients.is_full() {
                    return Poll::Ready(Ok(false));
                }
                let (handle, parse_err, io_err) = ready!(state.as_mut().poll(&mut dispatch, buf, cx));

                let mut do_return = false;
                if let Some(handle) = handle {
                    let CallbackState { client_id, .. } = dispatch.current.take().unwrap();

                    let client = dispatch.dispatch.get_dispatch_client(client_id);
                    if client_id == *id {
                        did_wake_self = true;
                    } else if !clients.contains(&client_id) {
                        clients.push(client_id).expect("only enter loop if `!wakers.is_full()`");
                    }

                    trace!(?client_id, ?handle, "pushing handle onto client queue");
                    if let Err(handle) = client
                        .queue
                        .push(unsafe { mem::transmute::<RecvHandle<'_>, RecvHandle<'static>>(handle) })
                    {
                        dispatch.old_handle = Some((client_id, handle));
                        debug!(?client_id, "waiting on client to process its queue");
                        do_return = true;
                    }
                } else {
                    do_return = true
                }

                if parse_err.is_some() | io_err.is_some() | do_return {
                    return Poll::Ready(match (parse_err, io_err) {
                        (None, None) => Ok(true),
                        (Some(parse_err), None) => Err(io::Error::other(format!("parse_err: {parse_err}"))),
                        (None, Some(io_err)) => Err(io::Error::other(format!("io_err: {io_err}"))),
                        (Some(parse_err), Some(io_err)) => Err(io::Error::other(format!(
                            "parse_err: {parse_err}, io_err: {io_err}"
                        ))),
                    });
                }
            }
        })();

        for client_id in clients {
            let client = dispatch.dispatch.get_dispatch_client(client_id);
            client.waker.wake_by_ref();
        }

        match (did_wake_self, res) {
            (true, Poll::Ready(Ok(true)) | Poll::Pending) => Poll::Ready(Ok(false)),
            (false, Poll::Ready(Ok(true))) => Poll::Ready(Ok(true)),
            (false, Poll::Ready(Ok(false))) => Poll::Pending,
            (_, res) => res,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Receiver {
    state: RecvState,
    sock: RecvSock,
}

impl Receiver {
    fn new(fd: &impl AsRawFd) -> io::Result<Self> {
        Ok(Self { sock: RecvSock::new(fd.as_raw_fd())?, state: RecvState::new() })
    }

    pub(crate) fn poll<'buf>(
        self: Pin<&mut Self>,
        dispatch: &mut Dispatch,
        buf: &'buf RecvBuf,
        cx: &mut Context<'_>,
    ) -> Poll<(
        Option<RecvHandle<'buf>>,
        Option<io::Error>,
        Option<io::Error>,
    )> {
        unsafe {
            let Self { state, sock } = self.get_unchecked_mut();
            state.recv(Pin::new_unchecked(sock), buf, dispatch, cx)
        }
    }
}

struct RecvSock {
    fd: AsyncFd<RawFd>,
    cmsg_buf: [u8; unsafe { CMSG_SPACE(4 * 252) as usize }],

    cmsg_cursor: Option<CmsgCursor>,
    ctrl_cursor: Option<cmsg_cursor::ReadData>,
    _pinned: PhantomPinned,
}

unsafe impl Send for RecvSock {}
unsafe impl Sync for RecvSock {}

impl Debug for RecvSock {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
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

impl RecvSock {
    fn new(sock: RawFd) -> io::Result<Self> {
        let fd = AsyncFd::new(sock).unwrap();

        Ok(Self { fd, cmsg_buf: [0; _], cmsg_cursor: None, ctrl_cursor: None, _pinned: PhantomPinned })
    }
}

impl AsyncRecv for RecvSock {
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
                            msg_name: ptr::null_mut(),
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
