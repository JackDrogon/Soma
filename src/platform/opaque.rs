#![allow(unsafe_code)]

use core::ffi::c_char;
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

    fn from_owner(owner: Box<T>) -> Self {
        Self {
            // Drop reclaims this allocation; the leaked borrow only establishes its non-null handle.
            ptr: NonNull::from(Box::leak(owner)).cast(),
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

#[cfg(test)]
mod tests {
    use super::*;

    mod ownership {
        use super::*;
        use std::cell::Cell;
        use std::rc::Rc;

        /// Tracks the single native owner through extraction and wrapper destruction.
        struct DropCount(Rc<Cell<usize>>);

        impl Drop for DropCount {
            fn drop(&mut self) {
                self.0
                    .set(
                        self.0
                            .get()
                            + 1,
                    );
            }
        }

        /// Given an opaque owner, when its value is extracted, then the value is dropped only by its new owner.
        #[test]
        fn extraction_transfers_the_only_drop() {
            // Given
            let drops = Rc::new(Cell::new(0));
            let owner = OpaqueBox::new(DropCount(Rc::clone(&drops)));

            // When
            let value = owner.into_inner();

            // Then
            assert_eq!(drops.get(), 0);
            drop(value);
            assert_eq!(drops.get(), 1);
        }

        /// Given an opaque owner, when mutated through its borrow, then it owns the updated value.
        #[test]
        fn owner_supports_native_mutation() {
            // Given
            let mut owner = OpaqueBox::new(vec![0xff]);

            // When
            owner.push(0);
            owner.push(b'x');

            // Then
            assert_eq!(owner.into_inner(), [0xff, 0, b'x']);
        }

        /// Given an opaque owner, when the wrapper is dropped, then its native value is dropped exactly once.
        #[test]
        fn wrapper_drops_the_native_value_once() {
            // Given
            let drops = Rc::new(Cell::new(0));
            let owner = OpaqueBox::new(DropCount(Rc::clone(&drops)));

            // When
            drop(owner);

            // Then
            assert_eq!(drops.get(), 1);
        }
    }
}
