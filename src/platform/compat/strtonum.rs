use crate::src::platform::libc_bindings::{__errno_location, strtoll};
pub use crate::src::platform::libc_bindings::{
    EINVAL, ERANGE, LLONG_MAX, LLONG_MIN, NULL, __LONG_LONG_MAX__,
};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct errval {
    pub errstr: *const ::core::ffi::c_char,
    pub err: ::core::ffi::c_int,
}
pub const INVALID: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const TOOSMALL: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const TOOLARGE: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtonum(
    mut numstr: *const ::core::ffi::c_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut errstrp: *mut *const ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut ll: ::core::ffi::c_longlong = 0 as ::core::ffi::c_longlong;
    let mut ep: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut error: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut ev: [errval; 4] = [
        errval {
            errstr: ::core::ptr::null::<::core::ffi::c_char>(),
            err: 0 as ::core::ffi::c_int,
        },
        errval {
            errstr: b"invalid\0".as_ptr() as *const ::core::ffi::c_char,
            err: EINVAL,
        },
        errval {
            errstr: b"too small\0".as_ptr() as *const ::core::ffi::c_char,
            err: ERANGE,
        },
        errval {
            errstr: b"too large\0".as_ptr() as *const ::core::ffi::c_char,
            err: ERANGE,
        },
    ];
    ev[0usize].err = *__errno_location();
    *__errno_location() = 0 as ::core::ffi::c_int;
    if minval > maxval {
        error = INVALID;
    } else {
        ll = strtoll(numstr, &raw mut ep, 10 as ::core::ffi::c_int);
        if numstr == ep as *const ::core::ffi::c_char
            || *ep as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        {
            error = INVALID;
        } else if ll == LLONG_MIN && *__errno_location() == ERANGE || ll < minval {
            error = TOOSMALL;
        } else if ll == LLONG_MAX && *__errno_location() == ERANGE || ll > maxval {
            error = TOOLARGE;
        }
    }
    if !errstrp.is_null() {
        *errstrp = ev[error as usize].errstr;
    }
    *__errno_location() = ev[error as usize].err;
    if error != 0 {
        ll = 0 as ::core::ffi::c_longlong;
    }
    return ll;
}
