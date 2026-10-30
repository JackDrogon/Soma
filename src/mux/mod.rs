pub mod alerts;
pub mod emulator_settings;
mod environment;
pub mod layout;
mod marked_target;
mod model_registry;
mod mux_borrow;
mod mux_effects;
pub mod mux_state;
pub mod options;
pub mod pane_input_modes;
pub mod session;
pub mod sort;
pub mod spawn;
mod target_navigator;
pub mod window;

pub use alerts::AlertKind;
pub use environment::child_environment;
pub use marked_target::MarkedTarget;
pub use model_registry::ModelRegistry;
pub use mux_borrow::{MuxBorrow, MuxBorrowInit};
pub use mux_effects::{MuxEffect, MuxEffects, MuxNotice};
pub use session::session_adjacent;
pub use target_navigator::SessionChoice;
pub use target_navigator::TargetNavigator;
pub use window::parse_window_name;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
