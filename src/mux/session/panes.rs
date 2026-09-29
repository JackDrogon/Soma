use crate::config::options::number as option_number;
use crate::mux::window::{PaneFlags, window_pane_first, window_pane_next, winlinks_first, winlinks_next};

use super::Session;

pub unsafe fn session_theme_changed(session_pointer: *mut Session) {
    if !session_pointer.is_null() {
        let session = &mut *session_pointer;
        let mut winlink_pointer = winlinks_first(&raw mut session.windows);
        while !winlink_pointer.is_null() {
            let winlink = &*winlink_pointer;
            let window = winlink.window();
            let mut pane = window_pane_first(window);
            while !pane.is_null() {
                (*pane)
                    .flags
                    .insert(PaneFlags::THEMECHANGED);
                pane = window_pane_next(window, pane);
            }
            winlink_pointer = winlinks_next(winlink_pointer);
        }
    }
}

pub unsafe fn session_update_history(session_pointer: *mut Session) {
    let session = &mut *session_pointer;
    let model = session.model();
    let owner = session.option_owner();
    let history_limit = option_number(model.state(), owner, b"history-limit") as u32;
    let mut winlink_pointer = winlinks_first(&raw mut session.windows);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        let window = winlink.window();
        let mut pane = window_pane_first(window);
        while !pane.is_null() {
            let pane_id = (*pane)
                .id
                .get();
            let grid = (&mut *pane)
                .base
                .grid_mut();
            let old_history_size = grid.history_size;
            grid.history_limit = history_limit;
            grid.collect_history(true);
            if grid.history_size != old_history_size {
                crate::log_debug!(
                    "session_update_history: %{} {} -> {}",
                    pane_id,
                    old_history_size,
                    grid.history_size,
                );
            }
            pane = window_pane_next(window, pane);
        }
        winlink_pointer = winlinks_next(winlink_pointer);
    }
}
