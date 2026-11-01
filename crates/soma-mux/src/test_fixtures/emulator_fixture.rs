use std::cell::RefCell;
use std::rc::Rc;

use soma_buffer::paste_store::BufferState;
use soma_deadline::deadline_state::DeadlineState;
use soma_emulator::drawing_context::DrawingContext;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::grid::history_clock::HistoryClock;
use soma_emulator::hyperlinks::HyperlinkStore;
use soma_emulator::input_borrow::InputBorrow;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::PaneKey;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_process::process_state::ProcessState;
use soma_text::width::width_table::WidthTable;

use crate::emulator_settings::default_emulator_settings;

/// Real emulator resources for mux tests, with terminal output deliberately unavailable.
pub(crate) struct EmulatorFixture {
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    style_links: StyleHyperlinkStore,
    screens: PaneScreenStore,
    emulator: EmulatorState,
    deadlines: DeadlineState,
    process: ProcessState,
    buffers: BufferState,
}

impl EmulatorFixture {
    /// Builds independent stores using the same settings as an empty mux role.
    pub(super) fn new() -> Self {
        let widths = Rc::new(WidthTable::default());
        // Screen resources and style parsing share one role-local hyperlink store.
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        Self {
            style_links: StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store)),
            widths,
            characters: Rc::new(LoggedCharacterTable::default()),
            hyperlink_store,
            screens: PaneScreenStore::default(),
            emulator: EmulatorState::new(default_emulator_settings()),
            deadlines: DeadlineState::new(),
            process: ProcessState::new(),
            buffers: BufferState::default(),
        }
    }

    /// Parser registry owned by this fixture.
    pub(crate) fn emulator(&self) -> &EmulatorState {
        &self.emulator
    }

    /// Screen companions registered by mux model creation.
    pub(super) fn screens(&self) -> &PaneScreenStore {
        &self.screens
    }

    /// Role-local deadline ownership and scheduling.
    pub(super) fn deadlines(&self) -> &DeadlineState {
        &self.deadlines
    }

    /// Process companions registered alongside mux models.
    pub(super) fn process(&self) -> &ProcessState {
        &self.process
    }

    /// Shared display-width policy for this fixture's screens.
    pub(super) fn widths(&self) -> &Rc<WidthTable> {
        &self.widths
    }

    /// Shared character identities for this fixture's screens and styles.
    pub(crate) fn characters(&self) -> &Rc<LoggedCharacterTable> {
        &self.characters
    }

    /// Hyperlink identities used by style parsing.
    pub(crate) fn style_links(&self) -> &StyleHyperlinkStore {
        &self.style_links
    }

    /// Shares the fixture's role resources with a newly initialized screen.
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        ScreenResources {
            widths: Rc::clone(&self.widths),
            characters: Rc::clone(&self.characters),
            hyperlink_store: Rc::clone(&self.hyperlink_store),
            extended_keys: self
                .emulator
                .settings()
                .extended_keys,
        }
    }

    /// Injects an output port that rejects non-detached writes.
    pub(crate) fn with_writer<R>(&self, write: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
        write(WriterBorrow::new(
            &self.screens,
            &self.emulator,
            &self.deadlines,
            &DetachedOutput,
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            },
            None,
        ))
    }

    /// Lends real parser dependencies without pane presentation callbacks.
    pub(super) fn with_paneless_input<R>(&self, parse: impl FnOnce(InputBorrow<'_>) -> R) -> R {
        self.with_writer(|writer| {
            parse(InputBorrow::paneless(&self.emulator, writer, &self.process, &self.buffers))
        })
    }
}

/// Detached writes must never ask the terminal output port to emit or inspect a pane.
struct DetachedOutput;

impl ScreenOutput for DetachedOutput {
    fn install_pane_target(&self, _: &mut DrawingContext, _: PaneKey) {
        unreachable!("mux fixture writes are detached")
    }

    fn pane_needs_sync(&self, _: PaneKey) -> bool {
        unreachable!("mux fixture writes are detached")
    }

    fn send(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: ScreenOutputCommand<'_>,
        _: &mut DrawingContext,
    ) {
        unreachable!("mux fixture writes are detached")
    }

    fn redraw_line(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("mux fixture writes are detached")
    }

    fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
        unreachable!("mux fixture writes are detached")
    }

    fn dispatch_or_redraw(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: ScreenOutputCommand<'_>,
        _: Redraw,
    ) {
        unreachable!("mux fixture writes are detached")
    }

    fn redraw(&self, _: &DrawingContext, _: u32, _: u32) {
        unreachable!("mux fixture writes are detached")
    }

    fn pane_is_obscured(&self, _: PaneKey) -> bool {
        unreachable!("mux fixture writes are detached")
    }

    fn uncovered_ranges(&self, _: PaneKey, _: &mut WriterScreen<'_>, _: i32, _: i32, _: u32) -> DrawingRanges {
        unreachable!("mux fixture writes are detached")
    }

    fn pane_offset(&self, _: PaneKey) -> Point<i32> {
        unreachable!("mux fixture writes are detached")
    }

    fn cursor_moved(&self, _: PaneKey) {
        unreachable!("mux fixture writes are detached")
    }

    fn send_sync_scroll(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        unreachable!("mux fixture writes are detached")
    }
}
