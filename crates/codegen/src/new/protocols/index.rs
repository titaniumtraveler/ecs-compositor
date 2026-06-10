use crate::new::protocols::Protocols;
use std::ops::Index;
use wayland_scanner_lib::protocol::{Arg, Entry, Enum, Interface, Message, Protocol};

pub enum Idx {
    Proto(ProtoIdx),
    Iface(IfaceIdx),

    Request(RequestIdx),
    RequestArg(RequestArgIdx),

    Event(EventIdx),
    EventArg(EventArgIdx),

    Enum(EnumIdx),
    EnumEntry(EnumEntryIdx),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtoIdx(pub [usize; 1]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct IfaceIdx(pub [usize; 2]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestIdx(pub [usize; 3]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestArgIdx(pub [usize; 4]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventIdx(pub [usize; 3]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventArgIdx(pub [usize; 4]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EnumIdx(pub [usize; 3]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EnumEntryIdx(pub [usize; 4]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MessageKind {
    Request,
    Event,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageIdx(pub [usize; 3], pub MessageKind);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageArgIdx(pub [usize; 4], pub MessageKind);

impl ProtoIdx {
    pub fn iface(self, iface: usize) -> IfaceIdx {
        let Self([proto]) = self;
        IfaceIdx([proto, iface])
    }
}
impl IfaceIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..]) = self;
        ProtoIdx([proto])
    }

    pub fn request(self, request: usize) -> RequestIdx {
        let Self([proto, iface]) = self;
        RequestIdx([proto, iface, request])
    }
    pub fn event(self, event: usize) -> EventIdx {
        let Self([proto, iface]) = self;
        EventIdx([proto, iface, event])
    }
    pub fn message(self, message: usize, kind: MessageKind) -> MessageIdx {
        let Self([proto, iface]) = self;
        MessageIdx([proto, iface, message], kind)
    }
    pub fn enum_(self, enum_: usize) -> EnumIdx {
        let Self([proto, iface]) = self;
        EnumIdx([proto, iface, enum_])
    }
}
impl RequestIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..]) = self;
        ProtoIdx([proto])
    }
    pub fn iface(self) -> IfaceIdx {
        let Self([proto, iface, ..]) = self;
        IfaceIdx([proto, iface])
    }

    pub fn arg(self, arg: usize) -> RequestArgIdx {
        let Self([proto, iface, request]) = self;
        RequestArgIdx([proto, iface, request, arg])
    }
}
impl EventIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..]) = self;
        ProtoIdx([proto])
    }
    pub fn iface(self) -> IfaceIdx {
        let Self([proto, iface, ..]) = self;
        IfaceIdx([proto, iface])
    }

    pub fn arg(self, arg: usize) -> EventArgIdx {
        let Self([proto, iface, event]) = self;
        EventArgIdx([proto, iface, event, arg])
    }
}
impl MessageIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..], _) = self;
        ProtoIdx([proto])
    }
    pub fn iface(self) -> IfaceIdx {
        let Self([proto, iface, ..], _) = self;
        IfaceIdx([proto, iface])
    }

    pub fn arg(self, arg: usize) -> MessageArgIdx {
        let Self([proto, iface, message], kind) = self;
        dbg!(MessageArgIdx([proto, iface, message, arg], kind))
    }
}
impl MessageArgIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..], _) = self;
        ProtoIdx([proto])
    }
    pub fn iface(self) -> IfaceIdx {
        let Self([proto, iface, ..], _) = self;
        IfaceIdx([proto, iface])
    }
    pub fn msg(self) -> MessageIdx {
        let Self([proto, iface, message, ..], kind) = self;
        MessageIdx([proto, iface, message], kind)
    }
}
impl EnumIdx {
    pub fn proto(self) -> ProtoIdx {
        let Self([proto, ..]) = self;
        ProtoIdx([proto])
    }
    pub fn iface(self) -> IfaceIdx {
        let Self([proto, iface, ..]) = self;
        IfaceIdx([proto, iface])
    }

    pub fn entry(self, entry: usize) -> EnumEntryIdx {
        let Self([proto, iface, enum_]) = self;
        EnumEntryIdx([proto, iface, enum_, entry])
    }
}

impl From<RequestIdx> for MessageIdx {
    fn from(value: RequestIdx) -> Self {
        Self(value.0, MessageKind::Request)
    }
}
impl From<EventIdx> for MessageIdx {
    fn from(value: EventIdx) -> Self {
        Self(value.0, MessageKind::Event)
    }
}
impl From<RequestArgIdx> for MessageArgIdx {
    fn from(value: RequestArgIdx) -> Self {
        Self(value.0, MessageKind::Request)
    }
}
impl From<EventArgIdx> for MessageArgIdx {
    fn from(value: EventArgIdx) -> Self {
        Self(value.0, MessageKind::Event)
    }
}

macro_rules! impl_from_T_to_idx {
    ($(impl From<$T:ty> for $variant:expr;)+) => {
        $(
            impl From<$T> for Idx {
                fn from(value: $T) -> Self {
                    $variant(value)
                }
            }
        )+
    };
}

impl_from_T_to_idx! {
    impl From<ProtoIdx> for Idx::Proto;
    impl From<IfaceIdx> for Idx::Iface;

    impl From<RequestIdx> for Idx::Request;
    impl From<RequestArgIdx> for Idx::RequestArg;

    impl From<EventIdx> for Idx::Event;
    impl From<EventArgIdx> for Idx::EventArg;

    impl From<EnumIdx> for Idx::Enum;
    impl From<EnumEntryIdx> for Idx::EnumEntry;
}

impl From<MessageIdx> for Idx {
    fn from(MessageIdx(idx, kind): MessageIdx) -> Self {
        match kind {
            MessageKind::Request => RequestIdx(idx).into(),
            MessageKind::Event => EventIdx(idx).into(),
        }
    }
}
impl From<MessageArgIdx> for Idx {
    fn from(MessageArgIdx(idx, kind): MessageArgIdx) -> Self {
        match kind {
            MessageKind::Request => RequestArgIdx(idx).into(),
            MessageKind::Event => EventArgIdx(idx).into(),
        }
    }
}

impl Index<ProtoIdx> for Protocols {
    type Output = Protocol;
    fn index(&self, idx: ProtoIdx) -> &Self::Output {
        let ProtoIdx([proto]) = idx;
        &self.protocols[proto]
    }
}
impl Index<IfaceIdx> for Protocols {
    type Output = Interface;
    fn index(&self, idx: IfaceIdx) -> &Self::Output {
        let IfaceIdx([proto, iface]) = idx;
        &self.protocols[proto].interfaces[iface]
    }
}
impl Index<RequestIdx> for Protocols {
    type Output = Message;
    fn index(&self, idx: RequestIdx) -> &Self::Output {
        let RequestIdx([proto, iface, request]) = idx;
        &self.protocols[proto].interfaces[iface].requests[request]
    }
}
impl Index<RequestArgIdx> for Protocols {
    type Output = Arg;
    fn index(&self, idx: RequestArgIdx) -> &Self::Output {
        let RequestArgIdx([proto, iface, request, arg]) = idx;
        &self.protocols[proto].interfaces[iface].requests[request].args[arg]
    }
}
impl Index<EventIdx> for Protocols {
    type Output = Message;
    fn index(&self, idx: EventIdx) -> &Self::Output {
        let EventIdx([proto, iface, request]) = idx;
        &self.protocols[proto].interfaces[iface].events[request]
    }
}
impl Index<EventArgIdx> for Protocols {
    type Output = Arg;
    fn index(&self, idx: EventArgIdx) -> &Self::Output {
        let EventArgIdx([proto, iface, event, arg]) = idx;
        &self.protocols[proto].interfaces[iface].events[event].args[arg]
    }
}
impl Index<MessageIdx> for Protocols {
    type Output = Message;
    fn index(&self, idx: MessageIdx) -> &Self::Output {
        let MessageIdx([proto, iface, message], kind) = idx;
        match kind {
            MessageKind::Request => &self.protocols[proto].interfaces[iface].requests[message],
            MessageKind::Event => &self.protocols[proto].interfaces[iface].events[message],
        }
    }
}
impl Index<MessageArgIdx> for Protocols {
    type Output = Arg;
    fn index(&self, idx: MessageArgIdx) -> &Self::Output {
        let MessageArgIdx([proto, iface, message, arg], kind) = idx;
        dbg!(idx);
        match kind {
            MessageKind::Request => dbg!(&self.protocols[proto].interfaces[iface].requests[message].args[arg]),
            MessageKind::Event => dbg!(&self.protocols[proto].interfaces[iface].events[message].args[arg]),
        }
    }
}
impl Index<EnumIdx> for Protocols {
    type Output = Enum;
    fn index(&self, idx: EnumIdx) -> &Self::Output {
        let EnumIdx([proto, iface, enum_]) = idx;
        &self.protocols[proto].interfaces[iface].enums[enum_]
    }
}
impl Index<EnumEntryIdx> for Protocols {
    type Output = Entry;
    fn index(&self, idx: EnumEntryIdx) -> &Self::Output {
        let EnumEntryIdx([proto, iface, enum_, entry]) = idx;
        &self.protocols[proto].interfaces[iface].enums[enum_].entries[entry]
    }
}
