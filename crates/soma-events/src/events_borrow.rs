use soma_client::client_borrow::ClientBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_borrow::MuxBorrow;
use soma_queue::queue_store::QueueStore;
use soma_runtime::turn_clock::TurnClock;

use crate::event_dispatch_state::EventDispatchState;
use crate::hooks::hook_monitor_registry::HookMonitorRegistry;
use crate::monitor::monitor_borrow::MonitorBorrow;

/// Live event inputs assembled only by the composition root; copying never borrows or samples a store.
#[derive(Clone, Copy)]
pub struct EventsBorrow<'a> {
    monitors: MonitorBorrow<'a>,
    dispatch: &'a EventDispatchState,
    hook_monitors: &'a HookMonitorRegistry,
}

impl<'a> EventsBorrow<'a> {
    /// Assembles event inputs without borrowing stores or sampling policy.
    pub fn new(
        monitors: MonitorBorrow<'a>,
        dispatch: &'a EventDispatchState,
        hook_monitors: &'a HookMonitorRegistry,
    ) -> Self {
        Self {
            monitors,
            dispatch,
            hook_monitors,
        }
    }

    /// Projects the live monitor inputs.
    pub fn monitors(self) -> MonitorBorrow<'a> {
        self.monitors
    }

    /// Returns the event dispatch state.
    pub fn dispatch(self) -> &'a EventDispatchState {
        self.dispatch
    }

    /// Returns the hook monitor registrations.
    pub fn hook_monitors(self) -> &'a HookMonitorRegistry {
        self.hook_monitors
    }

    /// Projects formatter inputs through the monitor bundle.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.monitors
            .formats()
    }

    /// Projects client inputs through the monitor bundle.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.monitors
            .clients()
    }

    /// Projects model, process and screen inputs through the monitor bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.monitors
            .mux()
    }

    /// Returns the shared queue store from the client bundle.
    pub fn queue(self) -> &'a QueueStore {
        self.clients()
            .queue()
    }

    /// Returns the role's per-turn clock sample from the client bundle.
    pub fn turn_clock(self) -> &'a TurnClock {
        self.clients()
            .clock()
    }
}
