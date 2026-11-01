pub(crate) mod buffer;
pub(crate) mod client;
pub(crate) mod clock;
/// Copy/view-mode commands and input effects from tmux `window-copy.c`.
pub mod copy;
pub(crate) mod customize;
/// Mode initializer, command and key handler dispatch outside the mode-store borrow.
pub mod dispatch;
/// Entering a window mode on a pane through its command-side initializer.
pub mod entry;
pub(crate) mod list;
pub mod panes;
pub(crate) mod switch;
pub(crate) mod tree;
