//! Item-owned futures and background work, polled directly by the command queues.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::task::{Context, Poll, Waker};

use soma_error::error::diagnostic;
use soma_id::model_key::{BackgroundTaskId, ClientKey};
use soma_id::queue_item::QueueItemId;
use soma_log::log_bytes::LogBytes;
use soma_queue::continuation::Continuation;
use soma_queue::queue_item_batch::QueueItemBatch;
use soma_server::server_io::ServerIo;
use soma_slots::slot_map::SlotMap;
use soma_turn::wake_set::WakeSet;

use crate::command_borrow::CommandBorrow;
use crate::queue::command_task::CommandTask;
use crate::queue::executor::{CommandFailure, CommandFuture};
use crate::queue::task_cx::TaskCx;

/// Poll inputs retained with an item, including the client selected before its first poll.
pub(super) struct ItemTask {
    /// The item's future, taken out of storage while command effects run.
    pub(super) task: CommandTask,
    /// Records this item's wake without executing command code.
    pub(super) waker: Waker,
    /// Preserves the success-hook fallback even for a clientless command.
    pub(super) completion_client: Option<ClientKey>,
}

/// Owns item and background futures, never the role root or a separate command scheduler.
#[derive(Default)]
pub struct CommandTasks {
    items: RefCell<BTreeMap<QueueItemId, ItemTask>>,
    item_wakes: WakeSet<QueueItemId>,
    background: RefCell<SlotMap<BackgroundTaskId, Option<CommandTask>>>,
    background_wakes: WakeSet<BackgroundTaskId>,
}

impl CommandTasks {
    /// Retains work until the inserted callback reaches its queue position.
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

    /// Registers the future under its callback item's identity before any queue poll can reach it.
    fn register_queued(
        &self,
        name: &'static [u8],
        build: impl FnOnce(TaskCx, QueueItemId) -> CommandFuture,
        enqueue: impl FnOnce(QueueItemBatch) -> QueueItemId,
    ) -> QueueItemId {
        let batch = QueueItemBatch::continuation(name, Continuation::Task);
        let item = enqueue(batch);
        let task = CommandTask::new(|cx| build(cx, item));

        self.insert_item(item, task, None);

        item
    }

    /// Stores an async command before the queue performs its first poll.
    pub(super) fn insert_item(
        &self,
        item: QueueItemId,
        task: CommandTask,
        completion_client: Option<ClientKey>,
    ) {
        self.put_item(
            item,
            ItemTask {
                task,
                waker: self
                    .item_wakes
                    .waker(item),
                completion_client,
            },
        );
    }

    /// Ends the storage borrow before a poll can reenter command state.
    pub(super) fn take_item(&self, item: QueueItemId) -> ItemTask {
        self.items
            .borrow_mut()
            .remove(&item)
            .expect("a polled item owns its future")
    }

    /// Returns a suspended future to its item without consuming wakes raised during its poll.
    pub(super) fn put_item(&self, item: QueueItemId, task: ItemTask) {
        let previous = self
            .items
            .borrow_mut()
            .insert(item, task);
        assert!(previous.is_none(), "an item owns only one future");
    }

    /// Applies wake facts before the queue examines its front item.
    pub(super) fn apply_item_wakes(&self, command: CommandBorrow<'_>) {
        for item in self
            .item_wakes
            .take_woken()
        {
            command
                .clients()
                .queue()
                .wake_item(item);
        }
    }

    /// Queues work that outlives its command; the next drain pass performs its first poll.
    pub fn spawn_detached(&self, build: impl FnOnce(TaskCx) -> CommandFuture) {
        let task = CommandTask::new(build);
        let id = self
            .background
            .borrow_mut()
            .insert(Some(task));

        self.background_wakes
            .waker(id)
            .wake();
    }

    /// Registers the driver with both inboxes, without consuming either set of wake facts.
    pub fn poll_woken(&self, context: &mut Context<'_>) -> Poll<()> {
        let items = self
            .item_wakes
            .poll_woken(context);
        let background = self
            .background_wakes
            .poll_woken(context);
        if items.is_ready() || background.is_ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    /// Polls each background wake once in wake order; self-wakes remain for the next pass.
    pub(super) fn run_background(&self, command: CommandBorrow<'_>, io: &mut ServerIo<'_>) -> u32 {
        let mut finished = 0;
        for id in self
            .background_wakes
            .take_woken()
        {
            finished += u32::from(self.poll_background(command, io, id));
        }
        finished
    }

    /// Keeps the slot identity stable while ending its borrow before every task poll and destructor.
    fn poll_background(&self, command: CommandBorrow<'_>, io: &mut ServerIo<'_>, id: BackgroundTaskId) -> bool {
        let task = self
            .background
            .borrow_mut()
            .get_mut(id)
            .and_then(Option::take);
        let Some(mut task) = task else {
            return false;
        };
        let waker = self
            .background_wakes
            .waker(id);
        let mut context = Context::from_waker(&waker);

        let Poll::Ready(result) = task.poll_in(command, io, &mut context) else {
            *self
                .background
                .borrow_mut()
                .get_mut(id)
                .expect("a polled background slot remains live") = Some(task);
            return false;
        };

        self.background
            .borrow_mut()
            .remove(id);
        if let Err(CommandFailure::Report(error) | CommandFailure::Reported(error)) = result {
            soma_log::log_debug!("detached command: {}", LogBytes::new(diagnostic(&error).as_bytes()));
        }
        true
    }

    /// Cancels an item's work before its queue record is dropped, outside the task store's borrow.
    pub(crate) fn cancel_item(&self, item: QueueItemId) {
        let removed = self
            .items
            .borrow_mut()
            .remove(&item);
        drop(removed);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::Future;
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
    use soma_turn::completion;

    use super::*;
    use crate::parser::entry;
    use crate::queue::command_pins::CommandPins;
    use crate::queue::executor::CommandResult;
    use crate::queue::queues::{CommandQueues, cmdq_next, run_background};
    use crate::test_fixtures::root::control;
    use crate::test_fixtures::{self, CommandFixture, IoFixture, async_waits};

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
    fn cancel_item_drops_queued_future_and_ignores_later_wakes() {
        let [item] = test_fixtures::completed_items();
        let tasks = CommandTasks::default();
        let dropped = Rc::new(Cell::new(false));
        let future = TrackedFuture(Rc::clone(&dropped));
        tasks.insert_item(item, CommandTask::new(|_| Box::pin(future)), None);
        let waker = tasks
            .items
            .borrow()
            .get(&item)
            .unwrap()
            .waker
            .clone();
        tasks.cancel_item(item);
        assert!(dropped.get());

        waker.wake();
        let core = test_fixtures::test_core();
        tasks.apply_item_wakes(core.command_borrow());
        assert!(
            tasks
                .items
                .borrow()
                .is_empty()
        );
        assert!(
            !tasks
                .item_wakes
                .has_woken()
        );
    }

    #[test]
    fn background_work_survives_item_cancellation_and_is_polled_only_when_woken() {
        let [item] = test_fixtures::completed_items();
        let owner = test_fixtures::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        let command = core.command_borrow();
        let tasks = command
            .command_state()
            .tasks();
        let (send, receive) = completion::completion();
        // The task and test share observations only, not role state.
        let steps = Rc::new(Cell::new(0));
        let observed = Rc::clone(&steps);
        let completed = Rc::clone(&steps);
        tasks.spawn_detached(|cx| {
            Box::pin(async move {
                cx.step(move |_, _| observed.set(1))
                    .await;
                receive
                    .await
                    .unwrap();
                cx.step(move |_, _| completed.set(2))
                    .await;
                Ok(())
            })
        });
        tasks.cancel_item(item);

        assert_eq!(run_background(command, &mut driver.io_context()), 0);
        assert_eq!(steps.get(), 1);
        assert_eq!(run_background(command, &mut driver.io_context()), 0);
        assert_eq!(
            tasks
                .background
                .borrow()
                .len(),
            1
        );
        assert!(!send.is_abandoned());
        send.complete(());
        assert_eq!(run_background(command, &mut driver.io_context()), 1);
        assert_eq!(steps.get(), 2);
        assert!(
            tasks
                .background
                .borrow()
                .is_empty()
        );
        assert_eq!(run_background(command, &mut driver.io_context()), 0);
    }

    #[test]
    fn finish_failures_preserve_reporting_policy_and_continue_without_pruning() {
        local_runtime::run_local(|| async {
            for mode in ["wait-error", "wait-reported"] {
                let owner = Rc::new(CommandFixture::with_executor(&async_waits::EXECUTOR));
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
                let text = format!("display-message {mode}; wait-for -L tail");
                let list = entry::parse(command, text.as_bytes(), None).unwrap();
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
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                let initial = control::replies(&core, client);
                assert_eq!(initial.len(), 2);
                assert!(initial[0].starts_with(b"%begin "));
                assert!(initial[1].starts_with(b"%end "));
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert_eq!(
                    command
                        .clients()
                        .queue()
                        .with_item(item, |item| item.lifecycle()),
                    ItemLifecycle::Waiting
                );
                assert_eq!(control::replies(&core, client), initial, "waking never executes inline");

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                let replies = control::replies(&core, client);
                assert_eq!(replies[..initial.len()], initial);
                assert_eq!(replies[initial.len()], b"no current target", "{mode}: report exactly once");
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.as_slice() == b"no current target")
                        .count(),
                    1
                );
                assert!(
                    !replies
                        .iter()
                        .any(|line| line.starts_with(b"%error "))
                );
                assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(control::replies(&core, client), replies, "a completed future cannot report twice");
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
                assert_eq!(
                    tasks
                        .items
                        .borrow()
                        .len(),
                    1,
                    "queued work remains owned until its position"
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 3);
                assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
                assert!(
                    tasks
                        .items
                        .borrow()
                        .is_empty()
                );
                assert!(
                    !tasks
                        .item_wakes
                        .has_woken()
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
    fn pending_queued_task_runs_once_then_continues_on_wake() {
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
            let (send, receive) = completion::completion();
            let item = tasks.insert_after(command, anchor, b"pending callback", |cx, _| {
                Box::pin(async move {
                    cx.step(|_, _| ())
                        .await;
                    receive
                        .await
                        .unwrap();
                    Ok(())
                })
            });
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 2);
            assert_eq!(
                command
                    .clients()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Waiting
            );
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 0);
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
            assert_eq!(
                tasks
                    .items
                    .borrow()
                    .len(),
                1
            );
            assert!(!send.is_abandoned());
            send.complete(());
            assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 2);
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 1);
            assert!(
                tasks
                    .items
                    .borrow()
                    .is_empty()
            );
        })
        .unwrap();
    }

    #[test]
    fn removing_waiting_item_drops_its_future_and_ignores_stale_wake() {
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
        let waker = tasks
            .items
            .borrow()
            .get(&item)
            .unwrap()
            .waker
            .clone();
        assert!(!dropped.get());
        assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 2);
        assert_eq!(queue.with_item(item, |item| item.lifecycle()), ItemLifecycle::Waiting);
        queue.with_queue(QueueOwner::Global, |queue| queue.remove(item));
        CommandQueues::new(command).release_removed([*queue.remove_item(item)]);
        assert!(dropped.get());
        waker.wake();
        assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
        assert!(
            tasks
                .items
                .borrow()
                .is_empty()
        );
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
                .items
                .borrow()
                .is_empty()
        );
        assert!(
            !tasks
                .item_wakes
                .has_woken()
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
