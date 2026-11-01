use soma_buffer::paste_store::BufferState;
use soma_kernel::cell::Cell;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::theme::ClientTheme;
use soma_process::pane::pane_process_registry::PaneProcessRecord;
use soma_process::process_state::ProcessState;

use super::emulator_state::EmulatorState;
use super::input::parser::input_request::InputRequestId;
use super::pane_facts::PaneFacts;
use super::pane_presentation_query::PanePresentationQuery;
use super::pane_settings::PaneSettings;
use super::screen_write::writer_screen::WriterScreen;
use super::writer_borrow::WriterBorrow;

/// Lends live parser inputs without taking store borrows or retaining owners.
#[derive(Clone, Copy)]
pub struct InputBorrow<'a> {
    writer: WriterBorrow<'a>,
    process: &'a ProcessState,
    buffers: &'a BufferState,
    presentation: &'a dyn PanePresentationQuery,
}

impl<'a> InputBorrow<'a> {
    /// Assembles parser inputs without borrowing stores or sampling policy.
    pub fn new(
        writer: WriterBorrow<'a>,
        process: &'a ProcessState,
        buffers: &'a BufferState,
        presentation: &'a dyn PanePresentationQuery,
    ) -> Self {
        Self {
            writer,
            process,
            buffers,
            presentation,
        }
    }

    /// Returns the writer borrowed for this parser scope.
    pub fn writer(self) -> WriterBorrow<'a> {
        self.writer
    }

    /// Returns the live paste buffer state.
    pub fn buffers(self) -> &'a BufferState {
        self.buffers
    }

    /// Returns the presentation query boundary for this parser scope.
    pub fn presentation(self) -> &'a dyn PanePresentationQuery {
        self.presentation
    }

    /// Targets the parser's writer at one pane, with facts the caller sampled for this parse.
    pub fn for_pane(self, pane: PaneFacts) -> Self {
        Self {
            writer: self
                .writer
                .for_pane(pane),
            ..self
        }
    }

    /// Returns the emulator state held by the writer.
    pub fn emulator(self) -> &'a EmulatorState {
        self.writer
            .emulator()
    }

    /// Lends inputs only for parsers created without a pane owner.
    pub fn paneless(
        _emulator: &'a EmulatorState,
        writer: WriterBorrow<'a>,
        process: &'a ProcessState,
        buffers: &'a BufferState,
    ) -> Self {
        Self::new(writer, process, buffers, &PanelessPresentation)
    }

    /// Reads maintained pane policies, or the one global-window value for a paneless parser.
    ///
    /// # Panics
    /// Panics if a pane has no initialized screen record.
    pub(crate) fn pane_settings(self, pane: Option<PaneKey>) -> PaneSettings {
        match pane {
            Some(pane) => self
                .writer
                .screens()
                .with_pane(pane, |screens| screens.settings())
                .expect("input pane screens are registered"),
            None => {
                self.emulator()
                    .settings()
                    .window_defaults
            }
        }
    }

    /// Ends the companion borrow before notifications, formatting or terminal output.
    pub(crate) fn with_pane_process_mut<R>(
        self,
        pane: PaneKey,
        update: impl FnOnce(&mut PaneProcessRecord) -> R,
    ) -> Option<R> {
        self.process
            .assert_pane_process_unborrowed();
        let mut processes = self
            .process
            .pane_process()
            .borrow_mut();
        Some(update(processes.get_mut(pane)?))
    }
}

/// Enforces the parser's paneless presentation invariant rather than supplying fallback values.
/// Colour, clipboard and theme queries guard on `pane_key`; `add_request` does too, so
/// paneless parsers never create requests whose removal could unlink a client.
struct PanelessPresentation;

impl PanePresentationQuery for PanelessPresentation {
    fn control_foreground(&self, _: PaneKey) -> i32 {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn foreground(&self, _: PaneKey) -> i32 {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn background(&self, _: PaneKey) -> i32 {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn theme(&self, _: PaneKey) -> ClientTheme {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn default_cell(&self, _: PaneKey) -> Cell {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn set_pane_last_theme(&self, _: PaneKey, _: ClientTheme) {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn take_visible_screen(&self, _: PaneKey) -> WriterScreen<'_> {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn send_query_bytes(&self, _: ClientKey, _: &[u8]) -> i32 {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn clipboard_query(&self, _: ClientKey) -> i32 {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn latest_input_client(&self, _: PaneKey) -> Option<ClientKey> {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn first_input_request(&self, _: ClientKey) -> Option<InputRequestId> {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn link_input_request(&self, _: ClientKey, _: InputRequestId) {
        unreachable!("a paneless parser never queries pane presentation")
    }

    fn unlink_input_request(&self, _: ClientKey, _: InputRequestId) {
        unreachable!("a paneless parser never queries pane presentation")
    }
}
