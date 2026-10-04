use crate::app::core::CoreState;
use crate::events::monitor::MonitorSubscription;
use crate::mux::PaneId;
use crate::mux::model::{ClientKey, PaneKey};
use crate::platform::bytes::ByteWriter;

use super::notification::ControlNotification;
use super::output::ControlOutputQueue;
use super::pane_output::ControlPaneOutput;
use super::reply::{ControlGuard, ControlReplies};
use super::state::PaneReadState;
use super::subscription::ControlSubscriptions;
use super::transport::ControlTransport;

/// Borrowed orchestration for one control client, composed of its protocol operations.
#[derive(Clone, Copy)]
pub(crate) struct ControlCtx<'a> {
    output: ControlOutputQueue<'a>,
    panes: ControlPaneOutput<'a>,
    replies: ControlReplies<'a>,
    subscriptions: ControlSubscriptions<'a>,
    transport: ControlTransport<'a>,
}

impl<'a> ControlCtx<'a> {
    /// Borrows the operations of a registered control client without owning its state.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            output: ControlOutputQueue::new(core, client),
            panes: ControlPaneOutput::new(core, client),
            replies: ControlReplies::new(core, client),
            subscriptions: ControlSubscriptions::new(core, client),
            transport: ControlTransport::new(core, client),
        }
    }

    /// Writes arbitrary command output without interpreting its bytes as framing.
    pub(crate) fn write_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.replies
            .write_fmt(build);
    }

    /// Writes a guard and releases deferred notifications after its outermost close.
    pub(crate) fn write_guard(&self, guard: ControlGuard, time: i64, number: u32, from_control: bool) {
        self.replies
            .write_guard(guard, time, number, from_control);
    }

    /// Writes a notification now or after the current command guard closes.
    pub(crate) fn notify_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.replies
            .notify_fmt(build);
    }

    /// Encodes a typed notification through this client's guard-aware reply stream.
    pub(super) fn notify(&self, notification: ControlNotification<'_>) {
        self.replies
            .notify_fmt(|line| notification.write_to(line));
    }

    /// Queues newly produced pane bytes in protocol production order.
    pub(crate) fn write_output(&self, pane: PaneKey) {
        self.output
            .write_output(pane);
    }

    /// Enables output for an already tracked pane.
    pub(crate) fn set_pane_on(&self, pane: PaneKey) {
        self.panes
            .set_pane_on(pane);
    }

    /// Disables pane output and discards its pending blocks.
    pub(crate) fn set_pane_off(&self, pane: PaneKey) {
        self.panes
            .set_pane_off(pane);
    }

    /// Resumes a paused pane and reports its transition.
    pub(crate) fn continue_pane(&self, pane: PaneKey) {
        self.panes
            .continue_pane(pane);
    }

    /// Pauses pane output and reports its transition.
    pub(crate) fn pause_pane(&self, pane: PaneKey) {
        self.panes
            .pause_pane(pane);
    }

    /// Resets a tracked pane to the current buffer cursor.
    pub(crate) fn reset_pane(&self, pane: PaneKey) {
        self.panes
            .reset_pane(pane);
    }

    /// Snapshots the control cursor and whether this client blocks pane input.
    pub(crate) fn pane_offset(&self, pane: PaneId) -> PaneReadState {
        self.panes
            .pane_offset(pane)
    }

    /// Adds or replaces a subscription checked by this client's monitor.
    pub(crate) fn subscribe(&self, subscription: MonitorSubscription) {
        self.subscriptions
            .subscribe(subscription);
    }

    /// Removes a named subscription from this client's monitor.
    pub(crate) fn unsubscribe(&self, name: &[u8]) {
        self.subscriptions
            .unsubscribe(name);
    }

    /// Installs control endpoints from the identified descriptors.
    pub(crate) fn start(&self) {
        self.transport
            .start();
    }

    /// Enables reads after the initial command completes.
    pub(crate) fn ready(&self) {
        self.transport
            .ready();
    }

    /// Requests endpoint retirement without dropping pending control state early.
    pub(crate) fn stop(&self) {
        self.transport
            .stop();
    }
}
