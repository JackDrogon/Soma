use std::cmp::Ordering;
use std::ffi::c_char;
use std::ptr;

use crate::app::core::{CoreHandle, CoreState, current_core};
use crate::app::log::LogBytes;
use crate::command::arguments::parse_number;
use crate::command::cmd_find::{FindFlags, FindState, cmd_find_from_winlink};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::SessionId;
use crate::mux::window::{WinLink, Window};
use crate::mux::window::{
    window_reference_count, window_update_activity, window_update_focus, winlink_add, winlink_clear_flags,
    winlink_find_by_index, winlink_next, winlink_previous, winlink_remove, winlink_set_window,
    winlink_stack_push, winlink_stack_remove, winlinks_empty, winlinks_first, winlinks_last,
};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::xmalloc::xstrdup;
use crate::terminal::tty::tty_update_window_offset;
use crate::ui::sort::{SortCriteria, sort_get_sessions};

use super::{
    Session, WINLINK_ALERTFLAGS, session_group_contains, session_group_count, session_group_synchronize_from,
};

pub unsafe fn sessions_empty() -> i32 {
    current_core().with_registry(|registry| {
        registry
            .first_session_key()
            .is_none()
    }) as i32
}

pub unsafe fn sessions_clear(model: CoreHandle) {
    model.with_registry(|registry| registry.clear_session_indices());
}

pub unsafe fn session_cmp(first_session: *mut Session, second_session: *mut Session) -> i32 {
    match (*first_session)
        .name
        .cmp(&(*second_session).name)
    {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

pub unsafe fn sessions_insert(session_pointer: *mut Session) -> *mut Session {
    let session = &*session_pointer;
    let (model, key) = session.registry_identity();
    model.with_registry(|registry| {
        let Some(existing_key) = registry.index_session(key) else {
            return ptr::null_mut();
        };
        registry
            .session(existing_key)
            .map_or(ptr::null_mut(), |existing| ptr::from_ref(existing).cast_mut())
    })
}

pub unsafe fn sessions_find(session_pointer: *mut Session) -> *mut Session {
    let session = &*session_pointer;
    let model = session.model();
    model.with_registry(|registry| {
        let Some(key) = registry.session_key_by_name(
            session
                .name
                .as_slice(),
        ) else {
            return ptr::null_mut();
        };
        registry
            .session(key)
            .map_or(ptr::null_mut(), |found| ptr::from_ref(found).cast_mut())
    })
}

pub unsafe fn sessions_remove(session_pointer: *mut Session) -> *mut Session {
    let session = &*session_pointer;
    let (model, key) = session.registry_identity();
    model.with_registry(|registry| registry.detach_session_indices(key));
    session_pointer
}

pub unsafe fn sessions_next(session_pointer: *mut Session) -> *mut Session {
    let session = &*session_pointer;
    let model = session.model();
    model.with_registry(|registry| {
        let Some(key) = registry.next_session_key(
            session
                .name
                .as_slice(),
        ) else {
            return ptr::null_mut();
        };
        registry
            .session(key)
            .map_or(ptr::null_mut(), |next| ptr::from_ref(next).cast_mut())
    })
}

pub unsafe fn sessions_first() -> *mut Session {
    current_core().with_registry(|registry| {
        let Some(key) = registry.first_session_key() else {
            return ptr::null_mut();
        };
        registry
            .session(key)
            .map_or(ptr::null_mut(), |first| ptr::from_ref(first).cast_mut())
    })
}

pub unsafe fn session_alive(session_pointer: *mut Session) -> i32 {
    let session = &*session_pointer;
    let (Some(model), Some(key)) = (session.model, session.key) else {
        return 0;
    };
    model.with_registry(|registry| {
        let indexed_key = registry.session_key_by_name(
            session
                .name
                .as_slice(),
        );
        let indexed_pointer = registry
            .session(key)
            .map(|indexed| ptr::from_ref(indexed).cast_mut());
        (indexed_key == Some(key) && indexed_pointer == Some(session_pointer)) as i32
    })
}

pub unsafe fn session_find(core: &CoreState, name: &[u8]) -> *mut Session {
    let name = c_string_bytes(name);
    core.with_registry(|registry| {
        let Some(key) = registry.session_key_by_name(name) else {
            return ptr::null_mut();
        };
        registry
            .session(key)
            .map_or(ptr::null_mut(), |session| ptr::from_ref(session).cast_mut())
    })
}

pub unsafe fn session_find_by_id_str(core: &CoreState, id_text: &[u8]) -> *mut Session {
    let id_text = c_string_bytes(id_text);
    if !id_text.starts_with(b"$") {
        return ptr::null_mut();
    }
    let Ok(id) = parse_number(&id_text[1..], 0, UINT_MAX as i64) else {
        return ptr::null_mut();
    };
    session_find_by_id(core, SessionId::new(id as u32))
}

pub unsafe fn session_find_by_id(core: &CoreState, id: SessionId) -> *mut Session {
    core.with_registry(|registry| {
        let Some(key) = registry.session_key_by_id(id) else {
            return ptr::null_mut();
        };
        registry
            .session(key)
            .map_or(ptr::null_mut(), |session| ptr::from_ref(session).cast_mut())
    })
}

pub unsafe fn session_next_session(session_pointer: *mut Session, criteria: *mut SortCriteria) -> *mut Session {
    if sessions_empty() != 0 || session_alive(session_pointer) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(criteria);
    let Some(index) = sessions
        .iter()
        .position(|&candidate| candidate == session_pointer)
    else {
        crate::fatalx!(
            "session {} not found in sorted list",
            LogBytes(
                (*session_pointer)
                    .name
                    .as_slice()
            ),
        );
    };
    sessions[(index + 1) % sessions.len()]
}

pub unsafe fn session_previous_session(
    session_pointer: *mut Session,
    criteria: *mut SortCriteria,
) -> *mut Session {
    if sessions_empty() != 0 || session_alive(session_pointer) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(criteria);
    let Some(index) = sessions
        .iter()
        .position(|&candidate| candidate == session_pointer)
    else {
        crate::fatalx!(
            "session {} not found in sorted list",
            LogBytes(
                (*session_pointer)
                    .name
                    .as_slice()
            ),
        );
    };
    let previous = if index == 0 { sessions.len() - 1 } else { index - 1 };
    sessions[previous]
}

pub unsafe fn session_attach(
    session_pointer: *mut Session,
    window: *mut Window,
    index: i32,
    cause: *mut *mut c_char,
) -> *mut WinLink {
    let session = &mut *session_pointer;
    let winlink_pointer = winlink_add(&raw mut session.windows, index);
    if winlink_pointer.is_null() {
        *cause = xstrdup(build_c_string_or_fatal(|out| write!(out, "index in use: {index}")).as_ptr());
        return ptr::null_mut();
    }
    let winlink = &mut *winlink_pointer;
    winlink.set_session(session);
    winlink_set_window(winlink_pointer, window);
    events_fire(Notification::WindowLinked(NotificationData::for_winlink(&mut *winlink_pointer)));
    session_group_synchronize_from(session_pointer);
    winlink_pointer
}

pub unsafe fn session_detach(session_pointer: *mut Session, winlink: *mut WinLink) -> i32 {
    let current = {
        let session = &*session_pointer;
        session.current()
    };
    if current == winlink && session_last(session_pointer) != 0 && session_previous(session_pointer, 0) != 0 {
        session_next(session_pointer, 0);
    }
    (*winlink).flags &= !WINLINK_ALERTFLAGS;
    events_fire(Notification::WindowUnlinked(NotificationData::for_winlink(&mut *winlink)));
    let session = &mut *session_pointer;
    winlink_stack_remove(&raw mut session.lastw, winlink);
    winlink_remove(&raw mut session.windows, winlink);
    session_group_synchronize_from(session_pointer);
    let session = &mut *session_pointer;
    if winlinks_empty(&raw mut session.windows) != 0 {
        return 1;
    }
    0
}

pub unsafe fn session_has(session_pointer: *mut Session, window: *mut Window) -> i32 {
    let mut winlink_pointer = crate::mux::window::window_winlinks_first(window);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        if winlink.session() == session_pointer {
            return 1;
        }
        winlink_pointer = crate::mux::window::window_winlinks_next(window, winlink_pointer);
    }
    0
}

pub unsafe fn session_is_linked(session_pointer: *mut Session, window: *mut Window) -> i32 {
    let group = session_group_contains(session_pointer);
    if !group.is_null() {
        return (window_reference_count(window) != session_group_count(group) as usize) as i32;
    }
    (window_reference_count(window) != 1) as i32
}

unsafe fn session_next_alert(mut winlink: *mut WinLink) -> *mut WinLink {
    while !winlink.is_null() {
        if (*winlink).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        winlink = winlink_next(winlink);
    }
    winlink
}

pub unsafe fn session_next(session_pointer: *mut Session, alert: i32) -> i32 {
    let session = &mut *session_pointer;
    let current = session.current();
    if current.is_null() {
        return -1;
    }
    let mut winlink = winlink_next(current);
    if alert != 0 {
        winlink = session_next_alert(winlink);
    }
    if winlink.is_null() {
        winlink = winlinks_first(&raw mut session.windows);
        if alert != 0 && {
            winlink = session_next_alert(winlink);
            winlink.is_null()
        } {
            return -1;
        }
    }
    session_set_current(session_pointer, winlink)
}

unsafe fn session_previous_alert(mut winlink: *mut WinLink) -> *mut WinLink {
    while !winlink.is_null() {
        if (*winlink).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        winlink = winlink_previous(winlink);
    }
    winlink
}

pub unsafe fn session_previous(session_pointer: *mut Session, alert: i32) -> i32 {
    let session = &mut *session_pointer;
    let current = session.current();
    if current.is_null() {
        return -1;
    }
    let mut winlink = winlink_previous(current);
    if alert != 0 {
        winlink = session_previous_alert(winlink);
    }
    if winlink.is_null() {
        winlink = winlinks_last(&raw mut session.windows);
        if alert != 0 && {
            winlink = session_previous_alert(winlink);
            winlink.is_null()
        } {
            return -1;
        }
    }
    session_set_current(session_pointer, winlink)
}

pub unsafe fn session_select(session_pointer: *mut Session, index: i32) -> i32 {
    let winlink = winlink_find_by_index(&raw mut (*session_pointer).windows, index);
    session_set_current(session_pointer, winlink)
}

pub unsafe fn session_last(session_pointer: *mut Session) -> i32 {
    let session = &*session_pointer;
    let winlink = session.last_link();
    if winlink.is_null() {
        return -1;
    }
    if winlink == session.current() {
        return 1;
    }
    session_set_current(session_pointer, winlink)
}

unsafe fn session_fire_window_changed(
    session_pointer: *mut Session,
    winlink_pointer: *mut WinLink,
    old_winlink_pointer: *mut WinLink,
) {
    let mut event_payload = NotificationData::new();
    let mut target = FindState::default();
    cmd_find_from_winlink(&mut target, winlink_pointer, FindFlags::empty());
    event_payload.set_target(&target);
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload = &mut *event_payload;
    payload.set_session(b"session", &*session_pointer);
    let winlink = &*winlink_pointer;
    let window = winlink.window();
    payload.set_window(b"window", &*window);
    payload.set_window(b"new_window", &*window);
    payload.set_int(b"window_index", winlink.idx);
    payload.set_int(b"new_window_index", winlink.idx);
    if !old_winlink_pointer.is_null() {
        let old_winlink = &*old_winlink_pointer;
        payload.set_window(b"old_window", &*old_winlink.window());
        payload.set_int(b"old_window_index", old_winlink.idx);
    }
    events_fire(Notification::SessionWindowChanged(event_payload));
}

pub unsafe fn session_set_current(session_pointer: *mut Session, winlink_pointer: *mut WinLink) -> i32 {
    let session = &mut *session_pointer;
    let old_winlink = session.current();
    if winlink_pointer.is_null() {
        return -1;
    }
    if winlink_pointer == old_winlink {
        return 1;
    }
    winlink_stack_remove(&raw mut session.lastw, winlink_pointer);
    winlink_stack_push(&raw mut session.lastw, old_winlink);
    session.assign_current(winlink_pointer.as_ref());
    let focus_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    let core = session.model();
    let focus_events = {
        let state = core.state();
        state
            .options(crate::config::options::OptionOwner::Global)
            .number(b"focus-events")
    };
    if focus_events != 0 {
        if !old_winlink.is_null() {
            let previous_winlink = &*old_winlink;
            window_update_focus(previous_winlink.window());
        }
        window_update_focus(focus_window);
    }
    winlink_clear_flags(winlink_pointer);
    let activity_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    window_update_activity(activity_window);
    let offset_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    tty_update_window_offset(offset_window);
    session_fire_window_changed(session_pointer, winlink_pointer, old_winlink);
    0
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use crate::mux::session::tests::insert_session;

    use super::*;

    #[test]
    fn name_index_uses_bytes_and_reindexes_before_publishing_a_rename() {
        let core = crate::app::core::test_core();
        let handle = core.handle();
        let (first_key, first_ptr) = unsafe { insert_session(handle, 0) };
        let (second_key, second_ptr) = unsafe { insert_session(handle, 0) };

        unsafe {
            (*first_ptr).id = SessionId::new(10);
            (*first_ptr).name = BString::from(b"alpha");
            (*second_ptr).id = SessionId::new(11);
            (*second_ptr).name = BString::from(vec![b'z', 0xff]);
            assert!(sessions_insert(first_ptr).is_null());
            assert!(sessions_insert(second_ptr).is_null());
            assert_eq!(sessions_first(), first_ptr);
            assert_eq!(sessions_next(first_ptr), second_ptr);
            assert_eq!(session_find_by_id(&core, SessionId::new(10)), first_ptr);

            sessions_remove(first_ptr);
            assert!(session_find_by_id(&core, SessionId::new(10)).is_null());
            assert!(handle.with_registry(|registry| {
                registry
                    .session(first_key)
                    .is_some()
            }));
            (*first_ptr).name = BString::from(vec![b'z', 0xfe]);
            assert!(sessions_insert(first_ptr).is_null());
            assert!(session_find(&core, b"alpha").is_null());
            assert_eq!(
                session_find(
                    &core,
                    (*first_ptr)
                        .name
                        .as_slice()
                ),
                first_ptr
            );
            assert_eq!(sessions_next(first_ptr), second_ptr);
            sessions_remove(first_ptr);
            sessions_remove(second_ptr);
            handle.with_registry(|registry| {
                drop(registry.remove_session(first_key));
                drop(registry.remove_session(second_key));
            });
        }
    }
}
