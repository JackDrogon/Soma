#[cfg(test)]
pub(crate) mod effects;
pub(crate) mod file_events;
pub(crate) mod registration;

use soma_command::queue::executor::Executor;
use soma_interaction::continuations;
use soma_interaction::prompt::dispatch;

/// The bindings the queue runs commands and owner continuations through, and client file transfers run each
/// command's file callback through; assembled into `CommandBorrow` once by the composition root.
pub static EXECUTOR: Executor =
    Executor::new(registration::dispatch, continuations::dispatch, file_events::dispatch, dispatch::deliver);
