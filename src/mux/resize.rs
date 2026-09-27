use crate::app::log::LogBytes;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_window;
use crate::app::tmux::global_w_options;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_window};
use crate::control::control_get_window_size;
use crate::events::payload::{event_payload_create, event_payload_set_target};
use crate::events::{events_fire, events_fire_window};
use crate::mux::layout::layout_resize;
pub use crate::mux::session::session;
use crate::mux::session::{session_has, sessions_first, sessions_next};
pub use crate::mux::window::window;
use crate::mux::window::{
    window_has_pane, window_resize, window_unzoom, window_zoom, window_zoomed_pane, windows_first, windows_next,
};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::libc_bindings::sscanf;
use crate::terminal::tty::tty_update_window_offset;
use crate::ui::status::{status_line_size, status_update_cache};
use std::ptr;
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
unsafe fn resize_fire_window_resized(window_pointer: *mut window, old_width: u32, old_height: u32) {
    let mut target = cmd_find_state::default();
    let payload = event_payload_create();
    cmd_find_from_window(&mut target, window_pointer, FindFlags::empty());
    event_payload_set_target(payload, &target);
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload_data = &mut *payload;
    let window = &*window_pointer;
    payload_data.set_window(b"window", window);
    payload_data.set_uint(b"width", window.sx);
    payload_data.set_uint(b"height", window.sy);
    payload_data.set_uint(b"old_width", old_width);
    payload_data.set_uint(b"old_height", old_height);
    events_fire(c"window-resized".as_ptr(), payload);
}
pub unsafe fn resize_window(
    window_pointer: *mut window,
    mut width: u32,
    mut height: u32,
    xpixel: i32,
    ypixel: i32,
) {
    let old_width = (*window_pointer).sx;
    let old_height = (*window_pointer).sy;
    if width < WINDOW_MINIMUM as u32 {
        width = WINDOW_MINIMUM as u32;
    }
    if width > WINDOW_MAXIMUM as u32 {
        width = WINDOW_MAXIMUM as u32;
    }
    if height < WINDOW_MINIMUM as u32 {
        height = WINDOW_MINIMUM as u32;
    }
    if height > WINDOW_MAXIMUM as u32 {
        height = WINDOW_MAXIMUM as u32;
    }
    let zoomed_pane = window_zoomed_pane(window_pointer);
    if !zoomed_pane.is_null() {
        window_unzoom(window_pointer, 1);
    }
    layout_resize(&mut *window_pointer, width, height);
    let window = &*window_pointer;
    let root = window
        .layout_root()
        .expect("layout window must have a root");
    let root_geometry = window
        .layout
        .geometry(root);
    if width < root_geometry.sx {
        width = root_geometry.sx;
    }
    if height < root_geometry.sy {
        height = root_geometry.sy;
    }
    window_resize(window_pointer, width, height, xpixel, ypixel);
    crate::log_debug!(
        "resize_window: @{} resized to {}x{}; layout {}x{}",
        (*window_pointer)
            .id
            .get(),
        width,
        height,
        root_geometry.sx,
        root_geometry.sy,
    );
    if !zoomed_pane.is_null() && window_has_pane(window_pointer, zoomed_pane) != 0 {
        window_zoom(zoomed_pane);
    }
    tty_update_window_offset(window_pointer);
    server_redraw_window(window_pointer);
    events_fire_window(c"window-layout-changed".as_ptr(), window_pointer);
    resize_fire_window_resized(window_pointer, old_width, old_height);
    (*window_pointer).flags &= !WINDOW_RESIZE;
}
unsafe fn ignore_client_size(client_pointer: *mut client) -> bool {
    if (*client_pointer)
        .session
        .is_null()
    {
        return true;
    }
    if (*client_pointer).flags & CLIENT_NOSIZEFLAGS as u64 != 0 {
        return true;
    }
    if (*client_pointer).flags & CLIENT_IGNORESIZE as u64 != 0 {
        let mut other_client = server_clients.tqh_first;
        while !other_client.is_null() {
            if !(*other_client)
                .session
                .is_null()
            {
                if (*other_client).flags & CLIENT_NOSIZEFLAGS as u64 == 0 {
                    if !(*other_client).flags & CLIENT_IGNORESIZE as u64 != 0 {
                        return true;
                    }
                }
            }
            other_client = (*other_client)
                .entry
                .tqe_next;
        }
    }
    if (*client_pointer).flags & CLIENT_CONTROL as u64 != 0
        && !(*client_pointer).flags & CLIENT_SIZECHANGED as u64 != 0
        && !(*client_pointer).flags as u64 & CLIENT_WINDOWSIZECHANGED != 0
    {
        return true;
    }
    false
}
unsafe fn clients_with_window(window_pointer: *mut window) -> u32 {
    let mut count = 0;
    let mut client_pointer = server_clients.tqh_first;
    while !client_pointer.is_null() {
        if !(ignore_client_size(client_pointer) || session_has((*client_pointer).session, window_pointer) == 0) {
            count += 1;
            if count > 1 {
                break;
            }
        }
        client_pointer = (*client_pointer)
            .entry
            .tqe_next;
    }
    count
}
unsafe fn clients_calculate_size(
    mut r#type: i32,
    mut current: i32,
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    skip_client: unsafe fn(*mut client, i32, i32, *mut session, *mut window) -> bool,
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
        crate::log_debug!("clients_calculate_size: manual size {}x{}", *sx, *sy);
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
            if r#loop != c && ignore_client_size(r#loop) {
                crate::log_debug!("clients_calculate_size: ignoring {} (1)", LogBytes::c_str((*r#loop).name));
            } else if r#loop != c && skip_client(r#loop, r#type, current, s, w) {
                crate::log_debug!("clients_calculate_size: skipping {} (1)", LogBytes::c_str((*r#loop).name));
            } else if r#type == WINDOW_SIZE_LATEST && n > 1 as u32 && r#loop != (*w).latest as *mut client {
                crate::log_debug!("clients_calculate_size: {} is not latest", LogBytes::c_str((*r#loop).name));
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
                crate::log_debug!(
                    "clients_calculate_size: after {} ({}x{}), size is {}x{}",
                    LogBytes::c_str((*r#loop).name),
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
            crate::log_debug!("clients_calculate_size: calculated size {}x{}", *sx, *sy);
        } else {
            crate::log_debug!("clients_calculate_size: no calculated size");
        }
    }
    if !w.is_null() {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(r#loop != c && ignore_client_size(r#loop)) {
                if !(r#loop != c && skip_client(r#loop, r#type, current, s, w)) {
                    if !(*r#loop).flags as u64 & CLIENT_WINDOWSIZECHANGED == 0 {
                        if control_get_window_size(
                            r#loop,
                            (*w).id
                                .get(),
                            &raw mut cx,
                            &raw mut cy,
                        ) != 0
                        {
                            crate::log_debug!(
                                "clients_calculate_size: {} size for @{} is {}x{}",
                                LogBytes::c_str((*r#loop).name),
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
        crate::log_debug!("clients_calculate_size: calculated size {}x{}", *sx, *sy);
    } else {
        crate::log_debug!("clients_calculate_size: no calculated size");
    }
    if r#type == WINDOW_SIZE_MANUAL {
        crate::log_debug!("clients_calculate_size: type is manual");
        return !w.is_null() as i32;
    }
    if r#type == WINDOW_SIZE_LARGEST {
        crate::log_debug!("clients_calculate_size: type is largest");
        return (*sx != 0 as u32 && *sy != 0 as u32) as i32;
    }
    if r#type == WINDOW_SIZE_LATEST {
        crate::log_debug!("clients_calculate_size: type is latest");
    } else {
        crate::log_debug!("clients_calculate_size: type is smallest");
    }
    return (*sx != UINT_MAX && *sy != UINT_MAX) as i32;
}
unsafe fn default_window_size_skip_client(
    mut r#loop: *mut client,
    _type: i32,
    _current: i32,
    mut s: *mut session,
    mut w: *mut window,
) -> bool {
    if !w.is_null() && session_has((*r#loop).session, w) == 0 {
        return true;
    }
    if w.is_null() && (*r#loop).session != s {
        return true;
    }
    false
}
pub unsafe fn default_window_size(
    mut c: *mut client,
    mut s: *mut session,
    mut w: *mut window,
    mut sx: *mut u32,
    mut sy: *mut u32,
    mut xpixel: *mut u32,
    mut ypixel: *mut u32,
    mut r#type: i32,
) {
    if r#type == -1 as i32 {
        // SAFETY: the server role owns the global window option store during this calculation.
        let options = &mut *global_w_options;
        r#type = options.number(b"window-size") as i32;
    }
    if r#type == WINDOW_SIZE_LATEST && !c.is_null() && !ignore_client_size(c) {
        // SAFETY: this branch excludes a null client and holds the reference only for these reads.
        let client = &*c;
        let tty = &client.tty;
        *sx = tty.width;
        let status_lines = status_line_size(c);
        let tty_height = tty.height;
        // A terminal size reply can be shorter than its status lines.
        *sy = tty_height.wrapping_sub(status_lines);
        *xpixel = tty.xpixel;
        *ypixel = tty.ypixel;
        crate::log_debug!("default_window_size: using {}x{} from {}", *sx, *sy, LogBytes::c_str(client.name));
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
            default_window_size_skip_client,
            sx,
            sy,
            xpixel,
            ypixel,
        ) == 0
        {
            // SAFETY: the live session owns its option store during this calculation.
            let options = &mut *(*s).options;
            let value = options.string(b"default-size");
            let value = build_c_string_or_fatal(|output| output.bytes(&value));
            if sscanf(value.as_ptr(), c"%ux%u".as_ptr(), sx, sy) != 2 as i32 {
                *sx = 80 as u32;
                *sy = 24 as u32;
            }
            crate::log_debug!("default_window_size: using {}x{} from default-size", *sx, *sy,);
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
    crate::log_debug!("default_window_size: resulting size is {}x{}", *sx, *sy);
}
unsafe fn recalculate_size_skip_client(
    client_pointer: *mut client,
    _type: i32,
    current_only: i32,
    _s: *mut session,
    window_pointer: *mut window,
) -> bool {
    let client = &*client_pointer;
    let session = &*client.session;
    let Some(current_winlink) = session
        .current()
        .as_ref()
    else {
        return true;
    };
    if current_only != 0 {
        return current_winlink.window() != window_pointer;
    }
    session_has(client.session, window_pointer) == 0
}
pub unsafe fn recalculate_size(window_pointer: *mut window, now: i32) {
    let window = &*window_pointer;
    if window
        .active()
        .is_null()
    {
        return;
    }
    crate::log_debug!(
        "recalculate_size: @{} is {}x{}",
        window
            .id
            .get(),
        window.sx,
        window.sy,
    );
    // SAFETY: the registered window owns its option store during recalculation.
    let options = &mut *window.options;
    let size_type = options.number(b"window-size") as i32;
    let current_only = options.number(b"aggressive-resize") as i32;
    let mut width = 0;
    let mut height = 0;
    let mut xpixel = 0;
    let mut ypixel = 0;
    let mut changed = clients_calculate_size(
        size_type,
        current_only,
        ptr::null_mut(),
        ptr::null_mut(),
        window_pointer,
        recalculate_size_skip_client,
        &raw mut width,
        &raw mut height,
        &raw mut xpixel,
        &raw mut ypixel,
    );
    if window.flags & WINDOW_RESIZE != 0 {
        if now == 0 && changed != 0 && window.new_sx == width && window.new_sy == height {
            changed = 0;
        }
    } else if now == 0 && changed != 0 && window.sx == width && window.sy == height {
        changed = 0;
    }
    if changed == 0 {
        crate::log_debug!(
            "recalculate_size: @{} no size change",
            window
                .id
                .get(),
        );
        tty_update_window_offset(window_pointer);
        return;
    }
    crate::log_debug!(
        "recalculate_size: @{} new size {}x{}",
        window
            .id
            .get(),
        width,
        height,
    );
    if now != 0 || size_type == WINDOW_SIZE_MANUAL {
        resize_window(window_pointer, width, height, xpixel as i32, ypixel as i32);
    } else {
        (*window_pointer).new_sx = width;
        (*window_pointer).new_sy = height;
        (*window_pointer).new_xpixel = xpixel;
        (*window_pointer).new_ypixel = ypixel;
        (*window_pointer).flags |= WINDOW_RESIZE;
        tty_update_window_offset(window_pointer);
    };
}
pub fn recalculate_sizes() {
    // SAFETY: the server role owns the global session, client, and window registries during this pass.
    unsafe { recalculate_sizes_now(0) };
}
pub unsafe fn recalculate_sizes_now(now: i32) {
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        (*session_pointer).attached = 0;
        status_update_cache(session_pointer);
        session_pointer = sessions_next(session_pointer);
    }
    let mut client_pointer = server_clients.tqh_first;
    while !client_pointer.is_null() {
        session_pointer = (*client_pointer).session;
        if !session_pointer.is_null() && (*client_pointer).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            (*session_pointer).attached += 1;
        }
        if !ignore_client_size(client_pointer) {
            if (*client_pointer)
                .tty
                .height
                <= (*session_pointer).statuslines
                || (*client_pointer).flags & CLIENT_CONTROL as u64 != 0
            {
                (*client_pointer).flags |= CLIENT_STATUSOFF as u64;
            } else {
                (*client_pointer).flags &= !CLIENT_STATUSOFF as u64;
            }
        }
        client_pointer = (*client_pointer)
            .entry
            .tqe_next;
    }
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        recalculate_size(window_pointer, now);
        window_pointer = windows_next(window_pointer);
    }
}
