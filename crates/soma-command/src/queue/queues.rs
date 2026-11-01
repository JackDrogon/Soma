use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use bstr::BString;
use rustix::process::getuid;
use soma_client::client_view::ClientView;
use soma_client::queue_admission::cmdq_name;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::bytes::ByteWriter;
use soma_kernel::error::{ClientError, Error, Result};
use soma_kernel::key::key::Key;
use soma_kernel::key_event::KeyEvent;
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_kernel::target::ResolvedTarget;
use soma_language::arg_string::ArgString;
use soma_language::arg_value::ArgValue;
use soma_language::cmd_list::CmdList;
use soma_language::command::Command;
use soma_language::command_spec::CmdEntryFlags;
use soma_platform::account;
use soma_platform::bytes::built_bytes;
use soma_platform::log::log_bytes::LogBytes;
use soma_queue::continuation::Continuation;
use soma_queue::item_order::ItemOrder;
use soma_queue::queue_item::{ItemLifecycle, QueueItem, QueueItemKind};
use soma_queue::queue_item_batch::{QueueItemBatch, cmdq_get_command, cmdq_get_error};
use soma_queue::queue_owner::QueueOwner;
use soma_queue::queue_state::{QueueState, QueueStateFlags};
use soma_server::queue_reports;
use soma_server::server_io::ServerIo;
use soma_ui::mode::list::mode_tree::ModeTree;
use soma_ui::overlay::menu_commands::MenuCommandEvent;

use super::executor::CmdResult;
use super::queue_item_handle::QueueItemHandle;
use crate::command_borrow::CommandBorrow;
use crate::parser;

/// Admission and repeat rules supplied by binding dispatch, not queue-state flags.
#[derive(Clone, Copy)]
pub struct BindingPolicy {
    repeat: bool,
    read_only: bool,
}

impl BindingPolicy {
    /// `repeat` marks the queued item as a repeatable binding; `read_only` admits only read-only commands.
    pub const fn new(repeat: bool, read_only: bool) -> Self {
        Self {
            repeat,
            read_only,
        }
    }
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
            let list = match parser::entry::parse_arguments(self.command, &values, None) {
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
    pub fn queue_binding(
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
    pub fn queue_menu_command(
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
    pub fn queue_key(&self, client: ClientKey, after: Option<QueueItemId>, event: KeyEvent) -> QueueItemId {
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
    pub fn queue_default_binding(&self, value: Rc<CmdList>) {
        let command = self.command;
        command
            .clients()
            .admission()
            .append(None, cmdq_get_command(value, None));
    }

    /// Snapshots table defaults at callback execution, not while scheduling built-in bindings.
    pub fn queue_defaults_done(&self) {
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
    pub fn queue_prompt_accept(&self, client: ClientKey) {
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
    pub fn queue_tree_command(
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
    pub fn queue_tree_prompt_accept(&self, tree: ModeTree, client: ClientKey) {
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
    pub fn queue_tree_refresh(&self, tree: ModeTree, client: Option<ClientKey>) {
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
    pub fn item(&self, id: QueueItemId) -> QueueItemHandle<'a> {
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
    pub fn report_error(
        &self,
        client: Option<ClientKey>,
        command: Option<&Command>,
        build: impl FnOnce(&mut ByteWriter),
    ) {
        queue_reports::report_error(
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
        } else if let Some(name) = account::user_name(uid) {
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
        let list = parser::entry::parse(self.command, text, None)?;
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
                .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"))
        });
        commands.with_item_mut(id, |item| item.defer_completion(retained));
        true
    }

    /// Finishes deferred effects and drains the item's queue, including a lost client's retained queue.
    /// The extra queue pin encloses finish/group release, completion drop, continuation,
    /// draining and the requested turn; releasing it earlier can retire the queue's client.
    pub fn complete_pending(&self, item: QueueItemId, result: CmdResult, io: &mut ServerIo<'_>) -> bool {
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
                .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"))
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
                // Only work owned by a command-side repository holds anything to release.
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
        soma_platform::log_debug!("cmdq_next {name}: empty", name = name);
        return 0;
    };
    let first_lifecycle = commands.with_item(first, |item| item.lifecycle());
    if first_lifecycle == ItemLifecycle::Waiting {
        soma_platform::log_debug!("cmdq_next {name}: waiting", name = name);
        return 0;
    }
    soma_platform::log_debug!("cmdq_next {name}: enter", name = name);
    // Step 2: visit the live front each time, because command effects may insert or prune work.
    'waiting: {
        while let Some(id) = commands.with_queue(owner, ItemOrder::start_next) {
            let (kind, flags, lifecycle, item_name) = commands.with_item(id, QueueItem::log_snapshot);
            soma_platform::log_debug!(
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
        soma_platform::log_debug!("cmdq_next {name}: exit (empty)", name = name);
        return items;
    }
    soma_platform::log_debug!("cmdq_next {name}: exit (wait)", name = name);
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
    use rustix::process::Signal;
    use soma_kernel::geometry::Size;
    use soma_ui::mode::list::mode_tree::ModeTree;

    use super::*;
    use crate::test_fixtures::CommandFixture;

    /// Retains a real tree after its hosting mode exits, so a queue token is its only remaining owner.
    fn closed_tree(core: &CommandFixture) -> ModeTree {
        use soma_server::pane_mode;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::tree::window_tree_mode_state::{WINDOW_TREE_MODE, WindowTreeModeState};

        use crate::test_fixtures::{self, root};

        test_fixtures::initialize_options(core.mux_borrow());
        let pane = root::pane(
            core,
            Size {
                width: 80,
                height: 24,
            },
        );
        let mut retained = None;
        assert!(pane_mode::enter(
            core.server_borrow(),
            pane,
            None,
            &WINDOW_TREE_MODE,
            |context, _| {
                let tree = ModeTree::for_mode::<WindowTreeModeState>(context, None, &[]);
                tree.set_zoomed(None);
                retained = Some(tree.clone());
                drop(context.install_state(WindowTreeModeState::new(tree, ResolvedTarget::ZEROED), false));
                true
            },
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));
        pane_mode::reset_pane(core.server_borrow(), pane);
        retained.unwrap()
    }

    /// C menu.c:553–562 enqueues selection before returning close; here the caller queues the returned
    /// submission, so selection must leave the menu installed and the queue untouched.
    #[test]
    fn selected_commands_are_submitted_while_the_menu_is_still_installed() {
        use soma_kernel::border::BoxLines;
        use soma_kernel::geometry::Point;
        use soma_kernel::mouse::MouseEvent;
        use soma_server::window_menu::{close_menu as menu_close, display_menu as menu_display};
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::overlay::menu::{
            Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec, MenuKeyInput, MenuKeyOutcome, menu_key,
        };

        use crate::queue::queues::cmdq_next;
        use crate::test_fixtures;
        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

        run_role(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let session = session(&core, b"menu-queue");
            test_fixtures::link_window(core.server_borrow(), session, 0, b"menu-queue");
            let client = register_test_client_with_session(&core, b"menu-queue", session);
            let mut driver = IoFixture::start(owner).unwrap();
            let mut menu = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"queue",
            );
            menu.add_item(
                core.ui_borrow(),
                MenuItemSpec {
                    name: b"choose",
                    key: Key::NONE,
                    command: Some(b"set-buffer -b menu-queue accepted"),
                },
                None,
                client,
                None,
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

    pub(crate) mod queue_witnesses {
        use std::rc::Rc;

        use soma_config::options::option_owner::OptionOwner;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::queue::queues::{CommandQueues, cmdq_next};
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::root::control::{queued_client, replies};
        use crate::test_fixtures::{CommandFixture, IoFixture};

        /// Installs a live fallback target and a buffered control client without transport I/O.
        fn control_target(core: &CommandFixture) -> model_key::ClientKey {
            test_fixtures::initialize_options(core.mux_borrow());
            let session = clients::session(core, b"hook-order");
            test_fixtures::link_window(core.server_borrow(), session, 0, b"hook-window");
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

        mod selection_and_origins {
            /// C logs user-hook parse failures but reports expanded non-user failures at the queue origin before returning (hooks.c:156-179).
            #[test]
            fn parse_errors_keep_their_queue_origin_before_the_next_sink() {
                use std::rc::Rc;
                use std::time::Duration;

                use soma_client::client_view::ClientView;
                use soma_config::options::option_def::OptionDef;
                use soma_config::options::option_owner::OptionOwner;
                use soma_config::options::schema::OptionScope;
                use soma_events::event_registry::SinkKind;
                use soma_events::events::Events;
                use soma_events::hooks::hook_monitor_state::release_hook_monitor;
                use soma_events::hooks::hooks::{HookMonitorSpec, Hooks};
                use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
                use soma_events::payload::notification::Notification;
                use soma_events::payload::notification_data::NotificationData;
                use soma_queue::queue_owner::QueueOwner;
                use soma_server::event_dispatch::{self, SinkExecutor};
                use soma_server::monitor_reports;
                use soma_test_harness::local_runtime::run_local as run_role;
                use tokio::time::Instant;

                use super::control_target;
                use crate::queue::queues::{CommandQueues, cmdq_next};
                use crate::test_fixtures::root::control::replies;
                use crate::test_fixtures::{CommandFixture, IoFixture, mock};
                use crate::{configuration, test_fixtures};

                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    event_dispatch::hook_event,
                    event_dispatch::hook_monitor,
                    |server, _, item| {
                        let client = server
                            .clients()
                            .queue()
                            .with_item(item, |item| {
                                item.client()
                                    .unwrap()
                            });
                        let expected = server
                            .formats()
                            .options(OptionOwner::Global)
                            .string(b"@expected-errors");
                        let expected: usize = str::from_utf8(&expected)
                            .unwrap()
                            .parse()
                            .unwrap();
                        let mut bytes = 0;
                        server
                            .control()
                            .store()
                            .state(client)
                            .unwrap()
                            .visit_endpoints(|endpoint| {
                                bytes += endpoint.pending_write_bytes();
                                false
                            });
                        assert_eq!(bytes, expected * b"unknown command: not-an-event-command\n".len());
                        server
                            .mux()
                            .globals()
                            .global_options()
                            .borrow_mut()
                            .set_string(b"@observed", b"yes", false);
                    },
                );
                run_role(|| async {
                    let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &SINKS));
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
                        .append(Some(client), test_fixtures::empty_command(core.client_borrow()));
                    let mut driver = IoFixture::start(owner).unwrap();
                    configuration::startup::finish_startup(core.command_borrow());
                    for (name, item, selected, expected_client_errors) in [
                        (b"@invalid".as_slice(), Some(origin), None, 0),
                        (b"terminal-overrides", Some(origin), Some(OptionScope::WINDOW), 1),
                        (b"terminal-overrides", None, Some(OptionScope::WINDOW), 1),
                    ] {
                        let events = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        );
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_string(
                                b"@expected-errors",
                                expected_client_errors
                                    .to_string()
                                    .as_bytes(),
                                false,
                            );
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_string(b"@observed", b"", false);
                        let target = ClientView::new(core.client_borrow(), client).notification_target();
                        let parser = if selected.is_none() {
                            Some(events.add_sink(name, SinkKind::HookEvent))
                        } else {
                            Hooks::new(core.events_borrow()).add_monitor(
                                HookMonitorSpec {
                                    name,
                                    kind: MonitorTargetKind::MONITOR_SESSION,
                                    id: -1,
                                    format: b"1",
                                    flags: MonitorNotifyFlags::INITIAL,
                                },
                                target,
                                target.session,
                                OptionScope::WINDOW,
                                true,
                            );
                            None
                        };
                        let sink = events.add_sink(name, SinkKind::WaitFor(origin));
                        if selected.is_none() {
                            let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                            if let Some(item) = item {
                                payload.set_queue_item(item);
                            }
                            event_dispatch::fire(core.server_borrow(), Notification::custom(name, payload));
                        } else {
                            let queue = core
                                .client_borrow()
                                .queue();
                            let running = item.map(|_| {
                                let id = core
                                    .client_borrow()
                                    .admission()
                                    .append(None, test_fixtures::empty_command(core.client_borrow()));
                                queue.with_item_mut(id, |item| item.set_client(Some(client)));
                                queue.with_queue(QueueOwner::Global, |order| {
                                    assert_eq!(order.start_next(), Some(id))
                                });
                                id
                            });
                            let deadlines = core
                                .mux_borrow()
                                .deadlines();
                            let cutoff = deadlines
                                .records()
                                .borrow()
                                .revision_cutoff();
                            let due = deadlines
                                .records()
                                .borrow_mut()
                                .pop_due(Instant::now() + Duration::from_secs(2), cutoff)
                                .unwrap();
                            monitor_reports::handle_deadline(core.server_borrow(), due);
                            if let Some(id) = running {
                                // Finishing the running item also clears the queue's current selection.
                                queue.with_queue(QueueOwner::Global, |order| {
                                    order.remove(id);
                                    order.start_next();
                                });
                                CommandQueues::new(core.command_borrow())
                                    .release_removed([*queue.remove_item(id)]);
                            }
                            let monitor = globals
                                .global_window_options()
                                .borrow_mut()
                                .get_only_mut(name)
                                .unwrap()
                                .take_monitor()
                                .unwrap();
                            release_hook_monitor(core.events_borrow(), monitor);
                        }
                        assert_eq!(
                            core.options(OptionOwner::Global)
                                .string(b"@observed"),
                            b"yes"
                        );
                        events.remove_sink(sink);
                        if let Some(parser) = parser {
                            events.remove_sink(parser);
                        }
                    }
                    assert_eq!(replies(&core, client), [b"unknown command: not-an-event-command".to_vec()]);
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
            /// C queues hooks and only reads control data during dispatch (events.c:104-113; hooks.c:74-77; control-notify.c:185-201).
            #[test]
            fn every_hook_and_control_sink_keeps_objects_live_until_their_owner_releases() {
                use std::rc::Rc;

                use soma_client::client_view::ClientView;
                use soma_config::options::option_def::OptionDef;
                use soma_config::options::option_owner::OptionOwner;
                use soma_control::control_clients::ControlClients;
                use soma_events::event_registry::SinkKind;
                use soma_events::events::Events;
                use soma_mux::window::flags::PaneFlags;
                use soma_mux::window::windows::Windows;
                use soma_queue::queue_owner::QueueOwner;
                use soma_server::event_dispatch::{self, SinkExecutor};
                use soma_server::{pane_create, window_lifecycle};
                use soma_test_harness::local_runtime::run_local as run_role;

                use super::{CommandFixture, Notification, NotificationData, control_target, replies};
                use crate::parser;
                use crate::queue::queues::{CommandQueues, cmdq_next};
                use crate::test_fixtures::{IoFixture, mock};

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
                            parser::entry::parse(core.command_borrow(), command, None).unwrap(),
                        )
                        .unwrap();
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_hook(b"window-renamed");
                }

                use crate::test_fixtures;
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    event_dispatch::hook_event,
                    event_dispatch::hook_monitor,
                    |server, notification, _| {
                        let mux = server.mux();
                        let data = notification.data();
                        let window = data
                            .window_key(b"window")
                            .unwrap();
                        let pane = data
                            .pane_key(b"pane")
                            .unwrap();
                        let client = data
                            .client_key(b"client")
                            .unwrap();
                        let target = ClientView::new(server.clients(), client).notification_target();
                        mux.with_registry(|registry| {
                            assert!(
                                registry
                                    .session(
                                        target
                                            .session
                                            .unwrap()
                                    )
                                    .is_some()
                            );
                            for key in [
                                window,
                                target
                                    .window
                                    .unwrap(),
                            ] {
                                assert!(
                                    !registry
                                        .window_storage(key)
                                        .unwrap()
                                        .destroyed()
                                );
                            }
                            for key in [
                                pane,
                                target
                                    .pane
                                    .unwrap(),
                            ] {
                                assert!(
                                    !registry
                                        .pane(key)
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                            }
                            assert_eq!(
                                registry
                                    .window_usage(window)
                                    .unwrap()
                                    .pins,
                                1
                            );
                        });
                        let options = mux
                            .globals()
                            .global_options();
                        let count = server
                            .formats()
                            .options(OptionOwner::Global)
                            .string(b"@sink-count");
                        let count: u32 = str::from_utf8(&count)
                            .unwrap()
                            .parse()
                            .unwrap();
                        options
                            .borrow_mut()
                            .set_string(
                                b"@sink-count",
                                (count + 1)
                                    .to_string()
                                    .as_bytes(),
                                false,
                            );
                    },
                );
                run_role(|| async {
                    let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &SINKS));
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let client = control_target(&core);
                    let window = window_lifecycle::create_window(core.server_borrow(), 8, 4, 0, 0);
                    let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                    // Production unlinked windows always have an owner; this test holds that reference itself.
                    Windows::new(mux).retain_window(window, b"hook payload test");
                    let window_id = mux.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .id()
                    });
                    core.mux_borrow()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@sink-count", b"0", false);
                    let observer = core
                        .client_borrow()
                        .admission()
                        .append(None, test_fixtures::empty_command(core.client_borrow()));
                    ControlClients::new(core.control_borrow()).build_events();
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", SinkKind::WaitFor(observer));
                    // The hook command is only queued payload; the core test table runs `wait-for` as a recorder.
                    rename_hook(&core, b"wait-for hook-ran");
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", SinkKind::WaitFor(observer));
                    let mut driver = IoFixture::start(owner).unwrap();
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                    payload.set_window_key(mux, b"window", window);
                    payload.set_pane_key(mux, b"pane", pane);
                    payload.set(b"new_name", b"sampled");

                    event_dispatch::fire(core.server_borrow(), Notification::WindowRenamed(payload));

                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .string(b"@sink-count"),
                        b"2",
                        "both production sinks must have run"
                    );
                    assert!(
                        !mux.with_registry(|registry| registry
                            .window_storage(window)
                            .unwrap()
                            .destroyed()),
                        "the payload must not own the window"
                    );
                    window_lifecycle::release_window(core.server_borrow(), window, b"hook payload test");
                    assert_eq!(
                        replies(&core, client),
                        [format!("%unlinked-window-renamed {window_id} sampled").into_bytes()]
                    );
                    mux.with_registry(|registry| {
                        assert_eq!(registry.window_key_by_id(window_id), None);
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .pins,
                            0
                        );
                        assert!(
                            registry
                                .session(
                                    target
                                        .session
                                        .unwrap()
                                )
                                .is_some()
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
                    let queue = core
                        .client_borrow()
                        .queue();
                    queue.with_queue(QueueOwner::Global, |order| order.remove(observer));
                    CommandQueues::new(core.command_borrow()).release_removed([*queue.remove_item(observer)]);
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// C control_error emits exactly one matching begin, parse diagnostic and error when its callback runs (control.c:673-683).
        #[test]
        fn control_parse_error_is_deferred_and_framed_once() {
            use crate::test_fixtures;
            run_role(|| async {
                let owner = test_fixtures::test_core();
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

        /// C resolves client, source and target before execution and restores temporary clients before completion.
        #[test]
        fn lookup_precedence_and_temporary_client_restoration_precede_completion() {
            use std::rc::Rc;

            use soma_config::options::option_owner::OptionOwner;
            use soma_events::event_registry::SinkKind;
            use soma_kernel::queue_item::QueueFlow;
            use soma_language::command_id::CommandId;
            use soma_server::event_dispatch::{self, SinkExecutor};

            use crate::queue::executor::Executor;
            use crate::queue::queues::cmdq_next;
            use crate::test_fixtures::{CommandFixture, IoFixture, mock};

            static EXECUTOR: Executor = Executor::new(
                |id, command, context| {
                    if !matches!(id, CommandId::DisplayPopup | CommandId::SwapPane) {
                        return mock::command(id, command, context);
                    }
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
                    if id == CommandId::SwapPane {
                        assert_ne!(
                            context
                                .source()
                                .pane_key(),
                            context
                                .target()
                                .pane_key()
                        );
                    } else {
                        context.print_data(b"exec");
                    }
                    Ok(QueueFlow::Normal)
                },
                mock::continuation,
                mock::file_event,
                mock::prompt_input,
            );
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                |server, notification, item| {
                    let error = notification.name() == b"command-error";
                    server
                        .clients()
                        .queue()
                        .with_item(item, |item| {
                            assert_eq!(item.client(), if error { None } else { item.target_client() });
                            if !error {
                                assert!(
                                    item.client()
                                        .is_some()
                                );
                                // The command's output is already queued to the control client before its
                                // after hook; the framing lines around it make the exact byte count unspecific.
                                let mut bytes = 0;
                                server
                                    .control()
                                    .store()
                                    .state(
                                        item.client()
                                            .unwrap(),
                                    )
                                    .unwrap()
                                    .visit_endpoints(|endpoint| {
                                        bytes += endpoint.pending_write_bytes();
                                        false
                                    });
                                assert!(bytes >= b"exec\n".len());
                            }
                        });
                    let name = if error { b"@errors".as_slice() } else { b"@after" };
                    let options = server
                        .mux()
                        .globals()
                        .global_options();
                    let value = server
                        .formats()
                        .options(OptionOwner::Global)
                        .string(name);
                    let count: u32 = str::from_utf8(&value)
                        .unwrap()
                        .parse()
                        .unwrap();
                    options
                        .borrow_mut()
                        .set_string(
                            name,
                            (count + 1)
                                .to_string()
                                .as_bytes(),
                            false,
                        );
                },
            );

            use crate::test_fixtures;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = IoFixture::start(owner).unwrap();
                for name in [b"@errors".as_slice(), b"@after"] {
                    core.mux_borrow()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(name, b"0", false);
                }
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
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
                    // No catalogue command combines mandatory -c with a pane source: use the real specifications separately.
                    let words = if client_name == "absent-client" || expected.is_none() {
                        vec![
                            b"display-popup".as_slice(),
                            b"-c",
                            client_name.as_bytes(),
                            b"-t",
                            target.as_bytes(),
                        ]
                    } else {
                        vec![b"swap-pane".as_slice(), b"-s", source.as_bytes(), b"-t", target.as_bytes()]
                    };
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(None, test_fixtures::catalogue_command(core.client_borrow(), &words, None));
                    let error = events.add_sink(b"command-error", SinkKind::WaitFor(item));
                    let after = events.add_sink(b"after-display-popup", SinkKind::WaitFor(item));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    events.remove_sink(error);
                    events.remove_sink(after);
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
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@errors"),
                    b"3"
                );
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@after"),
                    b"1"
                );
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
                core.client_borrow()
                    .admission()
                    .append(
                        None,
                        test_fixtures::catalogue_command(
                            core.client_borrow(),
                            &[b"swap-pane", b"-s", b"hook-order:0.1", b"-t", b"hook-order:0.2"],
                            None,
                        ),
                    );
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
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
            use soma_server::event_dispatch;

            use crate::{parser, test_fixtures};
            run_role(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                test_fixtures::initialize_options(core.mux_borrow());
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@suppressed", b"SUPPRESSED_HOOK=unexpected", false);
                let mut driver = IoFixture::start(owner).unwrap();
                // The origin item is only a payload; the core test table runs `wait-for` as a recorder.
                let list = parser::entry::parse(core.command_borrow(), b"wait-for origin", None).unwrap();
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

                event_dispatch::fire(core.server_borrow(), Notification::custom(b"@suppressed", payload));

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
    }

    pub(crate) mod reentrant_hook {
        use std::rc::Rc;

        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_kernel::pane_id::PaneId;
        use soma_kernel::queue_item::{QueueFlow, QueueItemId};
        use soma_kernel::target::ResolvedTarget;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item::QueueItemKind;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::queue::cmd_ctx::CmdCtx;
        use crate::queue::executor::{CmdResult, Executor};
        use crate::queue::queues::cmdq_next;
        use crate::test_fixtures;
        use crate::test_fixtures::{CommandFixture, IoFixture, mock, queue_trace, record_trace};

        const EVENT: &str = "pane-killing-hook-test";

        static EXECUTOR: Executor =
            Executor::new(execute, mock::continuation, mock::file_event, mock::prompt_input);
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );

        /// Both catalogue commands have the targetless, hook-free flags of the original handlers.
        fn execute(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            if id == CommandId::KillServer {
                let pane = context
                    .state()
                    .current_target()
                    .pane
                    .unwrap();
                record_trace(context.state(), "hook-kill");
                let pane_id = context
                    .command_borrow()
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .id()
                    });
                context
                    .state()
                    .add_format(b"killed-pane-id", |value| {
                        value.bytes(
                            pane_id
                                .get()
                                .to_string()
                                .as_bytes(),
                        )
                    });
                let core = context.command_borrow();
                use soma_mux::window::panes::Panes;
                use soma_server::window_lifecycle;
                let panes = Panes::new(core.mux());
                panes.detach_destroyed_pane(pane);
                panes.finish_pane_destroy(pane);
                window_lifecycle::reclaim_pane(core.server(), pane);
                return Ok(QueueFlow::Normal);
            }
            if id == CommandId::WaitFor
                && command
                    .args()
                    .string(0)
                    .unwrap()
                    == b"hook-followup"
            {
                let pane_id = test_fixtures::recorded_runs(context.state(), b"killed-pane-id") as u32;
                assert_eq!(
                    context
                        .command_borrow()
                        .mux()
                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(pane_id))),
                    None
                );
                record_trace(context.state(), "hook-followup");
                return Ok(QueueFlow::Normal);
            }
            mock::command(id, command, context)
        }

        /// Recipient IDs select the stage; their owned queue state carries the shared trace and target.
        fn observe(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
            let clients = server.clients();
            let (stage, log) = clients
                .queue()
                .with_item(item, |item| {
                    let QueueItemKind::Command {
                        list,
                        index,
                    } = item.kind()
                    else {
                        panic!("observer owns a catalogue command");
                    };
                    let command = &list.commands()[*index];
                    (
                        command
                            .args()
                            .string(0)
                            .unwrap()
                            .to_vec(),
                        Rc::clone(item.state()),
                    )
                });
            let pane = log
                .current_target()
                .pane
                .unwrap();
            assert_eq!(
                notification
                    .data()
                    .pane_key(b"pane"),
                Some(pane)
            );
            match stage.as_slice() {
                b"before" => {
                    server
                        .mux()
                        .with_registry(|registry| {
                            let id = registry
                                .pane(pane)
                                .unwrap()
                                .id();
                            assert_eq!(registry.pane_key_by_id(id), Some(pane));
                        });
                    record_trace(&log, "notification-before");
                }
                b"enqueue" => {
                    record_trace(&log, "hook-enqueued");
                    for words in [&[b"kill-server".as_slice()][..], &[b"wait-for".as_slice(), b"hook-followup"]]
                    {
                        let batch = test_fixtures::catalogue_command(clients, words, Some(Rc::clone(&log)));
                        clients
                            .admission()
                            .append(None, batch);
                    }
                }
                b"after" => record_trace(&log, "notification-after"),
                _ => panic!("unknown recipient stage"),
            }
        }

        #[test]
        fn pane_killing_hook_keeps_dispatch_and_followup_order() {
            use soma_server::{event_dispatch, pane_create, window_lifecycle};

            use crate::test_fixtures;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                let mut driver = IoFixture::start(owner).expect("failed to start hook test driver");
                let pane_key = {
                    test_fixtures::initialize_options(mux);
                    let window = window_lifecycle::create_window(core.server_borrow(), 1, 1, 0, 0);
                    pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default())
                };
                let pane_id = mux.with_registry(|registry| {
                    registry
                        .pane(pane_key)
                        .unwrap()
                        .id()
                });
                let log = Rc::new(QueueState::new(
                    Some(ResolvedTarget {
                        pane: Some(pane_key),
                        ..ResolvedTarget::EMPTY
                    }),
                    None,
                    QueueStateFlags::empty(),
                ));
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let clients = core.client_borrow();
                let observers = [b"before".as_slice(), b"enqueue", b"after"].map(|stage| {
                    let batch =
                        test_fixtures::catalogue_command(clients, &[b"wait-for", stage], Some(Rc::clone(&log)));
                    let item = clients
                        .admission()
                        .append(None, batch);
                    clients
                        .queue()
                        .with_queue(QueueOwner::Global, |queue| queue.remove(item));
                    (item, events.add_sink(EVENT.as_bytes(), SinkKind::WaitFor(item)))
                });

                let mut payload = NotificationData::new();
                payload.set_pane_key(mux, b"pane", pane_key);
                event_dispatch::fire(core.server_borrow(), Notification::custom(EVENT.as_bytes(), payload));
                record_trace(&log, "caller-after-fire");
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                record_trace(&log, "caller-after-queue");

                for (item, sink) in observers {
                    events.remove_sink(sink);
                    super::CommandQueues::new(core.command_borrow()).release_removed([*clients
                        .queue()
                        .remove_item(item)]);
                }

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
                assert_eq!(mux.with_registry(|registry| registry.pane_key_by_id(pane_id)), None);

                driver
                    .shutdown()
                    .await
                    .expect("hook test driver shutdown failed");
            })
            .expect("failed to create hook test runtime");
        }
    }

    mod command_errors {
        use soma_client::client_view::ClientView;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::error::{ClientError, Error};

        use crate::queue::queues::{CommandQueues, cmdq_next};
        use crate::test_fixtures::root::clients as test_fixtures;

        /// Given a read-only command callback, when its queue runs, then it reports once and fails.
        #[test]
        fn read_only_failure_reported() {
            use soma_test_harness::local_runtime;

            use crate::test_fixtures::root::control;
            use crate::{parser, queue, test_fixtures as command_test_support};
            local_runtime::run_local(|| async {
                // Given
                let owner = command_test_support::test_core();
                let core = owner.shared_state();
                command_test_support::initialize_options(core.mux_borrow());
                let client = control::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let list = parser::entry::parse(core.command_borrow(), b"set-buffer refused", None).unwrap();
                CommandQueues::new(core.command_borrow()).queue_binding(
                    &list,
                    None,
                    Some(client),
                    None,
                    None,
                    queue::queues::BindingPolicy::new(false, true),
                );
                let mut driver = command_test_support::IoFixture::start(owner).unwrap();

                // When
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // Then
                let replies = control::replies(&core, client);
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
            use soma_config::options;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures as command_test_support;
            // Given
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
            let failed = test_fixtures::register_test_client(&core, b"failed");
            let other = test_fixtures::register_test_client(&core, b"other");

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
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::{IoFixture, empty_command};

        run_role(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let queue_client = register_test_client(&core, b"queue");
            let invoking_client = register_test_client(&core, b"invoking");
            let admission = clients.admission();
            let anchor = admission.append(Some(queue_client), empty_command(core.client_borrow()));
            let tail = admission.append(Some(queue_client), empty_command(core.client_borrow()));
            let store = clients.queue();
            store.with_item_mut(anchor, |item| item.set_client(Some(invoking_client)));
            let mut list = CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            use soma_language::catalogue::registration;
            for _ in 0..2 {
                let mut words = [ArgValue::from("wait-for"), ArgValue::from("inserted")];
                registration::append_parsed(&mut list, &mut words, None, 0, Default::default()).unwrap();
            }
            let batch = cmdq_get_command(Rc::new(list), None);
            let last = admission.insert_after(anchor, batch);
            let first = store.with_queue(QueueOwner::Client(queue_client), |queue| queue.items()[1]);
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
        use soma_client::exit_reply::ExitReply;
        use soma_server::pane_wait;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            for (status, expected) in [
                (None, 128 + Signal::HUP.as_raw()),
                (Some(0), 0),
                (Some(7 << 8), 7),
                (Some(Signal::TERM.as_raw()), 128 + Signal::TERM.as_raw()),
                (Some(0x7f | Signal::STOP.as_raw() << 8), 128 + Signal::HUP.as_raw()),
            ] {
                let key = root::pane(
                    &core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let client = clients::register_test_client(&core, b"waiting");
                let wait = clients
                    .admission()
                    .append(Some(client), test_fixtures::waiting_command(core.client_borrow()));
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                let continued = Rc::new(QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::recording_command(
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

                pane_wait::finish_wait(core.server_borrow(), key);

                assert!(clients.with_clients(|clients| matches!(
                    clients.client(client).unwrap().exit_reply(),
                    ExitReply::Exit { status, .. } if *status == expected
                )));
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    Some(wait)
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_pane_process(key, |record| record
                            .process()
                            .wait_item()),
                    Some(None)
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                assert_eq!(test_fixtures::recorded_runs(&continued, b"continued"), 1);
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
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
        use soma_client::exit_reply::ExitReply;
        use soma_server::pane_wait;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            let key = root::pane(
                &core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let client = clients::register_test_client(&core, b"non-current");
            let wait = clients
                .admission()
                .append(Some(client), test_fixtures::waiting_command(core.client_borrow()));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            clients
                .queue()
                .with_queue(QueueOwner::Client(client), |queue| {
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

            pane_wait::finish_wait(core.server_borrow(), key);

            assert!(
                clients
                    .queue()
                    .with_item(wait, |item| item.lifecycle() == ItemLifecycle::Waiting)
            );
            assert!(clients.with_clients(|clients| matches!(
                clients.client(client).unwrap().exit_reply(),
                ExitReply::Exit { status: 0, .. }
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
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod copy_jobs {
        use std::rc::Rc;

        use bstr::BString;
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_kernel::model_key::SessionKey;
        use soma_mux::session::sessions::{SessionInit, Sessions};
        use soma_queue::queue_item::QueueItem;
        use soma_queue::queue_owner::QueueOwner;

        use crate::queue::queues::CommandQueues;
        use crate::test_fixtures::{CommandFixture, shared_core};

        fn copy_session(core: &CommandFixture, name: &[u8]) -> SessionKey {
            Sessions::new(core.mux_borrow()).register_session(SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
                termios: None,
            })
        }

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
            let root = Rc::downgrade(&core);
            let session = copy_session(&core, b"copy");
            {
                let mux = core.mux_borrow();
                let command = core.command_borrow();
                let batch = command
                    .copy_jobs()
                    .prepare(command, Some(session), BString::from(b"cat"), b"bytes\0\xff".to_vec());
                core.client_borrow()
                    .admission()
                    .append(None, batch);
                let sessions = Sessions::new(mux);
                sessions.unpin(session, b"test owner");
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_none()
                );
                assert_eq!(root.strong_count(), 1, "pending callback retained a strong root");

                let pending = take_pending(&core);
                let mut cutoff = core.deferred_free_turn_cutoff(64);
                assert_eq!(core.pop_deferred_free(&mut cutoff), None);
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_none()
                );
                CommandQueues::new(command).release_removed([*pending]);
                let mut cutoff = core.deferred_free_turn_cutoff(64);
                assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_some()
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
            let root = Rc::downgrade(&core);
            let session = copy_session(&core, b"copy");
            let batch = core
                .command_borrow()
                .copy_jobs()
                .prepare(core.command_borrow(), Some(session), BString::from(b"cat"), Vec::new());
            core.client_borrow()
                .admission()
                .append(None, batch);
            let pending = take_pending(&core);
            let sessions = Sessions::new(core.mux_borrow());
            sessions.unpin(session, b"test owner");
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            drop(core);
            assert!(
                root.upgrade()
                    .is_none()
            );

            // A replacement root may issue the same key; cleanup must never touch it.
            let replacement = shared_core();
            let replacement_session = copy_session(&replacement, b"replacement");
            assert_eq!(replacement_session, session);
            drop(pending);
            let mut cutoff = replacement.deferred_free_turn_cutoff(64);
            assert_eq!(replacement.pop_deferred_free(&mut cutoff), None);
            let sessions = Sessions::new(replacement.mux_borrow());
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            sessions.unpin(session, b"replacement owner");
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_some()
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
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients::register_test_client;

        let core = test_fixtures::test_core();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let first_name = core
            .client_borrow()
            .with_clients(|clients| cmdq_name(clients.client(first)));
        let second_name = core
            .client_borrow()
            .with_clients(|clients| cmdq_name(clients.client(second)));
        assert_eq!(first_name, b"<first>");
        assert_eq!(second_name, b"<second>");
        assert_eq!(cmdq_name(None), b"<global>");
    }

    mod current_item {
        use super::*;
        use crate::test_fixtures::completed_item;

        /// Given an empty root queue, when queried, then neither an unknown item nor a running item is found.
        #[test]
        fn empty_queues_have_no_current_item() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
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
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let client = clients::register_test_client(&core, b"dead-tree");
            let tree = closed_tree(&core);
            let share = Rc::clone(tree.interaction());
            CommandQueues::new(core.command_borrow()).queue_tree_refresh(tree, Some(client));
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::DEAD, ClientFlags::empty())
                });
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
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
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let tree = closed_tree(&core);
        let capture = Rc::clone(tree.interaction());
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
        assert_eq!(Rc::strong_count(&capture), 2);

        // When
        CommandQueues::new(core.command_borrow()).discard_batch(batch);

        // Then
        assert_eq!(Rc::strong_count(&capture), 1);
    }

    pub(crate) mod lifecycle_traces {
        use soma_client::client_borrow;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_kernel::error::{Error, MuxError};
        use soma_kernel::key_event::KeyEvent;
        use soma_language::catalogue::registration;
        use soma_language::cmd_list::CmdList;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_state::QueueStateFlags;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::session_links;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::queue::cmd_ctx::CmdCtx;
        use crate::queue::executor::Executor;
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients::{
            register_test_client, register_test_client_with_session, session,
        };
        use crate::test_fixtures::{IoFixture, mock, root};

        #[test]
        fn continuations_take_and_release_tree_owners_outside_storage_before_completion() {
            use crate::queue::continuations;
            use crate::test_fixtures;

            fn observe_tail(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
                if id == CommandId::WaitFor {
                    let commands = context
                        .command_borrow()
                        .clients()
                        .queue();
                    commands.with_queue(QueueOwner::Global, |queue| {
                        assert_eq!(
                            queue.items(),
                            &[context.item_id()],
                            "the previous item is removed before the tail"
                        );
                    });
                    test_fixtures::record_trace(context.state(), "tail");
                    return Ok(QueueFlow::Normal);
                }
                mock::command(id, command, context)
            }
            static EXECUTOR: Executor =
                Executor::new(observe_tail, mock::continuation, mock::file_event, mock::prompt_input);
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let trace = Rc::new(QueueState::default());
                let tree = closed_tree(core);
                let share = Rc::clone(tree.interaction());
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
                let pending_owner = commands.with_item(pending, |item| Rc::downgrade(item.state()));
                commands.with_queue(QueueOwner::Global, |queue| assert_eq!(queue.start_next(), Some(pending)));
                let work = continuations::take(command, pending);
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
                test_fixtures::record_trace(&trace, "invoke");
                assert!(continuations::dispatch(command, pending, work, &mut driver.io_context()).is_ok());
                assert_eq!(Rc::strong_count(&share), 1);
                commands.with_item_mut(pending, |item| {
                    assert_eq!(item.lifecycle(), ItemLifecycle::Pending);
                    item.set_lifecycle(ItemLifecycle::Fired);
                });
                test_fixtures::record_trace(&trace, "owner-release");
                clients
                    .admission()
                    .insert_after(
                        pending,
                        test_fixtures::catalogue_command(
                            core.client_borrow(),
                            &[b"wait-for", b"tail"],
                            Some(Rc::clone(&trace)),
                        ),
                    );
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert_eq!(test_fixtures::queue_trace(&trace), ["invoke", "owner-release", "tail"]);
                commands.with_queue(QueueOwner::Global, |queue| {
                    assert!(
                        queue
                            .items()
                            .is_empty()
                    )
                });
                assert_eq!(pending_owner.strong_count(), 0, "the removed item releases its state");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static EXECUTOR: Executor =
            Executor::new(execute, mock::continuation, mock::file_event, mock::prompt_input);
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );

        /// Binds targetless catalogue commands with the same hook flags as the original handlers.
        fn execute(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            match id {
                CommandId::BindKey => defer_for_event_client(command, context),
                CommandId::KillServer => defer_then_finish(context, Ok(QueueFlow::Normal)),
                CommandId::WaitFor => {
                    let label: &[u8] = command
                        .args()
                        .string(0)
                        .unwrap();
                    match label {
                        b"error" => defer_then_finish(context, Err(MuxError::PaneExited.into())),
                        b"same-group" => {
                            context
                                .state()
                                .add_format(b"same-group-ran", |value| value.bytes(b"yes"));
                            Ok(QueueFlow::Normal)
                        }
                        label => {
                            let mut payload = NotificationData::new();
                            payload.set_queue_item(context.item_id());
                            event_dispatch::fire(
                                context
                                    .command_borrow()
                                    .server(),
                                Notification::custom(label, payload),
                            );
                            Ok(QueueFlow::Normal)
                        }
                    }
                }
                _ => mock::command(id, command, context),
            }
        }

        /// Keeps a list's commands in one real parser group for pruning assertions.
        fn command_list(core: &CommandFixture, commands: &[&[&[u8]]]) -> Rc<CmdList> {
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            for words in commands {
                let mut values: Vec<_> = words
                    .iter()
                    .map(|word| ArgValue::from(*word))
                    .collect();
                registration::append_parsed(&mut list, &mut values, None, 0, Default::default()).unwrap();
            }
            Rc::new(list)
        }

        /// An unqueued real item owns the observer's state, replacing the old closure capture.
        fn observer(core: &CommandFixture, state: Rc<QueueState>, client: Option<ClientKey>) -> QueueItemId {
            let clients = core.client_borrow();
            let batch = test_fixtures::catalogue_command(clients, &[b"wait-for", b"observer"], Some(state));
            let item = clients
                .admission()
                .append(None, batch);
            clients
                .queue()
                .with_queue(QueueOwner::Global, |queue| queue.remove(item));
            // This is a non-owning client identity, like a notification's target, not an admission pin.
            clients
                .queue()
                .with_item_mut(item, |item| item.set_client(client));
            item
        }

        fn record_pins(state: &QueueState, label: &str, pins: (usize, usize)) {
            test_fixtures::record_trace(state, &format!("{label}:{}:{}", pins.0, pins.1));
        }

        /// Observes live queue and pin state synchronously without holding storage across reentry.
        fn observe(server: ServerBorrow<'_>, notification: &Notification, observer: QueueItemId) {
            let clients = server.clients();
            let commands = clients.queue();
            let (queue_client, duplicate) = commands.with_item(observer, |item| {
                (
                    item.client(),
                    item.state()
                        .formats()
                        .contains_key(b"duplicate".as_slice()),
                )
            });
            let owner = queue_client.map_or(QueueOwner::Global, QueueOwner::Client);
            let current = commands.with_queue(owner, |queue| {
                queue
                    .current()
                    .unwrap()
            });
            if duplicate {
                if notification.name() == b"command-error" {
                    let completion = commands.with_item_mut(current, QueueItem::take_deferred_completion);
                    assert!(completion.is_none());
                    assert_eq!(commands.with_item(current, QueueItem::lifecycle), ItemLifecycle::Waiting);
                    commands.with_item(observer, |item| {
                        test_fixtures::record_trace(item.state(), "finish");
                        test_fixtures::record_trace(item.state(), "duplicate-rejected");
                    });
                } else {
                    commands.with_item(observer, |item| test_fixtures::record_trace(item.state(), "tail"));
                }
                return;
            }
            let queue_client = queue_client.unwrap();
            if notification.name() == b"synchronous-tail" {
                assert_eq!(clients.with_clients(|clients| clients.client_pins(queue_client)), Some(2));
                commands.with_item(observer, |item| {
                    assert_eq!(Rc::strong_count(item.state()), 1, "only the observer retains predecessor state");
                    let state = item.state();
                    assert_eq!(
                        state
                            .formats()
                            .contains_key(b"same-group-ran".as_slice()),
                        test_fixtures::recorded_runs(state, b"fails") == 0
                    );
                    state.add_format(b"observed", |value| value.bytes(b"1"));
                });
                return;
            }
            let completion_client = commands.with_item(observer, |item| {
                item.state()
                    .event()
                    .client
                    .unwrap()
            });
            let pins = client_pins(clients, queue_client, completion_client);
            let tail = notification.name() == b"deferred-tail";
            if tail {
                commands.with_queue(owner, |queue| assert_eq!(queue.items(), &[current]));
                assert_eq!(pins, (3, 1), "only the base, tail and extra queue pins remain");
            } else {
                let fails = notification.name() == b"command-error";
                commands.with_item(current, |item| {
                    assert_eq!(item.lifecycle(), ItemLifecycle::Waiting);
                    assert!(!item.has_deferred_completion(), "completion has moved out of storage");
                    assert_eq!(item.client(), Some(if fails { queue_client } else { completion_client }));
                });
                commands.with_queue(owner, |queue| {
                    assert_eq!(
                        queue
                            .items()
                            .len(),
                        3,
                        "finish effects must precede group removal"
                    )
                });
                assert_eq!(pins, (5, 2), "extra queue and deferred pins enclose finish effects");
            }
            commands.with_item(observer, |item| {
                let state = item.state();
                if tail {
                    // Every predecessor owns this state: the sole observer reference proves storage released both.
                    assert_eq!(Rc::strong_count(state), 1, "predecessor items must be removed before the tail");
                    assert_eq!(
                        state
                            .formats()
                            .contains_key(b"same-group-ran".as_slice()),
                        test_fixtures::recorded_runs(state, b"fails") == 0
                    );
                }
                record_pins(state, if tail { "tail" } else { "finish" }, pins);
            });
        }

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
            inputs: client_borrow::ClientBorrow<'_>,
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
            assert_synchronous_deferred_release(b"kill-server", false);
        }

        /// Pins C cmdq_next's error pruning boundary when Rust discards an unused deferred completion.
        #[test]
        fn synchronous_error_after_deferring_prunes_and_releases_pins_before_the_tail() {
            assert_synchronous_deferred_release(b"wait-for error", true);
        }

        /// Drives both synchronous results through the same queue-owned pin and list lifetimes.
        fn assert_synchronous_deferred_release(entry: &[u8], fails: bool) {
            use crate::parser::entry as parser_entry;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"synchronous-deferred");
                let mut driver = IoFixture::start(owner).unwrap();
                let clients = core.client_borrow();
                let mut source = entry.to_vec();
                source.extend_from_slice(b"; wait-for same-group");
                let list = parser_entry::parse(core.command_borrow(), &source, None).unwrap();
                let list_owner = Rc::downgrade(&list);
                let state = Rc::new(QueueState::default());
                state.add_format(b"fails", |value| value.bytes(if fails { b"1" } else { b"0" }));
                let state_owner = Rc::downgrade(&state);
                let batch = cmdq_get_command(list, Some(Rc::clone(&state)));
                clients
                    .admission()
                    .append(Some(client), batch);
                let observed = observer(core, state, Some(client));
                clients
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::catalogue_command(clients, &[b"wait-for", b"synchronous-tail"], None),
                    );
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"synchronous-tail", SinkKind::WaitFor(observed));

                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    if fails { 2 } else { 3 }
                );
                clients
                    .queue()
                    .with_item(observed, |item| {
                        assert_eq!(test_fixtures::recorded_runs(item.state(), b"observed"), 1)
                    });
                assert_eq!(list_owner.strong_count(), 0);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                CommandQueues::new(core.command_borrow()).release_removed([*clients
                    .queue()
                    .remove_item(observed)]);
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
            use crate::test_fixtures;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let queues = CommandQueues::new(command);
                let list = command_list(core, &[&[b"bind-key", b"deferred"]]);
                let list_owner = Rc::downgrade(&list);
                let pending = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                let state = Rc::new(QueueState::default());
                state.add_format(b"duplicate", |value| value.bytes(b"yes"));
                let observed = observer(core, state, None);
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let sink = events.add_sink(b"command-error", SinkKind::WaitFor(observed));
                let tail_sink = events.add_sink(b"duplicate-tail", SinkKind::WaitFor(observed));
                clients
                    .admission()
                    .append(
                        None,
                        test_fixtures::catalogue_command(clients, &[b"wait-for", b"duplicate-tail"], None),
                    );

                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                clients
                    .queue()
                    .with_item(observed, |item| assert!(test_fixtures::queue_trace(item.state()).is_empty()));
                assert!(queues.complete_pending(
                    pending,
                    Err(MuxError::PaneExited.into()),
                    &mut driver.io_context()
                ));
                clients
                    .queue()
                    .with_item(observed, |item| {
                        test_fixtures::record_trace(item.state(), "returned");
                        assert_eq!(
                            test_fixtures::queue_trace(item.state()),
                            ["finish", "duplicate-rejected", "tail", "returned"]
                        );
                    });
                assert_eq!(list_owner.strong_count(), 0);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                events.remove_sink(sink);
                events.remove_sink(tail_sink);
                queues.release_removed([*clients
                    .queue()
                    .remove_item(observed)]);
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
            use std::mem;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let original_root = Rc::downgrade(&root);
                let client = register_test_client(core, b"original");
                let mut driver = IoFixture::start(owner).unwrap();
                let commands = core
                    .client_borrow()
                    .queue();
                let list = command_list(core, &[&[b"wait-for", b"same-group"]]);
                let state = Rc::new(QueueState::default());
                let list_owner = Rc::downgrade(&list);
                let state_owner = Rc::downgrade(&state);
                let tree = closed_tree(core);
                let capture = Rc::clone(tree.interaction());
                let capture_owner = Rc::downgrade(&capture);
                drop(capture);
                let batch = cmdq_get_command(list, Some(state));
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
                core.client_borrow()
                    .admission()
                    .append(Some(client), batch);
                core.client_borrow()
                    .admission()
                    .append(Some(client), callback);
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(3)
                );
                let ids = commands.with_queue(QueueOwner::Client(client), |queue| mem::take(queue.items_mut()));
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

                let replacement = test_fixtures::shared_core();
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
                let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let command = core.command_borrow();
                test_fixtures::initialize_options(core.mux_borrow());
                let (window, _, _) = root::split_window(core, 80, 24);
                let session = session(core, b"deferred-pins");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                session_links::set_current(core.server_borrow(), session, Some(link));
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
                state.add_format(b"fails", |value| value.bytes(if fails { b"1" } else { b"0" }));
                let list = command_list(core, &[&[b"bind-key", b"deferred"], &[b"wait-for", b"same-group"]]);
                let list_lifetime = Rc::downgrade(&list);
                let batch = cmdq_get_command(list, Some(Rc::clone(&state)));
                clients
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
                let observed = observer(core, state, Some(queue_client));
                clients
                    .admission()
                    .append(
                        Some(queue_client),
                        test_fixtures::catalogue_command(clients, &[b"wait-for", b"deferred-tail"], None),
                    );
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let tail_sink = events.add_sink(b"deferred-tail", SinkKind::WaitFor(observed));
                let hook = if fails {
                    b"command-error".as_slice()
                } else {
                    b"after-bind-key"
                };
                let sink = events.add_sink(hook, SinkKind::WaitFor(observed));

                assert_eq!(client_pins(clients, queue_client, completion_client), (4, 1));
                assert_eq!(cmdq_next(command, Some(queue_client), &mut driver.io_context()), 0);
                let pins = client_pins(clients, queue_client, completion_client);
                assert_eq!(pins, (4, 2));
                clients
                    .queue()
                    .with_item(observed, |item| record_pins(item.state(), "waiting", pins));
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
                clients
                    .queue()
                    .with_item(observed, |item| {
                        record_pins(item.state(), "returned", pins);
                        assert_eq!(
                            test_fixtures::queue_trace(item.state()),
                            ["waiting:4:2", "finish:5:2", "tail:3:1", "returned:1:1"]
                        );
                        assert_eq!(
                            Rc::strong_count(item.state()),
                            1,
                            "no removed item retains the shared state"
                        );
                    });
                let commands = clients.queue();
                commands.with_queue(QueueOwner::Client(queue_client), |queue| {
                    assert!(
                        queue
                            .items()
                            .is_empty()
                    )
                });
                events.remove_sink(sink);
                events.remove_sink(tail_sink);
                queues.release_removed([*commands.remove_item(observed)]);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
