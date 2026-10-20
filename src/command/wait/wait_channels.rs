use crate::command::CommandBorrow;
use crate::kernel::error::Result;

/// Wait-channel orchestration; state borrows end before queues or event sinks are changed.
#[derive(Clone, Copy)]
pub(crate) struct WaitChannels<'a> {
    command: CommandBorrow<'a>,
}

impl<'a> WaitChannels<'a> {
    /// Lends wait-channel inputs without retaining the role root or a storage guard.
    pub(crate) fn new(command: CommandBorrow<'a>) -> Self {
        Self {
            command,
        }
    }

    /// Resumes current waiters in FIFO order, or remembers one pending signal.
    pub(crate) fn signal(&self, name: &[u8]) {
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
    pub(crate) fn unlock(&self, name: &[u8]) -> Result<()> {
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
