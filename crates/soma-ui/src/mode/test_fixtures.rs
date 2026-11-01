use soma_emulator::screen::screen::Screen;
use soma_kernel::model_key::PaneKey;
use soma_runtime::deadlines::DeadlineDispatchOrder;

use crate::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
use crate::mode::id::ModeId;
use crate::mode::state::mode_state::ModeState;
use crate::mode::window_mode_entry::WindowModeEntry;
use crate::ui_borrow::UiBorrow;

/// Clock state over `screen` for the entry `id`. Tests of the mode stack itself use the clock mode as "a mode with a
/// screen": it adds no formats or key table, and its teardown releases only its own deadline owner.
pub(crate) fn clock_state(id: ModeId, screen: Box<Screen>) -> ClockMode {
    let order = DeadlineDispatchOrder::new(1).expect("nonzero dispatch order");
    ClockMode::new(Some(screen), 0, order, id.deadline_owner())
}

/// Installs an initialized clock mode showing `screen`, without running its initializer.
pub(crate) fn install_mode_screen(ui: UiBorrow<'_>, pane: PaneKey, screen: Screen) -> ModeId {
    let instance = ui.new_mode_instance();
    let id = ModeId::new(pane, instance);
    let entry = ui
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("test pane disappeared");
            let mut entry = WindowModeEntry::new(pane, None, &WINDOW_CLOCK_MODE, instance);
            let (state, _) = ModeState::new(clock_state(id, Box::new(screen)), false);
            entry.install_state(state);
            entry.finish_initialization();
            entry
        });
    ui.with_pane_ui_mut(pane, |ui| ui.insert_mode_entry(0, entry))
        .expect("test pane ui disappeared")
}
