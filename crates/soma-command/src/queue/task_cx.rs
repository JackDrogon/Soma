//! Synchronous state steps for futures whose role inputs are lent only during a poll.

use std::cell::{Cell, RefCell};
use std::future::{self, Future};
use std::rc::Rc;
use std::task::Poll;

use soma_server::server_io::ServerIo;

use crate::command_borrow::CommandBorrow;

/// One synchronous state operation, unable to return a borrow of the lent role state.
pub(super) type Step = Box<dyn for<'r, 'i> FnOnce(CommandBorrow<'r>, &mut ServerIo<'i>)>;

/// Access to a task's next synchronous state step, not to the role root itself.
/// Role state is lent per poll and can never be held across an await.
#[derive(Clone, Default)]
pub struct TaskCx {
    // The handler future and CommandTask share exactly one parked synchronous step.
    step: Rc<RefCell<Option<Step>>>,
    // The command future records its wait boundary; the queue reads it after poll_in suspends.
    is_waiting: Rc<Cell<bool>>,
}

impl TaskCx {
    /// Marks only suspension inside the upstream WAIT boundary, not ordinary internal awaits.
    pub(super) async fn wait<T>(&self, source: impl Future<Output = T>) -> T {
        let mut source = std::pin::pin!(source);
        future::poll_fn(|context| {
            let result = source
                .as_mut()
                .poll(context);
            self.is_waiting
                .set(result.is_pending());
            result
        })
        .await
    }

    /// Whether the last poll suspended inside the command's explicit WAIT boundary.
    pub(super) fn is_waiting(&self) -> bool {
        self.is_waiting
            .get()
    }

    /// Parks an operation on first poll; the enclosing task runs it with this poll's role inputs.
    /// The owned result is returned on the next poll within the same `poll_in` call.
    pub fn step<R: 'static>(
        &self,
        action: impl for<'r, 'i> FnOnce(CommandBorrow<'r>, &mut ServerIo<'i>) -> R + 'static,
    ) -> impl Future<Output = R> {
        let step = Rc::clone(&self.step);
        // Only this wait and its parked action share the owned result, never role borrows.
        let result = Rc::new(RefCell::new(None));
        let output = Rc::clone(&result);
        let mut action: Option<Step> = Some(Box::new(move |command, io| {
            *output.borrow_mut() = Some(action(command, io));
        }));
        future::poll_fn(move |_| {
            if let Some(action) = action.take() {
                let previous = step
                    .borrow_mut()
                    .replace(action);
                assert!(previous.is_none(), "a command task may park only one step at a time");
                return Poll::Pending;
            }
            match result
                .borrow_mut()
                .take()
            {
                Some(result) => Poll::Ready(result),
                None => Poll::Pending,
            }
        })
    }

    /// Detaches the step before executing it, so role effects may park another step later.
    pub(super) fn take_step(&self) -> Option<Step> {
        self.step
            .borrow_mut()
            .take()
    }
}
