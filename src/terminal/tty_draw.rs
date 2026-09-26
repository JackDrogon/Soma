use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
pub use crate::terminal::grid::{Cell, grid, grid_line};
pub use crate::terminal::hyperlinks::Hyperlinks;
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{
    tty_attributes, tty_check_codeset, tty_cursor, tty_default_attributes, tty_fake_bce,
    tty_margin_off, tty_putc, tty_putcode, tty_putcode_i, tty_putn, tty_region_off,
    tty_repeat_space, tty_update_mode,
};
pub use crate::terminal::tty::{tty_code_code, tty_style_ctx};
use crate::terminal::tty_term::tty_term_has;

use crate::app::log::{fatalx, log_debug, log_get_level};
use crate::platform::libc_bindings::memcpy;
pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
use crate::terminal::grid::{
    CellAttributes, CellFlags, grid_cells_look_equal, grid_default_cell, grid_get_line,
};
use crate::terminal::grid_view::grid_view_get_cell;
use crate::terminal::screen::screen_select_cell;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_draw_line_state(pub ::core::ffi::c_uint);
impl tty_draw_line_state {
    pub const TTY_DRAW_LINE_FIRST: Self = Self(0);
    pub const TTY_DRAW_LINE_FLUSH: Self = Self(1);
    pub const TTY_DRAW_LINE_NEW1: Self = Self(2);
    pub const TTY_DRAW_LINE_NEW2: Self = Self(3);
    pub const TTY_DRAW_LINE_EMPTY: Self = Self(4);
    pub const TTY_DRAW_LINE_SAME: Self = Self(5);
    pub const TTY_DRAW_LINE_DONE: Self = Self(6);
}
pub const GRID_LINE_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
static mut tty_draw_line_states: [*const ::core::ffi::c_char; 7] = [
    b"FIRST\0".as_ptr() as *const ::core::ffi::c_char,
    b"FLUSH\0".as_ptr() as *const ::core::ffi::c_char,
    b"NEW1\0".as_ptr() as *const ::core::ffi::c_char,
    b"NEW2\0".as_ptr() as *const ::core::ffi::c_char,
    b"EMPTY\0".as_ptr() as *const ::core::ffi::c_char,
    b"SAME\0".as_ptr() as *const ::core::ffi::c_char,
    b"DONE\0".as_ptr() as *const ::core::ffi::c_char,
];
unsafe extern "C" fn tty_draw_line_clear(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut defaults: *const Cell,
    mut bg: Colour,
    mut wrapped: ::core::ffi::c_int,
) {
    if nx == 0 as u_int {
        return;
    }
    if (*(*tty).client).overlay_check.is_none()
        && wrapped == 0
        && nx >= 10 as u_int
        && tty_fake_bce(tty, defaults, bg) == 0
    {
        if px.wrapping_add(nx) >= (*tty).sx
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if px == 0 as u_int && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, px.wrapping_add(nx).wrapping_sub(1 as u_int), py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as ::core::ffi::c_int);
            return;
        }
    }
    if px != 0 as u_int || wrapped == 0 {
        tty_cursor(tty, px, py);
    }
    if nx == 1 as u_int {
        tty_putc(tty, ' ' as u_char);
    } else if nx == 2 as u_int {
        tty_putn(
            tty,
            b"  \0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
            2 as size_t,
            2 as u_int,
        );
    } else {
        tty_repeat_space(tty, nx);
    };
}
unsafe extern "C" fn tty_draw_line_get_empty(
    mut gc: *const Cell,
    mut last: *const Cell,
    mut nx: u_int,
) -> u_int {
    let mut empty: u_int = 0 as u_int;
    if (*gc).character.width() as u_int > nx {
        empty = nx;
    } else if (*gc).flags.contains(CellFlags::PADDING) {
        empty = 1 as u_int;
    } else if (*gc).character.width() as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        empty = 1 as u_int;
    } else if (*gc).flags.contains(CellFlags::SELECTED) {
        empty = 0 as u_int;
    } else if (*gc).background == (*last).background
        && (*gc).attributes.is_empty()
        && (*gc).link.is_none()
    {
        if (*gc).flags.contains(CellFlags::CLEARED) {
            empty = 1 as u_int;
        } else if (*gc).flags.contains(CellFlags::TAB) {
            empty = (*gc).character.width() as u_int;
        } else if (*gc).character.len() as ::core::ffi::c_int == 1 as ::core::ffi::c_int
            && (*gc).character.first_byte() as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
        {
            empty = 1 as u_int;
        }
    }
    return empty;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_draw_line(
    mut tty: *mut tty,
    mut s: *mut screen,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut atx: u_int,
    mut aty: u_int,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut gd: *mut grid = (*s).grid as *mut grid;
    let mut gcp: *const Cell = ::core::ptr::null::<Cell>();
    let mut gc: Cell = Cell::default();
    let mut ngc: Cell = Cell::default();
    let mut last: Cell = Cell::default();
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut last_i: u_int = 0;
    let mut cx: u_int = 0;
    let mut ex: u_int = 0;
    let mut width: u_int = 0;
    let mut cellsize: u_int = 0;
    let mut bg: Colour = Colour::Basic(AnsiColour::Black);
    let mut flags: ::core::ffi::c_int = 0;
    let mut empty: ::core::ffi::c_int = 0;
    let mut wrapped: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut buf: [::core::ffi::c_char; 1000] = [0; 1000];
    let mut len: size_t = 0;
    let mut current_state: tty_draw_line_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
    let mut next_state: tty_draw_line_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
    let mut default_style_ctx: tty_style_ctx = tty_style_ctx {
        defaults: ::core::ptr::null::<Cell>(),
        palette: ::core::ptr::null_mut::<ColourPalette>(),
        dim: 0,
        hyperlinks: ::core::ptr::null_mut::<Hyperlinks>(),
    };
    let mut defaults: *const Cell = ::core::ptr::null::<Cell>();
    if style_ctx.is_null() {
        default_style_ctx.defaults = &raw const grid_default_cell;
        default_style_ctx.hyperlinks = (*s).hyperlinks;
        style_ctx = &raw mut default_style_ctx;
    }
    defaults = (*style_ctx).defaults;
    log_debug(
        b"%s: px=%u py=%u nx=%u atx=%u aty=%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
        px,
        py,
        nx,
        atx,
        aty,
    );
    if atx >= (*tty).sx {
        return;
    }
    if atx.wrapping_add(nx) >= (*tty).sx {
        nx = (*tty).sx.wrapping_sub(atx);
    }
    if nx == 0 as u_int {
        return;
    }
    cellsize = (*grid_get_line(gd, (*gd).hsize.wrapping_add(py))).cellsize as u_int;
    if (*(*s).grid).sx > cellsize {
        ex = cellsize;
    } else {
        ex = (*(*s).grid).sx;
    }
    log_debug(
        b"%s: drawing %u-%u,%u (end %u) at %u,%u; defaults: fg=%d, bg=%d\0".as_ptr()
            as *const ::core::ffi::c_char,
        b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
        px,
        px.wrapping_add(nx),
        py,
        ex,
        atx,
        aty,
        i32::from((*defaults).foreground),
        i32::from((*defaults).background),
    );
    flags = (*tty).flags & TTY_NOCURSOR;
    (*tty).flags |= TTY_NOCURSOR;
    tty_update_mode(tty, (*tty).mode, s);
    tty_region_off(tty);
    tty_margin_off(tty);
    memcpy(
        &raw mut last as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<Cell>(),
    );
    last.background = (*defaults).background;
    tty_default_attributes(tty, Colour::Default, style_ctx);
    cx = 0 as u_int;
    i = px;
    while i < px.wrapping_add(nx) {
        grid_view_get_cell(gd, i, py, &raw mut gc);
        if !gc.flags.contains(CellFlags::PADDING) {
            break;
        }
        cx = cx.wrapping_add(1);
        i = i.wrapping_add(1);
    }
    '_out: {
        if cx != 0 as u_int {
            i = px.wrapping_add(1 as u_int);
            while i > 0 as u_int {
                grid_view_get_cell(gd, i.wrapping_sub(1 as u_int), py, &raw mut gc);
                if !gc.flags.contains(CellFlags::PADDING) {
                    break;
                }
                i = i.wrapping_sub(1);
            }
            if i == 0 as u_int {
                bg = (*defaults).background;
            } else {
                bg = gc.background;
                if gc.flags.contains(CellFlags::SELECTED) {
                    memcpy(
                        &raw mut ngc as *mut ::core::ffi::c_void,
                        &raw mut gc as *const ::core::ffi::c_void,
                        ::core::mem::size_of::<Cell>(),
                    );
                    if screen_select_cell(s, &raw mut ngc, &raw mut gc) != 0 {
                        bg = ngc.background;
                    }
                }
            }
            tty_attributes(tty, &raw mut last, style_ctx);
            log_debug(
                b"%s: clearing %u padding cells\0".as_ptr() as *const ::core::ffi::c_char,
                b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
                cx,
            );
            tty_draw_line_clear(tty, atx, aty, cx, defaults, bg, 0 as ::core::ffi::c_int);
            if cx == ex {
                break '_out;
            } else {
                atx = atx.wrapping_add(cx);
                px = px.wrapping_add(cx);
                nx = nx.wrapping_sub(cx);
            }
        }
        if py != 0 as u_int && atx == 0 as u_int && (*tty).cx >= (*tty).sx && nx == (*tty).sx {
            gl = grid_get_line(gd, (*gd).hsize.wrapping_add(py).wrapping_sub(1 as u_int));
            if (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED != 0 {
                wrapped = 1 as ::core::ffi::c_int;
            }
        }
        i = 0 as u_int;
        last_i = i;
        len = 0 as size_t;
        width = 0 as u_int;
        current_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
        loop {
            if i == nx {
                empty = 0 as ::core::ffi::c_int;
                next_state = tty_draw_line_state::TTY_DRAW_LINE_DONE;
                gcp = &raw const grid_default_cell;
            } else {
                if i > nx {
                    fatalx(
                        b"position %u > width %u\0".as_ptr() as *const ::core::ffi::c_char,
                        i,
                        nx,
                    );
                }
                if px >= ex || i >= ex.wrapping_sub(px) {
                    empty = nx.wrapping_sub(i) as ::core::ffi::c_int;
                    gcp = &raw const grid_default_cell;
                } else {
                    grid_view_get_cell(gd, px.wrapping_add(i), py, &raw mut gc);
                    empty = tty_draw_line_get_empty(&raw mut gc, &raw mut last, nx.wrapping_sub(i))
                        as ::core::ffi::c_int;
                    if empty != 0 as ::core::ffi::c_int {
                        gcp = &raw mut gc;
                    } else {
                        gcp = tty_check_codeset(tty, &raw mut gc);
                        if (*gcp).flags.contains(CellFlags::SELECTED) {
                            memcpy(
                                &raw mut ngc as *mut ::core::ffi::c_void,
                                gcp as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<Cell>(),
                            );
                            if screen_select_cell(s, &raw mut ngc, gcp) != 0 {
                                gcp = &raw mut ngc;
                            }
                        }
                    }
                }
                if empty != 0 as ::core::ffi::c_int {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_EMPTY;
                } else if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_FIRST.0 {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_SAME;
                } else if grid_cells_look_equal(gcp, &raw mut last) != 0 {
                    if (*gcp).character.len() as usize
                        > ::core::mem::size_of::<[::core::ffi::c_char; 1000]>().wrapping_sub(len)
                    {
                        next_state = tty_draw_line_state::TTY_DRAW_LINE_FLUSH;
                    } else {
                        next_state = tty_draw_line_state::TTY_DRAW_LINE_SAME;
                    }
                } else if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_NEW1.0 {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_NEW2;
                } else {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_NEW1;
                }
            }
            if log_get_level() != 0 as ::core::ffi::c_int {
                log_debug(
                    b"%s: cell %u empty %u, bg %u; state: current %s, next %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
                    px.wrapping_add(i),
                    empty,
                    i32::from((*gcp).background),
                    tty_draw_line_states[current_state.0 as usize],
                    tty_draw_line_states[next_state.0 as usize],
                );
            }
            if next_state.0 != current_state.0 {
                if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_EMPTY.0 {
                    tty_attributes(tty, &raw mut last, style_ctx);
                    tty_draw_line_clear(
                        tty,
                        atx.wrapping_add(last_i),
                        aty,
                        i.wrapping_sub(last_i),
                        defaults,
                        last.background,
                        wrapped,
                    );
                    wrapped = 0 as ::core::ffi::c_int;
                } else if next_state.0 != tty_draw_line_state::TTY_DRAW_LINE_SAME.0
                    && len != 0 as size_t
                {
                    tty_attributes(tty, &raw mut last, style_ctx);
                    if atx.wrapping_add(i).wrapping_sub(width) != 0 as u_int || wrapped == 0 {
                        tty_cursor(tty, atx.wrapping_add(i).wrapping_sub(width), aty);
                    }
                    if !last.attributes.contains(CellAttributes::CHARSET) {
                        tty_putn(
                            tty,
                            &raw mut buf as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
                            len,
                            width,
                        );
                    } else {
                        j = 0 as u_int;
                        while (j as size_t) < len {
                            tty_putc(tty, buf[j as usize] as u_char);
                            j = j.wrapping_add(1);
                        }
                    }
                    len = 0 as size_t;
                    width = 0 as u_int;
                    wrapped = 0 as ::core::ffi::c_int;
                }
                last_i = i;
            }
            if next_state.0 != tty_draw_line_state::TTY_DRAW_LINE_EMPTY.0 {
                memcpy(
                    (&raw mut buf as *mut ::core::ffi::c_char).offset(len as isize)
                        as *mut ::core::ffi::c_void,
                    (*gcp).character.as_ptr() as *const ::core::ffi::c_void,
                    (*gcp).character.len() as size_t,
                );
                len = len.wrapping_add((*gcp).character.len() as size_t);
                width = width.wrapping_add((*gcp).character.width() as u_int);
            }
            if next_state.0 == tty_draw_line_state::TTY_DRAW_LINE_DONE.0 {
                break;
            }
            current_state = next_state;
            memcpy(
                &raw mut last as *mut ::core::ffi::c_void,
                gcp as *const ::core::ffi::c_void,
                ::core::mem::size_of::<Cell>(),
            );
            if empty != 0 as ::core::ffi::c_int {
                i = i.wrapping_add(empty as u_int);
            } else {
                i = i.wrapping_add((*gcp).character.width() as u_int);
            }
        }
    }
    (*tty).flags = (*tty).flags & !TTY_NOCURSOR | flags;
    tty_update_mode(tty, (*tty).mode, s);
}
