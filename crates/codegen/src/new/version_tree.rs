#![allow(unused)]
use crate::new::ProtocolStore;
use std::{fmt::Display, io};
use wayland_scanner_lib::protocol::{Arg, Interface, Type};

#[derive(Debug)]
struct Item {
    version: u32,
    id: Id,
    kind: Kind,
}

#[derive(Debug)]
struct Id {
    proto: usize,
    iface: usize,
    message: usize,
    arg: usize,
}

#[derive(Debug)]
enum Kind {
    Request,
    Event,
    Enum,
}

pub fn main(mut w: impl io::Write, store: &ProtocolStore) -> io::Result<()> {
    let (id, proto, _) = store
        .interfaces()
        .find(|(_, proto, iface)| proto.name == "wayland" && iface.name == "wl_compositor")
        .unwrap();
    let mut indent = Indent(0);
    let mut stack = Vec::new();
    stack.push(Item {
        version: 1,
        id: {
            let [proto, iface] = id;
            Id { proto, iface, message: 0, arg: 0 }
        },
        kind: Kind::Request,
    });
    indent.enter(&mut w, "fork")?;
    #[allow(clippy::while_let_loop)]
    'stack: loop {
        let Some(mut item) = stack.pop() else {
            break;
        };
        let iface = &store.protocols[item.id.proto].interfaces[item.id.iface];
        // writeln!(
        //     w,
        //     "{indent}// enter: {name}, stack.len = {stack_len}",
        //     name = iface.name,
        //     stack_len = stack.len(),
        // )?;
        for version in item.version..=iface.version {
            loop {
                match item.kind {
                    Kind::Request => {
                        if item.id.message == 0 && item.id.arg == 0 {
                            writeln!(
                                w,
                                "{indent}-```rust {proto}::{iface}<{version}>```",
                                proto = proto.name,
                                iface = iface.name,
                            )?;
                            indent.enter(&mut w, "request")?;
                        }

                        for (msg_id, msg) in iface
                            .requests
                            .iter()
                            .enumerate()
                            .skip(item.id.message)
                            .filter(|(_, req)| req.since == version)
                        {
                            if item.id.arg == 0 {
                                writeln!(w, "{indent}- request:```rust {msg}()```", msg = msg.name)?;
                                indent.enter(&mut w, "arg")?;
                            }
                            for (arg_id, arg) in msg.args.iter().enumerate().skip(item.id.arg) {
                                writeln!(
                                    w,
                                    "{indent}- arg```rust |{arg}: {typ}|```",
                                    arg = arg.name,
                                    typ = A(arg),
                                )?;
                                if let Type::NewId = arg.typ
                                    && let Some(interface) = &arg.interface
                                {
                                    indent.enter(&mut w, "fork")?;
                                    stack.push(Item {
                                        kind: Kind::Request,
                                        id: Id { message: msg_id, arg: arg_id + 1, ..item.id },
                                        version,
                                    });
                                    stack.push(Item {
                                        kind: Kind::Request,
                                        id: store
                                            .interfaces()
                                            .find(|(_, _, iface)| &iface.name == interface)
                                            .map(|([proto, iface], _, _)| Id { proto, iface, message: 0, arg: 0 })
                                            .unwrap(),
                                        version,
                                    });
                                    // writeln!(
                                    //     w,
                                    //     "{indent}// fork: {}, stack.len = {}",
                                    //     iface.name,
                                    //     stack.len(),
                                    // )?;
                                    continue 'stack;
                                }
                            }
                            item.id.arg = 0;
                            indent.exit(&mut w, "arg")?;
                        }
                        item.id.message = 0;
                        item.kind = Kind::Event;
                        indent.exit(&mut w, "request")?;
                        continue;
                    }
                    Kind::Event => {
                        item.kind = Kind::Enum;
                        continue;
                    }
                    Kind::Enum => {
                        item.kind = Kind::Request;
                        break;
                    }
                }
            }
        }
        // writeln!(
        //     w,
        //     "{indent}// exit: {}, stack.len = {}",
        //     iface.name,
        //     stack.len(),
        // )?;
        indent.exit(&mut w, "fork")?;
    }

    Ok(())
}

struct Indent(usize);
impl Indent {
    #[allow(unused)]
    fn enter(&mut self, mut w: impl io::Write, name: &str) -> io::Result<()> {
        self.0 += 1;
        // writeln!(w, "{self}// {name:?} >> indent {} {{", self.0)?;
        Ok(())
    }
    #[allow(unused)]
    fn exit(&mut self, mut w: impl io::Write, name: &str) -> io::Result<()> {
        // writeln!(w, "{self}// {name:?} << indent {} }}", self.0)?;
        self.0 -= 1;
        Ok(())
    }
}
impl Display for Indent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:indent$}", "", indent = (self.0 - 1) * 2)
    }
}

struct A<'a>(&'a Arg);

impl Display for A<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Arg { typ, interface, enum_, .. } = &self.0;
        match typ {
            Type::Int => f.write_str("int")?,
            Type::Uint => f.write_str("uint")?,
            Type::Fixed => f.write_str("fixed")?,
            Type::String => f.write_str("string")?,
            Type::Object => f.write_str("object")?,
            Type::NewId => f.write_str("newid")?,
            Type::Array => f.write_str("array")?,
            Type::Fd => f.write_str("fd")?,
            Type::Destructor => f.write_str("<destructor>")?,
        }

        if let Some(interface) = interface {
            write!(f, "<{interface}>")?;
        }
        if let Some(enum_) = enum_ {
            write!(f, "<{enum_}>")?;
        }

        Ok(())
    }
}
