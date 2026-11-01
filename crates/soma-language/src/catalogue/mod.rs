//! Command metadata and pure argument rules, grouped by command family.

pub(crate) mod argument_rules;
/// Command metadata for storing, loading, saving and pasting buffers.
pub mod buffer;
/// Command metadata for selecting, locking, detaching and updating clients.
pub mod client;
/// Command metadata for messages, menus and popup-compatible floating panes.
pub mod display;
pub(crate) mod environment;
/// Command metadata for shell execution, configuration loading and channel synchronization.
pub mod flow;
/// Command metadata for defining, removing and listing key bindings.
pub mod key;
/// Command metadata for interactive chooser, clock, copy and customization modes.
pub mod mode;
/// Command metadata and argument-kind rules for options and hooks.
pub mod option;
/// Command metadata for pane creation, layout placement, content and input.
pub mod pane;
/// Command metadata for interactive prompts, confirmation and prompt history.
pub mod prompt;
/// Ordered command catalogue, spelling lookup and validated command-list insertion.
pub mod registration;
/// Command metadata for server lifecycle, access control and diagnostic listings.
pub mod server;
/// Command metadata for session creation, attachment, lookup and lifecycle.
pub mod session;
pub(crate) mod usage;
/// Command metadata for window links, selection, layout and lifecycle.
pub mod window;
