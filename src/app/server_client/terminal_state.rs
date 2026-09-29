use super::*;

unsafe fn server_client_prompt_cursor(
    client_pointer: *mut Client,
    pane_pointer: *mut Pane,
    mode: &mut ScreenMode,
) -> Option<(u32, u32)> {
    let tty = &raw mut (*client_pointer).tty;
    let pane = &*pane_pointer;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_pane_has_prompt(pane_pointer) == 0 {
        return None;
    }
    mode.remove(ScreenMode::CURSOR);
    tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    let py = if status_at_line(client_pointer) == 0 {
        pane.yoff
    } else {
        pane.yoff + pane.sy as i32 - 1
    };
    let px = pane.xoff + pane.prompt_cx as i32;
    if px < ox as i32 || px > (ox + sx) as i32 || py < oy as i32 || py > (oy + sy) as i32 {
        return Some((0, 0));
    }
    let cursor_x = px as u32 - ox;
    let mut cursor_y = py as u32 - oy;
    let ranges = window_visible_ranges(pane_pointer, cursor_x as i32, cursor_y as i32, 1);
    if window_position_is_visible(&ranges, cursor_x) {
        if status_at_line(client_pointer) == 0 {
            cursor_y += status_line_size(client_pointer);
        }
        mode.insert(ScreenMode::CURSOR);
    }
    Some((cursor_x, cursor_y))
}

pub(super) unsafe fn server_client_reset_state(client_pointer: *mut Client) {
    let tty = &raw mut (*client_pointer).tty;
    let session = &*(&*client_pointer).session();
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    let window = &*window_pointer;
    let active_pane_pointer = window.active();
    let model = session.model();
    let session_owner = session.option_owner();
    let mut screen_pointer: *mut Screen = ptr::null_mut();
    let mut mode = ScreenMode::empty();
    let mut cursor_visible = false;
    let mut pane_mode = ScreenMode::empty();
    let mut cursor_x = 0;
    let mut cursor_y = 0;
    let mut offset_x = 0;
    let mut offset_y = 0;
    let mut width = 0;
    let mut height = 0;
    let mut prompt_active = false;
    if (&*client_pointer)
        .flags
        .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
    {
        return;
    }
    let saved_block = (*tty).flags & TtyFlags::BLOCK;
    (*tty).flags.remove(TtyFlags::BLOCK);
    if (&*client_pointer).has_overlay() {
        screen_pointer = server_client_overlay_screen(client_pointer, &raw mut cursor_x, &raw mut cursor_y);
    } else if let Some(menu) = (&mut *window_pointer).menu.as_deref_mut() {
        let menu = ptr::from_mut(menu);
        menu_get_cursor(menu, &raw mut cursor_x, &raw mut cursor_y);
        screen_pointer = menu_screen(menu);
    } else if !active_pane_pointer.is_null() && (&*client_pointer).prompt.is_none() {
        screen_pointer = (&*active_pane_pointer).screen();
    } else {
        screen_pointer = (*client_pointer).status.active;
    }
    if !screen_pointer.is_null() {
        mode = (*screen_pointer).mode;
    }
    if log_get_level() != 0 {
        crate::log_debug!(
            "server_client_reset_state: client {} mode {mode}",
            LogBytes((&*client_pointer).name())
        );
    }
    tty_region_off(tty);
    tty_margin_off(tty);
    if (&*client_pointer).prompt.is_some() {
        prompt_active = true;
        status_prompt_cursor(client_pointer, &raw mut cursor_x, &raw mut cursor_y);
    } else if !active_pane_pointer.is_null() && !(&*client_pointer).has_overlay() {
        if (*window_pointer).menu.is_some() {
            tty_window_offset(tty, &raw mut offset_x, &raw mut offset_y, &raw mut width, &raw mut height);
            if cursor_x < offset_x
                || cursor_x >= offset_x + width
                || cursor_y < offset_y
                || cursor_y >= offset_y + height
            {
                mode.remove(ScreenMode::CURSOR);
            } else {
                cursor_x -= offset_x;
                cursor_y -= offset_y;
                if status_at_line(client_pointer) == 0 {
                    cursor_y += status_line_size(client_pointer);
                }
            }
            prompt_active = true;
        } else if let Some((prompt_x, prompt_y)) =
            server_client_prompt_cursor(client_pointer, active_pane_pointer, &mut mode)
        {
            cursor_x = prompt_x;
            cursor_y = prompt_y;
            prompt_active = true;
        }
        if !prompt_active {
            pane_mode = (*active_pane_pointer).base.mode;
            tty_window_offset(tty, &raw mut offset_x, &raw mut offset_y, &raw mut width, &raw mut height);
            if (*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32 >= offset_x as i32
                && (*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32
                    <= offset_x as i32 + width as i32
                && (*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32 >= offset_y as i32
                && (*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32
                    <= offset_y as i32 + height as i32
            {
                cursor_visible = true;
                cursor_x =
                    ((*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32 - offset_x as i32) as u32;
                cursor_y =
                    ((*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32 - offset_y as i32) as u32;
                let ranges = window_visible_ranges(active_pane_pointer, cursor_x as i32, cursor_y as i32, 1);
                if !window_position_is_visible(&ranges, cursor_x) {
                    cursor_visible = false;
                }
                if window_pane_scrollbar_overlay_visible(active_pane_pointer) != 0 {
                    let mut scrollbar_width = (*active_pane_pointer).scrollbar_style.scrollbar_width() as u32;
                    if scrollbar_width > (*active_pane_pointer).sx {
                        scrollbar_width = (*active_pane_pointer).sx;
                    }
                    if scrollbar_width != 0 && (*window_pointer).sb_pos == PANE_SCROLLBARS_LEFT {
                        if (*screen_pointer).cursor_x < scrollbar_width {
                            cursor_visible = false;
                        }
                    } else if scrollbar_width != 0
                        && (*screen_pointer).cursor_x >= (*active_pane_pointer).sx - scrollbar_width
                    {
                        cursor_visible = false;
                    }
                }
                if status_at_line(client_pointer) == 0 {
                    cursor_y += status_line_size(client_pointer);
                }
            }
            if !cursor_visible {
                mode.remove(ScreenMode::CURSOR);
            }
        }
    } else if screen_pointer.is_null() {
        mode.remove(ScreenMode::CURSOR);
    }
    if !pane_mode.contains(ScreenMode::SYNC) {
        crate::log_debug!("server_client_reset_state: cursor to {cursor_x},{cursor_y}");
        tty_cursor(tty, cursor_x, cursor_y);
    } else {
        mode.remove(ScreenMode::CURSOR_MODES);
        mode |= (*tty).mode & ScreenMode::CURSOR_MODES;
        screen_pointer = ptr::null_mut();
    }
    let mouse = option_number(model.state(), session_owner, b"mouse");
    let focus_follows_mouse = option_number(model.state(), session_owner, b"focus-follows-mouse");
    if mouse != 0 {
        if !(&*client_pointer).has_overlay() && (*window_pointer).menu.is_none() {
            mode.remove(ScreenMode::ALL_MOUSE_MODES);
            let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
            while !pane_pointer.is_null() {
                let pane = &*pane_pointer;
                let screen = &*pane.screen();
                if screen.mode.contains(ScreenMode::MOUSE_ALL) {
                    mode.insert(ScreenMode::MOUSE_ALL);
                }
                pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
            }
        }
        if focus_follows_mouse != 0
            || (*window_pointer).sb == PANE_SCROLLBARS_MODAL
            || (*window_pointer).sb == PANE_SCROLLBARS_AUTOHIDE
        {
            mode.insert(ScreenMode::MOUSE_ALL);
        } else if !mode.contains(ScreenMode::MOUSE_ALL) {
            mode.insert(ScreenMode::MOUSE_BUTTON);
        }
    }
    if !(&*client_pointer).has_overlay() && prompt_active {
        mode.remove(ScreenMode::BRACKET_PASTE);
    }
    tty_update_mode(tty, mode, screen_pointer);
    tty_reset(tty);
    tty_sync_end(tty);
    (*tty).flags |= saved_block;
}
