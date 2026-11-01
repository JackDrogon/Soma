/// Cursor motion, viewport acquisition and repaint decisions over the backing grid.
pub mod copy_cursor;
/// Character-jump directions, stopping rules and target decoding.
pub mod copy_jump;
/// Copy and view instance state with exclusive backing-screen ownership.
pub mod copy_mode_state;
/// Copy-mode line rendering, styles, line numbers and format projections.
pub mod copy_render_state;
/// Remembered searches, match counts, highlighting and directional scans.
pub mod copy_search;
/// Per-search literal or regular-expression matching with smart-case policy.
pub mod copy_search_pattern;
/// Selection anchors, unit expansion and projection into the visible screen.
pub mod copy_selection;
/// Pane-screen writing and scrollbar drag geometry for copy mode.
pub mod copy_view;
/// Grid text extraction and matching that preserve cell and wrapped-line boundaries.
pub mod grid_text;
/// Value-only policies for copy-mode selection, searching and viewport placement.
pub mod interaction;
/// Copy and view mode metadata, backing initialization and presentation lifecycle.
pub mod mode;
/// Buffered and direct-pane scrolling with exposed-row repair.
pub mod scroll;
/// Copy-state and backing-grid fixtures for this crate's tests.
#[cfg(test)]
pub(crate) mod test_fixtures;
