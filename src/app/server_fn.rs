pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_remove_pane, server_client_set_session};
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::format::draw::format_draw;
use crate::format::format_single;
pub use crate::mux::session::Session;
use crate::mux::session::{
    session_attach, session_destroy, session_detach, session_group_contains, session_group_count, session_has,
    session_next_session, session_previous_session, session_renumber_windows, session_select, sessions_first,
    sessions_next,
};
use crate::mux::window::PaneFlags;

pub use crate::mux::window::{Pane, WinLink, Window};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::tty::tty_stop_tty;
use crate::ui::sort::{SortCriteria, SortOrder};
use bstr::BString;
use nix::errno::Errno;
use std::ptr;

use crate::app::server::{marked_pane_state, server_clients, update_marked_pane_state};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::layout::layout_close_pane;

use crate::mux::window::{
    PaneLifecycleResult, window_add_ref, window_count_panes, window_pane_request_server_destroy,
    window_pop_zoom, window_push_zoom, window_remove_pane, window_remove_ref, window_unzoom,
    winlink_find_by_index, winlink_find_by_window, winlink_remove, winlink_stack_remove,
};
use crate::terminal::screen_write::{screen_write_cursormove, screen_write_linefeed, screen_write_scrollregion};

use crate::app::tmux::{c_bytes, sig2name};
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::mux::resize::recalculate_sizes;
use crate::platform::bytes::{ByteWriter, try_build_bytes};
use crate::platform::libc_bindings::{free, time};
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;

enum PaneExitNotification {
    Died,
    Exited,
}

unsafe fn server_fire_pane_exit(kind: PaneExitNotification, pane: &mut Pane) {
    let status = pane.status;
    // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
    let signal_name = if ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
        Some(sig2name(status & 0x7f))
    } else {
        None
    };
    let mut payload = NotificationData::for_pane(pane);
    payload.set_pane(b"pane", pane);
    payload.set_window(b"window", &*pane.window());
    if status & 0x7f == 0 {
        payload.set_int(b"exit_status", (status & 0xff00) >> 8);
    } else if let Some(signal_name) = signal_name {
        payload.set(b"exit_signal", &signal_name);
    }
    payload.set_int(b"exit_success", i32::from(status == 0));
    let notification = match kind {
        PaneExitNotification::Died => Notification::PaneDied(payload),
        PaneExitNotification::Exited => Notification::PaneExited(payload),
    };
    events_fire(notification);
}
pub unsafe fn server_redraw_client(client_pointer: *mut Client) {
    let client = &mut *client_pointer;
    client
        .flags
        .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
}
pub unsafe fn server_status_client(client_pointer: *mut Client) {
    let client = &mut *client_pointer;
    client
        .flags
        .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
}
pub unsafe fn server_redraw_session(session_pointer: *mut Session) {
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if client.session() == session_pointer {
            server_redraw_client(client_pointer);
        }
    }
}
pub unsafe fn server_redraw_session_group(session_pointer: *mut Session) {
    let group_pointer = session_group_contains(session_pointer);
    if group_pointer.is_null() {
        server_redraw_session(session_pointer);
    } else {
        let mut member_pointer = crate::mux::session::session_group_member(group_pointer, 0);
        while !member_pointer.is_null() {
            server_redraw_session(member_pointer);
            member_pointer = crate::mux::session::session_group_next_member(group_pointer, member_pointer);
        }
    };
}
pub unsafe fn server_status_session(session_pointer: *mut Session) {
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if client.session() == session_pointer {
            server_status_client(client_pointer);
        }
    }
}
pub unsafe fn server_status_session_group(session_pointer: *mut Session) {
    let group_pointer = session_group_contains(session_pointer);
    if group_pointer.is_null() {
        server_status_session(session_pointer);
    } else {
        let mut member_pointer = crate::mux::session::session_group_member(group_pointer, 0);
        while !member_pointer.is_null() {
            server_status_session(member_pointer);
            member_pointer = crate::mux::session::session_group_next_member(group_pointer, member_pointer);
        }
    };
}
pub unsafe fn server_redraw_window(window_pointer: *mut Window) {
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if let Some(session) = client
            .session()
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == window_pointer
        {
            server_redraw_client(client_pointer);
        }
    }
}
pub unsafe fn server_redraw_window_menu(window_pointer: *mut Window) {
    for client_pointer in server_clients!(snapshot) {
        let client = &mut *client_pointer;
        if let Some(session) = client
            .session()
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == window_pointer
        {
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::REDRAW_MENU);
        }
    }
}
pub unsafe fn server_redraw_window_borders(window_pointer: *mut Window) {
    for client_pointer in server_clients!(snapshot) {
        let client = &mut *client_pointer;
        if let Some(session) = client
            .session()
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == window_pointer
        {
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::REDRAW_BORDERS);
        }
    }
}
pub unsafe fn server_status_window(window_pointer: *mut Window) {
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        if session_has(session_pointer, window_pointer) != 0 {
            server_status_session(session_pointer);
        }
        session_pointer = sessions_next(session_pointer);
    }
}
pub unsafe fn server_lock() {
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if !client
            .session()
            .is_null()
        {
            server_lock_client(client_pointer);
        }
    }
}
pub unsafe fn server_lock_session(session_pointer: *mut Session) {
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if client.session() == session_pointer {
            server_lock_client(client_pointer);
        }
    }
}
pub unsafe fn server_lock_client(client_pointer: *mut Client) {
    let client = &mut *client_pointer;
    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::CONTROL)
    {
        return;
    }
    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::SUSPENDED)
    {
        return;
    }
    let session = &*client.session();
    let model = session.model();
    let owner = session.option_owner();
    let command = option_string(model.state(), owner, b"lock-command");
    if command.is_empty() || command.len() + 1 > (MAX_IMSGSIZE as usize) - WIRE_HEADER_LEN {
        return;
    }
    let tty = &mut client.tty;
    tty_stop_tty(&raw mut *tty);
    let native_tty = &mut *tty.native;
    let mut command = command.to_vec();
    command.push(0);
    native_tty.pending_lock = Some(command);
}
pub unsafe fn server_kill_pane(pane_pointer: *mut Pane) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    if window_count_panes(window_pointer, 1) == 1 {
        server_kill_window(window_pointer, true);
        recalculate_sizes();
    } else {
        window_push_zoom(
            window_pointer,
            0,
            i32::from(
                pane.flags
                    .contains(PaneFlags::FLOATOVERZOOM),
            ),
        );
        server_client_remove_pane(pane_pointer);
        layout_close_pane(pane_pointer);
        window_remove_pane(window_pointer, pane_pointer);
        window_pop_zoom(window_pointer);
        server_redraw_window(window_pointer);
    };
}
pub unsafe fn server_kill_window(window_pointer: *mut Window, renumber: bool) {
    window_add_ref(window_pointer, c"server_kill_window".as_ptr());
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        let next_session = sessions_next(session_pointer);
        if session_has(session_pointer, window_pointer) != 0 {
            server_unzoom_window(window_pointer);
            loop {
                let session = &mut *session_pointer;
                let winlink_pointer = winlink_find_by_window(&raw mut session.windows, window_pointer);
                if winlink_pointer.is_null() {
                    break;
                }
                if session_detach(session_pointer, winlink_pointer) != 0 {
                    server_destroy_session_group(session_pointer);
                    break;
                } else {
                    server_redraw_session_group(session_pointer);
                }
            }
            if renumber {
                server_renumber_session(session_pointer);
            }
        }
        session_pointer = next_session;
    }
    recalculate_sizes();
    window_remove_ref(window_pointer, c"server_kill_window".as_ptr());
}
pub unsafe fn server_renumber_session(session_pointer: *mut Session) {
    let session = &mut *session_pointer;
    let model = session.model();
    let owner = session.option_owner();
    if option_number(model.state(), owner, b"renumber-windows") != 0 {
        let group_pointer = session_group_contains(session_pointer);
        if !group_pointer.is_null() {
            let mut member_pointer = crate::mux::session::session_group_member(group_pointer, 0);
            while !member_pointer.is_null() {
                session_renumber_windows(member_pointer);
                member_pointer = crate::mux::session::session_group_next_member(group_pointer, member_pointer);
            }
        } else {
            session_renumber_windows(session_pointer);
        }
    }
}
pub unsafe fn server_renumber_all() {
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        server_renumber_session(session_pointer);
        session_pointer = sessions_next(session_pointer);
    }
}

fn link_window_error(build: impl FnOnce(&mut ByteWriter)) -> BString {
    let message = match try_build_bytes(build) {
        Ok(message) => message,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    BString::from(message)
}

unsafe fn session_attach_result(
    session_pointer: *mut Session,
    window_pointer: *mut Window,
    index: i32,
) -> Result<*mut WinLink, BString> {
    let mut cause = ptr::null_mut();
    let winlink_pointer = session_attach(session_pointer, window_pointer, index, &raw mut cause);
    if !winlink_pointer.is_null() {
        return Ok(winlink_pointer);
    }
    let error = BString::from(c_bytes!(cause));
    free(cause.cast());
    Err(error)
}

pub unsafe fn server_link_window(
    source_session: *mut Session,
    source_winlink: *mut WinLink,
    destination_session: *mut Session,
    destination_index: Option<i32>,
    kill_existing: bool,
    mut select: bool,
) -> Result<(), BString> {
    let source_group = session_group_contains(source_session);
    let destination_group = session_group_contains(destination_session);
    if source_session != destination_session && !source_group.is_null() && source_group == destination_group {
        return Err(link_window_error(|message| message.bytes(b"sessions are grouped")));
    }
    let source_window = (*source_winlink).window();
    if let Some(index) = destination_index {
        let destination = &mut *destination_session;
        let existing_winlink = winlink_find_by_index(&raw mut destination.windows, index);
        if let Some(existing) = existing_winlink.as_ref() {
            if existing.window() == source_window {
                return Err(link_window_error(|message| message.write_fmt(format_args!("same index: {index}"))));
            }
            if kill_existing {
                events_fire(Notification::WindowUnlinked(NotificationData::for_winlink(&mut *existing_winlink)));
                (*existing_winlink).flags &= !WINLINK_ALERTFLAGS;
                let destination = &mut *destination_session;
                winlink_stack_remove(&raw mut destination.lastw, existing_winlink);
                winlink_remove(&raw mut destination.windows, existing_winlink);
                if existing_winlink == destination.current() {
                    select = true;
                    destination.assign_current(None);
                }
            }
        }
    }
    let destination_index = match destination_index {
        Some(index) => index,
        None => {
            let destination = &mut *destination_session;
            let model = destination.model();
            let owner = destination.option_owner();
            (-1 - option_number(model.state(), owner, b"base-index")) as i32
        }
    };
    let destination_winlink = session_attach_result(destination_session, source_window, destination_index)?;
    if marked_pane_state().winlink() == source_winlink {
        update_marked_pane_state(|marked| marked.set_winlink(destination_winlink.as_ref()));
    }
    if select {
        session_select(destination_session, (*destination_winlink).idx);
    }
    server_redraw_session_group(destination_session);
    Ok(())
}
pub unsafe fn server_unlink_window(session_pointer: *mut Session, winlink_pointer: *mut WinLink) {
    if session_detach(session_pointer, winlink_pointer) != 0 {
        server_destroy_session_group(session_pointer);
    } else {
        server_redraw_session_group(session_pointer);
    };
}
pub unsafe fn server_destroy_pane(pane_pointer: *mut Pane, notify: bool) {
    match window_pane_request_server_destroy(pane_pointer, notify) {
        PaneLifecycleResult::Ready => server_destroy_pane_after_close(pane_pointer, notify),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

pub(crate) unsafe fn server_destroy_pane_after_close(pane_pointer: *mut Pane, notify: bool) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let grid = pane
        .base
        .grid();
    let width = grid.width;
    let height = grid.height;
    if !pane
        .flags
        .contains(PaneFlags::STATUSREADY)
    {
        return;
    }
    let model = pane.model();
    let owner = OptionOwner::Pane(pane.model_key());
    let remain_on_exit = option_number(model.state(), owner, b"remain-on-exit");
    's_157: {
        match remain_on_exit {
            2 | 4 => {
                let status = (*pane_pointer).status;
                if status & 0x7f == 0 && (status & 0xff00) >> 8 == 0 {
                    break 's_157;
                }
            }
            1 | 3 => {}
            0 | _ => {
                break 's_157;
            }
        }
        if (*pane_pointer)
            .flags
            .contains(PaneFlags::STATUSDRAWN)
        {
            return;
        }
        (*pane_pointer)
            .flags
            .insert(PaneFlags::STATUSDRAWN);
        (*pane_pointer).dead_time = Some(time(ptr::null_mut()));
        if notify {
            server_fire_pane_exit(PaneExitNotification::Died, &mut *pane_pointer);
        }
        let format = option_string(model.state(), owner, b"remain-on-exit-format");
        if !format.is_empty() {
            let mut writer = ScreenWriter::start_pane(pane_pointer, &mut (*pane_pointer).base);
            let mut cell: Cell = grid_default_cell;
            let last_row = height - 1;
            screen_write_scrollregion(&mut writer, 0, last_row);
            screen_write_cursormove(&mut writer, Some(0), Some(last_row), false);
            screen_write_linefeed(&mut writer, 1, Colour::Default);
            let expanded = format_single(
                (*pane_pointer).model(),
                None,
                &format,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                pane_pointer,
            );
            format_draw(&mut writer, &cell, width, &expanded, None, false);
            writer.finish();
        }
        (*pane_pointer)
            .base
            .mode
            .remove(ScreenMode::CURSOR);
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
        return;
    }
    if notify {
        server_fire_pane_exit(PaneExitNotification::Exited, &mut *pane_pointer);
    }
    window_push_zoom(
        window_pointer,
        0,
        i32::from(
            (*pane_pointer)
                .flags
                .contains(PaneFlags::FLOATOVERZOOM),
        ),
    );
    server_client_remove_pane(pane_pointer);
    layout_close_pane(pane_pointer);
    window_remove_pane(window_pointer, pane_pointer);
    if crate::mux::window::window_pane_first(window_pointer).is_null() {
        server_kill_window(window_pointer, true);
    } else {
        window_pop_zoom(window_pointer);
        server_redraw_window(window_pointer);
    };
}
unsafe fn server_destroy_session_group(session_pointer: *mut Session) {
    let group_pointer = session_group_contains(session_pointer);
    if group_pointer.is_null() {
        server_destroy_session(session_pointer);
        session_destroy(session_pointer, 1, c"server_destroy_session_group".as_ptr());
    } else {
        let mut member_pointer = crate::mux::session::session_group_member(group_pointer, 0);
        while !member_pointer.is_null() {
            let next_member = crate::mux::session::session_group_next_member(group_pointer, member_pointer);
            server_destroy_session(member_pointer);
            session_destroy(member_pointer, 1, c"server_destroy_session_group".as_ptr());
            member_pointer = next_member;
        }
    };
}
unsafe fn server_find_session(
    excluded: *mut Session,
    is_better: fn(&Session, Option<&Session>) -> bool,
) -> *mut Session {
    let mut best: *mut Session = ptr::null_mut();
    let mut candidate = sessions_first();
    while !candidate.is_null() {
        if candidate != excluded && is_better(&*candidate, best.as_ref()) {
            best = candidate;
        }
        candidate = sessions_next(candidate);
    }
    best
}
fn server_newer_session(candidate: &Session, current: Option<&Session>) -> bool {
    let Some(current) = current else {
        return true;
    };
    let candidate_time = (
        candidate
            .activity_time
            .tv_sec,
        candidate
            .activity_time
            .tv_usec,
    );
    let current_time = (
        current
            .activity_time
            .tv_sec,
        current
            .activity_time
            .tv_usec,
    );
    candidate_time > current_time
}
fn server_newer_detached_session(candidate: &Session, current: Option<&Session>) -> bool {
    candidate.attached == 0 && server_newer_session(candidate, current)
}
pub unsafe fn server_destroy_session(session_pointer: *mut Session) {
    let mut criteria = SortCriteria {
        order: SortOrder::SORT_NAME,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let session = &mut *session_pointer;
    let model = session.model();
    let owner = session.option_owner();
    let detach_on_destroy = option_number(model.state(), owner, b"detach-on-destroy");
    let mut replacement = match detach_on_destroy {
        0 => server_find_session(session_pointer, server_newer_session),
        2 => server_find_session(session_pointer, server_newer_detached_session),
        3 => session_previous_session(session_pointer, &raw mut criteria),
        4 => session_next_session(session_pointer, &raw mut criteria),
        _ => ptr::null_mut(),
    };
    if replacement == session_pointer {
        replacement = ptr::null_mut();
    }
    let fallback = if replacement.is_null() && matches!(detach_on_destroy, 1 | 2) {
        server_find_session(session_pointer, server_newer_session)
    } else {
        ptr::null_mut()
    };
    for client_pointer in server_clients!(snapshot) {
        let client = &mut *client_pointer;
        if client.session() == session_pointer {
            let mut next_session = replacement;
            if next_session.is_null()
                && client
                    .flags
                    .intersects(crate::app::server_client::ClientFlags::NO_DETACH_ON_DESTROY)
            {
                next_session = fallback;
            }
            client.set_session(None);
            client.set_last_session(None);
            server_client_set_session(client_pointer, next_session);
            if next_session.is_null() {
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::EXIT);
            }
        }
    }
    recalculate_sizes();
}
pub unsafe fn server_check_unattached() {
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        let next_session = sessions_next(session_pointer);
        let session = &mut *session_pointer;
        let destroy = if session.attached != 0 {
            false
        } else {
            let model = session.model();
            let owner = session.option_owner();
            match option_number(model.state(), owner, b"destroy-unattached") {
                0 => false,
                2 => {
                    let group = session_group_contains(session_pointer);
                    !group.is_null() && session_group_count(group) > 1
                }
                3 => {
                    let group = session_group_contains(session_pointer);
                    group.is_null() || session_group_count(group) != 1
                }
                _ => true,
            }
        };
        if destroy {
            server_destroy_session(session_pointer);
            session_destroy(session_pointer, 1, c"server_check_unattached".as_ptr());
        }
        session_pointer = next_session;
    }
}
pub unsafe fn server_unzoom_window(window_pointer: *mut Window) {
    if window_unzoom(window_pointer, 1) == 0 {
        server_redraw_window(window_pointer);
    }
}
