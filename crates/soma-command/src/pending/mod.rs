//! Work a command started that the queue, a client file transfer or a job finishes later,
//! and the stores that own it until then (tmux's `cmd_*_data` structures).

/// Client file-transfer continuations and their data, completion and write-progress delivery.
pub mod file_operation;
/// Owned terminal file payloads and the command's single completion wait.
pub mod file_wait;
/// Client stdin streamed into a pane (`split-window -I`, `display-popup` input) until end of file.
pub mod pane_input;
