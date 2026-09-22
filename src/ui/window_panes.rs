use crate::app::core::CoreHandle;
pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::screen_write_puts;

pub use crate::command::arguments::args;
use crate::command::arguments::args_make_commands_prepare;
pub use crate::command::cmd::cmd;
pub use crate::command::cmd_queue::cmd_list;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_error_fmt, cmdq_get_cmd, cmdq_get_command, cmdq_get_error, cmdq_get_source,
    cmdq_get_target,
};
pub use crate::config::options::options;
use crate::format::draw::{format_draw, style_ranges};
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free, format_single};
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;
pub use crate::mux::window::{layout_cell, layout_type};
pub use crate::mux::window::{
    window, window_mode, window_mode_entry, window_pane, window_panes_zindex, winlink, winlinks,
};
use crate::mux::window::{window_find_by_id, window_pane_find_by_id};
use crate::mux::{PaneId, SessionId, WindowId};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
use crate::terminal::style::style_apply;

pub use crate::terminal::screen_write::screen_write_citem;

pub use crate::command::cmd_queue::cmdq_state;

pub use crate::command::arguments::args_command_state;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_make_commands(
        _: *mut args_command_state,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut cmd_list;
    unsafe fn args_make_commands_free(_: *mut args_command_state);
    unsafe fn args_strtonum(
        _: *mut args,
        _: u_char,
        _: ::core::ffi::c_longlong,
        _: ::core::ffi::c_longlong,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_list_free(_: *mut cmd_list);
    unsafe fn cmd_mouse_at(
        _: *mut window_pane,
        _: *mut mouse_event,
        _: *mut u_int,
        _: *mut u_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn server_unzoom_window(_: *mut window);
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_putc(_: *mut screen_write_ctx, _: *const grid_cell, _: u_char);
    unsafe fn screen_write_fast_copy(
        _: *mut screen_write_ctx,
        _: *mut screen,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
    );
    unsafe fn screen_write_preview(_: *mut screen_write_ctx, _: *mut screen, _: u_int, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_clearscreen(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_write_cell(_: *mut screen_write_ctx, _: *const grid_cell);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn screen_resize(_: *mut screen, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn window_zoom(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_unzoom(_: *mut window, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_at_index(_: *mut window, _: u_int) -> *mut window_pane;
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
    unsafe fn window_pane_is_visible(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_get_pane_status(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn layout_add_horizontal_border(
        _: *mut layout_cell,
        _: *mut layout_cell,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    static window_clock_table: [[[::core::ffi::c_char; 5]; 5]; 14];
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
use crate::platform::libc_bindings::{free, memcpy};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, u_short};
use std::time::Duration;
use tokio::time::Instant;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes_modedata {
    pub wp: *mut window_pane,
    pub session: *mut session,
    pub source_session: u_int,
    pub source_window: u_int,
    pub screen: screen,
    pub preview: *mut screen,
    /// `DisplayPanes` is the display-panes mode timeout which resets this mode.
    pub timer_deadline_order: Option<DeadlineDispatchOrder>,
    pub state: *mut args_command_state,
    pub delay: u_int,
    pub ignore_keys: ::core::ffi::c_int,
    pub zoomed: ::core::ffi::c_int,
    pub areas: *mut window_panes_area,
    pub areas_size: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes_area {
    pub id: u_int,
    pub x: u_int,
    pub y: u_int,
    pub sx: u_int,
    pub sy: u_int,
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CELL_UD: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CELL_LR: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const CELL_RD: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const CELL_LD: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const CELL_RU: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const CELL_LU: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const CELL_LRD: ::core::ffi::c_int = 7 as ::core::ffi::c_int;
pub const CELL_LRU: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const CELL_URD: ::core::ffi::c_int = 9 as ::core::ffi::c_int;
pub const CELL_ULD: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const CELL_LRUD: ::core::ffi::c_int = 11 as ::core::ffi::c_int;
pub const CELL_NONE: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const CELL_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" xqlkmjwvtun~\0") };
pub const WINDOW_MODE_HIDE_PANE_STATUS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_MODE_NO_STACK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_MODE_FILL_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINDOW_MODE_HIDE_SCROLLBARS: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut window_panes_mode: window_mode = window_mode {
    name: b"panes-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: ::core::ptr::null::<::core::ffi::c_char>(),
    flags: WINDOW_MODE_HIDE_PANE_STATUS
        | WINDOW_MODE_NO_STACK
        | WINDOW_MODE_FILL_WINDOW
        | WINDOW_MODE_HIDE_SCROLLBARS,
    init: Some(
        window_panes_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_panes_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_panes_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: None,
    style_changed: None,
    key: Some(
        window_panes_key
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut client,
                *mut session,
                *mut winlink,
                key_code,
                *mut mouse_event,
            ) -> (),
    ),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};
pub const WINDOW_PANES_BORDER_L: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_PANES_BORDER_R: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_PANES_BORDER_U: ::core::ffi::c_int = 4;
pub const WINDOW_PANES_BORDER_D: ::core::ffi::c_int = 8;
unsafe extern "C" fn window_panes_get_source(
    mut data: *mut window_panes_modedata,
    mut sp: *mut *mut session,
    mut wlp: *mut *mut winlink,
    mut wp: *mut *mut window,
) -> ::core::ffi::c_int {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    w = window_find_by_id(WindowId::new((*data).source_window));
    if w.is_null() {
        return 0 as ::core::ffi::c_int;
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
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_set_preview(mut data: *mut window_panes_modedata) {
    let mut wp: *mut window_pane = (*data).wp;
    let mut src: *mut screen = &raw mut (*wp).base;
    let mut dst: *mut screen = ::core::ptr::null_mut::<screen>();
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut sx: u_int = (*(*src).grid).sx;
    let mut sy: u_int = (*(*src).grid).sy;
    dst = xmalloc(::core::mem::size_of::<screen>()) as *mut screen;
    (*data).preview = dst;
    screen_init(dst, sx, sy, 0 as u_int);
    screen_write_start(&raw mut ctx, dst);
    screen_write_fast_copy(&raw mut ctx, src, 0 as u_int, (*(*src).grid).hsize, sx, sy);
    screen_write_stop(&raw mut ctx);
    (*dst).mode = (*src).mode;
    (*dst).cx = (*src).cx;
    (*dst).cy = (*src).cy;
}
unsafe extern "C" fn window_panes_free_areas(mut data: *mut window_panes_modedata) {
    free((*data).areas as *mut ::core::ffi::c_void);
    (*data).areas = ::core::ptr::null_mut::<window_panes_area>();
    (*data).areas_size = 0 as u_int;
}
unsafe extern "C" fn window_panes_add_area(
    mut data: *mut window_panes_modedata,
    mut wp: *mut window_pane,
    mut x: u_int,
    mut y: u_int,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut area: *mut window_panes_area = ::core::ptr::null_mut::<window_panes_area>();
    (*data).areas = xreallocarray(
        (*data).areas as *mut ::core::ffi::c_void,
        (*data).areas_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<window_panes_area>(),
    ) as *mut window_panes_area;
    let c2rust_fresh0 = (*data).areas_size;
    (*data).areas_size = (*data).areas_size.wrapping_add(1);
    area = (*data).areas.offset(c2rust_fresh0 as isize);
    (*area).id = (*wp).id.get();
    (*area).x = x;
    (*area).y = y;
    (*area).sx = sx;
    (*area).sy = sy;
}
unsafe extern "C" fn window_panes_pane_floating(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut lc: *mut layout_cell = (*wp).saved_layout_cell;
    if lc.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
    }
    if lc.is_null() || !(*lc).flags & LAYOUT_CELL_FLOATING != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_pane_visible(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    if !(*wp).saved_layout_cell.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    return window_pane_is_visible(wp);
}
unsafe extern "C" fn window_panes_get_geometry(
    mut wp: *mut window_pane,
    mut root: *mut layout_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
    mut xp: *mut u_int,
    mut yp: *mut u_int,
    mut sxp: *mut u_int,
    mut syp: *mut u_int,
) -> ::core::ffi::c_int {
    let mut lc: *mut layout_cell = (*wp).saved_layout_cell;
    let mut status: ::core::ffi::c_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut x2: u_int = 0;
    let mut y2: u_int = 0;
    if lc.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
    }
    if lc.is_null()
        || osx == 0 as u_int
        || osy == 0 as u_int
        || dsx == 0 as u_int
        || dsy == 0 as u_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if osx <= dsx && osy <= dsy {
        x = (*lc).g.xoff as u_int;
        y = (*lc).g.yoff as u_int;
        x2 = x.wrapping_add((*lc).g.sx);
        y2 = y.wrapping_add((*lc).g.sy);
    } else {
        x = ((*lc).g.xoff as u_int).wrapping_mul(dsx).wrapping_div(osx);
        y = ((*lc).g.yoff as u_int).wrapping_mul(dsy).wrapping_div(osy);
        x2 = ((*lc).g.xoff as u_int)
            .wrapping_add((*lc).g.sx)
            .wrapping_mul(dsx)
            .wrapping_div(osx);
        y2 = ((*lc).g.yoff as u_int)
            .wrapping_add((*lc).g.sy)
            .wrapping_mul(dsy)
            .wrapping_div(osy);
    }
    if x >= dsx || y >= dsy {
        return 0 as ::core::ffi::c_int;
    }
    if x2 <= x {
        x2 = x.wrapping_add(1 as u_int);
    }
    if y2 <= y {
        y2 = y.wrapping_add(1 as u_int);
    }
    if x2 > dsx {
        x2 = dsx;
    }
    if y2 > dsy {
        y2 = dsy;
    }
    sx = x2.wrapping_sub(x);
    sy = y2.wrapping_sub(y);
    if sx == 0 as u_int || sy == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    status = window_get_pane_status((*wp).window);
    if layout_add_horizontal_border(root, lc, status) != 0 && sy > 1 as u_int {
        if status == PANE_STATUS_TOP {
            y = y.wrapping_add(1);
        }
        sy = sy.wrapping_sub(1);
    }
    *xp = x;
    *yp = y;
    *sxp = sx;
    *syp = sy;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_get_border_cell(
    mut data: *mut window_panes_modedata,
    mut gc: *mut grid_cell,
) {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut wp: *mut window_pane = (*data).wp;
    let mut s: *mut session = (*data).session;
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    ft = format_create_defaults(
        (*wp).model.expect("display-panes pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        s,
        (*s).curw,
        wp,
    );
    style_apply(
        gc,
        (*(*wp).window).options,
        b"display-panes-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    format_free(ft);
}
unsafe extern "C" fn window_panes_map_x(
    mut x: u_int,
    mut osx: u_int,
    mut dsx: u_int,
) -> ::core::ffi::c_int {
    if osx <= dsx {
        return x as ::core::ffi::c_int;
    }
    return x.wrapping_mul(dsx).wrapping_div(osx) as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_map_y(
    mut y: u_int,
    mut osy: u_int,
    mut dsy: u_int,
) -> ::core::ffi::c_int {
    if osy <= dsy {
        return y as ::core::ffi::c_int;
    }
    return y.wrapping_mul(dsy).wrapping_div(osy) as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_next_tiled_cell(mut lc: *mut layout_cell) -> *mut layout_cell {
    let mut next: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    next = (*lc).entry.tqe_next;
    while !next.is_null() {
        if !(*next).flags & LAYOUT_CELL_FLOATING != 0 {
            return next;
        }
        next = (*next).entry.tqe_next;
    }
    return ::core::ptr::null_mut::<layout_cell>();
}
unsafe extern "C" fn window_panes_mark_border(
    mut map: *mut u_char,
    mut dsx: u_int,
    mut dsy: u_int,
    mut x: u_int,
    mut y: u_int,
    mut mask: u_char,
) {
    if x < dsx && y < dsy {
        *map.offset(y.wrapping_mul(dsx).wrapping_add(x) as isize) =
            (*map.offset(y.wrapping_mul(dsx).wrapping_add(x) as isize) as ::core::ffi::c_int
                | mask as ::core::ffi::c_int) as u_char;
    }
}
unsafe extern "C" fn window_panes_mark_vline(
    mut map: *mut u_char,
    mut dsx: u_int,
    mut dsy: u_int,
    mut x: ::core::ffi::c_int,
    mut y: ::core::ffi::c_int,
    mut y2: ::core::ffi::c_int,
) {
    let mut mask: u_char = 0;
    let mut yy: ::core::ffi::c_int = 0;
    if x < 0 as ::core::ffi::c_int || x as u_int >= dsx || y2 <= y {
        return;
    }
    if y < 0 as ::core::ffi::c_int {
        y = 0 as ::core::ffi::c_int;
    }
    if y2 as u_int > dsy {
        y2 = dsy as ::core::ffi::c_int;
    }
    yy = y;
    while yy < y2 {
        mask = 0 as u_char;
        if yy > y {
            mask = (mask as ::core::ffi::c_int | WINDOW_PANES_BORDER_U) as u_char;
        }
        if (yy + 1 as ::core::ffi::c_int) < y2 {
            mask = (mask as ::core::ffi::c_int | WINDOW_PANES_BORDER_D) as u_char;
        }
        if mask as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            mask = (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D) as u_char;
        }
        window_panes_mark_border(map, dsx, dsy, x as u_int, yy as u_int, mask);
        yy += 1;
    }
}
unsafe extern "C" fn window_panes_mark_hline(
    mut map: *mut u_char,
    mut dsx: u_int,
    mut dsy: u_int,
    mut x: ::core::ffi::c_int,
    mut x2: ::core::ffi::c_int,
    mut y: ::core::ffi::c_int,
) {
    let mut mask: u_char = 0;
    let mut xx: ::core::ffi::c_int = 0;
    if y < 0 as ::core::ffi::c_int || y as u_int >= dsy || x2 <= x {
        return;
    }
    if x < 0 as ::core::ffi::c_int {
        x = 0 as ::core::ffi::c_int;
    }
    if x2 as u_int > dsx {
        x2 = dsx as ::core::ffi::c_int;
    }
    xx = x;
    while xx < x2 {
        mask = 0 as u_char;
        if xx > x {
            mask = (mask as ::core::ffi::c_int | WINDOW_PANES_BORDER_L) as u_char;
        }
        if (xx + 1 as ::core::ffi::c_int) < x2 {
            mask = (mask as ::core::ffi::c_int | WINDOW_PANES_BORDER_R) as u_char;
        }
        if mask as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            mask = (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R) as u_char;
        }
        window_panes_mark_border(map, dsx, dsy, xx as u_int, y as u_int, mask);
        xx += 1;
    }
}
unsafe extern "C" fn window_panes_mark_borders_cell(
    mut map: *mut u_char,
    mut lc: *mut layout_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcnext: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    if (*lc).r#type.0 == layout_type::LAYOUT_WINDOWPANE.0 {
        return;
    }
    lcchild = (*lc).cells.tqh_first as *mut layout_cell;
    while !lcchild.is_null() {
        window_panes_mark_borders_cell(map, lcchild, osx, osy, dsx, dsy);
        if (*lcchild).flags & LAYOUT_CELL_FLOATING == 0 {
            lcnext = window_panes_next_tiled_cell(lcchild);
            if !lcnext.is_null() {
                if (*lc).r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0 {
                    x = window_panes_map_x(
                        ((*lcchild).g.xoff as u_int).wrapping_add((*lcchild).g.sx),
                        osx,
                        dsx,
                    );
                    y = window_panes_map_y((*lc).g.yoff as u_int, osy, dsy);
                    y2 = window_panes_map_y(
                        ((*lc).g.yoff as u_int).wrapping_add((*lc).g.sy),
                        osy,
                        dsy,
                    );
                    window_panes_mark_vline(map, dsx, dsy, x, y, y2);
                } else {
                    x = window_panes_map_x((*lc).g.xoff as u_int, osx, dsx);
                    x2 = window_panes_map_x(
                        ((*lc).g.xoff as u_int).wrapping_add((*lc).g.sx),
                        osx,
                        dsx,
                    );
                    y = window_panes_map_y(
                        ((*lcchild).g.yoff as u_int).wrapping_add((*lcchild).g.sy),
                        osy,
                        dsy,
                    );
                    window_panes_mark_hline(map, dsx, dsy, x, x2, y);
                }
            }
        }
        lcchild = (*lcchild).entry.tqe_next;
    }
}
unsafe extern "C" fn window_panes_mark_pane_status_borders(
    mut map: *mut u_char,
    mut w: *mut window,
    mut root: *mut layout_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut status: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    status = window_get_pane_status(w);
    if status != PANE_STATUS_TOP && status != PANE_STATUS_BOTTOM {
        return;
    }
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if window_panes_pane_visible(wp) != 0 {
            lc = (*wp).saved_layout_cell as *mut layout_cell;
            if lc.is_null() {
                lc = (*wp).layout_cell as *mut layout_cell;
            }
            if !(lc.is_null() || layout_add_horizontal_border(root, lc, status) == 0) {
                x = window_panes_map_x((*lc).g.xoff as u_int, osx, dsx);
                x2 = window_panes_map_x(((*lc).g.xoff as u_int).wrapping_add((*lc).g.sx), osx, dsx);
                if status == PANE_STATUS_TOP {
                    y = window_panes_map_y((*lc).g.yoff as u_int, osy, dsy);
                } else {
                    y2 = window_panes_map_y(
                        ((*lc).g.yoff as u_int).wrapping_add((*lc).g.sy),
                        osy,
                        dsy,
                    );
                    y = y2 - 1 as ::core::ffi::c_int;
                }
                window_panes_mark_hline(map, dsx, dsy, x, x2, y);
            }
        }
        wp = (*wp).entry.tqe_next;
    }
}
unsafe extern "C" fn window_panes_get_floating_borders(
    mut wp: *mut window_pane,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
    mut xp: *mut ::core::ffi::c_int,
    mut yp: *mut ::core::ffi::c_int,
    mut x2p: *mut ::core::ffi::c_int,
    mut y2p: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    lc = (*wp).saved_layout_cell as *mut layout_cell;
    if lc.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
    }
    if lc.is_null() || !(*lc).flags & LAYOUT_CELL_FLOATING != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*lc).g.xoff == 0 as ::core::ffi::c_int {
        *xp = -1 as ::core::ffi::c_int;
    } else {
        *xp = window_panes_map_x(((*lc).g.xoff - 1 as ::core::ffi::c_int) as u_int, osx, dsx);
    }
    if (*lc).g.yoff == 0 as ::core::ffi::c_int {
        *yp = -1 as ::core::ffi::c_int;
    } else {
        *yp = window_panes_map_y(((*lc).g.yoff - 1 as ::core::ffi::c_int) as u_int, osy, dsy);
    }
    *x2p = window_panes_map_x(((*lc).g.xoff as u_int).wrapping_add((*lc).g.sx), osx, dsx);
    *y2p = window_panes_map_y(((*lc).g.yoff as u_int).wrapping_add((*lc).g.sy), osy, dsy);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_clip_floating_pane(
    mut wp: *mut window_pane,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
    mut xp: *mut u_int,
    mut yp: *mut u_int,
    mut sxp: *mut u_int,
    mut syp: *mut u_int,
) -> ::core::ffi::c_int {
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    let mut bx: ::core::ffi::c_int = 0;
    let mut by: ::core::ffi::c_int = 0;
    let mut bx2: ::core::ffi::c_int = 0;
    let mut by2: ::core::ffi::c_int = 0;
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
        return 1 as ::core::ffi::c_int;
    }
    bx = *xp as ::core::ffi::c_int;
    by = *yp as ::core::ffi::c_int;
    bx2 = (bx as u_int).wrapping_add(*sxp).wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    by2 = (by as u_int).wrapping_add(*syp).wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    if x >= 0 as ::core::ffi::c_int && bx <= x {
        bx = x + 1 as ::core::ffi::c_int;
    }
    if y >= 0 as ::core::ffi::c_int && by <= y {
        by = y + 1 as ::core::ffi::c_int;
    }
    if (x2 as u_int) < dsx && bx2 >= x2 {
        bx2 = x2 - 1 as ::core::ffi::c_int;
    }
    if (y2 as u_int) < dsy && by2 >= y2 {
        by2 = y2 - 1 as ::core::ffi::c_int;
    }
    if bx2 < bx || by2 < by {
        return 0 as ::core::ffi::c_int;
    }
    *xp = bx as u_int;
    *yp = by as u_int;
    *sxp = (bx2 - bx + 1 as ::core::ffi::c_int) as u_int;
    *syp = (by2 - by + 1 as ::core::ffi::c_int) as u_int;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_border_cell_type(mut mask: u_char) -> ::core::ffi::c_int {
    match mask as ::core::ffi::c_int {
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
unsafe extern "C" fn window_panes_border_has_horizontal(mut mask: u_char) -> ::core::ffi::c_int {
    return (mask as ::core::ffi::c_int & (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R)
        != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_border_has_vertical(mut mask: u_char) -> ::core::ffi::c_int {
    return (mask as ::core::ffi::c_int & (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D)
        != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn window_panes_mark_border_joins_cell(
    mut map: *mut u_char,
    mut lc: *mut layout_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcnext: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    if (*lc).r#type.0 == layout_type::LAYOUT_WINDOWPANE.0 {
        return;
    }
    lcchild = (*lc).cells.tqh_first as *mut layout_cell;
    while !lcchild.is_null() {
        window_panes_mark_border_joins_cell(map, lcchild, osx, osy, dsx, dsy);
        if (*lcchild).flags & LAYOUT_CELL_FLOATING == 0 {
            lcnext = window_panes_next_tiled_cell(lcchild);
            if !lcnext.is_null() {
                if (*lc).r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0 {
                    x = window_panes_map_x(
                        ((*lcchild).g.xoff as u_int).wrapping_add((*lcchild).g.sx),
                        osx,
                        dsx,
                    );
                    y = window_panes_map_y((*lc).g.yoff as u_int, osy, dsy);
                    y2 = window_panes_map_y(
                        ((*lc).g.yoff as u_int).wrapping_add((*lc).g.sy),
                        osy,
                        dsy,
                    );
                    if !(x < 0 as ::core::ffi::c_int || x as u_int >= dsx) {
                        if y > 0 as ::core::ffi::c_int
                            && window_panes_border_has_horizontal(
                                *map.offset(
                                    ((y - 1 as ::core::ffi::c_int) as u_int)
                                        .wrapping_mul(dsx)
                                        .wrapping_add(x as u_int)
                                        as isize,
                                ),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u_int,
                                (y - 1 as ::core::ffi::c_int) as u_int,
                                WINDOW_PANES_BORDER_D as u_char,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u_int,
                                y as u_int,
                                WINDOW_PANES_BORDER_U as u_char,
                            );
                        }
                        if (y2 as u_int) < dsy
                            && window_panes_border_has_horizontal(
                                *map.offset(
                                    (y2 as u_int).wrapping_mul(dsx).wrapping_add(x as u_int)
                                        as isize,
                                ),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u_int,
                                y2 as u_int,
                                WINDOW_PANES_BORDER_U as u_char,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u_int,
                                (y2 - 1 as ::core::ffi::c_int) as u_int,
                                WINDOW_PANES_BORDER_D as u_char,
                            );
                        }
                    }
                } else {
                    x = window_panes_map_x((*lc).g.xoff as u_int, osx, dsx);
                    x2 = window_panes_map_x(
                        ((*lc).g.xoff as u_int).wrapping_add((*lc).g.sx),
                        osx,
                        dsx,
                    );
                    y = window_panes_map_y(
                        ((*lcchild).g.yoff as u_int).wrapping_add((*lcchild).g.sy),
                        osy,
                        dsy,
                    );
                    if !(y < 0 as ::core::ffi::c_int || y as u_int >= dsy) {
                        if x > 0 as ::core::ffi::c_int
                            && window_panes_border_has_vertical(
                                *map.offset(
                                    (y as u_int)
                                        .wrapping_mul(dsx)
                                        .wrapping_add(x as u_int)
                                        .wrapping_sub(1 as u_int)
                                        as isize,
                                ),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x - 1 as ::core::ffi::c_int) as u_int,
                                y as u_int,
                                WINDOW_PANES_BORDER_R as u_char,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u_int,
                                y as u_int,
                                WINDOW_PANES_BORDER_L as u_char,
                            );
                        }
                        if (x2 as u_int) < dsx
                            && window_panes_border_has_vertical(
                                *map.offset(
                                    (y as u_int).wrapping_mul(dsx).wrapping_add(x2 as u_int)
                                        as isize,
                                ),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x2 as u_int,
                                y as u_int,
                                WINDOW_PANES_BORDER_L as u_char,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x2 - 1 as ::core::ffi::c_int) as u_int,
                                y as u_int,
                                WINDOW_PANES_BORDER_R as u_char,
                            );
                        }
                    }
                }
            }
        }
        lcchild = (*lcchild).entry.tqe_next;
    }
}
unsafe extern "C" fn window_panes_draw_borders(
    mut ctx: *mut screen_write_ctx,
    mut w: *mut window,
    mut lc: *mut layout_cell,
    mut gc: *const grid_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut border_gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut map: *mut u_char = ::core::ptr::null_mut::<u_char>();
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    let mut cell_type: ::core::ffi::c_int = 0;
    if dsx == 0 as u_int || dsy == 0 as u_int {
        return;
    }
    map = xcalloc(dsx as size_t, dsy as size_t) as *mut u_char;
    window_panes_mark_borders_cell(map, lc, osx, osy, dsx, dsy);
    window_panes_mark_pane_status_borders(map, w, lc, osx, osy, dsx, dsy);
    window_panes_mark_border_joins_cell(map, lc, osx, osy, dsx, dsy);
    yy = 0 as u_int;
    while yy < dsy {
        xx = 0 as u_int;
        while xx < dsx {
            if *map.offset(yy.wrapping_mul(dsx).wrapping_add(xx) as isize) as ::core::ffi::c_int
                != 0 as ::core::ffi::c_int
            {
                cell_type = window_panes_border_cell_type(
                    *map.offset(yy.wrapping_mul(dsx).wrapping_add(xx) as isize),
                );
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    ::core::mem::size_of::<grid_cell>(),
                );
                border_gc.attr =
                    (border_gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
                utf8_set(
                    &raw mut border_gc.data,
                    CELL_BORDERS[cell_type as usize] as u_char,
                );
                screen_write_cursormove(
                    ctx,
                    xx as ::core::ffi::c_int,
                    yy as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_draw_floating_border(
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut gc: *const grid_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut border_gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut map: *mut u_char = ::core::ptr::null_mut::<u_char>();
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    let mut cell_type: ::core::ffi::c_int = 0;
    if dsx == 0 as u_int || dsy == 0 as u_int {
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
    map = xcalloc(dsx as size_t, dsy as size_t) as *mut u_char;
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as ::core::ffi::c_int, y);
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as ::core::ffi::c_int, y2);
    window_panes_mark_vline(map, dsx, dsy, x, y, y2 + 1 as ::core::ffi::c_int);
    window_panes_mark_vline(map, dsx, dsy, x2, y, y2 + 1 as ::core::ffi::c_int);
    yy = 0 as u_int;
    while yy < dsy {
        xx = 0 as u_int;
        while xx < dsx {
            if *map.offset(yy.wrapping_mul(dsx).wrapping_add(xx) as isize) as ::core::ffi::c_int
                != 0 as ::core::ffi::c_int
            {
                cell_type = window_panes_border_cell_type(
                    *map.offset(yy.wrapping_mul(dsx).wrapping_add(xx) as isize),
                );
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    ::core::mem::size_of::<grid_cell>(),
                );
                border_gc.attr =
                    (border_gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
                utf8_set(
                    &raw mut border_gc.data,
                    CELL_BORDERS[cell_type as usize] as u_char,
                );
                screen_write_cursormove(
                    ctx,
                    xx as ::core::ffi::c_int,
                    yy as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_clear_floating_area(
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut x2: ::core::ffi::c_int = 0;
    let mut y2: ::core::ffi::c_int = 0;
    let mut xx: ::core::ffi::c_int = 0;
    let mut yy: ::core::ffi::c_int = 0;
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
        ::core::mem::size_of::<grid_cell>(),
    );
    if x < 0 as ::core::ffi::c_int {
        x = 0 as ::core::ffi::c_int;
    }
    if y < 0 as ::core::ffi::c_int {
        y = 0 as ::core::ffi::c_int;
    }
    if x2 as u_int >= dsx {
        x2 = dsx.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    }
    if y2 as u_int >= dsy {
        y2 = dsy.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    }
    if x2 < x || y2 < y {
        return;
    }
    yy = y;
    while yy <= y2 {
        screen_write_cursormove(ctx, x, yy, 0 as ::core::ffi::c_int);
        xx = x;
        while xx <= x2 {
            screen_write_putc(ctx, &raw mut gc, ' ' as u_char);
            xx += 1;
        }
        yy += 1;
    }
}
unsafe extern "C" fn window_panes_draw_format(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut x: u_int,
    mut y: u_int,
    mut sx: u_int,
    mut gc: *const grid_cell,
) {
    let mut s: *mut session = (*data).session;
    let mut wl: *mut winlink = (*s).curw;
    let mut format: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if sx == 0 as u_int {
        return;
    }
    format = options_get_string(
        (*(*(*data).wp).window).options,
        b"display-panes-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if *format as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return;
    }
    window_panes_get_source(
        data,
        &raw mut s,
        &raw mut wl,
        ::core::ptr::null_mut::<*mut window>(),
    );
    if s.is_null() {
        return;
    }
    expanded = format_single(
        (*wp).model.expect("display-panes pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        format,
        ::core::ptr::null_mut::<client>(),
        s,
        wl,
        wp,
    );
    if *expanded as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        screen_write_cursormove(
            ctx,
            x as ::core::ffi::c_int,
            y as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        format_draw(
            ctx,
            gc,
            sx,
            expanded,
            ::core::ptr::null_mut::<style_ranges>(),
            0 as ::core::ffi::c_int,
        );
    }
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_draw_number(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut pane: u_int,
    mut x: u_int,
    mut y: u_int,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut s: *mut session = (*data).session;
    let mut w: *mut window = (*wp).window;
    let mut wl: *mut winlink = (*s).curw;
    let mut oo: *mut options = (*(*(*data).wp).window).options;
    let mut fgc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut bgc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut buf: [::core::ffi::c_char; 16] = [0; 16];
    let mut lbuf: [::core::ffi::c_char; 16] = [
        0 as ::core::ffi::c_char,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut llen: size_t = 0 as size_t;
    let mut width: size_t = 0;
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut idx: u_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut format: u_int = 0;
    len = xsnprintf(
        &raw mut buf as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        pane,
    ) as size_t;
    if pane > 9 as u_int && pane < 35 as u_int {
        llen = xsnprintf(
            &raw mut lbuf as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
            b"%c\0".as_ptr() as *const ::core::ffi::c_char,
            ('a' as u_int).wrapping_add(pane.wrapping_sub(10 as u_int)),
        ) as size_t;
    }
    if (sx as size_t) < len {
        return;
    }
    window_panes_get_source(
        data,
        &raw mut s,
        &raw mut wl,
        ::core::ptr::null_mut::<*mut window>(),
    );
    if !s.is_null() {
        if wl.is_null() {
            wl = (*s).curw;
        }
    }
    if (*w).active == wp {
        name = b"display-panes-active-colour\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        name = b"display-panes-colour\0".as_ptr() as *const ::core::ffi::c_char;
    }
    ft = format_create_defaults(
        (*wp).model.expect("display-panes pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        s,
        wl,
        wp,
    );
    style_apply(&raw mut fgc, oo, name, ft);
    format_free(ft);
    memcpy(
        &raw mut bgc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    bgc.bg = fgc.fg;
    format = 0 as u_int;
    if *options_get_string(
        oo,
        b"display-panes-format\0".as_ptr() as *const ::core::ffi::c_char,
    )
    .offset(0isize) as ::core::ffi::c_int
        != '\0' as ::core::ffi::c_int
    {
        format = 1 as u_int;
    }
    width = len.wrapping_mul(6 as size_t).wrapping_sub(1 as size_t);
    if (sx as size_t) < width
        || sy
            < (if format != 0 {
                7 as ::core::ffi::c_int
            } else {
                5 as ::core::ffi::c_int
            }) as u_int
    {
        width = len;
        if llen != 0 as size_t && sx as size_t >= len.wrapping_add(llen).wrapping_add(1 as size_t) {
            width = width.wrapping_add(llen.wrapping_add(1 as size_t));
        }
        cx = (x as size_t)
            .wrapping_add((sx as size_t).wrapping_sub(width).wrapping_div(2 as size_t))
            as u_int;
        cy = y.wrapping_add(sy.wrapping_div(2 as u_int));
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut fgc, |out| {
            out.c_str(&raw const buf as *const ::core::ffi::c_char)
        });
        if width > len {
            screen_write_puts(ctx, &raw mut fgc, |out| {
                out.bytes(b" ");
                out.c_str(&raw const lbuf as *const ::core::ffi::c_char);
            });
        }
        if format != 0 && sy > 1 as u_int {
            window_panes_draw_format(data, ctx, wp, x, y, sx, &raw mut fgc);
        }
        return;
    }
    px = (sx as size_t).wrapping_sub(width).wrapping_div(2 as size_t) as u_int;
    py = sy.wrapping_sub(5 as u_int).wrapping_div(2 as u_int);
    ptr = &raw mut buf as *mut ::core::ffi::c_char;
    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if !((*ptr as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
            || *ptr as ::core::ffi::c_int > '9' as ::core::ffi::c_int)
        {
            idx = (*ptr as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int;
            j = 0 as u_int;
            while j < 5 as u_int {
                i = 0 as u_int;
                while i < 5 as u_int {
                    if window_clock_table[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_cursormove(
                            ctx,
                            x.wrapping_add(px).wrapping_add(i) as ::core::ffi::c_int,
                            y.wrapping_add(py).wrapping_add(j) as ::core::ffi::c_int,
                            0 as ::core::ffi::c_int,
                        );
                        screen_write_putc(ctx, &raw mut bgc, ' ' as u_char);
                    }
                    i = i.wrapping_add(1);
                }
                j = j.wrapping_add(1);
            }
            px = px.wrapping_add(6 as u_int);
        }
        ptr = ptr.offset(1);
    }
    if sy <= 6 as u_int {
        return;
    }
    window_panes_draw_format(data, ctx, wp, x, y, sx, &raw mut fgc);
    if llen != 0 as size_t {
        cx = (x.wrapping_add(px) as size_t)
            .wrapping_sub(llen)
            .wrapping_sub(1 as size_t) as u_int;
        cy = y.wrapping_add(py).wrapping_add(5 as u_int);
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        screen_write_puts(ctx, &raw mut fgc, |out| {
            out.c_str(&raw const lbuf as *const ::core::ffi::c_char)
        });
    }
}
unsafe extern "C" fn window_panes_draw_pane(
    mut data: *mut window_panes_modedata,
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut root: *mut layout_cell,
    mut osx: u_int,
    mut osy: u_int,
    mut dsx: u_int,
    mut dsy: u_int,
) {
    let mut s: *mut screen = &raw mut (*wp).base;
    let mut pane: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if window_panes_pane_visible(wp) == 0 {
        return;
    }
    if window_panes_get_geometry(
        wp,
        root,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut sx,
        &raw mut sy,
    ) == 0
    {
        return;
    }
    if window_panes_clip_floating_pane(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut sx,
        &raw mut sy,
    ) == 0
    {
        return;
    }
    if window_pane_index(wp, &raw mut pane) != 0 as ::core::ffi::c_int {
        return;
    }
    window_panes_add_area(data, wp, x, y, sx, sy);
    screen_write_cursormove(
        ctx,
        x as ::core::ffi::c_int,
        y as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if !(*data).preview.is_null()
        && wp == (*data).wp
        && sx <= (*(*(*data).preview).grid).sx
        && sy <= (*(*(*data).preview).grid).sy
    {
        s = (*data).preview;
    }
    if osx <= dsx && osy <= dsy {
        screen_write_fast_copy(ctx, s, 0 as u_int, (*(*s).grid).hsize, sx, sy);
    } else {
        screen_write_preview(ctx, s, sx, sy);
    }
    window_panes_draw_number(data, ctx, wp, pane, x, y, sx, sy);
}
unsafe extern "C" fn window_panes_draw_screen(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_panes_modedata = (*wme).data as *mut window_panes_modedata;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut root: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut border_gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut osx: u_int = 0;
    let mut osy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if window_panes_get_source(
        data,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
        &raw mut w,
    ) == 0
    {
        return;
    }
    root = (*w).saved_layout_root as *mut layout_cell;
    if root.is_null() {
        root = (*w).layout_root as *mut layout_cell;
    }
    if root.is_null() {
        return;
    }
    osx = (*root).g.sx;
    osy = (*root).g.sy;
    sx = (*(*data).screen.grid).sx;
    sy = (*(*data).screen.grid).sy;
    window_panes_free_areas(data);
    screen_write_start(&raw mut ctx, &raw mut (*data).screen);
    screen_write_clearscreen(&raw mut ctx, 8 as u_int);
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if window_panes_pane_floating(wp) == 0 {
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
        }
        wp = (*wp).entry.tqe_next;
    }
    window_panes_get_border_cell(data, &raw mut border_gc);
    window_panes_draw_borders(&raw mut ctx, w, root, &raw mut border_gc, osx, osy, sx, sy);
    wp = *(*((*w).z_index.tqh_last as *mut window_panes_zindex)).tqh_last;
    while !wp.is_null() {
        if window_panes_pane_floating(wp) != 0 {
            window_panes_clear_floating_area(&raw mut ctx, wp, osx, osy, sx, sy);
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
            window_panes_draw_floating_border(
                &raw mut ctx,
                wp,
                &raw mut border_gc,
                osx,
                osy,
                sx,
                sy,
            );
        }
        wp = *(*((*wp).zentry.tqe_prev as *mut window_panes_zindex)).tqh_last;
    }
    screen_write_stop(&raw mut ctx);
    (*(*data).wp).flags |= PANE_REDRAW;
}
unsafe fn window_panes_deadline_owner(wme: *mut window_mode_entry) -> (CoreHandle, DeadlineOwner) {
    let wp = (*wme).wp;
    let core = (*wp).model.expect("panes mode pane has no core owner");
    let pane = (*wp).key.expect("panes mode pane has no model key");
    let instance = (*wme)
        .instance
        .expect("panes mode has no instance identity");
    (core, DeadlineOwner::UiMode { pane, instance })
}
pub(crate) unsafe fn window_panes_handle_deadline(
    mut wme: *mut window_mode_entry,
    due: DueDeadline,
) {
    let (_, owner) = window_panes_deadline_owner(wme);
    if due.owner != owner || due.kind != DeadlineKind::DisplayPanes {
        return;
    }
    window_pane_reset_mode((*wme).wp);
}
unsafe extern "C" fn window_panes_init(
    mut wme: *mut window_mode_entry,
    mut item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut w: *mut window = (*wp).window;
    let mut data: *mut window_panes_modedata;
    let mut self_0: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut source: *mut cmd_find_state = ::core::ptr::null_mut::<cmd_find_state>();
    let mut target: *mut cmd_find_state = ::core::ptr::null_mut::<cmd_find_state>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut sx: u_int = (*(*wp).base.grid).sx;
    let mut sy: u_int = (*(*wp).base.grid).sy;
    let mut delay: u_int = 0;
    if item.is_null() {
        return ::core::ptr::null_mut::<screen>();
    }
    self_0 = cmdq_get_cmd(item);
    if self_0.is_null() {
        return ::core::ptr::null_mut::<screen>();
    }
    source = cmdq_get_source(item);
    target = cmdq_get_target(item);
    s = (*target).s;
    if args_has(args, 'd' as u_char) == 0 {
        delay = options_get_number(
            (*w).options,
            b"display-panes-time\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u_int;
    } else {
        delay = args_strtonum(
            args,
            'd' as u_char,
            0 as ::core::ffi::c_longlong,
            UINT_MAX as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"delay ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return ::core::ptr::null_mut::<screen>();
        }
    }
    let (core, deadline_owner) = window_panes_deadline_owner(wme);
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    let mut owner: Box<window_panes_modedata> = Box::new(::core::mem::zeroed());
    owner.timer_deadline_order = Some(deadline_order);
    data = Box::into_raw(owner);
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    (*data).session = s;
    screen_init(&raw mut (*data).screen, sx, sy, 0 as u_int);
    (*data).screen.mode &= !MODE_CURSOR;
    (*data).state = args_make_commands_prepare(
        core,
        self_0,
        item,
        0 as u_int,
        b"select-pane -t \"%%%\"\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if args_has(args, 's' as u_char) != 0 {
        (*data).source_session = (*(*source).s).id.get();
        (*data).source_window = (*(*source).w).id.get();
    } else {
        (*data).source_session = (*(*target).s).id.get();
        (*data).source_window = (*(*target).w).id.get();
    }
    (*data).delay = delay;
    (*data).ignore_keys = args_has(args, 'N' as u_char);
    if args_has(args, 'Z' as u_char) != 0 {
        (*data).zoomed = -1 as ::core::ffi::c_int;
    } else {
        (*data).zoomed = (*w).flags & WINDOW_ZOOMED;
        if (*data).zoomed == 0 {
            window_panes_set_preview(data);
        }
        if (*data).zoomed == 0 && window_zoom(wp) == 0 as ::core::ffi::c_int {
            server_redraw_window(w);
        }
    }
    if (*data).delay != 0 as u_int {
        core.try_arm(
            deadline_owner,
            DeadlineKind::DisplayPanes,
            deadline_order,
            Instant::now() + Duration::from_millis(u64::from((*data).delay)),
        )
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    }
    window_panes_draw_screen(wme);
    return &raw mut (*data).screen;
}
unsafe extern "C" fn window_panes_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_panes_modedata = (*wme).data as *mut window_panes_modedata;
    let mut w: *mut window = (*(*wme).wp).window;
    let (core, owner) = window_panes_deadline_owner(wme);
    core.remove_deadline_owner(owner);
    if (*data).zoomed == 0 as ::core::ffi::c_int {
        server_unzoom_window(w);
    }
    server_redraw_window(w);
    server_redraw_window_borders(w);
    server_status_window(w);
    if !(*data).state.is_null() {
        args_make_commands_free((*data).state);
    }
    window_panes_free_areas(data);
    if !(*data).preview.is_null() {
        screen_free((*data).preview);
        free((*data).preview as *mut ::core::ffi::c_void);
    }
    screen_free(&raw mut (*data).screen);
    drop(Box::from_raw(data));
}
unsafe extern "C" fn window_panes_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_panes_modedata = (*wme).data as *mut window_panes_modedata;
    screen_resize(&raw mut (*data).screen, sx, sy, 0 as ::core::ffi::c_int);
    window_panes_draw_screen(wme);
}
unsafe extern "C" fn window_panes_run_command(
    mut data: *mut window_panes_modedata,
    mut c: *mut client,
    mut wp: *mut window_pane,
) {
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    xasprintf(
        &raw mut expanded,
        b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
    cmdlist = args_make_commands(
        (*data).state,
        1 as ::core::ffi::c_int,
        &raw mut expanded,
        &raw mut error,
    );
    if cmdlist.is_null() {
        cmdq_append(c, cmdq_get_error(error));
        free(error as *mut ::core::ffi::c_void);
    } else {
        new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
        cmdq_append(c, new_item);
        cmd_list_free(cmdlist);
    }
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_panes_find_pane(
    mut data: *mut window_panes_modedata,
    mut x: u_int,
    mut y: u_int,
) -> *mut window_pane {
    let mut area: *mut window_panes_area = ::core::ptr::null_mut::<window_panes_area>();
    let mut i: u_int = 0;
    i = (*data).areas_size;
    while i > 0 as u_int {
        area = (*data).areas.offset(i.wrapping_sub(1 as u_int) as isize);
        if !(x < (*area).x || x >= (*area).x.wrapping_add((*area).sx)) {
            if !(y < (*area).y || y >= (*area).y.wrapping_add((*area).sy)) {
                return window_pane_find_by_id(PaneId::new((*area).id));
            }
        }
        i = i.wrapping_sub(1);
    }
    return ::core::ptr::null_mut::<window_pane>();
}
unsafe extern "C" fn window_panes_key_pane(
    mut data: *mut window_panes_modedata,
    mut key: key_code,
) -> *mut window_pane {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut index: u_int = 0;
    if key >= '0' as key_code && key <= '9' as key_code {
        index = key.wrapping_sub('0' as key_code) as u_int;
    } else if key & KEYC_MASK_MODIFIERS == 0 as ::core::ffi::c_ulonglong {
        key &= KEYC_MASK_KEY;
        if key < 'a' as key_code || key > 'z' as key_code {
            return ::core::ptr::null_mut::<window_pane>();
        }
        index = (10 as key_code).wrapping_add(key.wrapping_sub('a' as key_code)) as u_int;
    } else {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if window_panes_get_source(
        data,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
        &raw mut w,
    ) == 0
    {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return window_pane_at_index(w, index);
}
unsafe extern "C" fn window_panes_get_target(
    mut wme: *mut window_mode_entry,
    mut key: key_code,
    mut m: *mut mouse_event,
) -> *mut window_pane {
    let mut data: *mut window_panes_modedata = (*wme).data as *mut window_panes_modedata;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if (*data).ignore_keys != 0 {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        if key != key_code_special::KEYC_MOUSEDOWN1_PANE.0 as key_code
            || m.is_null()
            || cmd_mouse_at(
                (*wme).wp,
                m,
                &raw mut x,
                &raw mut y,
                0 as ::core::ffi::c_int,
            ) != 0 as ::core::ffi::c_int
        {
            return ::core::ptr::null_mut::<window_pane>();
        }
        return window_panes_find_pane(data, x, y);
    }
    return window_panes_key_pane(data, key);
}
unsafe extern "C" fn window_panes_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut target: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut data: *mut window_panes_modedata = (*wme).data as *mut window_panes_modedata;
    if key == '\u{1b}' as key_code || key == 'q' as key_code {
        window_pane_reset_mode(wp);
        return;
    }
    target = window_panes_get_target(wme, key, m);
    if target.is_null() {
        if (*data).ignore_keys == 0
            && !(key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                || key & KEYC_MASK_TYPE
                    >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int
                    && key & KEYC_MASK_TYPE
                        <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ulonglong)
                            << 32 as ::core::ffi::c_int)
        {
            window_pane_reset_mode(wp);
        }
        return;
    }
    if (*(*wp).window).flags & WINDOW_ZOOMED != 0 {
        window_unzoom((*wp).window, 1 as ::core::ffi::c_int);
    }
    window_panes_run_command(data, c, target);
    window_pane_reset_mode(wp);
}
