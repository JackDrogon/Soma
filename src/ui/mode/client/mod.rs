mod client_mode_item;
pub mod client_mode_state;

pub use client_mode_item::ClientModeItem;
pub use client_mode_state::WINDOW_CLIENT_MODE;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::client_mode_state::test_hooks::{build_rows, rows, teardown};
}
