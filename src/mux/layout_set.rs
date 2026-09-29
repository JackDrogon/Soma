use crate::app::core::CoreState;
use crate::mux::model::LayoutNodeKey;
use std::{
    ffi::{CStr, c_char},
    ptr,
};

use crate::app::server_fn::server_redraw_window;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::mux::layout::{
    layout_fix_offsets, layout_fix_panes, layout_print_tree, layout_resize_adjust, layout_resize_window_to_root,
    layout_spread_cell,
};
pub use crate::mux::window::LayoutCellKind;
use crate::mux::window::window_count_panes;
pub use crate::mux::window::{Pane, Window};

use crate::events::{Notification, NotificationData, events_fire};

use crate::command::arguments::parse_percentage;
#[derive(Copy, Clone)]
struct LayoutSet {
    name: &'static CStr,
    arrange: unsafe fn(*mut Window),
}
pub const PANE_MINIMUM: i32 = 1;
fn layout_set_print_tree(window: &Window, header: *const c_char) {
    if let Some(root) = window.layout_root() {
        layout_print_tree(&window.layout, root, header, 1);
    }
}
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

fn layout_option_percentage(
    core: &CoreState,
    owner: OptionOwner,
    name: &[u8],
    maximum: u32,
    fallback: u32,
) -> u32 {
    let value = option_string(core, owner, name);
    match parse_percentage(&value, 0, maximum as i64, maximum as i64) {
        Ok(value) => value as u32,
        Err(_) => fallback,
    }
}
static LAYOUT_SETS: [LayoutSet; 7] = [
    LayoutSet {
        name: c"even-horizontal",
        arrange: layout_set_even_h,
    },
    LayoutSet {
        name: c"even-vertical",
        arrange: layout_set_even_v,
    },
    LayoutSet {
        name: c"main-horizontal",
        arrange: layout_set_main_h,
    },
    LayoutSet {
        name: c"main-horizontal-mirrored",
        arrange: layout_set_main_h_mirrored,
    },
    LayoutSet {
        name: c"main-vertical",
        arrange: layout_set_main_v,
    },
    LayoutSet {
        name: c"main-vertical-mirrored",
        arrange: layout_set_main_v_mirrored,
    },
    LayoutSet {
        name: c"tiled",
        arrange: layout_set_tiled,
    },
];
pub fn layout_set_lookup(name: &CStr) -> i32 {
    let mut matched = -1;
    for (index, layout_set) in LAYOUT_SETS
        .iter()
        .enumerate()
    {
        if layout_set.name == name {
            return index as i32;
        }
    }
    for (index, layout_set) in LAYOUT_SETS
        .iter()
        .enumerate()
    {
        if layout_set
            .name
            .to_bytes()
            .starts_with(name.to_bytes())
        {
            if matched != -1 {
                return -1;
            }
            matched = index as i32;
        }
    }
    matched
}
pub unsafe fn layout_set_select(window_pointer: *mut Window, mut layout: u32) -> u32 {
    if layout as usize >= LAYOUT_SETS.len() {
        layout = (LAYOUT_SETS.len() - 1) as u32;
    }
    (LAYOUT_SETS[layout as usize].arrange)(window_pointer);
    (*window_pointer).lastlayout = layout as i32;
    layout
}
pub unsafe fn layout_set_next(window_pointer: *mut Window) -> u32 {
    let layout = if (*window_pointer).lastlayout == -1 {
        0
    } else {
        let next = ((*window_pointer).lastlayout + 1) as u32;
        if next as usize >= LAYOUT_SETS.len() { 0 } else { next }
    };
    (LAYOUT_SETS[layout as usize].arrange)(window_pointer);
    (*window_pointer).lastlayout = layout as i32;
    layout
}
pub unsafe fn layout_set_previous(window_pointer: *mut Window) -> u32 {
    let layout = if (*window_pointer).lastlayout == -1 {
        (LAYOUT_SETS.len() - 1) as u32
    } else {
        let previous = (*window_pointer).lastlayout as u32;
        if previous == 0 {
            (LAYOUT_SETS.len() - 1) as u32
        } else {
            previous - 1
        }
    };
    (LAYOUT_SETS[layout as usize].arrange)(window_pointer);
    (*window_pointer).lastlayout = layout as i32;
    layout
}
unsafe fn layout_set_first_tiled(window_pointer: *mut Window) -> *mut Pane {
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
unsafe fn layout_set_link_floating(window_pointer: *mut Window, root: LayoutNodeKey) {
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
unsafe fn layout_set_even(window_pointer: *mut Window, kind: LayoutCellKind) {
    let window = &mut *window_pointer;
    layout_set_print_tree(window, c"layout_set_even".as_ptr());
    let pane_count = window_count_panes(window_pointer, 0);
    if pane_count <= 1 {
        return;
    }
    let (width, height) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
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
    window.clear_layout(true);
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
    server_redraw_window(window_pointer);
}
unsafe fn layout_set_even_h(window_pointer: *mut Window) {
    layout_set_even(window_pointer, LayoutCellKind::LAYOUT_LEFTRIGHT);
}
unsafe fn layout_set_even_v(window_pointer: *mut Window) {
    layout_set_even(window_pointer, LayoutCellKind::LAYOUT_TOPBOTTOM);
}
unsafe fn layout_set_main_h(w: *mut Window) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut wpmain: *mut Pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainh: u32 = 0;
    let mut otherh: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let window = &mut *w;
    layout_set_print_tree(window, c"layout_set_main_h".as_ptr());
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sy = (*w).sy - 1;
    let model = window.model();
    let owner = window.option_owner();
    mainh = layout_option_percentage(model.state(), owner, b"main-pane-height", sy, 24);
    if mainh + PANE_MINIMUM as u32 >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainh = PANE_MINIMUM as u32;
        } else {
            mainh = sy - PANE_MINIMUM as u32;
        }
        otherh = PANE_MINIMUM as u32;
    } else {
        otherh = layout_option_percentage(model.state(), owner, b"other-pane-height", sy, 0);
        if otherh == 0 as u32 {
            // `mainh + PANE_MINIMUM < sy`, so `mainh < sy`.
            otherh = sy - mainh;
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
    window.clear_layout(true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, sx, mainh + otherh + 1, 0, 0);
    window
        .layout
        .make_node(root, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
            .make_node(other, LayoutCellKind::LAYOUT_LEFTRIGHT);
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
}
unsafe fn layout_set_main_h_mirrored(w: *mut Window) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut wpmain: *mut Pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainh: u32 = 0;
    let mut otherh: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let window = &mut *w;
    layout_set_print_tree(window, c"layout_set_main_h_mirrored".as_ptr());
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sy = (*w).sy - 1;
    let model = window.model();
    let owner = window.option_owner();
    mainh = layout_option_percentage(model.state(), owner, b"main-pane-height", sy, 24);
    if mainh + PANE_MINIMUM as u32 >= sy {
        if sy <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainh = PANE_MINIMUM as u32;
        } else {
            mainh = sy - PANE_MINIMUM as u32;
        }
        otherh = PANE_MINIMUM as u32;
    } else {
        otherh = layout_option_percentage(model.state(), owner, b"other-pane-height", sy, 0);
        if otherh == 0 as u32 {
            // `mainh + PANE_MINIMUM < sy`, so `mainh < sy`.
            otherh = sy - mainh;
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
    window.clear_layout(true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, sx, mainh + otherh + 1, 0, 0);
    window
        .layout
        .make_node(root, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
            .make_node(other, LayoutCellKind::LAYOUT_LEFTRIGHT);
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
}
unsafe fn layout_set_main_v(w: *mut Window) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut wpmain: *mut Pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainw: u32 = 0;
    let mut otherw: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let window = &mut *w;
    layout_set_print_tree(window, c"layout_set_main_v".as_ptr());
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sx = (*w).sx - 1;
    let model = window.model();
    let owner = window.option_owner();
    mainw = layout_option_percentage(model.state(), owner, b"main-pane-width", sx, 80);
    if mainw + PANE_MINIMUM as u32 >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainw = PANE_MINIMUM as u32;
        } else {
            mainw = sx - PANE_MINIMUM as u32;
        }
        otherw = PANE_MINIMUM as u32;
    } else {
        otherw = layout_option_percentage(model.state(), owner, b"other-pane-width", sx, 0);
        if otherw == 0 as u32 {
            // `mainw + PANE_MINIMUM < sx`, so `mainw < sx`.
            otherw = sx - mainw;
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
    window.clear_layout(true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, mainw + otherw + 1, sy, 0, 0);
    window
        .layout
        .make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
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
            .make_node(other, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
}
unsafe fn layout_set_main_v_mirrored(w: *mut Window) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut wpmain: *mut Pane = ptr::null_mut();
    let mut n: u32 = 0;
    let mut mainw: u32 = 0;
    let mut otherw: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let window = &mut *w;
    layout_set_print_tree(window, c"layout_set_main_v_mirrored".as_ptr());
    n = window_count_panes(w, 0 as i32);
    if n <= 1 as u32 {
        return;
    }
    n -= 1;
    sx = (*w).sx - 1;
    let model = window.model();
    let owner = window.option_owner();
    mainw = layout_option_percentage(model.state(), owner, b"main-pane-width", sx, 80);
    if mainw + PANE_MINIMUM as u32 >= sx {
        if sx <= (PANE_MINIMUM + PANE_MINIMUM) as u32 {
            mainw = PANE_MINIMUM as u32;
        } else {
            mainw = sx - PANE_MINIMUM as u32;
        }
        otherw = PANE_MINIMUM as u32;
    } else {
        otherw = layout_option_percentage(model.state(), owner, b"other-pane-width", sx, 0);
        if otherw == 0 as u32 {
            // `mainw + PANE_MINIMUM < sx`, so `mainw < sx`.
            otherw = sx - mainw;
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
    window.clear_layout(true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, mainw + otherw + 1, sy, 0, 0);
    window
        .layout
        .make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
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
            .make_node(other, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
}
unsafe fn layout_set_tiled(window_pointer: *mut Window) {
    let window = &mut *window_pointer;
    layout_set_print_tree(window, c"layout_set_tiled".as_ptr());
    let pane_count = window_count_panes(window_pointer, 0);
    if pane_count <= 1 {
        return;
    }

    let model = window.model();
    let owner = window.option_owner();
    let max_columns = option_number(model.state(), owner, b"tiled-layout-max-columns") as u32;
    let mut columns = 1;
    let mut rows = 1;
    while rows * columns < pane_count {
        rows += 1;
        if rows * columns < pane_count && (max_columns == 0 || columns < max_columns) {
            columns += 1;
        }
    }

    let cell_width = tiled_cell_size(window.sx, columns);
    let cell_height = tiled_cell_size(window.sy, rows);
    let layout_width = cells_span(cell_width, columns).max(window.sx);
    let layout_height = cells_span(cell_height, rows).max(window.sy);
    window.clear_layout(true);
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, layout_width, layout_height, 0, 0);
    window
        .layout
        .make_node(root, LayoutCellKind::LAYOUT_TOPBOTTOM);

    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    let mut row_index = 0;
    while row_index < rows {
        while !pane_pointer.is_null() {
            let cell = (*pane_pointer)
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                break;
            }
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        if pane_pointer.is_null() {
            break;
        }
        let mut child = (*pane_pointer)
            .layout_cell()
            .expect("pane must have a layout cell");
        if row_index * columns == pane_count - 1 || columns == 1 {
            window
                .layout
                .append(root, child);
            window
                .layout
                .set_size(child, window.sx, cell_height, 0, 0);
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        } else {
            let row = window
                .layout
                .create(Some(root));
            window
                .layout
                .make_node(row, LayoutCellKind::LAYOUT_LEFTRIGHT);
            window
                .layout
                .set_size(row, window.sx, cell_height, 0, 0);
            window
                .layout
                .append(root, row);

            let mut column_index = 0;
            while column_index < columns {
                window
                    .layout
                    .append(row, child);
                window
                    .layout
                    .set_size(child, cell_width, cell_height, 0, 0);
                pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
                while !pane_pointer.is_null() {
                    let cell = (*pane_pointer)
                        .layout_cell()
                        .expect("pane must have a layout cell");
                    if window
                        .layout
                        .is_tiled(cell)
                    {
                        break;
                    }
                    pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
                }
                if pane_pointer.is_null() {
                    break;
                }
                child = (*pane_pointer)
                    .layout_cell()
                    .expect("pane must have a layout cell");
                column_index += 1;
            }
            if column_index == columns {
                column_index -= 1;
            }
            let used_width = cells_span(cell_width, column_index + 1);
            if window.sx > used_width {
                let last_child = window
                    .layout
                    .last_child(row)
                    .expect("layout row must have a child");
                layout_resize_adjust(
                    window,
                    last_child,
                    LayoutCellKind::LAYOUT_LEFTRIGHT,
                    (window.sx - used_width) as i32,
                );
            }
        }
        row_index += 1;
    }
    let used_height = cells_span(cell_height, rows);
    if window.sy > used_height {
        let last_row = window
            .layout
            .last_child(root)
            .expect("layout root must have a row");
        layout_resize_adjust(
            window,
            last_row,
            LayoutCellKind::LAYOUT_TOPBOTTOM,
            (window.sy - used_height) as i32,
        );
    }
    layout_set_link_floating(window_pointer, root);
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    layout_print_tree(&window.layout, root, c"layout_set_tiled".as_ptr(), 1);
    layout_resize_window_to_root(window, root);
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
    server_redraw_window(window_pointer);
}
#[cfg(test)]
mod tests {
    use {super::*, crate::mux::window::window_empty};

    #[test]
    fn predefined_layouts_ignore_a_rootless_empty_window() {
        let mut window = window_empty();
        for layout in 0..7 {
            // SAFETY: the stack-owned window remains live for the call and has no panes to traverse.
            unsafe { layout_set_select(&raw mut window, layout) };
            assert_eq!(window.layout_root(), None);
        }
    }
}
