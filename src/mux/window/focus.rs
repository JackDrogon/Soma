use super::*;

pub unsafe fn window_update_focus(window_pointer: *mut Window) {
    if !window_pointer.is_null() {
        let window = &*window_pointer;
        crate::log_debug!(
            "window_update_focus: @{}",
            window
                .id
                .get()
        );
        window_pane_update_focus(window.active());
    }
}

pub unsafe fn window_pane_update_focus(pane_pointer: *mut Pane) {
    let mut focused = false;
    if !pane_pointer.is_null() {
        let pane = &*pane_pointer;
        if pane
            .flags
            .contains(PaneFlags::EXITED)
        {
            return;
        }
        let window_pointer = pane.window();
        let window = &*window_pointer;
        if pane_pointer != window.active() {
            focused = false;
        } else {
            for client_pointer in server_clients!(snapshot) {
                let client = &*client_pointer;
                let session_pointer = client.session();
                let matches_window = if session_pointer.is_null() {
                    false
                } else {
                    let session = &*session_pointer;
                    if session.attached == 0
                        || !client
                            .flags
                            .intersects(crate::app::server_client::ClientFlags::FOCUSED)
                    {
                        false
                    } else {
                        let current_winlink = &*session.current();
                        current_winlink.window() == window_pointer
                            && !client.has_overlay()
                            && window
                                .menu
                                .is_none()
                    }
                };
                if matches_window {
                    focused = true;
                    break;
                }
            }
        }
        let was_focused = pane
            .flags
            .contains(PaneFlags::FOCUSED);
        if !focused && was_focused {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus out",
                pane.id
                    .get()
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(pane_pointer, b"\x1B[O");
            }
            events_fire(Notification::PaneFocusOut(NotificationData::for_pane(&mut *pane_pointer)));
            let pane = &mut *pane_pointer;
            pane.flags
                .remove(PaneFlags::FOCUSED);
        } else if focused && !was_focused {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus in",
                pane.id
                    .get()
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(pane_pointer, b"\x1B[I");
            }
            events_fire(Notification::PaneFocusIn(NotificationData::for_pane(&mut *pane_pointer)));
            let pane = &mut *pane_pointer;
            pane.flags
                .insert(PaneFlags::FOCUSED);
        } else {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus unchanged",
                pane.id
                    .get()
            );
        }
    }
}

pub unsafe fn window_redraw_active_switch(window_pointer: *mut Window, mut pane_pointer: *mut Pane) {
    let window = &*window_pointer;
    let modal = window.modal();
    if !modal.is_null() && pane_pointer != modal {
        return;
    }
    if pane_pointer == window.active() {
        return;
    }
    loop {
        let pane = &mut *pane_pointer;
        let cached = &pane.cached_gc;
        let cached_active = &pane.cached_active_gc;
        if !cached.looks_like(cached_active) {
            pane.flags
                .insert(PaneFlags::REDRAW);
        } else if pane.cached_dim != pane.cached_active_dim {
            pane.flags
                .insert(PaneFlags::REDRAW);
        } else {
            let foreground = pane.palette(cached.foreground);
            let active_foreground = pane.palette(cached_active.foreground);
            if foreground != active_foreground {
                pane.flags
                    .insert(PaneFlags::REDRAW);
            } else {
                let background = pane.palette(cached.background);
                let active_background = pane.palette(cached_active.background);
                if background != active_background {
                    pane.flags
                        .insert(PaneFlags::REDRAW);
                }
            }
        }
        let active = {
            let window = &*window_pointer;
            window.active()
        };
        if pane_pointer == active {
            break;
        }
        if window_pane_is_floating(pane_pointer) != 0 {
            window_pane_z_move(window_pointer, pane_pointer, 0);
            (*pane_pointer)
                .flags
                .insert(PaneFlags::REDRAW);
            redraw_invalidate_scene(window_pointer);
        }
        let window = &*window_pointer;
        pane_pointer = window.active();
        if pane_pointer.is_null() {
            break;
        }
    }
}
