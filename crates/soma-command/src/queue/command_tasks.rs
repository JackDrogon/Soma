//! Admission and cancellation ownership for waiting commands and detached command work.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::task::{Context, Poll, Waker};

use soma_error::error::diagnostic;
use soma_id::model_key::{ClientKey, CommandTaskId};
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_log::log_bytes::LogBytes;
use soma_queue::continuation::Continuation;
use soma_queue::queue_item_batch::QueueItemBatch;
use soma_server::server_io::ServerIo;
use soma_slots::slot_map::SlotMap;
use soma_turn::scope::Scope;

use crate::command_borrow::CommandBorrow;
use crate::queue::command_task::CommandTask;
use crate::queue::executor::{CmdResult, CommandFailure, CommandFuture, CommandResult};
use crate::queue::queues::CommandQueues;
use crate::queue::task_cx::TaskCx;

/// A future transferred to the app for spawning in the command phase.
pub struct AdmittedTask {
    /// Identity used to adopt its scope and publish completion.
    pub id: CommandTaskId,
    /// Work polled with role inputs lent by the app.
    pub task: CommandTask,
}

/// Retains item identity as future ownership passes from admission to a scheduler scope.
struct Entry {
    item: Option<QueueItemId>,
    task: Option<CommandTask>,
    scope: Option<Scope>,
}

/// Owns pending admission and each admitted task's cancellation scope, not the role root.
#[derive(Default)]
pub struct CommandTasks {
    entries: RefCell<SlotMap<CommandTaskId, Entry>>,
    admission: RefCell<VecDeque<CommandTaskId>>,
}

impl CommandTasks {
    /// Retains work without admission until the inserted callback reaches its queue position.
    pub fn insert_after(
        &self,
        command: CommandBorrow<'_>,
        after: QueueItemId,
        name: &'static [u8],
        build: impl FnOnce(TaskCx, QueueItemId) -> CommandFuture,
    ) -> QueueItemId {
        self.register_queued(name, build, |batch| {
            command
                .clients()
                .admission()
                .insert_after(after, batch)
        })
    }

    /// Retains work until preceding items on the global or selected client's queue have run.
    pub fn append(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        name: &'static [u8],
        build: impl FnOnce(TaskCx, QueueItemId) -> CommandFuture,
    ) -> QueueItemId {
        self.register_queued(name, build, |batch| {
            command
                .clients()
                .admission()
                .append(client, batch)
        })
    }

    /// Couples a callback item to its future without admitting the future before that item is reached.
    fn register_queued(
        &self,
        name: &'static [u8],
        build: impl FnOnce(TaskCx, QueueItemId) -> CommandFuture,
        enqueue: impl FnOnce(QueueItemBatch) -> QueueItemId,
    ) -> QueueItemId {
        let id = self
            .entries
            .borrow_mut()
            .insert(Entry {
                item: None,
                task: None,
                scope: None,
            });
        let batch = QueueItemBatch::continuation(
            name,
            Continuation::Task {
                task: id,
            },
        );
        let item = enqueue(batch);

        let task = CommandTask::new(|cx| build(cx, item));
        let mut entries = self
            .entries
            .borrow_mut();
        let entry = entries
            .get_mut(id)
            .expect("a new queued task remains registered");
        entry.item = Some(item);
        entry.task = Some(task);

        item
    }

    /// Runs a callback's first poll without command framing; only a pending task enters admission.
    pub(super) fn start_queued(
        &self,
        command: CommandBorrow<'_>,
        io: &mut ServerIo<'_>,
        id: CommandTaskId,
    ) -> CmdResult {
        let (item, mut task) = {
            let mut entries = self
                .entries
                .borrow_mut();
            let Some(entry) = entries.get_mut(id) else {
                return Ok(QueueFlow::Normal);
            };
            let item = entry
                .item
                .expect("a queued task belongs to its callback item");
            let task = entry
                .task
                .take()
                .expect("a queued task starts once");
            (item, task)
        };
        let mut context = Context::from_waker(Waker::noop());
        match task.poll_in(command, io, &mut context) {
            Poll::Ready(result) => {
                self.entries
                    .borrow_mut()
                    .remove(id);
                match result {
                    Ok(()) => Ok(QueueFlow::Normal),
                    Err(failure) => Err(failure.report_if_needed(CommandQueues::new(command).item(item))),
                }
            }
            Poll::Pending => {
                self.entries
                    .borrow_mut()
                    .get_mut(id)
                    .expect("a pending callback remains registered")
                    .task = Some(task);
                self.admission
                    .borrow_mut()
                    .push_back(id);
                Ok(QueueFlow::Wait)
            }
        }
    }

    /// Queues work that outlives its command; detached futures report their own failures.
    pub fn spawn_detached(&self, build: impl FnOnce(TaskCx) -> CommandFuture) {
        self.admit(None, CommandTask::new(build));
    }

    /// Records ownership before the app transfers the future into the scheduler.
    pub(super) fn admit(&self, item: Option<QueueItemId>, task: CommandTask) {
        let id = self
            .entries
            .borrow_mut()
            .insert(Entry {
                item,
                task: Some(task),
                scope: None,
            });
        self.admission
            .borrow_mut()
            .push_back(id);
    }

    /// Transfers the oldest live admission; canceled entries are skipped.
    pub fn take_admitted(&self) -> Option<AdmittedTask> {
        loop {
            let id = self
                .admission
                .borrow_mut()
                .pop_front()?;
            let mut entries = self
                .entries
                .borrow_mut();
            if let Some(entry) = entries.get_mut(id) {
                let task = entry
                    .task
                    .take()
                    .expect("a task is admitted only once");
                return Some(AdmittedTask {
                    id,
                    task,
                });
            }
        }
    }

    /// Takes cancellation ownership after spawning; stale ids immediately drop the supplied scope.
    pub fn adopt(&self, id: CommandTaskId, scope: Scope) {
        let mut scope = Some(scope);
        {
            let mut entries = self
                .entries
                .borrow_mut();
            if let Some(entry) = entries.get_mut(id) {
                assert!(
                    entry
                        .scope
                        .is_none(),
                    "a command task adopts one scope"
                );
                entry.scope = scope.take();
            }
        }
        drop(scope);
    }

    /// Completes a closed wait outside its original control block, without error framing or group pruning.
    pub fn finish(
        &self,
        command: CommandBorrow<'_>,
        io: &mut ServerIo<'_>,
        id: CommandTaskId,
        result: CommandResult,
    ) {
        let entry = self
            .entries
            .borrow_mut()
            .remove(id);
        let Some(entry) = entry else { return };
        let item = entry.item;
        drop(entry);
        let Some(item) = item else {
            if let Err(CommandFailure::Report(error) | CommandFailure::Reported(error)) = result {
                soma_log::log_debug!("detached command: {}", LogBytes::new(diagnostic(&error).as_bytes()));
            }
            return;
        };
        if let Err(failure) = result {
            failure.report_if_needed(CommandQueues::new(command).item(item));
        }
        command
            .clients()
            .queue()
            .continue_item(item);
        io.request_core_turn();
    }

    /// Cancels an item's work before its queue record is dropped, outside the task store's borrow.
    pub(crate) fn cancel_item(&self, item: QueueItemId) {
        let removed: Vec<_> = {
            let mut entries = self
                .entries
                .borrow_mut();
            let ids: Vec<_> = entries
                .iter()
                .filter_map(|(id, entry)| (entry.item == Some(item)).then_some(id))
                .collect();
            ids.into_iter()
                .filter_map(|id| entries.remove(id))
                .collect()
        };
        drop(removed);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::{self, Future};
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll};

    use soma_client::client_flags::ClientFlags;
    use soma_error::error::CommandError;
    use soma_queue::queue_item::ItemLifecycle;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};
    use soma_test_harness::local_runtime;
    use soma_turn::scheduler::{Phase, Scheduler};

    use super::*;
    use crate::parser::entry;
    use crate::queue::command_pins::CommandPins;
    use crate::queue::queues::cmdq_next;
    use crate::test_fixtures::root::control;
    use crate::test_fixtures::{self, IoFixture};

    /// The test and future share only destruction evidence.
    struct TrackedFuture(Rc<Cell<bool>>);

    impl Future for TrackedFuture {
        type Output = CommandResult;

        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            Poll::Pending
        }
    }

    impl Drop for TrackedFuture {
        fn drop(&mut self) {
            self.0
                .set(true);
        }
    }

    #[test]
    fn cancel_item_drops_queued_future_and_cancels_adopted_scope() {
        let [item] = test_fixtures::completed_items();
        let tasks = CommandTasks::default();
        let dropped = Rc::new(Cell::new(false));
        let future = TrackedFuture(Rc::clone(&dropped));
        tasks.admit(Some(item), CommandTask::new(|_| Box::pin(future)));
        tasks.cancel_item(item);
        assert!(dropped.get());
        assert!(
            tasks
                .take_admitted()
                .is_none()
        );

        dropped.set(false);
        let future = TrackedFuture(Rc::clone(&dropped));
        tasks.admit(Some(item), CommandTask::new(|_| Box::pin(future)));
        let admitted = tasks
            .take_admitted()
            .unwrap();
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        let id = admitted.id;
        scheduler
            .spawner()
            .spawn(&mut scope, "command", Phase::new(0), async move {
                let _task = admitted.task;
                future::pending::<()>().await;
            });
        tasks.adopt(id, scope);
        tasks.cancel_item(item);
        assert!(!dropped.get(), "scope cancellation is reclaimed by the scheduler");
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert!(dropped.get());
    }

    #[test]
    fn stale_adoption_cancels_and_detached_work_survives_item_cancellation() {
        let [item] = test_fixtures::completed_items();
        let tasks = CommandTasks::default();
        let detached = Rc::new(Cell::new(false));
        let future = TrackedFuture(Rc::clone(&detached));
        tasks.spawn_detached(|_| Box::pin(future));
        tasks.cancel_item(item);
        let admitted = tasks
            .take_admitted()
            .unwrap();
        drop(admitted.task);
        assert!(detached.get());

        tasks.admit(Some(item), CommandTask::new(|_| Box::pin(async { Ok(()) })));
        let admitted = tasks
            .take_admitted()
            .unwrap();
        tasks.cancel_item(item);
        let dropped = Rc::new(Cell::new(false));
        let future = TrackedFuture(Rc::clone(&dropped));
        let mut scheduler = Scheduler::new(1);
        let mut scope = Scope::default();
        scheduler
            .spawner()
            .spawn(&mut scope, "stale", Phase::new(0), async move {
                let _ = future.await;
            });
        tasks.adopt(admitted.id, scope);
        scheduler.begin_turn();
        assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
        assert!(dropped.get());
    }

    #[test]
    fn finish_failures_preserve_reporting_policy_and_continue_without_pruning() {
        local_runtime::run_local(|| async {
            for failure in [
                CommandFailure::Report(CommandError::TargetCurrentUnavailable.into()),
                CommandFailure::Reported(CommandError::TargetCurrentUnavailable.into()),
            ] {
                let needs_report = matches!(&failure, CommandFailure::Report(_));
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let client = control::queued_client(&core);
                // Only a control client's replies are framed with %begin/%end.
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let state =
                    Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL | QueueStateFlags::NO_HOOKS));
                let list = entry::parse(command, b"display-message pending; wait-for -L tail", None).unwrap();
                command
                    .clients()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, Some(Rc::clone(&state))));
                // `append` returns the batch's last item; the async command is the first.
                let item = command
                    .clients()
                    .queue()
                    .with_queue(QueueOwner::Client(client), |queue| {
                        queue
                            .items()
                            .front()
                            .copied()
                    })
                    .unwrap();
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                let initial = control::replies(&core, client);
                assert_eq!(initial.len(), 2);
                assert!(initial[0].starts_with(b"%begin "));
                assert!(initial[1].starts_with(b"%end "));
                let tasks = command
                    .command_state()
                    .tasks();
                let admitted = tasks
                    .take_admitted()
                    .unwrap();
                driver.take_turn_requested();

                tasks.finish(command, &mut driver.io_context(), admitted.id, Err(failure));

                assert!(driver.take_turn_requested());
                assert_eq!(
                    command
                        .clients()
                        .queue()
                        .with_item(item, |item| item.lifecycle()),
                    ItemLifecycle::Fired
                );
                let replies = control::replies(&core, client);
                assert_eq!(replies[..initial.len()], initial);
                if needs_report {
                    assert_eq!(&replies[initial.len()..], [b"no current target".to_vec()]);
                } else {
                    assert_eq!(replies, initial, "an already reported failure must not write again");
                }
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
                // A repeated completion cannot report or continue again after its slot was removed.
                tasks.finish(
                    command,
                    &mut driver.io_context(),
                    admitted.id,
                    Err(CommandFailure::Report(CommandError::TargetCurrentUnavailable.into())),
                );
                assert!(!driver.take_turn_requested());
            }
        })
        .unwrap();
    }

    #[test]
    fn queued_task_runs_in_position_without_control_guards_or_group_pruning() {
        local_runtime::run_local(|| async {
            for outcome in [
                Ok(()),
                Err(CommandFailure::Report(CommandError::TargetCurrentUnavailable.into())),
                Err(CommandFailure::Reported(CommandError::TargetCurrentUnavailable.into())),
            ] {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let client = control::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let state =
                    Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL | QueueStateFlags::NO_HOOKS));
                let list = entry::parse(command, b"wait-for -L head; wait-for -L tail", None).unwrap();
                let queue = command
                    .clients()
                    .queue();
                let tail = command
                    .clients()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, Some(Rc::clone(&state))));
                let head = queue
                    .with_queue(QueueOwner::Client(client), |queue| {
                        queue
                            .items()
                            .front()
                            .copied()
                    })
                    .unwrap();
                let tasks = command
                    .command_state()
                    .tasks();
                let observed = Rc::clone(&state);
                let has_error = outcome.is_err();
                let item = tasks.insert_after(command, head, b"queued", move |cx, item| {
                    Box::pin(async move {
                        cx.step(move |command, _| {
                            assert_eq!(test_fixtures::recorded_runs(&observed, b"head"), 1);
                            assert_eq!(test_fixtures::recorded_runs(&observed, b"tail"), 0);
                            assert_eq!(
                                command
                                    .clients()
                                    .queue()
                                    .with_queue(QueueOwner::Client(client), |queue| queue
                                        .items()
                                        .front()
                                        .copied()),
                                Some(item)
                            );
                            if let Err(CommandFailure::Reported(error)) = &outcome {
                                CommandQueues::new(command)
                                    .item(item)
                                    .report(error);
                            }
                            outcome
                        })
                        .await
                    })
                });
                assert_eq!(
                    queue.with_queue(QueueOwner::Client(client), |queue| queue
                        .items()
                        .iter()
                        .copied()
                        .collect::<Vec<_>>()),
                    [head, item, tail]
                );
                assert!(
                    tasks
                        .take_admitted()
                        .is_none(),
                    "queued work cannot run before its position"
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 3);
                assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
                assert!(
                    tasks
                        .entries
                        .borrow()
                        .is_empty()
                );
                assert!(
                    tasks
                        .take_admitted()
                        .is_none()
                );
                let replies = control::replies(&core, client);
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.starts_with(b"%begin "))
                        .count(),
                    2
                );
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.starts_with(b"%end "))
                        .count(),
                    2
                );
                assert!(
                    !replies
                        .iter()
                        .any(|line| line.starts_with(b"%error "))
                );
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.as_slice() == b"no current target")
                        .count(),
                    usize::from(has_error)
                );
            }
        })
        .unwrap();
    }

    #[test]
    fn pending_queued_task_is_admitted_once_then_continues_on_finish() {
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            let command = core.command_borrow();
            let state = Rc::new(QueueState::default());
            let anchor = command
                .clients()
                .admission()
                .append(None, test_fixtures::empty_command(command.clients()));
            let list = entry::parse(command, b"wait-for -L tail", None).unwrap();
            command
                .clients()
                .admission()
                .append(None, cmdq_get_command(list, Some(Rc::clone(&state))));
            let tasks = command
                .command_state()
                .tasks();
            // The test controls only completion readiness, never shared role state.
            let is_ready = Rc::new(Cell::new(false));
            let readiness = Rc::clone(&is_ready);
            let item = tasks.insert_after(command, anchor, b"pending callback", |cx, _| {
                Box::pin(async move {
                    cx.step(|_, _| ())
                        .await;
                    future::poll_fn(move |_| {
                        if readiness.get() {
                            Poll::Ready(Ok(()))
                        } else {
                            Poll::Pending
                        }
                    })
                    .await
                })
            });
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
            assert_eq!(
                command
                    .clients()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Waiting
            );
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 0);
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
            let mut admitted = tasks
                .take_admitted()
                .unwrap();
            assert!(
                tasks
                    .take_admitted()
                    .is_none()
            );
            is_ready.set(true);
            let Poll::Ready(result) = admitted
                .task
                .poll_in(command, &mut driver.io_context(), &mut Context::from_waker(Waker::noop()))
            else {
                panic!("the queued callback must finish when its wait is ready");
            };
            tasks.finish(command, &mut driver.io_context(), admitted.id, result);
            assert_eq!(
                command
                    .clients()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Fired
            );
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
            assert!(
                tasks
                    .entries
                    .borrow()
                    .is_empty()
            );
        })
        .unwrap();
    }

    #[test]
    fn removing_queued_item_drops_its_future_and_ignores_stale_start_and_finish() {
        let owner = test_fixtures::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        let command = core.command_borrow();
        let queue = command
            .clients()
            .queue();
        let anchor = command
            .clients()
            .admission()
            .append(None, test_fixtures::empty_command(command.clients()));
        let tasks = command
            .command_state()
            .tasks();
        let dropped = Rc::new(Cell::new(false));
        let future = TrackedFuture(Rc::clone(&dropped));
        let item = tasks.insert_after(command, anchor, b"cancelled callback", |_, _| Box::pin(future));
        let id = tasks
            .entries
            .borrow()
            .keys()
            .next()
            .unwrap();
        assert!(!dropped.get());
        queue.with_queue(QueueOwner::Global, |queue| queue.remove(item));
        CommandQueues::new(command).release_removed([*queue.remove_item(item)]);
        assert!(dropped.get());
        assert!(
            tasks
                .take_admitted()
                .is_none()
        );
        assert_eq!(
            tasks
                .start_queued(command, &mut driver.io_context(), id)
                .unwrap(),
            QueueFlow::Normal
        );
        driver.take_turn_requested();
        tasks.finish(
            command,
            &mut driver.io_context(),
            id,
            Err(CommandFailure::Report(CommandError::TargetCurrentUnavailable.into())),
        );
        assert!(!driver.take_turn_requested());
        assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
    }

    #[test]
    fn removing_an_appended_task_returns_its_session_pin_only_at_the_safe_boundary() {
        use soma_mux::deferred_free::DeferredFree;
        use soma_mux::session::sessions::Sessions;

        let core = test_fixtures::test_core();
        let command = core.command_borrow();
        let session = test_fixtures::indexed_session(command.mux(), b"queued-copy-cancel", 0, 0);
        let sessions = Sessions::new(command.mux());
        let pins = CommandPins::retain(command, None, Some(session), b"copy job");
        let tasks = command
            .command_state()
            .tasks();
        let item = tasks.append(command, None, b"window_copy_job_start", |_, _| {
            Box::pin(async move {
                drop(pins);
                panic!("removed work must never start");
            })
        });
        sessions.unpin(session, b"fixture");
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_none()
        );

        let queue = command
            .clients()
            .queue();
        queue.with_queue(QueueOwner::Global, |queue| queue.remove(item));
        CommandQueues::new(command).release_removed([*queue.remove_item(item)]);
        assert!(
            tasks
                .entries
                .borrow()
                .is_empty()
        );
        assert!(
            tasks
                .take_admitted()
                .is_none()
        );
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_none()
        );
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);

        command
            .command_state()
            .apply_releases(command);

        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_some()
        );
    }
}
