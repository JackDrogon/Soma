pub mod menu;
pub mod menu_commands;
pub(crate) mod menu_draw;
mod menu_state;

pub use menu_state::MenuContinuation;
pub use menu_state::MenuState;
pub use menu_state::probe;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::menu::test_hooks::{menu_fixture, push_entry};
    pub use super::menu_state::test_hooks::{area, choice, resize, select_initial, take_cb};
}
