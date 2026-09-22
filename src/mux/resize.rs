pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::config::options::options;
pub use crate::mux::session::session;
use crate::mux::session::{sessions, sessions_RB_MINMAX};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{windows, windows_RB_MINMAX};

use crate::app::server::clients as server_clients;
use crate::control::control_get_window_size;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_target, event_payload_set_uint,
    event_payload_set_window,
};
use crate::events::{events_fire, events_fire_window};
use crate::ui::status::status_line_size;

unsafe extern "C" {
    static mut global_w_options: *mut options;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn tty_update_window_offset(_: *mut window);
    unsafe fn cmd_find_from_window(
        _: *mut cmd_find_state,
        _: *mut window,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn status_update_cache(_: *mut session);
    unsafe fn windows_RB_NEXT(_: *mut window) -> *mut window;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_resize(
        _: *mut window,
        _: u_int,
        _: u_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn window_zoom(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_unzoom(_: *mut window, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn window_zoomed_pane(_: *mut window) -> *mut window_pane;
    unsafe fn layout_resize(_: *mut window, _: u_int, _: u_int);
    unsafe fn sessions_RB_NEXT(_: *mut session) -> *mut session;
    unsafe fn session_has(_: *mut session, _: *mut window) -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::libc_bindings::sscanf;
pub use crate::platform::libc_bindings::{u_int, uint64_t};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_MINIMUM: ::core::ffi::c_int = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_RESIZE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const WINDOW_SIZE_LARGEST: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_SIZE_MANUAL: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const WINDOW_SIZE_LATEST: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_IGNORESIZE: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const CLIENT_SIZECHANGED: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const CLIENT_STATUSOFF: ::core::ffi::c_int = 0x800000 as ::core::ffi::c_int;
pub const CLIENT_WINDOWSIZECHANGED: ::core::ffi::c_ulonglong =
    0x400000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const CLIENT_NOSIZEFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
unsafe extern "C" fn resize_fire_window_resized(
    mut w: *mut window,
    mut old_sx: u_int,
    mut old_sy: u_int,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_window(&raw mut fs, w, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_uint(
        ep,
        b"width\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).sx,
    );
    event_payload_set_uint(
        ep,
        b"height\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).sy,
    );
    event_payload_set_uint(
        ep,
        b"old_width\0".as_ptr() as *const ::core::ffi::c_char,
        old_sx,
    );
    event_payload_set_uint(
        ep,
        b"old_height\0".as_ptr() as *const ::core::ffi::c_char,
        old_sy,
    );
    events_fire(
        b"window-resized\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn resize_window(
    mut w: *mut window,
    mut sx: u_int,
    mut sy: u_int,
    mut xpixel: ::core::ffi::c_int,
    mut ypixel: ::core::ffi::c_int,
) {
    let mut zwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut old_sx: u_int = (*w).sx;
    let mut old_sy: u_int = (*w).sy;
    if sx < WINDOW_MINIMUM as u_int {
        sx = WINDOW_MINIMUM as u_int;
    }
    if sx > WINDOW_MAXIMUM as u_int {
        sx = WINDOW_MAXIMUM as u_int;
    }
    if sy < WINDOW_MINIMUM as u_int {
        sy = WINDOW_MINIMUM as u_int;
    }
    if sy > WINDOW_MAXIMUM as u_int {
        sy = WINDOW_MAXIMUM as u_int;
    }
    zwp = window_zoomed_pane(w);
    if !zwp.is_null() {
        window_unzoom(w, 1 as ::core::ffi::c_int);
    }
    layout_resize(w, sx, sy);
    if sx < (*(*w).layout_root).g.sx {
        sx = (*(*w).layout_root).g.sx;
    }
    if sy < (*(*w).layout_root).g.sy {
        sy = (*(*w).layout_root).g.sy;
    }
    window_resize(w, sx, sy, xpixel, ypixel);
    log_debug(
        b"%s: @%u resized to %ux%u; layout %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"resize_window\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        sx,
        sy,
        (*(*w).layout_root).g.sx,
        (*(*w).layout_root).g.sy,
    );
    if !zwp.is_null() && window_has_pane(w, zwp) != 0 {
        window_zoom(zwp);
    }
    tty_update_window_offset(w);
    server_redraw_window(w);
    events_fire_window(
        b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    resize_fire_window_resized(w, old_sx, old_sy);
    (*w).flags &= !WINDOW_RESIZE;
}
unsafe extern "C" fn ignore_client_size(mut c: *mut client) -> ::core::ffi::c_int {
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    if (*c).session.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_NOSIZEFLAGS as uint64_t != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_IGNORESIZE as uint64_t != 0 {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(*r#loop).session.is_null() {
                if (*r#loop).flags & CLIENT_NOSIZEFLAGS as uint64_t == 0 {
                    if !(*r#loop).flags & CLIENT_IGNORESIZE as uint64_t != 0 {
                        return 1 as ::core::ffi::c_int;
                    }
                }
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
    }
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0
        && !(*c).flags & CLIENT_SIZECHANGED as uint64_t != 0
        && !(*c).flags as ::core::ffi::c_ulonglong & CLIENT_WINDOWSIZECHANGED != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn clients_with_window(mut w: *mut window) -> u_int {
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut n: u_int = 0 as u_int;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if !(ignore_client_size(r#loop) != 0 || session_has((*r#loop).session, w) == 0) {
            n = n.wrapping_add(1);
            if n > 1 as u_int {
                break;
            }
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
    return n;
}
unsafe extern "C" fn clients_calculate_size(
    mut r#type: ::core::ffi::c_int,
    mut current: ::core::ffi::c_int,
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    mut skip_client: Option<
        unsafe extern "C" fn(
            *mut client,
            ::core::ffi::c_int,
            ::core::ffi::c_int,
            *mut session,
            *mut window,
        ) -> ::core::ffi::c_int,
    >,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
    mut xpixel: *mut u_int,
    mut ypixel: *mut u_int,
) -> ::core::ffi::c_int {
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut n: u_int = 0 as u_int;
    if r#type == WINDOW_SIZE_LARGEST {
        *sx = 0 as u_int;
        *sy = 0 as u_int;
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
        *sx = UINT_MAX as u_int;
        *sy = UINT_MAX as u_int;
    }
    *ypixel = 0 as u_int;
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
                && skip_client.expect("non-null function pointer")(r#loop, r#type, current, s, w)
                    != 0
            {
                log_debug(
                    b"%s: skipping %s (1)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                );
            } else if r#type == WINDOW_SIZE_LATEST
                && n > 1 as u_int
                && r#loop != (*w).latest as *mut client
            {
                log_debug(
                    b"%s: %s is not latest\0".as_ptr() as *const ::core::ffi::c_char,
                    b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                    (*r#loop).name,
                );
            } else {
                if w.is_null()
                    || control_get_window_size(r#loop, (*w).id.get(), &raw mut cx, &raw mut cy) == 0
                    || cx == 0 as u_int
                    || cy == 0 as u_int
                {
                    cx = (*r#loop).tty.sx;
                    cy = (*r#loop).tty.sy.wrapping_sub(status_line_size(r#loop));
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
                if (*r#loop).tty.xpixel > *xpixel && (*r#loop).tty.ypixel > *ypixel {
                    *xpixel = (*r#loop).tty.xpixel;
                    *ypixel = (*r#loop).tty.ypixel;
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
            r#loop = (*r#loop).entry.tqe_next;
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
                    && skip_client.expect("non-null function pointer")(
                        r#loop, r#type, current, s, w,
                    ) != 0)
                {
                    if !(*r#loop).flags as ::core::ffi::c_ulonglong & CLIENT_WINDOWSIZECHANGED == 0
                    {
                        if control_get_window_size(r#loop, (*w).id.get(), &raw mut cx, &raw mut cy)
                            != 0
                        {
                            log_debug(
                                b"%s: %s size for @%u is %ux%u\0".as_ptr()
                                    as *const ::core::ffi::c_char,
                                b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
                                (*r#loop).name,
                                (*w).id.get(),
                                cx,
                                cy,
                            );
                            if cx != 0 as u_int && *sx > cx {
                                *sx = cx;
                            }
                            if cy != 0 as u_int && *sy > cy {
                                *sy = cy;
                            }
                        }
                    }
                }
            }
            r#loop = (*r#loop).entry.tqe_next;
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
        return !w.is_null() as ::core::ffi::c_int;
    }
    if r#type == WINDOW_SIZE_LARGEST {
        log_debug(
            b"%s: type is largest\0".as_ptr() as *const ::core::ffi::c_char,
            b"clients_calculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return (*sx != 0 as u_int && *sy != 0 as u_int) as ::core::ffi::c_int;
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
    return (*sx != UINT_MAX && *sy != UINT_MAX) as ::core::ffi::c_int;
}
unsafe extern "C" fn default_window_size_skip_client(
    mut r#loop: *mut client,
    _type: ::core::ffi::c_int,
    _current: ::core::ffi::c_int,
    mut s: *mut session,
    mut w: *mut window,
) -> ::core::ffi::c_int {
    if !w.is_null() && session_has((*r#loop).session, w) == 0 {
        return 1 as ::core::ffi::c_int;
    }
    if w.is_null() && (*r#loop).session != s {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn default_window_size(
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
    mut xpixel: *mut u_int,
    mut ypixel: *mut u_int,
    mut r#type: ::core::ffi::c_int,
) {
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if r#type == -1 as ::core::ffi::c_int {
        r#type = options_get_number(
            global_w_options,
            b"window-size\0".as_ptr() as *const ::core::ffi::c_char,
        ) as ::core::ffi::c_int;
    }
    if r#type == WINDOW_SIZE_LATEST && !c.is_null() && ignore_client_size(c) == 0 {
        *sx = (*c).tty.sx;
        *sy = (*c).tty.sy.wrapping_sub(status_line_size(c));
        *xpixel = (*c).tty.xpixel;
        *ypixel = (*c).tty.ypixel;
        log_debug(
            b"%s: using %ux%u from %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"default_window_size\0".as_ptr() as *const ::core::ffi::c_char,
            *sx,
            *sy,
            (*c).name,
        );
    } else {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            c = ::core::ptr::null_mut::<client>();
        }
        if clients_calculate_size(
            r#type,
            0 as ::core::ffi::c_int,
            c,
            s,
            w,
            Some(
                default_window_size_skip_client
                    as unsafe extern "C" fn(
                        *mut client,
                        ::core::ffi::c_int,
                        ::core::ffi::c_int,
                        *mut session,
                        *mut window,
                    ) -> ::core::ffi::c_int,
            ),
            sx,
            sy,
            xpixel,
            ypixel,
        ) == 0
        {
            value = options_get_string(
                (*s).options,
                b"default-size\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if sscanf(
                value,
                b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                sx,
                sy,
            ) != 2 as ::core::ffi::c_int
            {
                *sx = 80 as u_int;
                *sy = 24 as u_int;
            }
            log_debug(
                b"%s: using %ux%u from default-size\0".as_ptr() as *const ::core::ffi::c_char,
                b"default_window_size\0".as_ptr() as *const ::core::ffi::c_char,
                *sx,
                *sy,
            );
        }
    }
    if *sx < WINDOW_MINIMUM as u_int {
        *sx = WINDOW_MINIMUM as u_int;
    }
    if *sx > WINDOW_MAXIMUM as u_int {
        *sx = WINDOW_MAXIMUM as u_int;
    }
    if *sy < WINDOW_MINIMUM as u_int {
        *sy = WINDOW_MINIMUM as u_int;
    }
    if *sy > WINDOW_MAXIMUM as u_int {
        *sy = WINDOW_MAXIMUM as u_int;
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
    _type: ::core::ffi::c_int,
    mut current: ::core::ffi::c_int,
    _s: *mut session,
    mut w: *mut window,
) -> ::core::ffi::c_int {
    if (*(*r#loop).session).curw.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if current != 0 {
        return ((*(*(*r#loop).session).curw).window != w) as ::core::ffi::c_int;
    }
    return (session_has((*r#loop).session, w) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recalculate_size(mut w: *mut window, mut now: ::core::ffi::c_int) {
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0 as u_int;
    let mut ypixel: u_int = 0 as u_int;
    let mut r#type: ::core::ffi::c_int = 0;
    let mut current: ::core::ffi::c_int = 0;
    let mut changed: ::core::ffi::c_int = 0;
    if (*w).active.is_null() {
        return;
    }
    log_debug(
        b"%s: @%u is %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        (*w).sx,
        (*w).sy,
    );
    r#type = options_get_number(
        (*w).options,
        b"window-size\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    current = options_get_number(
        (*w).options,
        b"aggressive-resize\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    changed = clients_calculate_size(
        r#type,
        current,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        w,
        Some(
            recalculate_size_skip_client
                as unsafe extern "C" fn(
                    *mut client,
                    ::core::ffi::c_int,
                    ::core::ffi::c_int,
                    *mut session,
                    *mut window,
                ) -> ::core::ffi::c_int,
        ),
        &raw mut sx,
        &raw mut sy,
        &raw mut xpixel,
        &raw mut ypixel,
    );
    if (*w).flags & WINDOW_RESIZE != 0 {
        if now == 0 && changed != 0 && (*w).new_sx == sx && (*w).new_sy == sy {
            changed = 0 as ::core::ffi::c_int;
        }
    } else if now == 0 && changed != 0 && (*w).sx == sx && (*w).sy == sy {
        changed = 0 as ::core::ffi::c_int;
    }
    if changed == 0 {
        log_debug(
            b"%s: @%u no size change\0".as_ptr() as *const ::core::ffi::c_char,
            b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
        );
        tty_update_window_offset(w);
        return;
    }
    log_debug(
        b"%s: @%u new size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"recalculate_size\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        sx,
        sy,
    );
    if now != 0 || r#type == WINDOW_SIZE_MANUAL {
        resize_window(
            w,
            sx,
            sy,
            xpixel as ::core::ffi::c_int,
            ypixel as ::core::ffi::c_int,
        );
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
    recalculate_sizes_now(0 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recalculate_sizes_now(mut now: ::core::ffi::c_int) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        (*s).attached = 0 as u_int;
        status_update_cache(s);
        s = sessions_RB_NEXT(s);
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        s = (*c).session;
        if !s.is_null() && (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            (*s).attached = (*s).attached.wrapping_add(1);
        }
        if ignore_client_size(c) == 0 {
            if (*c).tty.sy <= (*s).statuslines || (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                (*c).flags |= CLIENT_STATUSOFF as uint64_t;
            } else {
                (*c).flags &= !CLIENT_STATUSOFF as uint64_t;
            }
        }
        c = (*c).entry.tqe_next;
    }
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        recalculate_size(w, now);
        w = windows_RB_NEXT(w);
    }
}
