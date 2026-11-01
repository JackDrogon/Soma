use std::collections::VecDeque;
use std::rc::Rc;

use soma_kernel::error::Error;
use soma_language::cmd_list::CmdList;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::queue_item::{QueueItem, QueueItemKind};
use crate::continuation::Continuation;
use crate::queue_state::QueueState;

/// Items created together but not yet attached to a queue.
/// Resource-bearing batches must be admitted or explicitly cancelled by queue orchestration.
#[must_use]
pub struct QueueItemBatch(VecDeque<Box<QueueItem>>);

impl QueueItemBatch {
    /// Borrows unqueued items without changing their admission or cancellation responsibility.
    #[cfg(test)]
    pub fn items(&self) -> &VecDeque<Box<QueueItem>> {
        &self.0
    }

    /// Mutably borrows unqueued items before admission or explicit cancellation.
    #[cfg(test)]
    pub fn items_mut(&mut self) -> &mut VecDeque<Box<QueueItem>> {
        &mut self.0
    }

    /// Transfers the unqueued items to admission or explicit cancellation.
    pub fn into_inner(self) -> VecDeque<Box<QueueItem>> {
        self.0
    }

    /// An unqueued, once-only continuation with the original callback's copied log name.
    /// Resource tokens remain owned until admission or explicit cancellation.
    pub fn continuation(name: &[u8], continuation: Continuation) -> Self {
        let state = QueueState::default();
        let item = QueueItem::allocate(
            c_string_bytes(name),
            QueueItemKind::Continuation(Some(continuation)),
            0,
            Rc::new(state),
        );
        Self(VecDeque::from([item]))
    }
}

/// An unqueued batch with one item per command, sharing `state` (a new one when
/// none); an empty list gives a single callback that does nothing.
/// Port of `cmdq_get_command()`; each item retains its list and shared state.
pub fn cmdq_get_command(list: Rc<CmdList>, state: Option<Rc<QueueState>>) -> QueueItemBatch {
    if list
        .commands()
        .is_empty()
    {
        return QueueItemBatch::continuation(b"cmdq_empty_command", Continuation::EmptyCommand);
    }
    let state = match state {
        Some(state) => state,
        None => Rc::new(QueueState::default()),
    };
    let mut batch = QueueItemBatch(VecDeque::with_capacity(
        list.commands()
            .len(),
    ));
    for (index, command) in list
        .commands()
        .iter()
        .enumerate()
    {
        let item = QueueItem::allocate(
            command
                .entry()
                .name
                .as_bytes(),
            QueueItemKind::Command {
                list: Rc::clone(&list),
                index,
            },
            command.group(),
            Rc::clone(&state),
        );
        soma_platform::log_debug!(
            "cmdq_get_command: {} group {}",
            LogBytes::new(
                item.name()
                    .as_slice()
            ),
            item.group(),
        );
        batch
            .0
            .push_back(item);
    }
    batch
}

/// An unqueued callback that reports `error` for its client when the queue reaches it.
/// Port of `cmdq_get_error()`; reporting succeeds without pruning the callback's group.
pub fn cmdq_get_error(error: Error) -> QueueItemBatch {
    QueueItemBatch::continuation(
        b"cmdq_error_callback",
        Continuation::ReportError {
            error,
        },
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_items_retain_the_original_list_and_state_until_each_owner_drops() {
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::list_group_issuer::ListGroupIssuer;
        use soma_text::width::width_table::WidthTable;

        use super::*;

        let groups = ListGroupIssuer::new();
        let widths = Rc::new(WidthTable::default());
        let mut list = CmdList::new(&groups, &widths);
        for word in ["first", "second"] {
            let mut words = [ArgValue::from("set-buffer"), ArgValue::from(word)];
            registration::append_parsed(&mut list, &mut words, None, 0, Default::default()).unwrap();
        }
        let list = Rc::new(list);
        let state = Rc::new(QueueState::default());
        let mut batch = cmdq_get_command(Rc::clone(&list), Some(Rc::clone(&state)));
        assert_eq!(
            batch
                .0
                .len(),
            2
        );
        assert_eq!((Rc::strong_count(&list), Rc::strong_count(&state)), (3, 3));
        for (expected_index, item) in batch
            .0
            .iter()
            .enumerate()
        {
            let QueueItemKind::Command {
                list: retained,
                index,
            } = item.kind()
            else {
                panic!("a nonempty list must produce command items");
            };
            assert!(Rc::ptr_eq(retained, &list));
            assert_eq!(*index, expected_index);
            assert!(Rc::ptr_eq(item.state(), &state));
            assert_eq!(item.group(), list.commands()[expected_index].group());
            assert_eq!(item.queue_owner(), None, "batch construction must not attach a queue");
        }

        drop(
            batch
                .0
                .pop_front()
                .unwrap(),
        );
        assert_eq!((Rc::strong_count(&list), Rc::strong_count(&state)), (2, 2));
        drop(batch);
        assert_eq!((Rc::strong_count(&list), Rc::strong_count(&state)), (1, 1));
    }
}
