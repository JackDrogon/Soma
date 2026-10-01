use bstr::BString;

use crate::format::FormatTree;
use crate::mux::model::ClientKey;
use crate::mux::{PaneId, SessionId, WindowId};

use super::ControlClients;
use super::reply::ControlReplies;
use crate::app::core::CoreState;
use crate::control::notification::{ControlNotification, WindowScope};
use crate::events::EventContext;
use crate::events::payload::{Notification, NotificationData};

fn notify_client(core: &CoreState, client: ClientKey, notification: ControlNotification<'_>) {
    ControlReplies::new(core, client).notify_fmt(|line| notification.write_to(line));
}

// The payload pins its objects, so the registry still holds them while an event is routed.
fn pane_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<PaneId> {
    let key = data.pane_key(name)?;
    core.with_registry(|registry| {
        registry
            .pane(key)
            .map(|pane| pane.id)
    })
}

fn window_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<WindowId> {
    let key = data.window_key(name)?;
    core.with_registry(|registry| {
        registry
            .window(key)
            .map(|window| window.id)
    })
}

fn session_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<SessionId> {
    let key = data.session_key(name)?;
    core.with_registry(|registry| {
        registry
            .session(key)
            .map(|session| session.id)
    })
}

fn client_name(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<BString> {
    let key = data.client_key(name)?;
    core.with_registry(|registry| {
        registry
            .client(key)
            .map(|client| BString::from(client.name()))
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
    let (session, winlink) = core.with_registry(|registry| {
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
        Some((session.key, winlink.key))
    })?;

    let mut tree =
        FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, Some(client), None, FORMAT_NONE, 0);
    tree.defaults_by_key(Some(client), session, winlink, None);
    Some(
        tree.expand(
            b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
        ),
    )
}

pub const FORMAT_NONE: i32 = 0;
fn control_pane_mode_changed(core: &CoreState, data: &NotificationData) {
    let Some(pane) = pane_id(core, data, b"pane") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
            notify_client(core, client, ControlNotification::PaneModeChanged(pane));
        }
    }
}
fn control_window_layout_changed(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(core, data, b"window") else {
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
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if !clients.should_notify(client) {
            continue;
        }
        let Some(expanded) = expand_layout_change(core, client, window) else {
            continue;
        };
        notify_client(core, client, ControlNotification::LayoutChanged(&expanded));
    }
}
fn control_window_pane_changed(core: &CoreState, data: &NotificationData) {
    let Some(window) = window_id(core, data, b"window") else {
        return;
    };
    let Some(pane) = pane_id(core, data, b"pane") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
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
    let Some(window) = window_id(core, data, b"window") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if !clients.should_notify(client) {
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
    let Some(window) = window_id(core, data, b"window") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if !clients.should_notify(client) {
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
    let Some(window) = window_id(core, data, b"window") else {
        return;
    };
    let Some(window_name) = data
        .get(b"new_name")
        .map(BString::from)
    else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if !clients.should_notify(client) {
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
    let Some(changed_key) = data.client_key(b"client") else {
        return;
    };
    let Some(changed_name) = client_name(core, data, b"client") else {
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
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if !clients.should_notify(client)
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
    let Some(name) = client_name(core, data, b"client") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
            notify_client(core, client, ControlNotification::ClientDetached(&name));
        }
    }
}
fn control_session_renamed(core: &CoreState, data: &NotificationData) {
    let Some(session) = session_id(core, data, b"session") else {
        return;
    };
    let Some(session_name) = data
        .get(b"new_name")
        .map(BString::from)
    else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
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
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
            notify_client(core, client, ControlNotification::SessionsChanged);
        }
    }
}
fn control_session_closed(core: &CoreState) {
    control_session_created(core);
}
fn control_session_window_changed(core: &CoreState, data: &NotificationData) {
    let Some(session) = session_id(core, data, b"session") else {
        return;
    };
    let Some(window) = window_id(core, data, b"window") else {
        return;
    };
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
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
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
            notify_client(core, client, ControlNotification::PasteBufferChanged(&buffer_name));
        }
    }
}
fn control_paste_buffer_deleted(core: &CoreState, data: &NotificationData) {
    let Some(buffer_name) = data.get(b"paste_buffer") else {
        return;
    };
    let buffer_name = BString::from(buffer_name);
    let clients = ControlClients::new(core);
    for client in clients.active_keys() {
        if clients.should_notify(client) {
            notify_client(core, client, ControlNotification::PasteBufferDeleted(&buffer_name));
        }
    }
}
pub(super) fn control_notification(context: &EventContext<'_>) {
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
