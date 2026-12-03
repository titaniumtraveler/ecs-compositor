use std::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{
        AtomicUsize,
        Ordering::{Acquire, Release},
    },
};

#[derive(Debug)]
pub struct Queue<const LEN: usize, T> {
    head: AtomicUsize,
    tail: AtomicUsize,
    queue: UnsafeCell<[MaybeUninit<T>; LEN]>,
}
impl<const LEN: usize, T> Default for Queue<LEN, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const LEN: usize, T> Queue<LEN, T> {
    pub fn new() -> Self {
        Self {
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            queue: UnsafeCell::new(MaybeUninit::uninit().into()),
        }
    }

    fn wrap_add_1(val: usize) -> usize {
        let mut new_val = val + 1;
        if new_val == LEN {
            new_val = 0;
        }
        new_val
    }

    pub fn push(&self, val: T) -> Result<(), T> {
        unsafe {
            let head = self.head.load(Acquire);
            let tail = self.tail.load(Acquire);

            let new_tail = Self::wrap_add_1(tail);
            if head == new_tail {
                return Err(val);
            }

            self.queue.get().cast::<T>().add(tail).write(val);
            self.tail.store(new_tail, Release);

            Ok(())
        }
    }
    pub fn pop(&self) -> Option<T> {
        unsafe {
            let head = self.head.load(Acquire);
            let tail = self.tail.load(Acquire);
            if head == tail {
                return None;
            }

            let val = self.queue.get().cast::<T>().add(head).read();

            self.head.store(Self::wrap_add_1(head), Release);

            Some(val)
        }
    }
}

impl<const LEN: usize, T> Drop for Queue<LEN, T> {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}
