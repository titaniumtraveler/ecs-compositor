use anyhow::Context;
use ecs_compositor_core::new::{self, Buf, BufLen, Encode, Message, Request, message, message_header, newid, object};
use ecs_compositor_tokio::{
    client::Client,
    dispatch::register::{ErrorEvent, List, Obj, ObjErr, ObjMulti},
};
use ecs_helpers::{
    protocols::new::protocols::wayland::{wl_display, wl_registry},
    tracing::setup_tracing,
};
use std::{
    io::{self, Write},
    marker::PhantomData,
    os::{fd::RawFd, unix::net::UnixStream},
    pin::pin,
    ptr,
};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    inner().await
}

/// Useful for testing purposes as it makes the compositor close the connection from the other side
const INVALID_WAYLAND_MESSAGE: message<Empty> = message(object((), 0), Empty);
struct Empty;
impl Message for Empty {
    type Interface = ();
    type Signature = ();
    type Direction = Request;
    const VERSION: u32 = 1;
    const NAME: &'static str = "<empty>";
    const OPCODE: u16 = 0;
    const CTRL_LEN: usize = 0;
}

impl Encode<<Empty as Message>::Signature> for Empty {
    type Error = new::Error;

    fn check_len(&self) -> ecs_compositor_core::new::BufLen {
        BufLen::DEFAULT
    }

    fn encode(&self, _buf: &mut Buf) -> Result<(), Self::Error> {
        Ok(())
    }
}

async fn inner() -> anyhow::Result<()> {
    setup_tracing();

    let client = Client::connect_to_sock().context("create wayland socket")?;

    let wl_display = object(wl_display::wl_display, 1);
    let wl_registry = object(wl_registry::wl_registry, 2);

    info!("sending");
    client
        .send((
            message(
                wl_display,
                wl_display::request::get_registry { registry: wl_registry.to_newid() },
            ),
            INVALID_WAYLAND_MESSAGE,
        ))
        .await?;
    info!("did send");
    // send_get_registry(client.sock()).context("send registry")?;

    let mut listener = pin!(client.recv(ObjMulti {
        multi: (
            Obj { list: wl_registry, _marker: PhantomData },
            ObjErr { list: wl_display, object_ids: wl_display },
        ),
        is_initial: true,
    }));

    info!("info");
    while let Some(msgs) = listener.as_mut().recv().await.context("listener.recv")? {
        for msg in msgs {
            match msg.context("parse message")?.1 {
                List::L01(List::L01(msg @ wl_registry::event::global { .. })) => println!("{msg:?}"),
                List::L01(List::L02(msg @ wl_registry::event::global_remove { .. })) => println!("{msg:?}"),
                List::L02(err @ ErrorEvent { .. }) => println!("{err:?}"),
            }
        }
    }

    println!("[EXIT]");
    Ok(())
}

fn send_get_registry(mut sock: &UnixStream) -> io::Result<()> {
    let display = object(wl_display::wl_display, 1);
    let registry = newid(wl_registry::wl_registry, 2);

    let mut data = [0u32; 0x1000];
    let data: *mut [u32] = &mut data;
    let ctrl_buf: *mut [RawFd] = &mut [];
    let buf = &mut Buf { data, ctrl: ctrl_buf };

    let msg = wl_display::request::get_registry { registry };
    let datalen = <message_header>::LEN + msg.check_len();
    let hdr = message_header {
        object_id: display,
        datalen: datalen.data as u16 * 4,
        opcode: wl_display::request::get_registry::OPCODE,
    };

    hdr.encode(buf)?;
    msg.encode(buf)?;
    message_header { object_id: object((), 0), datalen: <message_header>::LEN.data as u16 * 4, opcode: 0 }
        .encode(buf)?;

    sock.write_all(unsafe {
        &*ptr::slice_from_raw_parts(
            data.cast::<u8>(),
            (datalen + <message_header>::LEN).data * 4,
        )
    })?;

    Ok(())
}
