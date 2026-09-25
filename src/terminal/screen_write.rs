pub use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_window_borders;
pub use crate::config::options::options;
use crate::config::options::options_get_number;
use crate::format::draw::format_draw;
use crate::format::draw::style_ranges;
use crate::mux::layout::layout_fix_panes;
use crate::mux::session::session_has;
pub use crate::mux::window::colour_palette;
pub use crate::mux::window::{
    visible_range, visible_ranges, window, window_pane, window_pane_resize, window_panes,
};
use crate::mux::window::{
    window_pane_clear_resizes, window_pane_is_floating, window_pane_scrollbar_overlay_visible,
    window_pane_scrollbar_redraw, window_pane_send_resize,
};
use crate::mux::window_visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::bytes::{
    ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes,
};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::grid::{
    grid, grid_cell, grid_cell_entry, grid_line, osc133_data, utf8_data,
};
pub use crate::terminal::hyperlinks::hyperlinks;
pub use crate::terminal::screen::screen;
use crate::terminal::tty::C2Rust_Unnamed_35 as C2Rust_Unnamed_38;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{
    tty_cmd_alignmenttest, tty_cmd_cell, tty_cmd_cells, tty_cmd_clearcharacter,
    tty_cmd_clearendofscreen, tty_cmd_clearscreen, tty_cmd_clearstartofscreen,
    tty_cmd_deletecharacter, tty_cmd_deleteline, tty_cmd_insertcharacter, tty_cmd_insertline,
    tty_cmd_rawstring, tty_cmd_redrawline, tty_cmd_reverseindex, tty_cmd_scrolldown,
    tty_cmd_scrollup, tty_cmd_setselection, tty_cmd_syncstart, tty_write,
};
pub use crate::terminal::tty::{tty_ctx, tty_ctx_redraw_cb, tty_ctx_set_client_cb, tty_style_ctx};
use crate::terminal::tty::{tty_default_colours, tty_update_window_offset, tty_window_offset};
use crate::terminal::utf8::{utf8_append, utf8_open, utf8_state};
use crate::terminal::utf8_combined::{hanguljamo_check_state, hanguljamo_state};
use crate::ui::menu::box_lines;
pub use crate::ui::menu::menu;
use crate::ui::status::{status_at_line, status_line_size};
use std::time::Duration;
use tokio::time::Instant;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    static mut global_options: *mut options;
    unsafe fn tty_acs_double_borders(_: ::core::ffi::c_int) -> *const utf8_data;
    unsafe fn tty_acs_heavy_borders(_: ::core::ffi::c_int) -> *const utf8_data;
    unsafe fn tty_acs_rounded_borders(_: ::core::ffi::c_int) -> *const utf8_data;
    static grid_default_cell: grid_cell;
    unsafe fn grid_cells_equal(_: *const grid_cell, _: *const grid_cell) -> ::core::ffi::c_int;
    unsafe fn grid_clear_history(_: *mut grid);
    unsafe fn grid_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn grid_get_line(_: *mut grid, _: u_int) -> *mut grid_line;
    unsafe fn grid_view_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn grid_view_set_cell(_: *mut grid, _: u_int, _: u_int, _: *const grid_cell);
    unsafe fn grid_view_set_padding(_: *mut grid, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn grid_view_set_cells(
        _: *mut grid,
        _: u_int,
        _: u_int,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
        _: size_t,
    );
    unsafe fn grid_view_clear_history(_: *mut grid, _: u_int);
    unsafe fn grid_view_clear(_: *mut grid, _: u_int, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_scroll_region_up(_: *mut grid, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_scroll_region_down(_: *mut grid, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_insert_lines(_: *mut grid, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_insert_lines_region(_: *mut grid, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_delete_lines(_: *mut grid, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_delete_lines_region(_: *mut grid, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_insert_cells(_: *mut grid, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn grid_view_delete_cells(_: *mut grid, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_reset_tabs(_: *mut screen);
    unsafe fn screen_check_selection(_: *mut screen, _: u_int, _: u_int) -> ::core::ffi::c_int;
    unsafe fn screen_select_cell(
        _: *mut screen,
        _: *mut grid_cell,
        _: *const grid_cell,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_alternate_on(
        _: *mut screen,
        _: *mut grid_cell,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_alternate_off(
        _: *mut screen,
        _: *mut grid_cell,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_mode_to_string(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn utf8_copy(_: *mut utf8_data, _: *const utf8_data);
    unsafe fn utf8_fromcstr(_: *const ::core::ffi::c_char) -> *mut utf8_data;
    unsafe fn utf8_has_zwj(_: *const utf8_data) -> ::core::ffi::c_int;
    unsafe fn utf8_is_zwj(_: *const utf8_data) -> ::core::ffi::c_int;
    unsafe fn utf8_is_vs(_: *const utf8_data) -> ::core::ffi::c_int;
    unsafe fn utf8_is_hangul_filler(_: *const utf8_data) -> ::core::ffi::c_int;
    unsafe fn utf8_should_combine(_: *const utf8_data, _: *const utf8_data) -> ::core::ffi::c_int;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{calloc, free, memcpy, memset};
pub use crate::platform::libc_bindings::{size_t, ssize_t, u_char, u_int, u_short, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct screen_write_cline {
    pub data: *mut ::core::ffi::c_char,
    pub items: C2Rust_Unnamed_12,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_12 {
    pub tqh_first: *mut screen_write_citem,
    pub tqh_last: *mut *mut screen_write_citem,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct screen_write_citem {
    pub x: u_int,
    pub wrapped: ::core::ffi::c_int,
    pub r#type: C2Rust_Unnamed_14,
    pub used: u_int,
    pub bg: u_int,
    pub gc: grid_cell,
    pub entry: C2Rust_Unnamed_13,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_13 {
    pub tqe_next: *mut screen_write_citem,
    pub tqe_prev: *mut *mut screen_write_citem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_14(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_14 {
    pub const TEXT: Self = Self(0);
    pub const CLEAR: Self = Self(1);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct screen_write_ctx {
    pub wp: *mut window_pane,
    pub s: *mut screen,
    pub flags: ::core::ffi::c_int,
    pub init_ctx_cb: screen_write_init_ctx_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub item: *mut screen_write_citem,
    pub scrolled: u_int,
    pub bg: u_int,
}
pub type screen_write_init_ctx_cb =
    Option<unsafe extern "C" fn(*mut screen_write_ctx, *mut tty_ctx) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
    pub tqh_first: *mut screen_write_citem,
    pub tqh_last: *mut *mut screen_write_citem,
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_INSERT: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const MODE_WRAP: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const MODE_ORIGIN: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const MODE_KEYS_EXTENDED: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const MODE_KEYS_EXTENDED_2: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const MODE_SYNC: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const EXTENDED_KEY_MODES: ::core::ffi::c_int = MODE_KEYS_EXTENDED | MODE_KEYS_EXTENDED_2;
pub const GRID_ATTR_DIM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_ATTR_REVERSE: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_FLAG_PADDING: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_FLAG_EXTENDED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_FLAG_SELECTED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_FLAG_NOPALETTE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_FLAG_CLEARED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_FLAG_TAB: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_LINE_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_LINE_EXTENDED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_LINE_START_PROMPT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_LINE_SECOND_PROMPT: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_LINE_START_COMMAND: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_LINE_START_OUTPUT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_LINE_END_OUTPUT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_LINE_OSC133_FLAGS: ::core::ffi::c_int = GRID_LINE_START_PROMPT
    | GRID_LINE_SECOND_PROMPT
    | GRID_LINE_START_COMMAND
    | GRID_LINE_START_OUTPUT
    | GRID_LINE_END_OUTPUT;
pub const CELL_UD: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CELL_LR: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const CELL_RD: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const CELL_LD: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const CELL_RU: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const CELL_LU: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const CELL_URD: ::core::ffi::c_int = 9 as ::core::ffi::c_int;
pub const CELL_ULD: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const CELL_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" xqlkmjwvtun~\0") };
pub const SIMPLE_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" |-+++++++++.\0") };
pub const PADDED_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b"             \0") };
pub const GRID_HISTORY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SCREEN_WRITE_SYNC: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SCREEN_WRITE_OBSCURED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SCREEN_WRITE_CHECKED_IF_OBSCURED: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_DROP: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const PANE_REDRAWSCROLLBAR: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const TTY_CTX_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_CTX_INVISIBLE_PANES: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_CTX_WINDOW_BIGGER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_CTX_SYNC: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TTY_CTX_OVERLAY_SYNC: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TTY_CTX_CELL_INVALIDATE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_CTX_PANE_OBSCURED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut screen_write_citem_freelist: C2Rust_Unnamed_41 = C2Rust_Unnamed_41 {
    tqh_first: ::core::ptr::null_mut::<screen_write_citem>(),
    tqh_last: ::core::ptr::null_mut::<*mut screen_write_citem>(),
};
unsafe extern "C" fn screen_write_get_citem() -> *mut screen_write_citem {
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    ci = screen_write_citem_freelist.tqh_first;
    if !ci.is_null() {
        if !(*ci).entry.tqe_next.is_null() {
            (*(*ci).entry.tqe_next).entry.tqe_prev = (*ci).entry.tqe_prev;
        } else {
            screen_write_citem_freelist.tqh_last = (*ci).entry.tqe_prev;
        }
        *(*ci).entry.tqe_prev = (*ci).entry.tqe_next;
        memset(
            ci as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<screen_write_citem>(),
        );
        return ci;
    }
    return xcalloc(1 as size_t, ::core::mem::size_of::<screen_write_citem>())
        as *mut screen_write_citem;
}
unsafe extern "C" fn screen_write_free_citem(mut ci: *mut screen_write_citem) {
    (*ci).entry.tqe_next = ::core::ptr::null_mut::<screen_write_citem>();
    (*ci).entry.tqe_prev = screen_write_citem_freelist.tqh_last;
    *screen_write_citem_freelist.tqh_last = ci;
    screen_write_citem_freelist.tqh_last = &raw mut (*ci).entry.tqe_next;
}
pub(crate) unsafe fn screen_write_handle_offset_due(w: *mut window, due: DueDeadline) {
    let Some(key) = (*w).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowOffset {
        return;
    }
    tty_update_window_offset(w);
}
unsafe extern "C" fn screen_write_set_cursor(
    mut ctx: *mut screen_write_ctx,
    mut cx: ::core::ffi::c_int,
    mut cy: ::core::ffi::c_int,
) {
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut s: *mut screen = (*ctx).s;
    if cx != -1 as ::core::ffi::c_int
        && cx as u_int == (*s).cx
        && cy != -1 as ::core::ffi::c_int
        && cy as u_int == (*s).cy
    {
        return;
    }
    if cx != -1 as ::core::ffi::c_int {
        if cx as u_int > (*(*s).grid).sx {
            cx = (*(*s).grid).sx.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
        }
        (*s).cx = cx as u_int;
    }
    if cy != -1 as ::core::ffi::c_int {
        if cy as u_int > (*(*s).grid).sy.wrapping_sub(1 as u_int) {
            cy = (*(*s).grid).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
        }
        (*s).cy = cy as u_int;
    }
    if wp.is_null() {
        return;
    }
    w = (*wp).window as *mut window;
    let model = (*w).model.expect("registered window has no model handle");
    let key = (*w).key.expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    if !model.is_armed(owner, DeadlineKind::WindowOffset) {
        let order = (*w)
            .offset_deadline_order
            .expect("registered window has no offset deadline order");
        model
            .try_arm(
                owner,
                DeadlineKind::WindowOffset,
                order,
                Instant::now() + Duration::from_millis(10),
            )
            .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    }
}
unsafe extern "C" fn screen_write_redraw_cb(mut ttyctx: *const tty_ctx) {
    let mut wp: *mut window_pane = (*ttyctx).arg as *mut window_pane;
    if !wp.is_null() {
        (*wp).flags |= PANE_REDRAW;
    }
}
unsafe extern "C" fn screen_write_set_client_cb(
    mut ttyctx: *mut tty_ctx,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ttyctx).arg as *mut window_pane;
    if (*ttyctx).flags & TTY_CTX_INVISIBLE_PANES != 0 {
        if session_has((*c).session, (*wp).window) != 0 {
            return 1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    if (*(*(*c).session).curw).window != (*wp).window {
        return 0 as ::core::ffi::c_int;
    }
    if (*wp).layout_cell.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*wp).flags & (PANE_REDRAW | PANE_DROP) != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        log_debug(
            b"%s: adding %%%u to deferred redraw\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_set_client_cb\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id.get(),
        );
        (*wp).flags |= PANE_REDRAW | PANE_REDRAWSCROLLBAR;
        return -1 as ::core::ffi::c_int;
    }
    if tty_window_offset(
        &raw mut (*c).tty,
        &raw mut (*ttyctx).wox,
        &raw mut (*ttyctx).woy,
        &raw mut (*ttyctx).wsx,
        &raw mut (*ttyctx).wsy,
    ) != 0
    {
        (*ttyctx).flags |= TTY_CTX_WINDOW_BIGGER;
    } else {
        (*ttyctx).flags &= !TTY_CTX_WINDOW_BIGGER;
    }
    (*ttyctx).rxoff = (*wp).xoff;
    (*ttyctx).xoff = (*ttyctx).rxoff;
    (*ttyctx).ryoff = (*wp).yoff;
    (*ttyctx).yoff = (*ttyctx).ryoff;
    if status_at_line(c) == 0 as ::core::ffi::c_int {
        (*ttyctx).yoff =
            ((*ttyctx).yoff as u_int).wrapping_add(status_line_size(c)) as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_pane_is_obscured(
    mut ctx: *mut screen_write_ctx,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ctx).wp;
    if (*ctx).wp.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*ctx).flags & SCREEN_WRITE_CHECKED_IF_OBSCURED != 0 {
        if (*ctx).flags & SCREEN_WRITE_OBSCURED != 0 {
            return 1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    (*ctx).flags |= SCREEN_WRITE_CHECKED_IF_OBSCURED;
    if (*(*ctx).wp).xoff < 0 as ::core::ffi::c_int
        || (*(*ctx).wp).yoff < 0 as ::core::ffi::c_int
        || ((*(*ctx).wp).xoff as u_int).wrapping_add((*(*ctx).wp).sx) > (*(*(*ctx).wp).window).sx
        || ((*(*ctx).wp).yoff as u_int).wrapping_add((*(*ctx).wp).sy) > (*(*(*ctx).wp).window).sy
    {
        (*ctx).flags |= SCREEN_WRITE_OBSCURED;
        return 1 as ::core::ffi::c_int;
    }
    loop {
        wp = *(*((*wp).zentry.tqe_prev as *mut window_panes)).tqh_last;
        if wp.is_null() {
            break;
        }
        if window_pane_is_floating(wp) != 0
            && ((*wp).yoff >= (*(*ctx).wp).yoff
                && (*wp).yoff <= (*(*ctx).wp).yoff + (*(*ctx).wp).sy as ::core::ffi::c_int
                || (*wp).yoff + (*wp).sy as ::core::ffi::c_int >= (*(*ctx).wp).yoff
                    && ((*wp).yoff as u_int).wrapping_add((*wp).sy)
                        <= ((*(*ctx).wp).yoff as u_int).wrapping_add((*(*ctx).wp).sy))
            && ((*wp).xoff >= (*(*ctx).wp).xoff
                && (*wp).xoff <= (*(*ctx).wp).xoff + (*(*ctx).wp).sx as ::core::ffi::c_int
                || (*wp).xoff + (*wp).sx as ::core::ffi::c_int >= (*(*ctx).wp).xoff
                    && ((*wp).xoff as u_int).wrapping_add((*wp).sx)
                        <= ((*(*ctx).wp).xoff as u_int).wrapping_add((*(*ctx).wp).sx))
        {
            (*ctx).flags |= SCREEN_WRITE_OBSCURED;
            return 1 as ::core::ffi::c_int;
        }
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_should_draw_lines(
    mut ctx: *mut screen_write_ctx,
    mut y: u_int,
    mut ny: u_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut s: *mut screen = (*ctx).s;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut bs: *mut bitstr_t = ::core::ptr::null_mut::<bitstr_t>();
    if !wp.is_null() && (*wp).flags & (PANE_REDRAW | PANE_DROP) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*s).mode & MODE_SYNC != 0 {
        if !wp.is_null() && y < sy && ny != 0 as u_int {
            bs = (*wp).sync_dirty;
            if ny > sy.wrapping_sub(y) {
                ny = sy.wrapping_sub(y);
            }
            if bs.is_null() || (*wp).sync_dirty_size != sy {
                if !bs.is_null() && (*wp).sync_dirty_size != sy {
                    y = 0 as u_int;
                    ny = sy;
                }
                free(bs as *mut ::core::ffi::c_void);
                (*wp).sync_dirty = calloc(
                    (sy.wrapping_add(7 as u_int) >> 3 as ::core::ffi::c_int) as size_t,
                    ::core::mem::size_of::<bitstr_t>(),
                ) as *mut bitstr_t;
                bs = (*wp).sync_dirty;
                if bs.is_null() {
                    fatal(b"bit_alloc failed\0".as_ptr() as *const ::core::ffi::c_char);
                }
                (*wp).sync_dirty_size = sy;
            }
            let mut _name: *mut bitstr_t = bs;
            let mut _start: ::core::ffi::c_int = y as ::core::ffi::c_int;
            let mut _stop: ::core::ffi::c_int =
                y.wrapping_add(ny).wrapping_sub(1 as u_int) as ::core::ffi::c_int;
            while _start <= _stop {
                *_name.offset((_start >> 3 as ::core::ffi::c_int) as isize) = (*_name
                    .offset((_start >> 3 as ::core::ffi::c_int) as isize)
                    as ::core::ffi::c_int
                    | (1 as ::core::ffi::c_int) << (_start & 0x7 as ::core::ffi::c_int))
                    as bitstr_t;
                _start += 1;
            }
        }
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_should_draw_line(
    mut ctx: *mut screen_write_ctx,
    mut y: u_int,
) -> ::core::ffi::c_int {
    return screen_write_should_draw_lines(ctx, y, 1 as u_int);
}
unsafe extern "C" fn screen_write_initctx(
    mut ctx: *mut screen_write_ctx,
    mut ttyctx: *mut tty_ctx,
    mut is_sync: ::core::ffi::c_int,
    mut check_obscured: ::core::ffi::c_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut palette: *mut colour_palette = ::core::ptr::null_mut::<colour_palette>();
    memset(
        ttyctx as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<tty_ctx>(),
    );
    (*ttyctx).s = s;
    (*ttyctx).sx = (*(*s).grid).sx;
    (*ttyctx).sy = (*(*s).grid).sy;
    (*ttyctx).ocx = (*s).cx;
    (*ttyctx).ocy = (*s).cy;
    (*ttyctx).orlower = (*s).rlower;
    (*ttyctx).orupper = (*s).rupper;
    if check_obscured != 0 && screen_write_pane_is_obscured(ctx) != 0 {
        (*ttyctx).flags |= TTY_CTX_PANE_OBSCURED;
    }
    memcpy(
        &raw mut (*ttyctx).defaults as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*ttyctx).style_ctx.defaults = &raw mut (*ttyctx).defaults;
    (*ttyctx).style_ctx.hyperlinks = (*(*ctx).s).hyperlinks;
    if (*ctx).init_ctx_cb.is_some() {
        (*ctx).init_ctx_cb.expect("non-null function pointer")(ctx, ttyctx);
        if !(*ttyctx).style_ctx.palette.is_null() {
            palette = (*ttyctx).style_ctx.palette;
            if (*ttyctx).defaults.fg == 8 as ::core::ffi::c_int {
                (*ttyctx).defaults.fg = (*palette).fg;
            }
            if (*ttyctx).defaults.bg == 8 as ::core::ffi::c_int {
                (*ttyctx).defaults.bg = (*palette).bg;
            }
        }
    } else {
        (*ttyctx).redraw_cb =
            Some(screen_write_redraw_cb as unsafe extern "C" fn(*const tty_ctx) -> ())
                as tty_ctx_redraw_cb;
        if !(*ctx).wp.is_null() {
            tty_default_colours(
                &raw mut (*ttyctx).defaults,
                (*ctx).wp,
                &raw mut (*ttyctx).style_ctx.dim,
            );
            (*ttyctx).style_ctx.palette = &raw mut (*(*ctx).wp).palette;
            (*ttyctx).set_client_cb = Some(
                screen_write_set_client_cb
                    as unsafe extern "C" fn(*mut tty_ctx, *mut client) -> ::core::ffi::c_int,
            ) as tty_ctx_set_client_cb;
            (*ttyctx).arg = (*ctx).wp as *mut ::core::ffi::c_void;
        }
    }
    if !(*ctx).flags & SCREEN_WRITE_SYNC != 0 {
        if !(*ctx).wp.is_null()
            && ((*ctx).wp != (*(*(*ctx).wp).window).active
                || (*(*ctx).wp).screen != &raw mut (*(*ctx).wp).base)
        {
            (*ttyctx).flags |= TTY_CTX_SYNC;
        } else {
            if (*ctx).wp.is_null() {
                (*ttyctx).flags |= TTY_CTX_OVERLAY_SYNC;
            }
            if is_sync != 0 {
                (*ttyctx).flags |= TTY_CTX_SYNC;
            }
        }
        tty_write(
            Some(tty_cmd_syncstart as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            ttyctx,
        );
        (*ctx).flags |= SCREEN_WRITE_SYNC;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_make_list(mut s: *mut screen) {
    let mut y: u_int = 0;
    (*s).write_list = xcalloc(
        (*(*s).grid).sy as size_t,
        ::core::mem::size_of::<screen_write_cline>(),
    ) as *mut screen_write_cline;
    y = 0 as u_int;
    while y < (*(*s).grid).sy {
        (*(*s).write_list.offset(y as isize)).items.tqh_first =
            ::core::ptr::null_mut::<screen_write_citem>();
        (*(*s).write_list.offset(y as isize)).items.tqh_last =
            &raw mut (*(*s).write_list.offset(y as isize)).items.tqh_first;
        y = y.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_free_list(mut s: *mut screen) {
    let mut cl: *mut screen_write_cline = ::core::ptr::null_mut::<screen_write_cline>();
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut ci1: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut y: u_int = 0;
    y = 0 as u_int;
    while y < (*(*s).grid).sy {
        cl = (*s).write_list.offset(y as isize) as *mut screen_write_cline;
        ci = (*cl).items.tqh_first;
        while !ci.is_null() && {
            ci1 = (*ci).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*ci).entry.tqe_next.is_null() {
                (*(*ci).entry.tqe_next).entry.tqe_prev = (*ci).entry.tqe_prev;
            } else {
                (*cl).items.tqh_last = (*ci).entry.tqe_prev;
            }
            *(*ci).entry.tqe_prev = (*ci).entry.tqe_next;
            screen_write_free_citem(ci);
            ci = ci1;
        }
        free((*cl).data as *mut ::core::ffi::c_void);
        y = y.wrapping_add(1);
    }
    free((*s).write_list as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn screen_write_init(mut ctx: *mut screen_write_ctx, mut s: *mut screen) {
    memset(
        ctx as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<screen_write_ctx>(),
    );
    (*ctx).s = s;
    if (*(*ctx).s).write_list.is_null() {
        screen_write_make_list((*ctx).s);
    }
    (*ctx).item = screen_write_get_citem() as *mut screen_write_citem;
    (*ctx).scrolled = 0 as u_int;
    (*ctx).bg = 8 as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_start_pane(
    mut ctx: *mut screen_write_ctx,
    mut wp: *mut window_pane,
    mut s: *mut screen,
) {
    if s.is_null() {
        s = (*wp).screen;
    }
    screen_write_init(ctx, s);
    (*ctx).wp = wp as *mut window_pane;
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: size %ux%u, pane %%%u (at %u,%u)\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_start_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*(*ctx).s).grid).sx,
            (*(*(*ctx).s).grid).sy,
            (*wp).id.get(),
            (*wp).xoff,
            (*wp).yoff,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_start_callback(
    mut ctx: *mut screen_write_ctx,
    mut s: *mut screen,
    mut cb: screen_write_init_ctx_cb,
    mut arg: *mut ::core::ffi::c_void,
) {
    screen_write_init(ctx, s);
    (*ctx).init_ctx_cb = cb;
    (*ctx).arg = arg;
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: size %ux%u, with callback\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_start_callback\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*(*ctx).s).grid).sx,
            (*(*(*ctx).s).grid).sy,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_start(mut ctx: *mut screen_write_ctx, mut s: *mut screen) {
    screen_write_init(ctx, s);
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: size %ux%u, no pane\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_start\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*(*ctx).s).grid).sx,
            (*(*(*ctx).s).grid).sy,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_stop(mut ctx: *mut screen_write_ctx) {
    screen_write_collect_end(ctx);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_stop\0".as_ptr() as *const ::core::ffi::c_char,
    );
    screen_write_free_citem((*ctx).item);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_reset(mut ctx: *mut screen_write_ctx) {
    let mut s: *mut screen = (*ctx).s;
    screen_reset_tabs(s);
    screen_write_scrollregion(ctx, 0 as u_int, (*(*s).grid).sy.wrapping_sub(1 as u_int));
    (*s).mode = MODE_CURSOR | MODE_WRAP;
    if options_get_number(
        global_options,
        b"extended-keys\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 2 as ::core::ffi::c_longlong
    {
        (*s).mode = (*s).mode & !EXTENDED_KEY_MODES | MODE_KEYS_EXTENDED;
    }
    screen_write_clearscreen(ctx, 8 as u_int);
    screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_putc(
    mut ctx: *mut screen_write_ctx,
    mut gcp: *const grid_cell,
    mut ch: u_char,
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
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        gcp as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    utf8_set(&raw mut gc.data, ch);
    screen_write_cell(ctx, &raw mut gc);
}
/// What a screen writer reads next out of a formatted message.
enum MessageUnit {
    /// A complete multi-byte character, now held in the caller's `utf8_data`.
    Character,
    /// A single byte, which the writers judge on its own value.
    Byte(u8),
}

/// Splits a formatted message the way the screen writers read it: a complete
/// multi-byte character at a time, otherwise one byte at a time.
///
/// The message ends at its first NUL, because the C string `xvasprintf`
/// produced is what these writers used to walk. A character whose continuation
/// bytes run past the end of the message ends the walk, so a truncated
/// character is never half-printed; one that decodes to nothing usable is
/// dropped and the walk goes on.
struct MessageUnits<'a> {
    rest: &'a [u8],
}

impl<'a> MessageUnits<'a> {
    fn new(message: &'a [u8]) -> Self {
        Self {
            rest: c_string_bytes(message),
        }
    }

    /// # Safety
    /// `character` is handed to the UTF-8 decoder, which writes through it.
    unsafe fn next(&mut self, character: &mut utf8_data) -> Option<MessageUnit> {
        loop {
            let (&leader, continuation) = self.rest.split_first()?;
            if leader <= 0x7f
                || unsafe { utf8_open(character, leader) }.0 != utf8_state::UTF8_MORE.0
            {
                self.rest = continuation;
                return Some(MessageUnit::Byte(leader));
            }

            // `utf8_open` reported how many bytes the character needs in total.
            if continuation.len() < usize::from(character.size) - 1 {
                self.rest = &[];
                return None;
            }

            let mut state = utf8_state::UTF8_MORE;
            let mut used = 0;
            for &byte in continuation {
                used += 1;
                state = unsafe { utf8_append(character, byte) };
                if state.0 != utf8_state::UTF8_MORE.0 {
                    break;
                }
            }
            self.rest = &continuation[used..];
            if state.0 == utf8_state::UTF8_DONE.0 {
                return Some(MessageUnit::Character);
            }
        }
    }
}

/// Whether a lone byte is one the writers put on screen as a single column.
fn prints_as_one_column(byte: u8) -> bool {
    byte == b'\t' || (0x1f < byte && byte < 0x7f)
}

/// Columns the message would take on screen, without writing anything.
///
/// Only what the writers actually print counts: a decoded character's own
/// width, or a single column for a tab or printable ASCII byte.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_strlen(build: impl FnOnce(&mut ByteWriter)) -> size_t {
    let message =
        try_build_bytes(build).unwrap_or_else(|_| unsafe { fatal(c"xvasprintf".as_ptr()) });

    let mut character: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut units = MessageUnits::new(&message);
    let mut size: size_t = 0 as size_t;
    while let Some(unit) = unsafe { units.next(&mut character) } {
        match unit {
            MessageUnit::Character => size = size.wrapping_add(character.width as size_t),
            MessageUnit::Byte(byte) if prints_as_one_column(byte) => size = size.wrapping_add(1),
            MessageUnit::Byte(_) => {}
        }
    }
    size
}
/// Word-wraps one message into `lines` lines of `width` columns starting at
/// column `cx`, and reports whether all of it fitted.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_text(
    mut ctx: *mut screen_write_ctx,
    mut cx: u_int,
    mut width: u_int,
    mut lines: u_int,
    mut more: ::core::ffi::c_int,
    mut gcp: *const grid_cell,
    build: impl FnOnce(&mut ByteWriter),
) -> ::core::ffi::c_int {
    let mut s: *mut screen = (*ctx).s;
    let mut cy: u_int = (*s).cy;
    let mut i: u_int = 0;
    let mut end: u_int = 0;
    let mut next: u_int = 0;
    let mut idx: u_int = 0 as u_int;
    let mut at: u_int = 0;
    let mut left: u_int = 0;
    let mut text: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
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
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        gcp as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    // `utf8_fromcstr` still owns its result through the C allocator, so the
    // message is handed over as a C string and the array is freed below.
    let message = build_c_string_or_fatal(build);
    text = utf8_fromcstr(message.as_ptr());
    left = cx.wrapping_add(width).wrapping_sub((*s).cx);
    loop {
        at = 0 as u_int;
        end = idx;
        while (*text.offset(end as isize)).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            if (*text.offset(end as isize)).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
                && (*text.offset(end as isize)).data[0usize] as ::core::ffi::c_int
                    == '\n' as ::core::ffi::c_int
            {
                break;
            }
            if at.wrapping_add((*text.offset(end as isize)).width as u_int) > left {
                break;
            }
            at = at.wrapping_add((*text.offset(end as isize)).width as u_int);
            end = end.wrapping_add(1);
        }
        if (*text.offset(end as isize)).size as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            next = end;
        } else if (*text.offset(end as isize)).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
            && (*text.offset(end as isize)).data[0usize] as ::core::ffi::c_int
                == '\n' as ::core::ffi::c_int
        {
            next = end.wrapping_add(1 as u_int);
        } else if (*text.offset(end as isize)).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
            && (*text.offset(end as isize)).data[0usize] as ::core::ffi::c_int
                == ' ' as ::core::ffi::c_int
        {
            next = end.wrapping_add(1 as u_int);
        } else {
            i = end;
            while i > idx {
                if (*text.offset(i as isize)).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
                    && (*text.offset(i as isize)).data[0usize] as ::core::ffi::c_int
                        == ' ' as ::core::ffi::c_int
                {
                    break;
                }
                i = i.wrapping_sub(1);
            }
            if i != idx {
                next = i.wrapping_add(1 as u_int);
                end = i;
            } else {
                next = end;
            }
        }
        i = idx;
        while i < end {
            utf8_copy(&raw mut gc.data, text.offset(i as isize));
            screen_write_cell(ctx, &raw mut gc);
            i = i.wrapping_add(1);
        }
        idx = next;
        if (*s).cy == cy.wrapping_add(lines).wrapping_sub(1 as u_int)
            || (*text.offset(idx as isize)).size as ::core::ffi::c_int == 0 as ::core::ffi::c_int
        {
            break;
        }
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        left = width;
    }
    if (*s).cy == cy.wrapping_add(lines).wrapping_sub(1 as u_int)
        && (more == 0 || (*s).cx == cx.wrapping_add(width))
        || (*text.offset(idx as isize)).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int
    {
        free(text as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    free(text as *mut ::core::ffi::c_void);
    if more == 0 || (*s).cx == cx.wrapping_add(width) {
        screen_write_cursormove(
            ctx,
            cx as ::core::ffi::c_int,
            (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
    }
    return 1 as ::core::ffi::c_int;
}
/// Builds one message and writes it with no column bound.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_puts(
    ctx: *mut screen_write_ctx,
    gcp: *const grid_cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    screen_write_nputs(ctx, -1 as ssize_t, gcp, build);
}

/// Builds one message and writes it within `maxlen` columns.
///
/// # Safety
/// Same requirement on `build` as [`screen_write_puts`].
pub(crate) unsafe fn screen_write_nputs(
    ctx: *mut screen_write_ctx,
    maxlen: ssize_t,
    gcp: *const grid_cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    let message =
        try_build_bytes(build).unwrap_or_else(|_| unsafe { fatal(c"xvasprintf".as_ptr()) });
    screen_write_nputs_bytes(ctx, maxlen, gcp, &message);
}

/// Whether `maxlen` bounds the write and `wanted` more columns would cross it.
/// A `maxlen` of zero or below is no bound at all.
fn crosses_column_bound(maxlen: ssize_t, size: size_t, wanted: size_t) -> bool {
    maxlen > 0 as ssize_t && size.wrapping_add(wanted) > maxlen as size_t
}

/// Writes an already-assembled message, the successor of `screen_write_vnputs`:
/// the whole message exists before any of it reaches the screen, so this takes
/// the finished bytes rather than a way to keep producing them.
///
/// Writing starts from `gcp` and carries its own changes along: `\001` toggles
/// the alternate character set, `\n` starts a new line, and a decoded character
/// is printed through the same cell. A character that would cross `maxlen` is
/// not printed at all; the remaining columns are padded with spaces so no half
/// of a wide character is left behind.
pub(crate) unsafe fn screen_write_nputs_bytes(
    ctx: *mut screen_write_ctx,
    maxlen: ssize_t,
    gcp: *const grid_cell,
    message: &[u8],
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
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        gcp as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );

    let mut units = MessageUnits::new(message);
    let mut size: size_t = 0 as size_t;
    while let Some(unit) = units.next(&mut gc.data) {
        match unit {
            MessageUnit::Character => {
                let width = gc.data.width as size_t;
                if crosses_column_bound(maxlen, size, width) {
                    while size < maxlen as size_t {
                        screen_write_putc(ctx, &raw mut gc, ' ' as u_char);
                        size = size.wrapping_add(1);
                    }
                    break;
                }
                size = size.wrapping_add(width);
                screen_write_cell(ctx, &raw mut gc);
            }
            MessageUnit::Byte(byte) => {
                if crosses_column_bound(maxlen, size, 1 as size_t) {
                    break;
                }
                if byte == 0x01 {
                    gc.attr = (gc.attr as ::core::ffi::c_int ^ GRID_ATTR_CHARSET) as u_short;
                } else if byte == b'\n' {
                    screen_write_linefeed(ctx, 0 as ::core::ffi::c_int, 8 as u_int);
                    screen_write_carriagereturn(ctx);
                } else if prints_as_one_column(byte) {
                    size = size.wrapping_add(1);
                    screen_write_putc(ctx, &raw mut gc, byte);
                }
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_fast_copy(
    mut ctx: *mut screen_write_ctx,
    mut src: *mut screen,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut gd: *mut grid = (*src).grid;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut sgl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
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
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut xoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut yoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    if nx == 0 as u_int || ny == 0 as u_int {
        return;
    }
    if !wp.is_null() {
        xoff = (*wp).xoff;
        yoff = (*wp).yoff;
    }
    yy = py;
    while yy < py.wrapping_add(ny) {
        if yy >= (*gd).hsize.wrapping_add((*gd).sy) {
            break;
        }
        (*s).cx = cx;
        screen_write_initctx(
            ctx,
            &raw mut ttyctx,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        r = window_visible_ranges(
            wp,
            (xoff as u_int).wrapping_add((*s).cx) as ::core::ffi::c_int,
            (*s).cy.wrapping_add(yoff as u_int) as ::core::ffi::c_int,
            nx,
            ::core::ptr::null_mut::<visible_ranges>(),
        );
        xx = px;
        while xx < px.wrapping_add(nx) {
            gl = grid_get_line(gd, yy);
            sgl = grid_get_line((*s).grid, (*s).cy);
            if xx >= (*gl).cellsize as u_int && (*s).cx >= (*sgl).cellsize as u_int {
                break;
            }
            grid_get_cell(gd, xx, yy, &raw mut gc);
            if xx.wrapping_add(gc.data.width as u_int) > px.wrapping_add(nx) {
                break;
            }
            grid_view_set_cell((*s).grid, (*s).cx, (*s).cy, &raw mut gc);
            if window_position_is_visible(r, (xoff as u_int).wrapping_add((*s).cx)) == 0 {
                break;
            }
            ttyctx.cell = &raw mut gc;
            ttyctx.flags &= TTY_CTX_OVERLAY_SYNC | TTY_CTX_SYNC;
            tty_write(
                Some(tty_cmd_cell as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
                &raw mut ttyctx,
            );
            ttyctx.ocx = ttyctx.ocx.wrapping_add(1);
            (*s).cx = (*s).cx.wrapping_add(1);
            xx = xx.wrapping_add(1);
        }
        (*s).cy = (*s).cy.wrapping_add(1);
        yy = yy.wrapping_add(1);
    }
    (*s).cx = cx;
    (*s).cy = cy;
}
unsafe extern "C" fn screen_write_box_border_set(
    mut lines: box_lines,
    mut cell_type: ::core::ffi::c_int,
    mut gc: *mut grid_cell,
) {
    match lines {
        box_lines::BOX_LINES_DOUBLE => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_double_borders(cell_type));
        }
        box_lines::BOX_LINES_HEAVY => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_heavy_borders(cell_type));
        }
        box_lines::BOX_LINES_ROUNDED => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_rounded_borders(cell_type));
        }
        box_lines::BOX_LINES_SIMPLE => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_set(
                &raw mut (*gc).data,
                SIMPLE_BORDERS[cell_type as usize] as u_char,
            );
        }
        box_lines::BOX_LINES_PADDED => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_set(
                &raw mut (*gc).data,
                PADDED_BORDERS[cell_type as usize] as u_char,
            );
        }
        box_lines::BOX_LINES_SINGLE | box_lines::BOX_LINES_DEFAULT => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
            utf8_set(
                &raw mut (*gc).data,
                CELL_BORDERS[cell_type as usize] as u_char,
            );
        }
        box_lines::BOX_LINES_NONE | _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_hline(
    mut ctx: *mut screen_write_ctx,
    mut nx: u_int,
    mut left: ::core::ffi::c_int,
    mut right: ::core::ffi::c_int,
    mut lines: box_lines,
    mut border_gc: *const grid_cell,
) {
    let mut s: *mut screen = (*ctx).s;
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
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut i: u_int = 0;
    cx = (*s).cx;
    cy = (*s).cy;
    if !border_gc.is_null() {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            border_gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    } else {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
    if left != 0 {
        screen_write_box_border_set(lines, CELL_URD, &raw mut gc);
    } else {
        screen_write_box_border_set(lines, CELL_LR, &raw mut gc);
    }
    screen_write_cell(ctx, &raw mut gc);
    screen_write_box_border_set(lines, CELL_LR, &raw mut gc);
    i = 1 as u_int;
    while i < nx.wrapping_sub(1 as u_int) {
        screen_write_cell(ctx, &raw mut gc);
        i = i.wrapping_add(1);
    }
    if right != 0 {
        screen_write_box_border_set(lines, CELL_ULD, &raw mut gc);
    } else {
        screen_write_box_border_set(lines, CELL_LR, &raw mut gc);
    }
    screen_write_cell(ctx, &raw mut gc);
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_vline(
    mut ctx: *mut screen_write_ctx,
    mut ny: u_int,
    mut top: ::core::ffi::c_int,
    mut bottom: ::core::ffi::c_int,
    mut gcp: *const grid_cell,
) {
    let mut s: *mut screen = (*ctx).s;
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
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut i: u_int = 0;
    cx = (*s).cx;
    cy = (*s).cy;
    if !gcp.is_null() {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            gcp as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    } else {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
    screen_write_putc(
        ctx,
        &raw mut gc,
        (if top != 0 {
            'w' as ::core::ffi::c_int
        } else {
            'x' as ::core::ffi::c_int
        }) as u_char,
    );
    i = 1 as u_int;
    while i < ny.wrapping_sub(1 as u_int) {
        screen_write_set_cursor(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(i) as ::core::ffi::c_int,
        );
        screen_write_putc(ctx, &raw mut gc, 'x' as u_char);
        i = i.wrapping_add(1);
    }
    screen_write_set_cursor(
        ctx,
        cx as ::core::ffi::c_int,
        cy.wrapping_add(ny).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
    );
    screen_write_putc(
        ctx,
        &raw mut gc,
        (if bottom != 0 {
            'v' as ::core::ffi::c_int
        } else {
            'x' as ::core::ffi::c_int
        }) as u_char,
    );
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_menu(
    mut ctx: *mut screen_write_ctx,
    mut menu: *mut menu,
    mut choice: ::core::ffi::c_int,
    mut lines: box_lines,
    mut menu_gc: *const grid_cell,
    mut border_gc: *const grid_cell,
    mut choice_gc: *const grid_cell,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut default_gc: grid_cell = grid_cell {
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
    let mut gc: *const grid_cell = &raw mut default_gc;
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut width: u_int = (*menu).width;
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    cx = (*s).cx;
    cy = (*s).cy;
    memcpy(
        &raw mut default_gc as *mut ::core::ffi::c_void,
        menu_gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    screen_write_box(
        ctx,
        (*menu).width.wrapping_add(4 as u_int),
        (*menu).count.wrapping_add(2 as u_int),
        lines,
        border_gc,
        (*menu).title,
    );
    i = 0 as u_int;
    while i < (*menu).count {
        name = (*(*menu).items.offset(i as isize)).name;
        if name.is_null() {
            screen_write_cursormove(
                ctx,
                cx as ::core::ffi::c_int,
                cy.wrapping_add(1 as u_int).wrapping_add(i) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_hline(
                ctx,
                width.wrapping_add(4 as u_int),
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                lines,
                border_gc,
            );
        } else {
            if choice >= 0 as ::core::ffi::c_int
                && i == choice as u_int
                && *name as ::core::ffi::c_int != '-' as ::core::ffi::c_int
            {
                gc = choice_gc;
            }
            screen_write_cursormove(
                ctx,
                cx.wrapping_add(1 as u_int) as ::core::ffi::c_int,
                cy.wrapping_add(1 as u_int).wrapping_add(i) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            j = 0 as u_int;
            while j < width.wrapping_add(2 as u_int) {
                screen_write_putc(ctx, gc, ' ' as u_char);
                j = j.wrapping_add(1);
            }
            screen_write_cursormove(
                ctx,
                cx.wrapping_add(2 as u_int) as ::core::ffi::c_int,
                cy.wrapping_add(1 as u_int).wrapping_add(i) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if *name as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
                default_gc.attr =
                    (default_gc.attr as ::core::ffi::c_int | GRID_ATTR_DIM) as u_short;
                format_draw(
                    ctx,
                    gc,
                    width,
                    name.offset(1 as ::core::ffi::c_int as isize),
                    ::core::ptr::null_mut::<style_ranges>(),
                    0 as ::core::ffi::c_int,
                );
                default_gc.attr =
                    (default_gc.attr as ::core::ffi::c_int & !GRID_ATTR_DIM) as u_short;
            } else {
                format_draw(
                    ctx,
                    gc,
                    width,
                    name,
                    ::core::ptr::null_mut::<style_ranges>(),
                    0 as ::core::ffi::c_int,
                );
                gc = &raw mut default_gc;
            }
        }
        i = i.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_box(
    mut ctx: *mut screen_write_ctx,
    mut nx: u_int,
    mut ny: u_int,
    mut lines: box_lines,
    mut gcp: *const grid_cell,
    mut title: *const ::core::ffi::c_char,
) {
    let mut s: *mut screen = (*ctx).s;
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
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut i: u_int = 0;
    cx = (*s).cx;
    cy = (*s).cy;
    if !gcp.is_null() {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            gcp as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    } else {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
    gc.flags = (gc.flags as ::core::ffi::c_int | GRID_FLAG_NOPALETTE) as u_char;
    screen_write_box_border_set(lines, CELL_RD, &raw mut gc);
    screen_write_cell(ctx, &raw mut gc);
    screen_write_box_border_set(lines, CELL_LR, &raw mut gc);
    i = 1 as u_int;
    while i < nx.wrapping_sub(1 as u_int) {
        screen_write_cell(ctx, &raw mut gc);
        i = i.wrapping_add(1);
    }
    screen_write_box_border_set(lines, CELL_LD, &raw mut gc);
    screen_write_cell(ctx, &raw mut gc);
    screen_write_set_cursor(
        ctx,
        cx as ::core::ffi::c_int,
        cy.wrapping_add(ny).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
    );
    screen_write_box_border_set(lines, CELL_RU, &raw mut gc);
    screen_write_cell(ctx, &raw mut gc);
    screen_write_box_border_set(lines, CELL_LR, &raw mut gc);
    i = 1 as u_int;
    while i < nx.wrapping_sub(1 as u_int) {
        screen_write_cell(ctx, &raw mut gc);
        i = i.wrapping_add(1);
    }
    screen_write_box_border_set(lines, CELL_LU, &raw mut gc);
    screen_write_cell(ctx, &raw mut gc);
    screen_write_box_border_set(lines, CELL_UD, &raw mut gc);
    i = 1 as u_int;
    while i < ny.wrapping_sub(1 as u_int) {
        screen_write_set_cursor(
            ctx,
            cx as ::core::ffi::c_int,
            cy.wrapping_add(i) as ::core::ffi::c_int,
        );
        screen_write_cell(ctx, &raw mut gc);
        screen_write_set_cursor(
            ctx,
            cx.wrapping_add(nx).wrapping_sub(1 as u_int) as ::core::ffi::c_int,
            cy.wrapping_add(i) as ::core::ffi::c_int,
        );
        screen_write_cell(ctx, &raw mut gc);
        i = i.wrapping_add(1);
    }
    if !title.is_null() {
        gc.attr = (gc.attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
        screen_write_cursormove(
            ctx,
            cx.wrapping_add(2 as u_int) as ::core::ffi::c_int,
            cy as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        format_draw(
            ctx,
            &raw mut gc,
            nx.wrapping_sub(4 as u_int),
            title,
            ::core::ptr::null_mut::<style_ranges>(),
            0 as ::core::ffi::c_int,
        );
    }
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_preview(
    mut ctx: *mut screen_write_ctx,
    mut src: *mut screen,
    mut nx: u_int,
    mut ny: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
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
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    cx = (*s).cx;
    cy = (*s).cy;
    if (*src).mode & MODE_CURSOR != 0 {
        px = (*src).cx;
        if px < nx.wrapping_div(3 as u_int) {
            px = 0 as u_int;
        } else {
            px = px.wrapping_sub(nx.wrapping_div(3 as u_int));
        }
        if px.wrapping_add(nx) > (*(*src).grid).sx {
            if nx > (*(*src).grid).sx {
                px = 0 as u_int;
            } else {
                px = (*(*src).grid).sx.wrapping_sub(nx);
            }
        }
        py = (*src).cy;
        if py < ny.wrapping_div(3 as u_int) {
            py = 0 as u_int;
        } else {
            py = py.wrapping_sub(ny.wrapping_div(3 as u_int));
        }
        if py.wrapping_add(ny) > (*(*src).grid).sy {
            if ny > (*(*src).grid).sy {
                py = 0 as u_int;
            } else {
                py = (*(*src).grid).sy.wrapping_sub(ny);
            }
        }
    } else {
        px = 0 as u_int;
        py = 0 as u_int;
    }
    screen_write_fast_copy(ctx, src, px, (*(*src).grid).hsize.wrapping_add(py), nx, ny);
    if (*src).mode & MODE_CURSOR != 0 {
        grid_view_get_cell((*src).grid, (*src).cx, (*src).cy, &raw mut gc);
        gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_REVERSE) as u_short;
        screen_write_set_cursor(
            ctx,
            cx.wrapping_add((*src).cx.wrapping_sub(px)) as ::core::ffi::c_int,
            cy.wrapping_add((*src).cy.wrapping_sub(py)) as ::core::ffi::c_int,
        );
        screen_write_cell(ctx, &raw mut gc);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_mode_set(
    mut ctx: *mut screen_write_ctx,
    mut mode: ::core::ffi::c_int,
) {
    let mut s: *mut screen = (*ctx).s;
    (*s).mode |= mode;
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_mode_set\0".as_ptr() as *const ::core::ffi::c_char,
            screen_mode_to_string(mode),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_mode_clear(
    mut ctx: *mut screen_write_ctx,
    mut mode: ::core::ffi::c_int,
) {
    let mut s: *mut screen = (*ctx).s;
    (*s).mode &= !mode;
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_mode_clear\0".as_ptr() as *const ::core::ffi::c_char,
            screen_mode_to_string(mode),
        );
    }
}
pub(crate) unsafe fn screen_write_handle_synchronized_output_due(
    wp: *mut window_pane,
    due: DueDeadline,
) {
    let Some(key) = (*wp).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    log_debug(
        b"%s: %%%u sync timer expired\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_handle_synchronized_output_due\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
    if (*wp).base.mode & MODE_SYNC != 0 {
        (*wp).base.mode &= !MODE_SYNC;
        screen_write_flush_dirty(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_start_sync(mut wp: *mut window_pane) {
    if wp.is_null() {
        return;
    }
    (*wp).base.mode |= MODE_SYNC;
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    let order = (*wp)
        .sync_deadline_order
        .expect("registered pane has no synchronized-output deadline order");
    model
        .try_arm(
            DeadlineOwner::Pane(key),
            DeadlineKind::PaneSynchronizedOutput,
            order,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    log_debug(
        b"%s: %%%u started sync mode\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_start_sync\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_stop_sync(mut wp: *mut window_pane) {
    if wp.is_null() || !(*wp).base.mode & MODE_SYNC != 0 {
        return;
    }
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    model.disarm(
        DeadlineOwner::Pane(key),
        DeadlineKind::PaneSynchronizedOutput,
    );
    (*wp).base.mode &= !MODE_SYNC;
    screen_write_flush_dirty(wp);
    log_debug(
        b"%s: %%%u stopped sync mode\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_stop_sync\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_end_sync(mut ctx: *mut screen_write_ctx) {
    let mut wp: *mut window_pane = (*ctx).wp;
    if wp.is_null() {
        return;
    }
    if (*wp).base.mode & MODE_SYNC != 0 {
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_end_sync\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    screen_write_stop_sync(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cursorup(mut ctx: *mut screen_write_ctx, mut ny: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    if ny == 0 as u_int {
        ny = 1 as u_int;
    }
    if cy < (*s).rupper {
        if ny > cy {
            ny = cy;
        }
    } else if ny > cy.wrapping_sub((*s).rupper) {
        ny = cy.wrapping_sub((*s).rupper);
    }
    if cx == (*(*s).grid).sx {
        cx = cx.wrapping_sub(1);
    }
    cy = cy.wrapping_sub(ny);
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cursordown(mut ctx: *mut screen_write_ctx, mut ny: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    if ny == 0 as u_int {
        ny = 1 as u_int;
    }
    if cy > (*s).rlower {
        if ny > (*(*s).grid).sy.wrapping_sub(1 as u_int).wrapping_sub(cy) {
            ny = (*(*s).grid).sy.wrapping_sub(1 as u_int).wrapping_sub(cy);
        }
    } else if ny > (*s).rlower.wrapping_sub(cy) {
        ny = (*s).rlower.wrapping_sub(cy);
    }
    if cx == (*(*s).grid).sx {
        cx = cx.wrapping_sub(1);
    } else if ny == 0 as u_int {
        return;
    }
    cy = cy.wrapping_add(ny);
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cursorright(mut ctx: *mut screen_write_ctx, mut nx: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    if nx == 0 as u_int {
        nx = 1 as u_int;
    }
    if nx > (*(*s).grid).sx.wrapping_sub(1 as u_int).wrapping_sub(cx) {
        nx = (*(*s).grid).sx.wrapping_sub(1 as u_int).wrapping_sub(cx);
    }
    if nx == 0 as u_int {
        return;
    }
    cx = cx.wrapping_add(nx);
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cursorleft(mut ctx: *mut screen_write_ctx, mut nx: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    if nx == 0 as u_int {
        nx = 1 as u_int;
    }
    if nx > cx {
        nx = cx;
    }
    if nx == 0 as u_int {
        return;
    }
    cx = cx.wrapping_sub(nx);
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_backspace(mut ctx: *mut screen_write_ctx) {
    let mut s: *mut screen = (*ctx).s;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    if cx == 0 as u_int {
        if cy == 0 as u_int {
            return;
        }
        gl = grid_get_line(
            (*s).grid,
            (*(*s).grid).hsize.wrapping_add(cy).wrapping_sub(1 as u_int),
        );
        if (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED != 0 {
            cy = cy.wrapping_sub(1);
            cx = (*(*s).grid).sx.wrapping_sub(1 as u_int);
        }
    } else {
        cx = cx.wrapping_sub(1);
    }
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
}
unsafe extern "C" fn screen_write_cell_is_single(mut gc: *const grid_cell) -> ::core::ffi::c_int {
    if (*gc).data.width as ::core::ffi::c_int != 1 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc).data.size as ::core::ffi::c_int != 1 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if (*(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int)
        < 0x20 as ::core::ffi::c_int
        || *(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int
            == 0x7f as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_CLEARED != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_TAB != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_redraw_line(
    mut ctx: *mut screen_write_ctx,
    mut ttyctx: *mut tty_ctx,
    mut yy: u_int,
) {
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut s: *mut screen = (*ctx).s;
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
    let mut ngc: grid_cell = grid_cell {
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
    let mut sx: u_int = (*(*s).grid).sx;
    let mut cx: u_int = 0;
    let mut i: u_int = 0;
    let mut xoff: ::core::ffi::c_int = (*wp).xoff;
    let mut yoff: ::core::ffi::c_int = (*wp).yoff;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    r = window_visible_ranges(
        wp,
        xoff,
        (yoff as u_int).wrapping_add(yy) as ::core::ffi::c_int,
        sx,
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r).ranges.offset(i as isize);
        if (*ri).nx != 0 as u_int {
            cx = (*ri).px.wrapping_sub(xoff as u_int);
            if cx < sx {
                if cx.wrapping_add((*ri).nx) > sx {
                    (*ttyctx).c2rust_unnamed.n = sx.wrapping_sub(cx);
                } else {
                    (*ttyctx).c2rust_unnamed.n = (*ri).nx;
                }
                if (*ttyctx).c2rust_unnamed.n != 0 as u_int {
                    (*ttyctx).ocx = cx;
                    (*ttyctx).ocy = yy;
                    if (*ttyctx).c2rust_unnamed.n != 1 as u_int {
                        tty_write(
                            Some(
                                tty_cmd_redrawline
                                    as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                            ),
                            ttyctx,
                        );
                    } else {
                        grid_view_get_cell((*s).grid, cx, yy, &raw mut gc);
                        if screen_write_cell_is_single(&raw mut gc) == 0 {
                            tty_write(
                                Some(
                                    tty_cmd_redrawline
                                        as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                                ),
                                ttyctx,
                            );
                        } else {
                            if !(gc.flags as ::core::ffi::c_int) & GRID_FLAG_SELECTED != 0 {
                                (*ttyctx).cell = &raw mut gc;
                            } else {
                                screen_select_cell(s, &raw mut ngc, &raw mut gc);
                                (*ttyctx).cell = &raw mut ngc;
                            }
                            tty_write(
                                Some(
                                    tty_cmd_cell
                                        as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                                ),
                                ttyctx,
                            );
                        }
                    }
                }
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn screen_write_flush_dirty(mut wp: *mut window_pane) {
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
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut s: *mut screen = &raw mut (*wp).base;
    let mut y: u_int = 0;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut lines: u_int = 0 as u_int;
    if (*wp).sync_dirty.is_null() {
        return;
    }
    screen_write_start_pane(&raw mut ctx, wp, s);
    screen_write_initctx(
        &raw mut ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    y = 0 as u_int;
    while y < sy {
        if *(*wp)
            .sync_dirty
            .offset((y >> 3 as ::core::ffi::c_int) as isize) as ::core::ffi::c_int
            & (1 as ::core::ffi::c_int) << (y & 0x7 as u_int)
            != 0
        {
            screen_write_redraw_line(&raw mut ctx, &raw mut ttyctx, y);
            lines = lines.wrapping_add(1);
        }
        y = y.wrapping_add(1);
    }
    log_debug(
        b"%s: %%%u had %u dirty lines\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_flush_dirty\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        lines,
    );
    screen_write_stop(&raw mut ctx);
    screen_write_clear_dirty(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clear_dirty(mut wp: *mut window_pane) {
    if !wp.is_null() && !(*wp).sync_dirty.is_null() {
        free((*wp).sync_dirty as *mut ::core::ffi::c_void);
        (*wp).sync_dirty = ::core::ptr::null_mut::<bitstr_t>();
        (*wp).sync_dirty_size = 0 as u_int;
    }
}
unsafe extern "C" fn screen_write_redraw_pane(
    mut ctx: *mut screen_write_ctx,
    mut ttyctx: *mut tty_ctx,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut yy: u_int = 0;
    yy = 0 as u_int;
    while yy < (*(*s).grid).sy {
        screen_write_redraw_line(ctx, ttyctx, yy);
        yy = yy.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_alignmenttest(mut ctx: *mut screen_write_ctx) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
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
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    utf8_set(&raw mut gc.data, 'E' as u_char);
    yy = 0 as u_int;
    while yy < (*(*s).grid).sy {
        xx = 0 as u_int;
        while xx < (*(*s).grid).sx {
            grid_view_set_cell((*s).grid, xx, yy, &raw mut gc);
            xx = xx.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*s).rupper = 0 as u_int;
    (*s).rlower = (*(*s).grid).sy.wrapping_sub(1 as u_int);
    screen_write_collect_clear(ctx, 0 as u_int, (*(*s).grid).sy.wrapping_sub(1 as u_int));
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    if screen_write_should_draw_lines(ctx, 0 as u_int, (*(*s).grid).sy) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_alignmenttest as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_pane(ctx, &raw mut ttyctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_insertcharacter(
    mut ctx: *mut screen_write_ctx,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    if nx == 0 as u_int {
        nx = 1 as u_int;
    }
    if nx > (*(*s).grid).sx.wrapping_sub((*s).cx) {
        nx = (*(*s).grid).sx.wrapping_sub((*s).cx);
    }
    if nx == 0 as u_int {
        return;
    }
    if (*s).cx > (*(*s).grid).sx.wrapping_sub(1 as u_int) {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    grid_view_insert_cells((*s).grid, (*s).cx, (*s).cy, nx, bg);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_insertcharacter\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = nx;
    if screen_write_should_draw_line(ctx, (*s).cy) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_insertcharacter as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_deletecharacter(
    mut ctx: *mut screen_write_ctx,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    if nx == 0 as u_int {
        nx = 1 as u_int;
    }
    if nx > (*(*s).grid).sx.wrapping_sub((*s).cx) {
        nx = (*(*s).grid).sx.wrapping_sub((*s).cx);
    }
    if nx == 0 as u_int {
        return;
    }
    if (*s).cx > (*(*s).grid).sx.wrapping_sub(1 as u_int) {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    grid_view_delete_cells((*s).grid, (*s).cx, (*s).cy, nx, bg);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_deletecharacter\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = nx;
    if screen_write_should_draw_line(ctx, (*s).cy) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_deletecharacter as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearcharacter(
    mut ctx: *mut screen_write_ctx,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    if nx == 0 as u_int {
        nx = 1 as u_int;
    }
    if nx > (*(*s).grid).sx.wrapping_sub((*s).cx) {
        nx = (*(*s).grid).sx.wrapping_sub((*s).cx);
    }
    if nx == 0 as u_int {
        return;
    }
    if (*s).cx > (*(*s).grid).sx.wrapping_sub(1 as u_int) {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    grid_view_clear((*s).grid, (*s).cx, (*s).cy, nx, 1 as u_int, bg);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_clearcharacter\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = nx;
    if screen_write_should_draw_line(ctx, (*s).cy) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_clearcharacter as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_insertline(
    mut ctx: *mut screen_write_ctx,
    mut ny: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sy: u_int = (*(*s).grid).sy;
    if ny == 0 as u_int {
        ny = 1 as u_int;
    }
    if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
        if ny > sy.wrapping_sub((*s).cy) {
            ny = sy.wrapping_sub((*s).cy);
        }
        if ny == 0 as u_int {
            return;
        }
        screen_write_initctx(
            ctx,
            &raw mut ttyctx,
            1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
        );
        ttyctx.bg = bg;
        grid_view_insert_lines(gd, (*s).cy, ny, bg);
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_insertline\0".as_ptr() as *const ::core::ffi::c_char,
        );
        ttyctx.c2rust_unnamed.n = ny;
        if screen_write_should_draw_lines(ctx, (*s).cy, sy.wrapping_sub((*s).cy)) == 0 {
            return;
        }
        if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
            tty_write(
                Some(tty_cmd_insertline as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
                &raw mut ttyctx,
            );
            return;
        }
        screen_write_redraw_pane(ctx, &raw mut ttyctx);
        return;
    }
    if ny > (*s).rlower.wrapping_add(1 as u_int).wrapping_sub((*s).cy) {
        ny = (*s).rlower.wrapping_add(1 as u_int).wrapping_sub((*s).cy);
    }
    if ny == 0 as u_int {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
        grid_view_insert_lines(gd, (*s).cy, ny, bg);
    } else {
        grid_view_insert_lines_region(gd, (*s).rlower, (*s).cy, ny, bg);
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_insertline\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = ny;
    if screen_write_should_draw_lines(
        ctx,
        (*s).cy,
        (*s).rlower.wrapping_add(1 as u_int).wrapping_sub((*s).cy),
    ) == 0
    {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_insertline as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_pane(ctx, &raw mut ttyctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_deleteline(
    mut ctx: *mut screen_write_ctx,
    mut ny: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sy: u_int = (*(*s).grid).sy;
    let mut ry: u_int = 0;
    if ny == 0 as u_int {
        ny = 1 as u_int;
    }
    if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
        if ny > sy.wrapping_sub((*s).cy) {
            ny = sy.wrapping_sub((*s).cy);
        }
        if ny == 0 as u_int {
            return;
        }
        screen_write_initctx(
            ctx,
            &raw mut ttyctx,
            1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
        );
        ttyctx.bg = bg;
        grid_view_delete_lines(gd, (*s).cy, ny, bg);
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_deleteline\0".as_ptr() as *const ::core::ffi::c_char,
        );
        ttyctx.c2rust_unnamed.n = ny;
        ry = (*s)
            .rlower
            .wrapping_add(1 as u_int)
            .wrapping_sub((*s).rupper);
        if screen_write_should_draw_lines(ctx, (*s).rupper, ry) == 0 {
            return;
        }
        if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
            tty_write(
                Some(tty_cmd_deleteline as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
                &raw mut ttyctx,
            );
            return;
        }
        screen_write_redraw_pane(ctx, &raw mut ttyctx);
        return;
    }
    ry = (*s).rlower.wrapping_add(1 as u_int).wrapping_sub((*s).cy);
    if ny > ry {
        ny = ry;
    }
    if ny == 0 as u_int {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
        grid_view_delete_lines(gd, (*s).cy, ny, bg);
    } else {
        grid_view_delete_lines_region(gd, (*s).rlower, (*s).cy, ny, bg);
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_deleteline\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = ny;
    if screen_write_should_draw_lines(ctx, (*s).cy, ry) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_deleteline as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_pane(ctx, &raw mut ttyctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearline(mut ctx: *mut screen_write_ctx, mut bg: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut sx: u_int = (*(*s).grid).sx;
    let mut ci: *mut screen_write_citem = (*ctx).item;
    let mut od: osc133_data = osc133_data {
        prompt_col: 0,
        cmd_col: 0,
        out_start_col: 0,
        out_end_col: 0,
        exit_status: 0,
    };
    let mut flags: u_int = 0;
    gl = grid_get_line((*s).grid, (*(*s).grid).hsize.wrapping_add((*s).cy));
    if (*gl).cellsize as ::core::ffi::c_int == 0 as ::core::ffi::c_int
        && (bg == 8 as u_int || bg == 9 as u_int)
    {
        return;
    }
    flags = ((*gl).flags as ::core::ffi::c_int & GRID_LINE_OSC133_FLAGS) as u_int;
    memcpy(
        &raw mut od as *mut ::core::ffi::c_void,
        &raw mut (*gl).osc133_data as *const ::core::ffi::c_void,
        ::core::mem::size_of::<osc133_data>(),
    );
    grid_view_clear((*s).grid, 0 as u_int, (*s).cy, sx, 1 as u_int, bg);
    gl = grid_get_line((*s).grid, (*(*s).grid).hsize.wrapping_add((*s).cy));
    (*gl).flags = ((*gl).flags as u_int | flags) as u_short;
    memcpy(
        &raw mut (*gl).osc133_data as *mut ::core::ffi::c_void,
        &raw mut od as *const ::core::ffi::c_void,
        ::core::mem::size_of::<osc133_data>(),
    );
    screen_write_collect_clear(ctx, (*s).cy, 1 as u_int);
    (*ci).x = 0 as u_int;
    (*ci).used = sx;
    (*ci).r#type = C2Rust_Unnamed_14::CLEAR;
    (*ci).bg = bg;
    (*ci).entry.tqe_next = ::core::ptr::null_mut::<screen_write_citem>();
    (*ci).entry.tqe_prev = (*(*(*ctx).s).write_list.offset((*s).cy as isize))
        .items
        .tqh_last;
    *(*(*(*ctx).s).write_list.offset((*s).cy as isize))
        .items
        .tqh_last = ci;
    (*(*(*ctx).s).write_list.offset((*s).cy as isize))
        .items
        .tqh_last = &raw mut (*ci).entry.tqe_next;
    (*ctx).item = screen_write_get_citem() as *mut screen_write_citem;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearendofline(
    mut ctx: *mut screen_write_ctx,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut sx: u_int = (*(*s).grid).sx;
    let mut ci: *mut screen_write_citem = (*ctx).item;
    if (*s).cx == 0 as u_int {
        screen_write_clearline(ctx, bg);
        return;
    }
    gl = grid_get_line((*s).grid, (*(*s).grid).hsize.wrapping_add((*s).cy));
    if (*s).cx > sx.wrapping_sub(1 as u_int)
        || (*s).cx >= (*gl).cellsize as u_int && (bg == 8 as u_int || bg == 9 as u_int)
    {
        return;
    }
    grid_view_clear(
        (*s).grid,
        (*s).cx,
        (*s).cy,
        sx.wrapping_sub((*s).cx),
        1 as u_int,
        bg,
    );
    (*ci).x = (*s).cx;
    (*ci).used = sx.wrapping_sub((*s).cx);
    (*ci).r#type = C2Rust_Unnamed_14::CLEAR;
    (*ci).bg = bg;
    screen_write_collect_insert(ctx, ci);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearstartofline(
    mut ctx: *mut screen_write_ctx,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut sx: u_int = (*(*s).grid).sx;
    let mut ci: *mut screen_write_citem = (*ctx).item;
    if (*s).cx >= sx.wrapping_sub(1 as u_int) {
        screen_write_clearline(ctx, bg);
        return;
    }
    if (*s).cx > sx.wrapping_sub(1 as u_int) {
        grid_view_clear((*s).grid, 0 as u_int, (*s).cy, sx, 1 as u_int, bg);
    } else {
        grid_view_clear(
            (*s).grid,
            0 as u_int,
            (*s).cy,
            (*s).cx.wrapping_add(1 as u_int),
            1 as u_int,
            bg,
        );
    }
    (*ci).x = 0 as u_int;
    (*ci).used = (*s).cx.wrapping_add(1 as u_int);
    (*ci).r#type = C2Rust_Unnamed_14::CLEAR;
    (*ci).bg = bg;
    screen_write_collect_insert(ctx, ci);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cursormove(
    mut ctx: *mut screen_write_ctx,
    mut px: ::core::ffi::c_int,
    mut py: ::core::ffi::c_int,
    mut origin: ::core::ffi::c_int,
) {
    let mut s: *mut screen = (*ctx).s;
    if origin != 0 && py != -1 as ::core::ffi::c_int && (*s).mode & MODE_ORIGIN != 0 {
        if py as u_int > (*s).rlower.wrapping_sub((*s).rupper) {
            py = (*s).rlower as ::core::ffi::c_int;
        } else {
            py = (py as u_int).wrapping_add((*s).rupper) as ::core::ffi::c_int;
        }
    }
    if px != -1 as ::core::ffi::c_int && px as u_int > (*(*s).grid).sx.wrapping_sub(1 as u_int) {
        px = (*(*s).grid).sx.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    }
    if py != -1 as ::core::ffi::c_int && py as u_int > (*(*s).grid).sy.wrapping_sub(1 as u_int) {
        py = (*(*s).grid).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: from %u,%u to %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_cursormove\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).cx,
        (*s).cy,
        px,
        py,
    );
    screen_write_set_cursor(ctx, px, py);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_reverseindex(mut ctx: *mut screen_write_ctx, mut bg: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut ry: u_int = 0;
    if (*s).cy != (*s).rupper {
        if (*s).cy > 0 as u_int {
            screen_write_set_cursor(
                ctx,
                -1 as ::core::ffi::c_int,
                (*s).cy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
            );
        }
        return;
    }
    grid_view_scroll_region_down((*s).grid, (*s).rupper, (*s).rlower, bg);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_reverseindex\0".as_ptr() as *const ::core::ffi::c_char,
    );
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    ry = (*s)
        .rlower
        .wrapping_add(1 as u_int)
        .wrapping_sub((*s).rupper);
    if screen_write_should_draw_lines(ctx, (*s).rupper, ry) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_reverseindex as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_pane(ctx, &raw mut ttyctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_scrollregion(
    mut ctx: *mut screen_write_ctx,
    mut rupper: u_int,
    mut rlower: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    if rupper > (*(*s).grid).sy.wrapping_sub(1 as u_int) {
        rupper = (*(*s).grid).sy.wrapping_sub(1 as u_int);
    }
    if rlower > (*(*s).grid).sy.wrapping_sub(1 as u_int) {
        rlower = (*(*s).grid).sy.wrapping_sub(1 as u_int);
    }
    if rupper >= rlower {
        return;
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_scrollregion\0".as_ptr() as *const ::core::ffi::c_char,
    );
    screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*s).rupper = rupper;
    (*s).rlower = rlower;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_linefeed(
    mut ctx: *mut screen_write_ctx,
    mut wrapped: ::core::ffi::c_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut rupper: u_int = (*s).rupper;
    let mut rlower: u_int = (*s).rlower;
    gl = grid_get_line(gd, (*gd).hsize.wrapping_add((*s).cy));
    if wrapped != 0 {
        (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_WRAPPED) as u_short;
    }
    log_debug(
        b"%s: at %u,%u (region %u-%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_linefeed\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).cx,
        (*s).cy,
        rupper,
        rlower,
    );
    if bg != (*ctx).bg {
        screen_write_collect_flush(
            ctx,
            1 as ::core::ffi::c_int,
            b"screen_write_linefeed\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*ctx).bg = bg;
    }
    if (*s).cy != (*s).rlower {
        if (*s).cy < (*(*s).grid).sy.wrapping_sub(1 as u_int) {
            screen_write_set_cursor(
                ctx,
                -1 as ::core::ffi::c_int,
                (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
            );
        }
        return;
    }
    grid_view_scroll_region_up(gd, (*s).rupper, (*s).rlower, bg);
    screen_write_collect_scroll(ctx, bg);
    (*ctx).scrolled = (*ctx).scrolled.wrapping_add(1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_scrollup(
    mut ctx: *mut screen_write_ctx,
    mut lines: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut i: u_int = 0;
    if lines == 0 as u_int {
        lines = 1 as u_int;
    } else if lines
        > (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int)
    {
        lines = (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int);
    }
    if bg != (*ctx).bg {
        screen_write_collect_flush(
            ctx,
            1 as ::core::ffi::c_int,
            b"screen_write_scrollup\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*ctx).bg = bg;
    }
    i = 0 as u_int;
    while i < lines {
        grid_view_scroll_region_up(gd, (*s).rupper, (*s).rlower, bg);
        screen_write_collect_scroll(ctx, bg);
        i = i.wrapping_add(1);
    }
    (*ctx).scrolled = (*ctx).scrolled.wrapping_add(lines);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_scrolldown(
    mut ctx: *mut screen_write_ctx,
    mut lines: u_int,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut i: u_int = 0;
    let mut ry: u_int = 0;
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if lines == 0 as u_int {
        lines = 1 as u_int;
    } else if lines
        > (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int)
    {
        lines = (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int);
    }
    i = 0 as u_int;
    while i < lines {
        grid_view_scroll_region_down(gd, (*s).rupper, (*s).rlower, bg);
        i = i.wrapping_add(1);
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_scrolldown\0".as_ptr() as *const ::core::ffi::c_char,
    );
    ttyctx.c2rust_unnamed.n = lines;
    ry = (*s)
        .rlower
        .wrapping_add(1 as u_int)
        .wrapping_sub((*s).rupper);
    if screen_write_should_draw_lines(ctx, (*s).rupper, ry) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 || (*ctx).wp.is_null() {
        tty_write(
            Some(tty_cmd_scrolldown as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    screen_write_redraw_pane(ctx, &raw mut ttyctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_carriagereturn(mut ctx: *mut screen_write_ctx) {
    screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearendofscreen(
    mut ctx: *mut screen_write_ctx,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sx: u_int = (*(*s).grid).sx;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut y: u_int = 0;
    let mut i: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    let mut ocx: u_int = 0;
    let mut ocy: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if (*s).cx == 0 as u_int
        && (*s).cy == 0 as u_int
        && (*gd).flags & GRID_HISTORY != 0
        && !(*ctx).wp.is_null()
        && options_get_number(
            (*(*ctx).wp).options,
            b"scroll-on-clear\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
    {
        grid_view_clear_history(gd, bg);
    } else {
        if (*s).cx <= sx.wrapping_sub(1 as u_int) {
            grid_view_clear(
                gd,
                (*s).cx,
                (*s).cy,
                sx.wrapping_sub((*s).cx),
                1 as u_int,
                bg,
            );
        }
        grid_view_clear(
            gd,
            0 as u_int,
            (*s).cy.wrapping_add(1 as u_int),
            sx,
            sy.wrapping_sub((*s).cy.wrapping_add(1 as u_int)),
            bg,
        );
    }
    screen_write_collect_clear(
        ctx,
        (*s).cy.wrapping_add(1 as u_int),
        sy.wrapping_sub((*s).cy.wrapping_add(1 as u_int)),
    );
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_clearendofscreen\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if screen_write_should_draw_lines(ctx, (*s).cy, sy.wrapping_sub((*s).cy)) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 {
        tty_write(
            Some(tty_cmd_clearendofscreen as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    ocx = (*s).cx;
    ocy = (*s).cy;
    if !(*ctx).wp.is_null() {
        xoff = (*(*ctx).wp).xoff as u_int;
        yoff = (*(*ctx).wp).yoff as u_int;
    } else {
        xoff = 0 as u_int;
        yoff = 0 as u_int;
    }
    if (*s).cx <= sx.wrapping_sub(1 as u_int) {
        r = window_visible_ranges(
            (*ctx).wp,
            xoff.wrapping_add((*s).cx) as ::core::ffi::c_int,
            yoff.wrapping_add((*s).cy) as ::core::ffi::c_int,
            sx.wrapping_sub((*s).cx),
            ::core::ptr::null_mut::<visible_ranges>(),
        );
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                screen_write_collect_insert_clear(ctx, (*ri).px.wrapping_sub(xoff), (*ri).nx, bg);
            }
            i = i.wrapping_add(1);
        }
    }
    y = (*s).cy.wrapping_add(1 as u_int);
    while y < sy {
        screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, y as ::core::ffi::c_int);
        r = window_visible_ranges(
            (*ctx).wp,
            xoff as ::core::ffi::c_int,
            yoff.wrapping_add(y) as ::core::ffi::c_int,
            sx,
            ::core::ptr::null_mut::<visible_ranges>(),
        );
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                screen_write_collect_insert_clear(ctx, (*ri).px.wrapping_sub(xoff), (*ri).nx, bg);
            }
            i = i.wrapping_add(1);
        }
        y = y.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, ocx as ::core::ffi::c_int, ocy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearstartofscreen(
    mut ctx: *mut screen_write_ctx,
    mut bg: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sx: u_int = (*(*s).grid).sx;
    let mut y: u_int = 0;
    let mut i: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    let mut ocx: u_int = 0;
    let mut ocy: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if (*s).cy > 0 as u_int {
        grid_view_clear((*s).grid, 0 as u_int, 0 as u_int, sx, (*s).cy, bg);
    }
    if (*s).cx > sx.wrapping_sub(1 as u_int) {
        grid_view_clear((*s).grid, 0 as u_int, (*s).cy, sx, 1 as u_int, bg);
    } else {
        grid_view_clear(
            (*s).grid,
            0 as u_int,
            (*s).cy,
            (*s).cx.wrapping_add(1 as u_int),
            1 as u_int,
            bg,
        );
    }
    screen_write_collect_clear(ctx, 0 as u_int, (*s).cy);
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_clearstartofscreen\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if screen_write_should_draw_lines(ctx, 0 as u_int, (*s).cy.wrapping_add(1 as u_int)) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 {
        tty_write(
            Some(
                tty_cmd_clearstartofscreen as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
            ),
            &raw mut ttyctx,
        );
        return;
    }
    ocx = (*s).cx;
    ocy = (*s).cy;
    if !(*ctx).wp.is_null() {
        xoff = (*(*ctx).wp).xoff as u_int;
        yoff = (*(*ctx).wp).yoff as u_int;
    } else {
        xoff = 0 as u_int;
        yoff = 0 as u_int;
    }
    y = 0 as u_int;
    while y < (*s).cy {
        screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, y as ::core::ffi::c_int);
        r = window_visible_ranges(
            (*ctx).wp,
            xoff as ::core::ffi::c_int,
            yoff.wrapping_add(y) as ::core::ffi::c_int,
            sx,
            ::core::ptr::null_mut::<visible_ranges>(),
        );
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                screen_write_collect_insert_clear(ctx, (*ri).px.wrapping_sub(xoff), (*ri).nx, bg);
            }
            i = i.wrapping_add(1);
        }
        y = y.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, (*s).cy as ::core::ffi::c_int);
    r = window_visible_ranges(
        (*ctx).wp,
        xoff as ::core::ffi::c_int,
        yoff.wrapping_add(ocy) as ::core::ffi::c_int,
        (*s).cx.wrapping_add(1 as u_int),
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r).ranges.offset(i as isize);
        if (*ri).nx != 0 as u_int {
            screen_write_collect_insert_clear(ctx, (*ri).px.wrapping_sub(xoff), (*ri).nx, bg);
        }
        i = i.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, ocx as ::core::ffi::c_int, ocy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearscreen(mut ctx: *mut screen_write_ctx, mut bg: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sx: u_int = (*(*s).grid).sx;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut y: u_int = 0;
    let mut i: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    let mut ocx: u_int = 0;
    let mut ocy: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    ttyctx.bg = bg;
    if (*(*s).grid).flags & GRID_HISTORY != 0
        && !(*ctx).wp.is_null()
        && options_get_number(
            (*(*ctx).wp).options,
            b"scroll-on-clear\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
    {
        grid_view_clear_history((*s).grid, bg);
    } else {
        grid_view_clear((*s).grid, 0 as u_int, 0 as u_int, sx, sy, bg);
    }
    screen_write_collect_clear(ctx, 0 as u_int, sy);
    if screen_write_should_draw_lines(ctx, 0 as u_int, sy) == 0 {
        return;
    }
    if !ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 {
        tty_write(
            Some(tty_cmd_clearscreen as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
        return;
    }
    ocx = (*s).cx;
    ocy = (*s).cy;
    if !(*ctx).wp.is_null() {
        xoff = (*(*ctx).wp).xoff as u_int;
        yoff = (*(*ctx).wp).yoff as u_int;
    } else {
        xoff = 0 as u_int;
        yoff = 0 as u_int;
    }
    y = 0 as u_int;
    while y < sy {
        screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, y as ::core::ffi::c_int);
        r = window_visible_ranges(
            (*ctx).wp,
            xoff as ::core::ffi::c_int,
            yoff.wrapping_add(y) as ::core::ffi::c_int,
            sx,
            ::core::ptr::null_mut::<visible_ranges>(),
        );
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                screen_write_collect_insert_clear(ctx, (*ri).px.wrapping_sub(xoff), (*ri).nx, bg);
            }
            i = i.wrapping_add(1);
        }
        y = y.wrapping_add(1);
    }
    screen_write_set_cursor(ctx, ocx as ::core::ffi::c_int, ocy as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_clearhistory(mut ctx: *mut screen_write_ctx) {
    grid_clear_history((*(*ctx).s).grid);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_fullredraw(mut ctx: *mut screen_write_ctx) {
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_fullredraw\0".as_ptr() as *const ::core::ffi::c_char,
    );
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if ttyctx.redraw_cb.is_some() {
        ttyctx.redraw_cb.expect("non-null function pointer")(&raw mut ttyctx as *const tty_ctx);
    }
}
unsafe extern "C" fn screen_write_collect_trim(
    mut ctx: *mut screen_write_ctx,
    mut y: u_int,
    mut x: u_int,
    mut used: u_int,
    mut wrapped: *mut ::core::ffi::c_int,
) -> *mut screen_write_citem {
    let mut cl: *mut screen_write_cline = (*(*ctx).s).write_list.offset(y as isize);
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut ci2: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut tmp: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut before: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut sx: u_int = x;
    let mut ex: u_int = x.wrapping_add(used).wrapping_sub(1 as u_int);
    let mut csx: u_int = 0;
    let mut cex: u_int = 0;
    if (*cl).items.tqh_first.is_null() {
        return ::core::ptr::null_mut::<screen_write_citem>();
    }
    ci = (*cl).items.tqh_first;
    while !ci.is_null() && {
        tmp = (*ci).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        csx = (*ci).x;
        cex = (*ci).x.wrapping_add((*ci).used).wrapping_sub(1 as u_int);
        if cex < sx {
            log_debug(
                b"%s: %p %u-%u before %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
        } else if csx > ex {
            log_debug(
                b"%s: %p %u-%u after %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
            before = ci;
            break;
        } else if csx >= sx && cex <= ex {
            log_debug(
                b"%s: %p %u-%u inside %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
            if !(*ci).entry.tqe_next.is_null() {
                (*(*ci).entry.tqe_next).entry.tqe_prev = (*ci).entry.tqe_prev;
            } else {
                (*cl).items.tqh_last = (*ci).entry.tqe_prev;
            }
            *(*ci).entry.tqe_prev = (*ci).entry.tqe_next;
            screen_write_free_citem(ci);
            if csx == 0 as u_int && (*ci).wrapped != 0 && !wrapped.is_null() {
                *wrapped = 1 as ::core::ffi::c_int;
            }
        } else if csx < sx && cex >= sx && cex <= ex {
            log_debug(
                b"%s: %p %u-%u start %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
            (*ci).used = sx.wrapping_sub(csx);
            log_debug(
                b"%s: %p now %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                (*ci).x,
                (*ci).x.wrapping_add((*ci).used).wrapping_add(1 as u_int),
            );
        } else if cex > ex && csx >= sx && csx <= ex {
            log_debug(
                b"%s: %p %u-%u end %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
            (*ci).x = ex.wrapping_add(1 as u_int);
            (*ci).used = cex.wrapping_sub(ex);
            log_debug(
                b"%s: %p now %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                (*ci).x,
                (*ci).x.wrapping_add((*ci).used).wrapping_add(1 as u_int),
            );
            before = ci;
            break;
        } else {
            log_debug(
                b"%s: %p %u-%u under %u-%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                csx,
                cex,
                sx,
                ex,
            );
            ci2 = screen_write_get_citem();
            (*ci2).r#type = (*ci).r#type;
            (*ci2).bg = (*ci).bg;
            memcpy(
                &raw mut (*ci2).gc as *mut ::core::ffi::c_void,
                &raw mut (*ci).gc as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            (*ci2).entry.tqe_next = (*ci).entry.tqe_next;
            if !(*ci2).entry.tqe_next.is_null() {
                (*(*ci2).entry.tqe_next).entry.tqe_prev = &raw mut (*ci2).entry.tqe_next;
            } else {
                (*cl).items.tqh_last = &raw mut (*ci2).entry.tqe_next;
            }
            (*ci).entry.tqe_next = ci2;
            (*ci2).entry.tqe_prev = &raw mut (*ci).entry.tqe_next;
            (*ci).used = sx.wrapping_sub(csx);
            (*ci2).x = ex.wrapping_add(1 as u_int);
            (*ci2).used = cex.wrapping_sub(ex);
            log_debug(
                b"%s: %p now %u-%u (%p) and %u-%u (%p)\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_collect_trim\0".as_ptr() as *const ::core::ffi::c_char,
                ci,
                (*ci).x,
                (*ci).x.wrapping_add((*ci).used).wrapping_sub(1 as u_int),
                ci,
                (*ci2).x,
                (*ci2).x.wrapping_add((*ci2).used).wrapping_sub(1 as u_int),
                ci2,
            );
            before = ci2;
            break;
        }
        ci = tmp;
    }
    return before;
}
unsafe extern "C" fn screen_write_collect_clear(
    mut ctx: *mut screen_write_ctx,
    mut y: u_int,
    mut n: u_int,
) {
    let mut cl: *mut screen_write_cline = ::core::ptr::null_mut::<screen_write_cline>();
    let mut i: u_int = 0;
    i = y;
    while i < y.wrapping_add(n) {
        cl = (*(*ctx).s).write_list.offset(i as isize) as *mut screen_write_cline;
        if !(*cl).items.tqh_first.is_null() {
            *screen_write_citem_freelist.tqh_last = (*cl).items.tqh_first;
            (*(*cl).items.tqh_first).entry.tqe_prev = screen_write_citem_freelist.tqh_last;
            screen_write_citem_freelist.tqh_last = (*cl).items.tqh_last;
            (*cl).items.tqh_first = ::core::ptr::null_mut::<screen_write_citem>();
            (*cl).items.tqh_last = &raw mut (*cl).items.tqh_first;
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn screen_write_collect_scroll(mut ctx: *mut screen_write_ctx, mut bg: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut cl: *mut screen_write_cline = ::core::ptr::null_mut::<screen_write_cline>();
    let mut y: u_int = 0;
    let mut saved: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    log_debug(
        b"%s: at %u,%u (region %u-%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_collect_scroll\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).cx,
        (*s).cy,
        (*s).rupper,
        (*s).rlower,
    );
    screen_write_collect_clear(ctx, (*s).rupper, 1 as u_int);
    saved = (*(*(*ctx).s).write_list.offset((*s).rupper as isize)).data;
    y = (*s).rupper;
    while y < (*s).rlower {
        cl = (*(*ctx).s)
            .write_list
            .offset(y.wrapping_add(1 as u_int) as isize) as *mut screen_write_cline;
        if !(*cl).items.tqh_first.is_null() {
            *(*(*(*ctx).s).write_list.offset(y as isize)).items.tqh_last = (*cl).items.tqh_first;
            (*(*cl).items.tqh_first).entry.tqe_prev =
                (*(*(*ctx).s).write_list.offset(y as isize)).items.tqh_last;
            (*(*(*ctx).s).write_list.offset(y as isize)).items.tqh_last = (*cl).items.tqh_last;
            (*cl).items.tqh_first = ::core::ptr::null_mut::<screen_write_citem>();
            (*cl).items.tqh_last = &raw mut (*cl).items.tqh_first;
        }
        (*(*(*ctx).s).write_list.offset(y as isize)).data = (*cl).data;
        y = y.wrapping_add(1);
    }
    (*(*(*ctx).s).write_list.offset((*s).rlower as isize)).data = saved;
    ci = screen_write_get_citem();
    (*ci).x = 0 as u_int;
    (*ci).used = (*(*s).grid).sx;
    (*ci).r#type = C2Rust_Unnamed_14::CLEAR;
    (*ci).bg = bg;
    (*ci).entry.tqe_next = ::core::ptr::null_mut::<screen_write_citem>();
    (*ci).entry.tqe_prev = (*(*(*ctx).s).write_list.offset((*s).rlower as isize))
        .items
        .tqh_last;
    *(*(*(*ctx).s).write_list.offset((*s).rlower as isize))
        .items
        .tqh_last = ci;
    (*(*(*ctx).s).write_list.offset((*s).rlower as isize))
        .items
        .tqh_last = &raw mut (*ci).entry.tqe_next;
}
unsafe extern "C" fn screen_write_collect_flush_scrolled(
    mut ctx: *mut screen_write_ctx,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut s: *mut screen = (*ctx).s;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    if ttyctx.flags & TTY_CTX_PANE_OBSCURED != 0 && !wp.is_null() {
        screen_write_redraw_pane(ctx, &raw mut ttyctx);
        return 0 as ::core::ffi::c_int;
    }
    if !wp.is_null() && window_pane_scrollbar_overlay_visible(wp) != 0 {
        (*wp).flags |= PANE_REDRAW;
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: scrolled %u (region %u-%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_collect_flush_scrolled\0".as_ptr() as *const ::core::ffi::c_char,
        (*ctx).scrolled,
        (*s).rupper,
        (*s).rlower,
    );
    if (*ctx).scrolled
        > (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int)
    {
        (*ctx).scrolled = (*s)
            .rlower
            .wrapping_sub((*s).rupper)
            .wrapping_add(1 as u_int);
    }
    if !wp.is_null() && ((*wp).yoff as u_int).wrapping_add((*wp).sy) > (*(*wp).window).sy {
        ttyctx.orlower = ttyctx.orlower.wrapping_sub(
            ((*wp).yoff as u_int)
                .wrapping_add((*wp).sy)
                .wrapping_sub((*(*wp).window).sy),
        );
    }
    ttyctx.c2rust_unnamed.n = (*ctx).scrolled;
    ttyctx.bg = (*ctx).bg;
    tty_write(
        Some(tty_cmd_scrollup as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
        &raw mut ttyctx,
    );
    if !wp.is_null() {
        window_pane_scrollbar_redraw(wp);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_collect_flush_line(
    mut ctx: *mut screen_write_ctx,
    mut y: u_int,
) -> u_int {
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut s: *mut screen = (*ctx).s;
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut tmp: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut cl: *mut screen_write_cline = (*s).write_list.offset(y as isize);
    let mut last: u_int = UINT_MAX;
    let mut items: u_int = 0 as u_int;
    let mut wsx: u_int = 0;
    let mut wsy: u_int = 0;
    let mut w_length: u_int = 0;
    let mut i: u_int = 0;
    let mut w_start: ::core::ffi::c_int = 0;
    let mut w_end: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut written: ::core::ffi::c_int = 0;
    let mut r_start: ::core::ffi::c_int = 0;
    let mut r_end: ::core::ffi::c_int = 0;
    let mut c_start: ::core::ffi::c_int = 0;
    let mut c_end: ::core::ffi::c_int = 0;
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    if !wp.is_null() {
        wsx = (*(*wp).window).sx;
        wsy = (*(*wp).window).sy;
        xoff = (*wp).xoff;
        yoff = (*wp).yoff;
    } else {
        wsx = (*(*s).grid).sx;
        wsy = (*(*s).grid).sy;
        xoff = 0 as ::core::ffi::c_int;
        yoff = 0 as ::core::ffi::c_int;
    }
    if y.wrapping_add(yoff as u_int) >= wsy {
        return 0 as u_int;
    }
    r = window_visible_ranges(
        wp,
        0 as ::core::ffi::c_int,
        y.wrapping_add(yoff as u_int) as ::core::ffi::c_int,
        wsx,
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    ci = (*cl).items.tqh_first;
    while !ci.is_null() && {
        tmp = (*ci).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        log_debug(
            b"collect list: x=%u (last %u), y=%u, used=%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*ci).x,
            last,
            y,
            (*ci).used,
        );
        if last != UINT_MAX && (*ci).x <= last {
            fatalx(
                b"collect list bad order: %u <= %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*ci).x,
                last,
            );
        }
        w_length = 0 as u_int;
        written = 0 as ::core::ffi::c_int;
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                r_start = (*ri).px as ::core::ffi::c_int;
                r_end = (*ri).px.wrapping_add((*ri).nx) as ::core::ffi::c_int;
                c_start = (*ci).x as ::core::ffi::c_int;
                c_end = (*ci).x.wrapping_add((*ci).used) as ::core::ffi::c_int;
                if !(c_start + xoff >= r_end || c_end + xoff <= r_start) {
                    if r_start > c_start + xoff {
                        w_start = r_start - xoff;
                    } else {
                        w_start = c_start;
                    }
                    if c_end + xoff > r_end {
                        w_end = r_end - xoff;
                    } else {
                        w_end = c_end;
                    }
                    if w_end > w_start {
                        w_length = (w_end - w_start) as u_int;
                        if w_length > 0 as u_int {
                            screen_write_set_cursor(ctx, w_start, y as ::core::ffi::c_int);
                            if (*ci).r#type.0 == C2Rust_Unnamed_14::CLEAR.0 {
                                screen_write_initctx(
                                    ctx,
                                    &raw mut ttyctx,
                                    1 as ::core::ffi::c_int,
                                    0 as ::core::ffi::c_int,
                                );
                                ttyctx.bg = (*ci).bg;
                                ttyctx.c2rust_unnamed.n = w_length;
                                tty_write(
                                    Some(
                                        tty_cmd_clearcharacter
                                            as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                                    ),
                                    &raw mut ttyctx,
                                );
                            } else {
                                screen_write_initctx(
                                    ctx,
                                    &raw mut ttyctx,
                                    0 as ::core::ffi::c_int,
                                    0 as ::core::ffi::c_int,
                                );
                                ttyctx.cell = &raw mut (*ci).gc;
                                if (*ci).wrapped != 0 {
                                    ttyctx.flags |= TTY_CTX_WRAPPED;
                                }
                                ttyctx.c2rust_unnamed.data.data =
                                    (*cl).data.offset(w_start as isize);
                                ttyctx.c2rust_unnamed.data.size = w_length as size_t;
                                tty_write(
                                    Some(
                                        tty_cmd_cells
                                            as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                                    ),
                                    &raw mut ttyctx,
                                );
                            }
                            items = items.wrapping_add(1);
                            written = 1 as ::core::ffi::c_int;
                        }
                    }
                }
            }
            i = i.wrapping_add(1);
        }
        if written != 0 {
            last = (*ci).x;
            if !(*ci).entry.tqe_next.is_null() {
                (*(*ci).entry.tqe_next).entry.tqe_prev = (*ci).entry.tqe_prev;
            } else {
                (*cl).items.tqh_last = (*ci).entry.tqe_prev;
            }
            *(*ci).entry.tqe_prev = (*ci).entry.tqe_next;
            screen_write_free_citem(ci);
        }
        ci = tmp;
    }
    return items;
}
unsafe extern "C" fn screen_write_collect_flush(
    mut ctx: *mut screen_write_ctx,
    mut scroll_only: ::core::ffi::c_int,
    mut from: *const ::core::ffi::c_char,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut y: u_int = 0;
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut items: u_int = 0 as u_int;
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut tmp: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut cl: *mut screen_write_cline = ::core::ptr::null_mut::<screen_write_cline>();
    '_discard: {
        if !(!wp.is_null() && (*wp).flags & (PANE_REDRAW | PANE_DROP) != 0) {
            if (*s).mode & MODE_SYNC != 0 {
                if (*ctx).scrolled != 0 as u_int {
                    screen_write_should_draw_lines(
                        ctx,
                        (*s).rupper,
                        (*s).rlower
                            .wrapping_add(1 as u_int)
                            .wrapping_sub((*s).rupper),
                    );
                }
                y = 0 as u_int;
                while y < (*(*s).grid).sy {
                    cl = (*s).write_list.offset(y as isize) as *mut screen_write_cline;
                    if !(*cl).items.tqh_first.is_null() {
                        screen_write_should_draw_line(ctx, y);
                    }
                    y = y.wrapping_add(1);
                }
            } else {
                if (*ctx).scrolled != 0 as u_int {
                    if screen_write_collect_flush_scrolled(ctx) == 0 {
                        break '_discard;
                    } else {
                        (*ctx).scrolled = 0 as u_int;
                    }
                }
                (*ctx).bg = 8 as u_int;
                if scroll_only != 0 {
                    return;
                }
                cx = (*s).cx;
                cy = (*s).cy;
                y = 0 as u_int;
                while y < (*(*s).grid).sy {
                    items = items.wrapping_add(screen_write_collect_flush_line(ctx, y));
                    y = y.wrapping_add(1);
                }
                (*s).cx = cx;
                (*s).cy = cy;
                log_debug(
                    b"%s: flushed %u items (%s)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"screen_write_collect_flush\0".as_ptr() as *const ::core::ffi::c_char,
                    items,
                    from,
                );
                return;
            }
        }
    }
    y = 0 as u_int;
    while y < (*(*s).grid).sy {
        cl = (*s).write_list.offset(y as isize) as *mut screen_write_cline;
        ci = (*cl).items.tqh_first;
        while !ci.is_null() && {
            tmp = (*ci).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*ci).entry.tqe_next.is_null() {
                (*(*ci).entry.tqe_next).entry.tqe_prev = (*ci).entry.tqe_prev;
            } else {
                (*cl).items.tqh_last = (*ci).entry.tqe_prev;
            }
            *(*ci).entry.tqe_prev = (*ci).entry.tqe_next;
            screen_write_free_citem(ci);
            ci = tmp;
        }
        y = y.wrapping_add(1);
    }
    (*ctx).scrolled = 0 as u_int;
    (*ctx).bg = 8 as u_int;
}
unsafe extern "C" fn screen_write_collect_insert(
    mut ctx: *mut screen_write_ctx,
    mut ci: *mut screen_write_citem,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut cl: *mut screen_write_cline = (*s).write_list.offset((*s).cy as isize);
    let mut before: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    before = screen_write_collect_trim(ctx, (*s).cy, (*ci).x, (*ci).used, &raw mut (*ci).wrapped)
        as *mut screen_write_citem;
    if before.is_null() {
        (*ci).entry.tqe_next = ::core::ptr::null_mut::<screen_write_citem>();
        (*ci).entry.tqe_prev = (*cl).items.tqh_last;
        *(*cl).items.tqh_last = ci;
        (*cl).items.tqh_last = &raw mut (*ci).entry.tqe_next;
    } else {
        (*ci).entry.tqe_prev = (*before).entry.tqe_prev;
        (*ci).entry.tqe_next = before;
        *(*before).entry.tqe_prev = ci;
        (*before).entry.tqe_prev = &raw mut (*ci).entry.tqe_next;
    }
    (*ctx).item = screen_write_get_citem() as *mut screen_write_citem;
}
unsafe extern "C" fn screen_write_collect_insert_clear(
    mut ctx: *mut screen_write_ctx,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut ci: *mut screen_write_citem = (*ctx).item;
    if nx != 0 as u_int {
        (*ci).x = px;
        (*ci).used = nx;
        (*ci).r#type = C2Rust_Unnamed_14::CLEAR;
        (*ci).bg = bg;
        screen_write_collect_insert(ctx, ci);
    }
}
unsafe extern "C" fn screen_write_clear_cell(mut gd: *mut grid, mut px: u_int, mut py: u_int) {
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
    let mut bg: ::core::ffi::c_int = 0;
    grid_view_get_cell(gd, px, py, &raw mut gc);
    bg = gc.bg;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.bg = bg;
    grid_view_set_cell(gd, px, py, &raw mut gc);
}
unsafe extern "C" fn screen_write_insert_clears(
    mut ctx: *mut screen_write_ctx,
    mut px: u_int,
    mut nx: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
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
    let mut xx: u_int = 0;
    let mut start: u_int = px;
    let mut n: u_int = 0;
    let mut bg: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
    xx = px;
    while xx < px.wrapping_add(nx) {
        grid_view_get_cell((*s).grid, xx, (*s).cy, &raw mut gc);
        if xx == start {
            bg = gc.bg;
        } else if gc.bg != bg {
            n = xx.wrapping_sub(start);
            log_debug(
                b"%s: from %u, size %u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_insert_clears\0".as_ptr() as *const ::core::ffi::c_char,
                start,
                n,
            );
            screen_write_collect_insert_clear(ctx, start, n, bg as u_int);
            start = xx;
            bg = gc.bg;
        }
        xx = xx.wrapping_add(1);
    }
    log_debug(
        b"%s: from %u, size %u\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_insert_clears\0".as_ptr() as *const ::core::ffi::c_char,
        start,
        xx.wrapping_sub(start),
    );
    screen_write_collect_insert_clear(ctx, start, xx.wrapping_sub(start), bg as u_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_collect_end(mut ctx: *mut screen_write_ctx) {
    let mut s: *mut screen = (*ctx).s;
    let mut ci: *mut screen_write_citem = (*ctx).item;
    let mut cl: *mut screen_write_cline = (*s).write_list.offset((*s).cy as isize);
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
    let mut xx: u_int = 0;
    let mut bx: u_int = 0 as u_int;
    let mut bnx: u_int = 0 as u_int;
    if (*ci).used == 0 as u_int {
        return;
    }
    (*ci).x = (*s).cx;
    screen_write_collect_insert(ctx, ci);
    log_debug(
        b"%s: %u %.*s (at %u,%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_collect_end\0".as_ptr() as *const ::core::ffi::c_char,
        (*ci).used,
        (*ci).used as ::core::ffi::c_int,
        (*cl).data.offset((*ci).x as isize),
        (*s).cx,
        (*s).cy,
    );
    if (*s).cx != 0 as u_int {
        xx = (*s).cx;
        while xx > 0 as u_int {
            grid_view_get_cell((*s).grid, xx, (*s).cy, &raw mut gc);
            if !(gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
                break;
            }
            screen_write_clear_cell((*s).grid, xx, (*s).cy);
            log_debug(
                b"%s: padding erased (before) at %u (cx %u)\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"screen_write_collect_end\0".as_ptr() as *const ::core::ffi::c_char,
                xx,
                (*s).cx,
            );
            xx = xx.wrapping_sub(1);
        }
        if xx != (*s).cx {
            if xx == 0 as u_int {
                grid_view_get_cell((*s).grid, 0 as u_int, (*s).cy, &raw mut gc);
            }
            if gc.data.width as ::core::ffi::c_int > 1 as ::core::ffi::c_int
                || gc.flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0
            {
                screen_write_clear_cell((*s).grid, xx, (*s).cy);
                log_debug(
                    b"%s: padding erased (before) at %u (cx %u)\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    b"screen_write_collect_end\0".as_ptr() as *const ::core::ffi::c_char,
                    xx,
                    (*s).cx,
                );
            }
            bx = xx;
            bnx = (*s).cx.wrapping_sub(xx);
        }
    }
    grid_view_set_cells(
        (*s).grid,
        (*s).cx,
        (*s).cy,
        &raw mut (*ci).gc,
        (*cl).data.offset((*ci).x as isize),
        (*ci).used as size_t,
    );
    if bnx != 0 as u_int {
        screen_write_insert_clears(ctx, bx, bnx);
    }
    screen_write_set_cursor(
        ctx,
        (*s).cx.wrapping_add((*ci).used) as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    xx = (*s).cx;
    while xx < (*(*s).grid).sx {
        grid_view_get_cell((*s).grid, xx, (*s).cy, &raw mut gc);
        if !(gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
            break;
        }
        screen_write_clear_cell((*s).grid, xx, (*s).cy);
        log_debug(
            b"%s: padding erased (after) at %u (cx %u)\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_collect_end\0".as_ptr() as *const ::core::ffi::c_char,
            xx,
            (*s).cx,
        );
        xx = xx.wrapping_add(1);
    }
    if xx != (*s).cx {
        screen_write_insert_clears(ctx, (*s).cx, xx.wrapping_sub((*s).cx));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_collect_add(
    mut ctx: *mut screen_write_ctx,
    mut gc: *const grid_cell,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut ci: *mut screen_write_citem = ::core::ptr::null_mut::<screen_write_citem>();
    let mut sx: u_int = (*(*s).grid).sx;
    let mut collect: ::core::ffi::c_int = 0;
    collect = 1 as ::core::ffi::c_int;
    if (*gc).data.width as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*gc).data.size as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || *(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int
            >= 0x7f as ::core::ffi::c_int
    {
        collect = 0 as ::core::ffi::c_int;
    } else if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_TAB != 0 {
        collect = 0 as ::core::ffi::c_int;
    } else if (*gc).attr as ::core::ffi::c_int & GRID_ATTR_CHARSET != 0 {
        collect = 0 as ::core::ffi::c_int;
    } else if !(*s).mode & MODE_WRAP != 0 {
        collect = 0 as ::core::ffi::c_int;
    } else if (*s).mode & MODE_INSERT != 0 {
        collect = 0 as ::core::ffi::c_int;
    } else if !(*s).sel.is_null() {
        collect = 0 as ::core::ffi::c_int;
    }
    if collect == 0 {
        screen_write_collect_end(ctx);
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_collect_add\0".as_ptr() as *const ::core::ffi::c_char,
        );
        screen_write_cell(ctx, gc);
        return;
    }
    if (*s).cx > sx.wrapping_sub(1 as u_int)
        || (*(*ctx).item).used > sx.wrapping_sub(1 as u_int).wrapping_sub((*s).cx)
    {
        screen_write_collect_end(ctx);
    }
    ci = (*ctx).item as *mut screen_write_citem;
    if (*s).cx > sx.wrapping_sub(1 as u_int) {
        log_debug(
            b"%s: wrapped at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_collect_add\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).cx,
            (*s).cy,
        );
        (*ci).wrapped = 1 as ::core::ffi::c_int;
        screen_write_linefeed(ctx, 1 as ::core::ffi::c_int, 8 as u_int);
        screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int);
    }
    if (*ci).used == 0 as u_int {
        memcpy(
            &raw mut (*ci).gc as *mut ::core::ffi::c_void,
            gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    if (*(*(*ctx).s).write_list.offset((*s).cy as isize))
        .data
        .is_null()
    {
        (*(*(*ctx).s).write_list.offset((*s).cy as isize)).data =
            xmalloc((*(*(*ctx).s).grid).sx as size_t) as *mut ::core::ffi::c_char;
    }
    let c2rust_fresh0 = (*ci).used;
    (*ci).used = (*ci).used.wrapping_add(1);
    *(*(*(*ctx).s).write_list.offset((*s).cy as isize))
        .data
        .offset((*s).cx.wrapping_add(c2rust_fresh0) as isize) =
        (*gc).data.data[0usize] as ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_cell(
    mut ctx: *mut screen_write_ctx,
    mut gc: *const grid_cell,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut gd: *mut grid = (*s).grid;
    let mut ud: *const utf8_data = &raw const (*gc).data;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut gce: *mut grid_cell_entry = ::core::ptr::null_mut::<grid_cell_entry>();
    let mut tmp_gc: grid_cell = grid_cell {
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
    let mut now_gc: grid_cell = grid_cell {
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
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut sx: u_int = (*(*s).grid).sx;
    let mut sy: u_int = (*(*s).grid).sy;
    let mut width: u_int = (*ud).width as u_int;
    let mut xx: u_int = 0;
    let mut not_wrap: u_int = 0;
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut vis: u_int = 0;
    let mut selected: ::core::ffi::c_int = 0;
    let mut skip: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut yoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut xoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        return;
    }
    if screen_write_combine(ctx, gc) != 0 as ::core::ffi::c_int {
        return;
    }
    screen_write_collect_flush(
        ctx,
        1 as ::core::ffi::c_int,
        b"screen_write_cell\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if !(*s).mode & MODE_WRAP != 0
        && width > 1 as u_int
        && (width > sx || (*s).cx != sx && (*s).cx > sx.wrapping_sub(width))
    {
        return;
    }
    if (*s).mode & MODE_INSERT != 0 {
        grid_view_insert_cells((*s).grid, (*s).cx, (*s).cy, width, 8 as u_int);
        skip = 0 as ::core::ffi::c_int;
    }
    if (*s).mode & MODE_WRAP != 0 && (*s).cx > sx.wrapping_sub(width) {
        log_debug(
            b"%s: wrapped at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_cell\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).cx,
            (*s).cy,
        );
        screen_write_linefeed(ctx, 1 as ::core::ffi::c_int, 8 as u_int);
        screen_write_set_cursor(ctx, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int);
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_cell\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if (*s).cx > sx.wrapping_sub(width) || (*s).cy > sy.wrapping_sub(1 as u_int) {
        return;
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    gl = grid_get_line((*s).grid, (*(*s).grid).hsize.wrapping_add((*s).cy));
    if (*gl).flags as ::core::ffi::c_int & GRID_LINE_EXTENDED != 0 {
        grid_view_get_cell(gd, (*s).cx, (*s).cy, &raw mut now_gc);
        if screen_write_overwrite(ctx, &raw mut now_gc, width) != 0 {
            redraw = 1 as ::core::ffi::c_int;
            skip = 0 as ::core::ffi::c_int;
        }
    }
    xx = (*s).cx.wrapping_add(1 as u_int);
    while xx < (*s).cx.wrapping_add(width) {
        log_debug(
            b"%s: new padding at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_cell\0".as_ptr() as *const ::core::ffi::c_char,
            xx,
            (*s).cy,
        );
        grid_view_set_padding(gd, xx, (*s).cy, (*gc).bg);
        skip = 0 as ::core::ffi::c_int;
        xx = xx.wrapping_add(1);
    }
    if skip != 0 {
        if (*s).cx >= (*gl).cellsize as u_int {
            skip = grid_cells_equal(gc, &raw const grid_default_cell);
        } else {
            gce = (*gl).celldata.offset((*s).cx as isize);
            if (*gce).flags as ::core::ffi::c_int & GRID_FLAG_EXTENDED != 0 {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).flags as ::core::ffi::c_int != (*gce).flags as ::core::ffi::c_int {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).attr as ::core::ffi::c_int
                != (*gce).c2rust_unnamed.data.attr as ::core::ffi::c_int
            {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).fg != (*gce).c2rust_unnamed.data.fg as ::core::ffi::c_int {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).bg != (*gce).c2rust_unnamed.data.bg as ::core::ffi::c_int {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).data.width as ::core::ffi::c_int != 1 as ::core::ffi::c_int {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gc).data.size as ::core::ffi::c_int != 1 as ::core::ffi::c_int {
                skip = 0 as ::core::ffi::c_int;
            } else if (*gce).c2rust_unnamed.data.data as ::core::ffi::c_int
                != (*gc).data.data[0usize] as ::core::ffi::c_int
            {
                skip = 0 as ::core::ffi::c_int;
            }
        }
    }
    selected = screen_check_selection(s, (*s).cx, (*s).cy);
    if selected != 0 && !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_SELECTED != 0 {
        memcpy(
            &raw mut tmp_gc as *mut ::core::ffi::c_void,
            gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
        tmp_gc.flags = (tmp_gc.flags as ::core::ffi::c_int | GRID_FLAG_SELECTED) as u_char;
        grid_view_set_cell(gd, (*s).cx, (*s).cy, &raw mut tmp_gc);
    } else if selected == 0 && (*gc).flags as ::core::ffi::c_int & GRID_FLAG_SELECTED != 0 {
        memcpy(
            &raw mut tmp_gc as *mut ::core::ffi::c_void,
            gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
        tmp_gc.flags = (tmp_gc.flags as ::core::ffi::c_int & !GRID_FLAG_SELECTED) as u_char;
        grid_view_set_cell(gd, (*s).cx, (*s).cy, &raw mut tmp_gc);
    } else if skip == 0 {
        grid_view_set_cell(gd, (*s).cx, (*s).cy, gc);
    }
    if selected != 0 {
        skip = 0 as ::core::ffi::c_int;
    }
    if !wp.is_null() {
        xoff = (*wp).xoff;
        yoff = (*wp).yoff;
    }
    r = window_visible_ranges(
        wp,
        (xoff as u_int).wrapping_add((*s).cx) as ::core::ffi::c_int,
        (*s).cy.wrapping_add(yoff as u_int) as ::core::ffi::c_int,
        width,
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    not_wrap = ((*s).mode & MODE_WRAP == 0) as ::core::ffi::c_int as u_int;
    if (*s).cx <= sx.wrapping_sub(not_wrap).wrapping_sub(width) {
        screen_write_set_cursor(
            ctx,
            (*s).cx.wrapping_add(width) as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
        );
    } else {
        screen_write_set_cursor(
            ctx,
            sx.wrapping_sub(not_wrap) as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
        );
    }
    if (*s).mode & MODE_INSERT != 0 {
        screen_write_collect_flush(
            ctx,
            0 as ::core::ffi::c_int,
            b"screen_write_cell\0".as_ptr() as *const ::core::ffi::c_char,
        );
        ttyctx.c2rust_unnamed.n = width;
        if screen_write_should_draw_line(ctx, (*s).cy) != 0 {
            tty_write(
                Some(
                    tty_cmd_insertcharacter as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> (),
                ),
                &raw mut ttyctx,
            );
        }
    }
    if skip != 0 || screen_write_should_draw_line(ctx, (*s).cy) == 0 {
        return;
    }
    if redraw != 0 && !wp.is_null() {
        screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
        return;
    }
    if selected != 0 {
        screen_select_cell(s, &raw mut tmp_gc, gc);
    } else {
        memcpy(
            &raw mut tmp_gc as *mut ::core::ffi::c_void,
            gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    ttyctx.cell = &raw mut tmp_gc;
    i = 0 as u_int;
    vis = 0 as u_int;
    while i < (*r).used {
        vis = vis.wrapping_add((*(*r).ranges.offset(i as isize)).nx);
        i = i.wrapping_add(1);
    }
    if vis >= width {
        if screen_write_should_draw_line(ctx, (*s).cy) != 0 {
            tty_write(
                Some(tty_cmd_cell as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
                &raw mut ttyctx,
            );
        }
        return;
    }
    utf8_set(&raw mut tmp_gc.data, ' ' as u_char);
    if screen_write_should_draw_line(ctx, (*s).cy) == 0 {
        return;
    }
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r).ranges.offset(i as isize);
        if (*ri).nx != 0 as u_int {
            n = 0 as u_int;
            while n < (*ri).nx {
                ttyctx.ocx =
                    ((*ri).px as ::core::ffi::c_int - xoff + n as ::core::ffi::c_int) as u_int;
                tty_write(
                    Some(tty_cmd_cell as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
                    &raw mut ttyctx,
                );
                n = n.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn screen_write_combine(
    mut ctx: *mut screen_write_ctx,
    mut gc: *const grid_cell,
) -> ::core::ffi::c_int {
    let mut s: *mut screen = (*ctx).s;
    let mut wp: *mut window_pane = (*ctx).wp;
    let mut gd: *mut grid = (*s).grid;
    let mut ud: *const utf8_data = &raw const (*gc).data;
    let mut oo: *mut options = global_options;
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut vis: u_int = 0;
    let mut last: grid_cell = grid_cell {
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
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut force_wide: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut zero_width: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut xoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut yoff: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    if utf8_is_hangul_filler(ud) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if utf8_is_zwj(ud) != 0 {
        zero_width = 1 as ::core::ffi::c_int;
    } else if utf8_is_vs(ud) != 0 {
        zero_width = 1 as ::core::ffi::c_int;
        if options_get_number(
            oo,
            b"variation-selector-always-wide\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
        {
            force_wide = 1 as ::core::ffi::c_int;
        }
    } else if (*ud).width as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        zero_width = 1 as ::core::ffi::c_int;
    }
    if ((*ud).size as ::core::ffi::c_int) < 2 as ::core::ffi::c_int || cx == 0 as u_int {
        return zero_width;
    }
    log_debug(
        b"%s: character %.*s at %u,%u (width %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_combine\0".as_ptr() as *const ::core::ffi::c_char,
        (*ud).size as ::core::ffi::c_int,
        &raw const (*ud).data as *const u_char,
        cx,
        cy,
        (*ud).width as ::core::ffi::c_int,
    );
    n = 1 as u_int;
    grid_view_get_cell(gd, cx.wrapping_sub(n), cy, &raw mut last);
    if cx != 1 as u_int && last.flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        n = 2 as u_int;
        grid_view_get_cell(gd, cx.wrapping_sub(n), cy, &raw mut last);
    }
    if n != last.data.width as u_int || last.flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        return zero_width;
    }
    if zero_width == 0 {
        match hanguljamo_check_state(&raw mut last.data, ud) {
            hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE => {
                return 1 as ::core::ffi::c_int;
            }
            hanguljamo_state::HANGULJAMO_STATE_CHOSEONG => return 0 as ::core::ffi::c_int,
            hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                if utf8_should_combine(&raw mut last.data, ud) != 0 {
                    force_wide = 1 as ::core::ffi::c_int;
                } else if utf8_should_combine(ud, &raw mut last.data) != 0 {
                    force_wide = 1 as ::core::ffi::c_int;
                } else if utf8_has_zwj(&raw mut last.data) == 0 {
                    return 0 as ::core::ffi::c_int;
                }
            }
            hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE | _ => {}
        }
    }
    if (last.data.size as ::core::ffi::c_int + (*ud).size as ::core::ffi::c_int) as usize
        > ::core::mem::size_of::<[u_char; 32]>()
    {
        return zero_width;
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_combine\0".as_ptr() as *const ::core::ffi::c_char,
    );
    log_debug(
        b"%s: %.*s -> %.*s at %u,%u (offset %u, width %u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"screen_write_combine\0".as_ptr() as *const ::core::ffi::c_char,
        (*ud).size as ::core::ffi::c_int,
        &raw const (*ud).data as *const u_char,
        last.data.size as ::core::ffi::c_int,
        &raw mut last.data.data as *mut u_char,
        cx.wrapping_sub(n),
        cy,
        n,
        last.data.width as ::core::ffi::c_int,
    );
    memcpy(
        (&raw mut last.data.data as *mut u_char)
            .offset(last.data.size as ::core::ffi::c_int as isize)
            as *mut ::core::ffi::c_void,
        &raw const (*ud).data as *const u_char as *const ::core::ffi::c_void,
        (*ud).size as size_t,
    );
    last.data.size =
        (last.data.size as ::core::ffi::c_int + (*ud).size as ::core::ffi::c_int) as u_char;
    if last.data.width as ::core::ffi::c_int == 1 as ::core::ffi::c_int && force_wide != 0 {
        last.data.width = 2 as u_char;
        n = 2 as u_int;
        cx = cx.wrapping_add(1);
    } else {
        force_wide = 0 as ::core::ffi::c_int;
    }
    grid_view_set_cell(gd, cx.wrapping_sub(n), cy, &raw mut last);
    if force_wide != 0 {
        grid_view_set_padding(gd, cx.wrapping_sub(1 as u_int), cy, last.bg);
    }
    if !wp.is_null() {
        xoff = (*wp).xoff;
        yoff = (*wp).yoff;
    }
    r = window_visible_ranges(
        wp,
        (xoff as u_int).wrapping_add(cx).wrapping_sub(n) as ::core::ffi::c_int,
        cy.wrapping_add(yoff as u_int) as ::core::ffi::c_int,
        n,
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    i = 0 as u_int;
    vis = 0 as u_int;
    while i < (*r).used {
        vis = vis.wrapping_add((*(*r).ranges.offset(i as isize)).nx);
        i = i.wrapping_add(1);
    }
    if vis < n {
        return 1 as ::core::ffi::c_int;
    }
    screen_write_set_cursor(
        ctx,
        cx.wrapping_sub(n) as ::core::ffi::c_int,
        cy as ::core::ffi::c_int,
    );
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    ttyctx.cell = &raw mut last;
    if force_wide != 0 {
        ttyctx.flags |= TTY_CTX_CELL_INVALIDATE;
    }
    if screen_write_should_draw_line(ctx, cy) != 0 {
        tty_write(
            Some(tty_cmd_cell as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
            &raw mut ttyctx,
        );
    }
    screen_write_set_cursor(ctx, cx as ::core::ffi::c_int, cy as ::core::ffi::c_int);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn screen_write_overwrite(
    mut ctx: *mut screen_write_ctx,
    mut gc: *mut grid_cell,
    mut width: u_int,
) -> ::core::ffi::c_int {
    let mut s: *mut screen = (*ctx).s;
    let mut gd: *mut grid = (*s).grid;
    let mut tmp_gc: grid_cell = grid_cell {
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
    let mut xx: u_int = 0;
    let mut done: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        xx = (*s).cx.wrapping_add(1 as u_int);
        loop {
            xx = xx.wrapping_sub(1);
            if xx <= 0 as u_int {
                break;
            }
            grid_view_get_cell(gd, xx, (*s).cy, &raw mut tmp_gc);
            if !(tmp_gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
                break;
            }
            log_debug(
                b"%s: padding at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_overwrite\0".as_ptr() as *const ::core::ffi::c_char,
                xx,
                (*s).cy,
            );
            screen_write_clear_cell(gd, xx, (*s).cy);
        }
        log_debug(
            b"%s: character at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"screen_write_overwrite\0".as_ptr() as *const ::core::ffi::c_char,
            xx,
            (*s).cy,
        );
        screen_write_clear_cell(gd, xx, (*s).cy);
        done = 1 as ::core::ffi::c_int;
    }
    if width != 1 as u_int
        || (*gc).data.width as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0
    {
        xx = (*s).cx.wrapping_add(width).wrapping_sub(1 as u_int);
        loop {
            xx = xx.wrapping_add(1);
            if xx >= (*(*s).grid).sx {
                break;
            }
            grid_view_get_cell(gd, xx, (*s).cy, &raw mut tmp_gc);
            if !(tmp_gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
                break;
            }
            log_debug(
                b"%s: overwrite at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"screen_write_overwrite\0".as_ptr() as *const ::core::ffi::c_char,
                xx,
                (*s).cy,
            );
            screen_write_clear_cell(gd, xx, (*s).cy);
            done = 1 as ::core::ffi::c_int;
        }
    }
    return done;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_setselection(
    mut ctx: *mut screen_write_ctx,
    mut clip: *const ::core::ffi::c_char,
    mut str: *mut u_char,
    mut len: u_int,
) {
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    ttyctx.c2rust_unnamed.sel.clip = clip;
    ttyctx.c2rust_unnamed.sel.data = str as *const ::core::ffi::c_char;
    ttyctx.c2rust_unnamed.sel.size = len as size_t;
    tty_write(
        Some(tty_cmd_setselection as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
        &raw mut ttyctx,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_rawstring(
    mut ctx: *mut screen_write_ctx,
    mut str: *mut u_char,
    mut len: u_int,
    mut allow_invisible_panes: ::core::ffi::c_int,
) {
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if allow_invisible_panes != 0 {
        ttyctx.flags |= TTY_CTX_INVISIBLE_PANES;
    }
    ttyctx.c2rust_unnamed.data.data = str as *const ::core::ffi::c_char;
    ttyctx.c2rust_unnamed.data.size = len as size_t;
    tty_write(
        Some(tty_cmd_rawstring as unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()),
        &raw mut ttyctx,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_alternateon(
    mut ctx: *mut screen_write_ctx,
    mut gc: *mut grid_cell,
    mut cursor: ::core::ffi::c_int,
) {
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut wp: *mut window_pane = (*ctx).wp;
    if !wp.is_null()
        && options_get_number(
            (*wp).options,
            b"alternate-screen\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0
    {
        return;
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_alternateon\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if screen_alternate_on((*ctx).s, gc, cursor) == 0 {
        return;
    }
    if !wp.is_null() {
        window_pane_clear_resizes(wp, ::core::ptr::null_mut::<window_pane_resize>());
        let model = (*wp).model.expect("registered pane has no model handle");
        let key = (*wp).key.expect("registered pane has no model key");
        model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
        layout_fix_panes((*wp).window, ::core::ptr::null_mut::<window_pane>());
        if !(*wp).resize_queue.tqh_first.is_null() {
            window_pane_send_resize(wp, (*wp).sx, (*wp).sy);
            window_pane_clear_resizes(wp, ::core::ptr::null_mut::<window_pane_resize>());
        }
        server_redraw_window_borders((*wp).window);
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if ttyctx.redraw_cb.is_some() {
        ttyctx.redraw_cb.expect("non-null function pointer")(&raw mut ttyctx as *const tty_ctx);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn screen_write_alternateoff(
    mut ctx: *mut screen_write_ctx,
    mut gc: *mut grid_cell,
    mut cursor: ::core::ffi::c_int,
) {
    let mut ttyctx: tty_ctx = tty_ctx {
        s: ::core::ptr::null_mut::<screen>(),
        redraw_cb: None,
        set_client_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        cell: ::core::ptr::null::<grid_cell>(),
        flags: 0,
        c2rust_unnamed: C2Rust_Unnamed_38 { n: 0 },
        ocx: 0,
        ocy: 0,
        orupper: 0,
        orlower: 0,
        xoff: 0,
        yoff: 0,
        rxoff: 0,
        ryoff: 0,
        sx: 0,
        sy: 0,
        bg: 0,
        defaults: grid_cell {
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
        },
        style_ctx: tty_style_ctx {
            defaults: ::core::ptr::null::<grid_cell>(),
            palette: ::core::ptr::null_mut::<colour_palette>(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        },
        wox: 0,
        woy: 0,
        wsx: 0,
        wsy: 0,
    };
    let mut wp: *mut window_pane = (*ctx).wp;
    if !wp.is_null()
        && options_get_number(
            (*wp).options,
            b"alternate-screen\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0
    {
        return;
    }
    screen_write_collect_flush(
        ctx,
        0 as ::core::ffi::c_int,
        b"screen_write_alternateoff\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if screen_alternate_off((*ctx).s, gc, cursor) == 0 {
        return;
    }
    if !wp.is_null() {
        layout_fix_panes((*wp).window, ::core::ptr::null_mut::<window_pane>());
        server_redraw_window_borders((*wp).window);
    }
    screen_write_initctx(
        ctx,
        &raw mut ttyctx,
        1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if ttyctx.redraw_cb.is_some() {
        ttyctx.redraw_cb.expect("non-null function pointer")(&raw mut ttyctx as *const tty_ctx);
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    screen_write_citem_freelist = C2Rust_Unnamed_41 {
        tqh_first: ::core::ptr::null_mut::<screen_write_citem>(),
        tqh_last: &raw mut screen_write_citem_freelist.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];

#[cfg(test)]
mod tests {
    mod screen_write_message {
        //! What the message writers put on a screen, cell by cell.
        //!
        //! These writers used to walk a `char *` that `xvasprintf` had just produced.
        //! They now walk an assembled byte message instead, so the rules that decided
        //! what reaches a cell are checked here against real grid cells rather than
        //! against the shape of the call: where the message ends, which bytes count as
        //! a column, how a column bound truncates, and what the writers carry along in
        //! the cell they were given.
        //!
        //! Allocation failure is not driven here. It is the shared
        //! `try_build_bytes`-then-`fatal` policy already proven at process level by the
        //! existing interposer tests.

        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::global_options;
        use crate::config::options::{options_default, options_search};
        use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
        use crate::terminal::grid::{GRID_FLAG_PADDING, grid_cell};
        use crate::terminal::grid_view::grid_view_get_cell;
        use crate::terminal::screen::{screen, screen_free, screen_init};

        use super::super::{
            GRID_ATTR_CHARSET, screen_write_ctx, screen_write_cursormove, screen_write_nputs,
            screen_write_nputs_bytes, screen_write_puts, screen_write_start, screen_write_stop,
            screen_write_strlen, screen_write_text,
        };

        /// A three-byte character two columns wide.
        const WIDE: &[u8] = "世".as_bytes();
        /// A combining acute accent, which takes no column of its own.
        const COMBINING_ACUTE: &[u8] = "\u{301}".as_bytes();

        /// The default cell every caller of these writers starts from. This is the C
        /// static itself, so the writers see exactly what production hands them.
        fn default_cell() -> *const grid_cell {
            &raw const super::super::grid_default_cell
        }

        /// Picks the same UTF-8 `LC_CTYPE` the real entry point does.
        ///
        /// Character width comes from `mbtowc` and `wcwidth`, so without this every
        /// multi-byte character decodes as an error and is dropped before it reaches a
        /// cell. The exclusive fixture below is what keeps this from racing other tests.
        unsafe fn select_utf8_ctype() {
            let chosen = unsafe { setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()) };
            if !chosen.is_null() {
                return;
            }
            assert!(
                !unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null(),
                "no UTF-8 LC_CTYPE is available, so character width cannot be observed",
            );
        }

        /// Exclusive use of the process-wide options creating a screen reads.
        ///
        /// `screen_init` asks `global_options` for `extended-keys`, so there is no
        /// screen without it. The set itself belongs to the shared message-log fixture,
        /// which is what keeps every test needing process-wide options from installing
        /// a second copy.
        struct ScreenOptions {
            _log: MessageLog,
        }

        impl ScreenOptions {
            unsafe fn install() -> Self {
                let log = unsafe { MessageLog::new(1000, 0) };
                unsafe { select_utf8_ctype() };
                unsafe {
                    let entry = options_search(c"extended-keys".as_ptr());
                    assert!(!entry.is_null(), "extended-keys is not a known option");
                    assert!(!options_default(global_options, entry).is_null());
                }
                Self { _log: log }
            }
        }

        /// Runs one write against a fresh `sx` by `sy` screen and returns its cells.
        unsafe fn render(
            sx: u32,
            sy: u32,
            write: impl FnOnce(*mut screen_write_ctx),
        ) -> Vec<Vec<grid_cell>> {
            let _options = unsafe { ScreenOptions::install() };

            let mut screen: screen = unsafe { core::mem::zeroed() };
            unsafe { screen_init(&mut screen, sx, sy, 0) };

            let mut ctx: screen_write_ctx = unsafe { core::mem::zeroed() };
            unsafe { screen_write_start(&mut ctx, &mut screen) };
            write(&mut ctx);
            unsafe { screen_write_stop(&mut ctx) };

            let rows = (0..sy)
                .map(|y| {
                    (0..sx)
                        .map(|x| {
                            let mut cell: grid_cell = unsafe { core::mem::zeroed() };
                            unsafe { grid_view_get_cell(screen.grid, x, y, &mut cell) };
                            cell
                        })
                        .collect()
                })
                .collect();

            unsafe { screen_free(&mut screen) };
            rows
        }

        /// The bytes one row holds, with the trailing blanks a fresh screen starts with
        /// removed. Padding cells behind a wide character contribute nothing, which is
        /// how the row reads back as the text that was written.
        fn row_bytes(row: &[grid_cell]) -> Vec<u8> {
            let mut text: Vec<u8> = row
                .iter()
                .filter(|cell| cell.flags as i32 & GRID_FLAG_PADDING == 0)
                .flat_map(|cell| cell.data.data[..usize::from(cell.data.size)].to_vec())
                .collect();
            while text.last() == Some(&b' ') {
                text.pop();
            }
            text
        }

        /// The cells of one row that actually hold a character.
        fn occupied(row: &[grid_cell]) -> Vec<&grid_cell> {
            row.iter()
                .filter(|cell| {
                    cell.flags as i32 & GRID_FLAG_PADDING == 0
                        && cell.data.data[..usize::from(cell.data.size)] != *b" "
                })
                .collect()
        }

        #[test]
        fn strlen_counts_columns_rather_than_bytes() {
            // A tab counts as one column even though nothing is drawn for it, and a
            // wide character counts as the two it occupies. The width of a multi-byte
            // character needs the UTF-8 `LC_CTYPE` the fixture selects; without it this
            // only passed when another test in the same process had set the locale.
            let _options = unsafe { ScreenOptions::install() };
            let width = unsafe {
                screen_write_strlen(|out| {
                    out.bytes(b"ab\tc");
                    out.bytes(WIDE);
                })
            };
            assert_eq!(width, 6);
        }

        #[test]
        fn strlen_ignores_what_the_writers_never_draw() {
            // Control bytes, the charset toggle and a newline all take no column.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\x01\n\x7fb")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_ends_the_message_at_its_first_nul() {
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\0cdef")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_drops_a_character_that_runs_past_the_end_of_the_message() {
            // The leader promises three bytes but only two are there, so the rest of
            // the message goes with it.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\xe4\xb8")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_skips_an_undecodable_character_and_keeps_walking() {
            // `\xc3` opens a two-byte character whose continuation byte is invalid.
            // Both bytes are dropped; the text after them still counts.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\xc3(b")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn nputs_writes_the_message_through_the_cell_it_was_given() {
            let mut base = unsafe { super::super::grid_default_cell };
            base.fg = 2;
            base.attr = 0x10;

            let rows = unsafe {
                render(10, 2, |ctx| {
                    screen_write_nputs(ctx, -1, &raw const base, |out| out.bytes(b"hi"))
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"hi");
            for cell in occupied(&rows[0]) {
                assert_eq!(
                    cell.fg, 2,
                    "the base cell's colour did not reach the screen"
                );
                assert_eq!(cell.attr, 0x10, "the base cell's attributes were dropped");
            }
        }

        #[test]
        fn nputs_without_a_positive_bound_writes_the_whole_message() {
            // `window_copy_add` passes 0 and the `puts` family passes -1; neither is a
            // bound.
            for maxlen in [-1, 0] {
                let rows = unsafe {
                    render(10, 1, |ctx| {
                        screen_write_nputs(ctx, maxlen, default_cell(), |out| out.bytes(b"abcdef"))
                    })
                };
                assert_eq!(row_bytes(&rows[0]), b"abcdef", "maxlen {maxlen} truncated");
            }
        }

        #[test]
        fn nputs_stops_before_a_byte_that_would_cross_the_bound() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, 3, default_cell(), |out| out.bytes(b"abcdef"))
                })
            };
            assert_eq!(row_bytes(&rows[0]), b"abc");
        }

        #[test]
        fn nputs_pads_rather_than_split_a_wide_character_at_the_bound() {
            // Two columns are used and one is left, but the next character needs two,
            // so the last column is blanked instead of half-drawn.
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, 3, default_cell(), |out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                        out.bytes(b"c");
                    })
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab");
            assert_eq!(
                rows[0][2].data.data[..usize::from(rows[0][2].data.size)],
                *b" ",
                "the refused character left something other than a blank",
            );
        }

        #[test]
        fn nputs_newline_starts_the_next_line_at_column_zero() {
            let rows = unsafe {
                render(10, 3, |ctx| {
                    screen_write_cursormove(ctx, 4, 0, 0);
                    screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"ab\ncd"))
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"    ab");
            assert_eq!(row_bytes(&rows[1]), b"cd");
        }

        #[test]
        fn nputs_charset_toggle_applies_to_everything_after_it() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"a\x01b\x01c"))
                })
            };

            assert_eq!(
                row_bytes(&rows[0]),
                b"abc",
                "the toggle itself took a column"
            );
            let charset: Vec<bool> = occupied(&rows[0])
                .iter()
                .map(|cell| cell.attr as i32 & GRID_ATTR_CHARSET != 0)
                .collect();
            assert_eq!(charset, [false, true, false]);
        }

        #[test]
        fn nputs_keeps_a_combining_character_with_the_one_it_follows() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, -1, default_cell(), |out| {
                        out.bytes(b"e");
                        out.bytes(COMBINING_ACUTE);
                    })
                })
            };

            let written = occupied(&rows[0]);
            assert_eq!(written.len(), 1, "the accent took a cell of its own");
            assert_eq!(
                written[0].data.data[..usize::from(written[0].data.size)],
                *b"e\xcc\x81",
            );
        }

        #[test]
        fn nputs_bytes_ends_the_message_at_its_first_nul() {
            // `window_copy_add` hands its assembled line straight to this entry, and
            // the C string `xvasprintf` produced ended here too.
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs_bytes(ctx, 0, default_cell(), b"ab\0cd")
                })
            };
            assert_eq!(row_bytes(&rows[0]), b"ab");
        }

        #[test]
        fn text_wraps_at_a_space_and_reports_that_it_all_fitted() {
            // Four lines are offered for three lines of text: landing on the last line
            // with nothing more to come is itself a failure, so the room has to be
            // there for the caller to be told everything fitted.
            let mut fitted = 0;
            let rows = unsafe {
                render(10, 4, |ctx| {
                    fitted = screen_write_text(ctx, 0, 6, 4, 0, default_cell(), |out| {
                        out.bytes(b"one two three")
                    });
                })
            };

            assert_eq!(fitted, 1);
            assert_eq!(row_bytes(&rows[0]), b"one");
            assert_eq!(row_bytes(&rows[1]), b"two");
            assert_eq!(row_bytes(&rows[2]), b"three");
        }

        #[test]
        fn text_reports_the_part_that_did_not_fit() {
            let mut fitted = 1;
            let rows = unsafe {
                render(10, 3, |ctx| {
                    fitted = screen_write_text(ctx, 0, 6, 1, 0, default_cell(), |out| {
                        out.bytes(b"one two three")
                    });
                })
            };

            assert_eq!(fitted, 0, "a message that was cut short reported success");
            assert_eq!(row_bytes(&rows[0]), b"one");
        }

        #[test]
        fn text_breaks_on_a_newline_in_the_message() {
            let rows = unsafe {
                render(10, 2, |ctx| {
                    screen_write_text(ctx, 0, 10, 2, 0, default_cell(), |out| out.bytes(b"ab\ncd"));
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab");
            assert_eq!(row_bytes(&rows[1]), b"cd");
        }

        #[test]
        fn puts_writes_a_message_that_needs_no_bound() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_puts(ctx, default_cell(), |out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                    })
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab\xe4\xb8\x96");
            assert_eq!(
                unsafe {
                    screen_write_strlen(|out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                    })
                },
                4,
                "what was written and what was measured disagree",
            );
        }
    }
}
