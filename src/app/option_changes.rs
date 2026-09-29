use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server::server_clients;
use crate::app::server_client::{Client, server_client_set_key_table, server_client_update_theme_colours};
use crate::app::server_fn::server_redraw_client;
use crate::config::options::OptionName;
use crate::mux::alerts::alerts_reset_all;
use crate::mux::layout::layout_fix_panes;
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::{Session, session_update_history, sessions_first, sessions_next};
use crate::mux::window::{
    Pane, Window, window_pane_default_cursor, window_pane_scrollbar_hide, window_pane_tree_first,
    window_pane_tree_next, windows_first, windows_next,
};
use crate::terminal::input::input_set_buffer_size;
use crate::terminal::style::pane_scrollbar_style;
use crate::terminal::tty::{TtyFlags, tty_invalidate};
use crate::terminal::tty_keys::tty_keys_build;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::screen_redraw::redraw_invalidate_all_scenes;
use crate::ui::status::{status_timer_start_all, status_update_cache};
use crate::ui::window_border::window_set_fill_cells;
use core::ffi::c_char;
use std::ffi::CStr;
use std::ptr;

/// Calls `visit` for every client, in server order.
unsafe fn each_client(mut visit: impl FnMut(&mut Client)) {
    for client in server_clients!(snapshot) {
        visit(&mut *client);
    }
}

/// Calls `visit` for every window.
unsafe fn each_window(mut visit: impl FnMut(&mut Window)) {
    let mut window = windows_first();
    while !window.is_null() {
        visit(&mut *window);
        window = windows_next(window);
    }
}

/// Calls `visit` for every pane.
unsafe fn each_pane(mut visit: impl FnMut(&mut Pane)) {
    let mut pane = window_pane_tree_first();
    while !pane.is_null() {
        visit(&mut *pane);
        pane = window_pane_tree_next(pane);
    }
}

/// Calls `visit` for every session.
unsafe fn each_session(mut visit: impl FnMut(&mut Session)) {
    let mut session = sessions_first();
    while !session.is_null() {
        visit(&mut *session);
        session = sessions_next(session);
    }
}

/// Applies a change to option `name` to everything that caches or depends on it,
/// then redraws every attached client.
pub unsafe fn push_option_changes(core: &CoreState, name: *const c_char) {
    let option = CStr::from_ptr(name).to_bytes();
    crate::log_debug!("options_push_changes: {}", LogBytes(option));
    if option == b"theme" || option.starts_with(b"dark-theme-") || option.starts_with(b"light-theme-") {
        each_client(|client| {
            server_client_update_theme_colours(client);
            if client
                .tty
                .flags
                .contains(TtyFlags::OPENED)
            {
                tty_invalidate(&raw mut client.tty);
            }
            server_redraw_client(client);
        });
    }
    if option == b"automatic-rename" {
        each_window(|window| {
            let active_pointer = window.active();
            if !active_pointer.is_null()
                && core
                    .options(window.option_owner())
                    .number(option)
                    != 0
            {
                let active_pane = &mut *active_pointer;
                active_pane
                    .flags
                    .insert(crate::mux::window::PaneFlags::CHANGED);
            }
        });
    }
    if option == b"cursor-colour" {
        each_pane(|pane| window_pane_default_cursor(pane));
    }
    if option == b"cursor-style" {
        each_pane(|pane| window_pane_default_cursor(pane));
    }
    if option == b"fill-character" {
        each_window(|window| window_set_fill_cells(window));
    }
    if option == b"key-table" {
        each_client(|client| server_client_set_key_table(client, ptr::null()));
    }
    if option == b"user-keys" {
        each_client(|client| {
            if client
                .tty
                .flags
                .contains(TtyFlags::OPENED)
            {
                tty_keys_build(&raw mut client.tty);
            }
        });
    }
    if option == b"status" || option == b"status-interval" {
        status_timer_start_all();
    }
    if matches!(
        option,
        b"status"
            | b"status-position"
            | b"pane-border-indicators"
            | b"pane-border-lines"
            | b"pane-border-status"
            | b"pane-scrollbars"
            | b"pane-scrollbars-timeout"
            | b"pane-scrollbars-position"
            | b"pane-scrollbars-style"
    ) {
        redraw_invalidate_all_scenes();
    }
    if option == b"monitor-silence" {
        alerts_reset_all();
    }
    if option == b"window-style" || option == b"window-active-style" {
        each_pane(|pane| {
            pane.flags
                .insert(
                    crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED,
                )
        });
    }
    if OptionName::is_user(option) {
        each_pane(|pane| {
            pane.flags
                .insert(crate::mux::window::PaneFlags::STYLECHANGED)
        });
    }
    if option == b"pane-colours" {
        each_pane(|pane| {
            pane.palette
                .update_from_options(core, crate::config::options::OptionOwner::Pane(pane.model_key()))
        });
    }
    if matches!(option, b"pane-border-status" | b"pane-scrollbars" | b"pane-scrollbars-position") {
        each_window(|window| {
            // C narrows these long long options to the window's int fields.
            let options = core.options(window.option_owner());
            window.sb = options.number(b"pane-scrollbars") as i32;
            window.sb_pos = options.number(b"pane-scrollbars-position") as i32;
            layout_fix_panes(window, None);
        });
    }
    if option == b"pane-scrollbars" {
        each_pane(|pane| window_pane_scrollbar_hide(pane));
    }
    if option == b"pane-scrollbars-style" {
        each_pane(|pane| {
            pane.scrollbar_style =
                pane_scrollbar_style(pane.model(), crate::config::options::OptionOwner::Pane(pane.model_key()));
        });
        each_window(|window| layout_fix_panes(window, None));
    }
    if option == b"codepoint-widths" {
        utf8_update_width_cache(core.handle());
    }
    if option == b"input-buffer-size" {
        // C passes the signed option straight through size_t; a negative value wraps.
        let buffer_size = core
            .options(crate::config::options::OptionOwner::Global)
            .number(option) as usize;
        input_set_buffer_size(core.handle(), buffer_size);
    }
    if option == b"history-limit" {
        each_session(|session| session_update_history(session));
    }
    each_session(|session| status_update_cache(session));
    recalculate_sizes();
    each_client(|client| {
        if !client
            .session()
            .is_null()
        {
            server_redraw_client(client);
        }
    });
}
