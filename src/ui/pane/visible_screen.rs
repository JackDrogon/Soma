use crate::emulator::screen::Screen;
use crate::emulator::screen_write::WriterScreen;
use crate::emulator::{PaneScreenStore, PaneScreens};
use crate::kernel::model_key::PaneKey;
use crate::mux::mux_state::MuxState;
use crate::ui::pane_ui_state::PaneUiState;

use super::PaneUi;

/// Live visible-screen inputs; copying references neither borrows stores nor retains screen owners.
#[derive(Clone, Copy)]
pub struct VisibleScreens<'a> {
    mux: &'a MuxState,
    uis: &'a PaneUiState,
    screens: &'a PaneScreenStore,
}

/// Selects the live initialized mode without copying its owner or evaluating a leased base slot.
pub fn with_pane_screen<R>(
    ui: Option<&PaneUi>,
    screens: Option<&PaneScreens>,
    read: impl FnOnce(&Screen) -> R,
) -> R {
    match ui.and_then(PaneUi::visible_mode) {
        Some(mode) => mode.with_screen(read),
        None => match screens {
            Some(screens) => read(screens.base()),
            None => read(&Screen::default()),
        },
    }
}

impl<'a> VisibleScreens<'a> {
    /// Assembles visible-screen inputs without borrowing models or screen storage.
    pub fn new(mux: &'a MuxState, uis: &'a PaneUiState, screens: &'a PaneScreenStore) -> Self {
        Self {
            mux,
            uis,
            screens,
        }
    }

    /// Readers must not re-enter models, modes, formatting or I/O while the screen is borrowed.
    pub(crate) fn visit(self, pane: PaneKey, read: &mut dyn FnMut(&Screen)) {
        self.mux
            .assert_registry_unborrowed();
        self.screens
            .assert_unborrowed();
        let registry = self
            .mux
            .registry()
            .borrow();
        let screens = self
            .screens
            .borrow();
        if registry
            .pane(pane)
            .is_some()
        {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            with_pane_screen(uis.get(pane), screens.get(pane), read);
        }
    }

    /// Runs at most once while storage is borrowed; a missing pane returns `None`.
    pub fn read<R>(self, pane: PaneKey, read: impl FnOnce(&Screen) -> R) -> Option<R> {
        let mut read = Some(read);
        let mut result = None;
        self.visit(pane, &mut |screen| {
            result = Some(read
                .take()
                .expect("screen reader runs once")(screen));
        });
        result
    }

    /// Runs at most one write on the visible screen, returning `None` when the pane is gone.
    /// The closure must not re-enter models, modes, formatting or I/O while holding the screen borrow.
    pub fn write<R>(self, pane: PaneKey, write: impl FnOnce(&mut Screen) -> R) -> Option<R> {
        let mut write = Some(write);
        let mode_result = {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            uis.get(pane)
                .and_then(PaneUi::visible_mode)
                .map(|mode| {
                    mode.with_screen_mut(
                        write
                            .take()
                            .expect("screen writer runs once"),
                    )
                })
        };
        if mode_result.is_some() {
            return mode_result;
        }
        self.screens
            .with_pane_mut(pane, |screens| write.expect("base writer is uncalled")(screens.base_mut()))
    }

    /// Retains the selected owner, not the current top, across release callbacks and unwind.
    /// Panics if the selected screen is absent or already leased by another writer.
    pub fn take(self, pane: PaneKey) -> WriterScreen<'a> {
        let mode = {
            self.uis
                .assert_unborrowed();
            let uis = self
                .uis
                .records()
                .borrow();
            uis.get(pane)
                .and_then(PaneUi::visible_mode)
                .map(|mode| {
                    let owner = mode.screen_owner();
                    (owner.take_screen(), owner.clone())
                })
        };
        if let Some((screen, owner)) = mode {
            return WriterScreen::Mode {
                owner,
                screen: Some(screen),
            };
        }
        let screen = self
            .screens
            .take_base(pane);
        WriterScreen::Moved {
            store: self.screens,
            pane,
            screen: Some(screen),
        }
    }
}
