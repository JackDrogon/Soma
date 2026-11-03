#[cfg(test)]
pub(crate) mod effects;
pub(crate) mod registration;

use soma_command::queue::executor::Executor;
use soma_interaction::continuations;
use soma_interaction::prompt::dispatch;

/// The queue's command, owner-continuation and prompt bindings, assembled once by the composition root.
pub static EXECUTOR: Executor =
    Executor::new(registration::dispatch, continuations::dispatch, dispatch::deliver)
        .with_async(registration::async_command);
