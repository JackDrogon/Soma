use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::config::options::{options_get_number, options_get_string};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults_pane, format_defaults_window, format_expand, format_free};
pub use crate::mux::window::window;
use crate::mux::window::window_set_name;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

use crate::app::log::{fatalx, log_debug};
use crate::app::tmux::clean_name;
use crate::command::cmd::cmd_stringify_argv;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
pub use crate::platform::libc_bindings::NULL;
use crate::platform::libc_bindings::{
    __ctype_b_loc, __xpg_basename, free, gettimeofday, memcpy, strchr, strcmp, strcspn, strlen, strncmp,
};
pub use crate::platform::libc_bindings::{__suseconds_t, __time_t, timeval};
use crate::platform::xmalloc::xstrdup;
pub const NAME_INTERVAL: i32 = 500000;
pub const FORMAT_WINDOW: u32 = 0x40000000;
pub(crate) unsafe fn names_handle_due(w: *mut window, due: DueDeadline) {
    let Some(key) = (*w).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowName {
        return;
    }
    log_debug(
        b"@%u name timer expired\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
    );
}
unsafe extern "C" fn name_time_expired(mut w: *mut window, mut tv: *mut timeval) -> i32 {
    let mut offset: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    offset.tv_sec = (*tv).tv_sec
        - (*w)
            .name_time
            .tv_sec;
    offset.tv_usec = (*tv).tv_usec
        - (*w)
            .name_time
            .tv_usec;
    if offset.tv_usec < 0 as __suseconds_t {
        offset.tv_sec -= 1;
        offset.tv_usec += 1000000 as __suseconds_t;
    }
    if offset.tv_sec != 0 as __time_t || offset.tv_usec > NAME_INTERVAL as __suseconds_t {
        return 0 as i32;
    }
    return (NAME_INTERVAL as __suseconds_t - offset.tv_usec) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check_window_name(mut w: *mut window) {
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut left: i32 = 0;
    let window = &*w;
    let Some(active_pane) = window
        .active()
        .as_ref()
    else {
        return;
    };
    if options_get_number(window.options, b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char) == 0 {
        return;
    }
    if !active_pane
        .flags
        .contains(crate::mux::window::PaneFlags::CHANGED)
    {
        log_debug(
            b"@%u active pane not changed\0".as_ptr() as *const ::core::ffi::c_char,
            window
                .id
                .get(),
        );
        return;
    }
    log_debug(
        b"@%u active pane changed\0".as_ptr() as *const ::core::ffi::c_char,
        window
            .id
            .get(),
    );
    gettimeofday(&raw mut tv, NULL);
    left = name_time_expired(w, &raw mut tv);
    if left != 0 as i32 {
        let model = (*w)
            .model
            .expect("registered window has no model handle");
        let key = (*w)
            .key
            .expect("registered window has no model key");
        let owner = DeadlineOwner::Window(key);
        if !model.is_armed(owner, DeadlineKind::WindowName) {
            log_debug(
                b"@%u name timer queued (%d left)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id
                    .get(),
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
                .unwrap_or_else(|_| {
                    fatalx(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    )
                });
        } else {
            log_debug(
                b"@%u name timer already queued (%d left)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id
                    .get(),
                left,
            );
        }
        return;
    }
    memcpy(
        &raw mut (*w).name_time as *mut ::core::ffi::c_void,
        &raw mut tv as *const ::core::ffi::c_void,
        size_of::<timeval>(),
    );
    let model = (*w)
        .model
        .expect("registered window has no model handle");
    let key = (*w)
        .key
        .expect("registered window has no model key");
    model.disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
    let window = &*w;
    let active_pane = &mut *window.active();
    active_pane
        .flags
        .remove(crate::mux::window::PaneFlags::CHANGED);
    name = format_window_name(w);
    if strcmp(name, (*w).name) != 0 as i32 {
        log_debug(
            b"@%u new name %s (was %s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            name,
            (*w).name,
        );
        window_set_name(w, name, 1 as i32);
        server_redraw_window_borders(w);
        server_status_window(w);
    } else {
        log_debug(
            b"@%u name not changed (still %s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            (*w).name,
        );
    }
    free(name as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn default_window_name(mut w: *mut window) -> *mut ::core::ffi::c_char {
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
    let window = &*w;
    let Some(pane) = window
        .active()
        .as_ref()
    else {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    };
    let mut arguments = pane.argv_pointers();
    cmd = cmd_stringify_argv(arguments.len() as i32, arguments.as_mut_ptr());
    if !cmd.is_null() && *cmd as i32 != '\0' as i32 {
        s = parse_window_name(cmd);
    } else {
        s = parse_window_name(
            pane.shell
                .as_ref()
                .expect("active pane has a shell")
                .as_ptr(),
        );
    }
    free(cmd as *mut ::core::ffi::c_void);
    return s;
}
unsafe extern "C" fn format_window_name(mut w: *mut window) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut fmt: *const ::core::ffi::c_char = ptr::null();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let window = &*w;
    ft = format_create(
        window
            .model
            .expect("automatic rename window missing model handle"),
        ptr::null_mut(),
        ptr::null_mut(),
        (FORMAT_WINDOW
            | window
                .id
                .get()) as i32,
        0 as i32,
    );
    format_defaults_window(ft, w);
    format_defaults_pane(ft, window.active());
    fmt =
        options_get_string(window.options, b"automatic-rename-format\0".as_ptr() as *const ::core::ffi::c_char);
    name = format_expand(ft, fmt);
    format_free(ft);
    return name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn parse_window_name(mut r#in: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ptr: *mut ::core::ffi::c_char = ptr::null_mut();
    copy = xstrdup(r#in);
    name = copy;
    if *name as i32 == '"' as i32 {
        name = name.offset(1);
    }
    *name.offset(strcspn(name, b"\"\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
        '\0' as ::core::ffi::c_char;
    if strncmp(
        name,
        b"exec \0".as_ptr() as *const ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 6]>() - 1,
    ) == 0 as i32
    {
        name = name
            .offset(size_of::<[::core::ffi::c_char; 6]>() as isize)
            .offset(-(1 as i32 as isize));
    }
    while *name as i32 == ' ' as i32 || *name as i32 == '-' as i32 {
        name = name.offset(1);
    }
    ptr = strchr(name, ' ' as i32);
    if !ptr.is_null() {
        *ptr = '\0' as ::core::ffi::c_char;
    }
    if *name as i32 != '\0' as i32 {
        ptr = name
            .offset(strlen(name) as isize)
            .offset(-(1 as i32 as isize));
        while ptr > name
            && *(*__ctype_b_loc()).offset(*ptr as u8 as i32 as isize) as i32
                & C2Rust_Unnamed::_ISalnum.0 as i32 as u16 as i32
                == 0
            && *(*__ctype_b_loc()).offset(*ptr as u8 as i32 as isize) as i32
                & C2Rust_Unnamed::_ISpunct.0 as i32 as u16 as i32
                == 0
        {
            let c2rust_fresh0 = ptr;
            ptr = ptr.offset(-1);
            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
        }
    }
    if *name as i32 == '/' as i32 {
        name = __xpg_basename(name);
    }
    name = clean_name(name, 0 as i32);
    free(copy as *mut ::core::ffi::c_void);
    if name.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return name;
}
