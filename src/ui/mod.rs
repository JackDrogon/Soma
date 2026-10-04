pub mod menu;
pub mod mode_tree;
pub mod popup;
pub mod prompt;
pub mod prompt_history;
pub(crate) mod prompt_history_view;
pub(crate) mod prompt_look;
pub(crate) mod prompt_options;
pub mod screen_redraw;
pub mod sort;
pub mod status;
pub(crate) mod status_prompt_spec;
pub(crate) mod status_view;
pub mod window_border;
pub mod window_buffer;
pub mod window_client;
pub mod window_clock;
pub mod window_copy;
pub mod window_customize;
pub mod window_panes;
pub mod window_switch;
pub mod window_tree;

#[cfg(test)]
mod tests {
    use super::*;

    mod mode_descriptors {
        use super::*;

        /// Given the nine window modes, when inspecting descriptors, then their names and identities stay distinct.
        #[test]
        fn names_and_static_identities_match_the_window_modes() {
            // Given
            let modes = [
                (&window_tree::WINDOW_TREE_MODE, c"tree-mode"),
                (&window_switch::WINDOW_SWITCH_MODE, c"switch-mode"),
                (&window_panes::WINDOW_PANES_MODE, c"panes-mode"),
                (&window_clock::WINDOW_CLOCK_MODE, c"clock-mode"),
                (&window_client::WINDOW_CLIENT_MODE, c"client-mode"),
                (&window_buffer::WINDOW_BUFFER_MODE, c"buffer-mode"),
                (&window_customize::WINDOW_CUSTOMIZE_MODE, c"options-mode"),
                (&window_copy::WINDOW_COPY_MODE, c"copy-mode"),
                (&window_copy::WINDOW_VIEW_MODE, c"view-mode"),
            ];

            // When / Then
            for (index, &(mode, name)) in modes
                .iter()
                .enumerate()
            {
                assert_eq!(mode.name, name, "mode {index}");
                for &(other, _) in &modes[index + 1..] {
                    assert!(!std::ptr::eq(mode, other), "mode {name:?} shares a descriptor");
                }
            }
        }
    }
}
