pub mod editor_completion;
mod pane_ui;
pub mod prompt;
mod visible_screen;

pub use editor_completion::EditorContinuation;
pub use pane_ui::PaneUi;
pub use visible_screen::{VisibleScreens, with_pane_screen};

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::pane_ui::test_hooks::{
        border_range, copy_mode_offset, find_mode_entry, insert_mode_entry, install_prompt, last_theme,
        mode_count, mode_entry_mut, prompt, prompt_data, set_scrollbar_slider, take_mode_entry,
    };
    pub use super::prompt::test_hooks::new;
}
