use super::*;

pub unsafe fn window_set_active_pane(window_pointer: *mut Window, pane_pointer: *mut Pane, notify: i32) -> i32 {
    crate::log_debug!(
        "window_set_active_pane: pane %{}",
        (*pane_pointer)
            .id
            .get()
    );
    let window = &mut *window_pointer;
    if pane_pointer == window.active() {
        return 0;
    }
    let modal = window.modal();
    if !modal.is_null() && pane_pointer != modal {
        return 0;
    }
    let zoomed = window.flags & WINDOW_ZOOMED != 0;
    if zoomed && window_pane_is_visible(pane_pointer) == 0 {
        window_unzoom(window_pointer, 1);
    }
    let window = &mut *window_pointer;
    let previous_active = window.active();
    window_pane_stack_remove(&raw mut window.last_panes, pane_pointer);
    window_pane_stack_push(&raw mut window.last_panes, previous_active);
    window.set_active(pane_pointer.as_ref());
    let model = window.model();
    let active_point = model.with_registry(|registry| registry.allocate_active_point());
    let active_pointer = window.active();
    let active_pane = &mut *active_pointer;
    active_pane.active_point = active_point;
    active_pane
        .flags
        .insert(PaneFlags::CHANGED);
    let core = window.model();
    if core
        .state()
        .options(OptionOwner::Global)
        .number(b"focus-events")
        != 0
    {
        window_pane_update_focus(previous_active);
        window_pane_update_focus(active_pointer);
    }
    tty_update_window_offset(window_pointer);
    server_redraw_window(window_pointer);
    if notify != 0 {
        window_fire_pane_changed(window_pointer, active_pointer, previous_active);
    }
    1
}

pub unsafe fn window_get_active_at(window_pointer: *mut Window, x: u32, y: u32) -> *mut Pane {
    let mut xoff = 0;
    let mut yoff = 0;
    let mut sx = 0;
    let mut sy = 0;
    let pane_status = window_get_pane_status(window_pointer);
    let window = &*window_pointer;
    let modal = window.modal();
    if !modal.is_null() {
        if window_pane_contains(modal, x, y) != 0 {
            return modal;
        }
        return ptr::null_mut();
    }
    if pane_status == PANE_STATUS_TOP {
        let mut pane_pointer = window_pane_zfirst(window_pointer);
        while !pane_pointer.is_null() {
            if window_pane_is_visible(pane_pointer) != 0 && window_pane_is_floating(pane_pointer) == 0 {
                window_pane_full_size_offset(pane_pointer, &mut xoff, &mut yoff, &mut sx, &mut sy);
                if !((x as i32) < xoff || x > (xoff + sx as i32) as u32) && y as i32 == yoff - 1 {
                    return pane_pointer;
                }
            }
            pane_pointer = window_pane_znext(window_pointer, pane_pointer);
        }
    }
    let mut pane_pointer = window_pane_zfirst(window_pointer);
    while !pane_pointer.is_null() {
        'candidate: {
            if window_pane_is_visible(pane_pointer) != 0 {
                window_pane_full_size_offset(pane_pointer, &mut xoff, &mut yoff, &mut sx, &mut sy);
                if window_pane_is_floating(pane_pointer) == 0 {
                    if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
                        break 'candidate;
                    } else if pane_status == PANE_STATUS_TOP {
                        if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
                            break 'candidate;
                        }
                    } else if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
                        break 'candidate;
                    }
                } else if window_pane_get_pane_lines(pane_pointer).0 == PaneBorderLines::PANE_LINES_NONE.0 {
                    if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
                        break 'candidate;
                    } else if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
                        break 'candidate;
                    }
                } else if (x as i32) < xoff - 1 || x > (xoff + sx as i32) as u32 {
                    break 'candidate;
                } else if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
                    break 'candidate;
                }
                return pane_pointer;
            }
        }
        pane_pointer = window_pane_znext(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}

pub unsafe fn window_find_string(window_pointer: *mut Window, value: *const i8) -> *mut Pane {
    let mut x = (*window_pointer).sx / 2;
    let mut y = (*window_pointer).sy / 2;
    let mut top = 0;
    let mut bottom = (*window_pointer).sy - 1;
    let status = window_get_pane_status(window_pointer);
    if status == PANE_STATUS_TOP {
        top += 1;
    } else if status == PANE_STATUS_BOTTOM {
        // A one-row window with a bottom pane border has no interior row.
        bottom = bottom.wrapping_sub(1);
    }
    if strcasecmp(
        value,
        b"top\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        y = top;
    } else if strcasecmp(
        value,
        b"bottom\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        y = bottom;
    } else if strcasecmp(
        value,
        b"left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
    } else if strcasecmp(
        value,
        b"right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
    } else if strcasecmp(
        value,
        b"top-left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
        y = top;
    } else if strcasecmp(
        value,
        b"top-right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
        y = top;
    } else if strcasecmp(
        value,
        b"bottom-left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
        y = bottom;
    } else if strcasecmp(
        value,
        b"bottom-right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
        y = bottom;
    } else {
        return ptr::null_mut();
    }
    window_get_active_at(window_pointer, x, y)
}
