use std::rc::Rc;

use soma_buffer::paste_store::BufferState;
use soma_config::config_globals::ConfigGlobals;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_state::MuxState;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::width::width_table::WidthTable;

use super::history::PromptHistory;
use crate::pane_ui_state::PaneUiState;

/// Live prompt-editing inputs, copied without borrowing stores, sampling options or retaining owners.
#[derive(Clone, Copy)]
pub struct PromptBorrow<'a> {
    formats: FormatBorrow<'a>,
    history: &'a PromptHistory,
    panes: &'a PaneUiState,
}

impl<'a> PromptBorrow<'a> {
    /// Assembles prompt inputs without borrowing stores or sampling options.
    pub fn new(formats: FormatBorrow<'a>, history: &'a PromptHistory, panes: &'a PaneUiState) -> Self {
        Self {
            formats,
            history,
            panes,
        }
    }

    /// Returns the live formatter inputs.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.formats
    }

    /// Returns the prompt history store.
    pub fn history(self) -> &'a PromptHistory {
        self.history
    }

    /// Returns the pane presentation companions.
    pub fn panes(self) -> &'a PaneUiState {
        self.panes
    }

    /// Returns the shared width table from formatter inputs.
    pub fn widths(self) -> &'a Rc<WidthTable> {
        self.formats
            .widths()
    }

    /// Returns the shared character diagnostics table from formatter inputs.
    pub fn characters(self) -> &'a Rc<LoggedCharacterTable> {
        self.formats
            .characters()
    }

    /// Returns live global configuration from formatter inputs.
    pub fn globals(self) -> &'a ConfigGlobals {
        self.formats
            .globals()
    }

    /// Returns the live model state from formatter inputs.
    pub fn mux(self) -> &'a MuxState {
        self.formats
            .mux()
            .mux()
    }

    /// Returns the paste buffer state from formatter inputs.
    pub fn buffers(self) -> &'a BufferState {
        self.formats
            .buffers()
    }
}
