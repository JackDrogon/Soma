/// Paste-buffer selection, previews and editor state for choose-buffer mode.
pub mod buffer;
/// Attached-client selection and previews with explicit ownership of client pins.
pub mod client;
/// Pane clock rendering and its mode-owned refresh deadline.
pub mod clock;
/// Scrollback navigation, selection, searching and rendering for copy and view modes.
pub mod copy;
/// Option, environment and key-binding views for customize mode.
pub mod customize;
/// Immutable mode metadata and borrowed initialization, key and command inputs.
pub mod descriptor;
/// Exact pane-and-instance identities used to distinguish mode lifetimes.
pub mod id;
/// Closed mode identities and their presentation callback dispatch.
pub mod kind;
/// Shared tree-list models, navigation, previews and rendering for chooser modes.
pub mod list;
/// Live configuration, model and writer inputs borrowed during mode operations.
pub mod mode_borrow;
/// Per-instance callback access that supports reentrant mode dispatch.
pub mod mode_ctx;
/// Mode-stack transitions, presentation dispatch and deferred teardown effects.
pub mod modes;
/// Full-window pane previews and selection state for display-panes mode.
pub mod panes;
/// Shared mode-state ownership and exclusive screen transfer contracts.
pub mod state;
/// Fuzzy session and window selection with an incremental search prompt.
pub mod switch;
/// Screen-only fixtures for exercising mode stacks without production input handlers.
#[cfg(test)]
pub(crate) mod test_fixtures;
/// Session, window and pane hierarchy views for choose-tree mode.
pub mod tree;
/// Pane-owned mode entries retained while nested callbacks remain active.
pub mod window_mode_entry;
