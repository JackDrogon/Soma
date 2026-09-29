use super::*;

pub unsafe fn window_zoom(pane_pointer: *mut Pane) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    if (*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return -1;
    }
    if window_count_panes(window_pointer, 1) == 1 {
        return -1;
    }
    let window = &*window_pointer;
    let active_pointer = window.active();
    let active_allows_zoom = if active_pointer.is_null() {
        false
    } else {
        let active_pane = &*active_pointer;
        active_pane
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && window_pane_is_floating(active_pointer) != 0
    };
    if active_pointer != pane_pointer && !active_allows_zoom {
        window_set_active_pane(window_pointer, pane_pointer, 1);
    }
    (*pane_pointer)
        .flags
        .insert(PaneFlags::ZOOMED);
    let mut current_pane = window_pane_first(window_pointer);
    while !current_pane.is_null() {
        let pane = &mut *current_pane;
        pane.set_saved_layout_cell(pane.layout_cell());
        pane.set_layout_cell(None);
        current_pane = window_pane_next(window_pointer, current_pane);
    }
    let window = &mut *window_pointer;
    window.set_saved_layout_root(window.layout_root());
    layout_init(&mut *window_pointer, &mut *pane_pointer);
    current_pane = window_pane_first(window_pointer);
    while !current_pane.is_null() {
        let pane = &*current_pane;
        if current_pane != pane_pointer
            && pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
        {
            if let Some(saved_cell) = pane.saved_layout_cell() {
                if (*window_pointer)
                    .layout
                    .is_floating(saved_cell)
                {
                    let geometry = (*window_pointer)
                        .layout
                        .geometry(saved_cell);
                    let cell = layout_floating_pane(&mut *window_pointer, Some(&*pane_pointer), geometry);
                    layout_assign_pane(&mut *window_pointer, cell, &mut *current_pane, false);
                }
            }
        }
        current_pane = window_pane_next(window_pointer, current_pane);
    }
    let saved_cell = (*pane_pointer)
        .saved_layout_cell()
        .expect("zoomed pane must have a saved cell");
    if (*window_pointer)
        .layout
        .is_floating(saved_cell)
    {
        let window = &*window_pointer;
        let back = window
            .z_order
            .len()
            - 1;
        window_pane_z_move(window_pointer, pane_pointer, back);
    }
    (*window_pointer).flags |= WINDOW_ZOOMED;
    events_fire(Notification::WindowZoomed(NotificationData::for_window(&mut *window_pointer)));
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
    redraw_invalidate_scene(window_pointer);
    0
}

pub unsafe fn window_unzoom(window_pointer: *mut Window, notify: i32) -> i32 {
    let mut zoomed_pane = ptr::null_mut();
    if !(*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return -1;
    }
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .flags
            .contains(PaneFlags::ZOOMED)
        {
            zoomed_pane = pane_pointer;
        }
        if (*pane_pointer)
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && !(*pane_pointer)
                .flags
                .contains(PaneFlags::ZOOMED)
        {
            let pane = &*pane_pointer;
            if let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell()) {
                let geometry = (*window_pointer)
                    .layout
                    .geometry(current);
                let floating_geometry = (*window_pointer)
                    .layout
                    .floating_geometry(current);
                (*window_pointer)
                    .layout
                    .set_geometry(saved, geometry);
                (*window_pointer)
                    .layout
                    .set_floating_geometry(saved, floating_geometry);
            }
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    (*window_pointer).flags &= !WINDOW_ZOOMED;
    (&mut *window_pointer).clear_layout(false);
    let window = &mut *window_pointer;
    window.set_layout_root(window.saved_layout_root());
    window.set_saved_layout_root(None);
    pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        let pane = &mut *pane_pointer;
        pane.set_layout_cell(pane.saved_layout_cell());
        pane.set_saved_layout_cell(None);
        pane.flags
            .remove(PaneFlags::ZOOMED);
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    if !zoomed_pane.is_null() && window_pane_is_floating(zoomed_pane) != 0 {
        let window = &*window_pointer;
        if zoomed_pane == window.active() {
            window_pane_z_move(window_pointer, zoomed_pane, 0);
        } else {
            window_pane_z_back(window_pointer, zoomed_pane);
        }
    }
    layout_fix_panes(&mut *window_pointer, None);
    if notify != 0 {
        events_fire(Notification::WindowUnzoomed(NotificationData::for_window(&mut *window_pointer)));
        events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
    }
    redraw_invalidate_scene(window_pointer);
    0
}

pub unsafe fn window_zoomed_pane(window_pointer: *mut Window) -> *mut Pane {
    if !(*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return ptr::null_mut();
    }
    let mut pane_pointer = window_pane_zlast(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .layout_cell()
            .is_some()
            && window_pane_is_floating(pane_pointer) == 0
        {
            return pane_pointer;
        }
        pane_pointer = window_pane_zprevious(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}

pub unsafe fn window_active_pane_is_over_zoom(window_pointer: *mut Window) -> i32 {
    let window = &*window_pointer;
    if !window.flags & WINDOW_ZOOMED != 0 {
        return 0;
    }
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return 0;
    }
    let active_pane = &*active_pointer;
    if !active_pane
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        return 0;
    }
    window_pane_is_floating(active_pointer)
}

pub unsafe fn window_push_zoom(window_pointer: *mut Window, always: i32, flag: i32) -> i32 {
    let zoomed_pane = window_zoomed_pane(window_pointer);
    crate::log_debug!(
        "window_push_zoom: @{} {}",
        (*window_pointer)
            .id
            .get(),
        (flag != 0 && (*window_pointer).flags & WINDOW_ZOOMED != 0) as i32
    );
    if flag != 0 && (always != 0 || (*window_pointer).flags & WINDOW_ZOOMED != 0) {
        (*window_pointer).flags |= WINDOW_WASZOOMED;
    } else {
        (*window_pointer).flags &= !WINDOW_WASZOOMED;
    }
    let window = &mut *window_pointer;
    if window.flags & WINDOW_WASZOOMED != 0 {
        window.set_was_zoomed(zoomed_pane.as_ref());
    } else {
        window.set_was_zoomed(None);
    }
    (window_unzoom(window_pointer, 1) == 0) as i32
}

pub unsafe fn window_pop_zoom(window_pointer: *mut Window) -> i32 {
    let window = &mut *window_pointer;
    let mut pane_pointer = window.was_zoomed();
    crate::log_debug!(
        "window_pop_zoom: @{} {}",
        window
            .id
            .get(),
        (window.flags & WINDOW_WASZOOMED != 0) as i32
    );
    if window.flags & WINDOW_WASZOOMED != 0 {
        window.flags &= !WINDOW_WASZOOMED;
        window.set_was_zoomed(None);
        let active_pointer = window.active();
        if !active_pointer.is_null() {
            let active_pane = &*active_pointer;
            if !active_pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
                || window_pane_is_floating(active_pointer) == 0
            {
                pane_pointer = active_pointer;
            }
        }
        if pane_pointer.is_null() || window_has_pane(window_pointer, pane_pointer) == 0 {
            let window = &*window_pointer;
            pane_pointer = window.active();
        }
        if !pane_pointer.is_null() {
            return (window_zoom(pane_pointer) == 0) as i32;
        }
    }
    0
}
