use crate::{
    buf::{
        AsyncRecv, AsyncSend, IoCount,
        recv::{RecvBuf, RecvHandle, RecvState},
        send::{MessageList, SendBuf},
    },
    dispatch::{
        CallbackState, ClientId, Dispatch, GetDispatchClient, Listener,
        register::{IntoRegisterListeners, List::L01, RecvObjectExt},
    },
    msg_io::cmsg_cursor::{self, CmsgCursor},
};
use ecs_compositor_core::{
    RawSliceExt,
    new::{Event, Interface, Request, newid, object},
};
use ecs_helpers::protocols::new::protocols::wayland::wl_display;
use futures::future::poll_fn;
use libc::{
    __errno_location, CMSG_DATA, CMSG_FIRSTHDR, CMSG_LEN, CMSG_SPACE, MSG_DONTWAIT, SCM_RIGHTS, SOL_SOCKET, c_uint,
    cmsghdr, iovec, msghdr,
};
use std::{
    borrow::Borrow,
    cmp::{self, Ordering},
    collections::VecDeque,
    ffi::c_void,
    fmt::{self, Debug, Formatter},
    io,
    marker::PhantomPinned,
    mem::{self, size_of},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    pin::{Pin, pin},
    ptr::{self, slice_from_raw_parts},
    sync::{Arc, Mutex},
    task::{Context, Poll, ready},
};
use tokio::io::{
    Ready,
    unix::{AsyncFd, AsyncFdReadyGuard},
};
use tracing::{debug, info, instrument, trace, warn};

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
            recv_state: Mutex::new(Receiver::new()),
            recv_dispatch: Default::default(),
            recv_buf: RecvBuf::new(),
            send_buf: SendBuf::new(),
            newid_manager: Mutex::new(NewIdManager::default()),
            sock: AsyncFd::new(fd)?,
        })))
    }

    pub fn sock(&self) -> &UnixStream {
        self.0.sock.get_ref()
    }

    pub fn newid(&self) -> u32 {
        self.0.newid_manager.lock().unwrap().newid()
    }

    #[instrument(level = "debug", fields(self = ?self.0.sock), ret)]
    pub fn newid_into<I: Interface>(&self, obj: &mut object<I>) -> newid<I> {
        debug_assert_eq!(obj.1, 0);
        obj.1 = self.newid();
        newid(I::DEFAULT, obj.1)
    }

    pub fn spawn_delete_id_manager(&self) {
        let client = self.clone();
        tokio::spawn(async move {
            let res = async move {
                let mut listener = pin!(
                    client.recv(object(wl_display::wl_display, 1).opcodes::<(wl_display::event::delete_id,), _>())
                );
                while let Some(mut msgs) = listener.as_mut().recv().await? {
                    let mut newid_manager = client.0.newid_manager.lock().unwrap();
                    for msg in &mut msgs {
                        let (_, L01(wl_display::event::delete_id { id })) = msg?;
                        trace!(?id, "delete_id");
                        newid_manager.delete_id(id.0);
                    }
                }
                tracing::error!("exit wl_display.delete_id");
                io::Result::Ok(())
            }
            .await;
            if let Err(err) = res {
                tracing::error!(err_display = %err, err_debug = ?err, "exit wl_display.delete_id");
            }
        });
    }

    pub fn recv<'a, C: IntoRegisterListeners<'a, Event, Listener: Clone>>(
        &'a self,
        listener: C,
    ) -> Listener<'a, C::Listener> {
        Listener::new(self, listener.into_register_listeners())
    }

    pub async fn send<M: MessageList<Direction = Request>>(&self, msgs: impl Borrow<M>) -> io::Result<()>
    where
        M::Error: std::error::Error + Send + Sync + 'static,
    {
        let msgs = msgs.borrow();
        // acquire (or poll) buffer
        let handle = poll_fn(|cx| {
            info!("acquire send handle: {:#?}", self.0.send_buf);
            self.0.send_buf.poll_acquire(msgs.check_len().into(), cx)
        })
        .await;
        {
            let mut buf = handle.get_buf();

            // write messages into buffer
            msgs.encode(&mut buf).map_err(io::Error::other)?;
        }
        handle.commit();
        info!("commit send handle: {:#?}", self.0.send_buf);

        // try sending buffer content
        let mut sock = pin!(SendSock::new(&self.0.sock));
        poll_fn(|cx| self.0.send_buf.poll_send(sock.as_mut(), cx)).await?;

        // flushing ?
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct ClientInner {
    pub(crate) recv_state: Mutex<Receiver>,
    pub(crate) recv_dispatch: Mutex<Dispatch>,
    pub(crate) recv_buf: RecvBuf,

    pub(crate) send_buf: SendBuf,

    pub(crate) sock: AsyncFd<UnixStream>,

    newid_manager: Mutex<NewIdManager>,
}

impl ClientInner {
    pub(crate) fn do_recv<'a>(&'a self, id: ClientId) -> impl Future<Output = io::Result<bool>> + 'a {
        FutRecv {
            id,
            client: self,
            fut: PollReady {
                f: || {
                    trace!("self.sock.readable()");
                    self.sock.readable()
                },
                fut: None,
            },
        }
    }
}

pub(crate) struct FutRecv<'a, Fut> {
    id: ClientId,
    client: &'a ClientInner,
    fut: Fut,
}

impl<Fut> Debug for FutRecv<'_, Fut> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("FutRecv")
            .field("id", &self.id)
            .field("client", &self.client)
            .finish()
    }
}

#[derive(Debug)]
pub(crate) struct PollReady<F, Fut> {
    f: F,
    fut: Option<Fut>,
}

impl<F, Fut> Future for PollReady<F, Fut>
where
    F: Fn() -> Fut,
    Fut: Future,
{
    type Output = Fut::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let s = unsafe { self.get_unchecked_mut() };

        let fut = match &mut s.fut {
            None => s.fut.insert((s.f)()),
            Some(fut) => fut,
        };
        // // Inherit `Pin` from above
        let fut = unsafe { Pin::new_unchecked(fut) };
        let res = ready!(fut.poll(cx));
        s.fut = None;
        info!("sock.readable() dropped");
        Poll::Ready(res)
    }
}

impl<'a, Fut> Future for FutRecv<'_, Fut>
where
    Fut: Future<Output = io::Result<AsyncFdReadyGuard<'a, UnixStream>>>,
{
    type Output = io::Result<bool>;

    #[instrument(level = "trace", ret)]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Self { id, client, fut, .. } = unsafe { self.get_unchecked_mut() };
        let mut fut = unsafe { Pin::new_unchecked(fut) };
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
                let (handle, parse_err, io_err) = ready!(state.as_mut().poll(fut.as_mut(), &mut dispatch, buf, cx));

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
    sock_state: RecvSockState,
}

impl Receiver {
    fn new() -> Self {
        Self { sock_state: RecvSockState::new(), state: RecvState::new() }
    }

    pub(crate) fn poll<'a, 'buf>(
        self: Pin<&mut Self>,
        fut: Pin<&mut impl Future<Output = io::Result<AsyncFdReadyGuard<'a, UnixStream>>>>,
        dispatch: &mut Dispatch,
        buf: &'buf RecvBuf,
        cx: &mut Context<'_>,
    ) -> Poll<(
        Option<RecvHandle<'buf>>,
        Option<io::Error>,
        Option<io::Error>,
    )> {
        unsafe {
            let Self { state, sock_state } = self.get_unchecked_mut();
            let mut sock = RecvSock { fut, state: sock_state };

            state.recv(Pin::new(&mut sock), buf, dispatch, cx)
        }
    }
}

struct RecvSock<'a, Fut> {
    fut: Pin<&'a mut Fut>,
    state: &'a mut RecvSockState,
}
struct RecvSockState {
    cmsg_buf: [u8; unsafe { CMSG_SPACE(4 * 252) as usize }],

    cmsg_cursor: Option<CmsgCursor>,
    ctrl_cursor: Option<cmsg_cursor::ReadData>,
    _pinned: PhantomPinned,
}

unsafe impl Send for RecvSockState {}
unsafe impl Sync for RecvSockState {}

impl Debug for RecvSockState {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self { cmsg_buf: _, cmsg_cursor, ctrl_cursor, _pinned: _ } = self;
        f.debug_struct("Sock")
            // .field("cmsg_buf", &"<omitted>")
            .field("cmsg_cursor", &cmsg_cursor)
            .field("ctrl_cursor", &ctrl_cursor)
            // .field("_pinned", &"<omitted>")
            .finish()
    }
}

impl RecvSockState {
    fn new() -> Self {
        Self { cmsg_buf: [0; _], cmsg_cursor: None, ctrl_cursor: None, _pinned: PhantomPinned }
    }
}

impl<'a, Fut> AsyncRecv for RecvSock<'_, Fut>
where
    Fut: Future<Output = io::Result<AsyncFdReadyGuard<'a, UnixStream>>>,
{
    fn poll_recv(
        self: Pin<&mut Self>,
        data_buf: &mut &mut [libc::iovec],
        ctrl_buf: &mut &mut [libc::iovec],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<IoCount>> {
        let RecvSock { fut, state: RecvSockState { cmsg_buf, cmsg_cursor, ctrl_cursor, .. } } =
            unsafe { self.get_unchecked_mut() };
        // info!(fd = ?fd.get_ref(), ?cmsg_cursor, ?ctrl_cursor, "Sock::poll_recv()");
        'recv: loop {
            let mut guard = ready!({
                let poll = fut.as_mut().poll(cx);
                debug!(?poll, "poll");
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

/// According to `man unix(7)`
/// SCM_MAX_FD has the value 253 (or 255 before Linux 2.6.38)
const SCM_MAX_FD: c_uint = 253;
const SIZE_OF_RAWFD: c_uint = size_of::<RawFd>() as u32;

#[derive(Debug)]
struct SendSock<'a> {
    fd: &'a AsyncFd<UnixStream>,
    is_closed: bool,
    err: Option<io::Error>,
}

impl<'a> SendSock<'a> {
    pub fn new(fd: &'a AsyncFd<UnixStream>) -> Self {
        Self { fd, is_closed: false, err: None }
    }
}

pub(crate) struct DbgMsg(pub msghdr);
impl Debug for DbgMsg {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let msghdr { msg_name, msg_namelen, msg_iov, msg_iovlen, .. } = &self.0;
        let mut s = f.debug_struct("msghdr");

        if !msg_name.is_null() {
            s.field(
                "msg_name",
                &format_args!(
                    "{:?}",
                    slice_from_raw_parts(msg_name.cast::<u8>(), *msg_namelen as usize)
                ),
            );
        }
        if !msg_iov.is_null() {
            let iov = unsafe { &*slice_from_raw_parts(msg_iov.cast::<iovec>(), *msg_iovlen) };
            s.field("msg_iov", &format_args!("{:?}", iov));
            s.field("msg_iovlen", &self.0.msg_iovlen);

            s.field("msg_iov_data", &IovData(iov));
            struct IovData<'a>(&'a [iovec]);
            impl Debug for IovData<'_> {
                fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    let mut s = f.debug_list();
                    for iovec { iov_base, iov_len } in self.0 {
                        if iov_base.is_null() {
                            let slice: &[u8] = &[];
                            s.entry(&slice);
                        }

                        let slice = unsafe { &*slice_from_raw_parts(iov_base.cast::<u8>(), *iov_len) };
                        s.entry(&format_args!("{slice:?}"));
                    }
                    s.finish()
                }
            }
        }
        s //
            .field("msg_control", &self.0.msg_control)
            .field("msg_controllen", &self.0.msg_controllen)
            .field("msg_flags", &self.0.msg_flags);

        s.finish()
    }
}

impl AsyncSend for SendSock<'_> {
    /// TODO: If there are more than `SCM_MAX_FD` file descriptors,
    /// and there is only one [`libc::sendmsg()`] call,
    /// the rest of the file descriptors will only be written when there is more data to write.
    ///
    /// Seems unlikely to happen in real programs, so this is probably fine.
    #[instrument(level = "debug", ret)]
    fn poll_send(
        self: Pin<&mut Self>,
        data_buf: &mut &mut [libc::iovec],
        ctrl_buf: &mut &mut [libc::iovec],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<IoCount>> {
        let SendSock { fd, err, is_closed } = Pin::into_inner(self);
        let mut guard = ready!(fd.poll_write_ready(cx))?;
        let fd = fd.as_raw_fd();

        if let Some(err) = err.take() {
            return Poll::Ready(Err(err));
        }
        if *is_closed {
            return Poll::Ready(Ok(IoCount { data: 0, ctrl: 0 }));
        }

        #[repr(C)]
        union CmsgBuf {
            buf: [u8; unsafe { CMSG_SPACE(SIZE_OF_RAWFD * SCM_MAX_FD) as _ }],
            _align: cmsghdr,
        }
        let mut cmsg_buf = CmsgBuf { buf: [0; _] };
        let cmsg_buf = unsafe { &mut cmsg_buf.buf };

        let mut written = IoCount { data: 0, ctrl: 0 };
        loop {
            if data_buf.is_empty() {
                break;
            }

            let msg_iov: *mut [iovec] = *data_buf;
            let ctrl_to_consume = ctrl_buf
                .iter()
                .map(|iovec| iovec.iov_len / size_of::<RawFd>())
                .sum::<usize>()
                .min(SCM_MAX_FD as _) as c_uint;

            let msg = msghdr {
                msg_name: ptr::null_mut(),
                msg_namelen: 0,
                msg_iov: msg_iov.ptr(),
                msg_iovlen: msg_iov.len(),
                msg_control: if ctrl_to_consume == 0 {
                    ptr::null_mut()
                } else {
                    cmsg_buf.as_mut_ptr().cast()
                },
                msg_controllen: if ctrl_to_consume == 0 {
                    0
                } else {
                    unsafe { CMSG_SPACE(SIZE_OF_RAWFD * ctrl_to_consume) as _ }
                },
                msg_flags: 0,
            };

            let mut cmsg_data = if ctrl_to_consume == 0 {
                ptr::null_mut()
            } else {
                let cmsg = unsafe { &mut *CMSG_FIRSTHDR(&msg) };
                cmsg.cmsg_level = SOL_SOCKET;
                cmsg.cmsg_type = SCM_RIGHTS;
                cmsg.cmsg_len = unsafe { CMSG_LEN(SIZE_OF_RAWFD * ctrl_to_consume) } as _;

                unsafe { CMSG_DATA(cmsg) }.cast::<RawFd>()
            };

            let mut ctrl_consumed = 0;
            let mut ctrl_iov_consumed = 0;
            let mut ctrl_consumed_from_last_iov = None;
            unsafe {
                for iovec { iov_base, iov_len } in ctrl_buf.iter_mut() {
                    let iov_len_in_rawfd = *iov_len as u32 / SIZE_OF_RAWFD;
                    match iov_len_in_rawfd.cmp(&(ctrl_to_consume - ctrl_consumed)) {
                        Ordering::Less => {
                            let len = ctrl_to_consume - iov_len_in_rawfd;
                            ctrl_consumed += len;

                            cmsg_data.copy_from(<*mut c_void>::cast::<RawFd>(*iov_base), len as _);
                            cmsg_data = cmsg_data.add(len as _);

                            ctrl_iov_consumed += 1;
                        }
                        Ordering::Greater => {
                            let len = ctrl_to_consume;
                            ctrl_consumed += len;

                            cmsg_data.copy_from(<*mut c_void>::cast::<RawFd>(*iov_base), len as _);
                            cmsg_data = cmsg_data.add(len as _);

                            ctrl_consumed_from_last_iov = Some(len as usize);
                        }
                        Ordering::Equal => {
                            let len = ctrl_to_consume - ctrl_consumed;
                            ctrl_consumed += len;

                            cmsg_data.copy_from(<*mut c_void>::cast::<RawFd>(*iov_base), len as _);
                            cmsg_data = cmsg_data.add(len as _);

                            ctrl_iov_consumed += 1;
                        }
                    }
                }
            }
            debug_assert_eq!(ctrl_consumed, ctrl_to_consume);
            debug_assert!({
                ctrl_to_consume == 0
                    || cmsg_data.cast::<u8>() <= unsafe { (cmsg_buf.as_mut_slice() as *mut [u8]).end() }
            });

            trace!("{:#?}", DbgMsg(msg));

            let data_to_consume = {
                let ret = unsafe { libc::sendmsg(fd, &msg, MSG_DONTWAIT) };
                trace!("{ret} = sendmsg({fd},{msg:#?})", msg = DbgMsg(msg));
                match ret {
                    -1 => {
                        let e = unsafe { *__errno_location() };
                        trace!(err = ?e, "err");
                        if e == libc::EWOULDBLOCK {
                            guard.clear_ready_matching(Ready::WRITABLE);
                        } else {
                            *err = Some(io::Error::from_raw_os_error(e));
                        }

                        break;
                    }
                    0 => {
                        *is_closed = true;
                        break;
                    }
                    ret => ret as usize,
                }
            };

            let mut data_consumed = 0;
            let mut data_iov_consumed = 0;
            for iovec { iov_base, iov_len } in data_buf.iter_mut() {
                match (*iov_len).cmp(&(data_to_consume - data_consumed)) {
                    Ordering::Less => {
                        data_consumed += *iov_len;
                        data_iov_consumed += 1;
                    }
                    Ordering::Equal => {
                        data_consumed += *iov_len;
                        data_iov_consumed += 1;

                        break;
                    }
                    Ordering::Greater => {
                        let len = data_to_consume - data_consumed;
                        data_consumed += len;
                        *iov_base = unsafe { iov_base.cast::<u8>().add(len).cast::<c_void>() };
                        *iov_len -= len;

                        break;
                    }
                }
            }
            debug_assert_eq!(data_consumed, data_to_consume);
            *data_buf = &mut mem::take(data_buf)[data_iov_consumed..];

            *ctrl_buf = &mut mem::take(ctrl_buf)[ctrl_iov_consumed..];
            if let Some(consumed) = ctrl_consumed_from_last_iov {
                let iovec { iov_base, iov_len } = &mut ctrl_buf[0];
                *iov_base = unsafe { iov_base.cast::<RawFd>().add(consumed).cast() };
                *iov_len -= consumed * size_of::<RawFd>();
            }

            written += IoCount { data: data_to_consume, ctrl: ctrl_to_consume as usize }
        }

        match written {
            IoCount { data: 0, ctrl: 0 } if let Some(err) = err.take() => {
                //
                Poll::Ready(Err(err))
            }
            IoCount { data: 0, ctrl: 0 } if *is_closed => {
                //
                Poll::Ready(Ok(IoCount { data: 0, ctrl: 0 }))
            }
            IoCount { data: 0, ctrl: 0 } if !guard.ready().is_writable() => {
                debug_assert!(*is_closed);
                Poll::Ready(Ok(IoCount { data: 0, ctrl: 0 }))
            }

            written => Poll::Ready(Ok(written)),
        }
    }
}

#[derive(Debug)]
struct NewIdManager {
    next_id: u32,
    unused_ids: VecDeque<u32>,
}

impl Default for NewIdManager {
    fn default() -> Self {
        Self { next_id: 2, unused_ids: VecDeque::new() }
    }
}

impl NewIdManager {
    fn newid(&mut self) -> u32 {
        self.unused_ids.pop_front().unwrap_or_else(|| {
            let id = self.next_id;
            self.next_id += 1;
            id
        })
    }

    fn delete_id(&mut self, id: u32) {
        if self.next_id - 1 == id {
            self.next_id = id;
        } else {
            let index = self.unused_ids.binary_search(&id).expect_err("id was already deleted");
            self.unused_ids.insert(index, id);
        }
    }
}
