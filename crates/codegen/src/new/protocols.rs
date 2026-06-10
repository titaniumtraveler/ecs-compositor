use crate::{
    builder::{self, Context},
    new::{
        Ctx, Event, ItemContext, Request, display_err,
        v::{CodegenInterface, DefaultConfig},
    },
};
use quote::ToTokens;
use std::path::Path;
use wayland_scanner_lib::protocol as data;

pub mod index;

#[derive(Default)]
pub struct Protocols {
    pub protocols: Vec<data::Protocol>,
}

impl Protocols {
    pub fn read(&mut self, path: &Path) -> syn::Result<&mut Self> {
        let proto = crate::read_xml_to_protocol(path)?;
        self.protocols.push(proto);
        Ok(self)
    }

    pub fn read_protocols<'a>(&mut self, iter: impl IntoIterator<Item = builder::Event<'a>>) -> syn::Result<()> {
        use builder::Event;

        let mut context = Context::default();
        for event in iter {
            match event {
                Event::EnterDir { in_dir, .. } => {
                    if let Some(path) = in_dir {
                        context.in_dir.push(path);
                    }
                }
                Event::Protocol { in_file, .. } => {
                    {
                        context.in_buf.clear();
                        context.in_buf.extend(&context.in_dir);

                        context.in_buf.push(in_file);
                    }

                    self.read(&context.in_buf)?;
                }
                Event::ExitDir { in_dir, .. } => {
                    if in_dir {
                        context.in_dir.pop();
                    }
                }
            }
        }
        Ok(())
    }

    pub fn protocols(&self) -> impl Iterator<Item = ([usize; 1], &data::Protocol)> {
        self.protocols.iter().enumerate().map(|(id, proto)| ([id], proto))
    }
    pub fn interfaces(&self) -> impl Iterator<Item = ([usize; 2], &data::Protocol, &data::Interface)> {
        self.protocols().flat_map(|([proto_id], proto)| {
            proto
                .interfaces
                .iter()
                .enumerate()
                .map(move |(iface_id, iface)| ([proto_id, iface_id], proto, iface))
        })
    }

    pub fn enums(&self) -> impl Iterator<Item = ItemContext<'_, &data::Enum>> {
        self.interfaces().flat_map(|([proto_id, iface_id], proto, iface)| {
            iface.enums.iter().enumerate().map(move |(id, item)| ItemContext {
                ctx: Ctx::EMPTY,
                id: [proto_id, iface_id, id],
                proto,
                iface,
                item,
                max_version: u16::MAX,
            })
        })
    }
    pub fn requests(&self) -> impl Iterator<Item = ItemContext<'_, (Request, &data::Message)>> {
        self.interfaces().flat_map(|([proto_id, iface_id], proto, iface)| {
            iface.requests.iter().enumerate().map(move |(id, item)| ItemContext {
                ctx: Ctx::EMPTY,
                id: [proto_id, iface_id, id],
                proto,
                iface,
                item: (Request, item),
                max_version: u16::MAX,
            })
        })
    }
    pub fn events(&self) -> impl Iterator<Item = ItemContext<'_, (Event, &data::Message)>> {
        self.interfaces().flat_map(|([proto_id, iface_id], proto, iface)| {
            iface.requests.iter().enumerate().map(move |(id, item)| ItemContext {
                ctx: Ctx::EMPTY,
                id: [proto_id, iface_id, id],
                proto,
                iface,
                item: (Event, item),
                max_version: u16::MAX,
            })
        })
    }

    pub fn generate(&self, writer: impl std::io::Write, format_output: bool) -> syn::Result<()> {
        self.generate_with_codegen(DefaultConfig { store: self }, writer, format_output)
    }
    pub fn generate_with_codegen<'a>(
        &'a self,
        mut codegen: impl CodegenInterface<'a>,
        mut writer: impl std::io::Write,
        format_output: bool,
    ) -> syn::Result<()> {
        let tokens = codegen.protocols()?.into_token_stream();
        writer
            .write_all(crate::new::fmt(tokens, format_output)?.as_bytes())
            .map_err(display_err)?;
        Ok(())
    }
}
