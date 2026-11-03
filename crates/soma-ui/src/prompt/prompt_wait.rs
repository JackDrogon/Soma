use soma_id::queue_item::QueueItemId;
use soma_turn::completion::{self, Completer, Completion};

/// A prompt's command context and take-once close signal, not a queue continuation.
pub struct PromptWait {
    item: QueueItemId,
    closed: Completer<()>,
}

impl PromptWait {
    /// Retains the insertion anchor and gives the command its close source.
    pub fn new(item: QueueItemId) -> (Self, Completion<()>) {
        let (closed, receiver) = completion::completion();
        (
            Self {
                item,
                closed,
            },
            receiver,
        )
    }

    /// Returns the context used to insert commands and update the invoking client's exit status.
    pub fn item(&self) -> QueueItemId {
        self.item
    }

    /// Publishes closure at the original callback point; a removed command needs no notification.
    pub fn close(self) {
        self.closed
            .complete(());
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::num::NonZeroU64;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn closure_publishes_once_without_owning_the_queue() {
        let item = QueueItemId::from_raw(NonZeroU64::MIN);
        let (waiting, mut closed) = PromptWait::new(item);
        assert_eq!(waiting.item(), item);
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(Pin::new(&mut closed).poll(&mut context), Poll::Pending);

        waiting.close();

        assert_eq!(Pin::new(&mut closed).poll(&mut context), Poll::Ready(Some(())));
        assert_eq!(Pin::new(&mut closed).poll(&mut context), Poll::Ready(None));
    }

    #[test]
    fn dropped_prompt_closes_the_source_without_a_callback() {
        let (waiting, mut closed) = PromptWait::new(QueueItemId::from_raw(NonZeroU64::MIN));

        drop(waiting);

        assert_eq!(Pin::new(&mut closed).poll(&mut Context::from_waker(Waker::noop())), Poll::Ready(None));
    }
}
