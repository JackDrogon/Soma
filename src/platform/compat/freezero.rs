pub use crate::platform::libc_bindings::size_t;
use crate::platform::libc_bindings::{free, memset};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freezero(mut ptr: *mut ::core::ffi::c_void, mut size: size_t) {
    if !ptr.is_null() {
        memset(ptr, 0 as ::core::ffi::c_int, size);
        free(ptr);
    }
}
