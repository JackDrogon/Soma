use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll};

use soma_command::queue::command_task::CommandTask;
use soma_id::model_key::CommandTaskId;
use soma_turn::scope::Scope;

use crate::core::CoreState;
use crate::phases::COMMAND;

/// Lends role state to one command task per poll without keeping its owning root alive across waits.
pub(crate) struct CommandSession {
    root: Weak<CoreState>,
    id: CommandTaskId,
    task: CommandTask,
}

impl CommandSession {
    /// Transfers pending command work to its home phase; the command store owns cancellation from then on.
    pub(crate) fn admit_all(root: &Arc<CoreState>) {
        let tasks = root
            .command_borrow()
            .command_state()
            .tasks();
        while let Some(admitted) = tasks.take_admitted() {
            let mut scope = Scope::default();
            let session = Self {
                root: Arc::downgrade(root),
                id: admitted.id,
                task: admitted.task,
            };
            root.spawner()
                .spawn(&mut scope, "command", COMMAND, session);
            tasks.adopt(admitted.id, scope);
        }
    }
}

impl Future for CommandSession {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let session = self.get_mut();
        let Some(root) = session
            .root
            .upgrade()
        else {
            return Poll::Ready(());
        };
        let command = root.command_borrow();
        let mut io = root.server_io();
        let Poll::Ready(result) = session
            .task
            .poll_in(command, &mut io, context)
        else {
            return Poll::Pending;
        };
        command
            .command_state()
            .tasks()
            .finish(command, &mut io, session.id, result);
        Poll::Ready(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future;
    use std::rc::Rc;
    use std::task::Waker;

    use soma_test_harness::local_runtime;
    use soma_turn::scheduler::Scheduler;

    use super::*;
    use crate::core::test_support;
    use crate::phases::{FILE, PHASE_COUNT};

    #[test]
    fn admitted_work_runs_only_in_command_and_finishes_once() {
        local_runtime::run_local(|| async {
            let root = test_support::shared_core();
            let mut scheduler = Scheduler::new(PHASE_COUNT);
            root.install_scheduler(scheduler.spawner());
            // Only the observation is shared with the task; no role reference escapes a poll.
            let steps = Rc::new(Cell::new(0));
            let observed = Rc::clone(&steps);
            let tasks = root
                .command_borrow()
                .command_state()
                .tasks();
            tasks.spawn_detached(|cx| {
                Box::pin(async move {
                    cx.step(move |command, io| {
                        let _clients = command.clients();
                        io.request_core_turn();
                        observed.set(observed.get() + 1);
                    })
                    .await;
                    Ok(())
                })
            });

            CommandSession::admit_all(&root);
            CommandSession::admit_all(&root);
            scheduler.begin_turn();
            assert_eq!(scheduler.drain(FILE, 8), 0);
            assert_eq!(steps.get(), 0);
            assert_eq!(scheduler.drain(COMMAND, 8), 1);
            assert_eq!(steps.get(), 1);
            assert!(root.take_core_turn_request());
            scheduler.begin_turn();
            assert_eq!(scheduler.drain(COMMAND, 8), 0, "completion must retire the command scope");
        })
        .unwrap();
    }

    #[test]
    fn pending_session_releases_its_strong_root_and_ends_when_the_root_is_gone() {
        local_runtime::run_local(|| async {
            let root = test_support::shared_core();
            let scheduler = Scheduler::new(PHASE_COUNT);
            root.install_scheduler(scheduler.spawner());
            let tasks = root
                .command_borrow()
                .command_state()
                .tasks();
            tasks.spawn_detached(|_| Box::pin(future::pending()));
            let admitted = tasks
                .take_admitted()
                .unwrap();
            let mut session = CommandSession {
                root: Arc::downgrade(&root),
                id: admitted.id,
                task: admitted.task,
            };
            let mut context = Context::from_waker(Waker::noop());
            assert!(
                Pin::new(&mut session)
                    .poll(&mut context)
                    .is_pending()
            );
            drop(root);
            assert!(
                session
                    .root
                    .upgrade()
                    .is_none(),
                "a pending command retained its root"
            );
            assert!(
                Pin::new(&mut session)
                    .poll(&mut context)
                    .is_ready()
            );
        })
        .unwrap();
    }
}
