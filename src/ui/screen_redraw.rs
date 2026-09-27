use crate::app::log::{fatalx, log_debug, log_get_level};
use crate::app::server::{marked_pane_state, server_is_marked};
pub use crate::app::server_client::client;
use crate::config::options::{OptionStore, options_get_number};
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free};
pub use crate::mux::session::session;

pub use crate::mux::window::{layout_type, pane_lines, visible_range, visible_ranges, window, window_pane};
use crate::mux::window::{
    window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_is_floating, window_pane_is_visible,
    window_pane_mode, window_pane_scrollbar_overlay, window_pane_scrollbar_visible, windows_first, windows_next,
};
use crate::platform::xmalloc::xcalloc;
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ScreenMode, screen_free, screen_init};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_clear_dirty, screen_write_stop_sync};
use crate::terminal::style::{Style, style_add};
pub use crate::terminal::tty::{tty, tty_style_ctx};
use crate::terminal::tty::{
    tty_cell, tty_check_overlay_range, tty_cursor, tty_default_colours, tty_puts, tty_reset, tty_sync_start,
    tty_update_mode, tty_window_offset,
};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::tty_term::tty_term_has;
use crate::terminal::utf8::utf8_set;
pub use crate::ui::menu::menu_data;
use crate::ui::menu::{menu_height, menu_screen, menu_update, menu_width, menu_x, menu_y};
use crate::ui::prompt::prompt_draw;
pub use crate::ui::prompt::prompt_draw_data;
use crate::ui::status::{status_line_size, status_message_redraw, status_prompt_redraw, status_redraw};
use crate::ui::window_border::{
    window_get_border_cell, window_get_fill_cell, window_make_pane_status, window_pane_get_border_cell,
    window_pane_get_border_style,
};
use crate::ui::window_copy::window_copy_get_current_offset;
use std::{mem, ptr};

use crate::platform::libc_bindings::{free, memcpy, strlcat, strlen};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_scene {
    pub c: *mut client,
    pub w: *mut window,
    pub lines: *mut redraw_line,
    pub generation: u64,
    pub sx: u32,
    pub sy: u32,
    pub ox: u32,
    pub oy: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_line {
    pub spans: [redraw_spans; 7],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_spans {
    pub tqh_first: *mut redraw_span,
    pub tqh_last: *mut *mut redraw_span,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_span {
    pub x: u32,
    pub width: u32,
    pub data: redraw_span_data,
    pub entry: C2Rust_Unnamed_34,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_34 {
    pub tqe_next: *mut redraw_span,
    pub tqe_prev: *mut *mut redraw_span,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_span_data {
    pub r#type: redraw_span_type,
    pub c2rust_unnamed: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_35 {
    pub p: C2Rust_Unnamed_40,
    pub b: C2Rust_Unnamed_39,
    pub st: C2Rust_Unnamed_38,
    pub sb: C2Rust_Unnamed_37,
    pub m: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub md: *mut menu_data,
    pub px: u32,
    pub py: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub wp: *mut window_pane,
    pub y: u32,
    pub height: u32,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub wp: *mut window_pane,
    pub offset: u32,
    pub cell_type: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub top_wp: *mut window_pane,
    pub bottom_wp: *mut window_pane,
    pub left_wp: *mut window_pane,
    pub right_wp: *mut window_pane,
    pub style_wp: *mut window_pane,
    pub cell_type: i32,
    pub cell_mask: i32,
    pub top_lines: pane_lines,
    pub bottom_lines: pane_lines,
    pub left_lines: pane_lines,
    pub right_lines: pane_lines,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub wp: *mut window_pane,
    pub px: u32,
    pub py: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct redraw_span_type(pub u32);
impl redraw_span_type {
    pub const REDRAW_SPAN_PANE: Self = Self(0);
    pub const REDRAW_SPAN_OUTSIDE: Self = Self(1);
    pub const REDRAW_SPAN_EMPTY: Self = Self(2);
    pub const REDRAW_SPAN_STATUS: Self = Self(3);
    pub const REDRAW_SPAN_BORDER: Self = Self(4);
    pub const REDRAW_SPAN_SCROLLBAR: Self = Self(5);
    pub const REDRAW_SPAN_MENU: Self = Self(6);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_draw_ctx {
    pub scene: *mut redraw_scene,
    pub active: *mut window_pane,
    pub marked: *mut window_pane,
    pub status_lines: u32,
    pub pane_lines: pane_lines,
    pub default_gc: Cell,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_build_cell {
    pub data: redraw_span_data,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct redraw_build_ctx {
    pub c: *mut client,
    pub w: *mut window,
    pub ox: u32,
    pub oy: u32,
    pub sx: u32,
    pub sy: u32,
    pub ind: i32,
    pub cells: *mut redraw_build_cell,
}
pub const CELL_UD: i32 = 1;
pub const CELL_LR: i32 = 2;
pub const CELL_RD: i32 = 3;
pub const CELL_LD: i32 = 4;
pub const CELL_RU: i32 = 5;
pub const CELL_LU: i32 = 6;
pub const CELL_LRD: i32 = 7;
pub const CELL_LRU: i32 = 8;
pub const CELL_URD: i32 = 9;
pub const CELL_ULD: i32 = 10;
pub const CELL_LRUD: i32 = 11;
pub const CELL_NONE: i32 = 12;
pub const PANE_BORDER_COLOUR: i32 = 1;
pub const PANE_BORDER_ARROWS: i32 = 2;
pub const PANE_BORDER_BOTH: i32 = 3;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub const CLIENT_REDRAWWINDOW: i32 = 0x8;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10;
pub const CLIENT_SUSPENDED: i32 = 0x40;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400;
pub const CLIENT_UTF8: i32 = 0x10000;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000;
pub const CLIENT_REDRAWMENU: i32 = 0x20000000;
pub const REDRAW_SPAN_TYPES: i32 = 7;
pub const REDRAW_BORDER_L: i32 = 1;
pub const REDRAW_BORDER_R: i32 = 2;
pub const REDRAW_BORDER_U: i32 = 4;
pub const REDRAW_BORDER_D: i32 = 8;
pub const REDRAW_BORDER_IS_ARROW: i32 = 1;
pub const REDRAW_SCROLLBAR_LEFT: i32 = 2;
pub const REDRAW_SCROLLBAR_RIGHT: i32 = 4;
pub const REDRAW_SCROLLBAR_OVERLAY: i32 = 8;
pub const REDRAW_PANE: i32 = 1;
pub const REDRAW_OUTSIDE: i32 = 2;
pub const REDRAW_EMPTY: i32 = 4;
pub const REDRAW_PANE_BORDER: i32 = 8;
pub const REDRAW_PANE_STATUS: i32 = 0x10;
pub const REDRAW_PANE_SCROLLBAR: i32 = 0x20;
pub const REDRAW_STATUS: i32 = 0x40;
pub const REDRAW_MENU: i32 = 0x80;
pub const REDRAW_OVERLAY: i32 = 0x100;
pub const REDRAW_ALL: i32 = 0x7fffffff;
pub const REDRAW_START_ISOLATE: [::core::ffi::c_char; 4] =
    unsafe { mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"\xE2\x81\xA6\0") };
pub const REDRAW_END_ISOLATE: [::core::ffi::c_char; 4] =
    unsafe { mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"\xE2\x81\xA9\0") };
pub const REDRAW_ISOLATES: i32 = 1;
pub const REDRAW_DEFAULT_SET: i32 = 2;
pub const REDRAW_STATUS_TOP: i32 = 4;
unsafe fn redraw_flags_to_string(flags: i32) -> [::core::ffi::c_char; 128] {
    let mut s = [0; 128];
    if flags & REDRAW_STATUS != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"status \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_PANE != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"pane \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_PANE_BORDER != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"border \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_PANE_STATUS != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"pane-status \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_PANE_SCROLLBAR != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"scrollbar \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_MENU != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"menu \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags & REDRAW_OVERLAY != 0 {
        strlcat(
            s.as_mut_ptr(),
            b"overlay \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if flags == REDRAW_ALL {
        strlcat(
            s.as_mut_ptr(),
            b"all \0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
        );
    }
    if s[0] != 0 {
        s[strlen(s.as_ptr()) - 1] = 0;
    }
    s
}
unsafe extern "C" fn redraw_get_window_offset(
    mut c: *mut client,
    mut ox: *mut u32,
    mut oy: *mut u32,
    mut sx: *mut u32,
    mut sy: *mut u32,
) {
    let mut tty_sx: u32 = 0;
    let mut tty_sy: u32 = 0;
    tty_window_offset(&raw mut (*c).tty, ox, oy, sx, sy);
    tty_sx = (*c)
        .tty
        .width;
    // A terminal size reply may be shorter than the configured status area.
    tty_sy = (*c)
        .tty
        .height
        .wrapping_sub(status_line_size(c));
    if *sx < tty_sx {
        *sx = tty_sx;
    }
    if *sy < tty_sy {
        *sy = tty_sy;
    }
}
unsafe fn redraw_set_context(c: *mut client, context: &mut redraw_build_ctx) {
    let client = &*c;
    let session = &*client.session;
    let winlink = &*session.current();
    let window_pointer = winlink.window();
    ptr::write_bytes(context, 0, 1);
    context.c = c;
    context.w = window_pointer;
    redraw_get_window_offset(
        c,
        &raw mut context.ox,
        &raw mut context.oy,
        &raw mut context.sx,
        &raw mut context.sy,
    );
    context.ind = options_get_number(
        (*window_pointer).options,
        b"pane-border-indicators\0".as_ptr() as *const ::core::ffi::c_char,
    ) as i32;
}
unsafe extern "C" fn redraw_get_build_cell(
    mut bctx: *mut redraw_build_ctx,
    mut x: u32,
    mut y: u32,
) -> *mut redraw_build_cell {
    return (*bctx)
        .cells
        .offset((y as usize * (*bctx).sx as usize + x as usize) as isize);
}
unsafe extern "C" fn redraw_reset_cell(mut bctx: *mut redraw_build_ctx, mut x: u32, mut y: u32) {
    let mut bc: *mut redraw_build_cell = redraw_get_build_cell(bctx, x, y);
    let mut w: *mut window = (*bctx).w;
    ptr::write_bytes(bc, 0, 1);
    if (*bctx).ox + x < (*w).sx && (*bctx).oy + y < (*w).sy {
        (*bc)
            .data
            .r#type = redraw_span_type::REDRAW_SPAN_EMPTY;
    } else {
        (*bc)
            .data
            .r#type = redraw_span_type::REDRAW_SPAN_OUTSIDE;
    };
}
fn redraw_visible_axis(window_position: i32, window_size: u32, view_offset: u32, view_size: u32) -> Option<u32> {
    if window_position < 0 {
        return None;
    }
    let position = window_position as u32;
    if position > window_size || position < view_offset {
        return None;
    }
    let visible_position = position - view_offset;
    (visible_position < view_size).then_some(visible_position)
}

unsafe extern "C" fn redraw_window_to_scene(
    mut bctx: *mut redraw_build_ctx,
    mut wx: i32,
    mut wy: i32,
    mut x: *mut u32,
    mut y: *mut u32,
) -> i32 {
    let context = &*bctx;
    let window = &*context.w;
    let Some(scene_x) = redraw_visible_axis(wx, window.sx, context.ox, context.sx) else {
        return 0;
    };
    let Some(scene_y) = redraw_visible_axis(wy, window.sy, context.oy, context.sy) else {
        return 0;
    };
    *x = scene_x;
    *y = scene_y;
    1
}
unsafe extern "C" fn redraw_pane_to_scene(
    mut bctx: *mut redraw_build_ctx,
    mut wp: *mut window_pane,
    mut px: i32,
    mut py: i32,
    mut x: *mut u32,
    mut y: *mut u32,
) -> i32 {
    let mut wx: i32 = (*wp).xoff + px;
    let mut wy: i32 = (*wp).yoff + py;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let context = &*bctx;
    let window = &*context.w;
    if window_pane_is_floating(wp) != 0 {
        left = (*wp).xoff - 1;
        right = (*wp).xoff + (*wp).sx as i32;
        top = (*wp).yoff - 1;
        bottom = (*wp).yoff + (*wp).sy as i32;
        if left < 0 && wx < 0 {
            return 0;
        }
        if right > window.sx as i32 && wx >= window.sx as i32 {
            return 0;
        }
        if top < 0 && wy < 0 {
            return 0;
        }
        if bottom > window.sy as i32 && wy >= window.sy as i32 {
            return 0;
        }
    }
    return redraw_window_to_scene(bctx, wx, wy, x, y);
}
unsafe extern "C" fn redraw_get_cell_type(mut mask: i32) -> i32 {
    match mask {
        15 => return CELL_LRUD,
        7 => return CELL_LRU,
        11 => return CELL_LRD,
        3 | REDRAW_BORDER_L | REDRAW_BORDER_R => return CELL_LR,
        13 => return CELL_ULD,
        5 => return CELL_LU,
        9 => return CELL_LD,
        14 => return CELL_URD,
        6 => return CELL_RU,
        10 => return CELL_RD,
        12 | REDRAW_BORDER_U | REDRAW_BORDER_D => return CELL_UD,
        _ => {}
    }
    return CELL_NONE;
}
unsafe extern "C" fn redraw_check_two_pane_colours(mut w: *mut window, mut r#type: *mut layout_type) -> i32 {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut count: u32 = 0;
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        let pane = &*wp;
        let cell = pane.layout_cell();
        if window_pane_is_floating(wp) == 0 && cell.is_some() {
            count += 1;
            let window = &*w;
            let parent = window
                .layout
                .parent(cell.expect("pane layout cell"));
            if count > 2 || parent.is_none() {
                return 0;
            }
            *r#type = window
                .layout
                .kind(parent.expect("layout parent"));
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    return (count == 2) as i32;
}
unsafe extern "C" fn redraw_mark_pane_inside(mut bctx: *mut redraw_build_ctx, mut wp: *mut window_pane) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    py = 0;
    while py < (*wp).sy {
        px = 0;
        while px < (*wp).sx {
            if redraw_pane_to_scene(bctx, wp, px as i32, py as i32, &raw mut x, &raw mut y) != 0 {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = redraw_span_type::REDRAW_SPAN_PANE;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .p
                    .wp = wp;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .p
                    .px = px;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .p
                    .py = py;
            }
            px += 1;
        }
        py += 1;
    }
}
unsafe extern "C" fn redraw_mark_pane_scrollbar(
    mut bctx: *mut redraw_build_ctx,
    mut wp: *mut window_pane,
    mut sb_w: i32,
    mut sb_left: i32,
    mut overlay: i32,
) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    let mut sx: i32 = 0;
    let mut ex: i32 = 0;
    let mut sy: u32 = 0;
    if sb_w == 0 {
        return;
    }
    if overlay != 0 && sb_left != 0 {
        sx = (*wp).xoff;
        ex = sx + sb_w - 1;
    } else if overlay != 0 {
        ex = (*wp).xoff + (*wp).sx as i32 - 1;
        sx = ex - sb_w + 1;
    } else if sb_left != 0 {
        sx = (*wp).xoff - sb_w;
        ex = (*wp).xoff - 1;
    } else {
        sx = (*wp).xoff + (*wp).sx as i32;
        ex = sx + sb_w - 1;
    }
    sy = 0;
    while sy < (*wp).sy {
        wy = (*wp).yoff + sy as i32;
        wx = sx;
        while wx <= ex {
            if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = redraw_span_type::REDRAW_SPAN_SCROLLBAR;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .sb
                    .wp = wp;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .sb
                    .y = sy;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .sb
                    .height = (*wp).sy;
                if sb_left != 0 {
                    (*bc)
                        .data
                        .c2rust_unnamed
                        .sb
                        .flags |= REDRAW_SCROLLBAR_LEFT;
                } else {
                    (*bc)
                        .data
                        .c2rust_unnamed
                        .sb
                        .flags |= REDRAW_SCROLLBAR_RIGHT;
                }
                if overlay != 0 {
                    (*bc)
                        .data
                        .c2rust_unnamed
                        .sb
                        .flags |= REDRAW_SCROLLBAR_OVERLAY;
                }
            }
            wx += 1;
        }
        sy += 1;
    }
}
unsafe extern "C" fn redraw_data_has_pane(mut data: *mut redraw_span_data, mut wp: *mut window_pane) -> i32 {
    if (*data)
        .c2rust_unnamed
        .b
        .top_wp
        == wp
    {
        return 1;
    }
    if (*data)
        .c2rust_unnamed
        .b
        .bottom_wp
        == wp
    {
        return 1;
    }
    if (*data)
        .c2rust_unnamed
        .b
        .left_wp
        == wp
    {
        return 1;
    }
    if (*data)
        .c2rust_unnamed
        .b
        .right_wp
        == wp
    {
        return 1;
    }
    return 0;
}
unsafe extern "C" fn redraw_mark_border_cell(
    mut bctx: *mut redraw_build_ctx,
    mut wx: i32,
    mut wy: i32,
    mut wp: *mut window_pane,
    mut top_owner: i32,
    mut bottom_owner: i32,
    mut mask: i32,
    mut pane_lines_0: pane_lines,
    mut floating: i32,
) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut reset: i32 = 0;
    if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) == 0 {
        return;
    }
    bc = redraw_get_build_cell(bctx, x, y);
    if floating == 0 {
        if (*bc)
            .data
            .r#type
            .0
            == redraw_span_type::REDRAW_SPAN_EMPTY.0
            || (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_OUTSIDE.0
        {
            reset = 1;
        } else if (*bc)
            .data
            .r#type
            .0
            != redraw_span_type::REDRAW_SPAN_BORDER.0
        {
            return;
        }
    } else if (*bc)
        .data
        .r#type
        .0
        != redraw_span_type::REDRAW_SPAN_BORDER.0
        || redraw_data_has_pane(&raw mut (*bc).data, wp) == 0
    {
        reset = 1;
    }
    if reset != 0 {
        ptr::write_bytes(bc, 0, 1);
        (*bc)
            .data
            .r#type = redraw_span_type::REDRAW_SPAN_BORDER;
    }
    if top_owner != 0 {
        (*bc)
            .data
            .c2rust_unnamed
            .b
            .top_wp = wp;
        (*bc)
            .data
            .c2rust_unnamed
            .b
            .top_lines = pane_lines_0;
    }
    if bottom_owner != 0 {
        (*bc)
            .data
            .c2rust_unnamed
            .b
            .bottom_wp = wp;
        (*bc)
            .data
            .c2rust_unnamed
            .b
            .bottom_lines = pane_lines_0;
    }
    if mask & (REDRAW_BORDER_U | REDRAW_BORDER_D) != 0 {
        if wx < (*wp).xoff {
            (*bc)
                .data
                .c2rust_unnamed
                .b
                .right_wp = wp;
            (*bc)
                .data
                .c2rust_unnamed
                .b
                .right_lines = pane_lines_0;
        } else if wx >= (*wp).xoff + (*wp).sx as i32 {
            (*bc)
                .data
                .c2rust_unnamed
                .b
                .left_wp = wp;
            (*bc)
                .data
                .c2rust_unnamed
                .b
                .left_lines = pane_lines_0;
        }
    }
    mask |= (*bc)
        .data
        .c2rust_unnamed
        .b
        .cell_mask;
    (*bc)
        .data
        .c2rust_unnamed
        .b
        .cell_mask = mask;
    (*bc)
        .data
        .c2rust_unnamed
        .b
        .cell_type = redraw_get_cell_type(mask);
}
unsafe extern "C" fn redraw_mark_border_status(
    mut bctx: *mut redraw_build_ctx,
    mut wp: *mut window_pane,
    _left: i32,
    mut right: i32,
    mut top: i32,
    mut bottom: i32,
) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut off: u32 = 0;
    let mut pane_status: i32 = 0;
    let mut wy: i32 = 0;
    let mut sx: i32 = 0;
    let mut ex: i32 = 0;
    let mut wx: i32 = 0;
    let mut cell_type: i32 = 0;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_OFF {
        return;
    }
    if pane_status == PANE_STATUS_TOP {
        wy = top;
    } else {
        wy = bottom;
    }
    sx = (*wp).xoff + 2;
    ex = right - 1;
    if sx > ex {
        return;
    }
    wx = sx;
    while wx <= ex {
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                cell_type = (*bc)
                    .data
                    .c2rust_unnamed
                    .b
                    .cell_type;
                (*bc)
                    .data
                    .r#type = redraw_span_type::REDRAW_SPAN_STATUS;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .st
                    .wp = wp;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .st
                    .offset = off;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .st
                    .cell_type = cell_type;
            }
        }
        wx += 1;
        off += 1;
    }
}
unsafe extern "C" fn redraw_mark_border_arrows(
    mut bctx: *mut redraw_build_ctx,
    mut wp: *mut window_pane,
    mut left: i32,
    mut right: i32,
    mut top: i32,
    mut bottom: i32,
) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    if (*bctx).ind != PANE_BORDER_ARROWS && (*bctx).ind != PANE_BORDER_BOTH {
        return;
    }
    wx = (*wp).xoff + 1;
    if wx >= left && wx <= right {
        wy = top;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .c2rust_unnamed
                    .b
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
        wy = bottom;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .c2rust_unnamed
                    .b
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
    }
    wy = (*wp).yoff + 1;
    if wy >= top && wy <= bottom {
        wx = left;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .c2rust_unnamed
                    .b
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
        wx = right;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .c2rust_unnamed
                    .b
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
    }
}
unsafe extern "C" fn redraw_mark_pane_borders(
    mut bctx: *mut redraw_build_ctx,
    mut wp: *mut window_pane,
    mut sb_w: i32,
    mut sb_left: i32,
) {
    let mut pane_lines_0: pane_lines = window_pane_get_pane_lines(wp);
    let mut pane_status: i32 = 0;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    let mut mark_top: i32 = 0;
    let mut mark_bottom: i32 = 0;
    let mut mark_left: i32 = 0;
    let mut mark_right: i32 = 0;
    let mut mask: i32 = 0;
    let mut floating: i32 = window_pane_is_floating(wp);
    let context = &*bctx;
    let window = &*context.w;
    if floating != 0 && pane_lines_0.0 == pane_lines::PANE_LINES_NONE.0 {
        return;
    }
    pane_status = window_pane_get_pane_status(wp);
    left = (*wp).xoff - 1;
    right = (*wp).xoff + (*wp).sx as i32;
    if sb_w != 0 {
        if sb_left != 0 {
            left -= sb_w;
        } else {
            right += sb_w;
        }
    }
    top = (*wp).yoff - 1;
    bottom = (*wp).yoff + (*wp).sy as i32;
    mark_left = (left >= 0) as i32;
    mark_top = (top >= 0) as i32;
    if floating != 0 {
        mark_right = (right < window.sx as i32) as i32;
        mark_bottom = (bottom < window.sy as i32) as i32;
        if left < 0 {
            left = 0;
        }
        if right >= window.sx as i32 {
            right = window.sx as i32 - 1;
        }
        if top < 0 {
            top = 0;
        }
        if bottom >= window.sy as i32 {
            bottom = window.sy as i32 - 1;
        }
    } else {
        mark_right = (right <= window.sx as i32) as i32;
        mark_bottom = (bottom <= window.sy as i32) as i32;
        if pane_status == PANE_STATUS_TOP && bottom < window.sy as i32 {
            mark_bottom = 0;
        } else if pane_status == PANE_STATUS_BOTTOM {
            mark_top = 0;
        }
    }
    if mark_top != 0 {
        wx = left;
        while wx <= right {
            mask = 0;
            if wx > left {
                mask |= REDRAW_BORDER_L;
            }
            if wx < right {
                mask |= REDRAW_BORDER_R;
            }
            redraw_mark_border_cell(bctx, wx, top, wp, 0, 1, mask, pane_lines_0, floating);
            wx += 1;
        }
    }
    if mark_bottom != 0 {
        wx = left;
        while wx <= right {
            mask = 0;
            if wx > left {
                mask |= REDRAW_BORDER_L;
            }
            if wx < right {
                mask |= REDRAW_BORDER_R;
            }
            redraw_mark_border_cell(bctx, wx, bottom, wp, 1, 0, mask, pane_lines_0, floating);
            wx += 1;
        }
    }
    if mark_left != 0 {
        wy = top;
        while wy <= bottom {
            mask = 0;
            if wy > top {
                mask |= REDRAW_BORDER_U;
            }
            if wy < bottom {
                mask |= REDRAW_BORDER_D;
            }
            redraw_mark_border_cell(bctx, left, wy, wp, 0, 0, mask, pane_lines_0, floating);
            wy += 1;
        }
    }
    if mark_right != 0 {
        wy = top;
        while wy <= bottom {
            mask = 0;
            if wy > top {
                mask |= REDRAW_BORDER_U;
            }
            if wy < bottom {
                mask |= REDRAW_BORDER_D;
            }
            redraw_mark_border_cell(bctx, right, wy, wp, 0, 0, mask, pane_lines_0, floating);
            wy += 1;
        }
    }
    redraw_mark_border_status(bctx, wp, left, right, top, bottom);
    redraw_mark_border_arrows(bctx, wp, left, right, top, bottom);
}
unsafe extern "C" fn redraw_mark_pane(mut bctx: *mut redraw_build_ctx, mut wp: *mut window_pane) {
    let mut sb_w: i32 = 0;
    let mut sb_left: i32 = 0;
    let mut overlay: i32 = 0;
    if window_pane_is_visible(wp) == 0 {
        return;
    }
    if window_pane_scrollbar_visible(wp) != 0 {
        overlay = window_pane_scrollbar_overlay(wp);
        if overlay != 0 {
            sb_w = (*wp)
                .scrollbar_style
                .scrollbar_width()
                + (*wp)
                    .scrollbar_style
                    .scrollbar_pad();
            if sb_w > (*wp).sx as i32 {
                sb_w = (*wp)
                    .scrollbar_style
                    .scrollbar_width();
                if sb_w > (*wp).sx as i32 {
                    sb_w = (*wp).sx as i32;
                }
            }
        } else {
            sb_w = (*wp)
                .scrollbar_style
                .scrollbar_width()
                + (*wp)
                    .scrollbar_style
                    .scrollbar_pad();
        }
    }
    let context = &*bctx;
    let window = &*context.w;
    if sb_w != 0 && window.sb_pos == PANE_SCROLLBARS_LEFT {
        sb_left = 1;
    }
    redraw_mark_pane_inside(bctx, wp);
    redraw_mark_pane_borders(bctx, wp, if overlay != 0 { 0 } else { sb_w }, sb_left);
    redraw_mark_pane_scrollbar(bctx, wp, sb_w, sb_left, overlay);
}
unsafe extern "C" fn redraw_mark_two_pane_colours(mut bctx: *mut redraw_build_ctx) {
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut sd: *mut redraw_span_data = ptr::null_mut();
    let mut r#type: layout_type = layout_type::LAYOUT_LEFTRIGHT;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: u32 = 0;
    let mut wy: u32 = 0;
    if (*bctx).ind != PANE_BORDER_COLOUR && (*bctx).ind != PANE_BORDER_BOTH {
        return;
    }
    if redraw_check_two_pane_colours((*bctx).w, &raw mut r#type) == 0 {
        return;
    }
    let context = &*bctx;
    let window = &*context.w;
    y = 0;
    while y < (*bctx).sy {
        x = 0;
        while x < (*bctx).sx {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                sd = &raw mut (*bc).data;
                wx = (*bctx).ox + x;
                wy = (*bctx).oy + y;
                if r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0
                    && !(*sd)
                        .c2rust_unnamed
                        .b
                        .left_wp
                        .is_null()
                    && !(*sd)
                        .c2rust_unnamed
                        .b
                        .right_wp
                        .is_null()
                {
                    if wy <= window.sy / 2 {
                        (*sd)
                            .c2rust_unnamed
                            .b
                            .style_wp = (*sd)
                            .c2rust_unnamed
                            .b
                            .left_wp;
                    } else {
                        (*sd)
                            .c2rust_unnamed
                            .b
                            .style_wp = (*sd)
                            .c2rust_unnamed
                            .b
                            .right_wp;
                    }
                } else if r#type.0 == layout_type::LAYOUT_TOPBOTTOM.0
                    && !(*sd)
                        .c2rust_unnamed
                        .b
                        .top_wp
                        .is_null()
                    && !(*sd)
                        .c2rust_unnamed
                        .b
                        .bottom_wp
                        .is_null()
                {
                    if wx <= window.sx / 2 {
                        (*sd)
                            .c2rust_unnamed
                            .b
                            .style_wp = (*sd)
                            .c2rust_unnamed
                            .b
                            .top_wp;
                    } else {
                        (*sd)
                            .c2rust_unnamed
                            .b
                            .style_wp = (*sd)
                            .c2rust_unnamed
                            .b
                            .bottom_wp;
                    }
                }
            }
            x += 1;
        }
        y += 1;
    }
}
unsafe extern "C" fn redraw_mark_menu(mut bctx: *mut redraw_build_ctx) {
    let context = &*bctx;
    let window = &*context.w;
    let mut md: *mut menu_data = window.menu;
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if md.is_null() {
        return;
    }
    sx = menu_width(md);
    sy = menu_height(md);
    py = 0;
    while py < sy {
        px = 0;
        while px < sx {
            if redraw_window_to_scene(
                bctx,
                (menu_x(md) + px) as i32,
                (menu_y(md) + py) as i32,
                &raw mut x,
                &raw mut y,
            ) != 0
            {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = redraw_span_type::REDRAW_SPAN_MENU;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .m
                    .md = md;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .m
                    .px = px;
                (*bc)
                    .data
                    .c2rust_unnamed
                    .m
                    .py = py;
            }
            px += 1;
        }
        py += 1;
    }
}
unsafe extern "C" fn redraw_compare_data(mut a: *mut redraw_build_cell, mut b: *mut redraw_build_cell) -> i32 {
    let mut ad: *mut redraw_span_data = &raw mut (*a).data;
    let mut bd: *mut redraw_span_data = &raw mut (*b).data;
    if (*ad)
        .r#type
        .0
        != (*bd)
            .r#type
            .0
    {
        return 0;
    }
    match (*ad).r#type {
        redraw_span_type::REDRAW_SPAN_PANE => {
            if (*ad)
                .c2rust_unnamed
                .p
                .wp
                != (*bd)
                    .c2rust_unnamed
                    .p
                    .wp
                || (*ad)
                    .c2rust_unnamed
                    .p
                    .py
                    != (*bd)
                        .c2rust_unnamed
                        .p
                        .py
                || (*ad)
                    .c2rust_unnamed
                    .p
                    .px
                    + 1
                    != (*bd)
                        .c2rust_unnamed
                        .p
                        .px
            {
                return 0;
            }
            return 1;
        }
        redraw_span_type::REDRAW_SPAN_BORDER => {
            if (*ad)
                .c2rust_unnamed
                .b
                .top_wp
                != (*bd)
                    .c2rust_unnamed
                    .b
                    .top_wp
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .bottom_wp
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .bottom_wp
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .left_wp
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .left_wp
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .right_wp
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .right_wp
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .style_wp
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .style_wp
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .top_lines
                    .0
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .top_lines
                        .0
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .bottom_lines
                    .0
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .bottom_lines
                        .0
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .left_lines
                    .0
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .left_lines
                        .0
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .right_lines
                    .0
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .right_lines
                        .0
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .cell_type
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .cell_type
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .cell_mask
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .cell_mask
                || (*ad)
                    .c2rust_unnamed
                    .b
                    .flags
                    != (*bd)
                        .c2rust_unnamed
                        .b
                        .flags
            {
                return 0;
            }
            if (*ad)
                .c2rust_unnamed
                .b
                .flags
                & REDRAW_BORDER_IS_ARROW
                != 0
            {
                return 0;
            }
            return 1;
        }
        redraw_span_type::REDRAW_SPAN_STATUS => {
            if (*ad)
                .c2rust_unnamed
                .st
                .wp
                != (*bd)
                    .c2rust_unnamed
                    .st
                    .wp
                || (*ad)
                    .c2rust_unnamed
                    .st
                    .offset
                    + 1
                    != (*bd)
                        .c2rust_unnamed
                        .st
                        .offset
                || (*ad)
                    .c2rust_unnamed
                    .st
                    .cell_type
                    != (*bd)
                        .c2rust_unnamed
                        .st
                        .cell_type
            {
                return 0;
            }
            return 1;
        }
        redraw_span_type::REDRAW_SPAN_SCROLLBAR => {
            if (*ad)
                .c2rust_unnamed
                .sb
                .wp
                != (*bd)
                    .c2rust_unnamed
                    .sb
                    .wp
                || (*ad)
                    .c2rust_unnamed
                    .sb
                    .y
                    != (*bd)
                        .c2rust_unnamed
                        .sb
                        .y
                || (*ad)
                    .c2rust_unnamed
                    .sb
                    .height
                    != (*bd)
                        .c2rust_unnamed
                        .sb
                        .height
                || (*ad)
                    .c2rust_unnamed
                    .sb
                    .flags
                    != (*bd)
                        .c2rust_unnamed
                        .sb
                        .flags
            {
                return 0;
            }
            return 1;
        }
        redraw_span_type::REDRAW_SPAN_MENU => {
            if !ptr::addr_eq(
                (*ad)
                    .c2rust_unnamed
                    .m
                    .md,
                (*bd)
                    .c2rust_unnamed
                    .m
                    .md,
            ) || (*ad)
                .c2rust_unnamed
                .m
                .py
                != (*bd)
                    .c2rust_unnamed
                    .m
                    .py
                || (*ad)
                    .c2rust_unnamed
                    .m
                    .px
                    + 1
                    != (*bd)
                        .c2rust_unnamed
                        .m
                        .px
            {
                return 0;
            }
            return 1;
        }
        redraw_span_type::REDRAW_SPAN_OUTSIDE | redraw_span_type::REDRAW_SPAN_EMPTY => {
            return 1;
        }
        _ => {}
    }
    return 0;
}
unsafe fn redraw_build_cells(bctx: *mut redraw_build_ctx) -> Vec<redraw_build_cell> {
    let mut w: *mut window = (*bctx).w;
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let Some(cell_count) = ((*bctx).sx as usize).checked_mul((*bctx).sy as usize) else {
        fatalx(
            b"%s: too many cells\0".as_ptr() as *const ::core::ffi::c_char,
            b"redraw_build_cells\0".as_ptr() as *const ::core::ffi::c_char,
        );
    };
    let mut cells = vec![std::mem::zeroed::<redraw_build_cell>(); cell_count];
    (*bctx).cells = cells.as_mut_ptr();
    y = 0;
    while y < (*bctx).sy {
        x = 0;
        while x < (*bctx).sx {
            redraw_reset_cell(bctx, x, y);
            x += 1;
        }
        y += 1;
    }
    wp = crate::mux::window::window_pane_zlast(w);
    while !wp.is_null() {
        redraw_mark_pane(bctx, wp);
        wp = crate::mux::window::window_pane_zprevious(w, wp);
    }
    redraw_mark_two_pane_colours(bctx);
    redraw_mark_menu(bctx);
    cells
}
unsafe extern "C" fn redraw_make_scene(mut c: *mut client) -> *mut redraw_scene {
    let client = &*c;
    let session = &*client.session;
    let winlink = &*session.current();
    let window_pointer = winlink.window();
    let mut bctx: redraw_build_ctx = redraw_build_ctx {
        c: ptr::null_mut(),
        w: ptr::null_mut(),
        ox: 0,
        oy: 0,
        sx: 0,
        sy: 0,
        ind: 0,
        cells: ptr::null_mut(),
    };
    let mut scene: *mut redraw_scene = ptr::null_mut();
    let mut bc: *mut redraw_build_cell = ptr::null_mut();
    let mut last: *mut redraw_build_cell = ptr::null_mut();
    let mut line: *mut redraw_line = ptr::null_mut();
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut r#type: redraw_span_type = redraw_span_type::REDRAW_SPAN_PANE;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut x0: u32 = 0;
    if (*c).flags & CLIENT_SUSPENDED as u64 != 0 {
        return ptr::null_mut();
    }
    redraw_set_context(c, &mut bctx);
    log_debug(
        b"%s: building @%u scene (%ux%u %u,%u; generation %llu)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*window_pointer)
            .id
            .get(),
        bctx.sx,
        bctx.sy,
        bctx.ox,
        bctx.oy,
        (*window_pointer).redraw_scene_generation as u64,
    );
    let _build_cells = redraw_build_cells(&raw mut bctx);
    scene = xcalloc(1, size_of::<redraw_scene>()) as *mut redraw_scene;
    (*scene).c = c;
    (*scene).w = window_pointer;
    (*scene).lines = xcalloc(bctx.sy as usize, size_of::<redraw_line>()) as *mut redraw_line;
    (*scene).generation = (*window_pointer).redraw_scene_generation;
    (*scene).sx = bctx.sx;
    (*scene).sy = bctx.sy;
    (*scene).ox = bctx.ox;
    (*scene).oy = bctx.oy;
    y = 0;
    while y < bctx.sy {
        line = (*scene)
            .lines
            .offset(y as isize);
        r#type = redraw_span_type(0);
        while r#type.0 < REDRAW_SPAN_TYPES as u32 {
            (*line).spans[r#type.0 as usize].tqh_first = ptr::null_mut();
            (*line).spans[r#type.0 as usize].tqh_last =
                &raw mut (*(&raw mut (*line).spans as *mut redraw_spans).offset(r#type.0 as isize)).tqh_first;
            r#type = redraw_span_type(r#type.0 + 1);
        }
        x = 0;
        while x < bctx.sx {
            x0 = x;
            last = redraw_get_build_cell(&raw mut bctx, x, y);
            x += 1;
            while x < bctx.sx {
                bc = redraw_get_build_cell(&raw mut bctx, x, y);
                if redraw_compare_data(last, bc) == 0 {
                    break;
                }
                last = bc;
                x += 1;
            }
            bc = redraw_get_build_cell(&raw mut bctx, x0, y);
            r#type = (*bc)
                .data
                .r#type;
            span = xcalloc(1, size_of::<redraw_span>()) as *mut redraw_span;
            (*span).x = x0;
            (*span).width = x - x0;
            (*span).data = (*bc).data;
            let span_entry = &mut (*span).entry;
            let line_spans = &mut (*line).spans[r#type.0 as usize];
            span_entry.tqe_next = ptr::null_mut();
            span_entry.tqe_prev = line_spans.tqh_last;
            *line_spans.tqh_last = span;
            line_spans.tqh_last = &raw mut span_entry.tqe_next;
        }
        y += 1;
    }
    log_debug(
        b"%s: finished building @%u scene\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*window_pointer)
            .id
            .get(),
    );
    return scene;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_free_scene(mut scene: *mut redraw_scene) {
    let mut spans: *mut redraw_spans = ptr::null_mut();
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut span1: *mut redraw_span = ptr::null_mut();
    let mut y: u32 = 0;
    let mut r#type: u32 = 0;
    if scene.is_null() {
        return;
    }
    y = 0;
    while y < (*scene).sy {
        r#type = 0;
        while r#type < REDRAW_SPAN_TYPES as u32 {
            let lines = (*scene).lines;
            let line = &mut *lines.offset(y as isize);
            spans = (&raw mut line.spans as *mut redraw_spans).offset(r#type as isize);
            span = (*spans).tqh_first;
            while !span.is_null() && {
                span1 = (*span)
                    .entry
                    .tqe_next;
                true
            } {
                let span_entry = &mut (*span).entry;
                let next_span_pointer = span_entry.tqe_next;
                let previous_span_pointer = span_entry.tqe_prev;
                if !next_span_pointer.is_null() {
                    let next_span = &mut *next_span_pointer;
                    next_span
                        .entry
                        .tqe_prev = previous_span_pointer;
                } else {
                    (*spans).tqh_last = previous_span_pointer;
                }
                *previous_span_pointer = next_span_pointer;
                free(span as *mut ::core::ffi::c_void);
                span = span1;
            }
            r#type += 1;
        }
        y += 1;
    }
    free((*scene).lines as *mut ::core::ffi::c_void);
    free(scene as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_invalidate_scene(mut w: *mut window) {
    // Wraps like C: this generation is a modular invalidation token, not a size.
    (*w).redraw_scene_generation = (*w)
        .redraw_scene_generation
        .wrapping_add(1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_invalidate_all_scenes() {
    let mut w: *mut window = ptr::null_mut();
    w = windows_first();
    while !w.is_null() {
        redraw_invalidate_scene(w);
        w = windows_next(w);
    }
}
unsafe extern "C" fn redraw_get_scene(mut c: *mut client) -> *mut redraw_scene {
    let mut scene: *mut redraw_scene = (*c).redraw_scene;
    let client = &*c;
    let session = &*client.session;
    let winlink = &*session.current();
    let window_pointer = winlink.window();
    let mut reason: *const ::core::ffi::c_char = ptr::null();
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    redraw_get_window_offset(c, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    if scene.is_null() {
        reason = b"missing\0".as_ptr() as *const ::core::ffi::c_char;
    } else if (*scene).w != window_pointer {
        reason = b"window changed\0".as_ptr() as *const ::core::ffi::c_char;
    } else if (*scene).generation != (*window_pointer).redraw_scene_generation {
        reason = b"generation changed\0".as_ptr() as *const ::core::ffi::c_char;
    } else if (*scene).ox != ox || (*scene).oy != oy {
        reason = b"offset changed\0".as_ptr() as *const ::core::ffi::c_char;
    } else if (*scene).sx != sx || (*scene).sy != sy {
        reason = b"size changed\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if !reason.is_null() {
        log_debug(
            b"%s: @%u scene invalid: %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            (*window_pointer)
                .id
                .get(),
            reason,
        );
        redraw_free_scene(scene);
        scene = redraw_make_scene(c);
        (*c).redraw_scene = scene as *mut redraw_scene;
    }
    return scene;
}
unsafe extern "C" fn redraw_draw_pane_span(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut c: *mut client = (*scene).c;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut wp: *mut window_pane = (*span)
        .data
        .c2rust_unnamed
        .p
        .wp;
    let mut s: *mut Screen = (*wp).screen;
    let mut defaults: Cell = Cell::default();
    let mut style_ctx: tty_style_ctx = tty_style_ctx {
        defaults: ptr::null(),
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: ptr::null_mut(),
    };
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    tty_default_colours(&raw mut defaults, wp, &raw mut style_ctx.dim);
    style_ctx.defaults = &raw mut defaults;
    style_ctx.palette = &raw mut (*wp).palette;
    style_ctx.hyperlinks = (*s).hyperlinks_ptr();
    px = (*span)
        .data
        .c2rust_unnamed
        .p
        .px
        + (x - (*span).x);
    py = (*span)
        .data
        .c2rust_unnamed
        .p
        .py;
    tty_draw_line(tty, s, px, py, n, x, y, &raw const style_ctx);
}
unsafe extern "C" fn redraw_get_default_border_style(
    mut dctx: *mut redraw_draw_ctx,
    mut gc: *mut Cell,
    mut pane_lines_0: *mut pane_lines,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut c: *mut client = (*scene).c;
    let mut s: *mut session = (*c).session;
    let scene_state = &*scene;
    let window = &*scene_state.w;
    let mut oo: *mut OptionStore = window.options;
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut dgc: *mut Cell = &raw mut (*dctx).default_gc;
    if !(*dctx).flags & REDRAW_DEFAULT_SET != 0 {
        let session = &*s;
        ft = format_create_defaults(
            (*c).core_handle
                .expect("client missing core handle"),
            ptr::null_mut(),
            c,
            s,
            session.current(),
            ptr::null_mut(),
        );
        memcpy(
            dgc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
        style_add(dgc, oo, b"pane-border-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
        format_free(ft);
        (*dctx).pane_lines = pane_lines(options_get_number(
            oo,
            b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u32);
        (*dctx).flags |= REDRAW_DEFAULT_SET;
    }
    ptr::copy_nonoverlapping(dgc, gc, 1);
    *pane_lines_0 = (*dctx).pane_lines;
}
unsafe extern "C" fn redraw_get_pane_for_border_style(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
) -> *mut window_pane {
    let mut active: *mut window_pane = (*dctx).active;
    if (*span)
        .data
        .r#type
        .0
        != redraw_span_type::REDRAW_SPAN_BORDER.0
    {
        return ptr::null_mut();
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .style_wp
        .is_null()
    {
        return (*span)
            .data
            .c2rust_unnamed
            .b
            .style_wp;
    }
    if !active.is_null() && redraw_data_has_pane(&raw mut (*span).data, active) != 0 {
        return active;
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .top_wp
        .is_null()
    {
        return (*span)
            .data
            .c2rust_unnamed
            .b
            .top_wp;
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .bottom_wp
        .is_null()
    {
        return (*span)
            .data
            .c2rust_unnamed
            .b
            .bottom_wp;
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .left_wp
        .is_null()
    {
        return (*span)
            .data
            .c2rust_unnamed
            .b
            .left_wp;
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .right_wp
        .is_null()
    {
        return (*span)
            .data
            .c2rust_unnamed
            .b
            .right_wp;
    }
    return ptr::null_mut();
}
unsafe extern "C" fn redraw_draw_border_arrow(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut gc: *mut Cell,
) {
    let mut active: *mut window_pane = (*dctx).active;
    let mut ch: ::core::ffi::c_char = 0;
    if (*span)
        .data
        .r#type
        .0
        != redraw_span_type::REDRAW_SPAN_BORDER.0
        || active.is_null()
    {
        return;
    }
    if !(*span)
        .data
        .c2rust_unnamed
        .b
        .flags
        & REDRAW_BORDER_IS_ARROW
        != 0
    {
        return;
    }
    if (*span)
        .data
        .c2rust_unnamed
        .b
        .left_wp
        == active
    {
        ch = ',' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .c2rust_unnamed
        .b
        .right_wp
        == active
    {
        ch = '+' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .c2rust_unnamed
        .b
        .top_wp
        == active
    {
        ch = '-' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .c2rust_unnamed
        .b
        .bottom_wp
        == active
    {
        ch = '.' as ::core::ffi::c_char;
    } else {
        return;
    }
    utf8_set(&raw mut (*gc).character, ch as u8);
    (*gc)
        .attributes
        .insert(CellAttributes::CHARSET);
}
unsafe extern "C" fn redraw_draw_border_span(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut c: *mut client = (*scene).c;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut w: *mut window = (*scene).w;
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut pane_lines_0: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let mut i: u32 = 0;
    let mut cell_type: u32 = 0;
    let mut isolates: i32 = 0;
    if (*span)
        .data
        .r#type
        .0
        != redraw_span_type::REDRAW_SPAN_BORDER.0
    {
        cell_type = CELL_NONE as u32;
    } else {
        wp = redraw_get_pane_for_border_style(dctx, span);
        cell_type = (*span)
            .data
            .c2rust_unnamed
            .b
            .cell_type as u32;
    }
    if wp.is_null() {
        redraw_get_default_border_style(dctx, &raw mut gc, &raw mut pane_lines_0);
        if (*span)
            .data
            .r#type
            .0
            == redraw_span_type::REDRAW_SPAN_OUTSIDE.0
        {
            window_get_fill_cell(w, 0, &raw mut gc);
        } else if (*span)
            .data
            .r#type
            .0
            == redraw_span_type::REDRAW_SPAN_EMPTY.0
        {
            window_get_fill_cell(w, 1, &raw mut gc);
        } else {
            if (*span)
                .data
                .r#type
                .0
                != redraw_span_type::REDRAW_SPAN_BORDER.0
            {
                pane_lines_0 = pane_lines::PANE_LINES_SINGLE;
            }
            window_get_border_cell(ptr::null_mut(), pane_lines_0, cell_type as i32, &raw mut gc);
        }
    } else {
        window_pane_get_border_style(wp, c, &raw mut gc);
        window_pane_get_border_cell(wp, cell_type as i32, &raw mut gc);
    }
    if (*span)
        .data
        .r#type
        .0
        == redraw_span_type::REDRAW_SPAN_BORDER.0
        && !(*dctx)
            .marked
            .is_null()
        && redraw_data_has_pane(&raw mut (*span).data, (*dctx).marked) != 0
    {
        gc.attributes
            .toggle(CellAttributes::REVERSE);
    }
    redraw_draw_border_arrow(dctx, span, &raw mut gc);
    if cell_type == CELL_UD as u32 && (*dctx).flags & REDRAW_ISOLATES != 0 {
        isolates = 1;
    }
    tty_cursor(tty, x, y);
    if isolates != 0 {
        tty_puts(tty, REDRAW_END_ISOLATE.as_ptr());
    }
    i = 0;
    while i < n {
        tty_cell(tty, &raw mut gc, ptr::null());
        i += 1;
    }
    if isolates != 0 {
        tty_puts(tty, REDRAW_START_ISOLATE.as_ptr());
    }
}
unsafe extern "C" fn redraw_draw_status_span(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut c: *mut client = (*scene).c;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut wp: *mut window_pane = (*span)
        .data
        .c2rust_unnamed
        .st
        .wp;
    let mut s: *mut Screen = &raw mut (*wp).status_screen;
    let mut px: u32 = 0;
    let screen = &*s;
    let grid = &*screen.grid;
    let mut sx: u32 = grid.width;
    px = (*span)
        .data
        .c2rust_unnamed
        .st
        .offset
        + (x - (*span).x);
    if px < sx {
        if n > sx - px {
            n = sx - px;
        }
        tty_draw_line(tty, s, px, 0, n, x, y, ptr::null());
    }
}
unsafe extern "C" fn redraw_draw_scrollbar_span(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut wp: *mut window_pane = (*span)
        .data
        .c2rust_unnamed
        .sb
        .wp;
    let mut s: *mut Screen = (*wp).screen;
    let scene_state = &*scene;
    let client = &mut *scene_state.c;
    let mut tty: *mut tty = &raw mut client.tty;
    let mut sb_style: *mut Style = &raw mut (*wp).scrollbar_style;
    let mut gc: Cell = Cell::default();
    let mut slgc: Cell = Cell::default();
    let mut pad_gc: Cell = Cell::default();
    let mut gcp: *mut Cell = ptr::null_mut();
    let mut pct_view: f64 = 0.;
    let mut total_height: u32 = 0;
    let mut slider_h: u32 = 0;
    let mut slider_y: u32 = 0;
    let mut sb_h: u32 = (*span)
        .data
        .c2rust_unnamed
        .sb
        .height;
    let mut sb_y: u32 = (*span)
        .data
        .c2rust_unnamed
        .sb
        .y;
    let mut i: u32 = 0;
    let mut off: u32 = 0;
    let mut sb_w: u32 = 0;
    let mut sb_pad: u32 = 0;
    let mut cm_y: i32 = 0;
    let mut cm_size: i32 = 0;
    if window_pane_mode(wp) == WINDOW_PANE_NO_MODE {
        let screen = &*s;
        let grid = &*screen.grid;
        total_height = grid.height + grid.history_size;
        if total_height == 0 {
            return;
        }
        pct_view = f64::from(sb_h) / f64::from(total_height);
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = sb_h - slider_h;
    } else {
        if (*wp)
            .modes
            .is_empty()
        {
            return;
        }
        if window_copy_get_current_offset(wp, &raw mut cm_y as *mut u32, &raw mut cm_size as *mut u32) == 0 {
            return;
        }
        total_height = cm_size as u32 + sb_h;
        if total_height == 0 {
            return;
        }
        pct_view = f64::from(sb_h) / f64::from(total_height);
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = (f64::from(sb_h + 1) * (f64::from(cm_y) / f64::from(total_height))) as u32;
    }
    if slider_h < 1 {
        slider_h = 1;
    }
    if slider_y >= sb_h {
        slider_y = sb_h - 1;
    }
    (*wp).sb_slider_y = slider_y;
    (*wp).sb_slider_h = slider_h;
    gc = (*sb_style).cell;
    memcpy(
        &raw mut slgc as *mut ::core::ffi::c_void,
        &raw mut gc as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    slgc.foreground = gc.background;
    slgc.background = gc.foreground;
    tty_default_colours(&raw mut pad_gc, wp, ptr::null_mut());
    sb_w = (*sb_style).scrollbar_width() as u32;
    sb_pad = (*sb_style).scrollbar_pad() as u32;
    off = x - (*span).x;
    tty_cursor(tty, x, y);
    i = 0;
    while i < n {
        's_143: {
            if (*span)
                .data
                .c2rust_unnamed
                .sb
                .flags
                & REDRAW_SCROLLBAR_LEFT
                != 0
            {
                if off + i >= sb_w && off + i < sb_w + sb_pad {
                    tty_cell(tty, &raw mut pad_gc, ptr::null());
                    break 's_143;
                }
            } else if off + i < sb_pad {
                tty_cell(tty, &raw mut pad_gc, ptr::null());
                break 's_143;
            }
            if sb_y >= slider_y && sb_y < slider_y + slider_h {
                gcp = &raw mut slgc;
            } else {
                gcp = &raw mut gc;
            }
            tty_cell(tty, gcp, ptr::null());
        }
        i += 1;
    }
}
unsafe extern "C" fn redraw_draw_menu_span(
    mut dctx: *mut redraw_draw_ctx,
    mut span: *mut redraw_span,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let scene_state = &*scene;
    let client = &mut *scene_state.c;
    let mut tty: *mut tty = &raw mut client.tty;
    let mut s: *mut Screen = menu_screen(
        (*span)
            .data
            .c2rust_unnamed
            .m
            .md,
    );
    let mut px: u32 = 0;
    px = (*span)
        .data
        .c2rust_unnamed
        .m
        .px
        + (x - (*span).x);
    tty_draw_line(
        tty,
        s,
        px,
        (*span)
            .data
            .c2rust_unnamed
            .m
            .py,
        n,
        x,
        y,
        ptr::null(),
    );
}
unsafe extern "C" fn redraw_draw_span(mut dctx: *mut redraw_draw_ctx, mut span: *mut redraw_span, mut y: u32) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut data: *mut redraw_span_data = &raw mut (*span).data;
    let mut r#type: redraw_span_type = (*data).r#type;
    let mut c: *mut client = (*scene).c;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut r: *mut visible_ranges = ptr::null_mut();
    let mut rr: *mut visible_range = ptr::null_mut();
    let mut i: u32 = 0;
    let mut x: u32 = 0;
    let mut n: u32 = 0;
    if r#type.0 == redraw_span_type::REDRAW_SPAN_STATUS.0 {
        let span_data = &*data;
        let status_pane = &*span_data
            .c2rust_unnamed
            .st
            .wp;
        if !status_pane
            .flags
            .contains(crate::mux::window::PaneFlags::NEWSTATUS)
        {
            return;
        }
    }
    r = tty_check_overlay_range(tty, (*span).x, y, (*span).width);
    i = 0;
    while i < (*r).used {
        rr = (*r)
            .ranges
            .offset(i as isize);
        if (*rr).nx != 0 {
            x = (*rr).px;
            n = (*rr).nx;
            match (*span)
                .data
                .r#type
            {
                redraw_span_type::REDRAW_SPAN_PANE => {
                    redraw_draw_pane_span(dctx, span, x, y, n);
                }
                redraw_span_type::REDRAW_SPAN_BORDER
                | redraw_span_type::REDRAW_SPAN_EMPTY
                | redraw_span_type::REDRAW_SPAN_OUTSIDE => {
                    redraw_draw_border_span(dctx, span, x, y, n);
                }
                redraw_span_type::REDRAW_SPAN_STATUS => {
                    redraw_draw_status_span(dctx, span, x, y, n);
                }
                redraw_span_type::REDRAW_SPAN_SCROLLBAR => {
                    redraw_draw_scrollbar_span(dctx, span, x, y, n);
                }
                redraw_span_type::REDRAW_SPAN_MENU => {
                    redraw_draw_menu_span(dctx, span, x, y, n);
                }
                _ => {}
            }
        }
        i += 1;
    }
}
unsafe extern "C" fn redraw_draw_pane_lines(
    mut dctx: *mut redraw_draw_ctx,
    mut wp: *mut window_pane,
    mut flags: i32,
) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut line: *mut redraw_line = ptr::null_mut();
    let mut spans: *mut redraw_spans = ptr::null_mut();
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut cy: u32 = 0;
    let mut y: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    top = (*wp).yoff - (*scene).oy as i32;
    if top < 0 {
        top = 0;
    }
    bottom = (*wp).yoff + (*wp).sy as i32 - (*scene).oy as i32;
    if bottom < 0 {
        bottom = 0;
    }
    if bottom > (*scene).sy as i32 {
        bottom = (*scene).sy as i32;
    }
    y = top;
    while y < bottom {
        line = (*scene)
            .lines
            .offset(y as isize);
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y as u32;
        } else {
            cy = y as u32;
        }
        if flags & REDRAW_PANE != 0 {
            spans = (&raw mut (*line).spans as *mut redraw_spans)
                .offset(redraw_span_type::REDRAW_SPAN_PANE.0 as isize);
            span = (*spans).tqh_first;
            while !span.is_null() {
                if (*span)
                    .data
                    .c2rust_unnamed
                    .p
                    .wp
                    == wp
                {
                    redraw_draw_span(dctx, span, cy);
                }
                span = (*span)
                    .entry
                    .tqe_next;
            }
        }
        if flags & REDRAW_PANE_SCROLLBAR != 0 {
            spans = (&raw mut (*line).spans as *mut redraw_spans)
                .offset(redraw_span_type::REDRAW_SPAN_SCROLLBAR.0 as isize);
            span = (*spans).tqh_first;
            while !span.is_null() {
                if (*span)
                    .data
                    .c2rust_unnamed
                    .sb
                    .wp
                    == wp
                {
                    redraw_draw_span(dctx, span, cy);
                }
                span = (*span)
                    .entry
                    .tqe_next;
            }
        }
        y += 1;
    }
}
unsafe extern "C" fn redraw_draw_lines(mut dctx: *mut redraw_draw_ctx, mut flags: i32) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut line: *mut redraw_line = ptr::null_mut();
    let mut spans: *mut redraw_spans = ptr::null_mut();
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut y: u32 = 0;
    let mut cy: u32 = 0;
    let mut r#type: u32 = 0;
    y = 0;
    while y < (*scene).sy {
        line = (*scene)
            .lines
            .offset(y as isize);
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y;
        } else {
            cy = y;
        }
        r#type = 0;
        while r#type < REDRAW_SPAN_TYPES as u32 {
            's_38: {
                if !(flags == REDRAW_ALL) {
                    match r#type {
                        0 => {
                            if !flags & REDRAW_PANE != 0 {
                                break 's_38;
                            }
                        }
                        1 => {
                            if !flags & REDRAW_OUTSIDE != 0 {
                                break 's_38;
                            }
                        }
                        2 => {
                            if !flags & REDRAW_EMPTY != 0 {
                                break 's_38;
                            }
                        }
                        4 => {
                            if !flags & REDRAW_PANE_BORDER != 0 {
                                break 's_38;
                            }
                        }
                        3 => {
                            if !flags & REDRAW_PANE_STATUS != 0 {
                                break 's_38;
                            }
                        }
                        5 => {
                            if !flags & REDRAW_PANE_SCROLLBAR != 0 {
                                break 's_38;
                            }
                        }
                        6 => {
                            if !flags & REDRAW_MENU != 0 {
                                break 's_38;
                            }
                        }
                        _ => {
                            break 's_38;
                        }
                    }
                }
                spans = (&raw mut (*line).spans as *mut redraw_spans).offset(r#type as isize);
                span = (*spans).tqh_first;
                while !span.is_null() {
                    redraw_draw_span(dctx, span, cy);
                    span = (*span)
                        .entry
                        .tqe_next;
                }
            }
            r#type += 1;
        }
        y += 1;
    }
}
unsafe extern "C" fn redraw_draw_menu_lines(mut dctx: *mut redraw_draw_ctx) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut line: *mut redraw_line = ptr::null_mut();
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut y: u32 = 0;
    let mut cy: u32 = 0;
    y = 0;
    while y < (*scene).sy {
        line = (*scene)
            .lines
            .offset(y as isize);
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y;
        } else {
            cy = y;
        }
        span = (*line).spans[redraw_span_type::REDRAW_SPAN_MENU.0 as usize].tqh_first;
        while !span.is_null() {
            redraw_draw_span(dctx, span, cy);
            span = (*span)
                .entry
                .tqe_next;
        }
        y += 1;
    }
}
unsafe extern "C" fn redraw_pane_status_line(
    mut dctx: *mut redraw_draw_ctx,
    mut wp: *mut window_pane,
    mut line: *mut u32,
) -> i32 {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut pane_status: i32 = 0;
    let mut wy: i32 = 0;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_OFF {
        return 0;
    }
    if pane_status == PANE_STATUS_TOP {
        wy = (*wp).yoff - 1;
    } else {
        wy = (*wp).yoff + (*wp).sy as i32;
    }
    if wy < 0 || wy < (*scene).oy as i32 {
        return 0;
    }
    if wy as u32 - (*scene).oy >= (*scene).sy {
        return 0;
    }
    *line = wy as u32 - (*scene).oy;
    return 1;
}
unsafe extern "C" fn redraw_pane_status_width(
    mut dctx: *mut redraw_draw_ctx,
    mut wp: *mut window_pane,
    mut first: *mut *mut redraw_span,
) -> u32 {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut span: *mut redraw_span = ptr::null_mut();
    let mut y: u32 = 0;
    let mut width: u32 = 0;
    let mut end: u32 = 0;
    if redraw_pane_status_line(dctx, wp, &raw mut y) == 0 {
        return 0;
    }
    *first = ptr::null_mut();
    let scene_state = &*scene;
    let line = &*scene_state
        .lines
        .offset(y as isize);
    span = line.spans[redraw_span_type::REDRAW_SPAN_STATUS.0 as usize].tqh_first;
    while !span.is_null() {
        if (*span)
            .data
            .c2rust_unnamed
            .st
            .wp
            == wp
        {
            if (*first).is_null() {
                *first = span;
            }
            end = (*span)
                .data
                .c2rust_unnamed
                .st
                .offset
                + (*span).width;
            if end > width {
                width = end;
            }
        }
        span = (*span)
            .entry
            .tqe_next;
    }
    return width;
}
unsafe extern "C" fn redraw_set_draw_context(mut dctx: *mut redraw_draw_ctx, mut scene: *mut redraw_scene) {
    let mut c: *mut client = (*scene).c;
    let mut s: *mut session = (*c).session;
    let mut oo: *mut OptionStore = (*s).options;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut lines: u32 = 0;
    ptr::write_bytes(dctx, 0, 1);
    (*dctx).scene = scene;
    let marked = marked_pane_state().pane();
    let session = &*s;
    if server_is_marked(s, session.current(), marked) != 0 {
        (*dctx).marked = marked;
    }
    let winlink = &*session.current();
    let window = &*winlink.window();
    (*dctx).active = window.active();
    lines = status_line_size(c);
    if options_get_number(oo, b"status-position\0".as_ptr() as *const ::core::ffi::c_char) == 0 {
        (*dctx).flags |= REDRAW_STATUS_TOP;
    }
    (*dctx).status_lines = lines;
    if (*c).flags & CLIENT_UTF8 as u64 != 0
        && tty_term_has((*tty).term, crate::terminal::tty::tty_code_code::TTYC_BIDI) != 0
    {
        (*dctx).flags |= REDRAW_ISOLATES;
    }
}
unsafe extern "C" fn redraw_draw_pane_prompt(mut dctx: *mut redraw_draw_ctx, mut wp: *mut window_pane) {
    let mut scene: *mut redraw_scene = (*dctx).scene;
    let mut c: *mut client = (*scene).c;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut screen: Screen = Screen::default();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ptr::null_mut(),
        cursor_x: ptr::null_mut(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    let mut ox: i32 = (*scene).ox as i32;
    let mut oy: i32 = (*scene).oy as i32;
    let mut sx: i32 = (*scene).sx as i32;
    let mut sy: i32 = (*scene).sy as i32;
    let mut line: i32 = 0;
    let mut cy: i32 = 0;
    let mut px: i32 = 0;
    let mut offset: i32 = 0;
    let mut width: i32 = 0;
    let mut wy: i32 = 0;
    if (*wp)
        .prompt
        .is_none()
        || (*wp).sx == 0
        || (*wp).sy == 0
    {
        return;
    }
    if !(*dctx).flags & REDRAW_STATUS_TOP != 0 {
        wy = (*wp).yoff + (*wp).sy as i32 - 1;
    } else {
        wy = (*wp).yoff;
    }
    if wy < oy || wy >= oy + sy {
        return;
    }
    line = wy - oy;
    if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
        cy = (*dctx).status_lines as i32 + line;
    } else {
        cy = line;
    }
    if (*wp).xoff + (*wp).sx as i32 <= ox || (*wp).xoff >= ox + sx {
        return;
    }
    if (*wp).xoff < ox {
        offset = ox - (*wp).xoff;
        px = 0;
    } else {
        offset = 0;
        px = (*wp).xoff - ox;
    }
    width = (*wp).sx as i32 - offset;
    if px + width > sx {
        width = sx - px;
    }
    screen_init(&raw mut screen, (*wp).sx, 1, 0);
    ctx = ScreenWriter::start(&raw mut screen);
    pdd.ctx = &raw mut ctx;
    pdd.cursor_x = &raw mut (*wp).prompt_cx;
    pdd.area_x = 0;
    pdd.area_width = (*wp).sx;
    pdd.prompt_line = 0;
    prompt_draw((*wp).prompt_ptr(), &raw mut pdd);
    ctx.finish();
    tty_draw_line(tty, &raw mut screen, 0, offset as u32, width as u32, px as u32, cy as u32, ptr::null());
    screen_free(&raw mut screen);
}
unsafe extern "C" fn redraw_draw(mut c: *mut client, mut wp: *mut window_pane, mut flags: i32) {
    let mut dctx: redraw_draw_ctx = redraw_draw_ctx {
        scene: ptr::null_mut(),
        active: ptr::null_mut(),
        marked: ptr::null_mut(),
        status_lines: 0,
        pane_lines: pane_lines::PANE_LINES_SINGLE,
        default_gc: Cell::ZEROED,
        flags: 0,
    };
    let client = &*c;
    let session_pointer = client.session;
    let session = &*session_pointer;
    let winlink = &*session.current();
    let window_pointer = winlink.window();
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut sl: *mut Screen = ptr::null_mut();
    let mut scene: *mut redraw_scene = ptr::null_mut();
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let mut width: u32 = 0;
    let mut i: u32 = 0;
    let mut y: u32 = 0;
    let mut lines: u32 = 0;
    let mut j: u32 = 0;
    let mut first: *mut redraw_span = ptr::null_mut();
    let mut r: *mut visible_ranges = ptr::null_mut();
    let mut rr: *mut visible_range = ptr::null_mut();
    let mut redraw: i32 = 0;
    if (*c).flags & CLIENT_SUSPENDED as u64 != 0 {
        return;
    }
    if flags & REDRAW_STATUS != 0 {
        if (*c)
            .message_string
            .is_some()
        {
            redraw = status_message_redraw(c);
        } else if !(*c)
            .prompt
            .is_null()
        {
            redraw = status_prompt_redraw(c);
        } else {
            redraw = status_redraw(c);
        }
        if redraw == 0 && !(flags == REDRAW_ALL) {
            flags &= !REDRAW_STATUS;
            if flags == 0 {
                return;
            }
        }
    }
    if log_get_level() != 0 {
        let redraw_flags = redraw_flags_to_string(flags);
        log_debug(
            b"%s: starting @%u redraw (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            (*window_pointer)
                .id
                .get(),
            redraw_flags.as_ptr(),
        );
    }
    scene = redraw_get_scene(c);
    if scene.is_null() {
        return;
    }
    redraw_set_draw_context(&raw mut dctx, scene);
    if !(*window_pointer)
        .menu
        .is_null()
    {
        menu_update((*window_pointer).menu);
    }
    if flags & (REDRAW_PANE_BORDER | REDRAW_PANE_STATUS) != 0 {
        r#loop = crate::mux::window::window_pane_first((*scene).w);
        while !r#loop.is_null() {
            (*r#loop).border_gc_set = 0;
            (*r#loop).active_border_gc_set = 0;
            r#loop = crate::mux::window::window_pane_next((*scene).w, r#loop);
        }
    }
    if flags & REDRAW_PANE_STATUS != 0 {
        redraw = 0;
        r#loop = crate::mux::window::window_pane_first((*scene).w);
        while !r#loop.is_null() {
            if flags == REDRAW_ALL {
                (*r#loop)
                    .flags
                    .insert(crate::mux::window::PaneFlags::NEWSTATUS);
            } else {
                (*r#loop)
                    .flags
                    .remove(crate::mux::window::PaneFlags::NEWSTATUS);
            }
            width = redraw_pane_status_width(&raw mut dctx, r#loop, &raw mut first);
            if width != 0 {
                if window_make_pane_status(r#loop, c, width, first) != 0 {
                    (*r#loop)
                        .flags
                        .insert(crate::mux::window::PaneFlags::NEWSTATUS);
                    redraw = 1;
                }
            }
            r#loop = crate::mux::window::window_pane_next((*scene).w, r#loop);
        }
        if redraw == 0 && !(flags == REDRAW_ALL) {
            flags &= !REDRAW_PANE_STATUS;
            if flags == 0 {
                return;
            }
        }
    }
    if flags & REDRAW_PANE != 0 {
        if !wp.is_null() {
            if (*wp)
                .base
                .mode
                .contains(ScreenMode::SYNC)
            {
                screen_write_stop_sync(wp);
            }
            screen_write_clear_dirty(wp);
        } else {
            r#loop = crate::mux::window::window_pane_first((*scene).w);
            while !r#loop.is_null() {
                if window_pane_is_visible(r#loop) != 0 {
                    if (*r#loop)
                        .base
                        .mode
                        .contains(ScreenMode::SYNC)
                    {
                        screen_write_stop_sync(r#loop);
                    }
                    screen_write_clear_dirty(r#loop);
                }
                r#loop = crate::mux::window::window_pane_next((*scene).w, r#loop);
            }
        }
    }
    tty_sync_start(tty);
    tty_update_mode(
        tty,
        (*tty)
            .mode
            .difference(ScreenMode::CURSOR_MODES),
        ptr::null_mut(),
    );
    if !wp.is_null() {
        redraw_draw_pane_lines(&raw mut dctx, wp, flags);
    } else {
        redraw_draw_lines(&raw mut dctx, flags);
    }
    if flags & REDRAW_PANE != 0 {
        if !wp.is_null() {
            redraw_draw_pane_prompt(&raw mut dctx, wp);
        } else {
            r#loop = crate::mux::window::window_pane_first((*scene).w);
            while !r#loop.is_null() {
                if window_pane_is_visible(r#loop) != 0 {
                    redraw_draw_pane_prompt(&raw mut dctx, r#loop);
                }
                r#loop = crate::mux::window::window_pane_next((*scene).w, r#loop);
            }
        }
    }
    if !(*window_pointer)
        .menu
        .is_null()
        && flags & REDRAW_MENU != 0
    {
        redraw_draw_menu_lines(&raw mut dctx);
    }
    if flags & REDRAW_STATUS != 0 {
        lines = dctx.status_lines;
        if (*c)
            .message_string
            .is_some()
            || !(*c)
                .prompt
                .is_null()
        {
            lines = if lines == 0 { 1 } else { lines };
        }
        if dctx.flags & REDRAW_STATUS_TOP != 0 {
            y = 0;
        } else {
            // Terminal size replies may put the status area below a zero-height tty.
            y = (*tty)
                .height
                .wrapping_sub(lines);
        }
        sl = (*c)
            .status
            .active;
        i = 0;
        while i < lines {
            // The bottom status row can wrap into the top when the reported tty is too short.
            r = tty_check_overlay_range(tty, 0, y.wrapping_add(i), (*tty).width);
            j = 0;
            while j < (*r).used {
                rr = (*r)
                    .ranges
                    .offset(j as isize);
                if (*rr).nx != 0 {
                    tty_draw_line(tty, sl, (*rr).px, i, (*rr).nx, (*rr).px, y.wrapping_add(i), ptr::null());
                }
                j += 1;
            }
            i += 1;
        }
    }
    if (*c)
        .overlay_draw
        .is_some()
        && flags & REDRAW_OVERLAY != 0
    {
        (*c).overlay_draw
            .expect("non-null function pointer")(c, (*c).overlay_data);
    }
    tty_reset(tty);
    log_debug(b"%s: finished @%u redraw\0".as_ptr() as *const ::core::ffi::c_char, (*c).name, {
        let scene_state = &*scene;
        let window = &*scene_state.w;
        window
            .id
            .get()
    });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_get_status_border_cell_type(
    mut spanp: *mut *mut redraw_span,
    mut x: u32,
) -> i32 {
    let mut span: *mut redraw_span = *spanp;
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    if span.is_null()
        || (*span)
            .data
            .r#type
            .0
            != redraw_span_type::REDRAW_SPAN_STATUS.0
    {
        return CELL_LR;
    }
    wp = (*span)
        .data
        .c2rust_unnamed
        .st
        .wp;
    while !span.is_null() {
        if (*span)
            .data
            .r#type
            .0
            == redraw_span_type::REDRAW_SPAN_STATUS.0
        {
            if (*span)
                .data
                .c2rust_unnamed
                .st
                .wp
                == wp
            {
                start = (*span)
                    .data
                    .c2rust_unnamed
                    .st
                    .offset;
                end = start + (*span).width;
                if x >= start && x < end {
                    *spanp = span;
                    return (*span)
                        .data
                        .c2rust_unnamed
                        .st
                        .cell_type;
                }
                if start > x {
                    *spanp = span;
                    break;
                }
            }
        }
        span = (*span)
            .entry
            .tqe_next;
    }
    if span.is_null() {
        *spanp = ptr::null_mut();
    }
    return CELL_LR;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_screen(mut c: *mut client) {
    let mut flags: i32 = 0;
    if (*c).flags & CLIENT_REDRAWWINDOW as u64 != 0 {
        if (*c).flags & CLIENT_REDRAWOVERLAY as u64 != 0 {
            redraw_draw(c, ptr::null_mut(), REDRAW_ALL);
        } else {
            redraw_draw(c, ptr::null_mut(), REDRAW_ALL & !REDRAW_OVERLAY);
        }
    } else {
        if (*c).flags & CLIENT_REDRAWBORDERS as u64 != 0 {
            flags |= REDRAW_PANE_BORDER | REDRAW_PANE_STATUS;
        }
        if (*c).flags & CLIENT_REDRAWSTATUS as u64 != 0 {
            flags |= REDRAW_STATUS | REDRAW_PANE_STATUS;
        }
        if (*c).flags & CLIENT_REDRAWOVERLAY as u64 != 0 {
            flags |= REDRAW_OVERLAY;
        }
        if (*c).flags & CLIENT_REDRAWMENU as u64 != 0 {
            flags |= REDRAW_MENU;
        }
        let client = &*c;
        let session = &*client.session;
        let winlink = &*session.current();
        let window = &*winlink.window();
        if !window
            .menu
            .is_null()
        {
            flags |= REDRAW_MENU;
        }
        if flags != 0 {
            redraw_draw(c, ptr::null_mut(), flags);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_pane(mut c: *mut client, mut wp: *mut window_pane) {
    redraw_draw(c, wp, REDRAW_PANE | REDRAW_PANE_SCROLLBAR);
    let client = &*c;
    let session = &*client.session;
    let winlink = &*session.current();
    let window = &*winlink.window();
    if !window
        .menu
        .is_null()
    {
        redraw_draw(c, ptr::null_mut(), REDRAW_MENU);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redraw_pane_scrollbar(mut c: *mut client, mut wp: *mut window_pane) {
    redraw_draw(c, wp, REDRAW_PANE_SCROLLBAR);
}

#[cfg(test)]
mod tests {
    use super::redraw_visible_axis;

    #[test]
    fn border_left_of_window_and_scrolled_off_client_is_not_drawn() {
        assert_eq!(redraw_visible_axis(-1, 80, 0, 20), None);
        assert_eq!(redraw_visible_axis(0, 80, 5, 20), None);
        assert_eq!(redraw_visible_axis(5, 80, 5, 20), Some(0));
        assert_eq!(redraw_visible_axis(25, 80, 5, 20), None);
    }
}
