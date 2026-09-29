use super::*;

pub unsafe fn window_resize(
    window_pointer: *mut Window,
    width: u32,
    height: u32,
    mut horizontal_pixels: i32,
    mut vertical_pixels: i32,
) {
    if horizontal_pixels == 0 {
        horizontal_pixels = DEFAULT_XPIXEL;
    }
    if vertical_pixels == 0 {
        vertical_pixels = DEFAULT_YPIXEL;
    }
    crate::log_debug!(
        "window_resize: @{} resize {}x{} ({}x{})",
        (*window_pointer)
            .id
            .get(),
        width,
        height,
        if horizontal_pixels == -1 {
            (*window_pointer).xpixel
        } else {
            horizontal_pixels as u32
        },
        if vertical_pixels == -1 {
            (*window_pointer).ypixel
        } else {
            vertical_pixels as u32
        }
    );
    (*window_pointer).sx = width;
    (*window_pointer).sy = height;
    let window = &mut *window_pointer;
    if let Some(menu) = window
        .menu
        .as_deref_mut()
    {
        menu_resize(ptr::from_mut(menu), window_pointer);
        server_redraw_window(window_pointer);
    }
    if horizontal_pixels != -1 {
        (*window_pointer).xpixel = horizontal_pixels as u32;
    }
    if vertical_pixels != -1 {
        (*window_pointer).ypixel = vertical_pixels as u32;
    }
    redraw_invalidate_scene(window_pointer);
}

pub unsafe fn window_pane_send_resize(pane_pointer: *mut Pane, width: u32, height: u32) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let mut terminal_size = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let Some(fd) = window_pane_fd(pane_pointer) else {
        return;
    };
    crate::log_debug!(
        "window_pane_send_resize: %{} resize to {},{}",
        pane.id
            .get(),
        width,
        height
    );
    terminal_size.ws_col = width as u16;
    terminal_size.ws_row = height as u16;
    // winsize stores only the low 16 bits.
    let window = &*window_pointer;
    terminal_size.ws_xpixel = (window.xpixel as u64 * u64::from(terminal_size.ws_col)) as u16;
    terminal_size.ws_ypixel = (window.ypixel as u64 * u64::from(terminal_size.ws_row)) as u16;
    if ioctl(fd, TIOCSWINSZ as u64, &raw mut terminal_size) == -1 {
        crate::fatal!(nix::errno::Errno::last(), "ioctl failed");
    }
}

pub unsafe fn window_has_floating_panes(window_pointer: *mut Window) -> i32 {
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if window_pane_is_floating(pane_pointer) != 0 {
            return 1;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    0
}

pub unsafe fn window_has_pane(window_pointer: *mut Window, pane_pointer: *mut Pane) -> i32 {
    let Some(pane) = pane_pointer.as_ref() else {
        return 0;
    };
    (*window_pointer)
        .panes
        .contains(&pane.model_key()) as i32
}

pub unsafe fn window_pane_contains(pane_pointer: *mut Pane, x: u32, y: u32) -> i32 {
    let mut xoff = 0;
    let mut yoff = 0;
    let mut sx = 0;
    let mut sy = 0;
    if window_pane_is_visible(pane_pointer) == 0 {
        return 0;
    }
    window_pane_full_size_offset(pane_pointer, &mut xoff, &mut yoff, &mut sx, &mut sy);
    if window_pane_is_floating(pane_pointer) == 0 {
        if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
            return 0;
        }
        if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
            return 0;
        }
    } else if window_pane_get_pane_lines(pane_pointer).0 == PaneBorderLines::PANE_LINES_NONE.0 {
        if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
            return 0;
        }
        if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
            return 0;
        }
    } else {
        if (x as i32) < xoff - 1 || x > (xoff + sx as i32) as u32 {
            return 0;
        }
        if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
            return 0;
        }
    }
    1
}

fn pane_ranges_overlap(start: i32, end: i32, target_start: i32, target_end: i32) -> bool {
    start < target_start && end > target_end
        || start >= target_start && start <= target_end
        || end >= target_start && end <= target_end
}

fn window_pane_choose_best(candidates: &[&Pane]) -> *mut Pane {
    let Some((&first, rest)) = candidates.split_first() else {
        return ptr::null_mut();
    };
    let mut best = first;
    for &candidate in rest {
        if candidate.active_point > best.active_point {
            best = candidate;
        }
    }
    ptr::from_ref(best).cast_mut()
}

unsafe fn window_pane_full_size_geometry(pane_pointer: *mut Pane) -> LayoutGeometry {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let scrollbar_width = if window_pane_scrollbar_reserve(pane_pointer) != 0 {
        (pane
            .scrollbar_style
            .scrollbar_width()
            + pane
                .scrollbar_style
                .scrollbar_pad()) as u32
    } else {
        0
    };
    let xoff = if window.sb_pos == PANE_SCROLLBARS_LEFT {
        pane.xoff - scrollbar_width as i32
    } else {
        pane.xoff
    };
    LayoutGeometry {
        sx: pane.sx + scrollbar_width,
        sy: pane.sy,
        xoff,
        yoff: pane.yoff,
    }
}

pub(super) unsafe fn window_pane_full_size_offset(
    pane_pointer: *mut Pane,
    x_offset: &mut i32,
    y_offset: &mut i32,
    width: &mut u32,
    height: &mut u32,
) {
    let geometry = window_pane_full_size_geometry(pane_pointer);
    *x_offset = geometry.xoff;
    *y_offset = geometry.yoff;
    *width = geometry.sx;
    *height = geometry.sy;
}

pub unsafe fn window_pane_find_up(pane_pointer: *mut Pane) -> *mut Pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let status = window_get_pane_status(window_pointer);
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.yoff;
    if status == PANE_STATUS_TOP {
        if edge == 1 {
            edge = window.sy as i32 + 1;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge == 0 {
            edge = window.sy as i32;
        }
    } else if edge == 0 {
        edge = window.sy as i32 + 1;
    }
    let left = pane_geometry.xoff;
    let right = pane_geometry.xoff + pane_geometry.sx as i32;
    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.xoff + geometry.sx as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.xoff, end, left, right);
        if candidate_pointer != pane_pointer && geometry.yoff + geometry.sy as i32 + 1 == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}

pub unsafe fn window_pane_find_down(pane_pointer: *mut Pane) -> *mut Pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let status = window_get_pane_status(window_pointer);
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.yoff + pane_geometry.sy as i32 + 1;
    if status == PANE_STATUS_TOP {
        if edge >= window.sy as i32 {
            edge = 1;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge >= window.sy as i32 - 1 {
            edge = 0;
        }
    } else if edge >= window.sy as i32 {
        edge = 0;
    }
    let left = pane.xoff;
    let right = pane.xoff + pane.sx as i32;
    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.xoff + geometry.sx as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.xoff, end, left, right);
        if candidate_pointer != pane_pointer && geometry.yoff == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}

pub unsafe fn window_pane_find_left(pane_pointer: *mut Pane) -> *mut Pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.xoff;
    if edge == 0 {
        edge = window.sx as i32 + 1;
    }
    let top = pane_geometry.yoff;
    let bottom = pane_geometry.yoff + pane_geometry.sy as i32;
    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.yoff + geometry.sy as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.yoff, end, top, bottom);
        if candidate_pointer != pane_pointer && geometry.xoff + geometry.sx as i32 + 1 == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}

pub unsafe fn window_pane_find_right(pane_pointer: *mut Pane) -> *mut Pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.xoff + pane_geometry.sx as i32 + 1;
    if edge >= window.sx as i32 {
        edge = 0;
    }
    let top = pane.yoff;
    let bottom = pane.yoff + pane.sy as i32;
    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.yoff + geometry.sy as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.yoff, end, top, bottom);
        if candidate_pointer != pane_pointer && geometry.xoff == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}
