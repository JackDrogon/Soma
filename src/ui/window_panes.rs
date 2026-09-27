use crate::app::core::CoreHandle;
use crate::app::log::fatalx;
pub use crate::app::server_client::client;
use crate::app::server_fn::{
    server_redraw_window, server_redraw_window_borders, server_status_window, server_unzoom_window,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::Colour;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearscreen, screen_write_cursormove, screen_write_fast_copy,
    screen_write_preview, screen_write_putc, screen_write_puts,
};
use crate::terminal::tty_keys::MouseEvent;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::arguments::{
    args_has, args_make_commands, args_make_commands_free, args_make_commands_prepare, args_strtonum,
};
pub use crate::command::cmd::cmd;
use crate::command::cmd::{cmd_list_free, cmd_mouse_at};
pub use crate::command::cmd_queue::cmd_list;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_error_fmt, cmdq_get_cmd, cmdq_get_command, cmdq_get_error, cmdq_get_source,
    cmdq_get_target,
};
use crate::config::options::{OptionStore, options_get_number, options_get_string};
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free, format_single};
use crate::mux::model::LayoutNodeKey;
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;
pub use crate::mux::window::layout_type;

use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_find_by_id, window_get_pane_status, window_mode_state,
    window_pane_at_index, window_pane_find_by_id, window_pane_index, window_pane_is_visible,
    window_pane_reset_mode, window_unzoom, window_zoom, winlink_find_by_window,
};
pub use crate::mux::window::{window, window_mode_entry, window_pane, winlink};
use crate::mux::{PaneId, SessionId, WindowId};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ScreenMode, screen_free, screen_init, screen_resize};
use crate::terminal::style::style_apply;
use crate::terminal::utf8::utf8_set;
use crate::ui::window_clock::window_clock_table;

pub use crate::command::arguments::args_command_state;
use crate::platform::xmalloc::{xasprintf, xcalloc, xreallocarray, xsnprintf};

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, memcpy};
use std::time::Duration;
use tokio::time::Instant;
#[derive(Default)]
pub struct window_panes_modedata {
    pub wp: *mut window_pane,
    pub session: *mut session,
    pub source_session: u32,
    pub source_window: u32,
    pub screen: Screen,
    pub preview: *mut Screen,
    /// `DisplayPanes` is the display-panes mode timeout which resets this mode.
    pub timer_deadline_order: Option<DeadlineDispatchOrder>,
    pub state: *mut args_command_state,
    pub delay: u32,
    pub ignore_keys: i32,
    pub zoomed: i32,
    pub areas: *mut window_panes_area,
    pub areas_size: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes_area {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub sx: u32,
    pub sy: u32,
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const CELL_UD: i32 = 1 as i32;
pub const CELL_LR: i32 = 2 as i32;
pub const CELL_RD: i32 = 3 as i32;
pub const CELL_LD: i32 = 4 as i32;
pub const CELL_RU: i32 = 5 as i32;
pub const CELL_LU: i32 = 6 as i32;
pub const CELL_LRD: i32 = 7 as i32;
pub const CELL_LRU: i32 = 8 as i32;
pub const CELL_URD: i32 = 9 as i32;
pub const CELL_ULD: i32 = 10 as i32;
pub const CELL_LRUD: i32 = 11 as i32;
pub const CELL_NONE: i32 = 12 as i32;
pub const CELL_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" xqlkmjwvtun~\0") };
pub const WINDOW_MODE_HIDE_PANE_STATUS: i32 = 0x1 as i32;
pub const WINDOW_MODE_NO_STACK: i32 = 0x2 as i32;
pub const WINDOW_MODE_FILL_WINDOW: i32 = 0x4 as i32;
pub const WINDOW_MODE_HIDE_SCROLLBARS: i32 = 0x8 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const PANE_STATUS_TOP: i32 = 1 as i32;
pub const PANE_STATUS_BOTTOM: i32 = 2 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub static window_panes_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"panes-mode",
    None,
    WINDOW_MODE_HIDE_PANE_STATUS | WINDOW_MODE_NO_STACK | WINDOW_MODE_FILL_WINDOW | WINDOW_MODE_HIDE_SCROLLBARS,
    window_panes_init,
);
pub const WINDOW_PANES_BORDER_L: i32 = 0x1 as i32;
pub const WINDOW_PANES_BORDER_R: i32 = 0x2 as i32;
pub const WINDOW_PANES_BORDER_U: i32 = 4;
pub const WINDOW_PANES_BORDER_D: i32 = 8;
unsafe extern "C" fn window_panes_get_source(
    mut data: *mut window_panes_modedata,
    mut sp: *mut *mut session,
    mut wlp: *mut *mut winlink,
    mut wp: *mut *mut window,
) -> i32 {
    let mut s: *mut session = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    w = window_find_by_id(WindowId::new((*data).source_window));
    if w.is_null() {
        return 0 as i32;
    }
    s = session_find_by_id(SessionId::new((*data).source_session));
    if !s.is_null() {
        wl = winlink_find_by_window(&raw mut (*s).windows, w);
    }
    if wl.is_null() {
        s = (*data).session;
    }
    if !s.is_null() {
        wl = winlink_find_by_window(&raw mut (*s).windows, w);
    }
    if !sp.is_null() {
        *sp = s;
    }
    if !wlp.is_null() {
        *wlp = wl;
    }
    if !wp.is_null() {
        *wp = w;
    }
    return 1 as i32;
}
unsafe fn window_panes_set_preview(data: &mut window_panes_modedata) {
    let pane_pointer = data.wp;
    let pane = &mut *pane_pointer;
    let mut src: *mut Screen = &raw mut pane.base;
    let mut dst: *mut Screen = ptr::null_mut();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let source = &*src;
    let grid = &*source.grid;
    let mut sx: u32 = grid.width;
    let mut sy: u32 = grid.height;
    let history_size = grid.history_size;
    dst = Box::into_raw(Box::new(Screen::default()));
    data.preview = dst;
    screen_init(dst, sx, sy, 0 as u32);
    ctx = ScreenWriter::start(dst);
    screen_write_fast_copy(&raw mut ctx, src, 0 as u32, history_size, sx, sy);
    ctx.finish();
    let source = &*src;
    let destination = &mut *dst;
    destination.mode = source.mode;
    destination.cursor_x = source.cursor_x;
    destination.cursor_y = source.cursor_y;
}
unsafe extern "C" fn window_panes_free_areas(mut data: *mut window_panes_modedata) {
    free((*data).areas as *mut ::core::ffi::c_void);
    (*data).areas = ptr::null_mut();
    (*data).areas_size = 0 as u32;
}
unsafe extern "C" fn window_panes_add_area(
    mut data: *mut window_panes_modedata,
    mut wp: *mut window_pane,
    mut x: u32,
    mut y: u32,
    mut sx: u32,
    mut sy: u32,
) {
    let mut area: *mut window_panes_area = ptr::null_mut();
    (*data).areas = xreallocarray(
        (*data).areas as *mut ::core::ffi::c_void,
        ((*data).areas_size + 1) as usize,
        size_of::<window_panes_area>(),
    ) as *mut window_panes_area;
    let c2rust_fresh0 = (*data).areas_size;
    (*data).areas_size = (*data).areas_size + 1;
    area = (*data)
        .areas
        .offset(c2rust_fresh0 as isize);
    (*area).id = (*wp)
        .id
        .get();
    (*area).x = x;
    (*area).y = y;
    (*area).sx = sx;
    (*area).sy = sy;
}
unsafe extern "C" fn window_panes_pane_floating(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0;
    };
    let window = &*pane.window();
    window
        .layout
        .is_floating(cell) as i32
}
unsafe extern "C" fn window_panes_pane_visible(mut wp: *mut window_pane) -> i32 {
    if (*wp)
        .saved_layout_cell()
        .is_some()
    {
        return 1 as i32;
    }
    return window_pane_is_visible(wp);
}
unsafe extern "C" fn window_panes_get_geometry(
    mut wp: *mut window_pane,
    root: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut u32,
    mut yp: *mut u32,
    mut sxp: *mut u32,
    mut syp: *mut u32,
) -> i32 {
    let mut status: i32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut x2: u32 = 0;
    let mut y2: u32 = 0;
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0;
    };
    if osx == 0 as u32 || osy == 0 as u32 || dsx == 0 as u32 || dsy == 0 as u32 {
        return 0 as i32;
    }
    let window = &*pane.window();
    let geometry = window
        .layout
        .geometry(cell);
    let scaled_x = geometry.xoff as u32;
    let scaled_y = geometry.yoff as u32;
    if osx <= dsx && osy <= dsy {
        x = scaled_x;
        y = scaled_y;
        x2 = scaled_x + geometry.sx;
        y2 = scaled_y + geometry.sy;
    } else {
        x = scaled_x * dsx / osx;
        y = scaled_y * dsy / osy;
        x2 = (scaled_x + geometry.sx) * dsx / osx;
        y2 = (scaled_y + geometry.sy) * dsy / osy;
    }
    if x >= dsx || y >= dsy {
        return 0 as i32;
    }
    if x2 <= x {
        x2 = x + 1;
    }
    if y2 <= y {
        y2 = y + 1;
    }
    if x2 > dsx {
        x2 = dsx;
    }
    if y2 > dsy {
        y2 = dsy;
    }
    sx = x2 - x;
    sy = y2 - y;
    if sx == 0 as u32 || sy == 0 as u32 {
        return 0 as i32;
    }
    status = window_get_pane_status(pane.window());
    if window
        .layout
        .add_horizontal_border(root, cell, status)
        && sy > 1 as u32
    {
        if status == PANE_STATUS_TOP {
            y += 1;
        }
        sy -= 1;
    }
    *xp = x;
    *yp = y;
    *sxp = sx;
    *syp = sy;
    return 1 as i32;
}
unsafe extern "C" fn window_panes_get_border_cell(mut data: *mut window_panes_modedata, mut gc: *mut Cell) {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut wp: *mut window_pane = (*data).wp;
    let mut s: *mut session = (*data).session;
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    let session = &*s;
    ft = format_create_defaults(
        (*wp)
            .model
            .expect("display-panes pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        s,
        session.current(),
        wp,
    );
    let pane = &*wp;
    let window = &*pane.window();
    style_apply(gc, window.options, b"display-panes-border-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    format_free(ft);
}
unsafe extern "C" fn window_panes_map_x(mut x: u32, mut osx: u32, mut dsx: u32) -> i32 {
    if osx <= dsx {
        return x as i32;
    }
    // osx > dsx, so osx != 0. The scaled column is at most x.
    return (x * dsx / osx) as i32;
}
unsafe extern "C" fn window_panes_map_y(mut y: u32, mut osy: u32, mut dsy: u32) -> i32 {
    if osy <= dsy {
        return y as i32;
    }
    return (y * dsy / osy) as i32;
}
fn window_panes_next_tiled_cell(
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
) -> Option<LayoutNodeKey> {
    let mut next = tree.next(cell);
    while let Some(cell) = next {
        if !tree.is_floating(cell) {
            return Some(cell);
        }
        next = tree.next(cell);
    }
    None
}
fn border_cell_index(x: u32, y: u32, dsx: u32) -> isize {
    (y * dsx + x) as isize
}

unsafe extern "C" fn window_panes_mark_border(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: u32,
    mut y: u32,
    mut mask: u8,
) {
    if x < dsx && y < dsy {
        *map.offset(border_cell_index(x, y, dsx)) =
            (*map.offset(border_cell_index(x, y, dsx)) as i32 | mask as i32) as u8;
    }
}
unsafe extern "C" fn window_panes_mark_vline(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: i32,
    mut y: i32,
    mut y2: i32,
) {
    let mut mask: u8 = 0;
    let mut yy: i32 = 0;
    if x < 0 as i32 || x as u32 >= dsx || y2 <= y {
        return;
    }
    if y < 0 as i32 {
        y = 0 as i32;
    }
    if y2 as u32 > dsy {
        y2 = dsy as i32;
    }
    yy = y;
    while yy < y2 {
        mask = 0 as u8;
        if yy > y {
            mask = (mask as i32 | WINDOW_PANES_BORDER_U) as u8;
        }
        if (yy + 1 as i32) < y2 {
            mask = (mask as i32 | WINDOW_PANES_BORDER_D) as u8;
        }
        if mask as i32 == 0 as i32 {
            mask = (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D) as u8;
        }
        window_panes_mark_border(map, dsx, dsy, x as u32, yy as u32, mask);
        yy += 1;
    }
}
unsafe extern "C" fn window_panes_mark_hline(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: i32,
    mut x2: i32,
    mut y: i32,
) {
    let mut mask: u8 = 0;
    let mut xx: i32 = 0;
    if y < 0 as i32 || y as u32 >= dsy || x2 <= x {
        return;
    }
    if x < 0 as i32 {
        x = 0 as i32;
    }
    if x2 as u32 > dsx {
        x2 = dsx as i32;
    }
    xx = x;
    while xx < x2 {
        mask = 0 as u8;
        if xx > x {
            mask = (mask as i32 | WINDOW_PANES_BORDER_L) as u8;
        }
        if (xx + 1 as i32) < x2 {
            mask = (mask as i32 | WINDOW_PANES_BORDER_R) as u8;
        }
        if mask as i32 == 0 as i32 {
            mask = (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R) as u8;
        }
        window_panes_mark_border(map, dsx, dsy, xx as u32, y as u32, mask);
        xx += 1;
    }
}
unsafe extern "C" fn window_panes_mark_borders_cell(
    mut map: *mut u8,
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    if tree.kind(cell) == layout_type::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_borders_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) {
            if window_panes_next_tiled_cell(tree, child).is_some() {
                let geometry = tree.geometry(cell);
                let child_geometry = tree.geometry(child);
                if tree.kind(cell) == layout_type::LAYOUT_LEFTRIGHT {
                    x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    window_panes_mark_vline(map, dsx, dsy, x, y, y2);
                } else {
                    x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                    x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                    y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                    window_panes_mark_hline(map, dsx, dsy, x, x2, y);
                }
            }
        }
    }
}
unsafe extern "C" fn window_panes_mark_pane_status_borders(
    mut map: *mut u8,
    mut w: *mut window,
    root: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut status: i32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    status = window_get_pane_status(w);
    if status != PANE_STATUS_TOP && status != PANE_STATUS_BOTTOM {
        return;
    }
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        if window_panes_pane_visible(wp) != 0 {
            let pane = &*wp;
            let cell = match pane.saved_layout_cell() {
                Some(cell) => Some(cell),
                None => pane.layout_cell(),
            };
            let window = &*w;
            if let Some(cell) = cell {
                if !window
                    .layout
                    .add_horizontal_border(root, cell, status)
                {
                    wp = crate::mux::window::window_pane_next(w, wp);
                    continue;
                }
                let geometry = window
                    .layout
                    .geometry(cell);
                x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                if status == PANE_STATUS_TOP {
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                } else {
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    y = y2 - 1 as i32;
                }
                window_panes_mark_hline(map, dsx, dsy, x, x2, y);
            }
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
}
unsafe extern "C" fn window_panes_get_floating_borders(
    mut wp: *mut window_pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut i32,
    mut yp: *mut i32,
    mut x2p: *mut i32,
    mut y2p: *mut i32,
) -> i32 {
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0 as i32;
    };
    let window = &*pane.window();
    if !window
        .layout
        .is_floating(cell)
    {
        return 0;
    }
    let geometry = window
        .layout
        .geometry(cell);
    if geometry.xoff == 0 as i32 {
        *xp = -1 as i32;
    } else {
        *xp = window_panes_map_x((geometry.xoff - 1) as u32, osx, dsx);
    }
    if geometry.yoff == 0 as i32 {
        *yp = -1 as i32;
    } else {
        *yp = window_panes_map_y((geometry.yoff - 1) as u32, osy, dsy);
    }
    *x2p = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
    *y2p = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
    return 1 as i32;
}
unsafe extern "C" fn window_panes_clip_floating_pane(
    mut wp: *mut window_pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut u32,
    mut yp: *mut u32,
    mut sxp: *mut u32,
    mut syp: *mut u32,
) -> i32 {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut bx: i32 = 0;
    let mut by: i32 = 0;
    let mut bx2: i32 = 0;
    let mut by2: i32 = 0;
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return 1 as i32;
    }
    bx = *xp as i32;
    by = *yp as i32;
    bx2 = bx + *sxp as i32 - 1;
    by2 = by + *syp as i32 - 1;
    if x >= 0 as i32 && bx <= x {
        bx = x + 1 as i32;
    }
    if y >= 0 as i32 && by <= y {
        by = y + 1 as i32;
    }
    if (x2 as u32) < dsx && bx2 >= x2 {
        bx2 = x2 - 1 as i32;
    }
    if (y2 as u32) < dsy && by2 >= y2 {
        by2 = y2 - 1 as i32;
    }
    if bx2 < bx || by2 < by {
        return 0 as i32;
    }
    *xp = bx as u32;
    *yp = by as u32;
    *sxp = (bx2 - bx + 1 as i32) as u32;
    *syp = (by2 - by + 1 as i32) as u32;
    return 1 as i32;
}
unsafe extern "C" fn window_panes_border_cell_type(mut mask: u8) -> i32 {
    match mask as i32 {
        15 => return CELL_LRUD,
        7 => return CELL_LRU,
        11 => return CELL_LRD,
        3 | WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R => return CELL_LR,
        13 => return CELL_ULD,
        5 => return CELL_LU,
        9 => return CELL_LD,
        14 => return CELL_URD,
        6 => return CELL_RU,
        10 => return CELL_RD,
        12 | WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D => return CELL_UD,
        _ => {}
    }
    return CELL_NONE;
}
unsafe extern "C" fn window_panes_border_has_horizontal(mut mask: u8) -> i32 {
    return (mask as i32 & (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R) != 0 as i32) as i32;
}
unsafe extern "C" fn window_panes_border_has_vertical(mut mask: u8) -> i32 {
    return (mask as i32 & (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D) != 0 as i32) as i32;
}
unsafe extern "C" fn window_panes_mark_border_joins_cell(
    mut map: *mut u8,
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    if tree.kind(cell) == layout_type::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_border_joins_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) {
            if window_panes_next_tiled_cell(tree, child).is_some() {
                let geometry = tree.geometry(cell);
                let child_geometry = tree.geometry(child);
                if tree.kind(cell) == layout_type::LAYOUT_LEFTRIGHT {
                    x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    if !(x < 0 as i32 || x as u32 >= dsx) {
                        if y > 0 as i32
                            && window_panes_border_has_horizontal(*map.offset(border_cell_index(
                                x as u32,
                                (y - 1) as u32,
                                dsx,
                            ))) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                (y - 1 as i32) as u32,
                                WINDOW_PANES_BORDER_D as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_U as u8,
                            );
                        }
                        if (y2 as u32) < dsy
                            && window_panes_border_has_horizontal(
                                *map.offset(border_cell_index(x as u32, y2 as u32, dsx)),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y2 as u32,
                                WINDOW_PANES_BORDER_U as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                (y2 - 1 as i32) as u32,
                                WINDOW_PANES_BORDER_D as u8,
                            );
                        }
                    }
                } else {
                    x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                    x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                    y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                    if !(y < 0 as i32 || y as u32 >= dsy) {
                        if x > 0 as i32
                            && window_panes_border_has_vertical(*map.offset(border_cell_index(
                                (x - 1) as u32,
                                y as u32,
                                dsx,
                            ))) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x - 1 as i32) as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_R as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_L as u8,
                            );
                        }
                        if (x2 as u32) < dsx
                            && window_panes_border_has_vertical(
                                *map.offset(border_cell_index(x2 as u32, y as u32, dsx)),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x2 as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_L as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x2 - 1 as i32) as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_R as u8,
                            );
                        }
                    }
                }
            }
        }
    }
}
unsafe extern "C" fn window_panes_draw_borders(
    mut ctx: *mut ScreenWriter,
    mut w: *mut window,
    root: LayoutNodeKey,
    mut gc: *const Cell,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut border_gc: Cell = Cell::default();
    let mut map: *mut u8 = ptr::null_mut();
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut cell_type: i32 = 0;
    if dsx == 0 as u32 || dsy == 0 as u32 {
        return;
    }
    map = xcalloc(dsx as usize, dsy as usize) as *mut u8;
    let window = &*w;
    window_panes_mark_borders_cell(map, &window.layout, root, osx, osy, dsx, dsy);
    window_panes_mark_pane_status_borders(map, w, root, osx, osy, dsx, dsy);
    window_panes_mark_border_joins_cell(map, &window.layout, root, osx, osy, dsx, dsy);
    yy = 0 as u32;
    while yy < dsy {
        xx = 0 as u32;
        while xx < dsx {
            if *map.offset(border_cell_index(xx, yy, dsx)) as i32 != 0 as i32 {
                cell_type = window_panes_border_cell_type(*map.offset(border_cell_index(xx, yy, dsx)));
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                border_gc
                    .attributes
                    .insert(CellAttributes::CHARSET);
                utf8_set(&raw mut border_gc.character, CELL_BORDERS[cell_type as usize] as u8);
                screen_write_cursormove(ctx, Some(xx), Some(yy), false);
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx + 1;
        }
        yy = yy + 1;
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_draw_floating_border(
    mut ctx: *mut ScreenWriter,
    mut wp: *mut window_pane,
    mut gc: *const Cell,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut border_gc: Cell = Cell::default();
    let mut map: *mut u8 = ptr::null_mut();
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut cell_type: i32 = 0;
    if dsx == 0 as u32 || dsy == 0 as u32 {
        return;
    }
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return;
    }
    map = xcalloc(dsx as usize, dsy as usize) as *mut u8;
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as i32, y);
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as i32, y2);
    window_panes_mark_vline(map, dsx, dsy, x, y, y2 + 1 as i32);
    window_panes_mark_vline(map, dsx, dsy, x2, y, y2 + 1 as i32);
    yy = 0 as u32;
    while yy < dsy {
        xx = 0 as u32;
        while xx < dsx {
            if *map.offset(border_cell_index(xx, yy, dsx)) as i32 != 0 as i32 {
                cell_type = window_panes_border_cell_type(*map.offset(border_cell_index(xx, yy, dsx)));
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                border_gc
                    .attributes
                    .insert(CellAttributes::CHARSET);
                utf8_set(&raw mut border_gc.character, CELL_BORDERS[cell_type as usize] as u8);
                screen_write_cursormove(ctx, Some(xx), Some(yy), false);
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx + 1;
        }
        yy = yy + 1;
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_clear_floating_area(
    mut ctx: *mut ScreenWriter,
    mut wp: *mut window_pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut gc: Cell = Cell::default();
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut xx: i32 = 0;
    let mut yy: i32 = 0;
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return;
    }
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    if x < 0 as i32 {
        x = 0 as i32;
    }
    if y < 0 as i32 {
        y = 0 as i32;
    }
    if x2 as u32 >= dsx {
        x2 = (dsx - 1) as i32;
    }
    if y2 as u32 >= dsy {
        y2 = (dsy - 1) as i32;
    }
    if x2 < x || y2 < y {
        return;
    }
    yy = y;
    while yy <= y2 {
        screen_write_cursormove(ctx, Some(x as u32), Some(yy as u32), false);
        xx = x;
        while xx <= x2 {
            screen_write_putc(ctx, &raw mut gc, ' ' as u8);
            xx += 1;
        }
        yy += 1;
    }
}
unsafe extern "C" fn window_panes_draw_format(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut ScreenWriter,
    mut wp: *mut window_pane,
    mut x: u32,
    mut y: u32,
    mut sx: u32,
    mut gc: *const Cell,
) {
    let mut s: *mut session = (*data).session;
    let session = &*s;
    let mut winlink_pointer: *mut winlink = session.current();
    let mut format: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    if sx == 0 as u32 {
        return;
    }
    let data_state = &*data;
    let mode_pane = &*data_state.wp;
    let window = &*mode_pane.window();
    format =
        options_get_string(window.options, b"display-panes-format\0".as_ptr() as *const ::core::ffi::c_char);
    if *format as i32 == '\0' as i32 {
        return;
    }
    window_panes_get_source(data, &raw mut s, &raw mut winlink_pointer, ptr::null_mut());
    if s.is_null() {
        return;
    }
    expanded = format_single(
        (*wp)
            .model
            .expect("display-panes pane has no core owner"),
        ptr::null_mut(),
        format,
        ptr::null_mut(),
        s,
        winlink_pointer,
        wp,
    );
    if *expanded as i32 != '\0' as i32 {
        screen_write_cursormove(ctx, Some(x), Some(y), false);
        format_draw(ctx, gc, sx, expanded, ptr::null_mut(), 0 as i32);
    }
    free(expanded as *mut ::core::ffi::c_void);
}
/// Where a display-panes number is drawn inside a pane.
struct PaneDigit {
    /// Big 5x5 clock digits, rather than a single text line.
    big: bool,
    width: u32,
    /// Offset from the pane origin. The caller adds `x`/`y`.
    px: u32,
    py: u32,
}

/// C returns without drawing when the pane is narrower than the number.
/// The big-digit box is `len * 6 - 1` wide and 5 rows tall (7 with a format
/// line). A pane that cannot hold it falls back to centred text.
fn pane_digit_origin(sx: u32, sy: u32, len: u32, llen: u32, has_format: bool) -> Option<PaneDigit> {
    if sx < len {
        return None;
    }
    let big_width = len * 6 - 1;
    let min_sy = if has_format { 7 } else { 5 };
    if sx < big_width || sy < min_sy {
        let mut width = len;
        if llen != 0 && sx >= len + llen + 1 {
            width += llen + 1;
        }
        return Some(PaneDigit {
            big: false,
            width,
            px: (sx - width) / 2,
            py: sy / 2,
        });
    }
    Some(PaneDigit {
        big: true,
        width: big_width,
        px: (sx - big_width) / 2,
        py: (sy - 5) / 2,
    })
}

unsafe extern "C" fn window_panes_draw_number(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut ScreenWriter,
    mut wp: *mut window_pane,
    mut pane: u32,
    mut x: u32,
    mut y: u32,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut session = (*data).session;
    let target_pane = &*wp;
    let mut window_pointer: *mut window = target_pane.window();
    let session = &*s;
    let mut winlink_pointer: *mut winlink = session.current();
    let data_state = &*data;
    let mode_pane = &*data_state.wp;
    let mode_window = &*mode_pane.window();
    let mut options: *mut OptionStore = mode_window.options;
    let mut fgc: Cell = Cell::default();
    let mut bgc: Cell = Cell::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut buf: [::core::ffi::c_char; 16] = [0; 16];
    let mut lbuf: [::core::ffi::c_char; 16] =
        [0 as ::core::ffi::c_char, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut ptr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    let mut llen: usize = 0 as usize;
    let mut width: usize = 0;
    let mut cx: u32 = 0;
    let mut cy: u32 = 0;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut idx: u32 = 0;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut format: u32 = 0;
    len = xsnprintf(
        &raw mut buf as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 16]>(),
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        pane,
    ) as usize;
    if pane > 9 as u32 && pane < 35 as u32 {
        llen = xsnprintf(
            &raw mut lbuf as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 16]>(),
            b"%c\0".as_ptr() as *const ::core::ffi::c_char,
            u32::from(b'a') + (pane - 10),
        ) as usize;
    }
    if (sx as usize) < len {
        return;
    }
    window_panes_get_source(data, &raw mut s, &raw mut winlink_pointer, ptr::null_mut());
    if !s.is_null() {
        if winlink_pointer.is_null() {
            let source_session = &*s;
            winlink_pointer = source_session.current();
        }
    }
    let window = &*window_pointer;
    if window.active() == wp {
        name = b"display-panes-active-colour\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        name = b"display-panes-colour\0".as_ptr() as *const ::core::ffi::c_char;
    }
    ft = format_create_defaults(
        (*wp)
            .model
            .expect("display-panes pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        s,
        winlink_pointer,
        wp,
    );
    style_apply(&raw mut fgc, options, name, ft);
    format_free(ft);
    memcpy(
        &raw mut bgc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    bgc.background = fgc.foreground;
    format = 0 as u32;
    if *options_get_string(options, b"display-panes-format\0".as_ptr() as *const ::core::ffi::c_char)
        .offset(0isize) as i32
        != '\0' as i32
    {
        format = 1 as u32;
    }
    let Some(digit) = pane_digit_origin(sx, sy, len as u32, llen as u32, format != 0) else {
        return;
    };
    width = digit.width as usize;
    if !digit.big {
        cx = x + digit.px;
        cy = y + digit.py;
        screen_write_cursormove(ctx, Some(cx), Some(cy), false);
        screen_write_puts(ctx, &raw mut fgc, |out| out.c_str(&raw const buf as *const ::core::ffi::c_char));
        if width > len {
            screen_write_puts(ctx, &raw mut fgc, |out| {
                out.bytes(b" ");
                out.c_str(&raw const lbuf as *const ::core::ffi::c_char);
            });
        }
        if format != 0 && sy > 1 as u32 {
            window_panes_draw_format(data, ctx, wp, x, y, sx, &raw mut fgc);
        }
        return;
    }
    px = digit.px;
    py = digit.py;
    ptr = &raw mut buf as *mut ::core::ffi::c_char;
    while *ptr as i32 != '\0' as i32 {
        if !((*ptr as i32) < '0' as i32 || *ptr as i32 > '9' as i32) {
            idx = (*ptr as i32 - '0' as i32) as u32;
            j = 0 as u32;
            while j < 5 as u32 {
                i = 0 as u32;
                while i < 5 as u32 {
                    if (*(&raw const window_clock_table))[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_cursormove(ctx, Some(x + px + i), Some(y + py + j), false);
                        screen_write_putc(ctx, &raw mut bgc, ' ' as u8);
                    }
                    i = i + 1;
                }
                j = j + 1;
            }
            px += 6;
        }
        ptr = ptr.offset(1);
    }
    if sy <= 6 as u32 {
        return;
    }
    window_panes_draw_format(data, ctx, wp, x, y, sx, &raw mut fgc);
    if llen != 0 as usize {
        cx = x + px - llen as u32 - 1;
        cy = y + py + 5;
        screen_write_cursormove(ctx, Some(cx), Some(cy), false);
        screen_write_puts(ctx, &raw mut fgc, |out| out.c_str(&raw const lbuf as *const ::core::ffi::c_char));
    }
}
unsafe extern "C" fn window_panes_draw_pane(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut ScreenWriter,
    mut wp: *mut window_pane,
    root: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut s: *mut Screen = &raw mut (*wp).base;
    let mut pane: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_panes_pane_visible(wp) == 0 {
        return;
    }
    if window_panes_get_geometry(wp, root, osx, osy, dsx, dsy, &raw mut x, &raw mut y, &raw mut sx, &raw mut sy)
        == 0
    {
        return;
    }
    if window_panes_clip_floating_pane(wp, osx, osy, dsx, dsy, &raw mut x, &raw mut y, &raw mut sx, &raw mut sy)
        == 0
    {
        return;
    }
    if window_pane_index(wp, &raw mut pane) != 0 as i32 {
        return;
    }
    window_panes_add_area(data, wp, x, y, sx, sy);
    screen_write_cursormove(ctx, Some(x), Some(y), false);
    let data_state = &*data;
    let preview_pointer = data_state.preview;
    let preview_fits = if preview_pointer.is_null() {
        false
    } else {
        let preview = &*preview_pointer;
        let preview_grid = &*preview.grid;
        sx <= preview_grid.width && sy <= preview_grid.height
    };
    if wp == data_state.wp && preview_fits {
        s = (*data).preview;
    }
    if osx <= dsx && osy <= dsy {
        let screen = &*s;
        let grid = &*screen.grid;
        screen_write_fast_copy(ctx, s, 0 as u32, grid.history_size, sx, sy);
    } else {
        screen_write_preview(ctx, s, sx, sy);
    }
    window_panes_draw_number(data, ctx, wp, pane, x, y, sx, sy);
}
unsafe fn window_panes_draw_screen(mut wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_panes_modedata>(wme);
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut root = None;
    let mut border_gc: Cell = Cell::default();
    let mut osx: u32 = 0;
    let mut osy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_panes_get_source(data, ptr::null_mut(), ptr::null_mut(), &raw mut w) == 0 {
        return;
    }
    let window = &*w;
    root = match window.saved_layout_root() {
        Some(root) => Some(root),
        None => window.layout_root(),
    };
    let Some(root) = root else {
        return;
    };
    let geometry = window
        .layout
        .geometry(root);
    osx = geometry.sx;
    osy = geometry.sy;
    let mode_data = &*data;
    let grid = &*mode_data
        .screen
        .grid;
    sx = grid.width;
    sy = grid.height;
    window_panes_free_areas(data);
    ctx = ScreenWriter::start(&raw mut (*data).screen);
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        if window_panes_pane_floating(wp) == 0 {
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    window_panes_get_border_cell(data, &raw mut border_gc);
    window_panes_draw_borders(&raw mut ctx, w, root, &raw mut border_gc, osx, osy, sx, sy);
    wp = crate::mux::window::window_pane_zlast(w);
    while !wp.is_null() {
        if window_panes_pane_floating(wp) != 0 {
            window_panes_clear_floating_area(&raw mut ctx, wp, osx, osy, sx, sy);
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
            window_panes_draw_floating_border(&raw mut ctx, wp, &raw mut border_gc, osx, osy, sx, sy);
        }
        wp = crate::mux::window::window_pane_zprevious(w, wp);
    }
    ctx.finish();
    let mode_pane_pointer = (*data).wp;
    let mode_pane = &mut *mode_pane_pointer;
    mode_pane
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
unsafe fn window_panes_deadline_owner(wme: *mut window_mode_entry) -> (CoreHandle, DeadlineOwner) {
    let wp = (*wme).wp;
    let core = (*wp)
        .model
        .expect("panes mode pane has no core owner");
    let pane = (*wp)
        .key
        .expect("panes mode pane has no model key");
    let instance = (*wme)
        .instance
        .expect("panes mode has no instance identity");
    (
        core,
        DeadlineOwner::UiMode {
            pane,
            instance,
        },
    )
}
pub(crate) unsafe fn window_panes_handle_deadline(mut wme: *mut window_mode_entry, due: DueDeadline) {
    let (_, owner) = window_panes_deadline_owner(wme);
    if due.owner != owner || due.kind != DeadlineKind::DisplayPanes {
        return;
    }
    window_pane_reset_mode((*wme).wp);
}
unsafe fn window_panes_init(
    mut wme: *mut window_mode_entry,
    mut item: *mut cmdq_item,
    _fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let pane = &*wp;
    let mut window_pointer: *mut window = pane.window();
    let mut self_0: *mut cmd = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let base_grid = &*pane
        .base
        .grid;
    let mut sx: u32 = base_grid.width;
    let mut sy: u32 = base_grid.height;
    let mut delay: u32 = 0;
    if item.is_null() {
        return (Box::new(window_panes_modedata::default()), ptr::null_mut());
    }
    self_0 = cmdq_get_cmd(item);
    if self_0.is_null() {
        return (Box::new(window_panes_modedata::default()), ptr::null_mut());
    }
    let source = cmdq_get_source(item);
    let target = cmdq_get_target(item);
    s = target.session();
    if args_has(args, 'd' as u8) == 0 {
        delay = options_get_number(
            (*window_pointer).options,
            b"display-panes-time\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u32;
    } else {
        delay = args_strtonum(args, 'd' as u8, 0 as i64, UINT_MAX as i64, &raw mut cause) as u32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"delay ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return (Box::new(window_panes_modedata::default()), ptr::null_mut());
        }
    }
    let (core, deadline_owner) = window_panes_deadline_owner(wme);
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let mut state = Box::new(window_panes_modedata::default());
    let data = &raw mut *state;
    (*wme).state = Some(state);
    (*data).timer_deadline_order = Some(deadline_order);
    (*data).wp = wp;
    (*data).session = s;
    screen_init(&raw mut (*data).screen, sx, sy, 0 as u32);
    (*data)
        .screen
        .mode
        .remove(ScreenMode::CURSOR);
    (*data).state = args_make_commands_prepare(
        core,
        self_0,
        item,
        0 as u32,
        b"select-pane -t \"%%%\"\0".as_ptr() as *const ::core::ffi::c_char,
        0 as i32,
        0 as i32,
    );
    let origin = if args_has(args, 's' as u8) != 0 { source } else { target };
    // SAFETY: the command's target flags resolved a live session and window
    // before the mode was opened.
    let origin_session = &*origin.session();
    let origin_window = &*origin.window();
    (*data).source_session = origin_session
        .id
        .get();
    (*data).source_window = origin_window
        .id
        .get();
    (*data).delay = delay;
    (*data).ignore_keys = args_has(args, 'N' as u8);
    if args_has(args, 'Z' as u8) != 0 {
        (*data).zoomed = -1 as i32;
    } else {
        (*data).zoomed = (*window_pointer).flags & WINDOW_ZOOMED;
        if (*data).zoomed == 0 {
            window_panes_set_preview(&mut *data);
        }
        if (*data).zoomed == 0 && window_zoom(wp) == 0 as i32 {
            server_redraw_window(window_pointer);
        }
    }
    if (*data).delay != 0 as u32 {
        core.try_arm(
            deadline_owner,
            DeadlineKind::DisplayPanes,
            deadline_order,
            Instant::now() + Duration::from_millis(u64::from((*data).delay)),
        )
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
    }
    let screen = &raw mut (*data).screen;
    window_panes_draw_screen(wme);
    (
        (*wme)
            .state
            .take()
            .expect("initialized panes state"),
        screen,
    )
}
impl WindowMode for window_panes_modedata {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, wme: *mut window_mode_entry) {
        window_panes_free(self, wme);
    }

    unsafe fn resize(&mut self, wme: *mut window_mode_entry, sx: u32, sy: u32) {
        screen_resize(&raw mut self.screen, sx, sy, false);
        window_panes_draw_screen(wme);
    }

    unsafe fn key(
        &mut self,
        wme: *mut window_mode_entry,
        c: *mut client,
        _s: *mut session,
        _wl: *mut winlink,
        key: Key,
        m: *mut MouseEvent,
    ) {
        window_panes_key(self, wme, c, key, m);
    }
}

unsafe fn window_panes_free(data: *mut window_panes_modedata, wme: *mut window_mode_entry) {
    let mode_entry = &*wme;
    let pane = &*mode_entry.wp;
    let mut window_pointer: *mut window = pane.window();
    let (core, owner) = window_panes_deadline_owner(wme);
    core.remove_deadline_owner(owner);
    if (*data).zoomed == 0 as i32 {
        server_unzoom_window(window_pointer);
    }
    server_redraw_window(window_pointer);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    if !(*data)
        .state
        .is_null()
    {
        args_make_commands_free((*data).state);
    }
    window_panes_free_areas(data);
    if !(*data)
        .preview
        .is_null()
    {
        screen_free((*data).preview);
        drop(Box::from_raw((*data).preview));
    }
    screen_free(&raw mut (*data).screen);
}
unsafe extern "C" fn window_panes_run_command(
    mut data: *mut window_panes_modedata,
    mut c: *mut client,
    mut wp: *mut window_pane,
) {
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    xasprintf(
        &raw mut expanded,
        b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
    );
    cmdlist = args_make_commands((*data).state, 1 as i32, &raw mut expanded, &raw mut error);
    if cmdlist.is_null() {
        cmdq_append(c, cmdq_get_error(error));
        free(error as *mut ::core::ffi::c_void);
    } else {
        new_item = cmdq_get_command(cmdlist, ptr::null_mut());
        cmdq_append(c, new_item);
        cmd_list_free(cmdlist);
    }
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_find_pane(
    mut data: *mut window_panes_modedata,
    mut x: u32,
    mut y: u32,
) -> *mut window_pane {
    let mut area: *mut window_panes_area = ptr::null_mut();
    let mut i = (*data).areas_size;
    while i > 0 {
        i -= 1;
        area = (*data)
            .areas
            .offset(i as isize);
        if x >= (*area).x && x < (*area).x + (*area).sx && y >= (*area).y && y < (*area).y + (*area).sy {
            return window_pane_find_by_id(PaneId::new((*area).id));
        }
    }
    return ptr::null_mut();
}
unsafe extern "C" fn window_panes_key_pane(
    mut data: *mut window_panes_modedata,
    mut key: Key,
) -> *mut window_pane {
    let mut w: *mut window = ptr::null_mut();
    let mut index: u32 = 0;
    if key >= Key::from_char('0') && key <= Key::from_char('9') {
        index = (u64::from(key) - u64::from(b'0')) as u32;
    } else if key
        .modifiers()
        .is_empty()
    {
        key = key.base();
        if key < Key::from_char('a') || key > Key::from_char('z') {
            return ptr::null_mut();
        }
        index = (10 + u64::from(key) - u64::from(b'a')) as u32;
    } else {
        return ptr::null_mut();
    }
    if window_panes_get_source(data, ptr::null_mut(), ptr::null_mut(), &raw mut w) == 0 {
        return ptr::null_mut();
    }
    return window_pane_at_index(w, index);
}
unsafe fn window_panes_get_target(
    data: *mut window_panes_modedata,
    mut wme: *mut window_mode_entry,
    mut key: Key,
    mut m: *mut MouseEvent,
) -> *mut window_pane {
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if (*data).ignore_keys != 0 {
        return ptr::null_mut();
    }
    if key.is_mouse() {
        if key != Key::MOUSEDOWN1_PANE
            || m.is_null()
            || cmd_mouse_at((*wme).wp, m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32
        {
            return ptr::null_mut();
        }
        return window_panes_find_pane(data, x, y);
    }
    return window_panes_key_pane(data, key);
}
unsafe fn window_panes_key(
    data: *mut window_panes_modedata,
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut target: *mut window_pane = ptr::null_mut();
    if key == Key::from_char('\u{1b}') || key == Key::from_char('q') {
        window_pane_reset_mode(wp);
        return;
    }
    target = window_panes_get_target(data, wme, key, m);
    if target.is_null() {
        if (*data).ignore_keys == 0 && !key.is_mouse() {
            window_pane_reset_mode(wp);
        }
        return;
    }
    let pane = &*wp;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    if window.flags & WINDOW_ZOOMED != 0 {
        window_unzoom(window_pointer, 1 as i32);
    }
    window_panes_run_command(data, c, target);
    window_pane_reset_mode(wp);
}

#[cfg(test)]
mod tests {
    use super::pane_digit_origin;

    #[test]
    fn a_pane_narrower_than_the_number_draws_nothing() {
        assert!(pane_digit_origin(1, 10, 2, 0, false).is_none());
    }

    #[test]
    fn a_short_pane_centres_plain_text() {
        let digit = pane_digit_origin(10, 3, 2, 0, false).expect("text fits");
        assert!(!digit.big);
        assert_eq!(digit.width, 2);
        assert_eq!(digit.px, 4);
        assert_eq!(digit.py, 1);
    }

    #[test]
    fn a_large_pane_centres_the_five_row_digit_box() {
        // width = 2 * 6 - 1 = 11. sx 21 -> px 5. sy 9 -> py 2.
        let digit = pane_digit_origin(21, 9, 2, 0, false).expect("digits fit");
        assert!(digit.big);
        assert_eq!(digit.width, 11);
        assert_eq!(digit.px, 5);
        assert_eq!(digit.py, 2);
    }
}
