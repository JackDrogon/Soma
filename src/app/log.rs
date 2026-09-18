unsafe extern "C" {
    #[link_name = "soma_event_set_log_callback"]
    unsafe fn event_set_log_callback(cb: event_log_cb);
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
}
use crate::src::platform::libc_bindings::{
    __errno_location, exit, fclose, fflush, fopen, fprintf, free, getpid, gettimeofday,
    setvbuf, snprintf, stravis, strerror, vasprintf,
};
pub use crate::src::platform::libc_bindings::{
    _IO_FILE, _IO_codecvt, _IO_lock_t, _IO_marker, _IO_wide_data, FILE, __builtin_va_list,
    __gnuc_va_list, __off_t, __off64_t, __pid_t, __suseconds_t, __time_t, __uint64_t,
    __va_list_tag, size_t, timeval, va_list,
};
pub type event_log_cb = Option<
    unsafe extern "C" fn(::core::ffi::c_int, *const ::core::ffi::c_char) -> (),
>;
pub use crate::src::platform::libc_bindings::_IOLBF;
pub use crate::src::platform::libc_bindings::NULL;
pub use crate::src::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
static mut log_file: *mut FILE = ::core::ptr::null_mut::<FILE>();
static mut log_level: ::core::ffi::c_int = 0;
unsafe extern "C" fn log_event_cb(
    _severity: ::core::ffi::c_int,
    mut msg: *const ::core::ffi::c_char,
) {
    log_debug(b"%s\0".as_ptr() as *const ::core::ffi::c_char, msg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_add_level() {
    log_level += 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_get_level() -> ::core::ffi::c_int {
    return log_level;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_open(mut name: *const ::core::ffi::c_char) {
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if log_level == 0 as ::core::ffi::c_int {
        return;
    }
    log_close();
    xasprintf(
        &raw mut path,
        b"tmux-%s-%ld.log\0".as_ptr() as *const ::core::ffi::c_char,
        name,
        getpid() as ::core::ffi::c_long,
    );
    log_file = fopen(path, b"a\0".as_ptr() as *const ::core::ffi::c_char);
    free(path as *mut ::core::ffi::c_void);
    if log_file.is_null() {
        return;
    }
    setvbuf(
        log_file,
        ::core::ptr::null_mut::<::core::ffi::c_char>(),
        _IOLBF,
        0 as size_t,
    );
    event_set_log_callback(
        Some(
            log_event_cb
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    *const ::core::ffi::c_char,
                ) -> (),
        ),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_toggle(mut name: *const ::core::ffi::c_char) {
    if log_level == 0 as ::core::ffi::c_int {
        log_level = 1 as ::core::ffi::c_int;
        log_open(name);
        log_debug(b"log opened\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        log_debug(b"log closed\0".as_ptr() as *const ::core::ffi::c_char);
        log_level = 0 as ::core::ffi::c_int;
        log_close();
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_close() {
    if !log_file.is_null() {
        fclose(log_file);
    }
    log_file = ::core::ptr::null_mut::<FILE>();
    event_set_log_callback(None);
}
unsafe extern "C" fn log_vwrite(
    mut msg: *const ::core::ffi::c_char,
    mut ap: ::core::ffi::VaList,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tv: timeval = timeval { tv_sec: 0, tv_usec: 0 };
    if log_file.is_null() {
        return;
    }
    if vasprintf(&raw mut s, msg, ap.clone()) == -1 as ::core::ffi::c_int {
        return;
    }
    if stravis(&raw mut out, s, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL)
        == -1 as ::core::ffi::c_int
    {
        free(s as *mut ::core::ffi::c_void);
        return;
    }
    free(s as *mut ::core::ffi::c_void);
    gettimeofday(&raw mut tv, NULL);
    if fprintf(
        log_file,
        b"%lld.%06d %s%s\n\0".as_ptr() as *const ::core::ffi::c_char,
        tv.tv_sec as ::core::ffi::c_longlong,
        tv.tv_usec as ::core::ffi::c_int,
        prefix,
        out,
    ) != -1 as ::core::ffi::c_int
    {
        fflush(log_file);
    }
    free(out as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_debug(
    mut msg: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut ap: ::core::ffi::VaList;
    if log_file.is_null() {
        return;
    }
    ap = c2rust_args.clone();
    log_vwrite(msg, ap.clone(), b"\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fatal(
    mut msg: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) -> ! {
    let mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    let mut ap: ::core::ffi::VaList;
    if snprintf(
        &raw mut tmp as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        b"fatal: %s: \0".as_ptr() as *const ::core::ffi::c_char,
        strerror(*__errno_location()),
    ) < 0 as ::core::ffi::c_int
    {
        exit(1 as ::core::ffi::c_int);
    }
    ap = c2rust_args.clone();
    log_vwrite(msg, ap.clone(), &raw mut tmp as *mut ::core::ffi::c_char);
    exit(1 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fatalx(
    mut msg: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) -> ! {
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    log_vwrite(msg, ap.clone(), b"fatal: \0".as_ptr() as *const ::core::ffi::c_char);
    exit(1 as ::core::ffi::c_int);
}
