use core::ffi::c_char;
use std::alloc::AllocError;
use std::ffi::{CStr, CString};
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
        unsafe {
            *Box::from_raw(
                owner
                    .ptr
                    .as_ptr()
                    .cast::<T>(),
            )
        }
    }

    #[must_use]
    pub fn new(value: T) -> Self {
        Self::from_owner(Box::new(value))
    }

    /// The same handle for owners that must report a refused allocation rather
    /// than abort, which is what the C originals did through `xcalloc`.
    pub fn try_new(value: T) -> Result<Self, AllocError> {
        Box::try_new(value).map(Self::from_owner)
    }

    fn from_owner(owner: Box<T>) -> Self {
        let raw = Box::into_raw(owner);
        Self {
            // SAFETY: Box::into_raw never returns null.
            ptr: unsafe { NonNull::new_unchecked(raw.cast()) },
            _owner: PhantomData,
        }
    }
}

impl<T> Deref for OpaqueBox<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: ptr came from Box::into_raw::<T> and is owned until Drop.
        unsafe {
            &*self
                .ptr
                .as_ptr()
                .cast::<T>()
        }
    }
}

impl<T> DerefMut for OpaqueBox<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as in Deref; &mut self guarantees exclusive access.
        unsafe {
            &mut *self
                .ptr
                .as_ptr()
                .cast::<T>()
        }
    }
}

impl<T> Drop for OpaqueBox<T> {
    fn drop(&mut self) {
        // SAFETY: ptr came from Box::into_raw::<T> and is dropped exactly once.
        unsafe {
            drop(Box::from_raw(
                self.ptr
                    .as_ptr()
                    .cast::<T>(),
            ))
        }
    }
}

/// Heap-owned C string embedded in a transitional `#[repr(C)]` struct.
///
/// A `CString` already owns one allocation, but it is two words wide, so it
/// cannot stand where C declared a single `char *`. This narrows it back to that
/// one pointer rather than boxing it, which would add an allocation -- and a
/// failure mode -- that the C original never had. Ownership is `CString`'s.
#[repr(transparent)]
pub struct OpaqueCString(NonNull<c_char>);

impl OpaqueCString {
    #[inline]
    #[must_use]
    pub fn new(value: CString) -> Self {
        // SAFETY: CString::into_raw never returns null.
        Self(unsafe { NonNull::new_unchecked(value.into_raw()) })
    }

    /// The bytes before the terminator: exactly what a `%s` reader saw.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: ptr came from CString::into_raw and is owned until Drop.
        unsafe {
            CStr::from_ptr(
                self.0
                    .as_ptr(),
            )
        }
        .to_bytes()
    }

    /// A borrow for the sinks that still take a `const char *`. It is valid
    /// only while this owner is.
    #[inline]
    pub fn as_ptr(&self) -> *const c_char {
        self.0
            .as_ptr()
    }
}

impl Drop for OpaqueCString {
    fn drop(&mut self) {
        // SAFETY: ptr came from CString::into_raw and is reclaimed exactly once.
        unsafe {
            drop(CString::from_raw(
                self.0
                    .as_ptr(),
            ))
        }
    }
}
