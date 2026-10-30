pub mod copy_cursor;
pub mod copy_jump;
pub mod copy_mode_state;
pub mod copy_render_state;
pub mod copy_search;
pub mod copy_search_pattern;
pub mod copy_selection;
pub mod copy_view;
pub mod grid_text;
pub mod interaction;
pub mod mode;
pub mod scroll;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use copy_mode_state::CopyModeState;
pub(crate) use copy_render_state::pane_mode_value;
pub(crate) use copy_render_state::window_copy_mode_formats;
pub(super) use copy_render_state::window_copy_mode_style_changed;
pub(crate) use copy_render_state::{window_copy_get_hyperlink, window_copy_get_line, window_copy_get_word};
pub use interaction::{
    CopyCursorDrag, CopyLineNumberMode, CopyLineSelection, CopyRecentreState, CopySelectionUnit,
};
pub use mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::copy_mode_state::test_hooks::backing_mut;
    pub use super::copy_search::test_hooks::counts;
    pub use super::grid_text::test_hooks::append_selected_line;
}
