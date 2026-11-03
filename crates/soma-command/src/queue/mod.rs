//! Queue item ownership, shared command state and dispatch from tmux `cmd-queue.c`.

pub mod cmd_ctx;
pub mod cmd_cx;
pub mod command_pins;
/// Role-local source-file nesting and pending if-shell completion storage.
pub mod command_state;
pub mod command_task;
pub mod command_tasks;
pub mod command_timers;
mod continuations;
pub mod executor;
pub mod queue_item_handle;
/// Command admission, queue advancement and completion orchestration from `cmd-queue.c`.
pub mod queues;
pub mod task_cx;
