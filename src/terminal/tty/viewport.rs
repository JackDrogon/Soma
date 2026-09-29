use super::*;

/// Rows the window can actually draw below the status lines.
#[inline]
pub(super) fn window_rows(terminal_height: u32, status_lines: u32) -> u32 {
    terminal_height.saturating_sub(status_lines)
}

/// Whether the client's current window does not fit its terminal.
pub unsafe fn tty_window_bigger(client_pointer: *mut Client) -> bool {
    let tty = &(*client_pointer).tty;
    let session = &*(*client_pointer).session();
    let current = &*session.current();
    let window = &*current.window();
    let rows = window_rows(tty.height, status_line_size(client_pointer));
    tty.width < window.sx || rows < window.sy
}

/// The part of the window the client's terminal shows, as last worked out by
/// [`tty_update_client_offset`]; true when the window is bigger than the terminal.
pub unsafe fn tty_window_offset(tty: *mut Tty, ox: *mut u32, oy: *mut u32, sx: *mut u32, sy: *mut u32) -> bool {
    *ox = (*tty).offset_x;
    *oy = (*tty).offset_y;
    *sx = (*tty).offset_width;
    *sy = (*tty).offset_height;
    (*tty).window_bigger
}

/// The part of a window a terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowView {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// Works out which part of the current window the client's terminal shows,
/// and whether the window is bigger than the terminal. A window that does not
/// fit follows the client's pan position, or else the active pane's cursor.
unsafe fn tty_window_view(client_pointer: *mut Client) -> (bool, WindowView) {
    let (tty_width, tty_height) = (
        (*client_pointer)
            .tty
            .width,
        (*client_pointer)
            .tty
            .height,
    );
    let session = &*(*client_pointer).session();
    let current = &*session.current();
    let window_pointer = current.window();
    let window = &*window_pointer;
    let pane = window.active();
    let rows = window_rows(tty_height, status_line_size(client_pointer));
    if tty_width >= window.sx && rows >= window.sy {
        (*client_pointer).set_pan_window(None);
        let view = WindowView {
            x: 0,
            y: 0,
            width: window.sx,
            height: window.sy,
        };
        return (false, view);
    }
    let (width, height) = (tty_width, rows);

    // Step 1: the client has panned this window: keep the pan inside it.
    if (*client_pointer).pan_window() == window_pointer {
        if width >= window.sx {
            (*client_pointer).pan_ox = 0;
        } else if (*client_pointer).pan_ox > window.sx - width {
            (*client_pointer).pan_ox = window.sx - width;
        }
        if height >= window.sy {
            (*client_pointer).pan_oy = 0;
        } else if (*client_pointer).pan_oy > window.sy - height {
            (*client_pointer).pan_oy = window.sy - height;
        }
        let view = WindowView {
            x: (*client_pointer).pan_ox,
            y: (*client_pointer).pan_oy,
            width,
            height,
        };
        return (true, view);
    }

    // Step 2: otherwise keep the active pane's cursor in view.
    let (mut x, mut y) = (0, 0);
    let pane = &*pane;
    let screen = &*pane.screen();
    if screen
        .mode
        .contains(ScreenMode::CURSOR)
    {
        let cursor_x = pane.xoff as u32 + screen.cursor_x;
        let cursor_y = pane.yoff as u32 + screen.cursor_y;
        if cursor_x < width {
            x = 0;
        } else if cursor_x > window.sx - width {
            x = window.sx - width;
        } else {
            x = cursor_x - width / 2;
        }
        if cursor_y < height {
            y = 0;
        } else if cursor_y > window.sy - height {
            y = window.sy - height;
        } else {
            y = cursor_y - height + 1;
        }
    }
    (*client_pointer).set_pan_window(None);
    (
        true,
        WindowView {
            x,
            y,
            width,
            height,
        },
    )
}

/// Updates the view of every client showing `w`.
pub unsafe fn tty_update_window_offset(w: *mut Window) {
    for c in server_clients!(snapshot) {
        let client = &*c;
        let session_pointer = client.session();
        let current = if session_pointer.is_null() {
            ptr::null_mut()
        } else {
            let session = &*session_pointer;
            session.current()
        };
        let shows_window = !current.is_null() && (&*current).window() == w;
        if shows_window {
            tty_update_client_offset(c);
        }
    }
}

/// Works out the client's view of its window again, and redraws it when the
/// view moved.
pub unsafe fn tty_update_client_offset(c: *mut Client) {
    if !(*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::TERMINAL)
    {
        return;
    }
    let (bigger, view) = tty_window_view(c);
    let tty = &raw mut (*c).tty;
    (*tty).window_bigger = bigger;
    let old = WindowView {
        x: (*tty).offset_x,
        y: (*tty).offset_y,
        width: (*tty).offset_width,
        height: (*tty).offset_height,
    };
    if view == old {
        return;
    }
    crate::log_debug!(
        "tty_update_client_offset: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
        LogBytes((*c).name()),
        old.x,
        old.y,
        old.width,
        old.height,
        view.x,
        view.y,
        view.width,
        view.height
    );
    (*tty).offset_x = view.x;
    (*tty).offset_y = view.y;
    (*tty).offset_width = view.width;
    (*tty).offset_height = view.height;
    (*c).flags
        .insert(
            crate::app::server_client::ClientFlags::REDRAW_WINDOW
                | crate::app::server_client::ClientFlags::REDRAW_STATUS,
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines_cannot_create_rows_beyond_terminal_height() {
        assert_eq!(window_rows(4, 5), 0);
        assert_eq!(window_rows(4, 4), 0);
        assert_eq!(window_rows(4, 2), 2);
    }
}
