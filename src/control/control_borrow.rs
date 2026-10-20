use super::ControlStore;
use crate::client::{ClientBorrow, ClientPins};
use crate::events::EventsBorrow;
use crate::events::monitor::MonitorBorrow;
use crate::format::FormatBorrow;
use crate::mux::MuxBorrow;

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
