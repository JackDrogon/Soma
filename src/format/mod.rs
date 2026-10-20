pub mod draw;
pub mod fuzzy;
pub mod regsub;

pub mod box_drawing;
mod callbacks;
mod expander;
pub mod format_borrow;
mod format_entry;
mod format_lookup;
mod format_start_request;
pub mod format_start_state;
mod format_tree;
pub mod jobs;
mod joined_value;
pub mod pane_presentation_access;
pub mod pane_styles;
mod pretty_time;
mod quoting;
pub mod scrollbar_style;
pub mod style_options;
mod syntax;
mod time;
mod value;

#[cfg(test)]
pub(crate) mod test_support;

pub use draw::{FormatDrawInputs, format_draw};
pub(crate) use expander::Expander;
pub use expander::format_single_from_target;
pub use format_borrow::FormatBorrow;
pub use format_entry::StringCallback;
pub use format_lookup::format_grid_word;
pub use format_start_request::FormatStartRequest;
pub use format_start_request::StartRequestId;
pub use format_tree::FormatContext;
pub use format_tree::FormatQueueItem;
pub use format_tree::{FormatFlags, FormatTree};
pub use fuzzy::fuzzy_match;
pub use jobs::FormatJobRegistry;
pub use jobs::{FormatJob, FormatTag};
pub(crate) use jobs::{FormatJobScope, format_lost_client};
pub use jobs::{format_shutdown_jobs, format_tidy_jobs};
pub use pane_presentation_access::{PaneModeKind, PaneModeSummary, PanePresentationAccess};
pub use pretty_time::PrettyTime;
pub(crate) use syntax::format_skip_bytes;
pub use syntax::format_true;

pub const FORMAT_MAX_WIDTH: u32 = 10000;
pub const FORMAT_MAX_REPEAT: u32 = 10000;
/// Maximum repeat result size in bytes, independent of the repeat count.
pub const FORMAT_MAX_REPEAT_SIZE: usize = 65536;
pub const FORMAT_MAX_PRECISION: u32 = 100;
pub const FORMAT_LOOP_LIMIT: u32 = 100;
/// Expansion time budget in milliseconds.
pub const FORMAT_TIME_LIMIT: u64 = 100;
/// Number of scan iterations between elapsed-time checks.
pub const FORMAT_TIME_LOOP_CHECK: u32 = 10000;
/// Status animation tick duration in milliseconds.
pub const FORMAT_CYCLE_PERIOD: u32 = 100;
