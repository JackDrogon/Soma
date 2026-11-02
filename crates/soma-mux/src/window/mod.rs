/// Pane border-status and scrollbar policy resolved from inherited options.
pub mod appearance;
/// Pane, window and link state bits retained from tmux's model flags.
pub mod flags;
/// Cell geometry snapshots and split-axis tags used by window layouts.
pub mod layout_types;
/// Pane model ownership, geometry, focus rules and pending lifecycle state.
pub mod pane;
/// Unobscured window-cell spans after accounting for overlapping panes and menus.
pub mod visible;
/// A session's indexed reference to a potentially shared window.
pub mod win_link;
/// Registry-borrowed link allocation, reordering and selection commits.
pub mod win_links_mut;
/// Window ownership, pane ordering, layout and zoom state.
pub mod window;
/// Registry-borrowed queries for window ownership and pane stacking.
pub mod window_registry;
/// Registry-borrowed commits to window and pane ordering.
pub mod window_registry_mut;
/// Window creation, retention, geometry and lifecycle data steps.
pub mod windows;

/// Session window-link ordering, history and selection-result values.
pub mod links;
/// Endpoint-close barriers and deferred actions owned by individual panes.
pub mod pane_close_set;
mod pane_records;
/// Registry-borrowed pane creation, retention and lifecycle admission.
pub mod pane_records_mut;
/// Caller-sampled byte-stream facts used by pane model rules.
pub mod pane_stream_facts;
/// Pane creation, input, resize and reclamation data steps.
pub mod panes;
/// Owned pipe replacement commands retained until endpoint closure completes.
pub mod pipe_command_request;
mod window_close_set;
/// Window-wide close barriers and serialized respawn or pane actions.
pub mod window_pending_lifecycle;

/// Default pixels per terminal cell on the horizontal axis when no size is reported.
pub const DEFAULT_XPIXEL: i32 = 16;
/// Default pixels per terminal cell on the vertical axis when no size is reported.
pub const DEFAULT_YPIXEL: i32 = 32;
/// Mode classifier for neither copy nor view mode, including other modes (`WINDOW_PANE_NO_MODE`).
pub const WINDOW_PANE_NO_MODE: i32 = 0;
/// Mode classifier for interactive copy mode (`WINDOW_PANE_COPY_MODE`).
pub const WINDOW_PANE_COPY_MODE: i32 = 1;
/// Mode classifier for output-view mode (`WINDOW_PANE_VIEW_MODE`).
pub const WINDOW_PANE_VIEW_MODE: i32 = 2;
/// Minimum pane extent along either axis in terminal cells (`PANE_MINIMUM`).
pub const MIN_PANE_SIZE: u32 = 1;
/// Maximum accepted pane extent along either axis in terminal cells (`PANE_MAXIMUM`).
pub const MAX_PANE_SIZE: u32 = 10000;
