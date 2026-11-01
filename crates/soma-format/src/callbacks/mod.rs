mod buffer;
mod client;
/// Builtin format names, callback dispatch and typed value lookup.
pub mod format_table;
mod mouse;
pub(super) mod pane;
/// Builtin callbacks exposing grid contents, cursor state and terminal modes.
pub mod screen;
mod server;
mod session;
mod window;
