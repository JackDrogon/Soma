pub mod config_globals;
mod config_state;
pub mod cursor_colour;
pub mod environment;
pub mod key_bindings;
pub mod option_monitor;
pub mod options;
pub mod palette;
pub mod scrollbar_style;
pub mod widths;

pub use config_state::ConfigState;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
