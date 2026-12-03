use phasesync::{FreeReturn, chunk_iter::ChunkInfo, helpers::try_while};
use std::{
    fmt::Debug,
    marker::PhantomData,
    sync::atomic::{
        AtomicU64,
        Ordering::{Acquire, Release},
    },
};
use tracing::info;

pub struct Shared<Buf, T, V> {
    pub value: V,
    pub _marker: PhantomData<(Buf, T)>,
}

impl<Buf: Debug, T: Debug, V: Debug> Debug for Shared<Buf, T, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("value", &self.value)
            .field("_marker", &self._marker)
            .finish()
    }
}

impl<Buf, T, V> Shared<Buf, T, V> {
    pub fn new(value: V) -> Self {
        Self { value, _marker: PhantomData }
    }
}

#[derive(Debug)]
pub struct Borrowed<Buf, T, V> {
    pub value: V,
    pub _marker: PhantomData<(Buf, T)>,
}

impl<Buf, T, V> Borrowed<Buf, T, V> {
    pub fn new(value: V) -> Self {
        Self { value, _marker: PhantomData }
    }
}

#[derive(Debug)]
pub struct Owned<Buf, T, V> {
    pub value: V,
    pub _marker: PhantomData<(Buf, T)>,
}

impl<Buf, T, V> Owned<Buf, T, V> {
    pub fn new(value: V) -> Self {
        Self { value, _marker: PhantomData }
    }
}

pub trait Ringbuf {
    type Phasesync;
    type Pos;
    type WrappingUsize;
    fn phasesync(&self) -> &Self::Phasesync;
}

pub trait Field<Buf: Ringbuf> {
    type Next;
    type Storage: FieldStorage;
    type Value: FieldValue<Buf, Self::Storage>;

    fn get_ref(buf: &Buf) -> &Self::Storage;
}

pub trait FieldValue<Buf: Ringbuf, Storage: FieldStorage>: Copy {
    fn from_storage(val: Storage::Value) -> Self;
    fn to_storage(self) -> Storage::Value;

    fn get_pos(self) -> Buf::Pos;
    fn set_pos(self, pos: Buf::Pos) -> Self;

    fn get_all_slots_dead(self) -> bool;
    fn set_all_slots_dead(self, all_slots_dead: bool) -> Self;
}

pub trait FieldStorage {
    type Value;

    fn load(&self) -> Self::Value;
    fn store(&self, value: Self::Value);
    fn try_exchange(&self, current: Self::Value, new: Self::Value) -> Result<Self::Value, Self::Value>;
}

impl FieldStorage for AtomicU64 {
    type Value = u64;

    fn load(&self) -> Self::Value {
        self.load(Acquire)
    }
    fn store(&self, value: Self::Value) {
        self.store(value, Release);
    }
    fn try_exchange(&self, current: Self::Value, new: Self::Value) -> Result<Self::Value, Self::Value> {
        self.compare_exchange(current, new, Release, Acquire)
    }
}

impl<Buf: Ringbuf, T: Field<Buf, Storage = Storage>, Storage: FieldStorage> FieldStorage for Shared<Buf, T, Storage> {
    type Value = Storage::Value;

    fn load(&self) -> Self::Value {
        self.value.load()
    }
    fn store(&self, value: Self::Value) {
        self.value.store(value);
    }
    fn try_exchange(&self, current: Self::Value, new: Self::Value) -> Result<Self::Value, Self::Value> {
        self.value.try_exchange(current, new)
    }
}

impl<Buf: Ringbuf, T: Field<Buf, Storage = Storage>, Storage: FieldStorage> FieldStorage for Borrowed<Buf, T, Storage> {
    type Value = Storage::Value;

    fn load(&self) -> Self::Value {
        self.value.load()
    }
    fn store(&self, value: Self::Value) {
        self.value.store(value);
    }
    fn try_exchange(&self, current: Self::Value, new: Self::Value) -> Result<Self::Value, Self::Value> {
        self.value.try_exchange(current, new)
    }
}

pub trait FieldKind {
    type Buf: Ringbuf;
    type Inner: Field<Self::Buf>;

    fn advance<Prev, Next>(
        self,
        prev: Prev,
        next: Next,
        buf: &Self::Buf,
        value: &mut <Self::Inner as Field<Self::Buf>>::Value,
        from: <Self::Buf as Ringbuf>::Pos,
        new_value: <Self::Inner as Field<Self::Buf>>::Value,
    ) where
        Prev: FieldKind<Buf = Self::Buf>,
        Prev::Inner: Field<Self::Buf, Next = Self::Inner>,
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>;

    fn set_with_next<Next>(
        &mut self,
        buf: &Self::Buf,
        next: Next,
        value: &mut <Next::Inner as Field<Self::Buf>>::Value,
        from: <Self::Buf as Ringbuf>::Pos,
        new_value: <Next::Inner as Field<Self::Buf>>::Value,
    ) where
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>;
    fn notify_all_slot_dead(
        &mut self,
        buf: &Self::Buf,
        value: &mut <Self::Inner as Field<Self::Buf>>::Value,
        cond: impl FnMut(<Self::Inner as Field<Self::Buf>>::Value, <Self::Inner as Field<Self::Buf>>::Value) -> bool,
    ) -> bool {
        try_apply_while_mut::<Self::Buf, Self::Inner>(buf, value, |value| value.set_all_slots_dead(true), cond)
    }
}
fn try_apply_while_mut<Buf, This>(
    buf: &Buf,
    val: &mut This::Value,
    mut f: impl FnMut(This::Value) -> This::Value,
    mut cond: impl FnMut(This::Value, This::Value) -> bool,
) -> bool
where
    Buf: Ringbuf,
    This: Field<Buf>,
{
    loop {
        match This::get_ref(buf).try_exchange(val.to_storage(), f(*val).to_storage()) {
            Ok(_old) => return true,
            Err(actual) => {
                let actual = This::Value::from_storage(actual);
                let res = cond(*val, actual);
                *val = actual;
                if !res {
                    return false;
                }
            }
        }
    }
}

impl<const MAX: usize, const LEN: usize, Buf, This, T> FieldKind for &Shared<Buf, This, T>
where
    Buf: Ringbuf<
            Phasesync = phasesync::Phasesync<MAX, LEN>,
            Pos = phasesync::Pos<MAX>,
            WrappingUsize = phasesync::WrappingUsize<MAX>,
        >,
    This: Field<Buf>,
{
    type Buf = Buf;
    type Inner = This;

    fn advance<Prev, Next>(
        self,
        mut prev: Prev,
        mut next: Next,
        buf: &Self::Buf,
        value: &mut This::Value,
        orig_from: Buf::Pos,
        mut new_value: This::Value,
    ) where
        Prev: FieldKind<Buf = Self::Buf>,
        Prev::Inner: Field<Buf, Next = Self::Inner>,
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Buf, Next = Next::Inner>,
    {
        let mut next_val = <Next::Inner as Field<Buf>>::Value::from_storage(Next::Inner::get_ref(buf).load());

        let slots = orig_from..=new_value.get_pos();
        if buf.phasesync().fast_path(slots.clone()) {
            info!("fast_path");
            return;
        }
        buf.phasesync().reset_slots(slots);

        info!("not fast_path");
        let mut from = new_value.get_pos();
        let mut upto = next_val.get_pos();
        while let FreeReturn::AllSlotsDead = {
            info!("set_in_search_range_with_commit");
            buf.phasesync()
                .set_in_search_range_with_commit((from + Buf::WrappingUsize::new(1))..=upto, |new_pos| {
                    new_value = new_value.set_pos(new_pos);
                    prev.set_with_next(buf, self, value, orig_from, new_value);
                    info!("commit");
                })
        } {
            info!("all slots dead");
            if !next.notify_all_slot_dead(buf, &mut next_val, |old, new| {
                let old_pos = old.get_pos();
                let new_pos = new.get_pos();

                match old_pos == new_pos {
                    true => true,
                    false => {
                        from = old_pos;
                        upto = new_pos;
                        false
                    }
                }
            }) {
                continue;
            }

            info!("successfully set all slots dead");
            break;
        }
    }

    fn set_with_next<Next>(
        &mut self,
        buf: &Self::Buf,
        _next: Next,
        value: &mut <Next::Inner as Field<Buf>>::Value,
        orig_from: Buf::Pos,
        new_value: <Next::Inner as Field<Buf>>::Value,
    ) where
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>,
    {
        // Since we are `Shared` and use `Next::get_all_slots_dead()` as notification on whether mark our
        // first slot as responsible, we need to take care to check its status when setting it.

        let mut is_first = true;
        try_apply_while_mut::<Buf, Next::Inner>(
            buf,
            value,
            |value| {
                if value.get_all_slots_dead() && is_first {
                    is_first = false;
                    let chunk = buf.phasesync().load_chunk(ChunkInfo::from(orig_from));
                    try_while(chunk.chunk, chunk.val, |_| true, |val| val & !chunk.mask);
                }
                new_value
            },
            |_, _| true,
        );
    }
}

impl<Buf: Ringbuf, This, T> FieldKind for &mut Owned<Buf, This, T>
where
    Buf: Ringbuf,
    This: Field<Buf, Value: Debug>,
{
    type Buf = Buf;
    type Inner = This;

    fn advance<Prev, Next>(
        self,
        mut prev: Prev,
        _next: Next,
        buf: &Self::Buf,
        value: &mut This::Value,
        from: Buf::Pos,
        new_value: This::Value,
    ) where
        Prev: FieldKind<Buf = Self::Buf>,
        Prev::Inner: Field<Self::Buf, Next = Self::Inner>,
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>,
    {
        prev.set_with_next(buf, self, value, from, new_value)
    }

    fn set_with_next<Next>(
        &mut self,
        buf: &Self::Buf,
        _next: Next,
        value: &mut <Next::Inner as Field<Buf>>::Value,
        _from: Buf::Pos,
        new_value: <Next::Inner as Field<Buf>>::Value,
    ) where
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>,
    {
        // `notify_all_slot_dead()` is never called for `Self::Inner`, so no special handling required.
        *value = new_value;
        Next::Inner::get_ref(buf).store(new_value.to_storage());
    }
}

impl<Buf, This, Storage> FieldKind for &Borrowed<Buf, This, Storage>
where
    Buf: Ringbuf,
    This: Field<Buf, Value: Debug>,
{
    type Buf = Buf;
    type Inner = This;

    fn advance<Prev, Next>(
        self,
        _prev: Prev,
        _next: Next,
        _buf: &Self::Buf,
        _value: &mut <Self::Inner as Field<Self::Buf>>::Value,
        _from: <Self::Buf as Ringbuf>::Pos,
        _new_value: <Self::Inner as Field<Self::Buf>>::Value,
    ) where
        Prev: FieldKind<Buf = Self::Buf>,
        Prev::Inner: Field<Self::Buf, Next = Self::Inner>,
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>,
    {
        unimplemented!(
            "calling `{advance}` on `{self}` is invalid",
            advance = std::any::type_name_of_val(&Self::advance::<Prev, Next>),
            self = std::any::type_name_of_val(self),
        )
    }

    fn set_with_next<Next>(
        &mut self,
        buf: &Self::Buf,
        _next: Next,
        value: &mut <Next::Inner as Field<Self::Buf>>::Value,
        _from: <Self::Buf as Ringbuf>::Pos,
        new_value: <Next::Inner as Field<Self::Buf>>::Value,
    ) where
        Next: FieldKind<Buf = Self::Buf>,
        Self::Inner: Field<Self::Buf, Next = Next::Inner>,
    {
        // `notify_all_slot_dead()` is never called for `Self::Inner`, so no special handling
        // required.
        *value = new_value;
        Next::Inner::get_ref(buf).store(new_value.to_storage());
    }
}

//
// fn t(buf: &Buffer, from: Pos, new_value: Info) {
//     let SharedState { wait, free } = &buf.shared;
//
//     let mut value = <Info as FieldValue<Buffer, AtomicU64>>::from_storage(FieldStorage::load(Free::get_ref(buf)));
//     free.advance(wait, wait, buf, &mut value, from, new_value);
//     wait.advance(free, free, buf, &mut value, from, new_value);
// }
