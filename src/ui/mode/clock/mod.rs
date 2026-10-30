pub mod clock_mode;
mod glyphs;

pub use clock_mode::WINDOW_CLOCK_MODE;
pub use clock_mode::window_clock_handle_deadline;
pub use glyphs::WINDOW_CLOCK_TABLE;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::clock_mode::test_hooks::resize;
}
