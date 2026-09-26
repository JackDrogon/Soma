pub use crate::platform::libc_bindings::{size_t, u_int};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, grid, grid_clear, grid_collect_history, grid_get_cell, grid_get_line, grid_line,
    grid_move_cells, grid_move_lines, grid_scroll_history, grid_scroll_history_region,
    grid_set_cell, grid_set_cells, grid_set_padding, grid_string_cells,
};
use crate::terminal::screen::screen;
pub const GRID_HISTORY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_get_cell(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *mut Cell,
) {
    grid_get_cell(gd, px, (*gd).hsize.wrapping_add(py), gc);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_set_cell(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *const Cell,
) {
    grid_set_cell(gd, px, (*gd).hsize.wrapping_add(py), gc);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_set_padding(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut bg: Colour,
) {
    grid_set_padding(gd, px, (*gd).hsize.wrapping_add(py), bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_set_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut gc: *const Cell,
    mut s: *const ::core::ffi::c_char,
    mut slen: size_t,
) {
    grid_set_cells(gd, px, (*gd).hsize.wrapping_add(py), gc, s, slen);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_clear_history(mut gd: *mut grid, mut bg: Colour) {
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut yy: u_int = 0;
    let mut last: u_int = 0;
    last = 0 as u_int;
    yy = 0 as u_int;
    while yy < (*gd).sy {
        gl = grid_get_line(gd, (*gd).hsize.wrapping_add(yy));
        if (*gl).cellused as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            last = yy.wrapping_add(1 as u_int);
        }
        yy = yy.wrapping_add(1);
    }
    if last == 0 as u_int {
        grid_view_clear(gd, 0 as u_int, 0 as u_int, (*gd).sx, (*gd).sy, bg);
        return;
    }
    yy = 0 as u_int;
    while yy < last {
        grid_collect_history(gd, 0 as ::core::ffi::c_int);
        grid_scroll_history(gd, bg);
        yy = yy.wrapping_add(1);
    }
    if last < (*gd).sy {
        grid_view_clear(
            gd,
            0 as u_int,
            0 as u_int,
            (*gd).sx,
            (*gd).sy.wrapping_sub(last),
            bg,
        );
    }
    (*gd).hscrolled = 0 as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_clear(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    px = px;
    py = (*gd).hsize.wrapping_add(py);
    grid_clear(gd, px, py, nx, ny, bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_scroll_region_up(
    mut gd: *mut grid,
    mut rupper: u_int,
    mut rlower: u_int,
    mut bg: Colour,
) {
    if (*gd).flags & GRID_HISTORY != 0 {
        grid_collect_history(gd, 0 as ::core::ffi::c_int);
        if rupper == 0 as u_int && rlower == (*gd).sy.wrapping_sub(1 as u_int) {
            grid_scroll_history(gd, bg);
        } else {
            rupper = (*gd).hsize.wrapping_add(rupper);
            rlower = (*gd).hsize.wrapping_add(rlower);
            grid_scroll_history_region(gd, rupper, rlower, bg);
        }
    } else {
        rupper = (*gd).hsize.wrapping_add(rupper);
        rlower = (*gd).hsize.wrapping_add(rlower);
        grid_move_lines(
            gd,
            rupper,
            rupper.wrapping_add(1 as u_int),
            rlower.wrapping_sub(rupper),
            bg,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_scroll_region_down(
    mut gd: *mut grid,
    mut rupper: u_int,
    mut rlower: u_int,
    mut bg: Colour,
) {
    rupper = (*gd).hsize.wrapping_add(rupper);
    rlower = (*gd).hsize.wrapping_add(rlower);
    grid_move_lines(
        gd,
        rupper.wrapping_add(1 as u_int),
        rupper,
        rlower.wrapping_sub(rupper),
        bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_insert_lines(
    mut gd: *mut grid,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut sy: u_int = 0;
    py = (*gd).hsize.wrapping_add(py);
    sy = (*gd).hsize.wrapping_add((*gd).sy);
    grid_move_lines(
        gd,
        py.wrapping_add(ny),
        py,
        sy.wrapping_sub(py).wrapping_sub(ny),
        bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_insert_lines_region(
    mut gd: *mut grid,
    mut rlower: u_int,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut ny2: u_int = 0;
    rlower = (*gd).hsize.wrapping_add(rlower);
    py = (*gd).hsize.wrapping_add(py);
    ny2 = rlower
        .wrapping_add(1 as u_int)
        .wrapping_sub(py)
        .wrapping_sub(ny);
    grid_move_lines(
        gd,
        rlower.wrapping_add(1 as u_int).wrapping_sub(ny2),
        py,
        ny2,
        bg,
    );
    grid_clear(
        gd,
        0 as u_int,
        py.wrapping_add(ny2),
        (*gd).sx,
        ny.wrapping_sub(ny2),
        bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_delete_lines(
    mut gd: *mut grid,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut sy: u_int = 0;
    py = (*gd).hsize.wrapping_add(py);
    sy = (*gd).hsize.wrapping_add((*gd).sy);
    grid_move_lines(
        gd,
        py,
        py.wrapping_add(ny),
        sy.wrapping_sub(py).wrapping_sub(ny),
        bg,
    );
    grid_clear(gd, 0 as u_int, sy.wrapping_sub(ny), (*gd).sx, ny, bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_delete_lines_region(
    mut gd: *mut grid,
    mut rlower: u_int,
    mut py: u_int,
    mut ny: u_int,
    mut bg: Colour,
) {
    let mut ny2: u_int = 0;
    rlower = (*gd).hsize.wrapping_add(rlower);
    py = (*gd).hsize.wrapping_add(py);
    ny2 = rlower
        .wrapping_add(1 as u_int)
        .wrapping_sub(py)
        .wrapping_sub(ny);
    grid_move_lines(gd, py, py.wrapping_add(ny), ny2, bg);
    grid_clear(
        gd,
        0 as u_int,
        py.wrapping_add(ny2),
        (*gd).sx,
        ny.wrapping_sub(ny2),
        bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_insert_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut bg: Colour,
) {
    let mut sx: u_int = 0;
    px = px;
    py = (*gd).hsize.wrapping_add(py);
    sx = (*gd).sx;
    if px >= sx.wrapping_sub(1 as u_int) {
        grid_clear(gd, px, py, 1 as u_int, 1 as u_int, bg);
    } else {
        grid_move_cells(
            gd,
            px.wrapping_add(nx),
            px,
            py,
            sx.wrapping_sub(px).wrapping_sub(nx),
            bg,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_delete_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut bg: Colour,
) {
    let mut sx: u_int = 0;
    px = px;
    py = (*gd).hsize.wrapping_add(py);
    sx = (*gd).sx;
    grid_move_cells(
        gd,
        px,
        px.wrapping_add(nx),
        py,
        sx.wrapping_sub(px).wrapping_sub(nx),
        bg,
    );
    grid_clear(gd, sx.wrapping_sub(nx), py, nx, 1 as u_int, bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn grid_view_string_cells(
    mut gd: *mut grid,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
) -> *mut ::core::ffi::c_char {
    px = px;
    py = (*gd).hsize.wrapping_add(py);
    return grid_string_cells(
        gd,
        px,
        py,
        nx,
        ::core::ptr::null_mut::<*mut Cell>(),
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut::<screen>(),
    );
}
