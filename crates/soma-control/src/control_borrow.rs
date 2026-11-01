use soma_client::client_borrow::ClientBorrow;
use soma_client::client_pins::ClientPins;
use soma_events::events_borrow::EventsBorrow;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_borrow::MuxBorrow;

use super::control_store::ControlStore;

/// Live control-mode state assembled only by the root, without borrowing stores or retaining owners.
#[derive(Clone, Copy)]
pub struct ControlBorrow<'a> {
    events: EventsBorrow<'a>,
    store: &'a ControlStore,
}

impl<'a> ControlBorrow<'a> {
    /// Assembles control inputs from live event and protocol state.
    pub fn new(events: EventsBorrow<'a>, store: &'a ControlStore) -> Self {
        Self {
            events,
            store,
        }
    }

    /// Projects live event inputs.
    pub fn events(self) -> EventsBorrow<'a> {
        self.events
    }

    /// Returns the control protocol state store.
    pub fn store(self) -> &'a ControlStore {
        self.store
    }

    /// Projects monitor inputs through the event bundle.
    pub fn monitors(self) -> MonitorBorrow<'a> {
        self.events
            .monitors()
    }

    /// Projects formatter inputs through the event bundle.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.events
            .formats()
    }

    /// Projects client inputs through the event bundle.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.events
            .clients()
    }

    /// Projects model, process and screen inputs through the event bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.events
            .mux()
    }

    /// Assembles pin issuance and deferred reclamation from live client inputs.
    pub fn pins(self) -> ClientPins<'a> {
        self.clients()
            .pins()
    }
}
