use crate::app::log::LogBytes;
use crate::app::server::server_clients;
pub use crate::app::server_client::Client;
use crate::app::server_fn::server_redraw_window;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_from_window};
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::layout::layout_resize;
pub use crate::mux::session::Session;
use crate::mux::session::{session_has, sessions_first, sessions_next};
pub use crate::mux::window::Window;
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

unsafe fn resize_fire_window_resized(window_pointer: *mut Window, old_width: u32, old_height: u32) {
    let mut target = FindState::default();
    let mut payload = NotificationData::new();
    cmd_find_from_window(&mut target, window_pointer, FindFlags::empty());
    payload.set_target(&target);
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload_data = &mut *payload;
    let window = &*window_pointer;
    payload_data.set_window(b"window", window);
    payload_data.set_uint(b"width", window.sx);
    payload_data.set_uint(b"height", window.sy);
    payload_data.set_uint(b"old_width", old_width);
    payload_data.set_uint(b"old_height", old_height);
    events_fire(Notification::WindowResized(payload));
}
pub unsafe fn resize_window(
    window_pointer: *mut Window,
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
    resize_fire_window_resized(window_pointer, old_width, old_height);
    (*window_pointer).flags &= !WINDOW_RESIZE;
}
unsafe fn ignore_client_size(client_pointer: *mut Client) -> bool {
    if (*client_pointer)
        .session()
        .is_null()
    {
        return true;
    }
    if (*client_pointer)
        .flags
        .intersects(crate::app::server_client::ClientFlags::NO_SIZE)
    {
        return true;
    }
    if (*client_pointer)
        .flags
        .intersects(crate::app::server_client::ClientFlags::IGNORE_SIZE)
    {
        for other_client in server_clients!(snapshot) {
            if !(*other_client)
                .session()
                .is_null()
            {
                if !(*other_client)
                    .flags
                    .intersects(crate::app::server_client::ClientFlags::NO_SIZE)
                {
                    if !(*other_client)
                        .flags
                        .intersects(crate::app::server_client::ClientFlags::IGNORE_SIZE)
                    {
                        return true;
                    }
                }
            }
        }
    }
    if (*client_pointer)
        .flags
        .intersects(crate::app::server_client::ClientFlags::CONTROL)
        && !(*client_pointer)
            .flags
            .intersects(crate::app::server_client::ClientFlags::SIZE_CHANGED)
        && !(*client_pointer)
            .flags
            .intersects(crate::app::server_client::ClientFlags::WINDOW_SIZE_CHANGED)
    {
        return true;
    }
    false
}
unsafe fn clients_with_window(window_pointer: *mut Window) -> u32 {
    let mut count = 0;
    for client_pointer in server_clients!(snapshot) {
        if !(ignore_client_size(client_pointer) || session_has((*client_pointer).session(), window_pointer) == 0)
        {
            count += 1;
            if count > 1 {
                break;
            }
        }
    }
    count
}
unsafe fn clients_calculate_size(
    mut r#type: i32,
    mut current: i32,
    mut c: *mut Client,
    mut s: *mut Session,
    mut w: *mut Window,
    skip_client: unsafe fn(*mut Client, i32, i32, *mut Session, *mut Window) -> bool,
    mut sx: *mut u32,
    mut sy: *mut u32,
    mut xpixel: *mut u32,
    mut ypixel: *mut u32,
) -> i32 {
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
        for r#loop in server_clients!(snapshot) {
            // SAFETY: the server client snapshot keeps each client registered for this iteration.
            let loop_client = &*r#loop;
            if r#loop != c && ignore_client_size(r#loop) {
                crate::log_debug!("clients_calculate_size: ignoring {} (1)", LogBytes((*r#loop).name()),);
            } else if r#loop != c && skip_client(r#loop, r#type, current, s, w) {
                crate::log_debug!("clients_calculate_size: skipping {} (1)", LogBytes((*r#loop).name()),);
            } else if r#type == WINDOW_SIZE_LATEST && n > 1 as u32 && (*r#loop).model_key != (*w).latest {
                crate::log_debug!("clients_calculate_size: {} is not latest", LogBytes((*r#loop).name()),);
            } else {
                let window_size = if w.is_null() {
                    None
                } else {
                    loop_client
                        .control_state()
                        .and_then(|state| state.window_size((*w).id))
                };
                if let Some(size) = window_size {
                    cx = size.width;
                    cy = size.height;
                }
                if window_size.is_none() || cx == 0 || cy == 0 {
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
                    LogBytes((*r#loop).name()),
                    cx,
                    cy,
                    *sx,
                    *sy,
                );
            }
        }
        if *sx != UINT_MAX && *sy != UINT_MAX {
            crate::log_debug!("clients_calculate_size: calculated size {}x{}", *sx, *sy);
        } else {
            crate::log_debug!("clients_calculate_size: no calculated size");
        }
    }
    if !w.is_null() {
        for r#loop in server_clients!(snapshot) {
            // SAFETY: the server client snapshot keeps each client registered for this iteration.
            let loop_client = &*r#loop;
            if !(r#loop != c && ignore_client_size(r#loop)) {
                if !(r#loop != c && skip_client(r#loop, r#type, current, s, w)) {
                    if (*r#loop)
                        .flags
                        .contains(crate::app::server_client::ClientFlags::WINDOW_SIZE_CHANGED)
                    {
                        if let Some(size) = loop_client
                            .control_state()
                            .and_then(|state| state.window_size((*w).id))
                        {
                            cx = size.width;
                            cy = size.height;
                            crate::log_debug!(
                                "clients_calculate_size: {} size for @{} is {}x{}",
                                LogBytes((*r#loop).name()),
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
    mut r#loop: *mut Client,
    _type: i32,
    _current: i32,
    mut s: *mut Session,
    mut w: *mut Window,
) -> bool {
    if !w.is_null() && session_has((*r#loop).session(), w) == 0 {
        return true;
    }
    if w.is_null() && (*r#loop).session() != s {
        return true;
    }
    false
}
pub unsafe fn default_window_size(
    mut c: *mut Client,
    mut s: *mut Session,
    mut w: *mut Window,
    mut sx: *mut u32,
    mut sy: *mut u32,
    mut xpixel: *mut u32,
    mut ypixel: *mut u32,
    mut r#type: i32,
) {
    if r#type == -1 as i32 {
        let state = crate::app::core::current_core().state();
        r#type = option_number(state, OptionOwner::GlobalWindow, b"window-size") as i32;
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
        crate::log_debug!("default_window_size: using {}x{} from {}", *sx, *sy, LogBytes(client.name()),);
    } else {
        if !c.is_null()
            && (*c)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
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
            let session = &*s;
            let model = session.model();
            let owner = session.option_owner();
            let value = option_string(model.state(), owner, b"default-size");
            let value = build_c_string_or_fatal(|output| output.bytes(&value));
            if sscanf(value.as_ptr(), c"%ux%u".as_ptr(), sx, sy) != 2 as i32 {
                *sx = 80;
                *sy = 24;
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
    client_pointer: *mut Client,
    _type: i32,
    current_only: i32,
    _s: *mut Session,
    window_pointer: *mut Window,
) -> bool {
    let client = &*client_pointer;
    let session = &*client.session();
    let Some(current_winlink) = session
        .current()
        .as_ref()
    else {
        return true;
    };
    if current_only != 0 {
        return current_winlink.window() != window_pointer;
    }
    session_has(client.session(), window_pointer) == 0
}
pub unsafe fn recalculate_size(window_pointer: *mut Window, now: i32) {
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
    let model = window.model();
    let owner = window.option_owner();
    let size_type = option_number(model.state(), owner, b"window-size") as i32;
    let current_only = option_number(model.state(), owner, b"aggressive-resize") as i32;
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
    for client_pointer in server_clients!(snapshot) {
        session_pointer = (*client_pointer).session();
        if !session_pointer.is_null()
            && !(*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
        {
            (*session_pointer).attached += 1;
        }
        if !ignore_client_size(client_pointer) {
            if (*client_pointer)
                .tty
                .height
                <= (*session_pointer).statuslines
                || (*client_pointer)
                    .flags
                    .intersects(crate::app::server_client::ClientFlags::CONTROL)
            {
                (*client_pointer)
                    .flags
                    .insert(crate::app::server_client::ClientFlags::STATUS_OFF);
            } else {
                (*client_pointer)
                    .flags
                    .remove(crate::app::server_client::ClientFlags::STATUS_OFF);
            }
        }
    }
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        recalculate_size(window_pointer, now);
        window_pointer = windows_next(window_pointer);
    }
}
