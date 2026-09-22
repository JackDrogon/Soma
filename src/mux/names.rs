pub use crate::app::server_client::client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
use crate::format::{
    format_create, format_defaults_pane, format_defaults_window, format_expand, format_free,
};
pub use crate::mux::window::window;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use std::time::Duration;
use tokio::time::Instant;

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn clean_name(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_stringify_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn window_set_name(_: *mut window, _: *const ::core::ffi::c_char, _: ::core::ffi::c_int);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
pub use crate::platform::libc_bindings::NULL;
use crate::platform::libc_bindings::{
    __ctype_b_loc, __xpg_basename, free, gettimeofday, memcpy, strchr, strcmp, strcspn, strlen,
    strncmp,
};
pub use crate::platform::libc_bindings::{__suseconds_t, __time_t, size_t, timeval, u_char};
pub const NAME_INTERVAL: ::core::ffi::c_int = 500000 as ::core::ffi::c_int;
pub const PANE_CHANGED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const FORMAT_WINDOW: ::core::ffi::c_uint = 0x40000000 as ::core::ffi::c_uint;
pub(crate) unsafe fn names_handle_due(w: *mut window, due: DueDeadline) {
    let Some(key) = (*w).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowName {
        return;
    }
    log_debug(
        b"@%u name timer expired\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
    );
}
unsafe extern "C" fn name_time_expired(
    mut w: *mut window,
    mut tv: *mut timeval,
) -> ::core::ffi::c_int {
    let mut offset: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    offset.tv_sec = (*tv).tv_sec - (*w).name_time.tv_sec;
    offset.tv_usec = (*tv).tv_usec - (*w).name_time.tv_usec;
    if offset.tv_usec < 0 as __suseconds_t {
        offset.tv_sec -= 1;
        offset.tv_usec += 1000000 as __suseconds_t;
    }
    if offset.tv_sec != 0 as __time_t || offset.tv_usec > NAME_INTERVAL as __suseconds_t {
        return 0 as ::core::ffi::c_int;
    }
    return (NAME_INTERVAL as __suseconds_t - offset.tv_usec) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check_window_name(mut w: *mut window) {
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut left: ::core::ffi::c_int = 0;
    if (*w).active.is_null() {
        return;
    }
    if options_get_number(
        (*w).options,
        b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
    {
        return;
    }
    if !(*(*w).active).flags & PANE_CHANGED != 0 {
        log_debug(
            b"@%u active pane not changed\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
        );
        return;
    }
    log_debug(
        b"@%u active pane changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
    );
    gettimeofday(&raw mut tv, NULL);
    left = name_time_expired(w, &raw mut tv);
    if left != 0 as ::core::ffi::c_int {
        let model = (*w).model.expect("registered window has no model handle");
        let key = (*w).key.expect("registered window has no model key");
        let owner = DeadlineOwner::Window(key);
        if !model.is_armed(owner, DeadlineKind::WindowName) {
            log_debug(
                b"@%u name timer queued (%d left)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id.get(),
                left,
            );
            let order = (*w)
                .name_deadline_order
                .expect("registered window has no name deadline order");
            model
                .try_arm(
                    owner,
                    DeadlineKind::WindowName,
                    order,
                    Instant::now() + Duration::from_micros(left as u64),
                )
                .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
        } else {
            log_debug(
                b"@%u name timer already queued (%d left)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id.get(),
                left,
            );
        }
        return;
    }
    memcpy(
        &raw mut (*w).name_time as *mut ::core::ffi::c_void,
        &raw mut tv as *const ::core::ffi::c_void,
        ::core::mem::size_of::<timeval>(),
    );
    let model = (*w).model.expect("registered window has no model handle");
    let key = (*w).key.expect("registered window has no model key");
    model.disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
    (*(*w).active).flags &= !PANE_CHANGED;
    name = format_window_name(w);
    if strcmp(name, (*w).name) != 0 as ::core::ffi::c_int {
        log_debug(
            b"@%u new name %s (was %s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            name,
            (*w).name,
        );
        window_set_name(w, name, 1 as ::core::ffi::c_int);
        server_redraw_window_borders(w);
        server_status_window(w);
    } else {
        log_debug(
            b"@%u name not changed (still %s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            (*w).name,
        );
    }
    free(name as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn default_window_name(mut w: *mut window) -> *mut ::core::ffi::c_char {
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*w).active.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    cmd = cmd_stringify_argv((*(*w).active).argc, (*(*w).active).argv);
    if !cmd.is_null() && *cmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        s = parse_window_name(cmd);
    } else {
        s = parse_window_name((*(*w).active).shell);
    }
    free(cmd as *mut ::core::ffi::c_void);
    return s;
}
unsafe extern "C" fn format_window_name(mut w: *mut window) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut fmt: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ft = format_create(
        (*w).model
            .expect("automatic rename window missing model handle"),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_WINDOW | (*w).id.get()) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_defaults_window(ft, w);
    format_defaults_pane(ft, (*w).active);
    fmt = options_get_string(
        (*w).options,
        b"automatic-rename-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    name = format_expand(ft, fmt);
    format_free(ft);
    return name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn parse_window_name(
    mut r#in: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    copy = xstrdup(r#in);
    name = copy;
    if *name as ::core::ffi::c_int == '"' as ::core::ffi::c_int {
        name = name.offset(1);
    }
    *name.offset(strcspn(name, b"\"\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
        '\0' as ::core::ffi::c_char;
    if strncmp(
        name,
        b"exec \0".as_ptr() as *const ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 6]>().wrapping_sub(1 as size_t),
    ) == 0 as ::core::ffi::c_int
    {
        name = name
            .offset(::core::mem::size_of::<[::core::ffi::c_char; 6]>() as isize)
            .offset(-(1 as ::core::ffi::c_int as isize));
    }
    while *name as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
        || *name as ::core::ffi::c_int == '-' as ::core::ffi::c_int
    {
        name = name.offset(1);
    }
    ptr = strchr(name, ' ' as ::core::ffi::c_int);
    if !ptr.is_null() {
        *ptr = '\0' as ::core::ffi::c_char;
    }
    if *name as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        ptr = name
            .offset(strlen(name) as isize)
            .offset(-(1 as ::core::ffi::c_int as isize));
        while ptr > name
            && *(*__ctype_b_loc()).offset(*ptr as u_char as ::core::ffi::c_int as isize)
                as ::core::ffi::c_int
                & C2Rust_Unnamed::_ISalnum.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                    as ::core::ffi::c_int
                == 0
            && *(*__ctype_b_loc()).offset(*ptr as u_char as ::core::ffi::c_int as isize)
                as ::core::ffi::c_int
                & C2Rust_Unnamed::_ISpunct.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                    as ::core::ffi::c_int
                == 0
        {
            let c2rust_fresh0 = ptr;
            ptr = ptr.offset(-1);
            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
        }
    }
    if *name as ::core::ffi::c_int == '/' as ::core::ffi::c_int {
        name = __xpg_basename(name);
    }
    name = clean_name(name, 0 as ::core::ffi::c_int);
    free(copy as *mut ::core::ffi::c_void);
    if name.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return name;
}
