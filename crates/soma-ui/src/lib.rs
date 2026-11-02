//! Presentation: window modes, prompts, menus, popups, the status line and screen redraw.

/// Menu overlays, their commands and continuation state above pane content.
pub mod overlay;

pub(crate) mod box_drawing;
pub mod client_view;
/// Role-owned storage for each client's presentation state.
pub mod client_view_store;
/// Drawing expanded `#[...]`-styled format text onto a screen, with alignment lists and mouse ranges (tmux
/// `format-draw.c`).
pub mod format_draw;
/// Pane mode state, chooser views and presentation lifecycle dispatch.
pub mod mode;
/// Pane presentation state, prompts, editor completions and visible-screen selection.
pub mod pane;
/// Role-owned pane presentation storage and format-query projections.
pub mod pane_ui_state;
/// Editable prompts, history, continuation ownership and rendering.
pub mod prompt;
/// Window scenes and drawing of pane contents, status and borders.
pub mod redraw;
/// Routes emulator drawing to eligible clients and schedules presentation updates.
pub mod screen_dispatch;
/// Named ordering policies and sorted snapshots for presentation lists.
pub mod sort;
/// Client status screens, messages, prompts and refresh handling.
pub mod status;
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
/// Live presentation dependencies borrowed from the composition root.
pub mod ui_borrow;
pub mod ui_timer;
pub mod window_ui;
/// Role-owned storage for each window's presentation state.
pub mod window_ui_state;
