pub use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_window;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_window};
use crate::config::options::{options_get_number, options_get_string};
use crate::mux::layout::layout_resize;
pub use crate::mux::session::session;
use crate::mux::session::{session_has, sessions_first, sessions_next};
pub use crate::mux::window::{window, window_pane};
use crate::mux::window::{
    window_has_pane, window_resize, window_unzoom, window_zoom, window_zoomed_pane, windows_first, windows_next,
};
use crate::terminal::tty::tty_update_window_offset;
use std::ptr;

use crate::app::server::clients as server_clients;
use crate::control::control_get_window_size;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_target, event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_window};
use crate::ui::status::{status_line_size, status_update_cache};

use crate::app::log::log_debug;
use crate::app::tmux::global_w_options;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::libc_bindings::sscanf;
pub const PANE_MINIMUM: i32 = 1;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000;
pub const WINDOW_RESIZE: i32 = 0x20;
pub const WINDOW_SIZE_LARGEST: i32 = 0;
pub const WINDOW_SIZE_MANUAL: i32 = 2;
pub const WINDOW_SIZE_LATEST: i32 = 3;
pub const CLIENT_EXIT: i32 = 0x4;
pub const CLIENT_SUSPENDED: i32 = 0x40;
pub const CLIENT_DEAD: i32 = 0x200;
pub const CLIENT_CONTROL: i32 = 0x2000;
pub const CLIENT_IGNORESIZE: i32 = 0x20000;
pub const CLIENT_SIZECHANGED: i32 = 0x400000;
pub const CLIENT_STATUSOFF: i32 = 0x800000;
pub const CLIENT_WINDOWSIZECHANGED: u64 = 0x400000000;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const CLIENT_NOSIZEFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
unsafe extern "C" fn resize_fire_window_resized(mut w: *mut window, mut old_sx: u32, mut old_sy: u32) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_window(&mut target, w, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_uint(ep, b"width\0".as_ptr() as *const ::core::ffi::c_char, (*w).sx);
    event_payload_set_uint(ep, b"height\0".as_ptr() as *const ::core::ffi::c_char, (*w).sy);
    event_payload_set_uint(ep, b"old_width\0".as_ptr() as *const ::core::ffi::c_char, old_sx);
    event_payload_set_uint(ep, b"old_height\0".as_ptr() as *const ::core::ffi::c_char, old_sy);
    events_fire(b"window-resized\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn resize_window(
    mut w: *mut window,
    mut sx: u32,
    mut sy: u32,
    mut xpixel: i32,
    mut ypixel: i32,
) {
    let mut zwp: *mut window_pane = ptr::null_mut();
    let mut old_sx: u32 = (*w).sx;
    let mut old_sy: u32 = (*w).sy;
    if sx < WINDOW_MINIMUM as u32 {
        sx = WINDOW_MINIMUM as u32;
    }
    if sx > WINDOW_MAXIMUM as u32 {
        sx = WINDOW_MAXIMUM as u32;
    }
    if sy < WINDOW_MINIMUM as u32 {
        sy = WINDOW_MINIMUM as u32;
    }
    if sy > WINDOW_MAXIMUM as u32 {
        sy = WINDOW_MAXIMUM as u32;
    }
    zwp = window_zoomed_pane(w);
    if !zwp.is_null() {
        window_unzoom(w, 1 as i32);
    }
    layout_resize(&mut *w, sx, sy);
    let window = &*w;
    let root = window
        .layout_root()
        .expect("layout window must have a root");
    let root_geometry = window
        .layout
        .geometry(root);
    if sx < root_geometry.sx {
        sx = root_geometry.sx;
    }
    if sy < root_geometry.sy {
        sy = root_geometry.sy;
    }
    window_resize(w, sx, sy, xpixel, ypixel);
    log_debug(
        b"%s: @%u resized to %ux%u; layout %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"resize_window\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        sx,
        sy,
        root_geometry.sx,
        root_geometry.sy,
    );
    if !zwp.is_null() && window_has_pane(w, zwp) != 0 {
        window_zoom(zwp);
    }
    tty_update_window_offset(w);
    server_redraw_window(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    resize_fire_window_resized(w, old_sx, old_sy);
    (*w).flags &= !WINDOW_RESIZE;
}
unsafe extern "C" fn ignore_client_size(mut c: *mut client) -> i32 {
    let mut r#loop: *mut client = ptr::null_mut();
    if (*c)
        .session
        .is_null()
    {
        return 1 as i32;
    }
    if (*c).flags & CLIENT_NOSIZEFLAGS as u64 != 0 {
        return 1 as i32;
    }
    if (*c).flags & CLIENT_IGNORESIZE as u64 != 0 {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(*r#loop)
                .session
                .is_null()
            {
                if (*r#loop).flags & CLIENT_NOSIZEFLAGS as u64 == 0 {
                    if !(*r#loop).flags & CLIENT_IGNORESIZE as u64 != 0 {
                        return 1 as i32;
                    }
                }
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
        }
    }
    if (*c).flags & CLIENT_CONTROL as u64 != 0
        && !(*c).flags & CLIENT_SIZECHANGED as u64 != 0
        && !(*c).flags as u64 & CLIENT_WINDOWSIZECHANGED != 0
    {
        return 1 as i32;
    }
    return 0 as i32;
}
unsafe extern "C" fn clients_with_window(mut w: *mut window) -> u32 {
    let mut r#loop: *mut client = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if !(ignore_client_size(r#loop) != 0 || session_has((*r#loop).session, w) == 0) {
            n += 1;
            if n > 1 as u32 {
                break;
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return n;
}
unsafe extern "C" fn clients_calculate_size(
    mut r#type: i32,
    mut current: i32,
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    mut skip_client: Option<unsafe extern "C" fn(*mut client, i32, i32, *mut session, *mut window) -> i32>,
    mut sx: *mut u32,
    mut sy: *mut u32,
    mut xpixel: *mut u32,
    mut ypixel: *mut u32,
) -> i32 {
    let mut r#loop: *mut client = ptr::null_mut();
    let mut cx: u32 = 0;
    let mut cy: u32 = 0;
    let mut n: u32 = 0 as u32;
    if r#type == WINDOW_SIZE_LARGEST {
        *sx = 0 as u32;
        *sy = 0 as u32;
    } else if !w.is_null() && r#type == WINDOW_SIZE_MANUAL {
        *sx = (*w).manual_sx;
        *sy = (*w).manual_sy;
        log_debug(
            b"%s: manual size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
            *sx,
            *sy,
        );
    } else {
        *sx = UINT_MAX as u32;
        *sy = UINT_MAX as u32;
    }
    *ypixel = 0 as u32;
    *xpixel = *ypixel;
    if r#type == WINDOW_SIZE_LATEST && !w.is_null() {
        n = clients_with_window(w);
    }
    if r#type != WINDOW_SIZE_MANUAL {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if r#loop != c && ignore_client_size(r#loop) != 0 {
                log_debug(
                    b"%s: ignoring %s (1)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                );
            } else if r#loop != c
                && skip_client.expect("non-null function pointer")(r#loop, r#type, current, s, w) != 0
            {
                log_debug(
                    b"%s: skipping %s (1)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                );
            } else if r#type == WINDOW_SIZE_LATEST && n > 1 as u32 && r#loop != (*w).latest as *mut client {
                log_debug(
                    b"%s: %s is not latest\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                );
            } else {
                if w.is_null()
                    || control_get_window_size(
                        r#loop,
                        (*w).id
                            .get(),
                        &raw mut cx,
                        &raw mut cy,
                    ) == 0
                    || cx == 0 as u32
                    || cy == 0 as u32
                {
                    cx = (*r#loop)
                        .tty
                        .width;
                    let status_lines = status_line_size(r#loop);
                    let tty_height = (*r#loop)
                        .tty
                        .height;
                    // A terminal size reply can be shorter than its status lines.
                    cy = tty_height.wrapping_sub(status_lines);
                }
                if r#type == WINDOW_SIZE_LARGEST {
                    if cx > *sx {
                        *sx = cx;
                    }
                    if cy > *sy {
                        *sy = cy;
                    }
                } else {
                    if cx < *sx {
                        *sx = cx;
                    }
                    if cy < *sy {
                        *sy = cy;
                    }
                }
                if (*r#loop)
                    .tty
                    .xpixel
                    > *xpixel
                    && (*r#loop)
                        .tty
                        .ypixel
                        > *ypixel
                {
                    *xpixel = (*r#loop)
                        .tty
                        .xpixel;
                    *ypixel = (*r#loop)
                        .tty
                        .ypixel;
                }
                log_debug(
                    b"%s: after %s (%ux%u), size is %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                    cx,
                    cy,
                    *sx,
                    *sy,
                );
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
        }
        if *sx != UINT_MAX && *sy != UINT_MAX {
            log_debug(
                b"%s: calculated size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                *sx,
                *sy,
            );
        } else {
            log_debug(
                b"%s: no calculated size\0".as_ptr() as *const ::core::ffi::c_char,
                b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
    }
    if !w.is_null() {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(r#loop != c && ignore_client_size(r#loop) != 0) {
                if !(r#loop != c
                    && skip_client.expect("non-null function pointer")(r#loop, r#type, current, s, w) != 0)
                {
                    if !(*r#loop).flags as u64 & CLIENT_WINDOWSIZECHANGED == 0 {
                        if control_get_window_size(
                            r#loop,
                            (*w).id
                                .get(),
                            &raw mut cx,
                            &raw mut cy,
                        ) != 0
                        {
                            log_debug(
                                b"%s: %s size for @%u is %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                                b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                                (*r#loop).name,
                                (*w).id
                                    .get(),
                                cx,
                                cy,
                            );
                            if cx != 0 as u32 && *sx > cx {
                                *sx = cx;
                            }
                            if cy != 0 as u32 && *sy > cy {
                                *sy = cy;
                            }
                        }
                    }
                }
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
        }
    }
    if *sx != UINT_MAX && *sy != UINT_MAX {
        log_debug(
            b"%s: calculated size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
            *sx,
            *sy,
        );
    } else {
        log_debug(
            b"%s: no calculated size\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if r#type == WINDOW_SIZE_MANUAL {
        log_debug(
            b"%s: type is manual\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return !w.is_null() as i32;
    }
    if r#type == WINDOW_SIZE_LARGEST {
        log_debug(
            b"%s: type is largest\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return (*sx != 0 as u32 && *sy != 0 as u32) as i32;
    }
    if r#type == WINDOW_SIZE_LATEST {
        log_debug(
            b"%s: type is latest\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        log_debug(
            b"%s: type is smallest\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    return (*sx != UINT_MAX && *sy != UINT_MAX) as i32;
}
unsafe extern "C" fn default_window_size_skip_client(
    mut r#loop: *mut client,
    _type: i32,
    _current: i32,
    mut s: *mut session,
    mut w: *mut window,
) -> i32 {
    if !w.is_null() && session_has((*r#loop).session, w) == 0 {
        return 1 as i32;
    }
    if w.is_null() && (*r#loop).session != s {
        return 1 as i32;
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn default_window_size(
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    mut sx: *mut u32,
    mut sy: *mut u32,
    mut xpixel: *mut u32,
    mut ypixel: *mut u32,
    mut r#type: i32,
) {
    let mut value: *const ::core::ffi::c_char = ptr::null();
    if r#type == -1 as i32 {
        r#type =
            options_get_number(global_w_options, b"window-size\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    }
    if r#type == WINDOW_SIZE_LATEST && !c.is_null() && ignore_client_size(c) == 0 {
        *sx = (*c)
            .tty
            .width;
        let status_lines = status_line_size(c);
        let tty_height = (*c)
            .tty
            .height;
        // A terminal size reply can be shorter than its status lines.
        *sy = tty_height.wrapping_sub(status_lines);
        *xpixel = (*c)
            .tty
            .xpixel;
        *ypixel = (*c)
            .tty
            .ypixel;
        log_debug(
            b"%s: using %ux%u from %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"default_window_size\0".as_ptr() as *const ::core::ffi::c_char,
            *sx,
            *sy,
            (*c).name,
        );
    } else {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as u64 != 0 {
            c = ptr::null_mut();
        }
        if clients_calculate_size(
            r#type,
            0 as i32,
            c,
            s,
            w,
            Some(
                default_window_size_skip_client
                    as unsafe extern "C" fn(*mut client, i32, i32, *mut session, *mut window) -> i32,
            ),
            sx,
            sy,
            xpixel,
            ypixel,
        ) == 0
        {
            value = options_get_string((*s).options, b"default-size\0".as_ptr() as *const ::core::ffi::c_char);
            if sscanf(value, b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char, sx, sy) != 2 as i32 {
                *sx = 80 as u32;
                *sy = 24 as u32;
            }
            log_debug(
                b"%s: using %ux%u from default-size\0".as_ptr() as *const ::core::ffi::c_char,
                b"default_window_size\0".as_ptr() as *const ::core::ffi::c_char,
                *sx,
                *sy,
            );
        }
    }
    if *sx < WINDOW_MINIMUM as u32 {
        *sx = WINDOW_MINIMUM as u32;
    }
    if *sx > WINDOW_MAXIMUM as u32 {
        *sx = WINDOW_MAXIMUM as u32;
    }
    if *sy < WINDOW_MINIMUM as u32 {
        *sy = WINDOW_MINIMUM as u32;
    }
    if *sy > WINDOW_MAXIMUM as u32 {
        *sy = WINDOW_MAXIMUM as u32;
    }
    log_debug(
        b"%s: resulting size is %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"default_window_size\0".as_ptr() as *const ::core::ffi::c_char,
        *sx,
        *sy,
    );
}
unsafe extern "C" fn recalculate_size_skip_client(
    mut r#loop: *mut client,
    _type: i32,
    mut current: i32,
    _s: *mut session,
    mut w: *mut window,
) -> i32 {
    let client = &*r#loop;
    let session = &*client.session;
    let Some(current_winlink) = session
        .current()
        .as_ref()
    else {
        return 1 as i32;
    };
    if current != 0 {
        return (current_winlink.window() != w) as i32;
    }
    return (session_has(client.session, w) == 0 as i32) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recalculate_size(mut w: *mut window, mut now: i32) {
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xpixel: u32 = 0 as u32;
    let mut ypixel: u32 = 0 as u32;
    let mut r#type: i32 = 0;
    let mut current: i32 = 0;
    let mut changed: i32 = 0;
    let window = &*w;
    if window
        .active()
        .is_null()
    {
        return;
    }
    log_debug(
        b"%s: @%u is %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        window
            .id
            .get(),
        window.sx,
        window.sy,
    );
    r#type = options_get_number((*w).options, b"window-size\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    current =
        options_get_number((*w).options, b"aggressive-resize\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    changed = clients_calculate_size(
        r#type,
        current,
        ptr::null_mut(),
        ptr::null_mut(),
        w,
        Some(
            recalculate_size_skip_client
                as unsafe extern "C" fn(*mut client, i32, i32, *mut session, *mut window) -> i32,
        ),
        &raw mut sx,
        &raw mut sy,
        &raw mut xpixel,
        &raw mut ypixel,
    );
    if (*w).flags & WINDOW_RESIZE != 0 {
        if now == 0 && changed != 0 && (*w).new_sx == sx && (*w).new_sy == sy {
            changed = 0 as i32;
        }
    } else if now == 0 && changed != 0 && (*w).sx == sx && (*w).sy == sy {
        changed = 0 as i32;
    }
    if changed == 0 {
        log_debug(
            b"%s: @%u no size change\0".as_ptr() as *const ::core::ffi::c_char,
            b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
        );
        tty_update_window_offset(w);
        return;
    }
    log_debug(
        b"%s: @%u new size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        sx,
        sy,
    );
    if now != 0 || r#type == WINDOW_SIZE_MANUAL {
        resize_window(w, sx, sy, xpixel as i32, ypixel as i32);
    } else {
        (*w).new_sx = sx;
        (*w).new_sy = sy;
        (*w).new_xpixel = xpixel;
        (*w).new_ypixel = ypixel;
        (*w).flags |= WINDOW_RESIZE;
        tty_update_window_offset(w);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recalculate_sizes() {
    recalculate_sizes_now(0 as i32);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recalculate_sizes_now(mut now: i32) {
    let mut s: *mut session = ptr::null_mut();
    let mut c: *mut client = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        (*s).attached = 0 as u32;
        status_update_cache(s);
        s = sessions_next(s);
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        s = (*c).session;
        if !s.is_null() && (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            (*s).attached += 1;
        }
        if ignore_client_size(c) == 0 {
            if (*c)
                .tty
                .height
                <= (*s).statuslines
                || (*c).flags & CLIENT_CONTROL as u64 != 0
            {
                (*c).flags |= CLIENT_STATUSOFF as u64;
            } else {
                (*c).flags &= !CLIENT_STATUSOFF as u64;
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    w = windows_first();
    while !w.is_null() {
        recalculate_size(w, now);
        w = windows_next(w);
    }
}
