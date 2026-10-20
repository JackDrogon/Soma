use crate::client::queue_admission::cmdq_name;
use crate::client::{ClientView, IncomingCommand, KeyEvent};
use crate::command::CommandBorrow;
use crate::command::table::CmdResult;
use crate::config::options::OptionOwner;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::error::{ClientError, Error, Result};
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::language::CmdList;
use crate::language::{ArgString, ArgValue};
use crate::language::{CmdEntryFlags, Command};
use crate::platform::account;
use crate::platform::bytes::build_c_string;
use crate::platform::log::LogBytes;
use crate::server::ServerIo;
use crate::ui::mode::list::ModeTree;
use crate::ui::overlay::menu_commands::MenuCommandEvent;
use rustix::process::{Uid, getuid};
use std::ffi::CString;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::QueueItemHandle;
use crate::queue::{Continuation, ItemOrder, QueueOwner, QueueState, QueueStateFlags};
use crate::queue::{ItemLifecycle, QueueItem, QueueItemBatch, QueueItemKind, cmdq_get_command, cmdq_get_error};

/// Admission and repeat rules supplied by binding dispatch, not queue-state flags.
#[derive(Clone, Copy)]
pub(crate) struct BindingPolicy {
    pub repeat: bool,
    pub read_only: bool,
}

/// Queue orchestration over command inputs, with storage borrows released before command effects.
#[derive(Clone, Copy)]
pub struct CommandQueues<'a> {
    command: CommandBorrow<'a>,
}

impl<'a> CommandQueues<'a> {
    /// Borrows command inputs without retaining a command-state or registry guard.
    pub fn new(command: CommandBorrow<'a>) -> Self {
        Self {
            command,
        }
    }

    /// Parses decoded argv or queues runtime default selection, then appends client completion.
    /// Admission half of `server_client_dispatch_command()`: a parse failure queues the client's error
    /// and requests its exit instead of queueing the command and its completion.
    pub fn submit_incoming(&self, command: IncomingCommand) {
        let clients = self
            .command
            .clients();
        let IncomingCommand {
            client,
            message,
            read_only,
        } = command;
        let argv = message.arguments();
        let batch = if argv.is_empty() {
            QueueItemBatch::continuation(b"server_client_default_command", Continuation::DefaultClientCommand)
        } else {
            let values: Vec<ArgValue> = argv
                .iter()
                .map(|word| ArgValue::String(ArgString::from(word.as_slice())))
                .collect();
            let list = match crate::command::parser::parse_arguments(self.command, &values, None) {
                Ok(list) => list,
                Err(error) => {
                    ClientView::new(clients, client).queue_command_error(error);
                    return;
                }
            };
            if read_only && !list.all_have(CmdEntryFlags::READ_ONLY) {
                QueueItemBatch::continuation(b"server_client_read_only", Continuation::RejectReadOnly)
            } else {
                cmdq_get_command(list, None)
            }
        };
        clients
            .admission()
            .append(Some(client), batch);
        let done = QueueItemBatch::continuation(b"server_client_command_done", Continuation::ClientCommandDone);
        clients
            .admission()
            .append(Some(client), done);
    }

    /// Reports the refusal from a live callback rather than during admission.
    pub(super) fn read_only(item: QueueItemId, command: CommandBorrow<'_>) -> CmdResult {
        let error = Error::from(ClientError::ConnectionReadOnly);
        CommandQueues::new(command)
            .item(item)
            .report(&error);
        Err(error)
    }

    /// Resolves the default only when execution reaches its callback, before inserting its batch.
    pub(super) fn default_client_command(item: QueueItemId, command: CommandBorrow<'_>) -> CmdResult {
        let clients = command.clients();
        let client = CommandQueues::new(command)
            .item(item)
            .client_key()
            .expect("default command missing client");
        let options = clients
            .options()
            .at(OptionOwner::Global);
        let commands = options
            .command(b"default-client-command")
            .expect("default-client-command is set");
        let read_only = clients.with_clients(|clients| {
            clients
                .client(client)
                .expect("command client disappeared")
                .flags()
                .contains(ClientFlags::READ_ONLY)
        });
        let batch = if read_only && !commands.all_have(CmdEntryFlags::READ_ONLY) {
            QueueItemBatch::continuation(b"server_client_read_only", Continuation::RejectReadOnly)
        } else {
            cmdq_get_command(commands, None)
        };
        clients
            .admission()
            .insert_after(item, batch);
        Ok(QueueFlow::Normal)
    }

    /// Admits the stored value before creating event/target state and retaining the command list.
    pub(crate) fn queue_binding(
        &self,
        value: &Rc<CmdList>,
        after: Option<QueueItemId>,
        client: Option<ClientKey>,
        event: Option<&KeyEvent>,
        target: Option<&ResolvedTarget>,
        policy: BindingPolicy,
    ) -> QueueItemId {
        let command = self.command;
        let allowed = !policy.read_only || value.all_have(CmdEntryFlags::READ_ONLY);
        let batch = if allowed {
            let flags = if policy.repeat {
                QueueStateFlags::REPEAT
            } else {
                QueueStateFlags::empty()
            };
            let state = Rc::new(
                command
                    .mux()
                    .with_registry(|registry| {
                        let current = target
                            .copied()
                            .filter(|target| registry.target_is_live(target));
                        QueueState::new(current, event, flags)
                    }),
            );
            cmdq_get_command(Rc::clone(value), Some(state))
        } else {
            QueueItemBatch::continuation(b"key_bindings_read_only", Continuation::RejectReadOnly)
        };
        match after {
            Some(item) => command
                .clients()
                .admission()
                .insert_after(item, batch),
            None => command
                .clients()
                .admission()
                .append(client, batch),
        }
    }

    /// Builds the selected menu's state from its saved target and synthesized opening event.
    pub(crate) fn queue_menu_command(
        &self,
        client: ClientKey,
        text: &[u8],
        target: ResolvedTarget,
        event: Option<MenuCommandEvent>,
    ) {
        let command = self.command;
        let event = event.map(|event| KeyEvent {
            key: event.key,
            m: event.mouse,
            ..KeyEvent::default()
        });
        let state = Rc::new(
            command
                .mux()
                .with_registry(|registry| {
                    let current = registry
                        .target_is_live(&target)
                        .then_some(target);
                    QueueState::new(current, event.as_ref(), QueueStateFlags::empty())
                }),
        );
        if let Err(error) = self.parse_and_append(text, Some(client), state) {
            command
                .clients()
                .admission()
                .append(Some(client), cmdq_get_error(error));
        }
    }

    /// Queues one owned key on its original insertion anchor or client queue.
    pub(crate) fn queue_key(
        &self,
        client: ClientKey,
        after: Option<QueueItemId>,
        event: KeyEvent,
    ) -> QueueItemId {
        let command = self.command;
        let batch = QueueItemBatch::continuation(
            b"server_client_key_callback",
            Continuation::DispatchKey {
                event,
            },
        );
        match after {
            Some(after) => command
                .clients()
                .admission()
                .insert_after(after, batch),
            None => command
                .clients()
                .admission()
                .append(Some(client), batch),
        }
    }

    /// Places the initial client's wait before its incoming commands; dead clients never wait.
    pub(crate) fn queue_startup_barrier(&self, client: ClientKey) -> QueueItemId {
        let command = self.command;
        let batch = QueueItemBatch::continuation(b"cfg_client_done", Continuation::StartupBarrier);
        command
            .clients()
            .admission()
            .append(Some(client), batch)
    }

    /// Completes startup once, showing causes before continuation and loading history afterwards.
    pub(crate) fn queue_startup_done(&self) {
        let command = self.command;
        let batch = QueueItemBatch::continuation(b"cfg_done", Continuation::StartupDone);
        command
            .clients()
            .admission()
            .append(None, batch);
    }

    /// Built-in bindings execute on the global queue with the usual fresh command state.
    pub(crate) fn queue_default_binding(&self, value: Rc<CmdList>) {
        let command = self.command;
        command
            .clients()
            .admission()
            .append(None, cmdq_get_command(value, None));
    }

    /// Snapshots table defaults at callback execution, not while scheduling built-in bindings.
    pub(crate) fn queue_defaults_done(&self) {
        let command = self.command;
        let batch = QueueItemBatch::continuation(b"key_bindings_init_done", Continuation::SaveBindingDefaults);
        command
            .clients()
            .admission()
            .append(None, batch);
    }

    /// Parses one control line with CONTROL policy; errors remain deferred, framed queue callbacks.
    pub fn submit_control_line(&self, client: ClientKey, bytes: &[u8]) {
        let command = self.command;
        let clients = command.clients();
        let state = Rc::new(
            command
                .mux()
                .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::CONTROL)),
        );
        if let Err(error) = self.parse_and_append(bytes, Some(client), state) {
            let batch = QueueItemBatch::continuation(
                b"control_error",
                Continuation::ControlParseError {
                    error,
                },
            );
            if clients.with_clients(|clients| {
                clients
                    .client(client)
                    .is_some()
            }) {
                clients
                    .admission()
                    .append(Some(client), batch);
            } else {
                self.discard_batch(batch);
            }
        }
    }

    /// Builds acceptance before checking registration, dropping the unused callback for a lost client.
    pub(crate) fn queue_prompt_accept(&self, client: ClientKey) {
        let clients = self
            .command
            .clients();
        let batch = QueueItemBatch::continuation(
            b"status_prompt_accept",
            Continuation::StatusPromptAccept {
                client,
            },
        );
        if clients.with_clients(|clients| {
            clients
                .client(client)
                .is_some()
        }) {
            clients
                .admission()
                .append(Some(client), batch);
        } else {
            self.discard_batch(batch);
        }
    }

    /// Validates the saved tree target at submission and appends parsed commands with that live provenance.
    pub(crate) fn queue_tree_command(
        &self,
        client: Option<ClientKey>,
        target: Option<&ResolvedTarget>,
        text: &[u8],
    ) -> Result<()> {
        let command = self.command;
        let state = Rc::new(
            command
                .mux()
                .with_registry(|registry| {
                    let current = target
                        .copied()
                        .filter(|target| registry.target_is_live(target));
                    QueueState::new(current, None, QueueStateFlags::empty())
                }),
        );
        self.parse_and_append(text, client, state)
    }

    /// Reads the queue client's identity at execution before invoking the tree-owned business leaf.
    pub(crate) fn queue_tree_prompt_accept(&self, tree: ModeTree, client: ClientKey) {
        let command = self.command;
        let token = command
            .tree_continuations()
            .insert(tree);
        let batch = QueueItemBatch::continuation(
            b"mode_tree_prompt_accept",
            Continuation::TreePromptAccept {
                token,
            },
        );
        command
            .clients()
            .admission()
            .append(Some(client), batch);
    }

    /// Defers the original exact-mode live query until preceding commands have run.
    pub(crate) fn queue_tree_refresh(&self, tree: ModeTree, client: Option<ClientKey>) {
        let command = self.command;
        let token = command
            .tree_continuations()
            .insert(tree);
        let batch = QueueItemBatch::continuation(
            b"window_tree_command_done",
            Continuation::TreeRefresh {
                token,
            },
        );
        command
            .clients()
            .admission()
            .append(client, batch);
    }

    /// Binds a queue item's identity to the command inputs that own it.
    pub(crate) fn item(&self, id: QueueItemId) -> QueueItemHandle<'a> {
        QueueItemHandle::new(self.command, id)
    }

    /// Finds an item only while current in the global or a live client's queue.
    pub(crate) fn find_waiting(&self, id: QueueItemId) -> Option<QueueItemHandle<'a>> {
        let clients = self
            .command
            .clients();
        clients
            .admission()
            .is_current(id)
            .then_some(self.item(id))
    }

    /// Builds an error before choosing its source, direct-output or status-line sink.
    pub(in crate::command) fn report_error(
        &self,
        client: Option<ClientKey>,
        command: Option<&Command>,
        build: impl FnOnce(&mut ByteWriter),
    ) {
        crate::server::queue_reports::report_error(
            self.command
                .server(),
            client,
            command,
            build,
        );
    }

    /// Records the command and its invoking client, including an attached client's triggering key.
    pub(super) fn record_command(&self, client: Option<ClientKey>, command: &Command, key: Key) {
        let clients = self
            .command
            .clients();
        let mux = self
            .command
            .mux();
        let ui = self
            .command
            .ui();
        let formats = self
            .command
            .formats();
        let printed = command.print(mux.widths());
        let client = clients.with_clients(|clients| {
            let client = clients.client(client?)?;
            Some((
                client
                    .name()
                    .to_vec(),
                client.peer_uid(),
                client
                    .session_key()
                    .is_some(),
            ))
        });
        let Some((name, uid, attached)) = client else {
            ui.message_log()
                .add(clients.options(), |message| {
                    message.bytes(b"command: ");
                    message.bytes(&printed);
                });
            return;
        };
        // A foreign user's client is marked with its account name; unknown peer UIDs are unmarked.
        let user = if uid == u32::MAX || uid == getuid().as_raw() {
            CString::default()
        } else if let Some(name) = account::user_name(Uid::from_raw(uid)) {
            build_c_string(|user| {
                user.bytes(b"[");
                user.bytes(&name);
                user.bytes(b"]");
            })
        } else {
            c"[unknown]".to_owned()
        };
        if attached && key != Key::NONE {
            let key = key.name(formats.characters(), false);
            ui.message_log()
                .add(clients.options(), |message| {
                    message.bytes(&name);
                    message.bytes(user.as_bytes());
                    message.bytes(b" key ");
                    message.bytes(&key);
                    message.bytes(b": ");
                    message.bytes(&printed);
                });
        } else {
            ui.message_log()
                .add(clients.options(), |message| {
                    message.bytes(&name);
                    message.bytes(user.as_bytes());
                    message.bytes(b" command: ");
                    message.bytes(&printed);
                });
        }
    }

    /// Parses command text as one group and appends its commands, run with `state`, to the named client's
    /// queue; nothing is queued when the text does not parse.
    pub(crate) fn parse_and_append(
        &self,
        text: &[u8],
        client: Option<ClientKey>,
        state: Rc<QueueState>,
    ) -> Result<()> {
        let list = crate::command::parser::parse(self.command, text, None)?;
        let clients = self
            .command
            .clients();
        clients
            .admission()
            .append(client, cmdq_get_command(list, Some(state)));
        Ok(())
    }

    /// Retains a dispatched command's client until its deferred completion arrives.
    pub(crate) fn defer_completion(&self, id: QueueItemId) -> bool {
        let clients = self
            .command
            .clients();
        let commands = clients.queue();
        let Some((owner, client)) = commands.with_item(id, QueueItem::deferred_queue) else {
            return false;
        };
        if !commands.with_queue(owner, |queue| queue.current() == Some(id)) {
            return false;
        }
        let retained = client.map(|client| {
            clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client"))
        });
        commands.with_item_mut(id, |item| item.defer_completion(retained));
        true
    }

    /// Finishes deferred effects and drains the item's queue, including a lost client's retained queue.
    /// The extra queue pin encloses finish/group release, completion drop, continuation,
    /// draining and the requested turn; releasing it earlier can retire the queue's client.
    pub(crate) fn complete_pending(&self, item: QueueItemId, result: CmdResult, io: &mut ServerIo<'_>) -> bool {
        if matches!(result, Ok(QueueFlow::Wait)) {
            return false;
        }
        let command = self.command;
        let clients = self
            .command
            .clients();
        let commands = clients.queue();
        let Some((mut completion, queue_client)) =
            commands.with_item_mut(item, QueueItem::take_deferred_completion)
        else {
            return false;
        };
        // Keep the queue's client alive until draining ends, even when it has detached.
        let drain_pin = queue_client.map(|client| {
            clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client"))
        });
        self.item(item)
            .finish_command(&result, completion.client(), false);
        if result.is_err() {
            self.release_removed(commands.remove_group(item));
        }
        if let Some(pin) = completion.take_pin() {
            ClientView::new(clients, pin.client()).release_pin(pin);
        }
        commands.continue_item(item);
        cmdq_next(command, queue_client, io);
        io.io()
            .request_core_turn();
        if let Some(pin) = drain_pin {
            ClientView::new(clients, pin.client()).release_pin(pin);
        }
        true
    }

    /// Explicitly cancels unqueued resource work; dropping a token alone cannot reach its repository.
    pub(crate) fn discard_batch(&self, batch: QueueItemBatch) {
        for item in batch.into_inner() {
            self.release_removed([*item]);
        }
    }

    /// Releases token owners after unlinking and ending storage borrows, before list/state disposal.
    pub(in crate::command) fn release_removed(&self, items: impl IntoIterator<Item = QueueItem>) {
        let clients = self
            .command
            .clients();
        for mut item in items {
            let (deferred, queued) = item.take_pins();
            for pin in [deferred, queued]
                .into_iter()
                .flatten()
            {
                ClientView::new(clients, pin.client()).release_pin(pin);
            }
            if let QueueItemKind::Continuation(work) = item.kind_mut()
                && let Some(work) = work.take()
            {
                super::continuations::cancel(self.command, work);
            }
            drop(item);
        }
    }
}

/// Runs the client's queue (the global one for `None`) until it is empty or an item
/// waits, and returns how many items ran to the end.
/// Port of `cmdq_next()`; each pending item fires once, waits retain their position,
/// and command errors prune later same-group work unless completion is deferred.
/// Removal drops item ownership after ending storage borrows so client cleanup
/// can re-enter queue machinery. Continued waits are removed without being counted again.
pub fn cmdq_next(command: CommandBorrow<'_>, client: Option<ClientKey>, io: &mut ServerIo<'_>) -> u32 {
    // Step 1: reject empty or blocked queues without changing their current item.
    let clients = command.clients();
    let commands = clients.queue();
    let owner = match client {
        Some(client) => QueueOwner::Client(client),
        None => QueueOwner::Global,
    };
    let queue_name = clients.with_clients(|clients| cmdq_name(client.and_then(|key| clients.client(key))));
    let name = LogBytes::new(&queue_name);
    let mut items: u32 = 0;
    let Some(first) = commands.with_queue(owner, |queue| {
        queue
            .items()
            .front()
            .copied()
    }) else {
        crate::log_debug!("cmdq_next {name}: empty", name = name);
        return 0;
    };
    let first_lifecycle = commands.with_item(first, |item| item.lifecycle());
    if first_lifecycle == ItemLifecycle::Waiting {
        crate::log_debug!("cmdq_next {name}: waiting", name = name);
        return 0;
    }
    crate::log_debug!("cmdq_next {name}: enter", name = name);
    // Step 2: visit the live front each time, because command effects may insert or prune work.
    'waiting: {
        while let Some(id) = commands.with_queue(owner, ItemOrder::start_next) {
            let (kind, flags, lifecycle, item_name) = commands.with_item(id, QueueItem::log_snapshot);
            crate::log_debug!(
                "cmdq_next {name}: {} ({kind}), flags {flags:x}",
                LogBytes::new(item_name.as_slice()),
                name = name
            );
            if lifecycle == ItemLifecycle::Waiting {
                break 'waiting;
            }
            // Continued waits are already fired: remove them without running or counting them again.
            if lifecycle == ItemLifecycle::Pending {
                let retval = fire_pending_item(command, id, io);
                if matches!(retval, Ok(QueueFlow::Wait)) {
                    commands.with_item_mut(id, |item| item.set_lifecycle(ItemLifecycle::Waiting));
                    break 'waiting;
                }
                commands.with_item_mut(id, |item| item.set_lifecycle(ItemLifecycle::Fired));
                items += 1;
            }
            // Step 3: unlink before dropping ownership, so pin/capture cleanup may reenter storage.
            commands.with_queue(owner, |queue| queue.remove(id));
            let item = commands.remove_item(id);
            CommandQueues::new(command).release_removed([*item]);
        }
        crate::log_debug!("cmdq_next {name}: exit (empty)", name = name);
        return items;
    }
    crate::log_debug!("cmdq_next {name}: exit (wait)", name = name);
    items
}

/// Runs `cmdq_next()`'s pending phase without marking the item fired or waiting.
/// Stamps execution before effects; callbacks move out and drop their captures before this returns.
///
/// # Errors
/// Propagates the command/callback result; only non-deferred command errors prune their group here.
/// # Panics
/// The item must be owned, pending and current; its client pin and once-only callback must still exist.
fn fire_pending_item(command: CommandBorrow<'_>, id: QueueItemId, io: &mut ServerIo<'_>) -> CmdResult {
    // Step 1: assign the serial and timestamp before either dispatch path observes the item.
    let clients = command.clients();
    let commands = clients.queue();
    let number = commands.take_item_number();
    let is_command = commands.with_item_mut(id, |item| {
        item.set_time(match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(elapsed) => elapsed.as_secs() as i64,
            Err(error) => {
                let elapsed = error.duration();
                -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
            }
        });
        item.set_number(number);
        matches!(item.kind(), QueueItemKind::Command { .. })
    });
    let dead_client = is_command && {
        let client = commands.with_item(id, |item| item.client());
        clients.with_clients(|clients| {
            client.is_some_and(|key| {
                clients
                    .client(key)
                    .expect("queued client is pinned")
                    .flags()
                    .contains(ClientFlags::DEAD)
            })
        })
    };
    // Step 2: reject dead-client commands before lookup, logs, framing or handler effects.
    if dead_client {
        CommandQueues::new(command).release_removed(commands.remove_group(id));
        return Ok(QueueFlow::Normal);
    }
    if is_command {
        let retval = CommandQueues::new(command)
            .item(id)
            .fire_command(io);
        let deferred = commands.with_item(id, QueueItem::has_deferred_completion);
        if retval.is_err() && !deferred {
            CommandQueues::new(command).release_removed(commands.remove_group(id));
        }
        return retval;
    }
    // Step 3: take the once-only continuation before dispatching effects outside storage.
    let work = super::continuations::take(command, id);
    super::continuations::dispatch(command, id, work, io)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::core::CoreState;

    mod copy_jobs {
        use super::*;
        use crate::app::core::test_support::shared_core;
        use crate::mux::test_support::register_session;
        use bstr::BString;
        use std::sync::Arc;

        fn take_pending(core: &CoreState) -> Box<QueueItem> {
            let commands = core
                .client_borrow()
                .queue();
            let id = commands.with_queue(QueueOwner::Global, |queue| {
                queue
                    .items_mut()
                    .pop_front()
                    .unwrap()
            });
            commands.remove_item(id)
        }

        #[test]
        fn disposing_a_pending_copy_continuation_releases_its_session_pin_synchronously() {
            let core = shared_core();
            let root = Arc::downgrade(&core);
            let session = register_session(&core, 0, b"copy", 1);
            {
                let mux = core.mux_borrow();
                let command = core.command_borrow();
                let batch = command
                    .copy_jobs()
                    .prepare(command, Some(session), BString::from(b"cat"), b"bytes\0\xff".to_vec());
                core.client_borrow()
                    .admission()
                    .append(None, batch);
                assert_eq!(mux.with_registry(|registry| registry.session_pins(session)), Some(2));
                assert_eq!(root.strong_count(), 1, "pending callback retained a strong root");

                let pending = take_pending(&core);
                assert_eq!(mux.with_registry(|registry| registry.session_pins(session)), Some(2));
                CommandQueues::new(command).release_removed([*pending]);
                assert_eq!(mux.with_registry(|registry| registry.session_pins(session)), Some(1));
            }
            drop(core);
            assert!(
                root.upgrade()
                    .is_none()
            );
        }

        #[test]
        fn a_detached_pending_copy_token_does_not_keep_its_original_root_alive() {
            let core = shared_core();
            let root = Arc::downgrade(&core);
            let session = register_session(&core, 0, b"copy", 1);
            let batch = core
                .command_borrow()
                .copy_jobs()
                .prepare(core.command_borrow(), Some(session), BString::from(b"cat"), Vec::new());
            core.client_borrow()
                .admission()
                .append(None, batch);
            let pending = take_pending(&core);
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|registry| registry.session_pins(session)),
                Some(2)
            );
            drop(core);
            assert!(
                root.upgrade()
                    .is_none()
            );

            // A replacement root may issue the same key; cleanup must never touch it.
            let replacement = shared_core();
            let replacement_session = register_session(&replacement, 0, b"replacement", 1);
            assert_eq!(replacement_session, session);
            drop(pending);
            assert_eq!(
                replacement
                    .mux_borrow()
                    .with_registry(|registry| registry.session_pins(session)),
                Some(1)
            );
            assert!(
                root.upgrade()
                    .is_none()
            );
        }
    }

    /// DIFF.md: each call returns its own name, where C formatted every name into
    /// one static buffer that a later call overwrote.
    #[test]
    fn queue_names_are_independent_values() {
        use crate::client::test_support::register_test_client;

        let core = crate::app::core::test_support::test_core();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let first_name = core
            .client_borrow()
            .with_clients(|clients| super::cmdq_name(clients.client(first)));
        let second_name = core
            .client_borrow()
            .with_clients(|clients| super::cmdq_name(clients.client(second)));
        assert_eq!(first_name, b"<first>");
        assert_eq!(second_name, b"<second>");
        assert_eq!(super::cmdq_name(None), b"<global>");
    }

    mod current_item {
        use super::*;
        use crate::command::test_support::completed_item;

        /// Given an empty root queue, when queried, then neither an unknown item nor a running item is found.
        #[test]
        fn empty_queues_have_no_current_item() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let queues = CommandQueues::new(core.command_borrow());

            // When / Then
            assert!(
                queues
                    .find_waiting(completed_item())
                    .is_none(),
                "unknown item was found"
            );
            assert_eq!(
                core.client_borrow()
                    .queue()
                    .running(QueueOwner::Global),
                None,
                "empty global queue has no running item"
            );
        }
    }

    #[test]
    fn dead_client_drain_releases_its_tree_token_owner_after_dispatch() {
        crate::app::driver::run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let client = crate::client::test_support::register_test_client(&core, b"dead-tree");
            let tree = crate::ui::mode::list::test_support::tree();
            let share = crate::ui::mode::list::test_support::lifetime(&tree);
            CommandQueues::new(core.command_borrow()).queue_tree_refresh(tree, Some(client));
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::DEAD, ClientFlags::empty())
                });
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            assert_eq!(Rc::strong_count(&share), 2);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            assert_eq!(Rc::strong_count(&share), 1);
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(1)
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    pub(crate) mod lifecycle_traces {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::KeyEvent;
        use crate::client::test_support::{register_test_client, register_test_client_with_session, session};
        use crate::command::queue::CmdCtx;
        use crate::command::table::CmdExec;
        use crate::events::Events;
        use crate::events::probe;
        use crate::kernel::error::{Error, MuxError};
        use crate::language::ArgumentParseSpec;
        use crate::language::{CmdEntryFlags, CmdList, CommandId, CommandSpec, CommandTargetSpec};
        use crate::queue::QueueStateFlags;
        use std::cell::{Cell, RefCell};
        use std::sync::Arc;

        #[test]
        fn continuations_take_and_release_tree_owners_outside_storage_before_completion() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let trace = Rc::new(QueueState::default());
                let tree = crate::ui::mode::list::test_support::tree();
                let share = crate::ui::mode::list::test_support::lifetime(&tree);
                let token = command
                    .tree_continuations()
                    .insert(tree);
                let pending = clients
                    .admission()
                    .append(
                        None,
                        QueueItemBatch::continuation(
                            b"tree-owner",
                            Continuation::TreeRefresh {
                                token,
                            },
                        ),
                    );
                let commands = clients.queue();
                commands.with_queue(QueueOwner::Global, |queue| assert_eq!(queue.start_next(), Some(pending)));
                let work = super::super::super::continuations::take(command, pending);
                assert_eq!(Rc::strong_count(&share), 2, "take must retain the token owner until execution");
                commands.with_item_mut(pending, |item| {
                    assert!(matches!(item.kind(), QueueItemKind::Continuation(None)));
                    assert_eq!(item.lifecycle(), ItemLifecycle::Pending);
                });
                commands.with_queue(QueueOwner::Global, |queue| {
                    assert_eq!(queue.current(), Some(pending));
                    assert_eq!(
                        queue
                            .items()
                            .front(),
                        Some(&pending)
                    );
                });
                crate::command::test_support::record_trace(&trace, "invoke");
                assert!(
                    super::super::super::continuations::dispatch(
                        command,
                        pending,
                        work,
                        &mut driver.io_context()
                    )
                    .is_ok()
                );
                assert_eq!(Rc::strong_count(&share), 1);
                commands.with_item_mut(pending, |item| {
                    assert_eq!(item.lifecycle(), ItemLifecycle::Pending);
                    item.set_lifecycle(ItemLifecycle::Fired);
                });
                crate::command::test_support::record_trace(&trace, "owner-release");
                clients
                    .admission()
                    .insert_after(pending, tail_observer(core, Rc::clone(&trace), b"tail", &[pending]));
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert_eq!(
                    crate::command::test_support::queue_trace(&trace),
                    ["invoke", "owner-release", "tail"]
                );
                assert!(
                    commands
                        .items()
                        .is_empty()
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static DEFERRED_ENTRY: CommandSpec = CommandSpec {
            id: CommandId::AttachSession,
            name: c"test-deferred-pins",
            description: c"",
            alias: None,
            args: ArgumentParseSpec {
                template: c"",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: c"",
            source: CommandTargetSpec::NONE,
            target: CommandTargetSpec::NONE,
            flags: CmdEntryFlags::AFTER_HOOK,
        };

        static SAME_GROUP_ENTRY: CommandSpec = CommandSpec {
            name: c"test-same-group",
            flags: CmdEntryFlags::empty(),
            ..DEFERRED_ENTRY
        };

        static TAIL_ENTRY: CommandSpec = CommandSpec {
            name: c"test-owner-tail",
            args: ArgumentParseSpec {
                template: c"",
                lower: 1,
                upper: u32::MAX,
                cb: None,
            },
            ..SAME_GROUP_ENTRY
        };

        /// Passes predecessor identities as values, not captured queue work or retained command lists.
        pub(crate) fn tail_observer(
            core: &CoreState,
            state: Rc<QueueState>,
            label: &[u8],
            predecessors: &[QueueItemId],
        ) -> QueueItemBatch {
            let ids: Vec<_> = predecessors
                .iter()
                .map(|id| format!("{id:?}"))
                .collect();
            let mut words = vec![label];
            words.extend(
                ids.iter()
                    .map(|id| id.as_bytes()),
            );
            crate::command::test_support::synthetic_command(core, &TAIL_ENTRY, &words, Some(state))
        }

        pub(crate) fn observe_tail(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            let command_pack = context.command_borrow();
            let commands = command_pack
                .clients()
                .queue();
            let argument_count = command
                .args()
                .count();
            for index in 1..argument_count {
                let predecessor = command
                    .args()
                    .string(index)
                    .unwrap();
                let predecessor: &[u8] = predecessor.as_ref();
                assert!(
                    !commands
                        .items()
                        .keys()
                        .any(|id| format!("{id:?}").as_bytes() == predecessor),
                    "predecessor must be removed before tail dispatch"
                );
            }
            let (owner, client) = commands.with_item(context.item_id(), |item| {
                (
                    item.queue_owner()
                        .unwrap(),
                    item.client(),
                )
            });
            commands.with_queue(owner, |queue| {
                assert_eq!(queue.current(), Some(context.item_id()));
                assert_eq!(
                    queue
                        .items()
                        .front(),
                    Some(&context.item_id())
                );
            });
            let pins = command_pack
                .clients()
                .with_clients(|clients| client.and_then(|client| clients.client_pins(client)));
            if let Some(pins) = pins {
                context
                    .state()
                    .add_format(b"tail-pins", |value| {
                        value.bytes(
                            pins.to_string()
                                .as_bytes(),
                        )
                    });
            }
            let label = command
                .args()
                .string(0)
                .unwrap();
            crate::command::test_support::record_trace(context.state(), std::str::from_utf8(label).unwrap());
            // Synchronous observers see the origin, before the synthetic command's own completion.
            context.insert_hook(None, |name| name.bytes(label));
            Ok(QueueFlow::Normal)
        }

        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
            (&TAIL_ENTRY, observe_tail),
            (&DEFERRED_ENTRY, defer_for_event_client),
            (&SAME_GROUP_ENTRY, |_, context| {
                context
                    .state()
                    .add_format(b"same-group-ran", |value| value.bytes(b"yes"));
                Ok(QueueFlow::Normal)
            }),
            (&DEFER_THEN_NORMAL_ENTRY, |_, context| defer_then_finish(context, Ok(QueueFlow::Normal))),
            (&DEFER_THEN_ERROR_ENTRY, |_, context| defer_then_finish(context, Err(MuxError::PaneExited.into()))),
        ];

        fn defer_for_event_client(_command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            let completion_client = context
                .key_event()
                .client;
            let clients = context
                .command_borrow()
                .clients();
            clients
                .queue()
                .with_item_mut(context.item_id(), |item| {
                    item.set_client(completion_client);
                });
            assert!(context.defer_completion());
            Ok(QueueFlow::Wait)
        }

        fn client_pins(
            inputs: crate::client::ClientBorrow<'_>,
            queue: ClientKey,
            completion: ClientKey,
        ) -> (usize, usize) {
            inputs.with_clients(|clients| {
                (
                    clients
                        .client_pins(queue)
                        .unwrap(),
                    clients
                        .client_pins(completion)
                        .unwrap(),
                )
            })
        }

        #[test]
        fn deferred_success_keeps_queue_pin_until_completion_and_drain_finish() {
            assert_deferred_pin_order(false);
        }

        #[test]
        fn deferred_error_prunes_its_group_before_continuing_and_releasing_queue_pin() {
            assert_deferred_pin_order(true);
        }

        static DEFER_THEN_NORMAL_ENTRY: CommandSpec = CommandSpec {
            name: c"test-defer-then-normal",
            ..SAME_GROUP_ENTRY
        };

        static DEFER_THEN_ERROR_ENTRY: CommandSpec = CommandSpec {
            name: c"test-defer-then-error",
            ..SAME_GROUP_ENTRY
        };

        /// Observes the extra pin during dispatch before the synchronous result abandons completion.
        fn defer_then_finish(context: &mut CmdCtx<'_, '_>, result: CmdResult) -> CmdResult {
            let client = context
                .client_key()
                .unwrap();
            let pins = || {
                context
                    .command_borrow()
                    .clients()
                    .with_clients(|clients| clients.client_pins(client))
            };
            assert_eq!(pins(), Some(4));
            assert!(context.defer_completion());
            assert_eq!(pins(), Some(5));
            assert!(!context.defer_completion());
            assert_eq!(pins(), Some(5));
            result
        }

        /// Pins C cmdq_next's success removal boundary when Rust discards an unused deferred completion.
        #[test]
        fn synchronous_success_after_deferring_releases_the_extra_pin_before_the_tail() {
            assert_synchronous_deferred_release(&DEFER_THEN_NORMAL_ENTRY, false);
        }

        /// Pins C cmdq_next's error pruning boundary when Rust discards an unused deferred completion.
        #[test]
        fn synchronous_error_after_deferring_prunes_and_releases_pins_before_the_tail() {
            assert_synchronous_deferred_release(&DEFER_THEN_ERROR_ENTRY, true);
        }

        /// Drives both synchronous results through the same queue-owned pin and list lifetimes.
        fn assert_synchronous_deferred_release(entry: &'static CommandSpec, fails: bool) {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"synchronous-deferred");
                let mut driver = RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                let mut list = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                for entry in [entry, &SAME_GROUP_ENTRY] {
                    list.append(Command::new(entry, Default::default(), None, 0, Default::default()));
                }
                let list = Rc::new(list);
                let list_owner = Rc::downgrade(&list);
                let state = Rc::new(QueueState::default());
                let state_owner = Rc::downgrade(&state);
                let batch = cmdq_get_command(list, Some(Rc::clone(&state)));
                clients
                    .admission()
                    .append(Some(client), batch);
                let predecessors = clients
                    .queue()
                    .with_queue(QueueOwner::Client(client), |queue| {
                        queue
                            .items()
                            .iter()
                            .copied()
                            .collect::<Vec<_>>()
                    });
                let calls = Rc::new(Cell::new(0));
                let tail_calls = Rc::clone(&calls);
                let tail_state = Rc::new(QueueState::default());
                clients
                    .admission()
                    .append(Some(client), tail_observer(core, tail_state, b"synchronous-tail", &predecessors));
                let observed_state = Rc::clone(&state);
                drop(state);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"synchronous-tail",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                        assert_eq!(Rc::strong_count(&observed_state), 1, "only this observer retains state");
                        assert_eq!(
                            observed_state
                                .formats()
                                .contains_key(b"same-group-ran".as_slice()),
                            !fails
                        );
                        tail_calls.set(tail_calls.get() + 1);
                    }),
                );

                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    if fails { 2 } else { 3 }
                );
                assert_eq!(calls.get(), 1);
                assert_eq!(list_owner.strong_count(), 0);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                assert_eq!(state_owner.strong_count(), 0);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Pins C cmdq_next's once-only finish/drain order while Rust's completion owner is in flight.
        #[test]
        fn duplicate_live_completion_cannot_retake_ownership_before_the_first_completion_drains() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let queues = CommandQueues::new(command);
                let mut list = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                list.append(Command::new(&DEFERRED_ENTRY, Default::default(), None, 0, Default::default()));
                let list = Rc::new(list);
                let list_owner = Rc::downgrade(&list);
                let pending = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                let trace = Rc::new(RefCell::new(Vec::new()));
                let finish_trace = Rc::clone(&trace);
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let sink = events.add_sink(
                    b"command-error",
                    probe::sink(move |context| {
                        finish_trace
                            .borrow_mut()
                            .push("finish");
                        let clients = context
                            .server()
                            .clients();
                        let duplicate = clients
                            .queue()
                            .with_item_mut(pending, QueueItem::take_deferred_completion);
                        assert!(duplicate.is_none());
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(pending, |item| item.lifecycle()),
                            ItemLifecycle::Waiting
                        );
                        finish_trace
                            .borrow_mut()
                            .push("duplicate-rejected");
                    }),
                );
                let tail_trace = Rc::clone(&trace);
                let tail_sink = events.add_sink(
                    b"duplicate-tail",
                    probe::sink(move |_| {
                        tail_trace
                            .borrow_mut()
                            .push("tail");
                    }),
                );
                clients
                    .admission()
                    .append(
                        None,
                        tail_observer(core, Rc::new(QueueState::default()), b"duplicate-tail", &[pending]),
                    );

                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert!(
                    trace
                        .borrow()
                        .is_empty()
                );
                assert!(queues.complete_pending(
                    pending,
                    Err(MuxError::PaneExited.into()),
                    &mut driver.io_context()
                ));
                trace
                    .borrow_mut()
                    .push("returned");
                assert_eq!(*trace.borrow(), ["finish", "duplicate-rejected", "tail", "returned"]);
                assert_eq!(list_owner.strong_count(), 0);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                events.remove_sink(sink);
                events.remove_sink(tail_sink);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Shutdown drops owners wholesale; detached queue tokens cannot touch a replacement repository.
        #[test]
        fn cancelled_token_owners_drop_at_shutdown_without_releasing_a_replacement_clients_pins() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let original_root = Arc::downgrade(&root);
                let client = register_test_client(core, b"original");
                let mut driver = RoleDriver::start(owner).unwrap();
                let commands = core
                    .client_borrow()
                    .queue();
                let mut list = CmdList::new(
                    commands.list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                list.append(Command::new(&SAME_GROUP_ENTRY, Default::default(), None, 0, Default::default()));
                let list = Rc::new(list);
                let state = Rc::new(QueueState::default());
                let list_owner = Rc::downgrade(&list);
                let state_owner = Rc::downgrade(&state);
                let tree = crate::ui::mode::list::test_support::tree();
                let capture = crate::ui::mode::list::test_support::lifetime(&tree);
                let capture_owner = Rc::downgrade(&capture);
                drop(capture);
                let mut batch = cmdq_get_command(list, Some(state));
                let token = core
                    .command_borrow()
                    .tree_continuations()
                    .insert(tree);
                let callback = QueueItemBatch::continuation(
                    b"cancelled-tree",
                    Continuation::TreeRefresh {
                        token,
                    },
                );
                batch
                    .items_mut()
                    .extend(callback.into_inner());
                core.client_borrow()
                    .admission()
                    .append(Some(client), batch);
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(3)
                );
                let ids =
                    commands.with_queue(QueueOwner::Client(client), |queue| std::mem::take(queue.items_mut()));
                let cancelled: Vec<_> = ids
                    .into_iter()
                    .map(|id| commands.remove_item(id))
                    .collect();
                assert_eq!(cancelled.len(), 2);
                assert_eq!(
                    (list_owner.strong_count(), state_owner.strong_count(), capture_owner.strong_count()),
                    (1, 1, 1)
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
                drop(driver);
                drop(root);
                assert_eq!(capture_owner.strong_count(), 0, "shutdown drops the token repository wholesale");
                assert!(
                    original_root
                        .upgrade()
                        .is_none()
                );

                let replacement = crate::app::core::test_support::shared_core();
                let replacement_client = register_test_client(&replacement, b"replacement");
                assert_eq!(replacement_client, client);
                let clients = replacement.client_borrow();
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(replacement_client))
                    .unwrap();
                drop(cancelled);
                assert_eq!(
                    (list_owner.strong_count(), state_owner.strong_count(), capture_owner.strong_count()),
                    (0, 0, 0)
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(replacement_client)), Some(2));
                ClientView::new(clients, replacement_client).release_pin(pin);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(replacement_client)), Some(1));
            })
            .unwrap();
        }

        fn assert_deferred_pin_order(fails: bool) {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let command = core.command_borrow();
                crate::command::test_support::initialize_options(core);
                let (window, _, _) = crate::mux::layout::test_support::split_window(core, 80, 24);
                let session = session(core, b"deferred-pins");
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
                let queue_client = register_test_client(core, b"queue-owner");
                let completion_client = register_test_client_with_session(core, b"completion-owner", session);
                let mut driver = RoleDriver::start(owner).unwrap();
                let queues = CommandQueues::new(command);
                let state = Rc::new(
                    core.mux_borrow()
                        .with_registry(|_registry| {
                            QueueState::new(
                                None,
                                Some(&KeyEvent {
                                    client: Some(completion_client),
                                    ..KeyEvent::default()
                                }),
                                QueueStateFlags::empty(),
                            )
                        }),
                );
                let mut list = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                for entry in [&DEFERRED_ENTRY, &SAME_GROUP_ENTRY] {
                    list.append(Command::new(entry, Default::default(), None, 0, Default::default()));
                }
                let list = Rc::new(list);
                let list_lifetime = Rc::downgrade(&list);
                let batch = cmdq_get_command(list, Some(Rc::clone(&state)));
                let same_group = clients
                    .admission()
                    .append(Some(queue_client), batch);
                let pending = clients
                    .queue()
                    .with_queue(QueueOwner::Client(queue_client), |queue| {
                        *queue
                            .items()
                            .front()
                            .unwrap()
                    });
                let trace = Rc::new(RefCell::new(Vec::new()));
                let tail_trace = Rc::clone(&trace);
                clients
                    .admission()
                    .append(
                        Some(queue_client),
                        tail_observer(
                            core,
                            Rc::new(QueueState::default()),
                            b"deferred-tail",
                            &[pending, same_group],
                        ),
                    );
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let tail_sink = events.add_sink(
                    b"deferred-tail",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        let commands = clients.queue();
                        let items = commands.items_mut();
                        assert!(!items.contains_key(&pending));
                        assert!(!items.contains_key(&same_group));
                        drop(items);
                        commands.with_queue(QueueOwner::Client(queue_client), |queue| {
                            let tail = context
                                .data()
                                .queue_item()
                                .unwrap();
                            assert_eq!(queue.current(), Some(tail));
                            assert_eq!(queue.items(), &[tail]);
                        });
                        assert_eq!(
                            state
                                .formats()
                                .contains_key(b"same-group-ran".as_slice()),
                            !fails
                        );
                        let pins = client_pins(clients, queue_client, completion_client);
                        assert_eq!(pins, (3, 1), "only the base, tail and extra queue pins remain");
                        tail_trace
                            .borrow_mut()
                            .push(("tail", pins));
                    }),
                );

                let finish_trace = Rc::clone(&trace);
                let hook = if fails {
                    b"command-error".as_slice()
                } else {
                    b"after-test-deferred-pins"
                };
                let sink = events.add_sink(
                    hook,
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        let commands = clients.queue();
                        commands.with_item_mut(pending, |item| {
                            assert_eq!(item.lifecycle(), ItemLifecycle::Waiting);
                            assert!(!item.has_deferred_completion(), "completion has moved out of storage");
                            assert_eq!(
                                item.client(),
                                Some(if fails { queue_client } else { completion_client })
                            );
                        });
                        commands.with_queue(QueueOwner::Client(queue_client), |queue| {
                            assert_eq!(queue.current(), Some(pending));
                            assert_eq!(
                                queue
                                    .items()
                                    .len(),
                                3,
                                "finish effects must precede group removal"
                            );
                        });
                        let pins = client_pins(clients, queue_client, completion_client);
                        assert_eq!(pins, (5, 2), "extra queue and deferred pins enclose finish effects");
                        finish_trace
                            .borrow_mut()
                            .push(("finish", pins));
                    }),
                );

                assert_eq!(client_pins(clients, queue_client, completion_client), (4, 1));
                assert_eq!(cmdq_next(command, Some(queue_client), &mut driver.io_context()), 0);
                let pins = client_pins(clients, queue_client, completion_client);
                assert_eq!(pins, (4, 2));
                trace
                    .borrow_mut()
                    .push(("waiting", pins));
                assert_eq!(
                    queues
                        .item(pending)
                        .client_key(),
                    Some(queue_client)
                );
                assert!(!queues.complete_pending(pending, Ok(QueueFlow::Wait), &mut driver.io_context()));
                assert_eq!(client_pins(clients, queue_client, completion_client), pins);
                let result = if fails {
                    Err(Error::from(MuxError::PaneExited))
                } else {
                    Ok(QueueFlow::Normal)
                };
                assert!(queues.complete_pending(pending, result, &mut driver.io_context()));
                assert!(
                    list_lifetime
                        .upgrade()
                        .is_none(),
                    "removed command owners are released"
                );
                let pins = client_pins(clients, queue_client, completion_client);
                assert_eq!(pins, (1, 1));
                trace
                    .borrow_mut()
                    .push(("returned", pins));
                assert_eq!(
                    *trace.borrow(),
                    [("waiting", (4, 2)), ("finish", (5, 2)), ("tail", (3, 1)), ("returned", (1, 1)),]
                );
                let commands = clients.queue();
                assert!(
                    commands
                        .items()
                        .is_empty()
                );
                events.remove_sink(sink);
                events.remove_sink(tail_sink);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
