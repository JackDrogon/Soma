use crate::platform::libc_bindings::{free, strcmp, strlen, strncmp};

use crate::app::server_fn::server_redraw_window;
use crate::config::options::{OptionStore, options_get_number, options_get_string};
use crate::mux::layout::{
    layout_cell_is_tiled, layout_create_cell, layout_fix_offsets, layout_fix_panes, layout_free,
    layout_make_node, layout_print_cell, layout_resize_adjust, layout_set_size, layout_spread_cell,
};
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::layout_cells;
pub use crate::mux::window::layout_type;
pub use crate::mux::window::{window, window_pane};
use crate::mux::window::{window_count_panes, window_resize};

use crate::events::events_fire_window;

use crate::command::arguments::args_string_percentage;
pub use crate::platform::libc_bindings::u_int;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub arrange: Option<unsafe extern "C" fn(*mut window) -> ()>,
}
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
static mut layout_sets: [C2Rust_Unnamed_35; 7] = [
    C2Rust_Unnamed_35 {
        name: b"even-horizontal\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_even_h as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"even-vertical\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_even_v as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"main-horizontal\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_main_h as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"main-horizontal-mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_main_h_mirrored as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"main-vertical\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_main_v as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"main-vertical-mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_main_v_mirrored as unsafe extern "C" fn(*mut window) -> ()),
    },
    C2Rust_Unnamed_35 {
        name: b"tiled\0".as_ptr() as *const ::core::ffi::c_char,
        arrange: Some(layout_set_tiled as unsafe extern "C" fn(*mut window) -> ()),
    },
];
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_lookup(mut name: *const ::core::ffi::c_char) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    let mut matched: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
    {
        if strcmp(layout_sets[i as usize].name, name) == 0 as ::core::ffi::c_int {
            return i as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
    {
        if strncmp(layout_sets[i as usize].name, name, strlen(name)) == 0 as ::core::ffi::c_int {
            if matched != -1 as ::core::ffi::c_int {
                return -1 as ::core::ffi::c_int;
            }
            matched = i as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    return matched;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_select(mut w: *mut window, mut layout: u_int) -> u_int {
    if layout as usize
        > ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
            .wrapping_sub(1usize)
    {
        layout = ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
            .wrapping_sub(1usize) as u_int;
    }
    if layout_sets[layout as usize]
        .arrange
        .is_some()
    {
        layout_sets[layout as usize]
            .arrange
            .expect("non-null function pointer")(w);
    }
    (*w).lastlayout = layout as ::core::ffi::c_int;
    return layout;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_next(mut w: *mut window) -> u_int {
    let mut layout: u_int = 0;
    if (*w).lastlayout == -1 as ::core::ffi::c_int {
        layout = 0 as u_int;
    } else {
        layout = ((*w).lastlayout + 1 as ::core::ffi::c_int) as u_int;
        if layout as usize
            > ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
                .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
                .wrapping_sub(1usize)
        {
            layout = 0 as u_int;
        }
    }
    if layout_sets[layout as usize]
        .arrange
        .is_some()
    {
        layout_sets[layout as usize]
            .arrange
            .expect("non-null function pointer")(w);
    }
    (*w).lastlayout = layout as ::core::ffi::c_int;
    return layout;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_previous(mut w: *mut window) -> u_int {
    let mut layout: u_int = 0;
    if (*w).lastlayout == -1 as ::core::ffi::c_int {
        layout = ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
            .wrapping_sub(1usize) as u_int;
    } else {
        layout = (*w).lastlayout as u_int;
        if layout == 0 as u_int {
            layout = ::core::mem::size_of::<[C2Rust_Unnamed_35; 7]>()
                .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
                .wrapping_sub(1usize) as u_int;
        } else {
            layout = layout.wrapping_sub(1);
        }
    }
    if layout_sets[layout as usize]
        .arrange
        .is_some()
    {
        layout_sets[layout as usize]
            .arrange
            .expect("non-null function pointer")(w);
    }
    (*w).lastlayout = layout as ::core::ffi::c_int;
    return layout;
}
unsafe extern "C" fn layout_set_first_tiled(mut w: *mut window) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wp = (*w)
        .panes
        .tqh_first;
    while !wp.is_null() {
        if !(*wp)
            .layout_cell
            .is_null()
            && layout_cell_is_tiled((*wp).layout_cell) != 0
        {
            return wp;
        }
        wp = (*wp)
            .entry
            .tqe_next;
    }
    return ::core::ptr::null_mut::<window_pane>();
}
unsafe extern "C" fn layout_set_link_floating(mut w: *mut window, mut lcroot: *mut layout_cell) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    wp = (*w)
        .panes
        .tqh_first;
    while !wp.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
        if layout_cell_is_tiled(lc) == 0 {
            (*lc)
                .entry
                .tqe_next = ::core::ptr::null_mut::<layout_cell>();
            (*lc)
                .entry
                .tqe_prev = (*lcroot)
                .cells
                .tqh_last as *mut *mut layout_cell;
            *(*lcroot)
                .cells
                .tqh_last = lc as *mut layout_cell;
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lc)
                .entry
                .tqe_next as *mut *mut layout_cell;
            (*lc).parent = lcroot;
        }
        wp = (*wp)
            .entry
            .tqe_next;
    }
}
unsafe extern "C" fn layout_set_even(mut w: *mut window, mut r#type: layout_type) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    layout_print_cell((*w).layout_root, b"layout_set_even\0".as_ptr() as *const ::core::ffi::c_char, 1 as u_int);
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    if r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0 {
        sx = n
            .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
            .wrapping_sub(1 as u_int);
        if sx < (*w).sx {
            sx = (*w).sx;
        }
        sy = (*w).sy;
    } else {
        sy = n
            .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
            .wrapping_sub(1 as u_int);
        if sy < (*w).sy {
            sy = (*w).sy;
        }
        sx = (*w).sx;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(lcroot, sx, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    layout_make_node(lcroot, r#type);
    wp = (*w)
        .panes
        .tqh_first;
    while !wp.is_null() {
        lcchild = (*wp).layout_cell as *mut layout_cell;
        (*lcchild)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*lcchild)
            .entry
            .tqe_prev = (*lcroot)
            .cells
            .tqh_last as *mut *mut layout_cell;
        *(*lcroot)
            .cells
            .tqh_last = lcchild as *mut layout_cell;
        (*lcroot)
            .cells
            .tqh_last = &raw mut (*lcchild)
            .entry
            .tqe_next as *mut *mut layout_cell;
        (*lcchild).parent = lcroot;
        if layout_cell_is_tiled(lcchild) != 0 {
            (*lcchild)
                .g
                .sx = (*w).sx;
            (*lcchild)
                .g
                .sy = (*w).sy;
        }
        wp = (*wp)
            .entry
            .tqe_next;
    }
    layout_spread_cell(w, lcroot);
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell((*w).layout_root, b"layout_set_even\0".as_ptr() as *const ::core::ffi::c_char, 1 as u_int);
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_even_h(mut w: *mut window) {
    layout_set_even(w, layout_type::LAYOUT_LEFTRIGHT);
}
unsafe extern "C" fn layout_set_even_v(mut w: *mut window) {
    layout_set_even(w, layout_type::LAYOUT_TOPBOTTOM);
}
unsafe extern "C" fn layout_set_main_h(mut w: *mut window) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wpmain: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcmain: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcother: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut mainh: u_int = 0;
    let mut otherh: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_h\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    n = n.wrapping_sub(1);
    sy = (*w)
        .sy
        .wrapping_sub(1 as u_int);
    s = options_get_string((*w).options, b"main-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
    mainh = args_string_percentage(
        s,
        0 as ::core::ffi::c_longlong,
        sy as ::core::ffi::c_longlong,
        sy as ::core::ffi::c_longlong,
        &raw mut cause,
    ) as u_int;
    if !cause.is_null() {
        mainh = 24 as u_int;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainh.wrapping_add(PANE_MINIMUM as u_int) >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u_int {
            mainh = PANE_MINIMUM as u_int;
        } else {
            mainh = sy.wrapping_sub(PANE_MINIMUM as u_int);
        }
        otherh = PANE_MINIMUM as u_int;
    } else {
        s = options_get_string((*w).options, b"other-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
        otherh = args_string_percentage(
            s,
            0 as ::core::ffi::c_longlong,
            sy as ::core::ffi::c_longlong,
            sy as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() || otherh == 0 as u_int {
            otherh = sy.wrapping_sub(mainh);
            free(cause as *mut ::core::ffi::c_void);
        } else if otherh > sy || sy.wrapping_sub(otherh) < mainh {
            otherh = sy.wrapping_sub(mainh);
        } else {
            mainh = sy.wrapping_sub(otherh);
        }
    }
    sx = n
        .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
        .wrapping_sub(1 as u_int);
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(
        lcroot,
        sx,
        mainh
            .wrapping_add(otherh)
            .wrapping_add(1 as u_int),
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    layout_make_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);
    wpmain = layout_set_first_tiled(w);
    lcmain = (*wpmain).layout_cell as *mut layout_cell;
    (*lcmain).parent = lcroot;
    layout_set_size(lcmain, sx, mainh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*lcmain)
        .entry
        .tqe_next = ::core::ptr::null_mut::<layout_cell>();
    (*lcmain)
        .entry
        .tqe_prev = (*lcroot)
        .cells
        .tqh_last as *mut *mut layout_cell;
    *(*lcroot)
        .cells
        .tqh_last = lcmain as *mut layout_cell;
    (*lcroot)
        .cells
        .tqh_last = &raw mut (*lcmain)
        .entry
        .tqe_next as *mut *mut layout_cell;
    if n == 1 as u_int {
        wp = (*wpmain)
            .entry
            .tqe_next;
        while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
            wp = (*wp)
                .entry
                .tqe_next;
        }
        (*(*wp).layout_cell)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*(*wp).layout_cell)
            .entry
            .tqe_prev = (*lcroot)
            .cells
            .tqh_last as *mut *mut layout_cell;
        *(*lcroot)
            .cells
            .tqh_last = (*wp).layout_cell as *mut layout_cell;
        (*lcroot)
            .cells
            .tqh_last = &raw mut (*(*wp).layout_cell)
            .entry
            .tqe_next as *mut *mut layout_cell;
        (*(*wp).layout_cell).parent = lcroot;
        layout_set_size((*wp).layout_cell, sx, otherh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_set_link_floating(w, lcroot);
    } else {
        lcother = layout_create_cell(lcroot);
        layout_set_size(lcother, sx, otherh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_make_node(lcother, layout_type::LAYOUT_LEFTRIGHT);
        (*lcother)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*lcother)
            .entry
            .tqe_prev = (*lcroot)
            .cells
            .tqh_last as *mut *mut layout_cell;
        *(*lcroot)
            .cells
            .tqh_last = lcother as *mut layout_cell;
        (*lcroot)
            .cells
            .tqh_last = &raw mut (*lcother)
            .entry
            .tqe_next as *mut *mut layout_cell;
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if wp != wpmain {
                lcchild = (*wp).layout_cell as *mut layout_cell;
                (*lcchild)
                    .entry
                    .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                (*lcchild)
                    .entry
                    .tqe_prev = (*lcother)
                    .cells
                    .tqh_last as *mut *mut layout_cell;
                *(*lcother)
                    .cells
                    .tqh_last = lcchild as *mut layout_cell;
                (*lcother)
                    .cells
                    .tqh_last = &raw mut (*lcchild)
                    .entry
                    .tqe_next as *mut *mut layout_cell;
                (*lcchild).parent = lcother;
                if layout_cell_is_tiled(lcchild) != 0 {
                    layout_set_size(
                        lcchild,
                        PANE_MINIMUM as u_int,
                        otherh,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                }
            }
            wp = (*wp)
                .entry
                .tqe_next;
        }
        layout_spread_cell(w, lcother);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_h\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_h_mirrored(mut w: *mut window) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wpmain: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcmain: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcother: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut mainh: u_int = 0;
    let mut otherh: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_h_mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    n = n.wrapping_sub(1);
    sy = (*w)
        .sy
        .wrapping_sub(1 as u_int);
    s = options_get_string((*w).options, b"main-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
    mainh = args_string_percentage(
        s,
        0 as ::core::ffi::c_longlong,
        sy as ::core::ffi::c_longlong,
        sy as ::core::ffi::c_longlong,
        &raw mut cause,
    ) as u_int;
    if !cause.is_null() {
        mainh = 24 as u_int;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainh.wrapping_add(PANE_MINIMUM as u_int) >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u_int {
            mainh = PANE_MINIMUM as u_int;
        } else {
            mainh = sy.wrapping_sub(PANE_MINIMUM as u_int);
        }
        otherh = PANE_MINIMUM as u_int;
    } else {
        s = options_get_string((*w).options, b"other-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
        otherh = args_string_percentage(
            s,
            0 as ::core::ffi::c_longlong,
            sy as ::core::ffi::c_longlong,
            sy as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() || otherh == 0 as u_int {
            otherh = sy.wrapping_sub(mainh);
            free(cause as *mut ::core::ffi::c_void);
        } else if otherh > sy || sy.wrapping_sub(otherh) < mainh {
            otherh = sy.wrapping_sub(mainh);
        } else {
            mainh = sy.wrapping_sub(otherh);
        }
    }
    sx = n
        .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
        .wrapping_sub(1 as u_int);
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(
        lcroot,
        sx,
        mainh
            .wrapping_add(otherh)
            .wrapping_add(1 as u_int),
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    layout_make_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);
    wpmain = layout_set_first_tiled(w);
    lcmain = (*wpmain).layout_cell as *mut layout_cell;
    (*lcmain).parent = lcroot;
    layout_set_size(lcmain, sx, mainh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*lcmain)
        .entry
        .tqe_next = ::core::ptr::null_mut::<layout_cell>();
    (*lcmain)
        .entry
        .tqe_prev = (*lcroot)
        .cells
        .tqh_last as *mut *mut layout_cell;
    *(*lcroot)
        .cells
        .tqh_last = lcmain as *mut layout_cell;
    (*lcroot)
        .cells
        .tqh_last = &raw mut (*lcmain)
        .entry
        .tqe_next as *mut *mut layout_cell;
    if n == 1 as u_int {
        wp = (*wpmain)
            .entry
            .tqe_next;
        while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
            wp = (*wp)
                .entry
                .tqe_next;
        }
        (*(*wp).layout_cell)
            .entry
            .tqe_next = (*lcroot)
            .cells
            .tqh_first as *mut layout_cell;
        if !(*(*wp).layout_cell)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*lcroot)
                .cells
                .tqh_first)
                .entry
                .tqe_prev = &raw mut (*(*wp).layout_cell)
                .entry
                .tqe_next;
        } else {
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*(*wp).layout_cell)
                .entry
                .tqe_next as *mut *mut layout_cell;
        }
        (*lcroot)
            .cells
            .tqh_first = (*wp).layout_cell as *mut layout_cell;
        (*(*wp).layout_cell)
            .entry
            .tqe_prev = &raw mut (*lcroot)
            .cells
            .tqh_first as *mut *mut layout_cell;
        (*(*wp).layout_cell).parent = lcroot;
        layout_set_size((*wp).layout_cell, sx, otherh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_set_link_floating(w, lcroot);
    } else {
        lcother = layout_create_cell(lcroot);
        layout_set_size(lcother, sx, otherh, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_make_node(lcother, layout_type::LAYOUT_LEFTRIGHT);
        (*lcother)
            .entry
            .tqe_next = (*lcroot)
            .cells
            .tqh_first as *mut layout_cell;
        if !(*lcother)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*lcroot)
                .cells
                .tqh_first)
                .entry
                .tqe_prev = &raw mut (*lcother)
                .entry
                .tqe_next;
        } else {
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lcother)
                .entry
                .tqe_next as *mut *mut layout_cell;
        }
        (*lcroot)
            .cells
            .tqh_first = lcother as *mut layout_cell;
        (*lcother)
            .entry
            .tqe_prev = &raw mut (*lcroot)
            .cells
            .tqh_first as *mut *mut layout_cell;
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if wp != wpmain {
                lcchild = (*wp).layout_cell as *mut layout_cell;
                (*lcchild)
                    .entry
                    .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                (*lcchild)
                    .entry
                    .tqe_prev = (*lcother)
                    .cells
                    .tqh_last as *mut *mut layout_cell;
                *(*lcother)
                    .cells
                    .tqh_last = lcchild as *mut layout_cell;
                (*lcother)
                    .cells
                    .tqh_last = &raw mut (*lcchild)
                    .entry
                    .tqe_next as *mut *mut layout_cell;
                (*lcchild).parent = lcother;
                if layout_cell_is_tiled(lcchild) != 0 {
                    layout_set_size(
                        lcchild,
                        PANE_MINIMUM as u_int,
                        otherh,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                }
            }
            wp = (*wp)
                .entry
                .tqe_next;
        }
        layout_spread_cell(w, lcother);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_h_mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_v(mut w: *mut window) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wpmain: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcmain: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcother: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut mainw: u_int = 0;
    let mut otherw: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_v\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    n = n.wrapping_sub(1);
    sx = (*w)
        .sx
        .wrapping_sub(1 as u_int);
    s = options_get_string((*w).options, b"main-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
    mainw = args_string_percentage(
        s,
        0 as ::core::ffi::c_longlong,
        sx as ::core::ffi::c_longlong,
        sx as ::core::ffi::c_longlong,
        &raw mut cause,
    ) as u_int;
    if !cause.is_null() {
        mainw = 80 as u_int;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainw.wrapping_add(PANE_MINIMUM as u_int) >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u_int {
            mainw = PANE_MINIMUM as u_int;
        } else {
            mainw = sx.wrapping_sub(PANE_MINIMUM as u_int);
        }
        otherw = PANE_MINIMUM as u_int;
    } else {
        s = options_get_string((*w).options, b"other-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
        otherw = args_string_percentage(
            s,
            0 as ::core::ffi::c_longlong,
            sx as ::core::ffi::c_longlong,
            sx as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() || otherw == 0 as u_int {
            otherw = sx.wrapping_sub(mainw);
            free(cause as *mut ::core::ffi::c_void);
        } else if otherw > sx || sx.wrapping_sub(otherw) < mainw {
            otherw = sx.wrapping_sub(mainw);
        } else {
            mainw = sx.wrapping_sub(otherw);
        }
    }
    sy = n
        .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
        .wrapping_sub(1 as u_int);
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(
        lcroot,
        mainw
            .wrapping_add(otherw)
            .wrapping_add(1 as u_int),
        sy,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    layout_make_node(lcroot, layout_type::LAYOUT_LEFTRIGHT);
    wpmain = layout_set_first_tiled(w);
    lcmain = (*wpmain).layout_cell as *mut layout_cell;
    (*lcmain).parent = lcroot;
    layout_set_size(lcmain, mainw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*lcmain)
        .entry
        .tqe_next = ::core::ptr::null_mut::<layout_cell>();
    (*lcmain)
        .entry
        .tqe_prev = (*lcroot)
        .cells
        .tqh_last as *mut *mut layout_cell;
    *(*lcroot)
        .cells
        .tqh_last = lcmain as *mut layout_cell;
    (*lcroot)
        .cells
        .tqh_last = &raw mut (*lcmain)
        .entry
        .tqe_next as *mut *mut layout_cell;
    if n == 1 as u_int {
        wp = (*wpmain)
            .entry
            .tqe_next;
        while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
            wp = (*wp)
                .entry
                .tqe_next;
        }
        (*(*wp).layout_cell)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*(*wp).layout_cell)
            .entry
            .tqe_prev = (*lcroot)
            .cells
            .tqh_last as *mut *mut layout_cell;
        *(*lcroot)
            .cells
            .tqh_last = (*wp).layout_cell as *mut layout_cell;
        (*lcroot)
            .cells
            .tqh_last = &raw mut (*(*wp).layout_cell)
            .entry
            .tqe_next as *mut *mut layout_cell;
        (*(*wp).layout_cell).parent = lcroot;
        layout_set_size((*wp).layout_cell, otherw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_set_link_floating(w, lcroot);
    } else {
        lcother = layout_create_cell(lcroot);
        layout_make_node(lcother, layout_type::LAYOUT_TOPBOTTOM);
        layout_set_size(lcother, otherw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        (*lcother)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*lcother)
            .entry
            .tqe_prev = (*lcroot)
            .cells
            .tqh_last as *mut *mut layout_cell;
        *(*lcroot)
            .cells
            .tqh_last = lcother as *mut layout_cell;
        (*lcroot)
            .cells
            .tqh_last = &raw mut (*lcother)
            .entry
            .tqe_next as *mut *mut layout_cell;
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if wp != wpmain {
                lcchild = (*wp).layout_cell as *mut layout_cell;
                (*lcchild)
                    .entry
                    .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                (*lcchild)
                    .entry
                    .tqe_prev = (*lcother)
                    .cells
                    .tqh_last as *mut *mut layout_cell;
                *(*lcother)
                    .cells
                    .tqh_last = lcchild as *mut layout_cell;
                (*lcother)
                    .cells
                    .tqh_last = &raw mut (*lcchild)
                    .entry
                    .tqe_next as *mut *mut layout_cell;
                (*lcchild).parent = lcother;
                if layout_cell_is_tiled(lcchild) != 0 {
                    layout_set_size(
                        lcchild,
                        otherw,
                        PANE_MINIMUM as u_int,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                }
            }
            wp = (*wp)
                .entry
                .tqe_next;
        }
        layout_spread_cell(w, lcother);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_v\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_v_mirrored(mut w: *mut window) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wpmain: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcmain: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcother: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut mainw: u_int = 0;
    let mut otherw: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_v_mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    n = n.wrapping_sub(1);
    sx = (*w)
        .sx
        .wrapping_sub(1 as u_int);
    s = options_get_string((*w).options, b"main-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
    mainw = args_string_percentage(
        s,
        0 as ::core::ffi::c_longlong,
        sx as ::core::ffi::c_longlong,
        sx as ::core::ffi::c_longlong,
        &raw mut cause,
    ) as u_int;
    if !cause.is_null() {
        mainw = 80 as u_int;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainw.wrapping_add(PANE_MINIMUM as u_int) >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u_int {
            mainw = PANE_MINIMUM as u_int;
        } else {
            mainw = sx.wrapping_sub(PANE_MINIMUM as u_int);
        }
        otherw = PANE_MINIMUM as u_int;
    } else {
        s = options_get_string((*w).options, b"other-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
        otherw = args_string_percentage(
            s,
            0 as ::core::ffi::c_longlong,
            sx as ::core::ffi::c_longlong,
            sx as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() || otherw == 0 as u_int {
            otherw = sx.wrapping_sub(mainw);
            free(cause as *mut ::core::ffi::c_void);
        } else if otherw > sx || sx.wrapping_sub(otherw) < mainw {
            otherw = sx.wrapping_sub(mainw);
        } else {
            mainw = sx.wrapping_sub(otherw);
        }
    }
    sy = n
        .wrapping_mul((PANE_MINIMUM + 1 as ::core::ffi::c_int) as u_int)
        .wrapping_sub(1 as u_int);
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(
        lcroot,
        mainw
            .wrapping_add(otherw)
            .wrapping_add(1 as u_int),
        sy,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    layout_make_node(lcroot, layout_type::LAYOUT_LEFTRIGHT);
    wpmain = layout_set_first_tiled(w);
    lcmain = (*wpmain).layout_cell as *mut layout_cell;
    (*lcmain).parent = lcroot;
    layout_set_size(lcmain, mainw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    (*lcmain)
        .entry
        .tqe_next = ::core::ptr::null_mut::<layout_cell>();
    (*lcmain)
        .entry
        .tqe_prev = (*lcroot)
        .cells
        .tqh_last as *mut *mut layout_cell;
    *(*lcroot)
        .cells
        .tqh_last = lcmain as *mut layout_cell;
    (*lcroot)
        .cells
        .tqh_last = &raw mut (*lcmain)
        .entry
        .tqe_next as *mut *mut layout_cell;
    if n == 1 as u_int {
        wp = (*wpmain)
            .entry
            .tqe_next;
        while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
            wp = (*wp)
                .entry
                .tqe_next;
        }
        (*(*wp).layout_cell)
            .entry
            .tqe_next = (*lcroot)
            .cells
            .tqh_first as *mut layout_cell;
        if !(*(*wp).layout_cell)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*lcroot)
                .cells
                .tqh_first)
                .entry
                .tqe_prev = &raw mut (*(*wp).layout_cell)
                .entry
                .tqe_next;
        } else {
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*(*wp).layout_cell)
                .entry
                .tqe_next as *mut *mut layout_cell;
        }
        (*lcroot)
            .cells
            .tqh_first = (*wp).layout_cell as *mut layout_cell;
        (*(*wp).layout_cell)
            .entry
            .tqe_prev = &raw mut (*lcroot)
            .cells
            .tqh_first as *mut *mut layout_cell;
        (*(*wp).layout_cell).parent = lcroot;
        layout_set_size((*wp).layout_cell, otherw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        layout_set_link_floating(w, lcroot);
    } else {
        lcother = layout_create_cell(lcroot);
        layout_make_node(lcother, layout_type::LAYOUT_TOPBOTTOM);
        layout_set_size(lcother, otherw, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        (*lcother)
            .entry
            .tqe_next = (*lcroot)
            .cells
            .tqh_first as *mut layout_cell;
        if !(*lcother)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*lcroot)
                .cells
                .tqh_first)
                .entry
                .tqe_prev = &raw mut (*lcother)
                .entry
                .tqe_next;
        } else {
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lcother)
                .entry
                .tqe_next as *mut *mut layout_cell;
        }
        (*lcroot)
            .cells
            .tqh_first = lcother as *mut layout_cell;
        (*lcother)
            .entry
            .tqe_prev = &raw mut (*lcroot)
            .cells
            .tqh_first as *mut *mut layout_cell;
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if wp != wpmain {
                lcchild = (*wp).layout_cell as *mut layout_cell;
                (*lcchild)
                    .entry
                    .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                (*lcchild)
                    .entry
                    .tqe_prev = (*lcother)
                    .cells
                    .tqh_last as *mut *mut layout_cell;
                *(*lcother)
                    .cells
                    .tqh_last = lcchild as *mut layout_cell;
                (*lcother)
                    .cells
                    .tqh_last = &raw mut (*lcchild)
                    .entry
                    .tqe_next as *mut *mut layout_cell;
                (*lcchild).parent = lcother;
                if layout_cell_is_tiled(lcchild) != 0 {
                    layout_set_size(
                        lcchild,
                        otherw,
                        PANE_MINIMUM as u_int,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                }
            }
            wp = (*wp)
                .entry
                .tqe_next;
        }
        layout_spread_cell(w, lcother);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_main_v_mirrored\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_tiled(mut w: *mut window) {
    let mut oo: *mut OptionStore = (*w).options;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcrow: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0;
    let mut width: u_int = 0;
    let mut height: u_int = 0;
    let mut used: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut columns: u_int = 0;
    let mut rows: u_int = 0;
    let mut max_columns: u_int = 0;
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_tiled\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    n = window_count_panes(w, 0 as ::core::ffi::c_int);
    if n <= 1 as u_int {
        return;
    }
    max_columns =
        options_get_number(oo, b"tiled-layout-max-columns\0".as_ptr() as *const ::core::ffi::c_char) as u_int;
    columns = 1 as u_int;
    rows = columns;
    while rows.wrapping_mul(columns) < n {
        rows = rows.wrapping_add(1);
        if rows.wrapping_mul(columns) < n && (max_columns == 0 as u_int || columns < max_columns) {
            columns = columns.wrapping_add(1);
        }
    }
    width = (*w)
        .sx
        .wrapping_sub(columns.wrapping_sub(1 as u_int))
        .wrapping_div(columns);
    if width < PANE_MINIMUM as u_int {
        width = PANE_MINIMUM as u_int;
    }
    height = (*w)
        .sy
        .wrapping_sub(rows.wrapping_sub(1 as u_int))
        .wrapping_div(rows);
    if height < PANE_MINIMUM as u_int {
        height = PANE_MINIMUM as u_int;
    }
    sx = width
        .wrapping_add(1 as u_int)
        .wrapping_mul(columns)
        .wrapping_sub(1 as u_int);
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    sy = height
        .wrapping_add(1 as u_int)
        .wrapping_mul(rows)
        .wrapping_sub(1 as u_int);
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(w, 1 as ::core::ffi::c_int);
    (*w).layout_root = layout_create_cell(::core::ptr::null_mut::<layout_cell>()) as *mut layout_cell;
    lcroot = (*w).layout_root as *mut layout_cell;
    layout_set_size(lcroot, sx, sy, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    layout_make_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);
    wp = (*w)
        .panes
        .tqh_first;
    j = 0 as u_int;
    while j < rows {
        while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
            wp = (*wp)
                .entry
                .tqe_next;
        }
        if wp.is_null() {
            break;
        }
        lcchild = (*wp).layout_cell as *mut layout_cell;
        if n.wrapping_sub(j.wrapping_mul(columns)) == 1 as u_int || columns == 1 as u_int {
            (*lcchild).parent = lcroot;
            (*lcchild)
                .entry
                .tqe_next = ::core::ptr::null_mut::<layout_cell>();
            (*lcchild)
                .entry
                .tqe_prev = (*lcroot)
                .cells
                .tqh_last as *mut *mut layout_cell;
            *(*lcroot)
                .cells
                .tqh_last = lcchild as *mut layout_cell;
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lcchild)
                .entry
                .tqe_next as *mut *mut layout_cell;
            layout_set_size(lcchild, (*w).sx, height, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
            wp = (*wp)
                .entry
                .tqe_next;
        } else {
            lcrow = layout_create_cell(lcroot);
            layout_make_node(lcrow, layout_type::LAYOUT_LEFTRIGHT);
            layout_set_size(lcrow, (*w).sx, height, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
            (*lcrow)
                .entry
                .tqe_next = ::core::ptr::null_mut::<layout_cell>();
            (*lcrow)
                .entry
                .tqe_prev = (*lcroot)
                .cells
                .tqh_last as *mut *mut layout_cell;
            *(*lcroot)
                .cells
                .tqh_last = lcrow as *mut layout_cell;
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lcrow)
                .entry
                .tqe_next as *mut *mut layout_cell;
            i = 0 as u_int;
            while i < columns {
                (*lcchild).parent = lcrow;
                (*lcchild)
                    .entry
                    .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                (*lcchild)
                    .entry
                    .tqe_prev = (*lcrow)
                    .cells
                    .tqh_last as *mut *mut layout_cell;
                *(*lcrow)
                    .cells
                    .tqh_last = lcchild as *mut layout_cell;
                (*lcrow)
                    .cells
                    .tqh_last = &raw mut (*lcchild)
                    .entry
                    .tqe_next as *mut *mut layout_cell;
                layout_set_size(lcchild, width, height, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
                wp = (*wp)
                    .entry
                    .tqe_next;
                while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
                    wp = (*wp)
                        .entry
                        .tqe_next;
                }
                if wp.is_null() {
                    break;
                }
                lcchild = (*wp).layout_cell as *mut layout_cell;
                i = i.wrapping_add(1);
            }
            if i == columns {
                i = i.wrapping_sub(1);
            }
            used = i
                .wrapping_add(1 as u_int)
                .wrapping_mul(width.wrapping_add(1 as u_int))
                .wrapping_sub(1 as u_int);
            if (*w).sx > used {
                lcchild = *(*((*lcrow)
                    .cells
                    .tqh_last as *mut layout_cells))
                    .tqh_last as *mut layout_cell;
                layout_resize_adjust(
                    w,
                    lcchild,
                    layout_type::LAYOUT_LEFTRIGHT,
                    (*w).sx
                        .wrapping_sub(used) as ::core::ffi::c_int,
                );
            }
        }
        j = j.wrapping_add(1);
    }
    used = rows
        .wrapping_mul(height)
        .wrapping_add(rows)
        .wrapping_sub(1 as u_int);
    if (*w).sy > used {
        lcrow = *(*((*lcroot)
            .cells
            .tqh_last as *mut layout_cells))
            .tqh_last as *mut layout_cell;
        layout_resize_adjust(
            w,
            lcrow,
            layout_type::LAYOUT_TOPBOTTOM,
            (*w).sy
                .wrapping_sub(used) as ::core::ffi::c_int,
        );
    }
    layout_set_link_floating(w, lcroot);
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    layout_print_cell(
        (*w).layout_root,
        b"layout_set_tiled\0".as_ptr() as *const ::core::ffi::c_char,
        1 as u_int,
    );
    window_resize(
        w,
        (*lcroot)
            .g
            .sx,
        (*lcroot)
            .g
            .sy,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
