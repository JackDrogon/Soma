//! Queue-layer fixtures for this crate's tests and, through the `test-support` feature, the layers above: item
//! identities and unqueued items, without a queue store or a composition root.

use std::rc::Rc;

use crate::kernel::queue_item::QueueItemId;
use crate::language::{ArgString, ArgValue, CmdList, CmdParseFlags, Command, ListGroupIssuer};
use crate::queue::{QueueItem, QueueItemKind, QueueOwner, QueueState, QueueStore, allocate_queue_item_id};
use crate::text::width::WidthTable;

/// `N` fresh, distinct item identities in allocation order that no store holds, for tests that only need names.
pub fn item_ids<const N: usize>() -> [QueueItemId; N] {
    std::array::from_fn(|_| allocate_queue_item_id())
}

/// An unqueued item built as queue admission builds it, for tests that need one item outside a batch.
pub fn allocate_item(name: &[u8], kind: QueueItemKind, group: u32, state: Rc<QueueState>) -> Box<QueueItem> {
    QueueItem::allocate(name, kind, group, state)
}

/// The command `item` runs, `None` for a continuation, for upper tests that label queued items by their command.
pub fn item_command(item: &QueueItem) -> Option<&Command> {
    item.command()
}

/// An empty command list issued from `groups`, as a key binding holds one, for upper tests in layers that may not
/// depend on the command language.
pub fn empty_command_list(groups: &ListGroupIssuer, widths: &Rc<WidthTable>) -> Rc<CmdList> {
    Rc::new(CmdList::new(groups, widths))
}

/// A one-command list parsed from argv `words` against the command catalogue, in a group issued from `groups`, for
/// upper tests in layers that may not depend on the command language and need an item that names a real command.
///
/// # Panics
/// Panics if `words` do not parse as a catalogue command.
pub fn command_list(groups: &ListGroupIssuer, widths: &Rc<WidthTable>, words: &[&[u8]]) -> Rc<CmdList> {
    let mut values: Vec<ArgValue> = words
        .iter()
        .map(|word| ArgValue::String(ArgString::from(*word)))
        .collect();
    let command = crate::language::test_support::parse_command(&mut values, None, 0, CmdParseFlags::empty())
        .expect("fixture command parses");
    let mut list = CmdList::new(groups, widths);
    list.append(command);
    list.start_group(groups);
    Rc::new(list)
}

/// Removes every item of the global queue from its order and from storage without running it, as an upper test that
/// admits items only to read them must leave the queue empty (a populated queue fails its drop invariant).
///
/// # Panics
/// Panics if a discarded item holds a client pin: pins are released by the command layer, not dropped here.
pub fn discard_global_queue(queue: &QueueStore) {
    let items: Vec<QueueItemId> = queue.with_queue(QueueOwner::Global, |order| {
        order
            .items_mut()
            .drain(..)
            .collect()
    });
    for id in items {
        let mut item = queue.remove_item(id);
        let (deferred, retained) = item.take_pins();
        assert!(deferred.is_none() && retained.is_none(), "a discarded queue item holds a client pin");
    }
}
