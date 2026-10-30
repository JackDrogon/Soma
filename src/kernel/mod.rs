pub mod attributes;
pub mod border;
pub mod cell;
pub mod client_flags;
pub mod colour;
mod deferred_free;
pub mod environment;
pub mod error;
pub mod format_marker;
pub mod geometry;
pub mod identity;
pub mod input_limit;
pub mod invalidation;
pub mod key;
pub mod key_event;
pub mod link;
pub mod log_key;
pub mod model_key;
pub mod mouse;
pub mod mux_id;
pub mod name;
pub mod number;
pub mod option_choices;
pub mod owners;
pub mod packed_char;
pub mod pane_buffer_offset;
pub mod pane_id;
mod pane_mode_facts;
pub mod queue_item;
mod root_id;
pub mod slots;
pub mod sort;
pub mod style;
pub mod style_line;
pub mod target;
pub mod theme;
pub mod utf8;
mod version;

pub use deferred_free::DeferredFree;
pub use pane_buffer_offset::PaneBufferOffset;
pub use pane_mode_facts::PaneModeFacts;
pub use root_id::RootId;
pub use slots::CompanionSlots;
pub use version::getversion;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
