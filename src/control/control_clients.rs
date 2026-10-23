use crate::client::client_state::ClientState;
use crate::events::SinkKind;
use crate::events::monitor::{MonitorNotifyFlags, MonitorRef, MonitorSubscription};
use crate::events::payload::{Notification, NotificationData};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree};
use crate::kernel::PaneBufferOffset;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::model_key::{ClientKey, PaneKey};
use crate::kernel::mux_id::{SessionId, WindowId};
use crate::kernel::pane_id::PaneId;
use crate::mux::mux_state::MuxState;
use crate::process::process_state::ProcessState;
use crate::resource_probe::{self, ControlDecisionReason};
#[cfg(soma_internal_resource_probe)]
use crate::runtime::census::{OwnerFamily, ResourceCensus};
use bstr::BString;

use super::control_output_queue::{
    CONTROL_BUFFER_LOW, ControlOutputQueue, borrow_clients, borrow_models_and_clients, borrow_pane_process,
};
use super::control_replies::ControlReplies;
use super::control_state::ControlPaneFlags;
use super::transport::ControlTransport;
use super::{ControlBorrow, ControlGuard, ControlState, ControlStore};

/// Control-specific operations over registered clients, including retained closing clients.
#[derive(Clone, Copy)]
pub struct ControlClients<'a> {
    core: ControlBorrow<'a>,
}

/// Window membership in the recipient's attached session, selecting the
/// `%window-*` or `%unlinked-window-*` spelling from `control-notify.c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowScope {
    Linked,
    Unlinked,
}

/// Borrowed event values encoded as public control-mode notification lines.
///
/// Mirrors the notifications in `control-notify.c`. IDs use `%` for panes,
/// `@` for windows and `$` for sessions; names remain raw bytes. The reply
/// layer owns the finished line and defers it until any command guard closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlNotification<'a> {
    /// `%pane-mode-changed %pane`: the pane entered or left a mode.
    PaneModeChanged(PaneId),
    /// A pre-expanded `%layout-change @window layout visible-layout flags` line.
    LayoutChanged(&'a [u8]),
    /// `%window-pane-changed @window %pane`: the window's active pane changed.
    WindowPaneChanged {
        window: WindowId,
        pane: PaneId,
    },
    /// `%window-add @window` or `%unlinked-window-add @window` after linking.
    WindowAdded {
        scope: WindowScope,
        window: WindowId,
    },
    /// `%window-close @window` or `%unlinked-window-close @window` after unlinking.
    WindowClosed {
        scope: WindowScope,
        window: WindowId,
    },
    /// `%window-renamed @window name` or its `%unlinked-window-renamed` form.
    WindowRenamed {
        scope: WindowScope,
        window: WindowId,
        name: &'a [u8],
    },
    /// `%session-changed $session name`, sent to the client changing attachment.
    SessionChanged {
        session: SessionId,
        name: &'a [u8],
    },
    /// `%client-session-changed client $session name`, sent to attached observers.
    ClientSessionChanged {
        client_name: &'a [u8],
        session: SessionId,
        session_name: &'a [u8],
    },
    /// `%client-detached client`, identifying the client that detached.
    ClientDetached(&'a [u8]),
    /// `%session-renamed $session name`; the fixed C encoder includes the ID.
    SessionRenamed {
        session: SessionId,
        name: &'a [u8],
    },
    /// `%sessions-changed`, with no fields, after session creation or closure.
    SessionsChanged,
    /// `%session-window-changed $session @window`: the session's current window changed.
    SessionWindowChanged {
        session: SessionId,
        window: WindowId,
    },
    /// `%paste-buffer-changed name`, after creating or replacing a buffer.
    PasteBufferChanged(&'a [u8]),
    /// `%paste-buffer-deleted name`, after deleting a buffer.
    PasteBufferDeleted(&'a [u8]),
}

impl ControlNotification<'_> {
    /// Appends the `control-notify.c` wire fields without escaping names or
    /// adding a newline. `LayoutChanged` must already contain its full prefix.
    fn write_to(self, line: &mut ByteWriter) {
        // Step 1: select the wire shape; ID formatting and raw names must not add framing or escaping.
        match self {
            Self::PaneModeChanged(pane) => write!(line, "%pane-mode-changed {pane}"),
            Self::LayoutChanged(value) => {
                line.bytes(value);
            }
            Self::WindowPaneChanged {
                window,
                pane,
            } => write!(line, "%window-pane-changed {window} {pane}"),
            Self::WindowAdded {
                scope: WindowScope::Linked,
                window,
            } => write!(line, "%window-add {window}"),
            Self::WindowAdded {
                scope: WindowScope::Unlinked,
                window,
            } => write!(line, "%unlinked-window-add {window}"),
            Self::WindowClosed {
                scope: WindowScope::Linked,
                window,
            } => write!(line, "%window-close {window}"),
            Self::WindowClosed {
                scope: WindowScope::Unlinked,
                window,
            } => write!(line, "%unlinked-window-close {window}"),
            Self::WindowRenamed {
                scope,
                window,
                name,
            } => {
                match scope {
                    WindowScope::Linked => write!(line, "%window-renamed {window} "),
                    WindowScope::Unlinked => write!(line, "%unlinked-window-renamed {window} "),
                };
                line.bytes(name);
            }
            Self::SessionChanged {
                session,
                name,
            } => {
                write!(line, "%session-changed {session} ");
                line.bytes(name);
            }
            Self::ClientSessionChanged {
                client_name,
                session,
                session_name,
            } => {
                line.bytes(b"%client-session-changed ");
                line.bytes(client_name);
                write!(line, " {session} ");
                line.bytes(session_name);
            }
            Self::ClientDetached(name) => {
                Self::write_named(line, b"%client-detached ", name);
            }
            Self::SessionRenamed {
                session,
                name,
            } => {
                write!(line, "%session-renamed {session} ");
                line.bytes(name);
            }
            Self::SessionsChanged => {
                line.bytes(b"%sessions-changed");
            }
            Self::SessionWindowChanged {
                session,
                window,
            } => write!(line, "%session-window-changed {session} {window}"),
            Self::PasteBufferChanged(name) => {
                Self::write_named(line, b"%paste-buffer-changed ", name);
            }
            Self::PasteBufferDeleted(name) => {
                Self::write_named(line, b"%paste-buffer-deleted ", name);
            }
        }
    }

    /// Appends a name-only `control-notify.c` record; the prefix includes its separating space.
    /// Raw name bytes stay unescaped and the reply layer supplies C-string truncation and the final newline.
    fn write_named(line: &mut ByteWriter, prefix: &[u8], name: &[u8]) {
        line.bytes(prefix);
        line.bytes(name);
    }
}

/// Borrowed orchestration for one control client, composed of its protocol operations.
#[derive(Clone, Copy)]
pub struct ControlCtx<'a> {
    output: ControlOutputQueue<'a>,
    panes: ControlPaneOutput<'a>,
    replies: ControlReplies<'a>,
    subscriptions: ControlSubscriptions<'a>,
    transport: ControlTransport<'a>,
}

impl<'a> ControlCtx<'a> {
    /// Borrows the operations of a registered control client without owning its state.
    fn new(core: ControlBorrow<'a>, client: ClientKey) -> Self {
        Self {
            output: ControlOutputQueue::new(
                core.clients()
                    .clients(),
                core.store(),
                core.mux()
                    .mux(),
                core.mux()
                    .process(),
                client,
            ),
            panes: ControlPaneOutput::new(
                core.clients()
                    .clients(),
                core.store(),
                core.mux()
                    .mux(),
                core.mux()
                    .process(),
                client,
            ),
            replies: ControlReplies::new(
                core.clients()
                    .clients(),
                core.store(),
                client,
            ),
            subscriptions: ControlSubscriptions::new(core, client),
            transport: ControlTransport::new(core, client),
        }
    }

    /// Writes arbitrary command output without interpreting its bytes as framing.
    pub fn write_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.replies
            .write_fmt(build);
    }

    /// Writes a guard and releases deferred notifications after its outermost close.
    pub fn write_guard(&self, guard: ControlGuard, time: i64, number: u32, from_control: bool) {
        self.replies
            .write_guard(guard, time, number, from_control);
    }

    /// Writes a notification now or after the current command guard closes.
    pub fn notify_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.replies
            .notify_fmt(build);
    }

    /// Encodes a typed notification through this client's guard-aware reply stream.
    fn notify(&self, notification: ControlNotification<'_>) {
        self.replies
            .notify_fmt(|line| notification.write_to(line));
    }

    /// Queues newly produced pane bytes in protocol production order.
    pub fn write_output(&self, pane: PaneKey) {
        self.output
            .write_output(pane);
    }

    /// Enables output for an already tracked pane.
    pub fn set_pane_on(&self, pane: PaneKey) {
        self.panes
            .set_pane_on(pane);
    }

    /// Disables pane output and discards its pending blocks.
    pub fn set_pane_off(&self, pane: PaneKey) {
        self.panes
            .set_pane_off(pane);
    }

    /// Resumes a paused pane and reports its transition.
    pub fn continue_pane(&self, pane: PaneKey) {
        self.panes
            .continue_pane(pane);
    }

    /// Pauses pane output and reports its transition.
    pub fn pause_pane(&self, pane: PaneKey) {
        self.panes
            .pause_pane(pane);
    }

    /// Resets a tracked pane to the current buffer cursor.
    pub fn reset_pane(&self, pane: PaneKey) {
        self.panes
            .reset_pane(pane);
    }

    /// Snapshots the control cursor and whether this client blocks pane input.
    pub fn pane_offset(&self, pane: PaneId) -> PaneReadState {
        self.panes
            .pane_offset(pane)
    }

    /// Adds or replaces a subscription checked by this client's monitor.
    pub fn subscribe(&self, subscription: MonitorSubscription) {
        self.subscriptions
            .subscribe(subscription);
    }

    /// Removes a named subscription from this client's monitor.
    pub fn unsubscribe(&self, name: &[u8]) {
        self.subscriptions
            .unsubscribe(name);
    }

    /// Installs control endpoints from the identified descriptors.
    pub fn start(&self) {
        self.transport
            .start();
    }

    /// Enables reads after the initial command completes.
    pub fn ready(&self) {
        self.transport
            .ready();
    }

    /// Requests endpoint retirement without dropping pending control state early.
    pub fn stop(&self) {
        self.transport
            .stop();
    }
}

/// One control client's read position and whether it currently blocks pane input.
/// A copied `control_pane_offset()` result: `None` releases cursor retention,
/// independently of `blocked` (OFF can block reads with no retained cursor).
#[derive(Clone, Copy, Default)]
pub struct PaneReadState {
    pub offset: Option<PaneBufferOffset>,
    pub blocked: bool,
}

/// Tracked pane cursors and explicit pause/off transitions for one control client.
#[derive(Clone, Copy)]
struct ControlPaneOutput<'a> {
    clients: &'a ClientState,
    store: &'a ControlStore,
    mux: &'a MuxState,
    process: &'a ProcessState,
    client: ClientKey,
}

impl<'a> ControlPaneOutput<'a> {
    /// Borrows pane-output state without extending the client's lifetime.
    fn new(
        clients: &'a ClientState,
        store: &'a ControlStore,
        mux: &'a MuxState,
        process: &'a ProcessState,
        client: ClientKey,
    ) -> Self {
        Self {
            clients,
            store,
            mux,
            process,
            client,
        }
    }

    /// Runs a non-reentrant cursor mutation with the live pane's current
    /// offset. Returns `None` if pane, client or control state has disappeared.
    fn update_pane<R>(
        &self,
        pane: PaneKey,
        update: impl FnOnce(&mut ControlState, PaneId, PaneBufferOffset) -> R,
    ) -> Option<R> {
        let models = self
            .mux
            .registry()
            .borrow_mut();
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let pane = models.pane(pane)?;
        let pane_id = pane.id();
        let offset = {
            let processes = borrow_pane_process(self.process);
            processes
                .get(pane.model_key())
                .map(|record| {
                    *record
                        .io()
                        .output_offset()
                })
        }
        .unwrap_or(PaneBufferOffset::new(0));
        clients.client_mut(self.client)?;
        let mut state = self
            .store
            .state_mut(self.client)?;
        Some(update(&mut state, pane_id, offset))
    }

    /// Enables output for a pane already tracked by this control client.
    fn set_pane_on(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            let Some(control_pane) = state.pane_mut(pane_id) else {
                return;
            };
            control_pane.resume(ControlPaneFlags::OFF, offset);
        });
    }

    /// Disables output for a pane and discards its queued output.
    fn set_pane_off(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            state.ensure_pane(pane_id, offset);
            state.discard_pane_output(pane_id);
            let control_pane = state
                .pane_mut(pane_id)
                .expect("the control pane was just ensured");
            control_pane.turn_off(offset);
        });
    }

    /// Resumes an explicitly paused pane and reports the transition.
    /// Port of `control_continue_pane()`: catches both cursors up to the live
    /// buffer and emits `%continue %pane` once, outside any open command guard.
    fn continue_pane(&self, pane: PaneKey) {
        let resumed = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.pane_mut(pane_id)?;
                if !control_pane.resume(ControlPaneFlags::PAUSED, offset) {
                    return None;
                }
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = resumed else { return };
        ControlReplies::new(self.clients, self.store, self.client)
            .notify_fmt(|line| write!(line, "%continue {pane_id}"));
    }

    /// Pauses a pane, discards its queued output and reports the transition.
    /// Port of `control_pause_pane()`: emits `%pause %pane` only on the first
    /// transition; repeated pauses are silent and do not reset its cursors.
    fn pause_pane(&self, pane: PaneKey) {
        let paused = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.ensure_pane(pane_id, offset);
                if !control_pane.pause() {
                    return None;
                }
                state.discard_pane_output(pane_id);
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = paused else { return };
        ControlReplies::new(self.clients, self.store, self.client)
            .notify_fmt(|line| write!(line, "%pause {pane_id}"));
    }

    /// Resets a tracked pane to the pane buffer's current read position.
    fn reset_pane(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            if state
                .pane(pane_id)
                .is_none()
            {
                return;
            }
            state.discard_pane_output(pane_id);
            let control_pane = state
                .pane_mut(pane_id)
                .expect("the control pane was checked above");
            control_pane.reset_offset(offset);
        });
    }

    /// Snapshots one pane's control read cursor without exposing state-owned storage.
    /// Port of `control_pane_offset()`. Missing, paused or no-output clients
    /// return no cursor and no read block; OFF blocks reads without a cursor.
    /// Otherwise the write queue blocks at the inclusive 512-byte watermark.
    fn pane_offset(&self, pane: PaneId) -> PaneReadState {
        let (no_output, has_state, pane_state, client_pid, queue_bytes) = {
            let clients = borrow_clients(self.clients);
            let Some(client) = clients.client(self.client) else {
                return PaneReadState::default();
            };
            let state = self
                .store
                .state(self.client);
            let queue_bytes = state
                .as_deref()
                .map_or(0, ControlState::write_queue_bytes);
            let pane_state = state
                .as_deref()
                .and_then(|state| state.pane(pane))
                .map(|pane| (pane.offset(), pane.flags()));
            (
                client
                    .flags()
                    .intersects(ClientFlags::CONTROL_NO_OUTPUT),
                state.is_some(),
                pane_state,
                client
                    .pid()
                    .as_raw(),
                queue_bytes,
            )
        };

        let observe = |blocked, reason| {
            resource_probe::observe_control_decision(pane.get(), client_pid, queue_bytes, blocked, reason)
        };
        if no_output {
            observe(false, ControlDecisionReason::NoOutput);
            return PaneReadState::default();
        }
        if !has_state {
            return PaneReadState::default();
        }
        let Some((offset, flags)) = pane_state else {
            observe(false, ControlDecisionReason::MissingPane);
            return PaneReadState::default();
        };
        if flags.contains(ControlPaneFlags::PAUSED) {
            observe(false, ControlDecisionReason::Paused);
            return PaneReadState::default();
        }
        if flags.contains(ControlPaneFlags::OFF) {
            observe(true, ControlDecisionReason::PaneOff);
            return PaneReadState {
                offset: None,
                blocked: true,
            };
        }

        let queue_blocked = queue_bytes >= CONTROL_BUFFER_LOW;
        let reason = if queue_blocked {
            ControlDecisionReason::QueueThreshold
        } else {
            ControlDecisionReason::QueueBelowThreshold
        };
        observe(queue_blocked, reason);
        PaneReadState {
            offset: Some(offset),
            blocked: queue_blocked,
        }
    }
}

/// Subscription operations over one control client's monitor set.
#[derive(Clone, Copy)]
struct ControlSubscriptions<'a> {
    core: ControlBorrow<'a>,
    client: ClientKey,
}

impl<'a> ControlSubscriptions<'a> {
    /// Borrows the client's subscriptions without retaining its monitor.
    fn new(core: ControlBorrow<'a>, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Adds or replaces a monitor subscription for this control client.
    /// Port of `control_add_sub()`, requesting an initial value notification.
    /// A client without a monitor is ignored; the monitor owns periodic scans.
    pub(crate) fn subscribe(&self, subscription: MonitorSubscription) {
        let monitor = {
            let clients = borrow_clients(
                self.core
                    .clients()
                    .clients(),
            );
            let Some(state) = clients
                .client(self.client)
                .and_then(|_| {
                    self.core
                        .store()
                        .state(self.client)
                })
            else {
                return;
            };
            state.monitor()
        };
        if let Some(monitor) = monitor {
            MonitorRef::new(
                self.core
                    .monitors(),
                monitor,
            )
            .subscribe(
                &subscription.name,
                subscription.r#type,
                subscription.id,
                &subscription.format,
                MonitorNotifyFlags::INITIAL,
            );
        }
    }

    /// Removes a named monitor subscription from this control client.
    /// Port of `control_remove_sub()`; absent client/monitor state is a no-op.
    pub(crate) fn unsubscribe(&self, name: &[u8]) {
        let monitor = {
            let clients = borrow_clients(
                self.core
                    .clients()
                    .clients(),
            );
            let Some(state) = clients
                .client(self.client)
                .and_then(|_| {
                    self.core
                        .store()
                        .state(self.client)
                })
            else {
                return;
            };
            state.monitor()
        };
        if let Some(monitor) = monitor {
            MonitorRef::new(
                self.core
                    .monitors(),
                monitor,
            )
            .remove_subscription(name);
        }
    }
}

impl<'a> ControlClients<'a> {
    /// Borrows the control-client domain without owning or pinning clients.
    pub fn new(core: ControlBorrow<'a>) -> Self {
        Self {
            core,
        }
    }

    /// Borrows protocol operations for one client identity.
    pub fn context(&self, client: ClientKey) -> ControlCtx<'a> {
        ControlCtx::new(self.core, client)
    }

    /// Appends control notification sinks before schema hook sinks at server startup.
    pub fn build_events(&self) {
        let events = crate::events::Events::new(
            self.core
                .events()
                .dispatch(),
        );
        for name in [
            b"pane-mode-changed".as_slice(),
            b"window-layout-changed",
            b"window-pane-changed",
            b"window-unlinked",
            b"window-linked",
            b"window-renamed",
            b"client-session-changed",
            b"client-detached",
            b"session-renamed",
            b"session-created",
            b"session-closed",
            b"session-window-changed",
            b"paste-buffer-changed",
            b"paste-buffer-deleted",
        ] {
            events.add_sink(name, SinkKind::Control);
        }
    }

    /// Snapshots active client identities in their notification fan-out order.
    pub(super) fn active_keys(&self) -> Vec<ClientKey> {
        let clients = borrow_clients(
            self.core
                .clients()
                .clients(),
        );
        clients.client_keys()
    }

    /// Reports whether an active client can receive control notifications.
    pub(super) fn should_notify(&self, client: ClientKey) -> bool {
        let clients = borrow_clients(
            self.core
                .clients()
                .clients(),
        );
        clients
            .active_client(client)
            .is_some_and(|client| {
                client
                    .flags()
                    .contains(ClientFlags::CONTROL)
                    && !client
                        .flags()
                        .contains(ClientFlags::EXIT)
                    && self
                        .core
                        .store()
                        .contains(
                            client
                                .key()
                                .expect("active client has identity"),
                        )
            })
    }

    /// Advances deferred control output and EOF work for active clients in registry order.
    pub fn dispatch(&self) {
        for client in self.active_keys() {
            ControlTransport::new(self.core, client).dispatch();
        }
    }

    /// Fans out one notification to the active control sinks in registry order.
    fn notify_all(&self, notification: ControlNotification<'_>) {
        for client in self.active_keys() {
            if self.should_notify(client) {
                self.context(client)
                    .notify(notification);
            }
        }
    }

    /// Resolves both captured pane/window keys before emitting `control_window_pane_changed_cb()`'s record.
    /// Missing payload identities suppress the notification; separate registry reads preserve delivery-time lookup.
    fn notify_window_pane_changed(&self, data: &NotificationData) {
        let Some(window) = window_id(
            self.core
                .mux()
                .mux(),
            data,
            b"window",
        ) else {
            return;
        };
        let Some(pane) = pane_id(
            self.core
                .mux()
                .mux(),
            data,
            b"pane",
        ) else {
            return;
        };
        self.notify_all(ControlNotification::WindowPaneChanged {
            window,
            pane,
        });
    }

    /// Resolves the session/window pair for `control_session_window_changed_cb()` before fan-out.
    /// Incomplete payloads remain silent; payload pins keep storage alive through the two short lookups.
    fn notify_session_window_changed(&self, data: &NotificationData) {
        let Some(session) = session_id(
            self.core
                .mux()
                .mux(),
            data,
            b"session",
        ) else {
            return;
        };
        let Some(window) = window_id(
            self.core
                .mux()
                .mux(),
            data,
            b"window",
        ) else {
            return;
        };
        self.notify_all(ControlNotification::SessionWindowChanged {
            session,
            window,
        });
    }

    /// Expands a ready layout separately for each client linked to its window.
    /// Port of `control_window_layout_changed_cb()`. Emits
    /// `%layout-change @window layout visible-layout flags` only with a layout
    /// root and recipient winlink; format expansion runs outside registry borrows.
    pub(super) fn window_layout_changed(&self, window: WindowId) {
        let ready = {
            let registry = self
                .core
                .mux()
                .mux()
                .borrow_registry();
            let Some(window) = registry
                .window_key_by_id(window)
                .and_then(|key| registry.window(key))
            else {
                return;
            };
            !window
                .winlinks()
                .is_empty()
                && window
                    .layout_root()
                    .is_some()
        };
        if !ready {
            return;
        }
        for client in self.active_keys() {
            if !self.should_notify(client) {
                continue;
            }
            let Some(expanded) = expand_layout_change(self.core, client, window) else {
                continue;
            };
            self.context(client)
                .notify(ControlNotification::LayoutChanged(&expanded));
        }
    }

    /// Reports a removed link using each recipient's remaining window membership.
    pub(super) fn window_unlinked(&self, window: WindowId) {
        self.notify_window(window, |scope| ControlNotification::WindowClosed {
            scope,
            window,
        });
    }

    /// Reports a new link using each recipient's own window membership.
    pub(super) fn window_linked(&self, window: WindowId) {
        self.notify_window(window, |scope| ControlNotification::WindowAdded {
            scope,
            window,
        });
    }

    /// Reports the captured window name without consulting a later rename.
    pub(super) fn window_renamed(&self, window: WindowId, name: &[u8]) {
        self.notify_window(window, |scope| ControlNotification::WindowRenamed {
            scope,
            window,
            name,
        });
    }

    /// Selects linked/unlinked spelling for each eligible attached recipient.
    /// Unattached clients or an absent window are skipped; guard deferral is
    /// handled independently by each recipient's reply state.
    fn notify_window<'n>(&self, window: WindowId, build: impl Fn(WindowScope) -> ControlNotification<'n>) {
        for client in self.active_keys() {
            if !self.should_notify(client) {
                continue;
            }
            let Some(scope) = window_scope(
                self.core
                    .mux()
                    .mux(),
                self.core
                    .clients()
                    .clients(),
                client,
                window,
            ) else {
                continue;
            };
            self.context(client)
                .notify(build(scope));
        }
    }

    /// Distinguishes the changed client from attached observers of its current session.
    /// Port of `control_client_session_changed_cb()`: the changed client gets
    /// `%session-changed $session name`, others get
    /// `%client-session-changed client $session name`. Unattached sinks are skipped.
    pub(super) fn client_session_changed(&self, changed: ClientKey, changed_name: &[u8]) {
        let (session, session_name) = {
            let (models, clients) = borrow_models_and_clients(
                self.core
                    .mux()
                    .mux(),
                self.core
                    .clients()
                    .clients(),
            );
            let Some(session) = clients.client_session(&models, changed) else {
                return;
            };
            (session.id(), BString::from(session.name()))
        };
        for client in self.active_keys() {
            if !self.should_notify(client) {
                continue;
            }
            let unattached = {
                let (models, clients) = borrow_models_and_clients(
                    self.core
                        .mux()
                        .mux(),
                    self.core
                        .clients()
                        .clients(),
                );
                clients
                    .client_session(&models, client)
                    .is_none()
            };
            if unattached {
                continue;
            }
            let notification = if client == changed {
                ControlNotification::SessionChanged {
                    session,
                    name: &session_name,
                }
            } else {
                ControlNotification::ClientSessionChanged {
                    client_name: changed_name,
                    session,
                    session_name: &session_name,
                }
            };
            self.context(client)
                .notify(notification);
        }
    }

    /// Control clients: reply lines queued in blocks and notifications held
    /// back behind an open guard block. Neither has reached an endpoint yet,
    /// so neither is part of the endpoint family's backlog.
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: OwnerFamily = OwnerFamily::new("control");

    /// Counts reply and deferred-notification payload not yet handed to endpoints.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut ResourceCensus) {
        {
            let clients = borrow_clients(
                self.core
                    .clients()
                    .clients(),
            );
            // The owner walk includes detached clients retained by their endpoint close barrier.
            for client in clients.retained_clients() {
                // The store is keyed by client identity, so a client stored without one owns no protocol state.
                let Some(key) = client.key() else {
                    continue;
                };
                let Some(state) = self
                    .core
                    .store()
                    .state(key)
                else {
                    continue;
                };
                let (bytes, storage) = state.owned_payload();
                census.add_payload(bytes, storage);
            }
        }
        census.cover(Self::CENSUS_FAMILY);
    }
}

/// Resolves a payload-pinned pane's protocol ID; returns `None` for a missing
/// named key or registry entry. Payload pins keep storage alive during routing.
fn pane_id(mux: &MuxState, data: &NotificationData, name: &[u8]) -> Option<PaneId> {
    let key = data.pane_key(name)?;
    let registry = mux.borrow_registry();
    registry
        .pane(key)
        .map(|pane| pane.id())
}

/// Resolves a payload-pinned window ID, or `None` without the named live entry.
fn window_id(mux: &MuxState, data: &NotificationData, name: &[u8]) -> Option<WindowId> {
    let key = data.window_key(name)?;
    let registry = mux.borrow_registry();
    registry
        .window(key)
        .map(|window| window.id())
}

/// Resolves a payload-pinned session ID, or `None` without the named live entry.
fn session_id(mux: &MuxState, data: &NotificationData, name: &[u8]) -> Option<SessionId> {
    let key = data.session_key(name)?;
    let registry = mux.borrow_registry();
    registry
        .session(key)
        .map(|session| session.id())
}

/// Copies the pinned client's raw name for use after the registry borrow;
/// returns `None` without a named client key or retained client entry.
fn client_name(clients: &ClientState, data: &NotificationData, name: &[u8]) -> Option<BString> {
    let key = data.client_key(name)?;
    let clients = borrow_clients(clients);
    clients
        .client(key)
        .map(|client| BString::from(client.name()))
}

/// Routes pinned event values to the control-client fan-out operations.
/// Ports the event callbacks in `control-notify.c`. Incomplete payloads and
/// unrelated events emit nothing; renames use the captured `new_name`, while
/// window scope and attachment are resolved at delivery. Replies own the bytes
/// before the payload is released and defer notifications across command guards.
pub fn control_notification(core: ControlBorrow<'_>, notification: &Notification) {
    // Step 1: borrow routing operations while the event payload still pins its referenced objects.
    let clients = ControlClients::new(core);
    let client_pack = core.clients();
    let mux = core
        .mux()
        .mux();
    // Step 2: resolve only this event's fields, then deliver synchronously so attachment and ordering stay current.
    // Paired `let … else` reads are evaluated left to right, as the former sequential reads were.
    match notification {
        Notification::PaneModeChanged(data) => {
            if let Some(pane) = pane_id(mux, data, b"pane") {
                clients.notify_all(ControlNotification::PaneModeChanged(pane));
            }
        }
        Notification::WindowLayoutChanged(data) => {
            if let Some(window) = window_id(mux, data, b"window") {
                clients.window_layout_changed(window);
            }
        }
        Notification::WindowPaneChanged(data) => {
            clients.notify_window_pane_changed(data);
        }
        Notification::WindowUnlinked(data) => {
            if let Some(window) = window_id(mux, data, b"window") {
                clients.window_unlinked(window);
            }
        }
        Notification::WindowLinked(data) => {
            if let Some(window) = window_id(mux, data, b"window") {
                clients.window_linked(window);
            }
        }
        Notification::WindowRenamed(data) => {
            let (Some(window), Some(name)) = (window_id(mux, data, b"window"), data.get(b"new_name")) else {
                return;
            };
            clients.window_renamed(window, name);
        }
        Notification::ClientSessionChanged(data) => {
            let Some(changed) = data.client_key(b"client") else {
                return;
            };
            let Some(name) = client_name(client_pack.clients(), data, b"client") else {
                return;
            };
            clients.client_session_changed(changed, &name);
        }
        Notification::ClientDetached(data) => {
            if let Some(name) = client_name(client_pack.clients(), data, b"client") {
                clients.notify_all(ControlNotification::ClientDetached(&name));
            }
        }
        Notification::SessionRenamed(data) => {
            let (Some(session), Some(name)) = (session_id(mux, data, b"session"), data.get(b"new_name")) else {
                return;
            };
            clients.notify_all(ControlNotification::SessionRenamed {
                session,
                name,
            });
        }
        Notification::SessionCreated(_) | Notification::SessionClosed(_) => {
            clients.notify_all(ControlNotification::SessionsChanged);
        }
        Notification::SessionWindowChanged(data) => {
            clients.notify_session_window_changed(data);
        }
        Notification::PasteBufferChanged(data) => {
            if let Some(name) = data.get(b"paste_buffer") {
                clients.notify_all(ControlNotification::PasteBufferChanged(name));
            }
        }
        Notification::PasteBufferDeleted(data) => {
            if let Some(name) = data.get(b"paste_buffer") {
                clients.notify_all(ControlNotification::PasteBufferDeleted(name));
            }
        }
        _ => {}
    }
}

/// Resolves the recipient's session membership at delivery time; returns
/// `None` without an attached session or registered window.
fn window_scope(
    mux: &MuxState,
    clients: &ClientState,
    client: ClientKey,
    window: WindowId,
) -> Option<WindowScope> {
    let (models, clients) = borrow_models_and_clients(mux, clients);
    let session = clients.client_session(&models, client)?;
    let window = models.window_key_by_id(window)?;
    let linked = session
        .windows()
        .values()
        .any(|winlink| {
            models
                .winlink(*winlink)
                .is_some_and(|winlink| winlink.window_key() == Some(window))
        });
    Some(if linked {
        WindowScope::Linked
    } else {
        WindowScope::Unlinked
    })
}

/// Builds the `%layout-change` line in the recipient's format context, using
/// its session winlink and layout-format flags. Returns `None` when membership
/// is absent. Only keys leave the lookup because expansion can re-enter it.
fn expand_layout_change(core: ControlBorrow<'_>, client: ClientKey, window: WindowId) -> Option<BString> {
    let (session, winlink) = {
        let (models, clients) = borrow_models_and_clients(
            core.mux()
                .mux(),
            core.clients()
                .clients(),
        );
        let client = clients.active_client(client)?;
        let session = clients.client_session(&models, client.key()?)?;
        let window = models.window_key_by_id(window)?;
        let winlink = session
            .windows()
            .values()
            .find_map(|key| {
                let winlink = models.winlink(*key)?;
                (winlink.window_key() == Some(window)).then_some(winlink)
            })?;
        (session.key(), winlink.key())
    };
    let mut tree = FormatTree::new_for_keys(
        core.formats(),
        FormatContext::Jobs,
        Some(client),
        None,
        FormatTag::None,
        FormatFlags::empty(),
    );
    tree.defaults_by_key(Some(client), session, winlink, None);
    Some(
        tree.expand(
            b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
        ),
    )
}

#[cfg(test)]
mod tests {
    mod control_notification {
        use super::super::{ControlNotification, PaneId, SessionId, WindowId, WindowScope};
        use crate::kernel::error::bytes::build_bytes;

        fn line(notification: ControlNotification<'_>) -> Vec<u8> {
            build_bytes(|line| notification.write_to(line))
        }

        mod appending {
            use super::{ControlNotification, SessionId, build_bytes};

            /// Given an existing line, when raw and formatted notifications append, then no bytes or framing are added.
            #[test]
            fn empty_names_and_raw_layout_bytes_preserve_the_existing_prefix() {
                // Given / When
                let bytes = build_bytes(|line| {
                    line.bytes(b"prefix\xff");
                    ControlNotification::LayoutChanged(b"layout\xfe").write_to(line);
                    ControlNotification::SessionChanged {
                        session: SessionId::new(0),
                        name: b"",
                    }
                    .write_to(line);
                    ControlNotification::PasteBufferDeleted(b"").write_to(line);
                });

                // Then
                assert_eq!(bytes, b"prefix\xfflayout\xfe%session-changed $0 %paste-buffer-deleted ");
            }
        }

        #[test]
        fn notification_lines_match_the_control_protocol_byte_for_byte() {
            let pane = PaneId::new(7);
            let window = WindowId::new(8);
            let session = SessionId::new(9);
            let cases = [
                (ControlNotification::PaneModeChanged(pane), b"%pane-mode-changed %7".as_slice()),
                (
                    ControlNotification::LayoutChanged(b"%layout-change @8 tiled tiled *"),
                    b"%layout-change @8 tiled tiled *".as_slice(),
                ),
                (
                    ControlNotification::WindowPaneChanged {
                        window,
                        pane,
                    },
                    b"%window-pane-changed @8 %7".as_slice(),
                ),
                (
                    ControlNotification::WindowAdded {
                        scope: WindowScope::Linked,
                        window,
                    },
                    b"%window-add @8".as_slice(),
                ),
                (
                    ControlNotification::WindowAdded {
                        scope: WindowScope::Unlinked,
                        window,
                    },
                    b"%unlinked-window-add @8".as_slice(),
                ),
                (
                    ControlNotification::WindowClosed {
                        scope: WindowScope::Linked,
                        window,
                    },
                    b"%window-close @8".as_slice(),
                ),
                (
                    ControlNotification::WindowClosed {
                        scope: WindowScope::Unlinked,
                        window,
                    },
                    b"%unlinked-window-close @8".as_slice(),
                ),
                (
                    ControlNotification::WindowRenamed {
                        scope: WindowScope::Linked,
                        window,
                        name: b"name-\xff",
                    },
                    b"%window-renamed @8 name-\xff".as_slice(),
                ),
                (
                    ControlNotification::WindowRenamed {
                        scope: WindowScope::Unlinked,
                        window,
                        name: b"name-\xff",
                    },
                    b"%unlinked-window-renamed @8 name-\xff".as_slice(),
                ),
                (
                    ControlNotification::SessionChanged {
                        session,
                        name: b"session-\xfe",
                    },
                    b"%session-changed $9 session-\xfe".as_slice(),
                ),
                (
                    ControlNotification::ClientSessionChanged {
                        client_name: b"/dev/pts/1",
                        session,
                        session_name: b"session-\xfe",
                    },
                    b"%client-session-changed /dev/pts/1 $9 session-\xfe".as_slice(),
                ),
                (ControlNotification::ClientDetached(b"/dev/pts/1"), b"%client-detached /dev/pts/1".as_slice()),
                (
                    ControlNotification::SessionRenamed {
                        session,
                        name: b"session-\xfe",
                    },
                    b"%session-renamed $9 session-\xfe".as_slice(),
                ),
                (ControlNotification::SessionsChanged, b"%sessions-changed".as_slice()),
                (
                    ControlNotification::SessionWindowChanged {
                        session,
                        window,
                    },
                    b"%session-window-changed $9 @8".as_slice(),
                ),
                (
                    ControlNotification::PasteBufferChanged(b"buffer-\xfd"),
                    b"%paste-buffer-changed buffer-\xfd".as_slice(),
                ),
                (
                    ControlNotification::PasteBufferDeleted(b"buffer-\xfd"),
                    b"%paste-buffer-deleted buffer-\xfd".as_slice(),
                ),
            ];

            for (notification, expected) in cases {
                assert_eq!(line(notification), expected);
            }
        }
    }

    mod control_pane_output {
        use super::super::{ControlPaneOutput, PaneId};
        use crate::mux::window::Pane;

        mod cursor_transitions {
            use super::{ControlPaneOutput, Pane, PaneId};
            use crate::process::PaneProcessRecord;

            /// Given a paused pane whose output advances, when continued, then the cursor catches up only once.
            #[test]
            fn continuing_copies_the_live_cursor_and_notifies_once() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let client = crate::control::test_support::queued_client(&core);
                let pane_id = PaneId::new(7);
                let mux = core.mux_borrow();
                let key = mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = Pane::empty();
                    let mut record = PaneProcessRecord::default();
                    record
                        .io_mut()
                        .output_offset_mut()
                        .set_used(10);
                    let key = registry.insert_pane(pane);
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .bind(pane_id, key);
                    processes
                        .register(key, record)
                        .unwrap();
                    key
                });
                let output = ControlPaneOutput::new(
                    core.client_borrow()
                        .clients(),
                    core.control_borrow()
                        .store(),
                    mux.mux(),
                    mux.process(),
                    client,
                );
                output.pause_pane(key);
                mux.with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .output_offset_mut()
                        .set_used(24)
                });

                // When
                output.continue_pane(key);
                output.continue_pane(key);

                // Then
                let cursor = output.pane_offset(pane_id);
                assert_eq!(
                    cursor
                        .offset
                        .unwrap()
                        .used(),
                    24,
                    "continued cursor"
                );
                assert!(!cursor.blocked, "continued pane is still blocked");
                assert_eq!(
                    crate::control::test_support::replies(&core, client),
                    [b"%pause %7".to_vec(), b"%continue %7".to_vec()],
                    "transition notifications"
                );
            }
        }
    }

    mod control_subscriptions {
        use super::super::MonitorSubscription;
        use crate::app::core::CoreState;
        use crate::client::test_support::register_test_client;
        use crate::control::ControlGuard;
        use crate::control::control_state::ControlBlockKind;
        use crate::control::control_subscriptions::control_sub_change;
        use crate::control::test_support::replies;
        use crate::control::transport::ControlLifecycle;
        use crate::control::{ControlClients, ControlState};
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::events::monitor::{MonitorNotifyFlags, MonitorRef, MonitorTargetKind, monitor_create_client};
        use crate::kernel::model_key::{ClientKey, SessionKey};
        use crate::mux::session::fixtures::register_session;
        use bstr::BString;
        use std::time::Duration;
        use tokio::time::Instant;

        fn subscribing_client(core: &CoreState) -> ClientKey {
            let key = register_test_client(core, b"control-subs");
            let store = core
                .control_borrow()
                .store();
            store.install(key, ControlState::new());
            let monitor = monitor_create_client(
                core.monitor_borrow()
                    .monitors(),
                core.mux_borrow()
                    .deadlines(),
                key,
            );
            store
                .state_mut(key)
                .expect("subscription test client lost its control state")
                .install_monitor(monitor);
            key
        }

        fn subscription_session(core: &CoreState, client: ClientKey) -> SessionKey {
            crate::command::test_support::initialize_options(core);
            let session = register_session(core, 42, b"subscription-session", 0);
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    assert_eq!(models.index_session(session), None);
                    let record = clients
                        .client_mut(client)
                        .unwrap();
                    record.set_session(models.session(session));
                    let store = core
                        .control_borrow()
                        .store();
                    store
                        .state_mut(client)
                        .unwrap()
                        .append_block(ControlBlockKind::Output {
                            remaining: 1,
                        });
                });
            session
        }

        fn scan_subscriptions(core: &CoreState) {
            let cutoff = core.deadline_revision_cutoff();
            let due = core
                .pop_due(Instant::now() + Duration::from_secs(2), cutoff)
                .expect("subscription deadline");
            crate::server::monitor_reports::handle_deadline(core.server_borrow(), due);
        }

        /// Real monitor reports preserve raw bytes and unknown targets outside either command closing guard.
        #[test]
        fn monitor_changes_wait_for_the_guard_and_preserve_raw_unknown_fields() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let client = subscribing_client(&core);
                subscription_session(&core, client);
                let control = ControlClients::new(core.control_borrow()).context(client);
                for (name, value) in [(b"a\xff", b"first\xfe".as_slice()), (b"z\xff", b"last\x80".as_slice())] {
                    control.subscribe(MonitorSubscription {
                        name: BString::from(name.as_slice()),
                        format: BString::from(value),
                        r#type: MonitorTargetKind::MONITOR_SESSION,
                        id: -1,
                    });
                }

                control.write_guard(ControlGuard::Begin, 10, 2, true);
                scan_subscriptions(&core);
                assert_eq!(replies(&core, client), [b"%begin 10 2 1".to_vec()]);
                control.write_guard(closing, 10, 2, true);
                let end = match closing {
                    ControlGuard::End => b"%end 10 2 1".as_slice(),
                    ControlGuard::Error => b"%error 10 2 1".as_slice(),
                    ControlGuard::Begin => unreachable!(),
                };
                assert_eq!(
                    replies(&core, client),
                    [
                        b"%begin 10 2 1".to_vec(),
                        end.to_vec(),
                        b"%subscription-changed a\xff $42 - - - : first\xfe".to_vec(),
                        b"%subscription-changed z\xff $42 - - - : last\x80".to_vec(),
                    ]
                );
                control.stop();
            }
        }

        /// A report already created by the monitor must recheck owners before producing a reply.
        #[test]
        fn monitor_changes_suppress_missing_client_or_session_storage() {
            for remove_client in [false, true] {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let client = subscribing_client(&core);
                let session = subscription_session(&core, client);
                let controls = core.control_borrow();
                let store = controls.store();
                let inputs = core.client_borrow();
                let mux = core.mux_borrow();
                let monitor = monitor_create_client(
                    core.monitor_borrow()
                        .monitors(),
                    mux.deadlines(),
                    client,
                );
                let monitor = MonitorRef::new(core.monitor_borrow(), monitor);
                monitor.subscribe(
                    b"missing",
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"raw\xff",
                    MonitorNotifyFlags::INITIAL,
                );

                let now = core
                    .turn_clock()
                    .now();
                let mut scan = monitor.reports(now);
                let change = scan
                    .next()
                    .expect("the real monitor produces a report");
                if remove_client {
                    let owner = inputs.with_clients_mut(|clients| {
                        assert!(clients.detach_client(client));
                        clients
                            .unpin_client(client)
                            .unwrap();
                        clients
                            .remove_client(client)
                            .unwrap()
                    });
                    control_sub_change(mux.mux(), inputs.clients(), store, &change);
                    let state = store
                        .take(client)
                        .unwrap();
                    assert_eq!(
                        state
                            .reply_blocks()
                            .flatten()
                            .count(),
                        0
                    );
                    drop(state);
                    drop(owner);
                } else {
                    let owner = inputs.with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .set_session(None);
                        models.detach_session_indices(session);
                        models
                            .remove_session(session)
                            .unwrap()
                    });
                    control_sub_change(mux.mux(), inputs.clients(), store, &change);
                    assert!(replies(&core, client).is_empty());
                    drop(owner);
                }
                assert!(
                    scan.next()
                        .is_none()
                );

                assert_eq!(monitor.fire_count(b"missing"), 1, "the real report callback must run");
                monitor.remove();
                ControlClients::new(controls)
                    .context(client)
                    .stop();
            }
        }

        mod timing {
            use super::{
                BString, ControlClients, CoreState, DeadlineKind, DeadlineOwner, MonitorSubscription,
                MonitorTargetKind, subscribing_client,
            };

            /// Given a subscribed client, when its final named subscription is removed, then its periodic scan is canceled.
            #[test]
            fn removing_the_last_subscription_cancels_the_scan() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor runtime");
                let _entered = runtime.enter();
                let core = Box::new(CoreState::new());
                let client = subscribing_client(&core);
                let controls = core.control_borrow();
                let store = controls.store();
                let monitor = {
                    let state = store
                        .state(client)
                        .unwrap();
                    state
                        .monitor()
                        .unwrap()
                };
                ControlClients::new(controls)
                    .context(client)
                    .subscribe(MonitorSubscription {
                        name: BString::from(b"@value"),
                        format: BString::from(b"value\xff"),
                        r#type: MonitorTargetKind::MONITOR_SESSION,
                        id: -1,
                    });
                assert!(
                    core.mux_borrow()
                        .deadlines()
                        .is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions)
                );

                // When
                ControlClients::new(controls)
                    .context(client)
                    .unsubscribe(b"@value");

                // Then
                assert!(
                    !core
                        .mux_borrow()
                        .deadlines()
                        .is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions)
                );
                ControlClients::new(controls)
                    .context(client)
                    .stop();
            }
        }

        #[test]
        fn control_stop_destroys_the_subscription_set_and_leaves_finalize_nothing() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("control subscription runtime");
            let core = Box::new(CoreState::new());
            let client = subscribing_client(&core);
            let controls = core.control_borrow();
            let store = controls.store();
            let key = store
                .state(client)
                .and_then(|state| state.monitor())
                .expect("the client was given a subscription set");
            let armed = || {
                core.mux_borrow()
                    .deadlines()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            };

            {
                let _entered = runtime.enter();
                ControlClients::new(controls)
                    .context(client)
                    .subscribe(MonitorSubscription {
                        name: BString::from(b"@live"),
                        format: BString::from(b"#{session_name}"),
                        r#type: MonitorTargetKind::MONITOR_SESSION,
                        id: -1,
                    });
            }
            assert!(armed(), "a subscribed set arms its own check");
            ControlClients::new(controls)
                .context(client)
                .stop();

            core.client_borrow()
                .with_clients(|clients| {
                    let state = clients
                        .client(client)
                        .and_then(|_| store.state(client))
                        .expect("stopping control removed the control state");
                    assert!(
                        state
                            .monitor()
                            .is_none()
                    );
                    assert_eq!(
                        state
                            .transport()
                            .lifecycle(),
                        ControlLifecycle::CloseUnopened
                    );
                });
            assert!(!armed());

            let state = store
                .take(client)
                .expect("subscription test client lost its control state");
            drop(state);
            let owner = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(client));
                    clients
                        .unpin_client(client)
                        .expect("failed to unpin subscription test client");
                    clients
                        .remove_client(client)
                        .expect("failed to remove subscription test client")
                });
            drop(owner);
        }
    }

    use super::{ClientFlags, ControlClients};
    use crate::app::core::test_support::test_core;
    use crate::client::test_support::register_test_client_with_flags;
    use crate::control::ControlState;

    mod notification_eligibility {
        use super::{ClientFlags, ControlClients, ControlState, register_test_client_with_flags, test_core};

        /// Given control clients with missing state, exit requests or detachment, when selected, then only a live sink qualifies.
        #[test]
        fn notifications_require_active_control_state_without_exit() {
            // Given
            let core = test_core();
            let clients = ControlClients::new(core.control_borrow());
            for flags in [ClientFlags::empty(), ClientFlags::CONTROL, ClientFlags::CONTROL | ClientFlags::EXIT] {
                let key = register_test_client_with_flags(&core, b"notify-\xff", flags);
                assert!(!clients.should_notify(key), "client without state: {flags:?}");
                core.control_borrow()
                    .store()
                    .install(key, ControlState::new());

                // When / Then
                assert_eq!(clients.should_notify(key), flags == ClientFlags::CONTROL, "flags {flags:?}");
                core.client_borrow()
                    .with_clients_mut(|clients| assert!(clients.detach_client(key)));
                assert!(!clients.should_notify(key), "detached client qualified: {flags:?}");
            }
        }
    }

    mod notifications {
        use super::super::{Notification, NotificationData};
        use crate::app::core::CoreState;
        use crate::app::core::test_support::test_core;
        use crate::client::test_support::register_test_client_with_flags_and_session;
        use crate::control::ControlGuard;
        use crate::control::control_state::ControlBlockKind;
        use crate::control::test_support::replies;
        use crate::control::{ControlClients, ControlState};
        use crate::events::Events;
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
        use crate::mux::session::fixtures::register_session;

        /// A client whose notifications stay observable in its ordinary reply queue.
        fn client(core: &CoreState, flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
            let key = register_test_client_with_flags_and_session(core, b"client-\xff", flags, session);
            let mut state = ControlState::new();
            state.append_block(ControlBlockKind::Output {
                remaining: 1,
            });
            core.control_borrow()
                .store()
                .install(key, state);
            key
        }

        /// A linked one-pane window built with production registry membership operations.
        fn linked_pane(core: &CoreState, session: SessionKey) -> (WindowKey, PaneKey) {
            crate::command::test_support::initialize_options(core);
            let pane = crate::mux::window::test_support::pane(
                core,
                Size {
                    width: 10,
                    height: 5,
                },
            );
            let window = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    let link = crate::mux::window::WinLinksMut::new(registry)
                        .add_winlink(session, 0)
                        .unwrap();
                    registry
                        .winlink_mut(link)
                        .unwrap()
                        .link_window(window);
                    registry
                        .window_mut(window)
                        .unwrap()
                        .add_winlink_key(link);
                    registry
                        .retain_window_link(window)
                        .unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    window
                });
            (window, pane)
        }

        /// OSC 52 eviction in one batch keeps the production control order (C `paste.c:150` fires the deleted
        /// event, `control-notify.c:349` is its only production sink: it is not a hook name in `options-table.c`).
        #[test]
        fn same_batch_clipboard_eviction_preserves_control_output() {
            use crate::app::driver::{RoleDriver, run_role};
            use crate::control::transport::ControlOutput;
            use crate::runtime::NativeEndpoint;
            use std::io::{Read, Seek};

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                crate::config::test_support::install_non_command_defaults(&core);
                let session = register_session(&core, 7, b"clipboard", 1);
                mux.with_registry_mut(|registry| assert_eq!(registry.index_session(session), None));
                let server = core.server_borrow();
                let window = crate::server::window_lifecycle::create_window(server, 20, 5, 0, 0);
                let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
                crate::server::layout_fix::init(server, window, pane);
                let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
                mux.with_registry_mut(|registry| registry.session_mut(session).unwrap().set_current_key(Some(link)));
                let globals = mux.globals();
                globals.global_options().borrow_mut().set_number(b"set-clipboard", 2);
                globals.global_options().borrow_mut().set_number(b"buffer-limit", 1);
                crate::emulator::test_support::input::refresh_settings(&core);
                let parser = server.with_input(None, |input| crate::emulator::input::InputParserHandle::new(
                    input, crate::emulator::input::InputOwner::Pane(pane),
                ));
                mux.with_registry_and_screens_mut(|_, screens| {
                    assert!(screens.get_mut(pane).unwrap().install_input_parser(parser).is_none());
                });
                let events = core.events_borrow();
                Events::new(events.dispatch()).build_hooks();
                let controls = core.control_borrow();
                ControlClients::new(controls).build_events();

                let client = register_test_client_with_flags_and_session(
                    &core, b"clipboard-control", ClientFlags::CONTROL, Some(session),
                );
                let path = crate::test_support::repo_root()
                    .join(format!("_ref/tmp/clipboard-control-{}.log", std::process::id()));
                let mut transcript = std::fs::OpenOptions::new()
                    .create_new(true).read(true).write(true).open(&path).unwrap();
                std::fs::remove_file(path).unwrap();
                let mut control = ControlState::new();
                control.install_endpoints(None, ControlOutput::from_descriptor(
                    transcript.try_clone().unwrap().into(),
                ));
                controls.store().install(client, control);
                let mut driver = RoleDriver::start(owner).unwrap();

                // The endpoint path admits the pane's entire output before parsing that same batch.
                let bytes = b"\x1b]52;c;b2xk\x1b\\\x1b]52;c;bmV3\x1b\\";
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let mut endpoint = NativeEndpoint::create(socket.into(), false, false);
                endpoint.restore_ingress(bytes.to_vec());
                let source = {
                    let mut io = driver.io_context();
                    let (resources, ready) = io.io().resources_and_endpoint_ready();
                    endpoint.open(resources, ready);
                    endpoint.source().unwrap()
                };
                let (pipe, _pipe_peer) = std::os::unix::net::UnixStream::pair().unwrap();
                mux.with_pane_process_mut(pane, |record| {
                    record.io_mut().install_endpoint(endpoint);
                    record.io_mut().start_pipe(NativeEndpoint::create(pipe.into(), false, false));
                }).unwrap();
                let sink = Events::new(events.dispatch()).add_sink(b"pane-activity", crate::events::probe::sink(move |context| {
let mux = context.server().mux();
                    assert_eq!(mux.with_pane_process(pane, |record| record.io().pipe_queue()), Some(bytes.len()));
                }));
                crate::server::window_pane_endpoint_event(server, pane, source, &crate::runtime::EndpointEvent::Output);
                Events::new(events.dispatch()).remove_sink(sink);
                ControlClients::new(controls).dispatch();

                transcript.rewind().unwrap();
                let mut output = Vec::new();
                transcript.read_to_end(&mut output).unwrap();
                let id = mux.with_registry(|registry| registry.pane(pane).unwrap().id());
                let expected = format!("%output {id} \\033]52;c;b2xk\\033\\134\\033]52;c;bmV3\\033\\134\n\
                    %paste-buffer-changed buffer0\n%paste-buffer-deleted buffer0\n%paste-buffer-changed buffer1\n");
                assert_eq!(output, expected.as_bytes());
                let remaining = core.format_borrow().buffers().buffers();
                assert_eq!(remaining.len(), 1);
                assert_eq!(remaining[0].name(), b"buffer1");
                assert_eq!(remaining[0].data(), b"new");
                let parser = mux.with_registry_and_screens_mut(|_, screens| {
                    screens.get_mut(pane).unwrap().take_input_parser().unwrap()
                });
                server.with_input(None, |input| parser.release(input));
                driver.shutdown().await.unwrap();
            }).unwrap();
        }

        /// A terminal reply with get-clipboard=both preserves capture, ordinary query storage and wire order.
        #[test]
        fn clipboard_reply_capture_preserves_buffers_control_order_and_pane_bytes() {
            use crate::emulator::test_support::input::PaneFixture;
            use crate::runtime::flow::TransportProgress;
            use crate::runtime::test_support;
            use crate::tty::TtyFlags;
            use std::rc::Rc;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let inputs = core.client_borrow();
            let terminal = inputs.with_clients(|clients| clients.client_keys()[0]);
            let observer = client(core, ClientFlags::CONTROL, None);
            ControlClients::new(core.control_borrow()).build_events();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"buffer-limit", 1);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"get-clipboard", 3);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"set-clipboard", 2);
            crate::emulator::test_support::input::refresh_settings(core);
            inputs.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(terminal)
                    .unwrap()
                    .tty_mut();
                tty.insert_flags(TtyFlags::STARTED);
                tty.term_mut()
                    .apply(b"Ms=M%p1%s;%p2%s;", false);
                tty.native_mut()
                    .register(
                        test_support::resource_epoch(test_support::resource(1), test_support::INITIAL_EPOCH),
                        Rc::new(TransportProgress::default()),
                    );
            });
            core.server_borrow()
                .buffer_use_case()
                .add(None, b"old".to_vec());

            // Replies queued behind the request must not overtake its captured binary clipboard.
            fixture.parse(b"\x1b[5n\x1b]52;c;?\x07\x1b[5n");
            crate::server::client_terminal::clipboard_query(core.server_borrow(), terminal);
            inputs.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(terminal)
                    .unwrap();
                assert_eq!(
                    client
                        .input_requests()
                        .len(),
                    1
                );
                let tty = client.tty_mut();
                assert!(
                    tty.flags()
                        .contains(TtyFlags::OSC52_QUERY)
                );
                tty.feed_input(b"\x1b]52;c;AP8=\x07");
            });
            assert!(crate::app::test_support::terminal_input_next(core, terminal));

            assert_eq!(fixture.replies(), b"\x1b[0n\x1b]52;c;AP8=\x07\x1b[0n");
            let buffers = core
                .format_borrow()
                .buffers()
                .buffers();
            assert_eq!(buffers.len(), 1);
            assert_eq!(buffers[0].name(), b"buffer2");
            assert_eq!(buffers[0].data(), b"\0\xff");
            assert_eq!(
                replies(core, observer),
                [
                    b"%paste-buffer-changed buffer0".to_vec(),
                    b"%paste-buffer-deleted buffer0".to_vec(),
                    b"%paste-buffer-changed buffer1".to_vec(),
                    b"%paste-buffer-deleted buffer1".to_vec(),
                    b"%paste-buffer-changed buffer2".to_vec(),
                ]
            );
            inputs.with_clients(|clients| {
                let client = clients
                    .client(terminal)
                    .unwrap();
                assert!(
                    client
                        .input_requests()
                        .is_empty()
                );
                assert!(
                    !client
                        .tty()
                        .flags()
                        .contains(TtyFlags::OSC52_QUERY)
                );
                assert!(
                    client
                        .tty()
                        .input()
                        .is_empty()
                );
            });
        }

        mod fan_out {
            use super::{
                ClientFlags, ControlClients, ControlGuard, Notification, NotificationData, client, replies,
                test_core,
            };

            /// Given eligible, exiting, ordinary and detached clients, when events arrive, then only eligible sinks receive raw bytes in order.
            #[test]
            fn only_active_control_clients_receive_notifications_in_order() {
                // Given
                let core = test_core();
                ControlClients::new(core.control_borrow()).build_events();
                let eligible = client(&core, ClientFlags::CONTROL, None);
                let ordinary = client(&core, ClientFlags::empty(), None);
                let exiting = client(&core, ClientFlags::CONTROL | ClientFlags::EXIT, None);
                let detached = client(&core, ClientFlags::CONTROL, None);
                core.client_borrow()
                    .with_clients_mut(|clients| assert!(clients.detach_client(detached)));

                // When
                let mut changed = NotificationData::new();
                changed.set(b"paste_buffer", b"buffer-\xff");
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::PasteBufferChanged(changed),
                );
                let mut deleted = NotificationData::new();
                deleted.set(b"paste_buffer", b"buffer-\xfe");
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::PasteBufferDeleted(deleted),
                );
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::SessionCreated(NotificationData::new()),
                );
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::SessionClosed(NotificationData::new()),
                );

                // Then
                assert_eq!(
                    replies(&core, eligible),
                    [
                        b"%paste-buffer-changed buffer-\xff".to_vec(),
                        b"%paste-buffer-deleted buffer-\xfe".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%sessions-changed".to_vec(),
                    ]
                );
                for key in [ordinary, exiting, detached] {
                    assert!(replies(&core, key).is_empty(), "ineligible client {key:?} received a notification");
                }
            }

            /// Given a command guard, when routed notifications arrive, then the end precedes their original event order.
            #[test]
            fn routed_notifications_wait_for_the_guard_to_close() {
                // Given
                let core = test_core();
                ControlClients::new(core.control_borrow()).build_events();
                let key = client(&core, ClientFlags::CONTROL, None);
                let control = ControlClients::new(core.control_borrow()).context(key);
                control.write_guard(ControlGuard::Begin, 10, 2, true);

                // When
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::SessionCreated(NotificationData::new()),
                );
                let mut data = NotificationData::new();
                data.set(b"paste_buffer", b"raw-\xff");
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::PasteBufferDeleted(data),
                );
                control.write_guard(ControlGuard::End, 10, 2, true);

                // Then
                assert_eq!(
                    replies(&core, key),
                    [
                        b"%begin 10 2 1".to_vec(),
                        b"%end 10 2 1".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%paste-buffer-deleted raw-\xff".to_vec(),
                    ]
                );
            }

            /// Given incomplete payloads, when every routed event is published, then no partial notification is emitted.
            #[test]
            fn incomplete_payloads_emit_nothing() {
                // Given
                let core = test_core();
                ControlClients::new(core.control_borrow()).build_events();
                let key = client(&core, ClientFlags::CONTROL, None);

                // When
                for event in [
                    Notification::PaneModeChanged(NotificationData::new()),
                    Notification::WindowLayoutChanged(NotificationData::new()),
                    Notification::WindowPaneChanged(NotificationData::new()),
                    Notification::WindowLinked(NotificationData::new()),
                    Notification::WindowUnlinked(NotificationData::new()),
                    Notification::WindowRenamed(NotificationData::new()),
                    Notification::ClientSessionChanged(NotificationData::new()),
                    Notification::ClientDetached(NotificationData::new()),
                    Notification::SessionRenamed(NotificationData::new()),
                    Notification::SessionWindowChanged(NotificationData::new()),
                    Notification::PasteBufferChanged(NotificationData::new()),
                    Notification::PasteBufferDeleted(NotificationData::new()),
                    Notification::custom(b"not-a-control-event", NotificationData::new()),
                ] {
                    crate::server::event_dispatch::fire(core.server_borrow(), event);
                }

                // Then
                assert!(replies(&core, key).is_empty());
            }
        }

        mod object_notifications {
            use super::{
                ClientFlags, ControlClients, Events, FormatFlags, FormatTag, FormatTree, Notification,
                NotificationData, client, linked_pane, register_session, replies, test_core,
            };
            use crate::events::probe;

            /// C control-notify.c:130 selects live recipients and session membership at the control sink.
            #[test]
            fn preceding_sink_changes_recipient_eligibility_and_window_scope() {
                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let other = register_session(&core, 44, b"other", 3);
                let (window, _) = linked_pane(&core, session);
                let moved = client(&core, ClientFlags::CONTROL, Some(session));
                let enabled = client(&core, ClientFlags::empty(), Some(session));
                let exiting = client(&core, ClientFlags::CONTROL, Some(session));
                let detached = client(&core, ClientFlags::CONTROL, Some(session));
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-unlinked",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        clients.with_registry_and_clients_mut(|models, clients| {
                            clients
                                .client_mut(moved)
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(enabled)
                                .unwrap()
                                .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                            clients
                                .client_mut(exiting)
                                .unwrap()
                                .apply_flags(ClientFlags::EXIT, ClientFlags::empty());
                            assert!(clients.detach_client(detached));
                        });
                    }),
                );
                ControlClients::new(core.control_borrow()).build_events();
                let mut data = NotificationData::new();
                data.set_window_key(core.mux_borrow(), b"window", window);

                crate::server::event_dispatch::fire(core.server_borrow(), Notification::WindowUnlinked(data));

                assert_eq!(replies(&core, moved), [b"%unlinked-window-close @0".to_vec()]);
                assert_eq!(replies(&core, enabled), [b"%window-close @0".to_vec()]);
                assert!(replies(&core, exiting).is_empty());
                assert!(replies(&core, detached).is_empty());
            }

            /// C control-notify.c:206 reads the changed client's live session and each observer's attachment.
            #[test]
            fn preceding_sink_changes_the_session_and_attached_observers() {
                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let other = register_session(&core, 44, b"other", 3);
                let changed = client(&core, ClientFlags::CONTROL, Some(session));
                let leaving = client(&core, ClientFlags::CONTROL, Some(session));
                let joining = client(&core, ClientFlags::CONTROL, None);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"client-session-changed",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        clients.with_registry_and_clients_mut(|models, clients| {
                            clients
                                .client_mut(changed)
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(leaving)
                                .unwrap()
                                .set_session(None);
                            clients
                                .client_mut(joining)
                                .unwrap()
                                .set_session(models.session(session));
                        });
                    }),
                );
                ControlClients::new(core.control_borrow()).build_events();
                let mut data = NotificationData::new();
                data.set_client_key(
                    core.client_borrow()
                        .clients(),
                    b"client",
                    changed,
                );

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::ClientSessionChanged(data),
                );

                assert_eq!(replies(&core, changed), [b"%session-changed $44 other".to_vec()]);
                assert_eq!(replies(&core, joining), [b"%client-session-changed client-\xff $44 other".to_vec()]);
                assert!(replies(&core, leaving).is_empty());
            }

            /// C control-notify.c:66 expands the live layout after earlier sinks, not the payload's old geometry.
            #[test]
            fn preceding_sink_layout_change_is_visible_to_control_expansion() {
                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let (window, pane) = linked_pane(&core, session);
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        let root = window
                            .layout_mut()
                            .create(None);
                        window
                            .layout_mut()
                            .set_size(root, 10, 5, 0, 0);
                        window
                            .layout_mut()
                            .make_leaf(root, pane);
                        window.set_layout_root(Some(root));
                    });
                let observer = client(&core, ClientFlags::CONTROL, Some(session));
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-layout-changed",
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        mux.with_registry_mut(|registry| {
                            let window = registry
                                .window_mut(window)
                                .unwrap();
                            let root = window
                                .layout_root()
                                .unwrap();
                            window
                                .layout_mut()
                                .set_size(root, 20, 7, 0, 0);
                        });
                    }),
                );
                ControlClients::new(core.control_borrow()).build_events();
                let mut data = NotificationData::new();
                data.set_window_key(core.mux_borrow(), b"window", window);

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::WindowLayoutChanged(data),
                );

                let lines = replies(&core, observer);
                assert_eq!(lines.len(), 1);
                let fields: Vec<_> = lines[0]
                    .split(|byte| *byte == b' ')
                    .collect();
                assert_eq!(fields.len(), 5);
                assert_eq!(fields[0], b"%layout-change");
                assert_eq!(fields[1], b"@0");
                for layout in &fields[2..4] {
                    assert!(layout.ends_with(b",20x7,0,0,0"), "stale layout: {layout:?}");
                }
            }

            /// C session.c:503–524 and control-notify.c:297–315 report each winlink just made current.
            #[test]
            fn session_window_notifications_report_each_selected_window_before_dynamic_sinks() {
                use crate::mux::session::WindowSelection;
                use std::cell::Cell;
                use std::rc::Rc;

                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let other = register_session(&core, 44, b"other", 3);
                linked_pane(&core, session);
                let (next_window, _) = linked_pane(&core, other);
                let next_link =
                    crate::server::session_links::attach(core.server_borrow(), session, next_window, 1).unwrap();
                let old_link = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap();
                        session
                            .current_key()
                            .unwrap()
                    });
                let observer = client(&core, ClientFlags::CONTROL, Some(session));
                ControlClients::new(core.control_borrow()).build_events();
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .build_hooks();
                let expected =
                    [b"%session-window-changed $43 @1".to_vec(), b"%session-window-changed $43 @0".to_vec()];
                let delivered = Rc::new(Cell::new(0));
                let seen = Rc::clone(&delivered);
                let expected_at_sink = expected.clone();
                // C fires synchronously after setting curw, with control first: no earlier sink can change it.
                // Capturing each selected window also prevents buffered notices from all reporting the final one.
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"session-window-changed",
                    probe::sink(move |context| {
                        let server = context.server();
                        let count = seen.get() + 1;
                        assert_eq!(
                            crate::control::test_support::reply_lines(
                                server.clients(),
                                server
                                    .control()
                                    .store(),
                                observer
                            ),
                            expected_at_sink[..count]
                        );
                        seen.set(count);
                    }),
                );

                assert_eq!(
                    crate::server::session_links::set_current(core.server_borrow(), session, Some(next_link)),
                    WindowSelection::Changed
                );
                assert_eq!(replies(&core, observer), expected[..1]);
                assert_eq!(
                    crate::server::session_links::set_current(core.server_borrow(), session, Some(old_link)),
                    WindowSelection::Changed
                );
                assert_eq!(replies(&core, observer), expected);
                assert_eq!(delivered.get(), 2);
            }

            /// Given a ready linked layout, when its event arrives, then only clients linked to that window receive its expanded bytes.
            #[test]
            fn layout_expansion_is_sent_only_to_linked_clients() {
                // Given
                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let other = register_session(&core, 44, b"other", 3);
                let (window, pane) = linked_pane(&core, session);
                let mux = core.mux_borrow();
                mux.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    let root = window
                        .layout_mut()
                        .create(None);
                    window
                        .layout_mut()
                        .set_size(root, 10, 5, 0, 0);
                    window
                        .layout_mut()
                        .make_leaf(root, pane);
                    window.set_layout_root(Some(root));
                });
                ControlClients::new(core.control_borrow()).build_events();
                let linked = client(&core, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&core, ClientFlags::CONTROL, Some(other));
                let unattached = client(&core, ClientFlags::CONTROL, None);
                let winlink = mux.with_registry(|registry| {
                    registry
                        .session(session)
                        .unwrap()
                        .current_key()
                });
                let mut tree = FormatTree::new_no_jobs(
                    core.format_borrow(),
                    Some(linked),
                    None,
                    FormatTag::None,
                    FormatFlags::empty(),
                );
                tree.defaults_by_key(Some(linked), Some(session), winlink, None);
                let expected = tree.expand(
                    b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
                );

                // When
                let mut data = NotificationData::new();
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::WindowLayoutChanged(data),
                );

                // Then
                assert_eq!(replies(&core, linked), [expected.to_vec()]);
                assert!(replies(&core, unlinked).is_empty());
                assert!(replies(&core, unattached).is_empty());
            }

            /// Given linked, unlinked and unattached clients, when window events arrive, then each sees its own scope and IDs.
            #[test]
            fn window_scope_is_selected_per_attached_client() {
                // Given
                let core = test_core();
                let session = register_session(&core, 43, b"session-\xff", 3);
                let other = register_session(&core, 44, b"other", 3);
                let (window, pane) = linked_pane(&core, session);
                ControlClients::new(core.control_borrow()).build_events();
                let linked = client(&core, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&core, ClientFlags::CONTROL, Some(other));
                let unattached = client(&core, ClientFlags::CONTROL, None);

                // When
                let mux = core.mux_borrow();
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                crate::server::event_dispatch::fire(core.server_borrow(), Notification::PaneModeChanged(data));
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(core.server_borrow(), Notification::WindowPaneChanged(data));
                for event in
                    [Notification::WindowLinked, Notification::WindowUnlinked, Notification::WindowRenamed]
                {
                    let mut data = NotificationData::new();
                    data.set_window_key(mux, b"window", window);
                    data.set(b"new_name", b"window-\xfe");
                    crate::server::event_dispatch::fire(core.server_borrow(), event(data));
                }
                let mut data = NotificationData::new();
                data.set_session_key(mux, b"session", session);
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::SessionWindowChanged(data),
                );

                // Then
                let common = [b"%pane-mode-changed %0".to_vec(), b"%window-pane-changed @0 %0".to_vec()];
                assert_eq!(
                    replies(&core, linked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%window-add @0".to_vec(),
                        b"%window-close @0".to_vec(),
                        b"%window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $43 @0".to_vec()
                    ]
                );
                assert_eq!(
                    replies(&core, unlinked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%unlinked-window-add @0".to_vec(),
                        b"%unlinked-window-close @0".to_vec(),
                        b"%unlinked-window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $43 @0".to_vec()
                    ]
                );
                assert_eq!(
                    replies(&core, unattached),
                    [common[0].clone(), common[1].clone(), b"%session-window-changed $43 @0".to_vec()]
                );
            }

            /// Given the changed client and an attached observer, when session events arrive, then their distinct names and IDs stay byte-exact.
            #[test]
            fn session_changes_distinguish_the_changed_client_from_observers() {
                // Given
                let core = test_core();
                let session = register_session(&core, 43, b"session-\xff", 3);
                ControlClients::new(core.control_borrow()).build_events();
                let changed = client(&core, ClientFlags::CONTROL, Some(session));
                let observer = client(&core, ClientFlags::CONTROL, Some(session));
                let unattached = client(&core, ClientFlags::CONTROL, None);

                // When
                let mut data = NotificationData::new();
                data.set_client_key(
                    core.client_borrow()
                        .clients(),
                    b"client",
                    changed,
                );
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::ClientSessionChanged(data),
                );
                let mut data = NotificationData::new();
                data.set_session_key(core.mux_borrow(), b"session", session);
                data.set(b"new_name", b"new-\xfe");
                crate::server::event_dispatch::fire(core.server_borrow(), Notification::SessionRenamed(data));
                let mut data = NotificationData::new();
                data.set_client_key(
                    core.client_borrow()
                        .clients(),
                    b"client",
                    changed,
                );
                crate::server::event_dispatch::fire(core.server_borrow(), Notification::ClientDetached(data));

                // Then
                let tail = [b"%session-renamed $43 new-\xfe".to_vec(), b"%client-detached client-\xff".to_vec()];
                assert_eq!(
                    replies(&core, changed),
                    [b"%session-changed $43 session-\xff".to_vec(), tail[0].clone(), tail[1].clone()]
                );
                assert_eq!(
                    replies(&core, observer),
                    [
                        b"%client-session-changed client-\xff $43 session-\xff".to_vec(),
                        tail[0].clone(),
                        tail[1].clone()
                    ]
                );
                assert_eq!(replies(&core, unattached), tail);
            }

            /// Given a linked window without a layout root, when its layout event arrives, then it remains silent.
            #[test]
            fn layout_notifications_require_a_layout_root() {
                // Given
                let core = test_core();
                let session = register_session(&core, 43, b"session", 3);
                let (window, _) = linked_pane(&core, session);
                ControlClients::new(core.control_borrow()).build_events();
                let key = client(&core, ClientFlags::CONTROL, Some(session));

                // When
                let mut data = NotificationData::new();
                data.set_window_key(core.mux_borrow(), b"window", window);
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::WindowLayoutChanged(data),
                );

                // Then
                assert!(replies(&core, key).is_empty());
            }
        }
    }
}
