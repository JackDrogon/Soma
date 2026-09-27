use crate::mux::model::LayoutNodeKey;
use crate::platform::libc_bindings::{free, strcmp, strlen, strncmp};
use std::ptr;

use crate::app::server_fn::server_redraw_window;
use crate::config::options::{OptionStore, options_get_number, options_get_string};
use crate::mux::layout::{
    layout_fix_offsets, layout_fix_panes, layout_free, layout_print_tree, layout_resize_adjust,
    layout_resize_window_to_root, layout_spread_cell,
};
pub use crate::mux::window::layout_type;
use crate::mux::window::window_count_panes;
pub use crate::mux::window::{window, window_pane};

use crate::events::events_fire_window;

use crate::command::arguments::args_string_percentage;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub arrange: Option<unsafe extern "C" fn(*mut window) -> ()>,
}
pub const PANE_MINIMUM: i32 = 1;

// More tiled panes than window columns can make the border count exceed the width.
fn tiled_cell_size(window: u32, count: u32) -> u32 {
    let borders = count - 1;
    let size = window.wrapping_sub(borders) / count;
    size.max(PANE_MINIMUM as u32)
}

// A cell size from the wrapped border subtraction above can wrap again here.
fn cells_span(size: u32, count: u32) -> u32 {
    size.wrapping_add(1)
        .wrapping_mul(count)
        .wrapping_sub(1)
}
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
pub unsafe extern "C" fn layout_set_lookup(mut name: *const ::core::ffi::c_char) -> i32 {
    let mut i: u32 = 0;
    let mut matched: i32 = -1 as i32;
    i = 0 as u32;
    while (i as usize) < size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() {
        if strcmp(layout_sets[i as usize].name, name) == 0 as i32 {
            return i as i32;
        }
        i += 1;
    }
    i = 0 as u32;
    while (i as usize) < size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() {
        if strncmp(layout_sets[i as usize].name, name, strlen(name)) == 0 as i32 {
            if matched != -1 as i32 {
                return -1 as i32;
            }
            matched = i as i32;
        }
        i += 1;
    }
    return matched;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_select(mut w: *mut window, mut layout: u32) -> u32 {
    if layout as usize > size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() - 1 {
        layout = (size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() - 1) as u32;
    }
    if layout_sets[layout as usize]
        .arrange
        .is_some()
    {
        layout_sets[layout as usize]
            .arrange
            .expect("non-null function pointer")(w);
    }
    (*w).lastlayout = layout as i32;
    return layout;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_next(mut w: *mut window) -> u32 {
    let mut layout: u32 = 0;
    if (*w).lastlayout == -1 as i32 {
        layout = 0 as u32;
    } else {
        layout = ((*w).lastlayout + 1 as i32) as u32;
        if layout as usize > size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() - 1 {
            layout = 0 as u32;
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
    (*w).lastlayout = layout as i32;
    return layout;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_set_previous(mut w: *mut window) -> u32 {
    let mut layout: u32 = 0;
    if (*w).lastlayout == -1 as i32 {
        layout = (size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() - 1) as u32;
    } else {
        layout = (*w).lastlayout as u32;
        if layout == 0 as u32 {
            layout = (size_of::<[C2Rust_Unnamed_35; 7]>() / size_of::<C2Rust_Unnamed_35>() - 1) as u32;
        } else {
            layout -= 1;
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
    (*w).lastlayout = layout as i32;
    return layout;
}
unsafe extern "C" fn layout_set_first_tiled(window_pointer: *mut window) -> *mut window_pane {
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        let pane = &*pane_pointer;
        if let Some(cell) = pane.layout_cell() {
            if (*window_pointer)
                .layout
                .is_tiled(cell)
            {
                return pane_pointer;
            }
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}
unsafe fn layout_set_link_floating(window_pointer: *mut window, root: LayoutNodeKey) {
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        let pane = &*pane_pointer;
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        if !(*window_pointer)
            .layout
            .is_tiled(cell)
        {
            (*window_pointer)
                .layout
                .append(root, cell);
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
}
unsafe extern "C" fn layout_set_even(window_pointer: *mut window, kind: layout_type) {
    let window = &mut *window_pointer;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_even".as_ptr(), 1);
    let pane_count = window_count_panes(window_pointer, 0);
    if pane_count <= 1 {
        return;
    }
    let (width, height) = if kind == layout_type::LAYOUT_LEFTRIGHT {
        (
            window
                .sx
                .max(pane_count * (PANE_MINIMUM as u32 + 1) - 1),
            window.sy,
        )
    } else {
        (
            window.sx,
            window
                .sy
                .max(pane_count * (PANE_MINIMUM as u32 + 1) - 1),
        )
    };
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, width, height, 0, 0);
    window
        .layout
        .make_node(root, kind);
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        let pane = &*pane_pointer;
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        window
            .layout
            .append(root, cell);
        if window
            .layout
            .is_tiled(cell)
        {
            window
                .layout
                .set_dimensions(cell, window.sx, window.sy);
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
    layout_spread_cell(window, root);
    layout_fix_offsets(window);
    layout_fix_panes(&mut *window_pointer, None);
    layout_print_tree(&window.layout, root, c"layout_set_even".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(c"window-layout-changed".as_ptr(), window_pointer);
    server_redraw_window(window_pointer);
}
unsafe extern "C" fn layout_set_even_h(mut w: *mut window) {
    layout_set_even(w, layout_type::LAYOUT_LEFTRIGHT);
}
unsafe extern "C" fn layout_set_even_v(mut w: *mut window) {
    layout_set_even(w, layout_type::LAYOUT_TOPBOTTOM);
}
unsafe extern "C" fn layout_set_main_h(mut w: *mut window) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wpmain: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainh: u32 = 0;
    let mut otherh: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let window = &mut *w;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_main_h".as_ptr(), 1);
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sy = (*w).sy - 1;
    s = options_get_string((*w).options, b"main-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
    mainh = args_string_percentage(s, 0 as i64, sy as i64, sy as i64, &raw mut cause) as u32;
    if !cause.is_null() {
        mainh = 24 as u32;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainh + PANE_MINIMUM as u32 >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainh = PANE_MINIMUM as u32;
        } else {
            mainh = sy - PANE_MINIMUM as u32;
        }
        otherh = PANE_MINIMUM as u32;
    } else {
        s = options_get_string((*w).options, b"other-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
        otherh = args_string_percentage(s, 0 as i64, sy as i64, sy as i64, &raw mut cause) as u32;
        if !cause.is_null() || otherh == 0 as u32 {
            // `mainh + PANE_MINIMUM < sy`, so `mainh < sy`.
            otherh = sy - mainh;
            free(cause as *mut ::core::ffi::c_void);
        } else if otherh > sy || sy - otherh < mainh {
            otherh = sy - mainh;
        } else {
            mainh = sy - otherh;
        }
    }
    sx = n * ((PANE_MINIMUM + 1) as u32) - 1;
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, sx, mainh + otherh + 1, 0, 0);
    window
        .layout
        .make_node(root, layout_type::LAYOUT_TOPBOTTOM);
    wpmain = layout_set_first_tiled(w);
    let main_cell = (*wpmain)
        .layout_cell()
        .expect("pane must have a layout cell");
    window
        .layout
        .set_size(main_cell, sx, mainh, 0, 0);
    window
        .layout
        .append(root, main_cell);
    if n == 1 as u32 {
        wp = crate::mux::window::window_pane_next(w, wpmain);
        while !wp.is_null() {
            let cell = (*wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        let cell = (*wp)
            .layout_cell()
            .expect("pane must have a layout cell");
        window
            .layout
            .append(root, cell);
        window
            .layout
            .set_size(cell, sx, otherh, 0, 0);
        layout_set_link_floating(w, root);
    } else {
        let other = window
            .layout
            .create(Some(root));
        window
            .layout
            .set_size(other, sx, otherh, 0, 0);
        window
            .layout
            .make_node(other, layout_type::LAYOUT_LEFTRIGHT);
        window
            .layout
            .append(root, other);
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if wp != wpmain {
                let child = (*wp)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                window
                    .layout
                    .append(other, child);
                if window
                    .layout
                    .is_tiled(child)
                {
                    window
                        .layout
                        .set_size(child, PANE_MINIMUM as u32, otherh, 0, 0);
                }
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        layout_spread_cell(window, other);
    }
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_main_h".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_h_mirrored(mut w: *mut window) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wpmain: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainh: u32 = 0;
    let mut otherh: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let window = &mut *w;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_main_h_mirrored".as_ptr(), 1);
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sy = (*w).sy - 1;
    s = options_get_string((*w).options, b"main-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
    mainh = args_string_percentage(s, 0 as i64, sy as i64, sy as i64, &raw mut cause) as u32;
    if !cause.is_null() {
        mainh = 24 as u32;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainh + PANE_MINIMUM as u32 >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainh = PANE_MINIMUM as u32;
        } else {
            mainh = sy - PANE_MINIMUM as u32;
        }
        otherh = PANE_MINIMUM as u32;
    } else {
        s = options_get_string((*w).options, b"other-pane-height\0".as_ptr() as *const ::core::ffi::c_char);
        otherh = args_string_percentage(s, 0 as i64, sy as i64, sy as i64, &raw mut cause) as u32;
        if !cause.is_null() || otherh == 0 as u32 {
            // `mainh + PANE_MINIMUM < sy`, so `mainh < sy`.
            otherh = sy - mainh;
            free(cause as *mut ::core::ffi::c_void);
        } else if otherh > sy || sy - otherh < mainh {
            otherh = sy - mainh;
        } else {
            mainh = sy - otherh;
        }
    }
    sx = n * ((PANE_MINIMUM + 1) as u32) - 1;
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, sx, mainh + otherh + 1, 0, 0);
    window
        .layout
        .make_node(root, layout_type::LAYOUT_TOPBOTTOM);
    wpmain = layout_set_first_tiled(w);
    let main_cell = (*wpmain)
        .layout_cell()
        .expect("pane must have a layout cell");
    window
        .layout
        .set_size(main_cell, sx, mainh, 0, 0);
    window
        .layout
        .append(root, main_cell);
    if n == 1 as u32 {
        wp = crate::mux::window::window_pane_next(w, wpmain);
        while !wp.is_null() {
            let cell = (*wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        let cell = (*wp)
            .layout_cell()
            .expect("pane must have a layout cell");
        window
            .layout
            .prepend(root, cell);
        window
            .layout
            .set_size(cell, sx, otherh, 0, 0);
        layout_set_link_floating(w, root);
    } else {
        let other = window
            .layout
            .create(Some(root));
        window
            .layout
            .set_size(other, sx, otherh, 0, 0);
        window
            .layout
            .make_node(other, layout_type::LAYOUT_LEFTRIGHT);
        window
            .layout
            .prepend(root, other);
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if wp != wpmain {
                let child = (*wp)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                window
                    .layout
                    .append(other, child);
                if window
                    .layout
                    .is_tiled(child)
                {
                    window
                        .layout
                        .set_size(child, PANE_MINIMUM as u32, otherh, 0, 0);
                }
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        layout_spread_cell(window, other);
    }
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_main_h_mirrored".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_v(mut w: *mut window) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wpmain: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainw: u32 = 0;
    let mut otherw: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let window = &mut *w;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_main_v".as_ptr(), 1);
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sx = (*w).sx - 1;
    s = options_get_string((*w).options, b"main-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
    mainw = args_string_percentage(s, 0 as i64, sx as i64, sx as i64, &raw mut cause) as u32;
    if !cause.is_null() {
        mainw = 80 as u32;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainw + PANE_MINIMUM as u32 >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainw = PANE_MINIMUM as u32;
        } else {
            mainw = sx - PANE_MINIMUM as u32;
        }
        otherw = PANE_MINIMUM as u32;
    } else {
        s = options_get_string((*w).options, b"other-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
        otherw = args_string_percentage(s, 0 as i64, sx as i64, sx as i64, &raw mut cause) as u32;
        if !cause.is_null() || otherw == 0 as u32 {
            // `mainw + PANE_MINIMUM < sx`, so `mainw < sx`.
            otherw = sx - mainw;
            free(cause as *mut ::core::ffi::c_void);
        } else if otherw > sx || sx - otherw < mainw {
            otherw = sx - mainw;
        } else {
            mainw = sx - otherw;
        }
    }
    sy = n * ((PANE_MINIMUM + 1) as u32) - 1;
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, mainw + otherw + 1, sy, 0, 0);
    window
        .layout
        .make_node(root, layout_type::LAYOUT_LEFTRIGHT);
    wpmain = layout_set_first_tiled(w);
    let main_cell = (*wpmain)
        .layout_cell()
        .expect("pane must have a layout cell");
    window
        .layout
        .set_size(main_cell, mainw, sy, 0, 0);
    window
        .layout
        .append(root, main_cell);
    if n == 1 as u32 {
        wp = crate::mux::window::window_pane_next(w, wpmain);
        while !wp.is_null() {
            let cell = (*wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        let cell = (*wp)
            .layout_cell()
            .expect("pane must have a layout cell");
        window
            .layout
            .append(root, cell);
        window
            .layout
            .set_size(cell, otherw, sy, 0, 0);
        layout_set_link_floating(w, root);
    } else {
        let other = window
            .layout
            .create(Some(root));
        window
            .layout
            .make_node(other, layout_type::LAYOUT_TOPBOTTOM);
        window
            .layout
            .set_size(other, otherw, sy, 0, 0);
        window
            .layout
            .append(root, other);
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if wp != wpmain {
                let child = (*wp)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                window
                    .layout
                    .append(other, child);
                if window
                    .layout
                    .is_tiled(child)
                {
                    window
                        .layout
                        .set_size(child, otherw, PANE_MINIMUM as u32, 0, 0);
                }
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        layout_spread_cell(window, other);
    }
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_main_v".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_main_v_mirrored(mut w: *mut window) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wpmain: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainw: u32 = 0;
    let mut otherw: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let window = &mut *w;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_main_v_mirrored".as_ptr(), 1);
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sx = (*w).sx - 1;
    s = options_get_string((*w).options, b"main-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
    mainw = args_string_percentage(s, 0 as i64, sx as i64, sx as i64, &raw mut cause) as u32;
    if !cause.is_null() {
        mainw = 80 as u32;
        free(cause as *mut ::core::ffi::c_void);
    }
    if mainw + PANE_MINIMUM as u32 >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainw = PANE_MINIMUM as u32;
        } else {
            mainw = sx - PANE_MINIMUM as u32;
        }
        otherw = PANE_MINIMUM as u32;
    } else {
        s = options_get_string((*w).options, b"other-pane-width\0".as_ptr() as *const ::core::ffi::c_char);
        otherw = args_string_percentage(s, 0 as i64, sx as i64, sx as i64, &raw mut cause) as u32;
        if !cause.is_null() || otherw == 0 as u32 {
            // `mainw + PANE_MINIMUM < sx`, so `mainw < sx`.
            otherw = sx - mainw;
            free(cause as *mut ::core::ffi::c_void);
        } else if otherw > sx || sx - otherw < mainw {
            otherw = sx - mainw;
        } else {
            mainw = sx - otherw;
        }
    }
    sy = n * ((PANE_MINIMUM + 1) as u32) - 1;
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, mainw + otherw + 1, sy, 0, 0);
    window
        .layout
        .make_node(root, layout_type::LAYOUT_LEFTRIGHT);
    wpmain = layout_set_first_tiled(w);
    let main_cell = (*wpmain)
        .layout_cell()
        .expect("pane must have a layout cell");
    window
        .layout
        .set_size(main_cell, mainw, sy, 0, 0);
    window
        .layout
        .append(root, main_cell);
    if n == 1 as u32 {
        wp = crate::mux::window::window_pane_next(w, wpmain);
        while !wp.is_null() {
            let cell = (*wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        let cell = (*wp)
            .layout_cell()
            .expect("pane must have a layout cell");
        window
            .layout
            .prepend(root, cell);
        window
            .layout
            .set_size(cell, otherw, sy, 0, 0);
        layout_set_link_floating(w, root);
    } else {
        let other = window
            .layout
            .create(Some(root));
        window
            .layout
            .make_node(other, layout_type::LAYOUT_TOPBOTTOM);
        window
            .layout
            .set_size(other, otherw, sy, 0, 0);
        window
            .layout
            .prepend(root, other);
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if wp != wpmain {
                let child = (*wp)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                window
                    .layout
                    .append(other, child);
                if window
                    .layout
                    .is_tiled(child)
                {
                    window
                        .layout
                        .set_size(child, otherw, PANE_MINIMUM as u32, 0, 0);
                }
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        layout_spread_cell(window, other);
    }
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_main_v_mirrored".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
unsafe extern "C" fn layout_set_tiled(mut w: *mut window) {
    let mut oo: *mut OptionStore = (*w).options;
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut used: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut columns: u32 = 0;
    let mut rows: u32 = 0;
    let mut max_columns: u32 = 0;
    let window = &mut *w;
    let old_root = window
        .layout_root()
        .expect("layout window must have a root");
    layout_print_tree(&window.layout, old_root, c"layout_set_tiled".as_ptr(), 1);
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    max_columns =
        options_get_number(oo, b"tiled-layout-max-columns\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    columns = 1 as u32;
    rows = columns;
    while rows * columns < n {
        rows += 1;
        if rows * columns < n && (max_columns == 0 as u32 || columns < max_columns) {
            columns += 1;
        }
    }
    width = tiled_cell_size((*w).sx, columns);
    height = tiled_cell_size((*w).sy, rows);
    sx = cells_span(width, columns);
    if sx < (*w).sx {
        sx = (*w).sx;
    }
    sy = cells_span(height, rows);
    if sy < (*w).sy {
        sy = (*w).sy;
    }
    layout_free(window, true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, sx, sy, 0, 0);
    window
        .layout
        .make_node(root, layout_type::LAYOUT_TOPBOTTOM);
    wp = crate::mux::window::window_pane_first(w);
    j = 0 as u32;
    while j < rows {
        while !wp.is_null() {
            let cell = (*wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        if wp.is_null() {
            break;
        }
        let mut child = (*wp)
            .layout_cell()
            .expect("pane must have a layout cell");
        if j * columns == n - 1 || columns == 1 as u32 {
            window
                .layout
                .append(root, child);
            window
                .layout
                .set_size(child, window.sx, height, 0, 0);
            wp = crate::mux::window::window_pane_next(w, wp);
        } else {
            let row = window
                .layout
                .create(Some(root));
            window
                .layout
                .make_node(row, layout_type::LAYOUT_LEFTRIGHT);
            window
                .layout
                .set_size(row, window.sx, height, 0, 0);
            window
                .layout
                .append(root, row);
            i = 0 as u32;
            while i < columns {
                window
                    .layout
                    .append(row, child);
                window
                    .layout
                    .set_size(child, width, height, 0, 0);
                wp = crate::mux::window::window_pane_next(w, wp);
                while !wp.is_null() {
                    let cell = (*wp)
                        .layout_cell()
                        .expect("pane must have a layout cell");
                    if window
                        .layout
                        .is_tiled(cell)
                    {
                        break;
                    }
                    wp = crate::mux::window::window_pane_next(w, wp);
                }
                if wp.is_null() {
                    break;
                }
                child = (*wp)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                i += 1;
            }
            if i == columns {
                i -= 1;
            }
            used = cells_span(width, i + 1);
            if window.sx > used {
                let last_child = window
                    .layout
                    .last_child(row)
                    .expect("layout row must have a child");
                layout_resize_adjust(
                    window,
                    last_child,
                    layout_type::LAYOUT_LEFTRIGHT,
                    (window.sx - used) as i32,
                );
            }
        }
        j += 1;
    }
    used = cells_span(height, rows);
    if window.sy > used {
        let last_row = window
            .layout
            .last_child(root)
            .expect("layout root must have a row");
        layout_resize_adjust(window, last_row, layout_type::LAYOUT_TOPBOTTOM, (window.sy - used) as i32);
    }
    layout_set_link_floating(w, root);
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_tiled".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
}
