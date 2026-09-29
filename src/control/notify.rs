use std::ptr;

use bstr::BString;

use crate::app::server_client::{Client, ClientFlags};
use crate::format::FormatTree;
use crate::mux::model::ClientKey;
use crate::mux::{PaneId, SessionId, WindowId};

use crate::app::core::CoreState;
use crate::control::notification::{ControlNotification, WindowScope};
use crate::events::payload::{Notification, NotificationData};
use crate::events::{EventContext, events_add_sink};

fn should_notify(client: &Client) -> bool {
    client
        .flags
        .contains(ClientFlags::CONTROL)
        && !client
            .flags
            .contains(ClientFlags::EXIT)
        && client
            .control_state
            .is_some()
}

fn control_clients(core: &CoreState) -> Vec<ClientKey> {
    core.with_registry(|registry| registry.client_keys())
}

fn client_should_notify(core: &CoreState, client: ClientKey) -> bool {
    core.with_registry(|registry| {
        registry
            .active_client(client)
            .is_some_and(should_notify)
    })
}

fn notify_client(core: &CoreState, client: ClientKey, notification: ControlNotification<'_>) {
    core.control(client)
        .notify_fmt(|line| notification.write_to(line));
}

fn public_value(data: &NotificationData, wanted: &[u8]) -> Option<BString> {
    let mut value = None;
    data.visit_public(|name, bytes| {
        if name == wanted {
            value = Some(BString::from(bytes));
        }
    });
    value
}

fn public_number(data: &NotificationData, name: &[u8], prefix: u8) -> Option<u32> {
    let value = public_value(data, name)?;
    let digits = value.strip_prefix(&[prefix])?;
    std::str::from_utf8(digits)
        .ok()?
        .parse()
        .ok()
}

fn pane_id(data: &NotificationData, name: &[u8]) -> Option<PaneId> {
    public_number(data, name, b'%').map(PaneId::new)
}

fn window_id(data: &NotificationData, name: &[u8]) -> Option<WindowId> {
    public_number(data, name, b'@').map(WindowId::new)
}

fn session_id(data: &NotificationData, name: &[u8]) -> Option<SessionId> {
    public_number(data, name, b'$').map(SessionId::new)
}

fn payload_client_key(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<ClientKey> {
    let pointer = data.client(name)?;
    core.with_registry(|registry| {
        registry
            .client_keys()
            .into_iter()
            .find(|key| {
                registry
                    .client(*key)
                    .is_some_and(|client| ptr::eq(client, pointer))
            })
    })
}

fn window_scope(core: &CoreState, client: ClientKey, window: WindowId) -> Option<WindowScope> {
    core.with_registry(|registry| {
        let session = registry.client_session(client)?;
        let window = registry.window_key_by_id(window)?;
        let linked = session
            .windows
            .values()
            .any(|winlink| {
                registry
                    .winlink(*winlink)
                    .is_some_and(|winlink| winlink.window_key() == Some(window))
            });
        Some(if linked {
            WindowScope::Linked
        } else {
            WindowScope::Unlinked
        })
    })
}

fn expand_layout_change(core: &CoreState, client: ClientKey, window: WindowId) -> Option<BString> {
    let objects = core.with_registry(|registry| {
        let client = registry.active_client(client)?;
        let session = registry.client_session(client.model_key?)?;
        let window = registry.window_key_by_id(window)?;
        let winlink = session
            .windows
            .values()
            .find_map(|key| {
                let winlink = registry.winlink(*key)?;
                (winlink.window_key() == Some(window)).then_some(winlink)
            })?;
        Some((
            ptr::from_ref(client).cast_mut(),
            ptr::from_ref(session).cast_mut(),
            ptr::from_ref(winlink).cast_mut(),
        ))
    })?;

    // SAFETY: registry owners keep these objects at stable addresses. The registry borrow ended
    // before format expansion, and FormatTree pins its client for callback re-entry.
    let mut tree = unsafe { FormatTree::new(core.handle(), objects.0, None, FORMAT_NONE, 0) };
    // SAFETY: all defaults belong to the same revalidated client session and linked window.
    unsafe { tree.defaults(objects.0, objects.1, objects.2, ptr::null_mut()) };
    Some(
        tree.expand(
            b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
        )
        .into(),
    )
}

pub const FORMAT_NONE: i32 = 0;
fn control_pane_mode_changed(core: &CoreState, data: &NotificationData) {
    let Some(pane) = pane_id(data, b"pane") else {
        return;
    };
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(core, client, ControlNotification::PaneModeChanged(pane));
        }
    }
}
fn control_window_layout_changed(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    let ready = core.with_registry(|registry| {
        let Some(window) = registry
            .window_key_by_id(window)
            .and_then(|key| registry.window(key))
        else {
            return false;
        };
        !window
            .winlinks
            .is_empty()
            && window
                .layout_root()
                .is_some()
    });
    if !ready {
        return;
    }
    for client in control_clients(core) {
        if !client_should_notify(core, client) {
            continue;
        }
        let Some(expanded) = expand_layout_change(core, client, window) else {
            continue;
        };
        notify_client(core, client, ControlNotification::LayoutChanged(&expanded));
    }
}
fn control_window_pane_changed(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    let Some(pane) = pane_id(data, b"pane") else {
        return;
    };
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(
                core,
                client,
                ControlNotification::WindowPaneChanged {
                    window,
                    pane,
                },
            );
        }
    }
}
fn control_window_unlinked(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    for client in control_clients(core) {
        if !client_should_notify(core, client) {
            continue;
        }
        let Some(scope) = window_scope(core, client, window) else {
            continue;
        };
        notify_client(
            core,
            client,
            ControlNotification::WindowClosed {
                scope,
                window,
            },
        );
    }
}
fn control_window_linked(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    for client in control_clients(core) {
        if !client_should_notify(core, client) {
            continue;
        }
        let Some(scope) = window_scope(core, client, window) else {
            continue;
        };
        notify_client(
            core,
            client,
            ControlNotification::WindowAdded {
                scope,
                window,
            },
        );
    }
}
fn control_window_renamed(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    let Some(window_name) = public_value(data, b"new_name") else {
        return;
    };
    for client in control_clients(core) {
        if !client_should_notify(core, client) {
            continue;
        }
        let Some(scope) = window_scope(core, client, window) else {
            continue;
        };
        notify_client(
            core,
            client,
            ControlNotification::WindowRenamed {
                scope,
                window,
                name: &window_name,
            },
        );
    }
}
fn control_client_session_changed(core: &CoreState, data: &NotificationData) {
    let Some(changed_key) = payload_client_key(core, data, b"client") else {
        return;
    };
    let Some(changed_name) = public_value(data, b"client") else {
        return;
    };
    let Some((session, session_name)) = core.with_registry(|registry| {
        let session = registry.client_session(changed_key)?;
        Some((
            session.id,
            session
                .name
                .clone(),
        ))
    }) else {
        return;
    };
    for client in control_clients(core) {
        if !client_should_notify(core, client)
            || core.with_registry(|registry| {
                registry
                    .client_session(client)
                    .is_none()
            })
        {
            continue;
        }
        let notification = if client == changed_key {
            ControlNotification::SessionChanged {
                session,
                name: &session_name,
            }
        } else {
            ControlNotification::ClientSessionChanged {
                client_name: &changed_name,
                session,
                session_name: &session_name,
            }
        };
        notify_client(core, client, notification);
    }
}
fn control_client_detached(core: &CoreState, data: &NotificationData) {
    let Some(name) = public_value(data, b"client") else {
        return;
    };
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(core, client, ControlNotification::ClientDetached(&name));
        }
    }
}
fn control_session_renamed(core: &CoreState, data: &NotificationData) {
    let Some(session) = session_id(data, b"session") else {
        return;
    };
    let Some(session_name) = public_value(data, b"new_name") else {
        return;
    };
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(
                core,
                client,
                ControlNotification::SessionRenamed {
                    session,
                    name: &session_name,
                },
            );
        }
    }
}
fn control_session_created(core: &CoreState) {
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(core, client, ControlNotification::SessionsChanged);
        }
    }
}
fn control_session_closed(core: &CoreState) {
    control_session_created(core);
}
fn control_session_window_changed(core: &CoreState, data: &NotificationData) {
    let Some(session) = session_id(data, b"session") else {
        return;
    };
    let Some(window) = window_id(data, b"window") else {
        return;
    };
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(
                core,
                client,
                ControlNotification::SessionWindowChanged {
                    session,
                    window,
                },
            );
        }
    }
}
fn control_paste_buffer_changed(core: &CoreState, data: &NotificationData) {
    let Some(buffer_name) = data.get(b"paste_buffer") else {
        return;
    };
    let buffer_name = BString::from(buffer_name);
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(core, client, ControlNotification::PasteBufferChanged(&buffer_name));
        }
    }
}
fn control_paste_buffer_deleted(core: &CoreState, data: &NotificationData) {
    let Some(buffer_name) = data.get(b"paste_buffer") else {
        return;
    };
    let buffer_name = BString::from(buffer_name);
    for client in control_clients(core) {
        if client_should_notify(core, client) {
            notify_client(core, client, ControlNotification::PasteBufferDeleted(&buffer_name));
        }
    }
}
fn control_notification(context: &EventContext<'_>) {
    let core = context.core();
    match &**context {
        Notification::PaneModeChanged(data) => control_pane_mode_changed(core, data),
        Notification::WindowLayoutChanged(data) => control_window_layout_changed(core, data),
        Notification::WindowPaneChanged(data) => control_window_pane_changed(core, data),
        Notification::WindowUnlinked(data) => control_window_unlinked(core, data),
        Notification::WindowLinked(data) => control_window_linked(core, data),
        Notification::WindowRenamed(data) => control_window_renamed(core, data),
        Notification::ClientSessionChanged(data) => control_client_session_changed(core, data),
        Notification::ClientDetached(data) => control_client_detached(core, data),
        Notification::SessionRenamed(data) => control_session_renamed(core, data),
        Notification::SessionCreated(_) => control_session_created(core),
        Notification::SessionClosed(_) => control_session_closed(core),
        Notification::SessionWindowChanged(data) => control_session_window_changed(core, data),
        Notification::PasteBufferChanged(data) => control_paste_buffer_changed(core, data),
        Notification::PasteBufferDeleted(data) => control_paste_buffer_deleted(core, data),
        _ => {}
    }
}

pub unsafe fn control_build_events() {
    let names = [
        c"pane-mode-changed",
        c"window-layout-changed",
        c"window-pane-changed",
        c"window-unlinked",
        c"window-linked",
        c"window-renamed",
        c"client-session-changed",
        c"client-detached",
        c"session-renamed",
        c"session-created",
        c"session-closed",
        c"session-window-changed",
        c"paste-buffer-changed",
        c"paste-buffer-deleted",
    ];
    for name in names {
        events_add_sink(name.as_ptr(), control_notification);
    }
}
