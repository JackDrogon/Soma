use std::mem;

use crate::app::core::CoreState;
use crate::command::cmd_queue::QueueItemId;
use crate::command::cmd_wait_for::ChannelNotLocked;
use crate::command::command_queues::CommandQueues;

/// Wait-channel orchestration; state borrows end before queues or event sinks are changed.
#[derive(Clone, Copy)]
pub(crate) struct WaitChannels<'a> {
    core: &'a CoreState,
}

impl<'a> WaitChannels<'a> {
    /// Borrows the role root for a wait-channel operation.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Removes an event waiter before resuming its queue and unregistering its sink.
    pub(crate) fn wake_event_waiter(&self, item: QueueItemId) {
        let Some(waiter) = self
            .core
            .with_wait_for(|state| state.take_event_waiter(item))
        else {
            return;
        };
        CommandQueues::new(self.core).continue_item(item);
        self.core
            .events()
            .remove_sink(waiter.sink);
    }

    /// Resumes current waiters in FIFO order, or remembers one pending signal.
    pub(crate) fn signal(&self, name: &[u8]) {
        let waiting_items = self
            .core
            .with_wait_for(|state| state.signal(name));
        for item in waiting_items {
            CommandQueues::new(self.core).continue_item(item);
        }
    }

    /// Transfers ownership to the oldest locker, or releases the lock when none remains.
    pub(crate) fn unlock(&self, name: &[u8]) -> Result<(), ChannelNotLocked> {
        let waiting_item = self
            .core
            .with_wait_for(|state| state.unlock(name))?;
        if let Some(item) = waiting_item {
            CommandQueues::new(self.core).continue_item(item);
        }
        Ok(())
    }

    /// Resumes event waiters, then channel waiters and lockers, and removes their registrations.
    pub(crate) fn flush(&self) {
        let event_items = self
            .core
            .with_wait_for(|state| mem::take(&mut state.event_items));
        for waiter in event_items {
            CommandQueues::new(self.core).continue_item(waiter.item);
            self.core
                .events()
                .remove_sink(waiter.sink);
        }
        let channels = self
            .core
            .with_wait_for(|state| mem::take(&mut state.channels));
        for (name, channel) in channels {
            for item in channel
                .waiters
                .into_iter()
                .chain(channel.lockers)
            {
                CommandQueues::new(self.core).continue_item(item);
            }
            crate::log_debug!("remove wait channel {}", crate::app::log::LogBytes::new(&name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod unlocking {
        use super::*;

        /// Given no wait channel, when unlocked through the root view, then the original error is returned.
        #[test]
        fn missing_channel_is_not_locked() {
            // Given
            let core = crate::app::core::test_core();

            // When
            let result = WaitChannels::new(&core).unlock(b"missing-\xff");

            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .to_string(),
                "channel not locked",
                "unlock diagnostic changed"
            );
        }
    }
}
