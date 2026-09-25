//! Ordered map key for a borrowed NUL-terminated C string.
//!
//! Name-keyed btrees compare names with `strcmp`; keying the `BTreeMap` on the
//! raw name pointer keeps that byte-wise ordering.

use core::cmp::Ordering;
use core::ffi::{CStr, c_char};

/// Orders and compares by the pointed-to bytes, as `strcmp` does (`CStr`
/// orders by unsigned bytes, the same as glibc `strcmp`).
///
/// The key does not own the string: callers must keep the pointer valid and
/// NUL-terminated, with unchanged contents, for as long as the key is stored in
/// or compared against a map.
#[derive(Clone, Copy)]
pub(crate) struct CStrKey(pub(crate) *const c_char);

impl PartialEq for CStrKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for CStrKey {}

impl Ord for CStrKey {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        // SAFETY: both pointers satisfy the validity contract on `CStrKey`.
        unsafe { CStr::from_ptr(self.0).cmp(CStr::from_ptr(other.0)) }
    }
}

impl PartialOrd for CStrKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
