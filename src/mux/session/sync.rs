use crate::app::server::{marked_pane_state, server_clear_marked, update_marked_pane_state};
use crate::config::options::number as option_number;
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::window::WinLinkMap;
use crate::mux::window::{
    winlink_add, winlink_find_by_index, winlink_find_by_window, winlink_find_by_window_id, winlink_pointer,
    winlink_remove, winlink_set_window, winlinks_empty, winlinks_first, winlinks_first_in, winlinks_move,
    winlinks_next, winlinks_next_in,
};

use super::{
    Session, WINLINK_ALERTFLAGS, WINLINK_VISITED, session_group_contains, session_group_member,
    session_group_next_member, session_last, session_next, session_previous,
};

pub unsafe fn session_group_synchronize_to(session_pointer: *mut Session) {
    let group = session_group_contains(session_pointer);
    if group.is_null() {
        return;
    }
    let mut target_session = session_group_member(group, 0);
    while !target_session.is_null() {
        if target_session != session_pointer {
            break;
        }
        target_session = session_group_next_member(group, target_session);
    }
    if !target_session.is_null() {
        session_group_synchronize1(target_session, session_pointer);
    }
}

pub unsafe fn session_group_synchronize_from(target_session: *mut Session) {
    let group = session_group_contains(target_session);
    if group.is_null() {
        return;
    }
    let mut session_pointer = session_group_member(group, 0);
    while !session_pointer.is_null() {
        if session_pointer != target_session {
            session_group_synchronize1(target_session, session_pointer);
        }
        session_pointer = session_group_next_member(group, session_pointer);
    }
}

unsafe fn session_group_synchronize1(target_session_pointer: *mut Session, session_pointer: *mut Session) {
    let mut old_windows = WinLinkMap::new();
    let target_session = &mut *target_session_pointer;
    let target_windows = &raw mut target_session.windows;
    if winlinks_empty(target_windows) != 0 {
        return;
    }
    let current = {
        let session = &*session_pointer;
        session.current()
    };
    let current_index = if current.is_null() {
        None
    } else {
        let current_winlink = &*current;
        Some(current_winlink.idx)
    };
    let current_missing = match current_index {
        Some(index) => winlink_find_by_index(target_windows, index).is_null(),
        None => false,
    };
    if current_missing && session_last(session_pointer) != 0 && session_previous(session_pointer, 0) != 0 {
        session_next(session_pointer, 0);
    }
    {
        let session = &mut *session_pointer;
        winlinks_move(&raw mut old_windows, &raw mut session.windows);
    }
    let mut target_winlink = winlinks_first(target_windows);
    while !target_winlink.is_null() {
        let winlink = &*target_winlink;
        let window = winlink.window();
        let index = winlink.idx;
        let new_winlink_pointer = {
            let session = &mut *session_pointer;
            let new_winlink_pointer = winlink_add(&raw mut session.windows, index);
            let new_winlink = &mut *new_winlink_pointer;
            new_winlink.set_session(session);
            new_winlink_pointer
        };
        winlink_set_window(new_winlink_pointer, window);
        events_fire(Notification::WindowLinked(NotificationData::for_winlink(&mut *new_winlink_pointer)));
        let winlink = &*target_winlink;
        let new_winlink = &mut *new_winlink_pointer;
        new_winlink.flags |= winlink.flags & WINLINK_ALERTFLAGS;
        target_winlink = winlinks_next(target_winlink);
    }
    let session = &mut *session_pointer;
    let current = session.current();
    if !current.is_null() {
        let current_winlink = &*current;
        let replacement = winlink_find_by_index(&raw mut session.windows, current_winlink.idx);
        session.assign_current(replacement.as_ref());
    } else {
        let target_session = &*target_session_pointer;
        let target_current = target_session.current();
        if !target_current.is_null() {
            let target_winlink = &*target_current;
            let replacement = winlink_find_by_index(&raw mut session.windows, target_winlink.idx);
            session.assign_current(replacement.as_ref());
        }
    }
    if session
        .current()
        .is_null()
    {
        let first = winlinks_first(&raw mut session.windows);
        session.assign_current(first.as_ref());
    }
    let old_lastw = std::mem::take(&mut session.lastw);
    let model = session.model();
    for key in old_lastw {
        let old_winlink_pointer = winlink_pointer(model, key);
        let old_winlink = &*old_winlink_pointer;
        let new_winlink_pointer = winlink_find_by_index(&raw mut session.windows, old_winlink.idx);
        if !new_winlink_pointer.is_null() {
            let new_winlink = &mut *new_winlink_pointer;
            session
                .lastw
                .push(
                    new_winlink
                        .key
                        .expect("registered winlink must have a key"),
                );
            new_winlink.flags |= WINLINK_VISITED;
        }
    }
    while winlinks_empty(&raw mut old_windows) == 0 {
        let old_winlink_pointer = winlinks_first_in(&raw mut old_windows, model);
        let winlink = &*old_winlink_pointer;
        let window = &*winlink.window();
        let matching_winlink = {
            let session = &mut *session_pointer;
            winlink_find_by_window_id(&raw mut session.windows, window.id)
        };
        if matching_winlink.is_null() {
            events_fire(Notification::WindowUnlinked(NotificationData::for_winlink(&mut *old_winlink_pointer)));
        }
        winlink_remove(&raw mut old_windows, old_winlink_pointer);
    }
}

pub unsafe fn session_renumber_windows(session_pointer: *mut Session) {
    let mut old_wins = WinLinkMap::new();
    let mut marked_index = -1;
    let session = &mut *session_pointer;
    winlinks_move(&raw mut old_wins, &raw mut session.windows);
    let model = session.model();
    let owner = session.option_owner();
    let mut new_index = option_number(model.state(), owner, b"base-index") as i32;
    let mut new_current_index = 0;
    let mut old_winlink_pointer = winlinks_first_in(&raw mut old_wins, model);
    while !old_winlink_pointer.is_null() {
        let old_winlink = &*old_winlink_pointer;
        let window = old_winlink.window();
        let alert_flags = old_winlink.flags & WINLINK_ALERTFLAGS;
        let new_winlink_pointer = winlink_add(&raw mut session.windows, new_index);
        {
            let new_winlink = &mut *new_winlink_pointer;
            new_winlink.set_session(session);
        }
        winlink_set_window(new_winlink_pointer, window);
        let new_winlink = &mut *new_winlink_pointer;
        new_winlink.flags |= alert_flags;
        if old_winlink_pointer == marked_pane_state().winlink() {
            marked_index = new_winlink.idx;
        }
        if old_winlink_pointer == session.current() {
            new_current_index = new_winlink.idx;
        }
        new_index += 1;
        old_winlink_pointer = winlinks_next_in(&raw mut old_wins, old_winlink_pointer);
    }
    let old_lastw = std::mem::take(&mut session.lastw);
    for key in old_lastw {
        let old_winlink_pointer = winlink_pointer(model, key);
        let old_winlink = &mut *old_winlink_pointer;
        old_winlink.flags &= !WINLINK_VISITED;
        let window = old_winlink.window();
        let new_winlink_pointer = winlink_find_by_window(&raw mut session.windows, window);
        if !new_winlink_pointer.is_null() {
            let new_winlink = &mut *new_winlink_pointer;
            session
                .lastw
                .push(
                    new_winlink
                        .key
                        .expect("registered winlink must have a key"),
                );
            new_winlink.flags |= WINLINK_VISITED;
        }
    }
    if marked_index != -1 {
        let marked_winlink = winlink_find_by_index(&raw mut session.windows, marked_index);
        update_marked_pane_state(|marked| marked.set_winlink(marked_winlink.as_ref()));
        if marked_winlink.is_null() {
            server_clear_marked();
        }
    }
    let current = winlink_find_by_index(&raw mut session.windows, new_current_index);
    session.assign_current(current.as_ref());
    let mut old_winlink_pointer = winlinks_first_in(&raw mut old_wins, model);
    while !old_winlink_pointer.is_null() {
        let next_winlink = winlinks_next_in(&raw mut old_wins, old_winlink_pointer);
        winlink_remove(&raw mut old_wins, old_winlink_pointer);
        old_winlink_pointer = next_winlink;
    }
}
