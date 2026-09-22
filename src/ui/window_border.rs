pub use crate::app::server_client::client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_create_defaults, format_create_no_jobs, format_defaults,
    format_expand, format_expand_time, format_free,
};
pub use crate::mux::session::session;
use crate::mux::window::window_pane_get_pane_lines;
pub use crate::mux::window::{pane_lines, window, window_pane, winlink};
use crate::terminal::grid::{grid, grid_cell, utf8_data};
pub use crate::terminal::hyperlinks::hyperlinks;
pub use crate::terminal::screen::screen_sel;
pub use crate::terminal::screen::screen_titles;
pub use crate::terminal::screen::{progress_bar, progress_bar_state, screen, screen_cursor_style};
pub use crate::terminal::screen_write::screen_write_cline;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::style::{style_apply, style_ranges_free};
pub use crate::terminal::style::{style_line_entry, style_ranges};
use crate::terminal::tty_acs::{
    tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders,
};
use crate::ui::screen_redraw::{redraw_get_status_border_cell_type, redraw_span};

pub use crate::terminal::screen_write::screen_write_citem;

unsafe extern "C" {
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    static grid_default_cell: grid_cell;
    unsafe fn grid_compare(_: *mut grid, _: *mut grid) -> ::core::ffi::c_int;
    unsafe fn grid_view_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_cell(_: *mut screen_write_ctx, _: *const grid_cell);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_get_pane_status(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn utf8_copy(_: *mut utf8_data, _: *const utf8_data);
}
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{free, memcpy};
pub use crate::platform::libc_bindings::{u_char, u_int, u_short};
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CELL_NONE: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const CELL_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" xqlkmjwvtun~\0") };
pub const SIMPLE_BORDERS: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b" |-+++++++++.\0") };
pub const PANE_STATUS_OFF: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const FORMAT_STATUS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_PANE: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
pub const FORMAT_WINDOW: ::core::ffi::c_uint = 0x40000000 as ::core::ffi::c_uint;
unsafe extern "C" fn window_set_fill_cell(
    mut w: *mut window,
    mut inside: ::core::ffi::c_int,
    mut gc: *mut grid_cell,
) {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut s: screen = screen {
        title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        titles: ::core::ptr::null_mut::<screen_titles>(),
        ntitles: 0,
        grid: ::core::ptr::null_mut::<grid>(),
        cx: 0,
        cy: 0,
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        default_ccolour: 0,
        rupper: 0,
        rlower: 0,
        mode: 0,
        default_mode: 0,
        saved_cx: 0,
        saved_cy: 0,
        saved_grid: ::core::ptr::null_mut::<grid>(),
        saved_cell: grid_cell {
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
        saved_flags: 0,
        tabs: ::core::ptr::null_mut::<bitstr_t>(),
        sel: ::core::ptr::null_mut::<screen_sel>(),
        write_list: ::core::ptr::null_mut::<screen_write_cline>(),
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };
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
    let mut new_gc: grid_cell = grid_cell {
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
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
    utf8_set(
        &raw mut (*gc).data,
        CELL_BORDERS[CELL_NONE as usize] as u_char,
    );
    ft = format_create_no_jobs(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_WINDOW | (*w).id.get()) as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        (*w).active,
    );
    format_add(
        ft,
        b"is_inside\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        inside,
    );
    format_add(
        ft,
        b"is_outside\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        (inside == 0) as ::core::ffi::c_int,
    );
    value = options_get_string(
        (*w).options,
        b"fill-character\0".as_ptr() as *const ::core::ffi::c_char,
    );
    expanded = format_expand(ft, value);
    format_free(ft);
    screen_init(&raw mut s, 1 as u_int, 1 as u_int, 0 as u_int);
    screen_write_start(&raw mut ctx, &raw mut s);
    format_draw(
        &raw mut ctx,
        &raw const grid_default_cell,
        1 as u_int,
        expanded,
        ::core::ptr::null_mut::<style_ranges>(),
        0 as ::core::ffi::c_int,
    );
    screen_write_stop(&raw mut ctx);
    free(expanded as *mut ::core::ffi::c_void);
    grid_view_get_cell(s.grid, 0 as u_int, 0 as u_int, &raw mut new_gc);
    if new_gc.data.width as ::core::ffi::c_int == 1 as ::core::ffi::c_int {
        memcpy(
            gc as *mut ::core::ffi::c_void,
            &raw mut new_gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    screen_free(&raw mut s);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_fill_cells(mut w: *mut window) {
    window_set_fill_cell(w, 1 as ::core::ffi::c_int, &raw mut (*w).inside_cell);
    window_set_fill_cell(w, 0 as ::core::ffi::c_int, &raw mut (*w).outside_cell);
}
unsafe extern "C" fn window_copy_fill_cell(mut gc: *mut grid_cell, mut fill: *const grid_cell) {
    utf8_copy(&raw mut (*gc).data, &raw const (*fill).data);
    (*gc).attr = ((*gc).attr as ::core::ffi::c_int | (*fill).attr as ::core::ffi::c_int) as u_short;
    (*gc).flags =
        ((*gc).flags as ::core::ffi::c_int | (*fill).flags as ::core::ffi::c_int) as u_char;
    if (*fill).fg != 8 as ::core::ffi::c_int {
        (*gc).fg = (*fill).fg;
    }
    if (*fill).bg != 8 as ::core::ffi::c_int {
        (*gc).bg = (*fill).bg;
    }
    if (*fill).us != 8 as ::core::ffi::c_int {
        (*gc).us = (*fill).us;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_fill_cell(
    mut w: *mut window,
    mut inside: ::core::ffi::c_int,
    mut gc: *mut grid_cell,
) {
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
    mut cell_type: ::core::ffi::c_int,
    mut gc: *mut grid_cell,
) {
    let mut idx: u_int = 0;
    match pane_lines_0 {
        pane_lines::PANE_LINES_NUMBER => {
            if cell_type == CELL_NONE {
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
                utf8_set(
                    &raw mut (*gc).data,
                    CELL_BORDERS[CELL_NONE as usize] as u_char,
                );
            } else {
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
                if !wp.is_null() && window_pane_index(wp, &raw mut idx) == 0 as ::core::ffi::c_int {
                    utf8_set(
                        &raw mut (*gc).data,
                        ('0' as u_int).wrapping_add(idx.wrapping_rem(10 as u_int)) as u_char,
                    );
                } else {
                    utf8_set(&raw mut (*gc).data, '*' as u_char);
                }
            }
        }
        pane_lines::PANE_LINES_DOUBLE => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_double_borders(cell_type));
        }
        pane_lines::PANE_LINES_HEAVY => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_heavy_borders(cell_type));
        }
        pane_lines::PANE_LINES_ROUNDED => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_copy(&raw mut (*gc).data, tty_acs_rounded_borders(cell_type));
        }
        pane_lines::PANE_LINES_SIMPLE => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_set(
                &raw mut (*gc).data,
                SIMPLE_BORDERS[cell_type as usize] as u_char,
            );
        }
        pane_lines::PANE_LINES_NONE | pane_lines::PANE_LINES_SPACES => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
            utf8_set(&raw mut (*gc).data, ' ' as u_char);
        }
        _ => {
            (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
            utf8_set(
                &raw mut (*gc).data,
                CELL_BORDERS[cell_type as usize] as u_char,
            );
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_border_cell(
    mut wp: *mut window_pane,
    mut cell_type: ::core::ffi::c_int,
    mut gc: *mut grid_cell,
) {
    let mut pane_lines_0: pane_lines = window_pane_get_pane_lines(wp);
    window_get_border_cell(wp, pane_lines_0, cell_type, gc);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_border_style(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut gc: *mut grid_cell,
) {
    let mut s: *mut session = (*c).session;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut option: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut saved: *mut grid_cell = ::core::ptr::null_mut::<grid_cell>();
    let mut flag: *mut ::core::ffi::c_int = ::core::ptr::null_mut::<::core::ffi::c_int>();
    if wp == (*(*(*(*c).session).curw).window).active {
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
            (*c).core_handle.expect("client missing core handle"),
            ::core::ptr::null_mut::<cmdq_item>(),
            c,
            s,
            (*s).curw,
            wp,
        );
        style_apply(saved, (*wp).options, option, ft);
        format_free(ft);
        *flag = 1 as ::core::ffi::c_int;
    }
    memcpy(
        gc as *mut ::core::ffi::c_void,
        saved as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_make_pane_status(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut width: u_int,
    mut span: *mut redraw_span,
) -> ::core::ffi::c_int {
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
    let mut fmt: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut sle: *mut style_line_entry = &raw mut (*wp).border_status_line;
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
    let mut old: screen = screen {
        title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        titles: ::core::ptr::null_mut::<screen_titles>(),
        ntitles: 0,
        grid: ::core::ptr::null_mut::<grid>(),
        cx: 0,
        cy: 0,
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        default_ccolour: 0,
        rupper: 0,
        rlower: 0,
        mode: 0,
        default_mode: 0,
        saved_cx: 0,
        saved_cy: 0,
        saved_grid: ::core::ptr::null_mut::<grid>(),
        saved_cell: grid_cell {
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
        saved_flags: 0,
        tabs: ::core::ptr::null_mut::<bitstr_t>(),
        sel: ::core::ptr::null_mut::<screen_sel>(),
        write_list: ::core::ptr::null_mut::<screen_write_cline>(),
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut pane_lines_0: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let mut pane_status: ::core::ffi::c_int = 0;
    let mut cell_type: ::core::ffi::c_int = 0;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_OFF || width == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    ft = format_create(
        (*c).core_handle.expect("client missing core handle"),
        c,
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_PANE | (*wp).id.get()) as ::core::ffi::c_int,
        FORMAT_STATUS,
    );
    format_defaults(ft, c, (*c).session, (*(*c).session).curw, wp);
    fmt = options_get_string(
        (*wp).options,
        b"pane-border-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    expanded = format_expand_time(ft, fmt);
    memcpy(
        &raw mut old as *mut ::core::ffi::c_void,
        &raw mut (*wp).status_screen as *const ::core::ffi::c_void,
        ::core::mem::size_of::<screen>(),
    );
    screen_init(&raw mut (*wp).status_screen, width, 1 as u_int, 0 as u_int);
    (*wp).status_screen.mode = 0 as ::core::ffi::c_int;
    screen_write_start(&raw mut ctx, &raw mut (*wp).status_screen);
    window_pane_get_border_style(wp, c, &raw mut gc);
    pane_lines_0 = window_pane_get_pane_lines(wp);
    i = 0 as u_int;
    while i < width {
        cell_type = redraw_get_status_border_cell_type(&raw mut span, i);
        window_get_border_cell(wp, pane_lines_0, cell_type, &raw mut gc);
        screen_write_cell(&raw mut ctx, &raw mut gc);
        i = i.wrapping_add(1);
    }
    gc.attr = (gc.attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
    screen_write_cursormove(
        &raw mut ctx,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    style_ranges_free(&raw mut (*sle).ranges);
    format_draw(
        &raw mut ctx,
        &raw mut gc,
        width,
        expanded,
        &raw mut (*sle).ranges,
        0 as ::core::ffi::c_int,
    );
    screen_write_stop(&raw mut ctx);
    format_free(ft);
    free((*sle).expanded as *mut ::core::ffi::c_void);
    (*sle).expanded = expanded;
    if grid_compare((*wp).status_screen.grid, old.grid) == 0 as ::core::ffi::c_int {
        screen_free(&raw mut old);
        return 0 as ::core::ffi::c_int;
    }
    screen_free(&raw mut old);
    return 1 as ::core::ffi::c_int;
}
