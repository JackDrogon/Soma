//! Prompt input delivery and the command prompts' input policies: the `status.c` side of tmux's prompt callbacks.

/// Installs command prompts and turns accepted input into queued commands.
pub mod command_prompt;
/// Applies confirm-before input policy using the client that opened the prompt.
pub mod confirm;
/// Delivers prompt input outside state borrows and restores or releases its continuation.
pub mod dispatch;
