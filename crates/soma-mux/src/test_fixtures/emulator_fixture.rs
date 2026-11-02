use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use soma_buffer::paste_store::BufferState;
use soma_cell::geometry::Point;
use soma_emulator::drawing_context::DrawingContext;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::input_borrow::InputBorrow;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_grid::history_clock::HistoryClock;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::PaneKey;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_resource::io::Io;
use soma_text::width::width_table::WidthTable;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;

use crate::emulator_settings::default_emulator_settings;

/// Real emulator resources for mux tests, with terminal output deliberately unavailable.
pub(crate) struct EmulatorFixture {
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    style_links: StyleHyperlinkStore,
    screens: PaneScreenStore,
    emulator: EmulatorState,
    ranks: DispatchOrders,
    turn_time: TurnTime,
    process: PaneProcessState,
    streams: PaneStreamState,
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
            ranks: DispatchOrders::default(),
            turn_time: TurnTime::new(Instant::now()),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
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

    /// The role's one issuer of equal-time timer ranks.
    pub(super) fn ranks(&self) -> &DispatchOrders {
        &self.ranks
    }

    /// The fixture's turn time, shared by emulator and model timers.
    pub(super) fn turn_time(&self) -> &TurnTime {
        &self.turn_time
    }

    /// Process companions registered alongside mux models.
    pub(super) fn process(&self) -> &PaneProcessState {
        &self.process
    }

    /// Stream companions registered alongside mux models.
    pub(super) fn streams(&self) -> &PaneStreamState {
        &self.streams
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
            &self.ranks,
            self.turn_time
                .now(),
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
        self.with_writer(|writer| parse(InputBorrow::paneless(&self.emulator, writer, &self.buffers)))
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
