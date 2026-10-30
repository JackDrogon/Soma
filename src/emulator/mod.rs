pub mod drawing_context;
pub mod drawing_source;
pub mod emulator_settings;
pub mod emulator_state;
pub mod grid;
pub mod hyperlinks;
pub mod input;
pub mod input_borrow;
pub mod input_effects;
pub mod input_notifications;
pub mod keys;
pub mod pane_facts;
pub mod pane_presentation_query;
mod pane_screen_store;
pub mod pane_screens;
pub mod pane_settings;
pub mod screen;
pub mod screen_output;
pub mod screen_owner;
pub mod screen_resources;
pub mod screen_write;
pub mod style_links;
pub mod writer_borrow;
pub mod writer_dispatch_state;

pub use grid::GridReader;
pub use pane_screen_store::PaneScreenStore;
pub use pane_screens::PaneScreens;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
