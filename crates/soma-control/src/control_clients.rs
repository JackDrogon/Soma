use bstr::BString;
use soma_client::client_state::ClientState;
use soma_events::event_registry::SinkKind;
use soma_events::monitor::monitor_ref::MonitorRef;
use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorSubscription};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::bytes::ByteWriter;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mux_id::{SessionId, WindowId};
use soma_kernel::pane_buffer_offset::PaneBufferOffset;
use soma_kernel::pane_id::PaneId;
use soma_mux::mux_state::MuxState;
use soma_process::process_state::ProcessState;
use soma_resource_probe::recorder::{ControlDecisionReason, imp};
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::resource_census::OwnerFamily;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::resource_census::ResourceCensus;

use super::control_borrow::ControlBorrow;
use super::control_guard::ControlGuard;
use super::control_output_queue::{
    CONTROL_BUFFER_LOW, ControlOutputQueue, borrow_clients, borrow_models_and_clients, borrow_pane_process,
};
use super::control_replies::ControlReplies;
use super::control_state::{ControlPaneFlags, ControlState};
use super::control_store::ControlStore;
use super::transport::control_transport::ControlTransport;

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
    /// Earliest retained position in the pane's output buffer, or no retained cursor.
    pub offset: Option<PaneBufferOffset>,
    /// Whether this client currently prevents further reads from the pane's PTY.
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
                client.pid(),
                queue_bytes,
            )
        };

        let observe = |blocked, reason| {
            imp::observe_control_decision(pane.get(), client_pid, queue_bytes, blocked, reason)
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
        let events = soma_events::events::Events::new(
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
    /// Returns whether any client's exit was requested here, so the caller can run its exit check promptly.
    pub fn dispatch(&self) -> bool {
        let mut exit_requested = false;
        for client in self.active_keys() {
            exit_requested |= ControlTransport::new(self.core, client).dispatch();
        }
        exit_requested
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
        use soma_kernel::error::bytes::build_bytes;

        use super::super::{ControlNotification, PaneId, SessionId, WindowId, WindowScope};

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

        mod cursor_transitions {
            use soma_mux::spawn::flags::SpawnFlags;
            use soma_mux::window::panes::Panes;
            use soma_mux::window::windows::Windows;

            use super::{ControlPaneOutput, PaneId};
            use crate::test_fixtures::ControlFixture;

            /// Given a paused pane whose output advances, when continued, then the cursor catches up only once.
            #[test]
            fn continuing_copies_the_live_cursor_and_notifies_once() {
                // Given
                let fixture = ControlFixture::new();
                let client = fixture.queued_client();
                let pane_id = PaneId::new(7);
                let mux = fixture
                    .borrow()
                    .mux();
                fixture.install_option_defaults();
                let window = Windows::new(mux).register_window(80, 24, 0, 0);
                let panes = Panes::new(mux);
                for _ in 0..7 {
                    let _ = panes.register_pane(window, None, 0, SpawnFlags::empty());
                }
                let key = panes
                    .register_pane(window, None, 0, SpawnFlags::empty())
                    .key();
                mux.with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .output_offset_mut()
                        .set_used(10);
                });
                let output = ControlPaneOutput::new(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    fixture
                        .borrow()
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
                    fixture.replies(client),
                    [b"%pause %7".to_vec(), b"%continue %7".to_vec()],
                    "transition notifications"
                );
            }
        }
    }

    mod control_subscriptions {
        use bstr::BString;
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_events::monitor::monitor_ref::MonitorRef;
        use soma_events::monitor::monitor_set::monitor_create_client;
        use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
        use soma_kernel::model_key::{ClientKey, SessionKey};
        use soma_mux::session::sessions::{SessionInit, Sessions};

        use super::super::MonitorSubscription;
        use crate::control_clients::ControlClients;
        use crate::control_state::{ControlBlockKind, ControlState};
        use crate::control_subscriptions::control_sub_change;
        use crate::test_fixtures::ControlFixture;
        use crate::transport::control_transport_state::ControlLifecycle;

        fn subscribing_client(fixture: &ControlFixture) -> ClientKey {
            let key = fixture.client(b"control-subs");
            let store = fixture
                .borrow()
                .store();
            store.install(key, ControlState::new());
            let monitor = monitor_create_client(
                fixture
                    .borrow()
                    .monitors()
                    .monitors(),
                fixture
                    .borrow()
                    .mux()
                    .deadlines(),
                key,
            );
            store
                .state_mut(key)
                .expect("subscription test client lost its control state")
                .install_monitor(monitor);
            key
        }

        fn subscription_session(fixture: &ControlFixture, client: ClientKey) -> SessionKey {
            fixture.install_option_defaults();
            let sessions = Sessions::new(
                fixture
                    .borrow()
                    .mux(),
            );
            let session = sessions.register_session(SessionInit {
                prefix: None,
                name: Some(b"subscription-session"),
                cwd: None,
                environment: Box::default(),
                options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
                termios: None,
            });
            sessions.unpin(session, b"control fixture");
            fixture
                .borrow()
                .clients()
                .with_registry_and_clients_mut(|models, clients| {
                    assert_eq!(models.index_session(session), None);
                    let record = clients
                        .client_mut(client)
                        .unwrap();
                    record.set_session(models.session(session));
                    let store = fixture
                        .borrow()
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

        /// A report already created by the monitor must recheck owners before producing a reply.
        #[test]
        fn monitor_changes_suppress_missing_client_or_session_storage() {
            use soma_runtime::runtime_startup;
            for remove_client in [false, true] {
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = ControlFixture::new();
                let client = subscribing_client(&fixture);
                let session = subscription_session(&fixture, client);
                let controls = fixture.borrow();
                let store = controls.store();
                let inputs = fixture
                    .borrow()
                    .clients();
                let mux = fixture
                    .borrow()
                    .mux();
                let monitor = monitor_create_client(
                    fixture
                        .borrow()
                        .monitors()
                        .monitors(),
                    mux.deadlines(),
                    client,
                );
                let monitor = MonitorRef::new(
                    fixture
                        .borrow()
                        .monitors(),
                    monitor,
                );
                monitor.subscribe(
                    b"missing",
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"raw\xff",
                    MonitorNotifyFlags::INITIAL,
                );

                let now = inputs
                    .clock()
                    .now();
                let mut scan = monitor.reports(now);
                let change = scan
                    .next()
                    .expect("the real monitor produces a report");
                if remove_client {
                    let owner = fixture.remove_client(client);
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
                    inputs.with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .set_session(None);
                        models.detach_session_indices(session);
                    });
                    let owner = Sessions::new(mux)
                        .take_reclaimable_session(session)
                        .unwrap();
                    control_sub_change(mux.mux(), inputs.clients(), store, &change);
                    assert!(
                        fixture
                            .replies(client)
                            .is_empty()
                    );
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
                BString, ControlClients, ControlFixture, DeadlineKind, DeadlineOwner, MonitorSubscription,
                MonitorTargetKind, subscribing_client,
            };

            /// Given a subscribed client, when its final named subscription is removed, then its periodic scan is canceled.
            #[test]
            fn removing_the_last_subscription_cancels_the_scan() {
                use tokio::runtime;
                // Given
                let runtime = runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor runtime");
                let _entered = runtime.enter();
                let fixture = ControlFixture::new();
                let client = subscribing_client(&fixture);
                let controls = fixture.borrow();
                let mux = fixture
                    .borrow()
                    .mux();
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
                    mux.deadlines()
                        .is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions)
                );

                // When
                ControlClients::new(controls)
                    .context(client)
                    .unsubscribe(b"@value");

                // Then
                assert!(
                    !mux.deadlines()
                        .is_armed(DeadlineOwner::Monitor(monitor), DeadlineKind::MonitorSubscriptions)
                );
                ControlClients::new(controls)
                    .context(client)
                    .stop();
            }
        }

        #[test]
        fn control_stop_destroys_the_subscription_set_and_leaves_finalize_nothing() {
            use tokio::runtime;
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("control subscription runtime");
            let fixture = ControlFixture::new();
            let client = subscribing_client(&fixture);
            let controls = fixture.borrow();
            let mux = fixture
                .borrow()
                .mux();
            let store = controls.store();
            let key = store
                .state(client)
                .and_then(|state| state.monitor())
                .expect("the client was given a subscription set");
            let armed = || {
                mux.deadlines()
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

            fixture
                .borrow()
                .clients()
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
            let owner = fixture.remove_client(client);
            drop(owner);
        }
    }

    use super::{ClientFlags, ControlClients};
    use crate::control_state::ControlState;
    use crate::test_fixtures::ControlFixture;

    mod notification_eligibility {
        use super::{ClientFlags, ControlClients, ControlFixture, ControlState};

        /// Given control clients with missing state, exit requests or detachment, when selected, then only a live sink qualifies.
        #[test]
        fn notifications_require_active_control_state_without_exit() {
            // Given
            let fixture = ControlFixture::new();
            let clients = ControlClients::new(fixture.borrow());
            for flags in [ClientFlags::empty(), ClientFlags::CONTROL, ClientFlags::CONTROL | ClientFlags::EXIT] {
                let key = fixture.client_with(b"notify-\xff", flags, None);
                assert!(!clients.should_notify(key), "client without state: {flags:?}");
                fixture
                    .borrow()
                    .store()
                    .install(key, ControlState::new());

                // When / Then
                assert_eq!(clients.should_notify(key), flags == ClientFlags::CONTROL, "flags {flags:?}");
                fixture
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| assert!(clients.detach_client(key)));
                assert!(!clients.should_notify(key), "detached client qualified: {flags:?}");
            }
        }
    }
}
