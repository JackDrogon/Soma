use std::cell::RefCell;
use std::rc::Rc;

use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_text::width::width_table::WidthTable;

use crate::grid::Grid;
use crate::history_clock::HistoryClock;
use crate::hyperlinks::HyperlinkStore;

/// Creates an isolated grid through the production constructor without a role root.
pub(crate) fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
    Grid::new(Rc::default(), Rc::default(), width, height, history_limit)
}

/// The role-local tables a grid shares with its screens: widths, packed characters and the hyperlink store.
pub(crate) struct TableFixture {
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    hyperlink_store: Rc<RefCell<HyperlinkStore>>,
}

impl TableFixture {
    /// Fresh tables with the default width policy.
    pub(crate) fn new() -> Self {
        let widths = Rc::new(WidthTable::default());
        Self {
            hyperlink_store: Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths)))),
            widths,
            characters: Rc::new(LoggedCharacterTable::default()),
        }
    }

    /// Shares the display-width policy used by fixture grids.
    pub(crate) fn widths(&self) -> &Rc<WidthTable> {
        &self.widths
    }

    /// Shares the packed-character table and diagnostics used by fixture grids.
    pub(crate) fn characters(&self) -> &Rc<LoggedCharacterTable> {
        &self.characters
    }

    /// Shares the backing store from which fixture registries are allocated.
    pub(crate) fn hyperlink_store(&self) -> &Rc<RefCell<HyperlinkStore>> {
        &self.hyperlink_store
    }

    /// The history time of a role whose turn clock was never sampled and whose start time is the epoch.
    pub(crate) fn history_clock(&self) -> HistoryClock {
        HistoryClock {
            current_time: 0,
            start_time_seconds: 0,
        }
    }
}
