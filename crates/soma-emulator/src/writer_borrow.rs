use soma_deadline::deadline_state::DeadlineState;
use soma_kernel::model_key::PaneKey;

use super::emulator_state::EmulatorState;
use super::grid::history_clock::HistoryClock;
use super::pane_facts::PaneFacts;
use super::pane_screen_store::PaneScreenStore;
use super::pane_screens::ScreenFlags;
use super::screen_output::ScreenOutput;

/// Writer resources and use-case-local facts; copying takes no store borrows and retains no owners.
/// Reassemble at each use case so history time and model geometry do not survive into later turns.
#[derive(Clone, Copy)]
pub struct WriterBorrow<'a> {
    screens: &'a PaneScreenStore,
    emulator: &'a EmulatorState,
    deadlines: &'a DeadlineState,
    output: &'a dyn ScreenOutput,
    history: HistoryClock,
    pane: Option<PaneFacts>,
}

impl<'a> WriterBorrow<'a> {
    /// Assembles writer resources with facts sampled for this write scope.
    pub fn new(
        screens: &'a PaneScreenStore,
        emulator: &'a EmulatorState,
        deadlines: &'a DeadlineState,
        output: &'a dyn ScreenOutput,
        history: HistoryClock,
        pane: Option<PaneFacts>,
    ) -> Self {
        Self {
            screens,
            emulator,
            deadlines,
            output,
            history,
            pane,
        }
    }

    /// Returns the live pane screen store.
    pub fn screens(self) -> &'a PaneScreenStore {
        self.screens
    }

    /// Returns the live emulator state.
    pub fn emulator(self) -> &'a EmulatorState {
        self.emulator
    }

    /// Returns the shared deadline state.
    pub fn deadlines(self) -> &'a DeadlineState {
        self.deadlines
    }

    /// Returns the output boundary borrowed for this write scope.
    pub fn output(self) -> &'a dyn ScreenOutput {
        self.output
    }

    /// Returns the history time sampled for this write scope.
    pub fn history(self) -> HistoryClock {
        self.history
    }

    /// Returns the pane facts sampled before taking screen ownership.
    pub fn pane(self) -> Option<PaneFacts> {
        self.pane
    }

    /// Targets the same writer resources at one pane, with facts the caller sampled for this write.
    pub fn for_pane(self, pane: PaneFacts) -> Self {
        Self {
            pane: Some(pane),
            ..self
        }
    }

    /// Ports `window_pane_scrollbar_redraw` using facts stable until the writer returns its screen.
    pub(crate) fn redraw_scrollbar(self, key: PaneKey) {
        let pane = self
            .pane
            .expect("pane facts were supplied");
        if !pane.scrollbar_visible {
            return;
        }
        let flags = if pane.scrollbar_overlay {
            ScreenFlags::REDRAW
        } else {
            ScreenFlags::REDRAWSCROLLBAR
        };
        self.screens
            .insert_flags(key, flags);
    }
}
