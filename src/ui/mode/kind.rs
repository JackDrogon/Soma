use std::ffi::CStr;

use crate::format::FormatTree;
use crate::kernel::model_key::PaneKey;
use crate::mux::options::OptionView;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::descriptor::{ModeProbe, WindowModeDescriptor, probe};
use crate::ui::pane_ui_state::PaneUiState;

/// Mode identity independent of its callbacks and of any pane instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModeKind {
    Copy,
    View,
    Tree,
    Client,
    Buffer,
    Customize,
    Switch,
    Clock,
    Panes,
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(ModeProbe),
}

impl ModeKind {
    /// Releases UI-owned mode resources after the caller ends the entry-store borrow.
    /// Returns redraw and zoom requests for immediate settlement by the caller.
    pub(in crate::ui::mode) fn free(
        self,
        context: &mut crate::ui::mode::ModeCtx<'_>,
    ) -> crate::ui::mode::ModeFreed {
        use crate::ui::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy | Self::View => {
                copy::mode::window_copy_mode_teardown(context);
                crate::ui::mode::ModeFreed::default()
            }
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_teardown(context),
            Self::Client => client::client_mode_state::window_client_mode_teardown(context),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_teardown(context),
            Self::Customize => customize::lifecycle::window_customize_mode_teardown(context),
            Self::Switch => switch::window_switch_mode_teardown(context),
            Self::Clock => {
                clock::clock_mode::window_clock_teardown(context);
                crate::ui::mode::ModeFreed::default()
            }
            Self::Panes => panes::display_panes_mode_state::window_panes_mode_teardown(context),
            Self::Probe(probe) => probe::free(probe, context),
        }
    }

    /// Resizes the exact mode's presentation without selecting an input handler.
    pub(in crate::ui::mode) fn resize(self, context: &mut ModeCtx<'_>, size: (u32, u32)) {
        use crate::ui::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy | Self::View => copy::mode::window_copy_mode_resize(context, size),
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_resize(context, size),
            Self::Client => client::client_mode_state::window_client_mode_resize(context, size),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_resize(context, size),
            Self::Customize => customize::lifecycle::window_customize_mode_resize(context, size),
            Self::Switch => switch::window_switch_mode_resize(context, size),
            Self::Clock => clock::clock_mode::window_clock_resize(context, size),
            Self::Panes => panes::display_panes_mode_state::window_panes_mode_resize(context, size),
            Self::Probe(probe) => probe::resize(probe, context, size),
        }
    }

    /// Refreshes list presentations; other kinds have no maintenance update.
    pub(in crate::ui::mode) fn update(self, context: &mut ModeCtx<'_>) {
        use crate::ui::mode::{buffer, client, customize, tree};
        match self {
            Self::Tree => tree::window_tree_mode_state::window_tree_mode_update(context),
            Self::Client => client::client_mode_state::window_client_mode_update(context),
            Self::Buffer => buffer::buffer_mode_state::window_buffer_mode_update(context),
            Self::Customize => customize::lifecycle::window_customize_mode_update(context),
            Self::Copy | Self::View | Self::Switch | Self::Clock | Self::Panes => {}
            Self::Probe(probe) => probe::update(probe, context),
        }
    }

    /// Refreshes cached copy/view selection styles without interpreting input.
    pub(in crate::ui::mode) fn style_changed(self, context: &mut ModeCtx<'_>) {
        use crate::ui::mode::copy::window_copy_mode_style_changed;
        match self {
            Self::Copy | Self::View => window_copy_mode_style_changed(context),
            Self::Tree
            | Self::Client
            | Self::Buffer
            | Self::Customize
            | Self::Switch
            | Self::Clock
            | Self::Panes => {}
            Self::Probe(probe) => probe::style_changed(probe, context),
        }
    }

    /// Adds copy/view presentation values to the caller's format tree.
    pub(in crate::ui) fn formats(
        self,
        panes: &PaneUiState,
        pane: PaneKey,
        options: OptionView<'_>,
        start_time_seconds: i64,
        tree: &mut FormatTree,
    ) {
        use crate::ui::mode::copy::window_copy_mode_formats;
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
            Self::Probe(probe) => probe::formats(probe, panes, pane, tree),
        }
    }

    /// Resolves the live copy/view key table; other kinds handle keys directly.
    pub(in crate::ui::mode) fn key_table(self, context: &mut ModeCtx<'_>) -> Option<&'static CStr> {
        use crate::ui::mode::copy::mode::window_copy_mode_key_table;
        match self {
            Self::Copy | Self::View => Some(window_copy_mode_key_table(context)),
            Self::Tree
            | Self::Client
            | Self::Buffer
            | Self::Customize
            | Self::Switch
            | Self::Clock
            | Self::Panes => None,
            Self::Probe(probe) => probe::key_table(probe, context),
        }
    }

    /// Resolves immutable presentation metadata without selecting behaviour.
    pub(crate) fn metadata(self) -> &'static WindowModeDescriptor {
        use crate::ui::mode::{buffer, client, clock, copy, customize, panes, switch, tree};
        match self {
            Self::Copy => &copy::WINDOW_COPY_MODE,
            Self::View => &copy::WINDOW_VIEW_MODE,
            Self::Tree => &tree::WINDOW_TREE_MODE,
            Self::Client => &client::WINDOW_CLIENT_MODE,
            Self::Buffer => &buffer::WINDOW_BUFFER_MODE,
            Self::Customize => &customize::lifecycle::WINDOW_CUSTOMIZE_MODE,
            Self::Switch => &switch::WINDOW_SWITCH_MODE,
            Self::Clock => &clock::WINDOW_CLOCK_MODE,
            Self::Panes => &panes::WINDOW_PANES_MODE,
            Self::Probe(probe) => probe::metadata(probe),
        }
    }

    /// Compares kinds without relying on metadata addresses.
    pub fn same_as(self, other: Self) -> bool {
        self == other
    }
}
