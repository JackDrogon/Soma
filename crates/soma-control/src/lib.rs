//! tmux control mode (`-C`/`-CC`): command lines in, framed replies, pane output and notifications out.

/// Live event, client and protocol-state inputs borrowed by control operations.
pub mod control_borrow;
/// Client notification fan-out, subscriptions and pane-output flow control from tmux `control.c`.
pub mod control_clients;
/// Command-response delimiters and their shared protocol identity.
pub mod control_guard;
mod control_output_queue;
mod control_replies;
/// Per-client reply queues, pane cursors and transport state from tmux `control.c`.
pub mod control_state;
/// Client-keyed ownership of control protocol state, separate from client storage.
pub mod control_store;
/// Monitor-change encoding for `%subscription-changed` notifications.
pub mod control_subscriptions;
mod output_message;
pub mod transport;

pub(crate) const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;

#[cfg(test)]
mod test_fixtures;
