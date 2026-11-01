use soma_client::client_borrow::ClientBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_borrow::MuxBorrow;

use crate::event_monitor_state::EventMonitorState;

/// Live monitor scan inputs, assembled by the root without borrowing their stores.
#[derive(Clone, Copy)]
pub struct MonitorBorrow<'a> {
    formats: FormatBorrow<'a>,
    monitors: &'a EventMonitorState,
}

impl<'a> MonitorBorrow<'a> {
    /// Assembles monitor inputs without borrowing stores or sampling formats.
    pub fn new(formats: FormatBorrow<'a>, monitors: &'a EventMonitorState) -> Self {
        Self {
            formats,
            monitors,
        }
    }

    /// Projects the live formatter inputs.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.formats
    }

    /// Returns the monitor subscription state.
    pub fn monitors(self) -> &'a EventMonitorState {
        self.monitors
    }

    /// Projects client inputs through the formatter bundle.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.formats
            .clients()
    }

    /// Projects model, process and screen inputs through the formatter bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.formats
            .mux()
    }
}
