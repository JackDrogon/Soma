use crate::emulator::screen::Screen;
use crate::kernel::model_key::PaneKey;
use crate::ui::UiBorrow;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::WindowModeEntry;
use crate::ui::mode::descriptor::probe::ModeFixture;
use crate::ui::mode::id::ModeId;
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::state::{ModeState, ModeStateScreen};

/// A mode state holding only an optional screen, for tests of the mode stack itself.
pub struct TestMode {
    screen: Option<Box<Screen>>,
}

impl TestMode {
    /// Creates a fixture with the supplied optional mode screen.
    pub fn new(screen: Option<Box<Screen>>) -> Self {
        Self {
            screen,
        }
    }

    /// Borrows the optional screen to inspect fixture state and identity.
    pub fn screen(&self) -> &Option<Box<Screen>> {
        &self.screen
    }

    /// Borrows the optional screen for fixture-driven screen updates.
    pub fn screen_mut(&mut self) -> &mut Option<Box<Screen>> {
        &mut self.screen
    }

    /// Takes the mode screen so teardown can verify it is released only once.
    pub fn take_screen(&mut self) -> Option<Box<Screen>> {
        self.screen
            .take()
    }

    /// Replaces the mode screen when a fixture simulates teardown.
    pub fn set_screen(&mut self, screen: Option<Box<Screen>>) {
        self.screen = screen;
    }
}

impl ModeStateScreen for TestMode {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(
            self.screen
                .as_deref()
                .expect("mode screen is with its writer"),
        )
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

/// The test mode's `free` callback: the mode owns nothing to release.
pub fn test_mode_free(_context: &mut ModeCtx<'_>, _args: ()) {}

/// The descriptor of [`TestMode`], for tests that install a mode without running real mode callbacks.
pub static TEST_MODE_DESCRIPTOR: ModeFixture =
    ModeFixture::new(&TEST_MODE_DESCRIPTOR, "test-mode", WindowPanesFlags::empty(), test_mode_free);

/// Installs an initialized field-screen mode without running UI callbacks.
pub fn install_mode_screen(ui: UiBorrow<'_>, pane: PaneKey, screen: Screen) -> ModeId {
    let instance = ui.new_mode_instance();
    let entry = ui
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("test pane disappeared");
            let mut entry = WindowModeEntry::new(pane, None, TEST_MODE_DESCRIPTOR.descriptor(), instance);
            let (state, _) = ModeState::new(
                TestMode {
                    screen: Some(Box::new(screen)),
                },
                false,
            );
            entry.install_state(state);
            entry.finish_initialization();
            entry
        });
    ui.with_pane_ui_mut(pane, |ui| ui.insert_mode_entry(0, entry))
        .expect("test pane ui disappeared")
}
