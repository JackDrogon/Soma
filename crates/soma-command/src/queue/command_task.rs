//! A command future polled with temporary role inputs, including its parked state steps.

use std::task::{Context, Poll};

use soma_server::server_io::ServerIo;

use crate::command_borrow::CommandBorrow;
use crate::queue::executor::{CommandFuture, CommandResult};
use crate::queue::task_cx::TaskCx;

/// Owns the async handler and its single synchronous step slot, never the role root.
pub(super) struct CommandTask {
    future: CommandFuture,
    context: TaskCx,
}

impl CommandTask {
    /// Builds a handler with the step slot this task will service on every poll.
    pub(super) fn new(build: impl FnOnce(TaskCx) -> CommandFuture) -> Self {
        let context = TaskCx::default();
        Self {
            future: build(context.clone()),
            context,
        }
    }

    /// Runs parked steps before exposing `Pending`, keeping synchronous preparation inside initial framing.
    pub(super) fn poll_in(
        &mut self,
        command: CommandBorrow<'_>,
        io: &mut ServerIo<'_>,
        context: &mut Context<'_>,
    ) -> Poll<CommandResult> {
        loop {
            if let Poll::Ready(result) = self
                .future
                .as_mut()
                .poll(context)
            {
                return Poll::Ready(result);
            }
            let Some(step) = self
                .context
                .take_step()
            else {
                return Poll::Pending;
            };
            step(command, io);
        }
    }

    /// Whether suspension is at the command's explicit upstream WAIT boundary.
    pub(super) fn is_waiting(&self) -> bool {
        self.context
            .is_waiting()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future;
    use std::rc::Rc;
    use std::task::Waker;

    use super::*;
    use crate::test_fixtures::{self, IoFixture};

    #[test]
    fn parked_steps_run_before_exposing_pending_and_return_owned_results() {
        let owner = test_fixtures::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        // The test and handler share observations, not a role reference.
        let steps = Rc::new(Cell::new(0));
        let observed = Rc::clone(&steps);
        let mut task = CommandTask::new(|cx| {
            Box::pin(async move {
                let value = cx
                    .step(move |command, io| {
                        let _clients = command.clients();
                        io.request_core_turn();
                        observed.set(1);
                        41
                    })
                    .await;
                cx.step(move |_, _| assert_eq!(value + 1, 42))
                    .await;
                future::pending::<()>().await;
                Ok(())
            })
        });
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            task.poll_in(core.command_borrow(), &mut driver.io_context(), &mut context)
                .is_pending()
        );
        assert_eq!(steps.get(), 1, "the step must run within the first poll_in");
    }
}
