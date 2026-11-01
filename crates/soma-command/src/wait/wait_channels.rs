use soma_kernel::error::Result;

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
        let clients = command.clients();
        let waiting_items = command
            .server()
            .wait()
            .with_records_mut(|state| state.signal(name));
        for item in waiting_items {
            clients
                .queue()
                .continue_item(item);
        }
    }

    /// Transfers ownership to the oldest locker, or releases the lock when none remains.
    pub fn unlock(&self, name: &[u8]) -> Result<()> {
        let command = self.command;
        let clients = command.clients();
        let waiting_item = command
            .server()
            .wait()
            .with_records_mut(|state| state.unlock(name))?;
        if let Some(item) = waiting_item {
            clients
                .queue()
                .continue_item(item);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod unlocking {
        use soma_kernel::error::Message;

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
