use core::ffi::c_char;

use crate::platform::libc_bindings::program_invocation_short_name;

/// The program's short name, glibc's `program_invocation_short_name`.
#[inline]
pub(crate) fn getprogname() -> *const c_char {
    // SAFETY: glibc sets this before `main` and Soma never assigns it, so this
    // is a plain read of an initialized pointer.
    unsafe { program_invocation_short_name }
}
