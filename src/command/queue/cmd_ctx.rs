//! Handler execution context over the queue snapshots from tmux `cmd-queue.c`.
//! The dispatcher releases item storage before lending its I/O context to a handler.

use crate::client::KeyEvent;
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::command::target::FindState;
use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::kernel::error::{Error, Message};
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::MouseEvent;
use crate::kernel::queue_item::QueueItemId;
use crate::language::{CmdList, Command};
use crate::queue::{QueueItem, QueueItemKind, QueueState, QueueStateFlags};
use crate::server::ServerIo;
use crate::text::c_string_bytes;
use std::rc::Rc;

/// Owned shares and copied identities needed after an item's storage borrow ends.
/// The index belongs to `list`; constructing [`CmdCtx`] consumes these shares
/// without another clone. The source and target are the item's resolved values.
pub(super) struct CommandSnapshot {
    pub list: Rc<CmdList>,
    pub command_index: usize,
    pub client: Option<ClientKey>,
    pub target_client: Option<ClientKey>,
    pub state: Rc<QueueState>,
    pub source: FindState,
    pub target: FindState,
}

impl CommandSnapshot {
    /// Retains the list and state and copies resolved identities before dispatch.
    /// Only command items have snapshots; calling this for a callback is fatal.
    pub(super) fn from_item(item: &QueueItem) -> Self {
        let QueueItemKind::Command {
            list,
            index,
        } = item.kind()
        else {
            crate::fatalx!("queue callback has no command snapshot")
        };
        Self {
            list: Rc::clone(list),
            command_index: *index,
            client: item.client(),
            target_client: item.target_client(),
            state: Rc::clone(item.state()),
            source: FindState::from_target(item.source(), item.source_flags()),
            target: FindState::from_target(item.target(), item.target_flags()),
        }
    }
}

/// The queue-owned state available while one command handler runs.
///
/// The list and shared state outlive queue-storage borrows; resolved targets and
/// client keys are copied from the dispatched item. Invoking and target clients
/// remain distinct. This is the handler-facing view of tmux's `struct cmdq_item`.
pub struct CmdCtx<'root, 'io> {
    command: CommandBorrow<'root>,
    io: &'root mut ServerIo<'io>,
    item: QueueItemId,
    list: Rc<CmdList>,
    command_index: usize,
    client: Option<ClientKey>,
    target_client: Option<ClientKey>,
    state: Rc<QueueState>,
    source: FindState,
    target: FindState,
}

impl<'root, 'io> CmdCtx<'root, 'io> {
    /// Only the dispatcher builds a context, after snapshotting the live item
    /// and releasing the command-state borrow. Consumes the snapshot's existing
    /// shares without cloning them; the command index must belong to its list.
    pub(super) fn new(
        command: CommandBorrow<'root>,
        item: QueueItemId,
        snapshot: CommandSnapshot,
        io: &'root mut ServerIo<'io>,
    ) -> Self {
        Self {
            command,
            io,
            item,
            list: snapshot.list,
            command_index: snapshot.command_index,
            client: snapshot.client,
            target_client: snapshot.target_client,
            state: snapshot.state,
            source: snapshot.source,
            target: snapshot.target,
        }
    }

    /// Lends the role's I/O context for handler effects, without exposing queue-storage borrows.
    pub(crate) fn io(&mut self) -> &mut ServerIo<'io> {
        self.io
    }

    /// Copies this dispatch's borrowed command inputs without retaining a strong root owner.
    pub(crate) fn command_borrow(&self) -> CommandBorrow<'root> {
        self.command
    }

    /// Identifies the still-owned dispatched item, including while it awaits deferred completion.
    pub(crate) fn item_id(&self) -> QueueItemId {
        self.item
    }

    /// Reports `error` for this command (tmux `cmdq_error`): the `cmdq_error` log line, then the client, the
    /// status line or the configuration causes. Failing the command is a separate `return Err(..)`.
    pub(crate) fn report(&self, error: &Error) {
        CommandQueues::new(self.command)
            .report_error(self.client_key(), Some(self.command()), |message| error.write_message(message))
    }

    /// Prints raw bytes to the invoking client, as in tmux `cmdq_print_data()`.
    /// A clientless command has no output sink.
    pub(crate) fn print_data(&self, bytes: &[u8]) {
        crate::server::client_print::print_client(
            self.command
                .server(),
            self.client_key(),
            true,
            bytes,
        )
    }

    /// Builds one message before printing to the invoking client, as in tmux `cmdq_print()`.
    /// Bytes after the first NUL are omitted.
    pub(crate) fn print_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.print_data(c_string_bytes(&build_bytes(build)));
    }

    /// Borrows the dispatched command from the retained list (tmux `cmdq_get_cmd()`).
    pub(crate) fn command(&self) -> &Command {
        &self
            .list
            .commands()[self.command_index]
    }

    /// The invoking client captured at dispatch, or `None` for clientless commands.
    pub(crate) fn client_key(&self) -> Option<ClientKey> {
        self.client
    }

    /// The independently resolved destination client, not necessarily the invoking client.
    pub(crate) fn target_client_key(&self) -> Option<ClientKey> {
        self.target_client
    }

    /// Borrows the shared input/current-target state retained by this command's queue group.
    pub(crate) fn state(&self) -> &QueueState {
        self.state
            .as_ref()
    }

    /// Retains shared queue state for follow-up work beyond this handler call.
    pub(crate) fn clone_state(&self) -> Rc<QueueState> {
        Rc::clone(&self.state)
    }

    /// Borrows the destination snapshot resolved before dispatch; later model changes do not refresh it.
    pub(crate) fn target(&self) -> &FindState {
        &self.target
    }

    /// Borrows the source snapshot resolved before the destination, without revalidating model liveness.
    pub(crate) fn source(&self) -> &FindState {
        &self.source
    }

    /// Copies the input event, sharing its bytes without holding an event borrow across dispatch.
    /// Provides the event from tmux `cmdq_get_event()` without a live mutable reference.
    pub(crate) fn key_event(&self) -> KeyEvent {
        self.state
            .event()
            .clone()
    }

    /// Copies the key and mouse report without retaining the event borrow across dispatch.
    pub(crate) fn input_event(&self) -> (Key, MouseEvent) {
        let event = self
            .state
            .event();
        (event.key, event.m)
    }

    /// Commits a mouse report to the shared queue state, visible to later commands.
    /// No event borrow may be held when this mutation starts.
    pub(crate) fn set_mouse_event(&self, mouse: MouseEvent) {
        self.state
            .event_mut()
            .m = mouse;
    }

    /// Copies the current target before resolution may re-enter queue state.
    /// Provides tmux `cmdq_get_current()` without retaining a storage borrow.
    pub(crate) fn current_target(&self) -> FindState {
        FindState::from_target(
            self.state
                .current_target(),
            self.state
                .current_flags(),
        )
    }

    /// Commits a resolved target before hooks or other command effects can read queue state.
    pub(crate) fn set_current_target(&self, current: FindState) {
        self.state
            .set_current(current.snapshot());
        self.state
            .set_current_flags(current.flags());
    }

    /// The group's execution policy, including control-origin framing and hook suppression.
    pub(crate) fn flags(&self) -> QueueStateFlags {
        self.state
            .flags()
    }

    /// Requests deferred completion for this currently dispatched command.
    /// Retains its client on success; returns false for a non-current, non-pending
    /// or already deferred item. The queue item must still be owned.
    pub(crate) fn defer_completion(&self) -> bool {
        CommandQueues::new(self.command).defer_completion(self.item)
    }

    /// Fires a hook with this command's arguments after releasing item borrows.
    /// Port of tmux `cmdq_insert_hook()`; `NO_HOOKS` suppresses the notification.
    pub(crate) fn insert_hook(&self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
        CommandQueues::new(self.command)
            .item(self.item)
            .insert_hook(current, build);
    }
}

#[cfg(test)]
mod tests {
    use super::{CmdCtx, CommandSnapshot, FindState, MouseEvent};
    use crate::client::test_support::{client, client_registry};
    use crate::command::target::FindFlags;
    use crate::command::test_support::test_core;
    use crate::command::test_support::{IoFixture, run_role};
    use crate::kernel::error::Message;
    use crate::kernel::target::ResolvedTarget;
    use crate::queue::test_support::{allocate_item, item_ids};
    use crate::queue::{QueueItemKind, QueueState};
    use std::rc::Rc;

    /// Given optional invoking and target clients, when a context is built, then their identities stay distinct.
    #[test]
    fn context_keeps_invoking_and_target_client_keys_distinct() {
        run_role(|| async {
            // Given
            let core = test_core();
            let (client, target) = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    let client = client_registry::insert_client(clients, client::empty());
                    let target = client_registry::insert_client(clients, client::empty());
                    (client, target)
                });
            let root = core.shared_state();
            let mut driver = IoFixture::start(core).unwrap();
            let mut io = driver.io_context();
            let list = crate::command::parser::parse(root.command_borrow(), b"display-message", None)
                .unwrap_or_else(|error| panic!("client keys fixture: {:?}", error.message()));
            let state = Rc::new(QueueState::default());
            let item = allocate_item(
                b"keys",
                QueueItemKind::Command {
                    list: Rc::clone(&list),
                    index: 0,
                },
                0,
                Rc::clone(&state),
            );
            for (client, target_client) in
                [(Some(client), Some(target)), (Some(client), None), (None, Some(target)), (None, None)]
            {
                let snapshot = CommandSnapshot {
                    list: Rc::clone(&list),
                    command_index: 0,
                    client,
                    target_client,
                    state: Rc::clone(&state),
                    source: FindState::default(),
                    target: FindState::default(),
                };

                // When
                let context = CmdCtx::new(root.command_borrow(), item.id(), snapshot, &mut io);

                // Then
                assert_eq!(context.client_key(), client);
                assert_eq!(context.target_client_key(), target_client);
            }
            drop(item);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a queue context, when current and mouse state are committed, then later reads see owned copies.
    #[test]
    fn current_and_input_snapshots_keep_committed_values() {
        run_role(|| async {
            // Given
            let owner = test_core();
            let root = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let list = crate::command::parser::parse(root.command_borrow(), b"display-message -p value", None)
                .unwrap_or_else(|error| panic!("context fixture: {:?}", error.message()));
            let state = Rc::new(QueueState::default());
            let [item] = item_ids();
            let snapshot = CommandSnapshot {
                list,
                command_index: 0,
                client: None,
                target_client: None,
                state: Rc::clone(&state),
                source: FindState::default(),
                target: FindState::default(),
            };
            let context = CmdCtx::new(root.command_borrow(), item, snapshot, &mut io);
            let current = FindState::from_target(
                ResolvedTarget {
                    index: Some(7),
                    ..ResolvedTarget::ZEROED
                },
                FindFlags::QUIET,
            );
            let mouse = MouseEvent {
                valid: true,
                x: 19,
                y: 23,
                ..Default::default()
            };

            // When
            context.set_current_target(current);
            context.set_mouse_event(mouse);
            let saved_current = context.current_target();
            let (_, saved_mouse) = context.input_event();
            state.set_current(ResolvedTarget::ZEROED);
            state.set_current_flags(FindFlags::empty());
            context.set_mouse_event(Default::default());

            // Then
            assert_eq!(saved_current.index(), Some(7), "current snapshot was not retained");
            assert_eq!(saved_current.flags(), FindFlags::QUIET);
            assert!(saved_mouse.valid, "mouse snapshot was not retained");
            assert_eq!((saved_mouse.x, saved_mouse.y), (19, 23));
            drop(context);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod copy_snapshots {
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::queue::QueueState;
        use std::rc::Rc;

        #[test]
        fn adding_a_tree_copies_resolved_values_and_overrides_existing_entries() {
            let core = crate::command::test_support::test_core();
            let state = Rc::new(QueueState::default());
            state.add_format(b"shared", |value| value.bytes(b"old"));
            let mut source =
                FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
            source.add(b"other", |value| value.bytes(b"copied"));
            source.add(b"shared", |value| value.bytes(b"new"));

            let entries = source
                .resolved_entries()
                .map(|(key, value)| (key.clone(), value.clone()));
            state.add_format_entries(entries);

            let formats = state.formats();
            assert_eq!(
                formats
                    .get(b"other".as_slice())
                    .map(|value| value.to_vec()),
                Some(b"copied".to_vec())
            );
            assert_eq!(
                formats
                    .get(b"shared".as_slice())
                    .map(|value| value.to_vec()),
                Some(b"new".to_vec())
            );
        }
    }
}
