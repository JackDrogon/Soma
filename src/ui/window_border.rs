pub use crate::app::server_client::client;
use crate::config::options::options_get_string;
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_create_defaults, format_create_no_jobs, format_defaults, format_expand,
    format_expand_time, format_free,
};
pub use crate::mux::session::session;

pub use crate::mux::window::{pane_lines, window, window_pane};
use crate::mux::window::{window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_index};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, grid_compare, grid_default_cell};
use crate::terminal::grid_view::grid_view_get_cell;
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ScreenMode, screen_free, screen_init};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cell, screen_write_cursormove};
pub use crate::terminal::style::style_line_entry;
use crate::terminal::style::{style_apply, style_ranges_free};
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::{utf8_copy, utf8_set};
use crate::ui::screen_redraw::{redraw_get_status_border_cell_type, redraw_span};
use std::ptr;

use crate::platform::libc_bindings::{free, memcpy};

pub const CELL_NONE: i32 = 12;
pub const CELL_BORDERS: [u8; 14] = *b" xqlkmjwvtun~\0";
pub const SIMPLE_BORDERS: [u8; 14] = *b" |-+++++++++.\0";
pub const PANE_STATUS_OFF: i32 = 0;
pub const FORMAT_STATUS: i32 = 0x1;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_PANE: u32 = 0x80000000;
pub const FORMAT_WINDOW: u32 = 0x40000000;

/// C `format_create` takes the tag as `int`. `FORMAT_PANE` is `0x80000000`, so this is a bit cast.
fn format_tag(flag: u32, id: u32) -> i32 {
    (flag | id) as i32
}

unsafe fn window_set_fill_cell(mut w: *mut window, mut inside: i32, mut gc: *mut Cell) {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut s: Screen = Screen::default();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut new_gc: Cell = Cell::default();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    (*gc)
        .attributes
        .insert(CellAttributes::CHARSET);
    utf8_set(&raw mut (*gc).character, CELL_BORDERS[CELL_NONE as usize]);
    ft = format_create_no_jobs(
        ptr::null_mut(),
        ptr::null_mut(),
        format_tag(
            FORMAT_WINDOW,
            (*w).id
                .get(),
        ),
        FORMAT_NOJOBS,
    );
    let window = &*w;
    format_defaults(ft, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), window.active());
    format_add(ft, b"is_inside\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{inside}"));
    format_add(ft, b"is_outside\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", i32::from(inside == 0))
    });
    value = options_get_string((*w).options, b"fill-character\0".as_ptr() as *const ::core::ffi::c_char);
    expanded = format_expand(ft, value);
    format_free(ft);
    screen_init(&raw mut s, 1, 1, 0);
    ctx = ScreenWriter::start(&raw mut s);
    format_draw(&raw mut ctx, &raw const grid_default_cell, 1, expanded, ptr::null_mut(), 0);
    ctx.finish();
    free(expanded as *mut ::core::ffi::c_void);
    grid_view_get_cell(s.grid, 0, 0, &raw mut new_gc);
    if new_gc
        .character
        .width()
        == 1
    {
        memcpy(gc as *mut ::core::ffi::c_void, &raw mut new_gc as *const ::core::ffi::c_void, size_of::<Cell>());
    }
    screen_free(&raw mut s);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_fill_cells(mut w: *mut window) {
    window_set_fill_cell(w, 1, &raw mut (*w).inside_cell);
    window_set_fill_cell(w, 0, &raw mut (*w).outside_cell);
}
unsafe fn window_copy_fill_cell(mut gc: *mut Cell, mut fill: *const Cell) {
    utf8_copy(&raw mut (*gc).character, &raw const (*fill).character);
    (*gc)
        .attributes
        .insert((*fill).attributes);
    (*gc)
        .flags
        .insert((*fill).flags);
    if (*fill).foreground != Colour::Default {
        (*gc).foreground = (*fill).foreground;
    }
    if (*fill).background != Colour::Default {
        (*gc).background = (*fill).background;
    }
    if (*fill).underline_colour != Colour::Default {
        (*gc).underline_colour = (*fill).underline_colour;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_fill_cell(mut w: *mut window, mut inside: i32, mut gc: *mut Cell) {
    if inside != 0 {
        window_copy_fill_cell(gc, &raw mut (*w).inside_cell);
    } else {
        window_copy_fill_cell(gc, &raw mut (*w).outside_cell);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_border_cell(
    mut wp: *mut window_pane,
    mut pane_lines_0: pane_lines,
    mut cell_type: i32,
    mut gc: *mut Cell,
) {
    let mut idx: u32 = 0;
    match pane_lines_0 {
        pane_lines::PANE_LINES_NUMBER => {
            if cell_type == CELL_NONE {
                (*gc)
                    .attributes
                    .insert(CellAttributes::CHARSET);
                utf8_set(&raw mut (*gc).character, CELL_BORDERS[CELL_NONE as usize]);
            } else {
                (*gc)
                    .attributes
                    .remove(CellAttributes::CHARSET);
                if !wp.is_null() && window_pane_index(wp, &raw mut idx) == 0 {
                    utf8_set(&raw mut (*gc).character, b'0' + (idx % 10) as u8);
                } else {
                    utf8_set(&raw mut (*gc).character, b'*');
                }
            }
        }
        pane_lines::PANE_LINES_DOUBLE => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&raw mut (*gc).character, tty_acs_double_borders(cell_type));
        }
        pane_lines::PANE_LINES_HEAVY => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&raw mut (*gc).character, tty_acs_heavy_borders(cell_type));
        }
        pane_lines::PANE_LINES_ROUNDED => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&raw mut (*gc).character, tty_acs_rounded_borders(cell_type));
        }
        pane_lines::PANE_LINES_SIMPLE => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            utf8_set(&raw mut (*gc).character, SIMPLE_BORDERS[cell_type as usize]);
        }
        pane_lines::PANE_LINES_NONE | pane_lines::PANE_LINES_SPACES => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            utf8_set(&raw mut (*gc).character, b' ');
        }
        _ => {
            (*gc)
                .attributes
                .insert(CellAttributes::CHARSET);
            utf8_set(&raw mut (*gc).character, CELL_BORDERS[cell_type as usize]);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_border_cell(
    mut wp: *mut window_pane,
    mut cell_type: i32,
    mut gc: *mut Cell,
) {
    let pane_lines_0: pane_lines = window_pane_get_pane_lines(wp);
    window_get_border_cell(wp, pane_lines_0, cell_type, gc);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_border_style(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut gc: *mut Cell,
) {
    let mut s: *mut session = (*c).session;
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut option: *const ::core::ffi::c_char = ptr::null();
    let mut saved: *mut Cell = ptr::null_mut();
    let mut flag: *mut i32 = ptr::null_mut();
    let client = &*c;
    let session = &*client.session;
    let winlink = &*session.current();
    let window = &*winlink.window();
    if wp == window.active() {
        flag = &raw mut (*wp).active_border_gc_set;
        saved = &raw mut (*wp).active_border_gc;
        option = b"pane-active-border-style\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        flag = &raw mut (*wp).border_gc_set;
        saved = &raw mut (*wp).border_gc;
        option = b"pane-border-style\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *flag == 0 {
        ft = format_create_defaults(
            (*c).core_handle
                .expect("client missing core handle"),
            ptr::null_mut(),
            c,
            s,
            session.current(),
            wp,
        );
        style_apply(saved, (*wp).options, option, ft);
        format_free(ft);
        *flag = 1;
    }
    ptr::copy_nonoverlapping(saved, gc, 1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_make_pane_status(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut width: u32,
    mut span: *mut redraw_span,
) -> i32 {
    let mut gc: Cell = Cell::default();
    let mut fmt: *const ::core::ffi::c_char = ptr::null();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut sle: *mut style_line_entry = &raw mut (*wp).border_status_line;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut old: Screen = Screen::default();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut pane_lines_0: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let pane_status: i32 = window_pane_get_pane_status(wp);
    // A zero-width status line has no cells. C's `for (i = 0; i < width; i++)` does not run.
    if pane_status == PANE_STATUS_OFF || width == 0 {
        return 0;
    }
    ft = format_create(
        (*c).core_handle
            .expect("client missing core handle"),
        c,
        ptr::null_mut(),
        format_tag(
            FORMAT_PANE,
            (*wp)
                .id
                .get(),
        ),
        FORMAT_STATUS,
    );
    let client = &*c;
    let session = &*client.session;
    format_defaults(ft, c, client.session, session.current(), wp);
    fmt = options_get_string((*wp).options, b"pane-border-format\0".as_ptr() as *const ::core::ffi::c_char);
    expanded = format_expand_time(ft, fmt);
    // Moved out: `screen_init` below overwrites the status screen unread.
    old = ptr::read(&raw const (*wp).status_screen);
    screen_init(&raw mut (*wp).status_screen, width, 1, 0);
    (*wp)
        .status_screen
        .mode = ScreenMode::empty();
    ctx = ScreenWriter::start(&raw mut (*wp).status_screen);
    window_pane_get_border_style(wp, c, &raw mut gc);
    pane_lines_0 = window_pane_get_pane_lines(wp);
    for column in 0..width {
        let cell_type = redraw_get_status_border_cell_type(&raw mut span, column);
        window_get_border_cell(wp, pane_lines_0, cell_type, &raw mut gc);
        screen_write_cell(&raw mut ctx, &raw mut gc);
    }
    gc.attributes
        .remove(CellAttributes::CHARSET);
    screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
    style_ranges_free(&raw mut (*sle).ranges);
    format_draw(&raw mut ctx, &raw mut gc, width, expanded, &raw mut (*sle).ranges, 0);
    ctx.finish();
    format_free(ft);
    free((*sle).expanded as *mut ::core::ffi::c_void);
    (*sle).expanded = expanded;
    if grid_compare(
        (*wp)
            .status_screen
            .grid,
        old.grid,
    ) == 0
    {
        screen_free(&raw mut old);
        return 0;
    }
    screen_free(&raw mut old);
    1
}
