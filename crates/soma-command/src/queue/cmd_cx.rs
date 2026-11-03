//! Async handler inputs: owned dispatch snapshots and synchronous state steps.

use std::future::Future;
use std::rc::Rc;

use soma_id::queue_item::QueueItemId;

use crate::queue::cmd_ctx::{CmdCtx, CommandSnapshot};
use crate::queue::task_cx::TaskCx;

/// A command's dispatch snapshot without a role borrow across any await.
#[derive(Clone)]
pub struct CmdCx {
    task: TaskCx,
    item: QueueItemId,
    // The async handler and each state step share the same immutable dispatch snapshot.
    snapshot: Rc<CommandSnapshot>,
}

impl CmdCx {
    /// Waits like upstream CMD_RETURN_WAIT: a pending source ends the command's control block.
    /// Ordinary awaits keep the block open until the command returns.
    pub async fn wait<T>(&self, source: impl Future<Output = T>) -> T {
        self.task
            .wait(source)
            .await
    }

    /// Captures the resolved dispatch inputs before the first handler poll.
    pub(super) fn new(task: TaskCx, item: QueueItemId, snapshot: CommandSnapshot) -> Self {
        Self {
            task,
            item,
            snapshot: Rc::new(snapshot),
        }
    }

    /// Lends the existing synchronous handler helpers for one state operation.
    pub fn step<R: 'static>(
        &self,
        action: impl for<'r, 'i> FnOnce(&mut CmdCtx<'r, 'i>) -> R + 'static,
    ) -> impl Future<Output = R> {
        let snapshot = Rc::clone(&self.snapshot);
        let item = self.item;
        self.task
            .step(move |command, io| {
                let mut context = CmdCtx::new(command, item, (*snapshot).clone(), io);
                action(&mut context)
            })
    }

    /// Returns the state-step interface for work that outlives this command.
    pub fn task(&self) -> &TaskCx {
        &self.task
    }

    /// Identifies the queue item retained while the foreground command waits.
    pub fn item(&self) -> QueueItemId {
        self.item
    }
}
