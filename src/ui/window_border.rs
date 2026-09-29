pub use crate::app::server_client::Client;
use crate::config::options::{OptionOwner, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
pub use crate::mux::window::{Pane, PaneBorderLines, Window};
use crate::mux::window::{window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_index};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cell, screen_write_cursormove};
pub use crate::terminal::style::StyleLine;
use crate::terminal::style::style_apply;
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::Utf8Char;
use crate::ui::screen_redraw::{RedrawSpan, redraw_get_status_border_cell_type};
use std::ptr;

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

unsafe fn window_set_fill_cell(mut w: *mut Window, mut inside: i32, mut gc: *mut Cell) {
    let mut s: Screen = Screen::default();
    let mut ctx;
    let mut new_gc: Cell = Cell::default();
    ptr::copy_nonoverlapping(&raw const grid_default_cell, gc, 1);
    (*gc)
        .attributes
        .insert(CellAttributes::CHARSET);
    (*gc).character = Utf8Char::from_byte(CELL_BORDERS[CELL_NONE as usize]);
    let window = &*w;
    let mut ft = FormatTree::new_no_jobs(
        window.model(),
        ptr::null_mut(),
        None,
        format_tag(
            FORMAT_WINDOW,
            window
                .id
                .get(),
        ),
        FORMAT_NOJOBS,
    );
    ft.defaults(ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), window.active());
    ft.add(b"is_inside", |message| write!(message, "{inside}"));
    ft.add(b"is_outside", |message| write!(message, "{}", i32::from(inside == 0)));
    let core = window.model();
    let expanded = ft.expand(&option_string(core.state(), window.option_owner(), b"fill-character"));
    s.init(1, 1, 0);
    ctx = ScreenWriter::start(&mut s);
    format_draw(&mut ctx, &grid_default_cell, 1, &expanded, None, false);
    ctx.finish();
    new_gc = s
        .grid()
        .view_cell(0, 0);
    if new_gc
        .character
        .width()
        == 1
    {
        ptr::copy_nonoverlapping(&raw const new_gc, gc, 1);
    }
    s.free();
}
pub unsafe fn window_set_fill_cells(mut w: *mut Window) {
    window_set_fill_cell(w, 1, &raw mut (*w).inside_cell);
    window_set_fill_cell(w, 0, &raw mut (*w).outside_cell);
}
fn window_copy_fill_cell(gc: &mut Cell, fill: &Cell) {
    gc.character
        .copy_from(&fill.character);
    gc.attributes
        .insert(fill.attributes);
    gc.flags
        .insert(fill.flags);
    if fill.foreground != Colour::Default {
        gc.foreground = fill.foreground;
    }
    if fill.background != Colour::Default {
        gc.background = fill.background;
    }
    if fill.underline_colour != Colour::Default {
        gc.underline_colour = fill.underline_colour;
    }
}
pub unsafe fn window_get_fill_cell(w: *mut Window, inside: i32, gc: *mut Cell) {
    // SAFETY: the caller passes a live window and a destination cell that is not one of its fill cells.
    let window = &*w;
    let fill = if inside != 0 {
        &window.inside_cell
    } else {
        &window.outside_cell
    };
    window_copy_fill_cell(&mut *gc, fill);
}
pub unsafe fn window_get_border_cell(
    mut wp: *mut Pane,
    mut pane_lines_0: PaneBorderLines,
    mut cell_type: i32,
    mut gc: *mut Cell,
) {
    let mut idx: u32 = 0;
    match pane_lines_0 {
        PaneBorderLines::PANE_LINES_NUMBER => {
            if cell_type == CELL_NONE {
                (*gc)
                    .attributes
                    .insert(CellAttributes::CHARSET);
                (*gc).character = Utf8Char::from_byte(CELL_BORDERS[CELL_NONE as usize]);
            } else {
                (*gc)
                    .attributes
                    .remove(CellAttributes::CHARSET);
                if !wp.is_null() && window_pane_index(wp, &raw mut idx) == 0 {
                    (*gc).character = Utf8Char::from_byte(b'0' + (idx % 10) as u8);
                } else {
                    (*gc).character = Utf8Char::from_byte(b'*');
                }
            }
        }
        PaneBorderLines::PANE_LINES_DOUBLE => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            (*gc)
                .character
                .copy_from(tty_acs_double_borders(cell_type));
        }
        PaneBorderLines::PANE_LINES_HEAVY => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            (*gc)
                .character
                .copy_from(tty_acs_heavy_borders(cell_type));
        }
        PaneBorderLines::PANE_LINES_ROUNDED => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            (*gc)
                .character
                .copy_from(tty_acs_rounded_borders(cell_type));
        }
        PaneBorderLines::PANE_LINES_SIMPLE => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            (*gc).character = Utf8Char::from_byte(SIMPLE_BORDERS[cell_type as usize]);
        }
        PaneBorderLines::PANE_LINES_NONE | PaneBorderLines::PANE_LINES_SPACES => {
            (*gc)
                .attributes
                .remove(CellAttributes::CHARSET);
            (*gc).character = Utf8Char::from_byte(b' ');
        }
        _ => {
            (*gc)
                .attributes
                .insert(CellAttributes::CHARSET);
            (*gc).character = Utf8Char::from_byte(CELL_BORDERS[cell_type as usize]);
        }
    };
}
pub unsafe fn window_pane_get_border_cell(mut wp: *mut Pane, mut cell_type: i32, mut gc: *mut Cell) {
    let pane_lines_0: PaneBorderLines = window_pane_get_pane_lines(wp);
    window_get_border_cell(wp, pane_lines_0, cell_type, gc);
}
pub unsafe fn window_pane_get_border_style(mut wp: *mut Pane, mut c: *mut Client, mut gc: *mut Cell) {
    let mut option: *const ::core::ffi::c_char = ptr::null();
    let mut saved: *mut Cell = ptr::null_mut();
    let mut flag: *mut i32 = ptr::null_mut();
    let client = &*c;
    let (core, client_key) = client.registry_identity();
    let pane_key = (&*wp).model_key();
    let pane_is_active = core
        .state()
        .with_registry(|registry| {
            registry
                .client_current_window(client_key)
                .is_some_and(|window| window.active_key() == Some(pane_key))
        });
    if pane_is_active {
        flag = &raw mut (*wp).active_border_gc_set;
        saved = &raw mut (*wp).active_border_gc;
        option = b"pane-active-border-style\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        flag = &raw mut (*wp).border_gc_set;
        saved = &raw mut (*wp).border_gc;
        option = b"pane-border-style\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *flag == 0 {
        let session = client.session();
        let mut ft = FormatTree::new_with_defaults(
            (*c).core_handle
                .expect("client missing core handle"),
            None,
            c,
            session,
            (*session).current(),
            wp,
        );
        let pane = &*wp;
        let options = core
            .state()
            .options(crate::config::options::OptionOwner::Pane(pane.model_key()));
        style_apply(&mut *saved, options, option, ptr::from_mut(&mut *ft));
        *flag = 1;
    }
    ptr::copy_nonoverlapping(saved, gc, 1);
}
pub unsafe fn window_make_pane_status(
    mut wp: *mut Pane,
    mut c: *mut Client,
    mut width: u32,
    mut spans: &[RedrawSpan],
) -> i32 {
    let mut gc: Cell = Cell::default();
    let mut sle: *mut StyleLine = &raw mut (*wp).border_status_line;
    let mut ctx;
    let mut old: Screen = Screen::default();
    let mut pane_lines_0: PaneBorderLines = PaneBorderLines::PANE_LINES_SINGLE;
    let pane_status: i32 = window_pane_get_pane_status(wp);
    // A zero-width status line has no cells. C's `for (i = 0; i < width; i++)` does not run.
    if pane_status == PANE_STATUS_OFF || width == 0 {
        return 0;
    }
    let mut ft = FormatTree::new(
        (*c).core_handle
            .expect("client missing core handle"),
        c,
        None,
        format_tag(
            FORMAT_PANE,
            (*wp)
                .id
                .get(),
        ),
        FORMAT_STATUS,
    );
    let client = &*c;
    let session = &*client.session();
    ft.defaults(c, client.session(), session.current(), wp);
    let pane = &*wp;
    let core = pane.model();
    let border_format = option_string(core.state(), OptionOwner::Pane(pane.model_key()), b"pane-border-format");
    let expanded = ft.expand_time(&border_format);
    // Take the old screen out so `Screen::init` below only replaces an empty one.
    old = std::mem::take(&mut (*wp).status_screen);
    (*wp)
        .status_screen
        .init(width, 1, 0);
    (*wp)
        .status_screen
        .mode = ScreenMode::empty();
    ctx = ScreenWriter::start(&mut (*wp).status_screen);
    window_pane_get_border_style(wp, c, &raw mut gc);
    pane_lines_0 = window_pane_get_pane_lines(wp);
    for column in 0..width {
        let cell_type = redraw_get_status_border_cell_type(&mut spans, column);
        window_get_border_cell(wp, pane_lines_0, cell_type, &raw mut gc);
        screen_write_cell(&mut ctx, &raw mut gc);
    }
    gc.attributes
        .remove(CellAttributes::CHARSET);
    screen_write_cursormove(&mut ctx, Some(0), Some(0), false);
    (*sle)
        .ranges
        .clear();
    format_draw(&mut ctx, &gc, width, &expanded, Some(&mut (*sle).ranges), false);
    ctx.finish();
    drop(ft);
    (*sle).expanded = Some(expanded);
    let status_screen = &(*wp).status_screen;
    if status_screen
        .grid()
        .has_same_cells(old.grid())
    {
        old.free();
        return 0;
    }
    old.free();
    1
}
