//! Queue item ownership, shared command state and dispatch from tmux `cmd-queue.c`.

pub mod cmd_ctx;
/// Role-local source-file nesting and pending if-shell completion storage.
pub mod command_state;
mod continuations;
pub mod executor;
pub mod queue_item_handle;
/// Command admission, queue advancement and completion orchestration from `cmd-queue.c`.
pub mod queues;
