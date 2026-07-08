use crate::{
    chunk_iter::{ChunkInfo, ChunkIter},
    helpers::{bitmask_range, lowest_one, try_while, try_while_mut},
};
use std::{
    ops::RangeInclusive,
    sync::atomic::{AtomicU64, Ordering::*},
};

pub use crate::position::{CarryingAdd, Pos, WrappingU6, WrappingUsize};

pub mod chunk_iter;
pub mod helpers;
mod position;

/// Synchronization primitive to allow the coordination of ring-buffer shaped resources between
/// multiple threads.
///
/// See [`examples/`](./examples/) for examples on how to use this.
#[repr(transparent)]
pub struct Phasesync<const MAX: usize, const LEN: usize> {
    pub chunks: [AtomicU64; LEN],
}

impl<const MAX: usize, const LEN: usize> Phasesync<MAX, LEN> {
    pub fn new() -> Self {
        Self { chunks: [const { AtomicU64::new(u64::MAX) }; _] }
    }
}

impl<const MAX: usize, const LEN: usize> Default for Phasesync<MAX, LEN> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const MAX: usize, const LEN: usize> Phasesync<MAX, LEN> {
    /// Main function of [`Phasesync`].
    /// Frees the range of slots, and then searches for the next active slot in this phase as
    /// set by `until`.
    ///
    /// See [`FreeReturn`] and more importantly [`FreeReturn::AllSlotsDead`] for details.
    pub fn free_slots(
        &self,
        slots: RangeInclusive<Pos<MAX>>,
        until: Pos<MAX>,
        commit: impl FnMut(Pos<MAX>),
    ) -> FreeReturn<MAX> {
        if self.fast_path(slots.clone()) {
            return FreeReturn::Successful;
        }

        self.slow_path(slots, until, commit)
    }

    #[must_use]
    pub fn fast_path(&self, slots: RangeInclusive<Pos<MAX>>) -> bool {
        Self::chunk_iter(slots).map(self.load_chunk_fn()).all(
            |LoadedChunk { chunk, mask, val, .. }| {
                try_while(chunk, val, |val| val & mask == mask, |val| val & !mask)
            },
        )
    }

    // reset all slots to `1u1`
    pub fn reset_slots(&self, slots: RangeInclusive<Pos<MAX>>) {
        Self::chunk_iter(slots.clone())
            .map(self.load_chunk_fn())
            .for_each(|LoadedChunk { chunk, mask, val, .. }| {
                assert!(try_while(chunk, val, |_| true, |val| val | mask))
            });
    }

    // TODO: actually document the steps involved
    fn slow_path(
        &self,
        slots: RangeInclusive<Pos<MAX>>,
        until: Pos<MAX>,
        commit: impl FnMut(Pos<MAX>),
    ) -> FreeReturn<MAX> {
        self.reset_slots(slots.clone());

        let search_range = {
            let upper = slots.into_inner().1;

            (upper + WrappingUsize::<MAX>::new(1))..=until
        };
        self.set_in_search_range(search_range, commit)
    }

    pub fn set_in_search_range(
        &self,
        search_range: RangeInclusive<Pos<MAX>>,
        mut commit: impl FnMut(Pos<MAX>),
    ) -> FreeReturn<MAX> {
        Self::chunk_iter(search_range)
            .map(self.load_chunk_fn())
            .find_map(|LoadedChunk { chunk, mut mask, mut val, info }| {
                let mut lower = info.lower;
                while let Some(index) = lowest_one(val & mask).map(WrappingU6::new) {
                    let slot = Pos { chunk: info.chunk, index };

                    if let Some(prev_index) = (*index)
                        .checked_sub(1)
                        .filter(|&prev_index| *lower < prev_index)
                    {
                        match try_while_mut(
                            chunk,
                            &mut val,
                            |val| val & (1 << *index) == 1,
                            |val| val | bitmask_range(*lower, prev_index),
                        ) {
                            true => mask = bitmask_range(prev_index, *info.upper),
                            false => continue,
                        }
                    }

                    commit(slot);

                    match try_while_mut(
                        chunk,
                        &mut val,
                        |val| val & (1 << *index) >> *index == 1,
                        |val| val & !(1 << *index),
                    ) {
                        true => return Some(FreeReturn::Selected { slot }),
                        false => lower = index,
                    }
                }
                None
            })
            .unwrap_or(FreeReturn::AllSlotsDead)
    }

    pub fn set_in_search_range_with_commit(
        &self,
        search_range: RangeInclusive<Pos<MAX>>,
        mut commit: impl FnMut(Pos<MAX>),
    ) -> FreeReturn<MAX> {
        let end = *search_range.end();
        Self::chunk_iter(search_range)
            .map(self.load_chunk_fn())
            .find_map(|LoadedChunk { chunk, mut mask, mut val, info }| {
                let mut lower = info.lower;
                while let Some(index) = lowest_one(val & mask).map(WrappingU6::new) {
                    let slot = Pos { chunk: info.chunk, index };

                    if let Some(prev_index) = (*index)
                        .checked_sub(1)
                        .filter(|&prev_index| *lower < prev_index)
                    {
                        match try_while_mut(
                            chunk,
                            &mut val,
                            |val| val & (1 << *index) == 1,
                            |val| val | bitmask_range(*lower, prev_index),
                        ) {
                            true => mask = bitmask_range(prev_index, *info.upper),
                            false => continue,
                        }
                    }

                    commit(slot);

                    match try_while_mut(
                        chunk,
                        &mut val,
                        |val| val & (1 << *index) >> *index == 1,
                        |val| val & !(1 << *index),
                    ) {
                        true => return Some(FreeReturn::Selected { slot }),
                        false => lower = index,
                    }
                }
                None
            })
            .unwrap_or_else(|| {
                commit(end);
                FreeReturn::AllSlotsDead
            })
    }

    /// Iterator over the range of bits of each chunk described by `slots`.
    /// Note if `end.chunk < start.chunk`, this *will* correctly wrap around `const LEN`
    fn chunk_iter(slots: RangeInclusive<Pos<MAX>>) -> ChunkIter<MAX> {
        ChunkIter::new(slots)
    }

    pub fn get_chunk(&self, info: ChunkInfo<MAX>) -> &AtomicU64 {
        let ChunkInfo { chunk, .. } = info;
        &self.chunks[*chunk]
    }

    pub fn load_chunk<'chunk>(&'chunk self, info: ChunkInfo<MAX>) -> LoadedChunk<'chunk, MAX> {
        let chunk = self.get_chunk(info);
        let mask = info.mask();
        let val = chunk.load(Acquire);

        LoadedChunk { chunk, mask, val, info }
    }

    fn load_chunk_fn<'chunk>(
        &'chunk self,
    ) -> impl FnMut(ChunkInfo<MAX>) -> LoadedChunk<'chunk, MAX> {
        move |info| self.load_chunk(info)
    }
}

pub struct LoadedChunk<'chunk, const MAX: usize> {
    pub chunk: &'chunk AtomicU64,
    pub mask: u64,
    pub val: u64,
    pub info: ChunkInfo<MAX>,
}

#[derive(Debug, Clone, Copy)]
#[must_use = "Make sure to handle the case of [`Self::AllSlotsDead`]"]
pub enum FreeReturn<const MAX: usize> {
    /// The fast path was successful, so the resources associated with the slot(s) where not freed,
    /// but will be when the oldest slot in this phase was let go.
    Successful,
    /// The resources associated with the slot were successfully freed and [`Pos`] was selected as the next slot
    /// responsible for freeing resources of this phase.
    Selected { slot: Pos<MAX> },
    /// The resources associated with the slot were successfully freed, but no slot in this phase
    /// are active anymore.
    ///
    /// That means all remaining resources of this phase can be freed.
    /// At least from the point of time where the [`Phasesync::free_slots()`] `until` parameter was
    /// loaded.
    ///
    /// That also means the caller of [`Phasesync::free_slots()`] is now responsible to in some way make
    /// sure the next time a slot is created in this phase, it knows, it is responsible for doing
    /// the resource freeing when it is destroyed again.
    AllSlotsDead,
}
