//! Ordered map key for a borrowed NUL-terminated C string.
//!
//! The translated RB trees compared names with `strcmp`; their `BTreeMap`
//! replacements keep that byte-wise ordering by keying on the raw name pointer.

use core::cmp::Ordering;
use core::ffi::c_char;

use crate::platform::libc_bindings::strcmp;

/// Orders and compares by the pointed-to bytes, as `strcmp` does.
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
    fn cmp(&self, other: &Self) -> Ordering {
        // SAFETY: both pointers satisfy the validity contract on `CStrKey`.
        unsafe { strcmp(self.0, other.0) }.cmp(&0)
    }
}

impl PartialOrd for CStrKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
