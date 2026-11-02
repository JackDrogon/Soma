use std::time::Instant;

use soma_grid::history_clock::HistoryClock;
use soma_id::model_key::PaneKey;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::timer_table::Timers;

use super::emulator_state::EmulatorState;
use super::emulator_timer::EmulatorTimers;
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
    ranks: &'a DispatchOrders,
    now: Instant,
    output: &'a dyn ScreenOutput,
    history: HistoryClock,
    pane: Option<PaneFacts>,
}

impl<'a> WriterBorrow<'a> {
    /// Assembles writer resources with facts sampled for this write scope; `ranks` is the role's one issuer of
    /// equal-time timer ranks and `now` the turn's monotonic time that timers are armed from.
    pub fn new(
        screens: &'a PaneScreenStore,
        emulator: &'a EmulatorState,
        ranks: &'a DispatchOrders,
        now: Instant,
        output: &'a dyn ScreenOutput,
        history: HistoryClock,
        pane: Option<PaneFacts>,
    ) -> Self {
        Self {
            screens,
            emulator,
            ranks,
            now,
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

    /// Returns the role's issuer of equal-time timer ranks.
    pub fn ranks(self) -> &'a DispatchOrders {
        self.ranks
    }

    /// The emulator's timer table with the role's rank issuer and the turn's time.
    pub fn timers(self) -> EmulatorTimers<'a> {
        Timers::new(
            self.emulator
                .timers(),
            self.ranks,
            self.now,
        )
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
