use std::ptr;

use bstr::BString;

use crate::app::core::CoreHandle;
use crate::command::cmd_find::{FindFlags, FindState, cmd_find_from_session};
use crate::events::{Notification, NotificationData, events_fire};
use crate::platform::bytes::c_string_bytes;

use super::{Session, SessionGroup, session_alive, session_group};

pub unsafe fn session_group_member(group: *mut session_group, index: usize) -> *mut Session {
    let Some(&key) = (&(*group).sessions).get(index) else {
        return ptr::null_mut();
    };
    (*group)
        .model
        .with_registry(|registry| {
            registry
                .session(key)
                .map_or(ptr::null_mut(), |member| member as *const Session as *mut Session)
        })
}

pub unsafe fn session_group_next_member(group: *mut session_group, member: *mut Session) -> *mut Session {
    let key = (*member)
        .key
        .expect("group member must be registered");
    let index = (*group)
        .sessions
        .iter()
        .position(|&candidate| candidate == key)
        .expect("group member missing");
    session_group_member(group, index + 1)
}

pub unsafe fn session_groups_next(group: *mut session_group) -> *mut session_group {
    (*group)
        .model
        .with_registry(|registry| {
            let Some(key) = registry.next_group(
                (*group)
                    .name
                    .as_slice(),
            ) else {
                return ptr::null_mut();
            };
            registry
                .group(key)
                .expect("indexed group disappeared") as *const session_group as *mut session_group
        })
}

pub unsafe fn session_groups_first(model: CoreHandle) -> *mut session_group {
    model.with_registry(|registry| {
        let Some(key) = registry.first_group() else {
            return ptr::null_mut();
        };
        registry
            .group(key)
            .expect("indexed group disappeared") as *const session_group as *mut session_group
    })
}

pub unsafe fn session_group_contains(target_session: *mut Session) -> *mut session_group {
    let model = (*target_session).model();
    let key = (*target_session)
        .key
        .expect("registered session must have a key");
    model.with_registry(|registry| {
        let mut group = registry.first_group();
        while let Some(group_key) = group {
            let current = registry
                .group(group_key)
                .expect("indexed group disappeared");
            if current
                .sessions
                .contains(&key)
            {
                return current as *const session_group as *mut session_group;
            }
            group = registry.next_group(
                current
                    .name
                    .as_slice(),
            );
        }
        ptr::null_mut()
    })
}

pub unsafe fn session_group_find(model: CoreHandle, name: &[u8]) -> *mut session_group {
    let name = c_string_bytes(name);
    model.with_registry(|registry| {
        let Some(key) = registry.group_key(name) else {
            return ptr::null_mut();
        };
        registry
            .group(key)
            .expect("indexed group disappeared") as *const session_group as *mut session_group
    })
}

pub unsafe fn session_group_new(model: CoreHandle, name: &[u8]) -> *mut session_group {
    let name = c_string_bytes(name);
    let existing = session_group_find(model, name);
    if !existing.is_null() {
        return existing;
    }
    let group = Box::new(SessionGroup {
        name: BString::from(name),
        sessions: Vec::new(),
        model,
        key: None,
    });
    model.with_registry(|registry| {
        let key = registry.insert_group(group);
        let group = registry
            .group_mut(key)
            .expect("inserted group disappeared");
        group.key = Some(key);
        group as *mut session_group
    })
}

enum SessionGroupNotification {
    Added,
    Removed,
}

unsafe fn session_group_fire(
    kind: SessionGroupNotification,
    group: *mut session_group,
    session_pointer: *mut Session,
) {
    let mut event_payload = NotificationData::new();
    let mut target = FindState::default();
    if session_alive(session_pointer) != 0 {
        cmd_find_from_session(&mut target, session_pointer, FindFlags::empty());
        event_payload.set_target(&target);
    }
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload = &mut *event_payload;
    payload.set_session(b"session", &*session_pointer);
    let group_name = &(*group).name;
    payload.set(b"group", group_name.as_slice());
    payload.set_uint(b"group_size", session_group_count(group));
    let notification = match kind {
        SessionGroupNotification::Added => Notification::SessionAddedToGroup(event_payload),
        SessionGroupNotification::Removed => Notification::SessionRemovedFromGroup(event_payload),
    };
    events_fire(notification);
}

pub unsafe fn session_group_add(group: *mut session_group, session_pointer: *mut Session) {
    if session_group_contains(session_pointer).is_null() {
        (*group)
            .sessions
            .push(
                (*session_pointer)
                    .key
                    .expect("group member must be registered"),
            );
        session_group_fire(SessionGroupNotification::Added, group, session_pointer);
    }
}

pub(super) unsafe fn session_group_remove(session_pointer: *mut Session) {
    let group = session_group_contains(session_pointer);
    if group.is_null() {
        return;
    }
    session_group_fire(SessionGroupNotification::Removed, group, session_pointer);
    let key = (*session_pointer)
        .key
        .expect("group member must be registered");
    (*group)
        .sessions
        .retain(|&member| member != key);
    if (*group)
        .sessions
        .is_empty()
    {
        let owner = (*group)
            .model
            .with_registry(|registry| {
                registry.remove_group(
                    (*group)
                        .key
                        .expect("registered group must have a key"),
                )
            });
        drop(owner);
    }
}

pub unsafe fn session_group_count(group: *mut session_group) -> u32 {
    (*group)
        .sessions
        .len() as u32
}

pub unsafe fn session_group_attached_count(group: *mut session_group) -> u32 {
    let mut attached_count = 0;
    for index in 0..(*group)
        .sessions
        .len()
    {
        attached_count += (*session_group_member(group, index)).attached;
    }
    attached_count
}
