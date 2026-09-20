use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

/// Heap-owned native value embedded in a transitional `#[repr(C)]` struct.
///
/// Generated modules still forward-declare functions over pointers to those
/// structs, and `improper_ctypes` inspects every field reachable from such a
/// pointer. A native field (`Vec`, `Option<Termios>`, driver state) has no C
/// layout, so it is kept behind one pointer-sized handle instead. Ownership is
/// the same as `Box<T>`; the wrapper only changes the declared layout.
#[repr(transparent)]
pub struct OpaqueBox<T> {
    ptr: NonNull<core::ffi::c_void>,
    _owner: PhantomData<Box<T>>,
}

impl<T> OpaqueBox<T> {
    pub fn into_inner(self) -> T {
        let owner = std::mem::ManuallyDrop::new(self);
        // SAFETY: consume the unique allocation without running this wrapper's Drop.
        unsafe { *Box::from_raw(owner.ptr.as_ptr().cast::<T>()) }
    }

    pub fn new(value: T) -> Self {
        let raw = Box::into_raw(Box::new(value));
        Self {
            // SAFETY: Box::into_raw never returns null.
            ptr: unsafe { NonNull::new_unchecked(raw.cast()) },
            _owner: PhantomData,
        }
    }
}

impl<T> Deref for OpaqueBox<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: ptr came from Box::into_raw::<T> and is owned until Drop.
        unsafe { &*self.ptr.as_ptr().cast::<T>() }
    }
}

impl<T> DerefMut for OpaqueBox<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as in Deref; &mut self guarantees exclusive access.
        unsafe { &mut *self.ptr.as_ptr().cast::<T>() }
    }
}

impl<T> Drop for OpaqueBox<T> {
    fn drop(&mut self) {
        // SAFETY: ptr came from Box::into_raw::<T> and is dropped exactly once.
        unsafe { drop(Box::from_raw(self.ptr.as_ptr().cast::<T>())) }
    }
}
