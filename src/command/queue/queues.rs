use crate::client::queue_admission::cmdq_name;
use crate::client::{ClientView, KeyEvent};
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
use crate::platform::bytes::built_bytes;
use crate::platform::log::LogBytes;
use crate::server::ServerIo;
use crate::ui::mode::list::ModeTree;
use crate::ui::overlay::menu_commands::MenuCommandEvent;
use bstr::BString;
use rustix::process::{Uid, getuid};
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
    /// Connection supplies the client and read-only policy sampled when decoding; empty arguments select
    /// `default-client-command` when the callback runs. A parse failure queues the client's error and
    /// requests its exit instead of queueing the command and its completion.
    pub fn submit_incoming(&self, client: ClientKey, arguments: Vec<BString>, read_only: bool) {
        let clients = self
            .command
            .clients();
        let batch = if arguments.is_empty() {
            QueueItemBatch::continuation(b"server_client_default_command", Continuation::DefaultClientCommand)
        } else {
            let values: Vec<ArgValue> = arguments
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
    pub(crate) fn report_error(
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
            BString::default()
        } else if let Some(name) = account::user_name(Uid::from_raw(uid)) {
            built_bytes(|user| {
                user.bytes(b"[");
                user.bytes(&name);
                user.bytes(b"]");
            })
        } else {
            BString::from("[unknown]")
        };
        if attached && key != Key::NONE {
            let key = key.name(formats.characters(), false);
            ui.message_log()
                .add(clients.options(), |message| {
                    message.bytes(&name);
                    message.bytes(&user);
                    message.bytes(b" key ");
                    message.bytes(&key);
                    message.bytes(b": ");
                    message.bytes(&printed);
                });
        } else {
            ui.message_log()
                .add(clients.options(), |message| {
                    message.bytes(&name);
                    message.bytes(&user);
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
    pub(crate) fn release_removed(&self, items: impl IntoIterator<Item = QueueItem>) {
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
    use crate::command::test_support::CommandFixture;
    use crate::kernel::geometry::Size;
    use nix::sys::signal::Signal;

    /// C menu.c:553–562 enqueues selection before returning close; here the caller queues the returned
    /// submission, so selection must leave the menu installed and the queue untouched.
    #[test]
    fn selected_commands_are_submitted_while_the_menu_is_still_installed() {
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::kernel::border::BoxLines;
        use crate::kernel::geometry::Point;
        use crate::kernel::mouse::MouseEvent;
        use crate::server::window_menu::{close_menu as menu_close, display_menu as menu_display};
        use crate::ui::overlay::menu::{
            Menu, MenuDisplayOptions, MenuFlags, MenuKeyInput, MenuKeyOutcome, menu_key,
        };
        use crate::ui::test_support as U;

        run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let session = session(&core, b"menu-queue");
            crate::command::test_support::link_window(core.server_borrow(), session, 0, b"menu-queue");
            let client = register_test_client_with_session(&core, b"menu-queue", session);
            let mut driver = IoFixture::start(owner).unwrap();
            let mut menu = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"queue",
            );
            U::menu::push_entry(
                &mut menu,
                Some(b"choose"),
                Key::NONE,
                Some(b"set-buffer -b menu-queue accepted"),
            );
            let window = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap()
                });
            assert_eq!(
                menu_display(
                    core.server_borrow(),
                    menu,
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: 0,
                        event: None,
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    }
                ),
                Some(())
            );
            let outcome = menu_key(
                core.ui_borrow(),
                window,
                MenuKeyInput {
                    key: Key::from_char('\r'),
                    mouse: &MouseEvent::default(),
                },
            );
            let MenuKeyOutcome::Submit(submission) = outcome else {
                panic!("a command row without completion must be submitted");
            };
            assert_eq!(submission.command, "set-buffer -b menu-queue accepted");
            assert!(
                submission
                    .event
                    .is_none()
            );
            core.ui_borrow()
                .with_window_ui_mut(window, |ui| {
                    assert!(
                        ui.menu_mut()
                            .is_some()
                    )
                });
            assert_eq!(
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0,
                "ui must not queue the command"
            );
            let buffers = core
                .format_borrow()
                .buffers();
            assert!(
                buffers
                    .get(b"menu-queue")
                    .is_none()
            );
            menu_close(core.server_borrow(), window);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn queued_selection_uses_the_saved_synthetic_event_not_the_triggering_input() {
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::link_window;
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::kernel::border::BoxLines;
        use crate::kernel::geometry::Point;
        use crate::kernel::mouse::{MouseEvent, mouse_button};
        use crate::server::window_menu::{close_menu as menu_close, display_menu as menu_display};
        use crate::ui::overlay::menu::{
            Menu, MenuDisplayOptions, MenuFlags, MenuKeyInput, MenuKeyOutcome, menu_key,
        };
        use crate::ui::test_support as U;

        run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = IoFixture::start(owner).unwrap();
            let session = session(core, b"menu-event");
            link_window(core.server_borrow(), session, 0, b"menu-event");
            let client = register_test_client_with_session(core, b"menu-event", session);
            let window = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap()
                });
            let mouse = MouseEvent {
                valid: true,
                x: 7,
                y: 8,
                button: mouse_button::RIGHT,
                ..MouseEvent::default()
            };
            let trigger = KeyEvent {
                client: Some(client),
                key: Key::from_char('\r'),
                m: MouseEvent {
                    x: 91,
                    y: 92,
                    ..mouse
                },
                bytes: Rc::from(b"trigger-input".as_slice()),
            };
            for mut opening in [
                None,
                Some(KeyEvent {
                    client: Some(client),
                    key: Key::from_char('m'),
                    m: mouse,
                    bytes: Rc::from(b"opening-input".as_slice()),
                }),
                Some(KeyEvent {
                    m: mouse,
                    ..KeyEvent::default()
                }),
            ] {
                let trace = std::cell::RefCell::new(Vec::new());
                let expected = match opening.as_ref() {
                    Some(event) if event.key != Key::NONE => KeyEvent {
                        key: event.key,
                        m: event.m,
                        ..KeyEvent::default()
                    },
                    _ => KeyEvent::default(),
                };
                let mut menu = Menu::new(
                    core.mux_borrow()
                        .widths(),
                    b"event",
                );
                U::menu::push_entry(&mut menu, Some(b"choose"), Key::NONE, Some(b"wait-for menu-event-trace"));
                assert_eq!(
                    menu_display(
                        core.server_borrow(),
                        menu,
                        client,
                        MenuDisplayOptions {
                            flags: MenuFlags::NO_MOUSE,
                            starting_choice: 0,
                            event: opening
                                .as_ref()
                                .map(|event| MenuKeyInput {
                                    key: event.key,
                                    mouse: &event.m
                                }),
                            position: Point::default(),
                            lines: BoxLines::BOX_LINES_SINGLE,
                            styles: [None; 3],
                            target: None,
                            callback: None,
                        },
                    ),
                    Some(())
                );
                trace
                    .borrow_mut()
                    .push("installed");
                if let Some(event) = opening.as_mut() {
                    assert_eq!(Rc::strong_count(&event.bytes), 1, "menu retains no opening byte owner");
                    event.key = Key::from_char('x');
                    event
                        .m
                        .x = 99;
                }

                let outcome = menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: trigger.key,
                        mouse: &trigger.m,
                    },
                );
                let MenuKeyOutcome::Submit(submission) = outcome else {
                    panic!("a command row without completion must be submitted");
                };
                trace
                    .borrow_mut()
                    .push("selected");
                // Act as the key dispatcher: queue the submission, then close.
                CommandQueues::new(core.command_borrow()).queue_menu_command(
                    client,
                    &submission.command,
                    submission.target,
                    submission.event,
                );
                menu_close(core.server_borrow(), window);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                // Wake the real command so its still-current item can be observed without a new queue port.
                crate::command::wait::WaitChannels::new(core.command_borrow()).signal(b"menu-event-trace");
                let store = core
                    .client_borrow()
                    .queue();
                let item = store
                    .running(crate::queue::QueueOwner::Client(client))
                    .expect("selected command waited on its channel");
                let saved = store.with_item(item, |item| {
                    item.state()
                        .event()
                        .clone()
                });
                assert_eq!(saved, expected);
                assert_ne!(saved, trigger);
                assert!(
                    saved
                        .client
                        .is_none()
                );
                assert!(
                    saved
                        .bytes
                        .is_empty()
                );
                assert!(!Rc::ptr_eq(&saved.bytes, &trigger.bytes));
                trace
                    .borrow_mut()
                    .push("saved-event-observed");
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                trace
                    .borrow_mut()
                    .push("drained");
                assert_eq!(*trace.borrow(), ["installed", "selected", "saved-event-observed", "drained"]);
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod explicit_run {
        use crate::command::queue::cmdq_next;
        use crate::config::options::OptionOwner;
        use crate::events::hooks::Hooks;

        #[test]
        fn fired_hook_keeps_its_snapshot_until_queued_execution() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let globals = core
                    .mux_borrow()
                    .globals();
                crate::config::test_support::install_non_command_defaults(
                    core.mux_borrow()
                        .globals(),
                );
                let original: std::rc::Rc<crate::language::CmdList> = {
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    let option =
                        options.entry_or_insert(crate::config::options::OptionDef::find(b"alert-bell").unwrap());
                    option
                        .array_set_command(
                            b"0",
                            crate::command::parser::parse(
                                core.command_borrow(),
                                b"set-option -sg @fired-hook original",
                                None,
                            )
                            .unwrap(),
                        )
                        .unwrap();
                    option
                        .array_item_at(0)
                        .unwrap()
                        .command()
                        .unwrap()
                };
                let old = std::rc::Rc::downgrade(&original);
                drop(original);
                let anchor = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core.client_borrow()));
                if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                    crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                }
                globals
                    .global_session_options()
                    .borrow_mut()
                    .get_only_mut(b"alert-bell")
                    .unwrap()
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(
                            core.command_borrow(),
                            b"set-option -sg @fired-hook replacement",
                            None,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                assert_eq!(old.strong_count(), 1, "firing must have queued the original allocation");
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@fired-hook"),
                    b"original"
                );
                assert!(
                    old.upgrade()
                        .is_none(),
                    "the fired snapshot must drop after execution"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    pub(crate) mod queue_witnesses {
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::table::CmdExec;
        use crate::command::target::{FindFlags, TargetKind};
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::root::control::{queued_client, replies};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::command::test_support::{recorded_runs, synthetic_command};
        use crate::config::options::OptionOwner;
        use crate::events::Notification;
        use crate::events::hooks::Hooks;
        use crate::events::{Events, NotificationData};
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::test_support::command_from_spec;
        use crate::language::{ArgValue, Args, ArgumentParseSpec};
        use crate::language::{CmdEntryFlags, CmdList, CommandId, CommandSpec, CommandTargetSpec};
        use crate::queue::cmdq_get_command;
        use crate::queue::{QueueState, QueueStateFlags};
        use crate::server::test_support::probe;
        use std::cell::Cell;
        use std::rc::Rc;

        /// Installs a live fallback target and a buffered control client without transport I/O.
        fn control_target(core: &CommandFixture) -> crate::kernel::model_key::ClientKey {
            crate::command::test_support::initialize_options(core.mux_borrow());
            let session = crate::command::test_support::root::clients::session(core, b"hook-order");
            crate::command::test_support::link_window(core.server_borrow(), session, 0, b"hook-window");
            let client = queued_client(core);
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.set_session(models.session(session));
                    client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            client
        }

        pub(crate) mod selection_and_origins {
            use super::*;
            use crate::client::ClientView;
            use crate::config::options::{OptionDef, OptionScope};
            use crate::kernel::target::ResolvedTarget;

            /// C keeps a valid hook target but replaces empty or invalid targets before selecting options (hooks.c:118-132).
            #[test]
            fn invocation_target_is_validated_before_option_selection() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let recent = core
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            crate::command::test_support::insert_session(registry, b"recent", 0, 2_000_000_000)
                        });
                    crate::command::test_support::link_window(core.server_borrow(), recent, 0, b"recent-window");
                    for (session, command) in [
                        (
                            target
                                .session
                                .unwrap(),
                            b"set-buffer -b selected saved".as_slice(),
                        ),
                        (recent, b"set-buffer -b selected recent"),
                    ] {
                        core.mux_borrow()
                            .with_registry_mut(|registry| {
                                registry
                                    .session_mut(session)
                                    .unwrap()
                                    .options_mut()
                                    .set_string(b"@target", command, false);
                            });
                    }
                    let mut driver = IoFixture::start(owner).unwrap();
                    for (invocation, expected) in [
                        (target, b"saved".as_slice()),
                        (ResolvedTarget::EMPTY, b"recent"),
                        (
                            ResolvedTarget {
                                session: target.session,
                                ..ResolvedTarget::EMPTY
                            },
                            b"recent",
                        ),
                    ] {
                        let mut formats = FormatTree::new_no_jobs(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            FormatFlags::NO_JOBS,
                        );
                        if let Some(invocation) = crate::events::test_support::hooks::insert(
                            core.events_borrow(),
                            b"@target",
                            invocation,
                            &mut formats,
                        ) {
                            crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                        }
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                        let buffers = core
                            .format_borrow()
                            .buffers();
                        assert_eq!(
                            buffers
                                .get(b"selected")
                                .unwrap()
                                .data(),
                            expected
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C inserts each sparse hook array entry after the preceding list's returned tail (hooks.c:183-193).
            #[test]
            fn sparse_hook_lists_use_the_previous_tail_before_the_existing_successor() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    control_target(&core);
                    {
                        let globals = core
                            .mux_borrow()
                            .globals();
                        let mut options = globals
                            .global_session_options()
                            .borrow_mut();
                        let option = options.entry_or_insert(OptionDef::find(b"alert-bell").unwrap());
                        option
                            .array_set_command(
                                b"9",
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail D; set-buffer -ab tail E",
                                    None,
                                )
                                .unwrap(),
                            )
                            .unwrap();
                        option
                            .array_set_command(
                                b"2",
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail B; set-buffer -ab tail C",
                                    None,
                                )
                                .unwrap(),
                            )
                            .unwrap();
                    }
                    let anchor = core
                        .client_borrow()
                        .admission()
                        .append(
                            None,
                            cmdq_get_command(
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -b tail A",
                                    None,
                                )
                                .unwrap(),
                                None,
                            ),
                        );
                    core.client_borrow()
                        .admission()
                        .append(
                            None,
                            cmdq_get_command(
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail F",
                                    None,
                                )
                                .unwrap(),
                                None,
                            ),
                        );
                    if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                        crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                    }
                    let mut driver = IoFixture::start(owner).unwrap();
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 6);
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(b"tail")
                            .unwrap()
                            .data(),
                        b"ABCDEF"
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            static ENTRY: CommandSpec = CommandSpec {
                id: CommandId::AttachSession,
                name: "test-running-hook",
                description: "",
                alias: None,
                args: ArgumentParseSpec {
                    template: "",
                    lower: 0,
                    upper: 0,
                    cb: None,
                },
                usage: "",
                source: CommandTargetSpec::NONE,
                target: CommandTargetSpec::NONE,
                flags: CmdEntryFlags::empty(),
            };
            pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&ENTRY, |_, context| {
                let command = context.command_borrow();
                crate::server::event_dispatch::fire(
                    command.server(),
                    Notification::custom(b"@running", NotificationData::new()),
                );
                let mux = command.mux();
                let environment = mux
                    .globals()
                    .global_environment();
                assert!(
                    environment
                        .borrow()
                        .find(b"RUNNING_HOOK")
                        .is_none()
                );
                let list = CmdList::new(
                    command
                        .clients()
                        .queue()
                        .list_groups(),
                    command
                        .mux()
                        .widths(),
                );
                let origin = command
                    .clients()
                    .admission()
                    .append(None, cmdq_get_command(Rc::new(list), None));
                let mut payload = NotificationData::new();
                payload.set_queue_item(origin);
                crate::server::event_dispatch::fire(
                    command.server(),
                    Notification::custom(b"@running", payload),
                );
                assert!(
                    environment
                        .borrow()
                        .find(b"RUNNING_HOOK")
                        .is_some()
                );
                Ok(QueueFlow::Normal)
            })];
            /// C checks global running NOHOOKS only without an explicit payload queue origin (hooks.c:237-248).
            #[test]
            fn explicit_origin_wins_over_the_running_global_no_hooks_item() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    control_target(&core);
                    let mux = core.mux_borrow();
                    let globals = mux.globals();
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_string(b"@running", b"RUNNING_HOOK=visible; set-buffer -b running ran", false);
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_hook(b"@running");
                    let mut list = CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    list.append(command_from_spec(&ENTRY, Args::default(), None, 0, Default::default()));
                    let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(Rc::new(list), Some(state)));
                    let mut driver = IoFixture::start(owner).unwrap();
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 3);
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(b"running")
                            .unwrap()
                            .data(),
                        b"ran"
                    );
                    core.options(OptionOwner::GlobalSession)
                        .with_entry(b"@running", |entry| {
                            assert_eq!(
                                entry
                                    .unwrap()
                                    .fire_count(),
                                1
                            )
                        });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C logs user-hook parse failures but reports expanded non-user failures at the queue origin before returning (hooks.c:156-179).
            #[test]
            fn parse_errors_keep_their_queue_origin_before_the_next_sink() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_string(b"@invalid", b"not-an-event-command", false);
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .entry_or_insert(OptionDef::find(b"terminal-overrides").unwrap())
                        .array_set(b"0", b"not-an-event-command", false)
                        .unwrap();
                    let origin = core
                        .client_borrow()
                        .admission()
                        .append(Some(client), crate::command::test_support::empty_command(core.client_borrow()));
                    let mut driver = IoFixture::start(owner).unwrap();
                    crate::command::configuration::finish_startup(core.command_borrow());
                    for (name, item, selected, expected_client_errors) in [
                        (b"@invalid".as_slice(), Some(origin), None, 0),
                        (b"terminal-overrides", Some(origin), Some(OptionScope::WINDOW), 1),
                        (b"terminal-overrides", None, Some(OptionScope::WINDOW), 1),
                    ] {
                        let events = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        );
                        let parser = events.add_sink(
                            name,
                            probe::sink(move |context| {
                                let server = context.server();
                                if let Some(invocation) = crate::events::test_support::hooks::insert_event(
                                    &Hooks::new(
                                        server
                                            .control()
                                            .events(),
                                    ),
                                    item,
                                    context,
                                    selected,
                                    true,
                                ) {
                                    crate::server::hook_invocations::execute(server, invocation);
                                }
                            }),
                        );
                        let observed = Rc::new(Cell::new(false));
                        let after = Rc::clone(&observed);
                        let sink = events.add_sink(
                            name,
                            probe::sink(move |context| {
                                let server = context.server();
                                let clients = server.clients();
                                let controls = server
                                    .control()
                                    .store();
                                assert_eq!(
                                    crate::control::test_support::reply_lines(clients, controls, client).len(),
                                    expected_client_errors
                                );
                                if expected_client_errors != 0 {
                                    assert_eq!(
                                        crate::control::test_support::reply_lines(clients, controls, client)[0],
                                        b"unknown command: not-an-event-command"
                                    );
                                }
                                after.set(true);
                            }),
                        );
                        let target = ClientView::new(core.client_borrow(), client).notification_target();
                        let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                        if let Some(item) = item {
                            payload.set_queue_item(item);
                        }
                        crate::server::event_dispatch::fire(
                            core.server_borrow(),
                            Notification::custom(name, payload),
                        );
                        assert!(observed.get());
                        events.remove_sink(sink);
                        events.remove_sink(parser);
                    }
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        b"message: unknown command: not-an-event-command"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        1,
                        "failed parses add no commands"
                    );
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        mod payload_lifetime {
            use super::{CommandFixture, Notification, NotificationData, control_target, replies};
            use crate::client::ClientView;
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::{IoFixture, run_role};
            use crate::config::options::{OptionDef, OptionOwner};
            use crate::control::ControlClients;
            use crate::events::Events;
            use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
            use crate::kernel::target::ResolvedTarget;
            use crate::mux::test_support::model_registry;
            use crate::mux::window::{PaneFlags, Windows};
            use crate::server::test_support::probe;
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{
                Prompt, PromptContinuation, PromptFlags, PromptKind, PromptResult,
                continuation::probe::PromptProbe,
            };
            use crate::ui::test_support as U;
            use std::cell::{Cell, RefCell};
            use std::rc::Rc;

            fn rename_hook(core: &CommandFixture, command: &[u8]) {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                options
                    .entry_or_insert(OptionDef::find(b"window-renamed").unwrap())
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(core.command_borrow(), command, None).unwrap(),
                    )
                    .unwrap();
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"window-renamed");
            }

            fn pin_counts(core: &CommandFixture, client: ClientKey, target: ResolvedTarget) -> [usize; 4] {
                let client = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_pins(client))
                    .unwrap();
                core.mux_borrow()
                    .with_registry(|registry| {
                        [
                            client,
                            model_registry::session_pins(
                                registry,
                                target
                                    .session
                                    .unwrap(),
                            )
                            .unwrap(),
                            registry
                                .window_usage(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .unwrap()
                                .pins,
                            model_registry::pane_pins(
                                registry,
                                target
                                    .pane
                                    .unwrap(),
                            )
                            .unwrap(),
                        ]
                    })
            }

            // A real teardown callback witnesses semantic destruction, not just a missing public index.
            fn orphan_with_destroy_trace(
                core: &std::rc::Rc<CommandFixture>,
                trace: &Rc<RefCell<Vec<(&'static str, WindowKey)>>>,
            ) -> (WindowKey, PaneKey) {
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 8, 4, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                let cleanup = std::rc::Rc::downgrade(core);
                let trace = Rc::clone(trace);
                let ui = core.ui_borrow();
                let prompt = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT,
                        continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                            crate::command::test_support::prompt_probe::observer(|_, _, _, _| {
                                PromptResult::PROMPT_CONTINUE
                            }),
                            Some(Box::new(move || {
                                let core = cleanup
                                    .upgrade()
                                    .unwrap();
                                crate::server::test_support::assert_idle_dispatch(Events::new(
                                    core.events_borrow()
                                        .dispatch(),
                                ));
                                core.mux_borrow()
                                    .with_registry(|registry| {
                                        let owner = registry
                                            .window_storage(window)
                                            .unwrap();
                                        assert_eq!(registry.window_key_by_id(owner.id()), None);
                                        assert_eq!(
                                            registry
                                                .window_usage(window)
                                                .unwrap()
                                                .pins,
                                            0
                                        );
                                        assert!(
                                            registry
                                                .pane(pane)
                                                .unwrap()
                                                .flags()
                                                .contains(PaneFlags::DESTROYED)
                                        );
                                    });
                                trace
                                    .borrow_mut()
                                    .push(("destroy", window));
                            })),
                        ))),
                        ..PromptOptions::default()
                    },
                );
                let metadata = Rc::new(U::pane_prompt::new(None, PromptKind::default()));
                assert!(
                    ui.with_pane_ui_mut(pane, |ui| U::pane_ui::install_prompt(ui, prompt, metadata))
                        .unwrap()
                        .is_none()
                );
                (window, pane)
            }

            /// C queues hooks and only reads control data during dispatch (events.c:104-113; hooks.c:74-77; control-notify.c:185-201).
            #[test]
            fn every_hook_and_control_sink_keeps_objects_live_until_their_owner_releases() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let trace = Rc::new(RefCell::new(Vec::new()));
                    let (window, pane) = orphan_with_destroy_trace(&core, &trace);
                    // Production unlinked windows always have an owner; this test holds that reference itself.
                    Windows::new(mux).retain_window(window, b"hook payload test");
                    let window_id = mux.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .id()
                    });
                    let completed = Rc::new(Cell::new(0));

                    // Place a probe immediately after each production sink without replacing its work.
                    let probe = || {
                        let completed = Rc::clone(&completed);
                        let trace = Rc::clone(&trace);
                        move |context: &crate::server::test_support::probe::EventContext<'_>| {
                            let mux = context
                                .server()
                                .mux();
                            mux.with_registry(|registry| {
                                assert!(
                                    registry
                                        .session_records()
                                        .is_alive(
                                            target
                                                .session
                                                .unwrap()
                                        )
                                );
                                assert!(
                                    !registry
                                        .window_storage(window)
                                        .unwrap()
                                        .destroyed()
                                );
                                assert!(
                                    !registry
                                        .pane(pane)
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                                assert!(
                                    !registry
                                        .window_storage(
                                            target
                                                .window
                                                .unwrap()
                                        )
                                        .unwrap()
                                        .destroyed()
                                );
                                assert!(
                                    !registry
                                        .pane(
                                            target
                                                .pane
                                                .unwrap()
                                        )
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                                assert_eq!(
                                    registry
                                        .window_usage(window)
                                        .unwrap()
                                        .pins,
                                    1
                                );
                            });
                            assert!(
                                trace
                                    .borrow()
                                    .is_empty(),
                                "sink destroyed an object inline"
                            );
                            completed.set(completed.get() + 1);
                        }
                    };
                    ControlClients::new(core.control_borrow()).build_events();
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", probe::sink(probe()));
                    rename_hook(&core, b"kill-pane -t hook-order:0.1");
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", probe::sink(probe()));
                    let mut driver = IoFixture::start(owner).unwrap();
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                    payload.set_window_key(mux, b"window", window);
                    payload.set_pane_key(mux, b"pane", pane);
                    payload.set(b"new_name", b"sampled");

                    crate::server::event_dispatch::fire(
                        core.server_borrow(),
                        Notification::WindowRenamed(payload),
                    );

                    assert_eq!(completed.get(), 2, "both production sinks must have run");
                    assert!(
                        trace
                            .borrow()
                            .is_empty(),
                        "the payload must not own the window"
                    );
                    crate::server::window_lifecycle::release_window(
                        core.server_borrow(),
                        window,
                        b"hook payload test",
                    );
                    assert_eq!(*trace.borrow(), [("destroy", window)]);
                    assert_eq!(
                        replies(&core, client),
                        [format!("%unlinked-window-renamed {window_id} sampled").into_bytes()]
                    );
                    mux.with_registry(|registry| {
                        assert!(
                            registry
                                .session_records()
                                .is_alive(
                                    target
                                        .session
                                        .unwrap()
                                )
                        );
                        assert!(
                            registry
                                .window_storage(window)
                                .unwrap()
                                .destroyed()
                        );
                        assert!(
                            registry
                                .pane(pane)
                                .unwrap()
                                .flags()
                                .contains(PaneFlags::DESTROYED)
                        );
                    });
                    core.options(OptionOwner::GlobalSession)
                        .with_entry(b"window-renamed", |entry| {
                            assert_eq!(
                                entry
                                    .unwrap()
                                    .fire_count(),
                                1
                            );
                        });
                    // The observations are complete; drain the queue before its empty-on-drop boundary.
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C copies hook formats and control bytes without retaining the payload (hooks.c:148-154,196,211-227; control-notify.c:185-201).
            #[test]
            fn queued_hook_and_control_bytes_leave_reference_counts_unchanged() {
                run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    ControlClients::new(core.control_borrow()).build_events();
                    rename_hook(&core, b"set-option -sgF @payload-snapshot '#{hook_new_name}'");
                    let mut driver = IoFixture::start(owner).unwrap();
                    let baseline = pin_counts(&core, client, target);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                    payload.set(b"new_name", b"sampled");
                    assert_eq!(pin_counts(&core, client, target), baseline, "payload construction took a pin");

                    crate::server::event_dispatch::fire(
                        core.server_borrow(),
                        Notification::WindowRenamed(payload),
                    );

                    assert_eq!(pin_counts(&core, client, target), baseline, "a sink retained an object pin");
                    core.options(OptionOwner::Global)
                        .with_entry(b"@payload-snapshot", |entry| assert!(entry.is_none()));
                    let window_id = core
                        .mux_borrow()
                        .with_registry(|registry| {
                            registry
                                .window(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .unwrap()
                                .id()
                        });
                    let expected = [format!("%window-renamed {window_id} sampled").into_bytes()];
                    assert_eq!(
                        replies(&core, client),
                        expected,
                        "control output must remain queued as owned bytes"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "the hook must have been queued, not run"
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .string(b"@payload-snapshot"),
                        b"sampled"
                    );
                    assert_eq!(pin_counts(&core, client, target), baseline);
                    assert_eq!(replies(&core, client), expected);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// C hooks_parse compiles raw user hooks synchronously before the next event sink (hooks.c:156-166).
        #[test]
        fn raw_hook_environment_is_visible_before_the_next_sink_but_commands_wait() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(
                        b"@raw-order",
                        b"HOOK_PARSE_ORDER=visible; set-option -sg @hook-executed yes",
                        false,
                    );
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                events.add_hook(b"@raw-order");
                let observed = Rc::new(Cell::new(0));
                let sink_observed = Rc::clone(&observed);
                let sink = events.add_sink(
                    b"@raw-order",
                    probe::sink(move |context| {
                        let server = context.server();
                        let mux = server.mux();
                        let formats = server.formats();
                        let environment = mux
                            .globals()
                            .global_environment()
                            .borrow();
                        assert_eq!(
                            environment
                                .find(b"HOOK_PARSE_ORDER")
                                .unwrap()
                                .value(),
                            Some(bstr::BString::from(b"visible"))
                        );
                        formats
                            .options(OptionOwner::Global)
                            .with_entry(b"@hook-executed", |entry| assert!(entry.is_none()));
                        sink_observed.set(sink_observed.get() + 1);
                    }),
                );
                let recursive = Rc::new(Cell::new(0));
                let recursive_observed = Rc::clone(&recursive);
                let after = events.add_sink(
                    b"after-set-option",
                    probe::sink(move |_| {
                        recursive_observed.set(recursive_observed.get() + 1);
                    }),
                );

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"@raw-order", NotificationData::new()),
                );

                assert_eq!(observed.get(), 1);
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@hook-executed"),
                    b"yes"
                );
                assert_eq!(recursive.get(), 0, "hook commands must suppress recursive after-hooks");
                events.remove_sink(after);
                events.remove_sink(sink);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C control_error emits exactly one matching begin, parse diagnostic and error when its callback runs (control.c:673-683).
        #[test]
        fn control_parse_error_is_deferred_and_framed_once() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = IoFixture::start(owner).unwrap();

                CommandQueues::new(core.command_borrow()).submit_control_line(client, b"not-a-hook-command");
                assert!(replies(&core, client).is_empty());
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let lines = replies(&core, client);
                assert_eq!(lines.len(), 3);
                let identity = lines[0]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                assert!(identity.ends_with(b" 1"));
                assert_eq!(lines[1], b"parse error: unknown command: not-a-hook-command");
                assert_eq!(lines[2], [b"%error ".as_slice(), identity].concat());
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                assert_eq!(replies(&core, client), lines);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static ENTRY: CommandSpec = CommandSpec {
            id: CommandId::AttachSession,
            name: "test-hook-order",
            description: "",
            alias: None,
            args: ArgumentParseSpec {
                template: "c:s:t:",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: "",
            source: CommandTargetSpec {
                flag: Some(b's'),
                r#type: TargetKind::Pane,
                flags: FindFlags::empty(),
            },
            target: CommandTargetSpec {
                flag: Some(b't'),
                r#type: TargetKind::Pane,
                flags: FindFlags::empty(),
            },
            flags: CmdEntryFlags::CLIENT_C_FLAG.union(CmdEntryFlags::AFTER_HOOK),
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&ENTRY, |_, context| {
            assert!(
                context
                    .client_key()
                    .is_some()
            );
            assert!(
                context
                    .target_client_key()
                    .is_some()
            );
            assert_ne!(
                context
                    .source()
                    .pane_key(),
                context
                    .target()
                    .pane_key()
            );
            context.print_data(b"exec");
            Ok(QueueFlow::Normal)
        })];
        /// C cmdq_fire_command resolves client, source and target before exec, restoring a temporary client before error/end (cmd-queue.c:594-655).
        #[test]
        fn lookup_precedence_and_temporary_client_restoration_precede_completion() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = IoFixture::start(owner).unwrap();
                let calls = Rc::new(Cell::new(0));
                let after_calls = Rc::clone(&calls);
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let after = events.add_sink(
                    b"after-test-hook-order",
                    probe::sink(move |context| {
                        let server = context.server();
                        let clients = server.clients();
                        let item =
                            crate::events::test_support::notification_data::queue_item(context.data()).unwrap();
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.client()),
                            Some(client)
                        );
                        assert_eq!(
                            crate::control::test_support::reply_lines(
                                clients,
                                server
                                    .control()
                                    .store(),
                                client
                            )
                            .last()
                            .unwrap(),
                            b"exec"
                        );
                        after_calls.set(after_calls.get() + 1);
                    }),
                );
                let errors = Rc::new(Cell::new(0));
                let error_calls = Rc::clone(&errors);
                let error = events.add_sink(
                    b"command-error",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        let item =
                            crate::events::test_support::notification_data::queue_item(context.data()).unwrap();
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.client()),
                            None
                        );
                        error_calls.set(error_calls.get() + 1);
                    }),
                );
                for (client_name, source, target, expected) in [
                    (
                        "absent-client",
                        "absent-source",
                        "absent-target",
                        Some("can't find client: absent-client"),
                    ),
                    (
                        "control-ordering",
                        "absent-source",
                        "absent-target",
                        Some("can't find pane: absent-source"),
                    ),
                    (
                        "control-ordering",
                        "hook-order:0.1",
                        "absent-target",
                        Some("can't find pane: absent-target"),
                    ),
                    ("control-ordering", "hook-order:0.1", "hook-order:0.2", None),
                ] {
                    let mut args = Args::default();
                    for (flag, value) in [(b'c', client_name), (b's', source), (b't', target)] {
                        args.set(
                            flag,
                            Some(ArgValue::String(
                                value
                                    .as_bytes()
                                    .into(),
                            )),
                            false,
                        );
                    }
                    let mut list = CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    list.append(command_from_spec(&ENTRY, args, None, 0, Default::default()));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(Rc::new(list), None));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    if let Some(expected) = expected {
                        let messages = core
                            .ui_borrow()
                            .message_log()
                            .newest_first();
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"control-ordering message: ".as_slice(), expected.as_bytes()].concat()
                        );
                    }
                }
                assert_eq!((errors.get(), calls.get()), (3, 1));
                assert_eq!(
                    replies(&core, client),
                    [
                        b"can't find client: absent-client".to_vec(),
                        b"can't find pane: absent-source".to_vec(),
                        b"can't find pane: absent-target".to_vec(),
                        b"exec".to_vec(),
                    ],
                    "restored clientless items must not emit end guards to the temporary client"
                );
                events.remove_sink(error);
                events.remove_sink(after);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C hooks_insert_event rejects a NOHOOKS origin before recording a fire or parsing its hook (hooks.c:208-209).
        #[test]
        fn event_origin_no_hooks_prevents_parsing_and_firing() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                crate::command::test_support::initialize_options(core.mux_borrow());
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@suppressed", b"SUPPRESSED_HOOK=unexpected", false);
                let mut driver = IoFixture::start(owner).unwrap();
                let list =
                    crate::command::parser::parse(core.command_borrow(), b"set-buffer origin", None).unwrap();
                let state =
                    mux.with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(list, Some(Rc::new(state))));
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"@suppressed");
                let mut payload = NotificationData::new();
                payload.set_queue_item(item);

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"@suppressed", payload),
                );

                {
                    let environment = globals
                        .global_environment()
                        .borrow();
                    assert!(
                        environment
                            .find(b"SUPPRESSED_HOOK")
                            .is_none()
                    );
                }
                core.options(OptionOwner::GlobalSession)
                    .with_entry(b"@suppressed", |entry| {
                        assert_eq!(
                            entry
                                .unwrap()
                                .fire_count(),
                            0
                        )
                    });
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static COMPLETION_TAIL: CommandSpec = CommandSpec {
            name: "test-hook-completion-tail",
            args: ArgumentParseSpec {
                template: "",
                lower: 3,
                upper: 3,
                cb: None,
            },
            ..crate::command::test_support::WAIT_ENTRY
        };
        pub(crate) static TAIL_HANDLERS: &[(&CommandSpec, CmdExec)] =
            &[(&COMPLETION_TAIL, |command, context| {
                assert_eq!(recorded_runs(context.state(), b"hook"), 1);
                let args = command.args();
                let before = std::str::from_utf8(
                    args.string(0)
                        .unwrap(),
                )
                .unwrap()
                .parse::<usize>()
                .unwrap();
                let buffer = args
                    .string(1)
                    .unwrap();
                let fails = args
                    .string(2)
                    .unwrap()
                    == b"error";
                let command = context.command_borrow();
                let buffers = command
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get(buffer)
                        .is_some(),
                    !fails
                );
                let lines = crate::control::test_support::reply_lines(
                    command.clients(),
                    command
                        .server()
                        .control()
                        .store(),
                    context
                        .client_key()
                        .unwrap(),
                );
                let identity = lines[before]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                let closing = if fails {
                    b"%error ".as_slice()
                } else {
                    b"%end ".as_slice()
                };
                assert_eq!(lines[before + if fails { 2 } else { 1 }], [closing, identity].concat());
                Ok(QueueFlow::Normal)
            })];

        /// C cmdq_fire_command fires after/error hooks before closing guards, then cmdq_next prunes failed groups (cmd-queue.c:629-655,756-757).
        #[test]
        fn completion_hooks_precede_guards_and_failed_group_pruning() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = IoFixture::start(owner).unwrap();
                for (command, hook, buffer, fails) in [
                    (
                        b"set-option -sg @guard-test yes; set-buffer -b success ran".as_slice(),
                        b"after-set-option".as_slice(),
                        b"success".as_slice(),
                        false,
                    ),
                    (
                        b"delete-buffer -b absent; set-buffer -b failure forbidden".as_slice(),
                        b"command-error".as_slice(),
                        b"failure".as_slice(),
                        true,
                    ),
                ] {
                    let before = replies(&core, client).len();
                    let observed = Rc::new(QueueState::default());
                    let hook_observed = Rc::clone(&observed);
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        hook,
                        probe::sink(move |context| {
                            let server = context.server();
                            let formats = server.formats();
                            let lines = crate::control::test_support::reply_lines(
                                server.clients(),
                                server
                                    .control()
                                    .store(),
                                client,
                            );
                            assert!(lines[before].starts_with(b"%begin "));
                            assert_eq!(lines.len() - before, if fails { 2 } else { 1 });
                            assert!(
                                formats
                                    .buffers()
                                    .get(buffer)
                                    .is_none()
                            );
                            let runs = recorded_runs(&hook_observed, b"hook") + 1;
                            hook_observed.add_format(b"hook", |value| {
                                value.bytes(
                                    runs.to_string()
                                        .as_bytes(),
                                )
                            });
                        }),
                    );
                    CommandQueues::new(core.command_borrow()).submit_control_line(client, command);
                    core.client_borrow()
                        .admission()
                        .append(
                            Some(client),
                            synthetic_command(
                                core.client_borrow(),
                                &COMPLETION_TAIL,
                                &[
                                    before
                                        .to_string()
                                        .as_bytes(),
                                    buffer,
                                    if fails { b"error" } else { b"normal" },
                                ],
                                Some(Rc::clone(&observed)),
                            ),
                        );

                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        if fails { 2 } else { 3 }
                    );
                    assert_eq!(recorded_runs(&observed, b"hook"), 1);
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    pub(crate) mod reentrant_hook {
        use std::rc::Rc;

        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::command::test_support::{queue_trace, record_trace, synthetic_batch};
        use crate::kernel::pane_id::PaneId;
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::CommandSpec;
        use crate::mux::test_support::{model_registry, panes};
        use crate::queue::QueueState;

        use crate::events::{Events, Notification, NotificationData};
        use crate::server::test_support::probe;

        const EVENT: &str = "pane-killing-hook-test";

        static KILL: CommandSpec = CommandSpec {
            name: "test-hook-kill",
            ..crate::command::test_support::WAIT_ENTRY
        };
        static FOLLOWUP: CommandSpec = CommandSpec {
            name: "test-hook-followup",
            ..KILL
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
            (&KILL, |_, context| {
                let pane = context
                    .state()
                    .current_target()
                    .pane
                    .unwrap();
                record_trace(context.state(), "hook-kill");
                context
                    .command_borrow()
                    .mux()
                    .with_registry_mut(|registry| model_registry::detach_pane_index(registry, pane));
                panes::release_pane(
                    &crate::mux::window::Panes::new(
                        context
                            .command_borrow()
                            .mux(),
                    ),
                    pane,
                    b"pane-killing hook test",
                );
                Ok(QueueFlow::Normal)
            }),
            (&FOLLOWUP, |_, context| {
                assert_eq!(
                    context
                        .command_borrow()
                        .mux()
                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                    None
                );
                record_trace(context.state(), "hook-followup");
                Ok(QueueFlow::Normal)
            }),
        ];

        #[test]
        fn pane_killing_hook_keeps_dispatch_and_followup_order() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                let mut driver = IoFixture::start(owner).expect("failed to start hook test driver");
                let pane_key = {
                    crate::config::test_support::install_non_command_defaults(
                        core.mux_borrow()
                            .globals(),
                    );
                    let window =
                        crate::server::window_lifecycle::create_window(core.server_borrow(), 1, 1, 0, 0);
                    mux.with_registry_mut(|registry| {
                        for _ in 0..81 {
                            model_registry::allocate_pane_id(registry);
                        }
                    });
                    let key = crate::server::pane_create::add_pane(
                        core.server_borrow(),
                        window,
                        None,
                        0,
                        Default::default(),
                    );
                    mux.with_registry_mut(|registry| {
                        // Insertion already holds the pane's own reference.
                        assert_eq!(model_registry::pane_pins(registry, key), Some(1));
                        assert_eq!(
                            model_registry::index_pane(registry, key),
                            Some(key),
                            "production construction already indexed the pane"
                        );
                        key
                    })
                };
                let log = Rc::new(QueueState::new(
                    Some(crate::kernel::target::ResolvedTarget {
                        pane: Some(pane_key),
                        ..crate::kernel::target::ResolvedTarget::EMPTY
                    }),
                    None,
                    crate::queue::QueueStateFlags::empty(),
                ));
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let before = events.add_sink(
                    EVENT.as_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |notification| {
                            let mux = notification
                                .server()
                                .mux();
                            let payload = notification.data();
                            assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                            assert_eq!(
                                mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                                Some(pane_key)
                            );
                            record_trace(&log, "notification-before");
                        }
                    }),
                );
                events.add_sink(
                    EVENT.as_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |context| {
                            let clients = context
                                .server()
                                .clients();
                            record_trace(&log, "hook-enqueued");
                            let kill = synthetic_batch(clients, &KILL, &[], Some(Rc::clone(&log)));
                            clients
                                .admission()
                                .append(None, kill);
                            let followup = synthetic_batch(clients, &FOLLOWUP, &[], Some(Rc::clone(&log)));
                            clients
                                .admission()
                                .append(None, followup);
                        }
                    }),
                );
                let after = events.add_sink(
                    EVENT.as_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |notification| {
                            let payload = notification.data();
                            assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                            record_trace(&log, "notification-after");
                        }
                    }),
                );

                let mut payload = NotificationData::new();
                payload.set_pane_key(mux, b"pane", pane_key);
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(EVENT.as_bytes(), payload),
                );
                record_trace(&log, "caller-after-fire");
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                record_trace(&log, "caller-after-queue");

                events.remove_sink(after);
                events.remove_sink(before);

                assert_eq!(
                    queue_trace(&log),
                    [
                        "notification-before",
                        "hook-enqueued",
                        "notification-after",
                        "caller-after-fire",
                        "hook-kill",
                        "hook-followup",
                        "caller-after-queue",
                    ],
                );
                assert_eq!(mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))), None,);

                driver
                    .shutdown()
                    .await
                    .expect("hook test driver shutdown failed");
            })
            .expect("failed to create hook test runtime");
        }
    }

    mod borrowed_root {
        use crate::command::test_support::{drain_global_queue, recorded_runs, recording_command};
        use crate::format::test_support::format_tree;
        use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree};
        use std::rc::Rc;

        /// Given a queue item and a no-jobs constructor, when the tree is built,
        /// then queue access uses Jobs context while job expansion remains disabled.
        #[test]
        fn queue_items_keep_jobs_context_without_scheduling_jobs() {
            // Given
            let core = crate::command::test_support::test_core();
            let executed = Rc::new(crate::queue::QueueState::default());
            let batch = recording_command(core.client_borrow(), Rc::clone(&executed), b"executed");
            let item = core
                .client_borrow()
                .admission()
                .append(None, batch);

            // When
            let trees = [FormatTree::new_no_jobs(
                core.format_borrow(),
                None,
                item,
                FormatTag::None,
                FormatFlags::empty(),
            )];

            // Then
            for mut tree in trees {
                assert!(matches!(format_tree::context(&tree), FormatContext::Jobs), "queue context is not Jobs");
                assert_eq!(format_tree::queue_item(&tree), Some(item), "queue identity changed");
                assert!(format_tree::flags(&tree).contains(FormatFlags::NO_JOBS), "no-jobs flag was lost");
                assert_eq!(tree.expand(b"#(printf should-not-run)"), b"", "job expansion was enabled");
            }
            assert_eq!(
                core.format_borrow()
                    .jobs()
                    .with_registry(|jobs| jobs
                        .format_job_keys_all()
                        .count()),
                0
            );
            assert_eq!(
                recorded_runs(&executed, b"executed"),
                0,
                "format construction must not execute the queue"
            );
            drain_global_queue(core);
            assert_eq!(recorded_runs(&executed, b"executed"), 1, "teardown did not drain the command");
        }
    }

    mod command_errors {
        use crate::client::ClientView;
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::test_support::root::clients as test_support;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::error::{ClientError, Error};

        /// Given a read-only command callback, when its queue runs, then it reports once and fails.
        #[test]
        fn read_only_failure_reported() {
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let client = crate::command::test_support::root::control::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let list =
                    crate::command::parser::parse(core.command_borrow(), b"set-buffer refused", None).unwrap();
                CommandQueues::new(core.command_borrow()).queue_binding(
                    &list,
                    None,
                    Some(client),
                    None,
                    None,
                    crate::command::queue::BindingPolicy {
                        repeat: false,
                        read_only: true,
                    },
                );
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();

                // When
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // Then
                let replies = crate::command::test_support::root::control::replies(&core, client);
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.as_slice() == b"client is read-only")
                        .count(),
                    1,
                    "{replies:?}"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
        /// Given two clients, when an error is queued for one, then only that client exits.
        #[test]
        fn an_error_exits_only_its_command_client() {
            // Given
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
            let failed = test_support::register_test_client(&core, b"failed");
            let other = test_support::register_test_client(&core, b"other");

            // When
            ClientView::new(core.client_borrow(), failed)
                .queue_command_error(Error::from(ClientError::ConnectionCommandTooLong));

            // Then
            assert!(ClientView::new(core.client_borrow(), failed).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert!(!ClientView::new(core.client_borrow(), other).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert_eq!(cmdq_next(core.command_borrow(), Some(failed), &mut driver.io_context()), 1);
        }
    }

    #[test]
    fn insertion_pins_the_anchor_client_without_replacing_its_original_queue_pin() {
        use crate::command::test_support::empty_command;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::command::test_support::{IoFixture, run_role};

        run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let queue_client = register_test_client(&core, b"queue");
            let invoking_client = register_test_client(&core, b"invoking");
            let admission = clients.admission();
            let anchor = admission.append(Some(queue_client), empty_command(core.client_borrow()));
            let tail = admission.append(Some(queue_client), empty_command(core.client_borrow()));
            let store = clients.queue();
            store.with_item_mut(anchor, |item| item.set_client(Some(invoking_client)));
            let mut batch = empty_command(core.client_borrow());
            let first = batch
                .items()
                .front()
                .unwrap()
                .id();
            batch
                .items_mut()
                .extend(empty_command(core.client_borrow()).into_inner());
            let last = admission.insert_after(anchor, batch);
            store.with_queue(QueueOwner::Client(queue_client), |queue| {
                assert_eq!(queue.items(), &[anchor, first, last, tail]);
            });
            for id in [first, last] {
                store.with_item(id, |item| {
                    assert_eq!(item.client(), Some(invoking_client));
                    assert_eq!(item.queue_owner(), Some(QueueOwner::Client(queue_client)));
                });
            }
            assert_eq!(clients.with_clients(|clients| clients.client_pins(queue_client)), Some(3));
            assert_eq!(clients.with_clients(|clients| clients.client_pins(invoking_client)), Some(3));
            let mut driver = IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), Some(queue_client), &mut driver.io_context()), 4);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(queue_client)), Some(1));
            assert_eq!(clients.with_clients(|clients| clients.client_pins(invoking_client)), Some(1));
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn waiting_commands_use_sighup_without_a_final_status_and_keep_recorded_exit_codes() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            for (status, expected) in [
                (None, 128 + Signal::SIGHUP as i32),
                (Some(0), 0),
                (Some(7 << 8), 7),
                (Some(Signal::SIGTERM as i32), 128 + Signal::SIGTERM as i32),
                (Some(0x7f | (Signal::SIGSTOP as i32) << 8), 128 + Signal::SIGHUP as i32),
            ] {
                let key = crate::command::test_support::root::pane(
                    &core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let client =
                    crate::command::test_support::root::clients::register_test_client(&core, b"waiting");
                let wait = clients
                    .admission()
                    .append(Some(client), crate::command::test_support::waiting_command(core.client_borrow()));
                assert_eq!(
                    crate::command::queue::cmdq_next(
                        core.command_borrow(),
                        Some(client),
                        &mut driver.io_context()
                    ),
                    0
                );
                let continued = Rc::new(crate::queue::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        crate::command::test_support::recording_command(
                            core.client_borrow(),
                            Rc::clone(&continued),
                            b"continued",
                        ),
                    );
                core.mux_borrow()
                    .with_registry_and_pane_process_mut(|registry, processes| {
                        let process = processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut();
                        process.set_wait_item(Some(wait));
                        if let Some(status) = status {
                            registry
                                .pane_mut(key)
                                .unwrap()
                                .record_exit_status(process, status);
                        }
                    });

                crate::server::pane_wait::finish_wait(core.server_borrow(), key);

                assert!(clients.with_clients(|clients| matches!(
                    clients.client(client).unwrap().exit_reply(),
                    crate::client::ExitReply::Exit { status, .. } if *status == expected
                )));
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(client)),
                    Some(wait)
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_pane_process(key, |record| record
                            .process()
                            .wait_item()),
                    Some(None)
                );
                assert_eq!(
                    crate::command::queue::cmdq_next(
                        core.command_borrow(),
                        Some(client),
                        &mut driver.io_context()
                    ),
                    1
                );
                assert_eq!(crate::command::test_support::recorded_runs(&continued, b"continued"), 1);
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(client)),
                    None
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// A retained waiting item that is no longer current must not receive a result or be continued.
    #[test]
    fn waiting_commands_do_not_continue_a_non_current_item() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            let key = crate::command::test_support::root::pane(
                &core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let client =
                crate::command::test_support::root::clients::register_test_client(&core, b"non-current");
            let wait = clients
                .admission()
                .append(Some(client), crate::command::test_support::waiting_command(core.client_borrow()));
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0
            );
            clients
                .queue()
                .with_queue(crate::queue::QueueOwner::Client(client), |queue| {
                    queue.remove(wait);
                    assert_eq!(queue.start_next(), None);
                    queue.append(wait);
                });
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_wait_item(Some(wait))
                });

            crate::server::pane_wait::finish_wait(core.server_borrow(), key);

            assert!(
                clients
                    .queue()
                    .with_item(wait, |item| item.lifecycle() == crate::queue::ItemLifecycle::Waiting)
            );
            assert!(clients.with_clients(|clients| matches!(
                clients.client(client).unwrap().exit_reply(),
                crate::client::ExitReply::Exit { status: 0, .. }
            )));
            assert_eq!(
                core.mux_borrow()
                    .with_pane_process(key, |record| record
                        .process()
                        .wait_item()),
                Some(None)
            );
            clients
                .queue()
                .continue_item(wait);
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod copy_jobs {
        use super::*;
        use crate::command::test_support::shared_core;
        use crate::mux::test_support::{model_registry, register_session};
        use bstr::BString;

        fn take_pending(core: &CommandFixture) -> Box<QueueItem> {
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
            let root = std::rc::Rc::downgrade(&core);
            let session = register_session(core.mux_borrow(), 0, b"copy", 1);
            {
                let mux = core.mux_borrow();
                let command = core.command_borrow();
                let batch = command
                    .copy_jobs()
                    .prepare(command, Some(session), BString::from(b"cat"), b"bytes\0\xff".to_vec());
                core.client_borrow()
                    .admission()
                    .append(None, batch);
                assert_eq!(
                    mux.with_registry(|registry| model_registry::session_pins(registry, session)),
                    Some(2)
                );
                assert_eq!(root.strong_count(), 1, "pending callback retained a strong root");

                let pending = take_pending(&core);
                assert_eq!(
                    mux.with_registry(|registry| model_registry::session_pins(registry, session)),
                    Some(2)
                );
                CommandQueues::new(command).release_removed([*pending]);
                assert_eq!(
                    mux.with_registry(|registry| model_registry::session_pins(registry, session)),
                    Some(1)
                );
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
            let root = std::rc::Rc::downgrade(&core);
            let session = register_session(core.mux_borrow(), 0, b"copy", 1);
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
                    .with_registry(|registry| model_registry::session_pins(registry, session)),
                Some(2)
            );
            drop(core);
            assert!(
                root.upgrade()
                    .is_none()
            );

            // A replacement root may issue the same key; cleanup must never touch it.
            let replacement = shared_core();
            let replacement_session = register_session(replacement.mux_borrow(), 0, b"replacement", 1);
            assert_eq!(replacement_session, session);
            drop(pending);
            assert_eq!(
                replacement
                    .mux_borrow()
                    .with_registry(|registry| model_registry::session_pins(registry, session)),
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
        use crate::command::test_support::root::clients::register_test_client;

        let core = crate::command::test_support::test_core();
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
            let core = crate::command::test_support::test_core();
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
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let client = crate::command::test_support::root::clients::register_test_client(&core, b"dead-tree");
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
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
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

    /// An unqueued token batch releases its retained tree share at explicit cancellation.
    #[test]
    fn discarded_continuation_releases_its_tree_owner() {
        let core = crate::command::test_support::test_core();
        let tree = crate::ui::mode::list::test_support::tree();
        let capture = crate::ui::mode::list::test_support::lifetime(&tree);
        let token = core
            .command_borrow()
            .tree_continuations()
            .insert(tree);
        let batch = QueueItemBatch::continuation(
            b"discarded",
            Continuation::TreeRefresh {
                token,
            },
        );
        assert_eq!(std::rc::Rc::strong_count(&capture), 2);

        // When
        CommandQueues::new(core.command_borrow()).discard_batch(batch);

        // Then
        assert_eq!(std::rc::Rc::strong_count(&capture), 1);
    }

    pub(crate) mod lifecycle_traces {
        use super::*;
        use crate::client::KeyEvent;
        use crate::command::queue::CmdCtx;
        use crate::command::table::CmdExec;
        use crate::command::test_support::root::clients::{
            register_test_client, register_test_client_with_session, session,
        };
        use crate::command::test_support::{IoFixture, run_role};
        use crate::events::Events;
        use crate::kernel::error::{Error, MuxError};
        use crate::language::ArgumentParseSpec;
        use crate::language::test_support::command_from_spec;
        use crate::language::{CmdEntryFlags, CmdList, CommandId, CommandSpec, CommandTargetSpec};
        use crate::queue::QueueStateFlags;
        use crate::server::test_support::probe;
        use std::cell::{Cell, RefCell};

        #[test]
        fn continuations_take_and_release_tree_owners_outside_storage_before_completion() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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
                    .insert_after(
                        pending,
                        tail_observer(core.client_borrow(), Rc::clone(&trace), b"tail", &[pending]),
                    );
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
            name: "test-deferred-pins",
            description: "",
            alias: None,
            args: ArgumentParseSpec {
                template: "",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: "",
            source: CommandTargetSpec::NONE,
            target: CommandTargetSpec::NONE,
            flags: CmdEntryFlags::AFTER_HOOK,
        };

        static SAME_GROUP_ENTRY: CommandSpec = CommandSpec {
            name: "test-same-group",
            flags: CmdEntryFlags::empty(),
            ..DEFERRED_ENTRY
        };

        // Tests above command run the tail observer too, so it and its spec live in `command::test_support`.
        pub(crate) use crate::command::test_support::synthetic::{observe_tail, tail_observer};

        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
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
            name: "test-defer-then-normal",
            ..SAME_GROUP_ENTRY
        };

        static DEFER_THEN_ERROR_ENTRY: CommandSpec = CommandSpec {
            name: "test-defer-then-error",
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
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"synchronous-deferred");
                let mut driver = IoFixture::start(owner).unwrap();
                let clients = core.client_borrow();
                let mut list = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                for entry in [entry, &SAME_GROUP_ENTRY] {
                    list.append(command_from_spec(entry, Default::default(), None, 0, Default::default()));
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
                    .append(
                        Some(client),
                        tail_observer(core.client_borrow(), tail_state, b"synchronous-tail", &predecessors),
                    );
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
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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
                list.append(command_from_spec(&DEFERRED_ENTRY, Default::default(), None, 0, Default::default()));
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
                        tail_observer(
                            core.client_borrow(),
                            Rc::new(QueueState::default()),
                            b"duplicate-tail",
                            &[pending],
                        ),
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
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let original_root = std::rc::Rc::downgrade(&root);
                let client = register_test_client(core, b"original");
                let mut driver = IoFixture::start(owner).unwrap();
                let commands = core
                    .client_borrow()
                    .queue();
                let mut list = CmdList::new(
                    commands.list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                list.append(command_from_spec(
                    &SAME_GROUP_ENTRY,
                    Default::default(),
                    None,
                    0,
                    Default::default(),
                ));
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

                let replacement = crate::command::test_support::shared_core();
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
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let command = core.command_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let (window, _, _) = crate::command::test_support::root::split_window(core, 80, 24);
                let session = session(core, b"deferred-pins");
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
                let queue_client = register_test_client(core, b"queue-owner");
                let completion_client = register_test_client_with_session(core, b"completion-owner", session);
                let mut driver = IoFixture::start(owner).unwrap();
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
                    list.append(command_from_spec(entry, Default::default(), None, 0, Default::default()));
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
                            core.client_borrow(),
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
                            let tail =
                                crate::events::test_support::notification_data::queue_item(context.data())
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
