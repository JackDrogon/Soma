use soma_format::format_tree::FormatTree;
use soma_kernel::model_key::PaneKey;
use soma_mux::options::option_view::OptionView;

use crate::mode;
use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::mode_ctx::ModeCtx;
use crate::pane_ui_state::PaneUiState;

/// Mode identity independent of its callbacks and of any pane instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModeKind {
    /// Scrollback navigation, search and text selection for copying pane output.
    Copy,
    /// Command output displayed through the copy-mode screen and navigation machinery.
    View,
    /// Hierarchical session, window and pane chooser.
    Tree,
    /// Attached-client chooser with per-client previews and actions.
    Client,
    /// Paste-buffer chooser with previews and buffer actions.
    Buffer,
    /// Option, key-binding and environment editor presented as a tree.
    Customize,
    /// Matching session, window and pane targets listed for switching.
    Switch,
    /// Clock rendered in the pane instead of its application output.
    Clock,
    /// Pane-number overlay used to select a pane and submit its prepared command.
    Panes,
}

impl ModeKind {
    /// Releases UI-owned mode resources after the caller ends the entry-store borrow.
    /// Returns redraw and zoom requests for immediate settlement by the caller.
    pub(super) fn free(self, context: &mut ModeCtx<'_>) -> mode::modes::ModeFreed {
        use crate::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy | Self::View => {
                copy::mode::window_copy_mode_teardown(context);
                mode::modes::ModeFreed::default()
            }
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_teardown(context),
            Self::Client => client::client_mode_state::window_client_mode_teardown(context),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_teardown(context),
            Self::Customize => customize::lifecycle::window_customize_mode_teardown(context),
            Self::Switch => switch::window_switch_mode_teardown(context),
            Self::Clock => {
                clock::clock_mode::window_clock_teardown(context);
                mode::modes::ModeFreed::default()
            }
            Self::Panes => panes::display_panes_mode_state::window_panes_mode_teardown(context),
        }
    }

    /// Resizes the exact mode's presentation without selecting an input handler.
    pub(super) fn resize(self, context: &mut ModeCtx<'_>, size: (u32, u32)) {
        use crate::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy | Self::View => copy::mode::window_copy_mode_resize(context, size),
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_resize(context, size),
            Self::Client => client::client_mode_state::window_client_mode_resize(context, size),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_resize(context, size),
            Self::Customize => customize::lifecycle::window_customize_mode_resize(context, size),
            Self::Switch => switch::window_switch_mode_resize(context, size),
            Self::Clock => clock::clock_mode::window_clock_resize(context, size),
            Self::Panes => panes::display_panes_mode_state::window_panes_mode_resize(context, size),
        }
    }

    /// Refreshes list presentations; other kinds have no maintenance update.
    pub(super) fn update(self, context: &mut ModeCtx<'_>) {
        use crate::mode::{buffer, client, customize, tree};
        match self {
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_update(context),
            Self::Client => client::client_mode_state::window_client_mode_update(context),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_update(context),
            Self::Customize => customize::lifecycle::window_customize_mode_update(context),
            Self::Copy | Self::View | Self::Switch | Self::Clock | Self::Panes => {}
        }
    }

    /// Refreshes cached copy/view selection styles without interpreting input.
    pub(super) fn style_changed(self, context: &mut ModeCtx<'_>) {
        use crate::mode::copy::copy_render_state::window_copy_mode_style_changed;
        match self {
            Self::Copy | Self::View => window_copy_mode_style_changed(context),
            Self::Tree
            | Self::Client
            | Self::Buffer
            | Self::Customize
            | Self::Switch
            | Self::Clock
            | Self::Panes => {}
        }
    }

    /// Adds copy/view presentation values to the caller's format tree.
    pub(crate) fn formats(
        self,
        panes: &PaneUiState,
        pane: PaneKey,
        options: OptionView<'_>,
        start_time_seconds: i64,
        tree: &mut FormatTree<'_>,
    ) {
        use crate::mode::copy::copy_render_state::window_copy_mode_formats;
        match self {
            Self::Copy | Self::View => {
                let state = panes
                    .copy_mode_state(pane)
                    .expect("copy mode state is installed");
                window_copy_mode_formats(&state.borrow(), options, start_time_seconds, tree);
            }
            Self::Tree
            | Self::Client
            | Self::Buffer
            | Self::Customize
            | Self::Switch
            | Self::Clock
            | Self::Panes => {}
        }
    }

    /// Resolves the live copy/view key table; other kinds handle keys directly.
    pub(super) fn key_table(self, context: &mut ModeCtx<'_>) -> Option<&'static str> {
        use crate::mode::copy::mode::window_copy_mode_key_table;
        match self {
            Self::Copy | Self::View => Some(window_copy_mode_key_table(context)),
            Self::Tree
            | Self::Client
            | Self::Buffer
            | Self::Customize
            | Self::Switch
            | Self::Clock
            | Self::Panes => None,
        }
    }

    /// Resolves immutable presentation metadata without selecting behaviour.
    pub(crate) fn metadata(self) -> &'static WindowModeDescriptor {
        use crate::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy => &copy::mode::WINDOW_COPY_MODE,
            Self::View => &copy::mode::WINDOW_VIEW_MODE,
            Self::Tree => &tree::window_tree_mode_state::WINDOW_TREE_MODE,
            Self::Client => &client::client_mode_state::WINDOW_CLIENT_MODE,
            Self::Buffer => &buffer::buffer_mode_state::WINDOW_BUFFER_MODE,
            Self::Customize => &customize::lifecycle::WINDOW_CUSTOMIZE_MODE,
            Self::Switch => &switch::WINDOW_SWITCH_MODE,
            Self::Clock => &clock::clock_mode::WINDOW_CLOCK_MODE,
            Self::Panes => &panes::display_panes_mode_state::WINDOW_PANES_MODE,
        }
    }

    /// Compares kinds without relying on metadata addresses.
    pub fn same_as(self, other: Self) -> bool {
        self == other
    }
}
