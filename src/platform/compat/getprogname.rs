use crate::src::platform::libc_bindings::program_invocation_short_name;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getprogname() -> *const ::core::ffi::c_char {
    return program_invocation_short_name;
}
