use crate::{
    buf::recv::{
        RecvHandle, RecvState,
        io::{MessageInfo, RecvCallback},
        recv_handle::{Buf, CursorOwned},
    },
    client::Client,
    dispatch::register::{ClientCallback, RegisterListeners},
};
use ecs_compositor_core::{
    message_header,
    new::{self, object},
};
use std::{
    any::type_name,
    collections::BTreeMap,
    fmt::Debug,
    io,
    marker::PhantomPinned,
    mem,
    pin::Pin,
    sync::{Mutex, MutexGuard},
    task::{Context, Poll, Waker, ready},
};
use tracing::{instrument, trace, warn};

pub use self::queue::Queue;

mod queue;
pub mod register;

#[derive(Debug, Default)]
pub struct Dispatch {
    pub(crate) old_handle: Option<(ClientId, RecvHandle<'static>)>,
    pub(crate) obj: BTreeMap<u32, Vec<ClientId>>,
    pub(crate) dispatch: Vec<Option<DispatchClient>>,
    pub(crate) current: Option<CallbackState>,
}

impl Dispatch {
    fn register_obj(&mut self, id: ClientId, obj_iter: impl Iterator<Item = new::object<()>>) {
        for obj in obj_iter {
            let vec = self.obj.entry(obj.1).or_default();
            if !vec.contains(&id) {
                vec.push(id);
            }
        }
    }
    fn deregister_obj(&mut self, id: ClientId, obj_iter: impl Iterator<Item = new::object<()>>) {
        for obj in obj_iter {
            let vec = self.obj.entry(obj.1).or_default();
            if vec.contains(&id) {
                if let Some(pos) = vec.iter().position(|client_id| client_id == &id) {
                    vec.swap_remove(pos);
                } else {
                    warn!(?id, ?obj, "expected {id:?} to be registered in {obj:?}");
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct CallbackState {
    pub(crate) client_id: ClientId,
    message_count: usize,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub struct ClientId {
    id: usize,
}

pub(crate) trait GetDispatchClient {
    fn get_dispatch_client(&self, client_id: ClientId) -> &DispatchClient;
}
impl GetDispatchClient for Vec<Option<DispatchClient>> {
    fn get_dispatch_client(&self, client_id: ClientId) -> &DispatchClient {
        self.get(client_id.id)
            .and_then(Option::as_ref)
            .expect("client_ids always need to be valid")
    }
}

impl RecvCallback for Dispatch {
    /// # NOTE:
    /// If this returns `None`, this implies that the [`RecvHandle`] is finished,
    /// and the of caller of [`io::RecvState::recv()`] needs send it to the selected
    /// [`DispatchClient`] and set [`Self::current`] to [`None`] again.
    fn should_include(&mut self, hdr: message_header) -> Option<MessageInfo> {
        match &mut self.current {
            None => 'ok: {
                'err: {
                    let obj_id = hdr.object_id.id().get();
                    let Some(clients) = self.obj.get(&obj_id) else {
                        warn!(obj_id, ?hdr, "unknown object_id: {obj_id} in {hdr:?}");
                        break 'err;
                    };

                    match clients
                        .iter()
                        .filter_map(|&client_id| {
                            let dispatch_client = self
                                .dispatch
                                .get(client_id.id)
                                .and_then(Option::as_ref)
                                .expect("client_ids always need to be valid");
                            let info = dispatch_client.callback.lock().unwrap().should_include(hdr)?;
                            Some((client_id, info))
                        })
                        .next()
                    {
                        Some((dispatch_client, info)) => {
                            self.current = Some(CallbackState { client_id: dispatch_client, message_count: 0 });
                            break 'ok Some(info);
                        }
                        None => {
                            warn!("None of the registered clients accepted {hdr:?}");
                            break 'err;
                        }
                    }
                }

                warn!("NOTE: This WILL cause an io stall if no new task queries the IO!");
                None
            }
            Some(current) => {
                let client = self.dispatch.get_dispatch_client(current.client_id);
                client.callback.lock().unwrap().should_include(hdr)
            }
        }
    }

    /// TODO: search for other clients that listen to the same hdr if [`CallbackState::message_count`] is `0`
    fn should_include_post(&mut self, hdr: message_header, buf: Buf) -> bool {
        let buf: ecs_compositor_core::new::Buf = buf.into();
        let state = self
            .current
            .as_mut()
            .expect("self.should_include needs to have been called at this point");
        let client = self.dispatch.get_dispatch_client(state.client_id);

        match client.callback.lock().unwrap().should_include_post(hdr, buf.clone()) {
            false if state.message_count == 0 => {
                let obj_id = hdr.object_id.id().get();
                match self
                    .obj
                    .get(&obj_id)
                    .unwrap()
                    .iter()
                    .map(|&client_id| (client_id, self.dispatch.get_dispatch_client(client_id)))
                    .filter_map(|(client_id, client)| {
                        let mut callback = client.callback.lock().unwrap();
                        callback.should_include(hdr).map(|_| ())?;
                        callback.should_include_post(hdr, buf.clone()).then_some(client_id)
                    })
                    .next()
                {
                    Some(client_id) => {
                        state.client_id = client_id;
                        state.message_count = 1;
                        true
                    }
                    None => {
                        warn!("None of the registered clients accepted hdr={hdr:?} buf={buf:?}");
                        warn!("NOTE: This WILL cause an IO stall if no new task queries the IO!");
                        false
                    }
                }
            }
            false => false,
            true => {
                state.message_count += 1;
                true
            }
        }
    }

    fn slot_count(&mut self, actual: usize) -> usize {
        let expect = match &self.current {
            None => {
                warn!("pretty sure that this case should never have happen??");
                0
            }
            Some(state) => state.message_count,
        };
        debug_assert_eq!(
            expect,
            actual,
            "expected the slot_count of CallbackState and {} to be the same",
            type_name::<RecvState>()
        );
        actual
    }
}

pub struct DispatchClient {
    callback: &'static Mutex<dyn ClientCallback>,
    pub(crate) queue: &'static Queue<4, RecvHandle<'static>>,
    pub(crate) waker: Waker,
}

unsafe impl Send for DispatchClient {}
unsafe impl Sync for DispatchClient {}

impl Debug for DispatchClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchClient")
            .field("callback", &(&self.callback as *const _))
            .field("queue", &self.queue)
            .field("waker", &self.waker)
            .finish()
    }
}

#[derive(Debug)]
pub struct Listener<'a, C: RegisterListeners<'a>> {
    client: &'a Client,
    data: ListenerData<C>,
    _marker: PhantomPinned,
}

#[derive(Debug)]
struct ListenerData<C> {
    id: Option<ClientId>,
    callback: Mutex<C>,
    decode: C,
    queue: Queue<4, RecvHandle<'static>>,
}

struct PollReady<F, Fut> {
    f: F,
    fut: Option<Fut>,
}

#[doc(hidden)]
pub trait PollWithClientId {
    fn poll_with_client(self: Pin<&mut Self>, id: ClientId, cx: &mut Context<'_>) -> Poll<io::Result<bool>>;
}

impl<F, Fut> PollWithClientId for PollReady<F, Fut>
where
    F: Fn(ClientId) -> Fut,
    Fut: Future<Output = io::Result<bool>>,
{
    fn poll_with_client(self: Pin<&mut Self>, id: ClientId, cx: &mut Context<'_>) -> Poll<io::Result<bool>> {
        let s = unsafe { self.get_unchecked_mut() };

        let fut = match &mut s.fut {
            None => s.fut.insert((s.f)(id)),
            Some(fut) => fut,
        };
        // // Inherit `Pin` from above
        let fut = unsafe { Pin::new_unchecked(fut) };
        let res = ready!(fut.poll(cx));
        Poll::Ready(res)
    }
}

impl<'a, C: RegisterListeners<'a>> Listener<'a, C> {
    pub fn new(client: &'a Client, listener: C) -> Listener<'a, C>
    where
        C: Clone,
    {
        Listener {
            client,
            data: ListenerData {
                id: None,
                callback: Mutex::new(listener.clone()),
                decode: listener,
                queue: Queue::new(),
            },
            _marker: PhantomPinned,
        }
    }

    fn lock(self: Pin<&mut Self>) -> ListenerLock<'_, C> {
        unsafe {
            let Listener { client, data, .. }: &mut Listener<C> = self.get_unchecked_mut();
            ListenerLock { guard: client.0.recv_dispatch.lock().unwrap(), data }
        }
    }
}

impl<'a, C: RegisterListeners<'a>> Drop for Listener<'a, C> {
    fn drop(&mut self) {
        if let Some(id) = self.data.id {
            let mut listener = unsafe { Pin::new_unchecked(self) }.lock();
            listener.guard.dispatch[id.id] = None;

            for object(_, obj) in listener.data.decode.cleanup_registration_obj_list() {
                trace!(?obj, "deregistering client for object");
                let vec = &mut listener.guard.obj.get_mut(&obj).expect("this needs to exist");
                if let Some(idx) = vec.iter().position(|v| v == &id) {
                    let removed_id = vec.swap_remove(idx);
                    debug_assert_eq!(removed_id.id, id.id);
                }
            }
        }
    }
}

pub struct ListenerLock<'a, C> {
    data: &'a mut ListenerData<C>,
    guard: MutexGuard<'a, Dispatch>,
}

impl<'a, C: ClientCallback> ListenerLock<'a, C> {
    fn register(&mut self, cx: &mut Context<'_>) -> ClientId {
        unsafe {
            let s = &mut *self.data;
            let guard = &mut *self.guard;

            if let Some(id) = &s.id {
                let Some(Some(client)) = &mut guard.dispatch.get_mut(id.id) else {
                    panic!("listener is registered and therefore this should be `Some()`");
                };
                client.waker.clone_from(cx.waker());
                return *id;
            }

            let (id, slot) = match guard.dispatch.iter_mut().enumerate().find(|(_, val)| val.is_none()) {
                Some((id, slot)) => (id, slot),
                None => (guard.dispatch.len(), guard.dispatch.push_mut(None)),
            };

            s.id = Some(ClientId { id });
            *slot = Some(DispatchClient {
                callback: mem::transmute::<&Mutex<dyn ClientCallback + 'a>, &Mutex<dyn ClientCallback + 'static>>(
                    &s.callback,
                ),
                queue: mem::transmute::<&Queue<4, RecvHandle<'static>>, &'static Queue<4, RecvHandle<'static>>>(
                    &s.queue,
                ),
                waker: cx.waker().clone(),
            });
            ClientId { id }
        }
    }
}

impl<'a, C> Listener<'a, C>
where
    C: RegisterListeners<'a, Error: From<new::Error>> + Clone,
{
    pub fn recv<'outer>(
        self: Pin<&'outer mut Self>,
    ) -> impl Future<Output = io::Result<Option<Messages<'outer, 'a, C>>>> {
        let client = &self.client.0;
        ListenerRecv(
            Some(self),
            PollReady { f: |id| client.do_recv(id), fut: None },
        )
    }
}

struct ListenerRecv<'outer, 'a, C: RegisterListeners<'a>, Fut: PollWithClientId>(
    Option<Pin<&'outer mut Listener<'a, C>>>,
    Fut,
);

impl<'outer, 'a, C, Fut> Future for ListenerRecv<'outer, 'a, C, Fut>
where
    C: RegisterListeners<'a, Error: From<new::Error>> + Clone,
    Fut: PollWithClientId,
{
    type Output = io::Result<Option<Messages<'outer, 'a, C>>>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Self(s, fut) = unsafe { self.get_unchecked_mut() };
        let Some(listener) = s else { panic!("can only poll this future once") };
        let mut fut = unsafe { Pin::new_unchecked(fut) };

        let id = match listener.data.id {
            None => {
                let mut listener = listener.as_mut().lock();
                let id = listener.register(cx);
                listener.guard.register_obj(id, listener.data.decode.register_obj_list());
                debug_assert!(
                    !listener.data.decode.should_refresh_registration(),
                    "should_refresh_registration should be false at this point"
                );
                id
            }
            Some(id) if listener.data.decode.should_refresh_registration() => {
                let mut listener = listener.as_mut().lock();

                listener
                    .guard
                    .dispatch
                    .get_mut(id.id)
                    .and_then(Option::as_mut)
                    .expect("dispatch client has to be set")
                    .waker
                    .clone_from(cx.waker());

                listener.guard.deregister_obj(id, listener.data.decode.deregister_obj_list());
                listener.guard.register_obj(id, listener.data.decode.register_obj_list());
                listener.data.callback.lock().unwrap().clone_from(&listener.data.decode);
                debug_assert!(
                    !listener.data.decode.should_refresh_registration(),
                    "should_refresh_registration should be false at this point"
                );
                id
            }
            Some(id) => id,
        };

        let handle = loop {
            match listener.data.queue.pop() {
                Some(handle) => break handle,
                None => {
                    if ready!(fut.as_mut().poll_with_client(id, cx))? {
                        return Poll::Ready(Ok(None));
                    }
                }
            }
        };

        Poll::Ready(Ok(Some(Messages {
            listener: unsafe { s.take().unwrap().get_unchecked_mut() },
            handle: handle.cursor_owned(),
        })))
    }
}

pub struct Messages<'outer, 'a, C: RegisterListeners<'a>> {
    listener: &'outer mut Listener<'a, C>,
    handle: CursorOwned<'a>,
}

impl<'outer, 'a, C: RegisterListeners<'a> + Debug> Debug for Messages<'outer, 'a, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Messages").field("handle", &self.handle).finish()
    }
}
impl<'outer, 'a, C: RegisterListeners<'a, Error: From<new::Error> + Debug>> Iterator for Messages<'outer, 'a, C> {
    type Item = Result<(new::message_header, C::Output), C::Error>;
    #[instrument(level = "trace", name = "Messages::next()", skip_all)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.handle.is_empty() {
            return None;
        }

        let res = (|| {
            use ecs_compositor_core::new::{Decode, message_header};

            let Self { listener, handle } = self;
            trace!(?handle, "reading message");

            let mut buf = handle.read_buf(<message_header>::LEN)?;
            trace!(
                ?buf,
                buf.data = ?unsafe {&*buf.data},
                buf.ctrl = ?unsafe {&*buf.ctrl},
                cursor.offset = ?handle.offset,
                "buf"
            );

            let hdr = <message_header as Decode>::decode(&mut buf)?;
            trace!(?hdr, "hdr");

            let val = listener.data.decode.parse(hdr, handle)?;
            // trace!(?val, "val");

            Ok((hdr, val))
        })();

        Some(res)
    }
}
