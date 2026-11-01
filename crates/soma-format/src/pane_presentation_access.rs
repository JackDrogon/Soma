//! Borrowed pane search presentation needed by format callbacks.

use std::cmp::Ordering;

use bstr::{BStr, BString};
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_kernel::model_key::PaneKey;
use soma_kernel::pane_mode_facts::PaneModeFacts;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_slots::companion_slots::CompanionSlots;

use crate::format_tree::FormatTree;

/// Default choose-buffer row template, also exposed by `buffer_mode_format`.
pub const WINDOW_BUFFER_DEFAULT_FORMAT: &str = "#{t/p:buffer_created}: #{buffer_sample}";
/// Default choose-client row template, also exposed by `client_mode_format`.
pub const WINDOW_CLIENT_DEFAULT_FORMAT: &str =
    "#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}";
/// Default choose-tree row template, also exposed by `tree_mode_format`.
pub const WINDOW_TREE_DEFAULT_FORMAT: &str = "#{?pane_format,#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}#{pane_current_command}#[fg=themelightgrey]#{pane_flags}#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: \"#{pane_title}\",},window_format,#{?window_marked_flag,#[fg=thememagenta],}#{window_name}#[fg=themelightgrey]#{window_flags}#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}}},: \"#{pane_title}\",},#[fg=themelightgrey]#{session_windows} windows#{?session_grouped, (group #{session_group}: #{session_group_list}),}#{?session_attached, (attached),}}";

/// Reads live pane presentation without caching values or exposing its UI owner.
pub trait PanePresentationAccess {
    /// Samples current mode facts at the status query point; stale pane keys return `None`.
    fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts>;
    /// Readers must not re-enter models, modes, formatting or I/O while the visible screen is borrowed.
    /// The visitor runs at most once at the lazy read point; missing panes are not visited.
    fn visit_visible_pane_screen(
        &self,
        mux: &MuxState,
        screens: &PaneScreenStore,
        pane: PaneKey,
        read: &mut dyn FnMut(&Screen),
    );
    /// Invokes the reader once; unregistered panes retain the empty projection `(None, false)`.
    /// Search bytes remain borrowed only for the call, and the reader must not re-enter mode storage.
    fn with_pane_search(&self, pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool));
    /// Samples mode-stack metadata for a live pane without running its defaults callback; stale keys yield `None`.
    fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary>;
    /// Reads the current mode only when a lazy format producer is evaluated.
    fn pane_mode_value(&self, pane: PaneKey, value: PaneModeValue, options: OptionView<'_>) -> Option<BString>;
    /// Reads a word from the scrolled backing grid, preserving its existing separator rules.
    /// Callers must have confirmed that the pane's current mode is copy or view.
    fn copy_word(&self, pane: PaneKey, separators: &[u8], x: u32, y: u32) -> Option<BString>;
    /// Reads line bytes from the scrolled backing grid.
    /// Callers must have confirmed that the pane's current mode is copy or view.
    fn copy_line(&self, pane: PaneKey, y: u32) -> Option<BString>;
    /// Reads the URI from the mode display, without applying its backing-grid scroll offset.
    /// Callers must have confirmed that the pane's current mode is copy or view.
    fn copy_hyperlink(&self, pane: PaneKey, x: u32, y: u32) -> Option<BString>;
    /// Ends the mode-storage borrow before invoking the current mode's existing format callback.
    fn add_pane_mode_defaults(
        &self,
        pane: PaneKey,
        options: OptionView<'_>,
        start_time_seconds: i64,
        tree: &mut FormatTree<'_>,
    );
    /// Compares live visible titles using already-borrowed screen companions, without reborrowing models/screens.
    fn compare_pane_titles(
        &self,
        screens: &CompanionSlots<PaneKey, PaneScreens>,
        left: PaneKey,
        right: PaneKey,
    ) -> Ordering;
}

/// Lazy copy/view-mode values, never snapshotted while constructing the format tree.
#[derive(Clone, Copy)]
pub enum PaneModeValue {
    /// Hyperlink URI under the cursor in the current mode's display.
    CursorHyperlink,
    /// Word under the cursor, split using the pane's configured word separators.
    CursorWord,
    /// Text of the backing-grid line under the current mode's cursor.
    CursorLine,
    /// Search-match text at the current mode's cursor in its backing grid.
    SearchMatch,
}

/// Format-facing stack count, copy/view classification and static current-mode name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneModeSummary {
    /// Number of modes currently on the pane's mode stack.
    pub count: usize,
    /// Classification of the current mode for copy/view-only format lookups.
    pub kind: PaneModeKind,
    /// Current mode descriptor's static name, or `None` for an empty stack.
    pub name: Option<&'static str>,
}

/// Only copy/view modes expose mouse text; other descriptors share the unsupported classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneModeKind {
    /// Copy mode, with cursor and selection access to the pane's backing text.
    Copy,
    /// View mode, exposing its generated output through the copy-mode text interface.
    View,
    /// No active mode, or a mode that does not support copy/view text lookups.
    Other,
}
