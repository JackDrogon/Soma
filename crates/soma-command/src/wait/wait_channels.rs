use soma_error::error::Result;

use crate::command_borrow::CommandBorrow;

/// Wait-channel orchestration; state borrows end before queues or event sinks are changed.
#[derive(Clone, Copy)]
pub struct WaitChannels<'a> {
    command: CommandBorrow<'a>,
}

impl<'a> WaitChannels<'a> {
    /// Lends wait-channel inputs without retaining the role root or a storage guard.
    pub fn new(command: CommandBorrow<'a>) -> Self {
        Self {
            command,
        }
    }

    /// Resumes current waiters in FIFO order, or remembers one pending signal.
    pub fn signal(&self, name: &[u8]) {
        let command = self.command;
        let waiting_items = command
            .server()
            .wait()
            .with_records_mut(|state| state.signal(name));

        for waiter in waiting_items {
            waiter.complete();
        }
    }

    /// Transfers ownership to the oldest locker, or releases the lock when none remains.
    pub fn unlock(&self, name: &[u8]) -> Result<()> {
        let command = self.command;
        let waiting_item = command
            .server()
            .wait()
            .with_records_mut(|state| state.unlock(name))?;

        if let Some(waiter) = waiting_item {
            waiter.complete();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_waiter_ignores_later_signal() {
        use std::rc::Rc;

        use soma_queue::queue_owner::QueueOwner;
        use soma_test_harness::local_runtime;

        use crate::queue::queues::{self, CommandQueues};
        use crate::test_fixtures::{self, CommandFixture, IoFixture};

        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::new());
            let core = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            let command = core.command_borrow();
            test_fixtures::finish_loading(command, &mut driver.io_context());
            let item = command
                .command_state()
                .tasks()
                .append(command, None, b"wait-for", |cx, item| {
                    Box::pin(async move {
                        let receiver = cx
                            .step(move |command, _| {
                                let wait = command
                                    .server()
                                    .wait();
                                wait.with_records_mut(|state| state.wait(b"removed", item))
                                    .unwrap()
                            })
                            .await;

                        let _ = receiver.await;
                        Ok(())
                    })
                });
            assert_eq!(queues::cmdq_next(command, None, &mut driver.io_context()), 1);

            let queue = command
                .clients()
                .queue();
            queue.with_queue(QueueOwner::Global, |queue| queue.remove(item));
            CommandQueues::new(command).release_removed([*queue.remove_item(item)]);
            WaitChannels::new(command).signal(b"removed");

            assert_eq!(queues::cmdq_next(command, None, &mut driver.io_context()), 0);
            assert!(queue.with_queue(QueueOwner::Global, |queue| {
                queue
                    .items()
                    .is_empty()
            }));

            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod unlocking {
        use soma_error::error::Message;

        use super::*;

        /// Given no wait channel, when unlocked through the root view, then its raw name is reported.
        #[test]
        fn missing_channel_is_not_locked() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();

            // When
            let result = WaitChannels::new(core.command_borrow()).unlock(b"missing-\xff");

            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .message(),
                b"channel missing-\xff not locked",
                "unlock diagnostic changed"
            );
        }
    }
}
