use std::{
    any::type_name,
    mem::size_of,
    ptr::{NonNull, slice_from_raw_parts, slice_from_raw_parts_mut},
};

pub trait PtrExt: Copy {
    type CastPtr<U>: PtrExt;
    type Slice: RawSliceExt;
    type Inner;
    fn addr(self) -> usize;
    fn cast<U>(self) -> Self::CastPtr<U>;
}

impl<T> PtrExt for *const T {
    type CastPtr<U> = *const U;
    type Inner = T;
    type Slice = *const [T];

    fn addr(self) -> usize {
        self.addr()
    }

    fn cast<U>(self) -> Self::CastPtr<U> {
        self as *mut U
    }
}

impl<T> PtrExt for *mut T {
    type CastPtr<U> = *mut U;
    type Inner = T;
    type Slice = *mut [T];

    fn addr(self) -> usize {
        self.addr()
    }

    fn cast<U>(self) -> Self::CastPtr<U> {
        self as *mut U
    }
}

impl<T> PtrExt for NonNull<T> {
    type CastPtr<U> = NonNull<U>;
    type Slice = NonNull<[T]>;
    type Inner = T;

    fn addr(self) -> usize {
        self.addr().get()
    }

    fn cast<U>(self) -> Self::CastPtr<U> {
        self.cast()
    }
}

pub trait RawSliceExt: Sized + Copy {
    type T;
    type Ptr: PtrExt<Inner = Self::T>;
    type CastSlice<U>: RawSliceExt<Ptr = <Self::Ptr as PtrExt>::CastPtr<U>>;
    type Array<const LEN: usize>;

    fn from_parts(data: Self::Ptr, len: usize) -> Self;

    fn len(&self) -> usize;

    /// # Safety
    ///
    /// Should actually be always safe. Just overrides metadata.
    unsafe fn set_len(&mut self, len: usize);

    /// Remove `count` elements from `&mut self`, move pointer forwards and return slice pointing
    /// to the range of items we just removed.
    ///
    /// If `self.len()` is too short, returns `None` and doesn't change the pointer.
    ///
    /// # Safety
    ///
    /// See the Safety requirements in `Self::add()`.
    ///
    /// Note that because this method operates **exclusively** *inside* the range
    /// pointed to by the slice; When the slice points to a valid allocation, this
    /// method will be **always** safe!
    unsafe fn split_at(&mut self, len: usize) -> Option<Self> {
        if self.len() < len {
            None
        } else {
            unsafe { Some(Self::split_at_unchecked(self, len)) }
        }
    }

    /// # Safety
    ///
    /// Same as [`Self::split_at()`], see its safety requirements, but doesn't bounds check.
    /// So running this with `self.len() < len` is undefined behavior!
    unsafe fn split_at_unchecked(&mut self, len: usize) -> Self;

    fn split_arr<const LEN: usize>(&mut self) -> Option<Self::Array<LEN>>;

    fn ptr(&self) -> Self::Ptr;

    /// # Safety
    ///
    /// See safety guaranties of `ptr::add()`
    unsafe fn end(&self) -> Self::Ptr;

    /// # Safety
    ///
    /// - start <= end
    unsafe fn from_range(start: Self::Ptr, end: Self::Ptr) -> Self;

    fn cast_slice<T>(self) -> Self::CastSlice<T> {
        debug_assert!(self.ptr().addr().is_multiple_of(align_of::<T>()));
        let ptr = self.ptr().cast::<T>();

        debug_assert!(
            (self.len() * size_of::<Self::T>()).is_multiple_of(size_of::<T>()),
            "<{Self}>::cast_slice::<{T}>():\n\
            \tself.len() = {}\n\
            \tsize_of::<Self::T>() = {}\n\
            \tsize_of::<T>() = {}\
        ",
            self.len(),
            size_of::<Self::T>(),
            size_of::<T>(),
            Self = type_name::<Self>(),
            T = type_name::<T>(),
        );
        let len = self.len() * size_of::<Self::T>() / size_of::<T>();

        <Self::CastSlice<T>>::from_parts(ptr, len)
    }
}

impl<T> RawSliceExt for *const [T] {
    type T = T;
    type Ptr = *const T;
    type CastSlice<U> = *const [U];
    type Array<const LEN: usize> = *const [T; LEN];

    fn from_parts(data: Self::Ptr, len: usize) -> Self {
        slice_from_raw_parts(data, len)
    }
    fn len(&self) -> usize {
        <*const [T]>::len(*self)
    }

    unsafe fn set_len(&mut self, len: usize) {
        *self = slice_from_raw_parts(self.ptr(), len);
    }

    unsafe fn split_at_unchecked(&mut self, len: usize) -> Self {
        unsafe {
            let split_off = slice_from_raw_parts(self.cast(), len);
            *self = slice_from_raw_parts(self.cast::<T>().add(len), self.len().unchecked_sub(len));
            split_off
        }
    }

    fn ptr(&self) -> Self::Ptr {
        self.cast()
    }

    unsafe fn end(&self) -> Self::Ptr {
        unsafe { self.cast::<T>().add(self.len()) }
    }

    unsafe fn from_range(start: Self::Ptr, end: Self::Ptr) -> Self {
        unsafe { slice_from_raw_parts(start, end.offset_from_unsigned(start)) }
    }

    fn split_arr<const LEN: usize>(&mut self) -> Option<Self::Array<LEN>> {
        unsafe {
            let slice = self.split_at(LEN)?;
            debug_assert_eq!(slice.len(), LEN);

            Some(self.ptr().cast())
        }
    }
}

impl<T> RawSliceExt for *mut [T] {
    type T = T;
    type Ptr = *mut T;
    type CastSlice<U> = *mut [U];
    type Array<const LEN: usize> = *mut [T; LEN];

    fn from_parts(data: Self::Ptr, len: usize) -> Self {
        slice_from_raw_parts_mut(data, len)
    }

    fn len(&self) -> usize {
        <*mut [T]>::len(*self)
    }

    unsafe fn set_len(&mut self, len: usize) {
        *self = slice_from_raw_parts_mut(self.ptr(), len);
    }

    unsafe fn split_at_unchecked(&mut self, len: usize) -> Self {
        unsafe {
            let split_off = slice_from_raw_parts_mut(self.cast(), len);
            *self = slice_from_raw_parts_mut(self.cast::<T>().add(len), self.len().unchecked_sub(len));
            split_off
        }
    }

    fn ptr(&self) -> Self::Ptr {
        self.cast()
    }

    unsafe fn end(&self) -> Self::Ptr {
        unsafe { self.cast::<T>().add(self.len()) }
    }

    unsafe fn from_range(start: Self::Ptr, end: Self::Ptr) -> Self {
        unsafe { slice_from_raw_parts_mut(start, end.offset_from_unsigned(start)) }
    }

    fn split_arr<const LEN: usize>(&mut self) -> Option<Self::Array<LEN>> {
        unsafe {
            let slice = self.split_at(LEN)?;
            debug_assert_eq!(slice.len(), LEN);

            Some(slice.cast())
        }
    }
}

impl<T> RawSliceExt for NonNull<[T]> {
    type T = T;
    type Ptr = NonNull<T>;
    type CastSlice<U> = NonNull<[U]>;
    type Array<const LEN: usize> = NonNull<[T; LEN]>;

    fn from_parts(data: Self::Ptr, len: usize) -> Self {
        // SAFETY: `self.ptr` is already NonNull, therefore the derived slice is NonNull too!
        unsafe { NonNull::new_unchecked(slice_from_raw_parts_mut(data.as_ptr(), len)) }
    }
    fn len(&self) -> usize {
        <NonNull<[T]>>::len(*self)
    }

    unsafe fn set_len(&mut self, len: usize) {
        unsafe {
            // SAFETY: `self.ptr` is already NonNull, therefore the derived slice is NonNull too!
            *self = NonNull::new_unchecked(slice_from_raw_parts_mut(self.ptr().as_ptr(), len));
        }
    }

    unsafe fn split_at_unchecked(&mut self, count: usize) -> Self {
        // SAFETY:
        // Self::new_unchecked() is safe because it operates on pointers that are already `NonNull`.
        // `ptr.add()` is safe because it stays inside the already existing allocation, which the
        // caller guaranties to be valid.
        unsafe {
            let split_off = Self::new_unchecked(slice_from_raw_parts_mut(self.as_ptr().cast(), count));
            *self = Self::new_unchecked(slice_from_raw_parts_mut(
                self.as_ptr().cast::<T>().add(count),
                self.len().unchecked_sub(count),
            ));
            split_off
        }
    }

    fn ptr(&self) -> Self::Ptr {
        self.cast()
    }

    unsafe fn end(&self) -> Self::Ptr {
        unsafe { self.cast::<T>().add(self.len()) }
    }

    unsafe fn from_range(start: Self::Ptr, end: Self::Ptr) -> Self {
        unsafe {
            // SAFETY: `start` is already guarantied to be `NonNull<T>`
            NonNull::new_unchecked(slice_from_raw_parts_mut(
                start.as_ptr(),
                // SAFETY: caller has to guarantie this
                end.offset_from_unsigned(start),
            ))
        }
    }

    fn split_arr<const LEN: usize>(&mut self) -> Option<Self::Array<LEN>> {
        unsafe {
            let slice = self.split_at(LEN)?;
            debug_assert_eq!(slice.len(), LEN);

            Some(self.ptr().cast())
        }
    }
}

#[test]
fn test_raw_slice_split() {
    unsafe {
        let mut main = slice_from_raw_parts(0x1000 as *const u8, 0x2000);
        let split1 = main.split_at(0x1000).unwrap();
        let split2 = main.split_at(0x1000).unwrap();

        assert_eq!(main, slice_from_raw_parts(0x3000 as *const u8, 0));
        assert_eq!(split1, slice_from_raw_parts(0x1000 as *const u8, 0x1000));
        assert_eq!(split2, slice_from_raw_parts(0x2000 as *const u8, 0x1000));
    }
}
