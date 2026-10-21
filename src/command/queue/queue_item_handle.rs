//! Queue item ownership, shared command state and dispatch from tmux `cmd-queue.c`.
//! Handler contexts live in a private child; callbacks and deferred completion
//! keep their existing queue-owned lifetimes here.

use super::cmd_ctx::{CmdCtx, CommandSnapshot};
use super::queues::CommandQueues;
use crate::client::queue_admission::cmdq_name;
use crate::queue::{QueueItem, QueueItemKind, QueueState, QueueStateFlags};

use crate::command::CommandBorrow;
use crate::command::target::{FindFlags, FindState, find_client, find_target_bytes};
use crate::control::ControlGuard;
use crate::events::{Notification, NotificationData};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Error, Result, diagnostic};
use crate::server::ServerIo;
use bstr::{BStr, BString};
use std::rc::Rc;

use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::log::{LogBytes, log_get_level};

use crate::command::table::CmdResult;
use crate::kernel::queue_item::QueueFlow;
use crate::language::{CmdEntryFlags, CmdList, Command, CommandTargetSpec};

use crate::kernel::error::Message;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;

/// A queue item identity paired with its command inputs. Each method borrows the
/// command state only for that call, so callbacks never retain a registry guard.
#[derive(Clone, Copy)]
pub(crate) struct QueueItemHandle<'root> {
    command: CommandBorrow<'root>,
    id: QueueItemId,
}

impl<'root> QueueItemHandle<'root> {
    /// Pairs a retained queue item identity with its borrowed command inputs.
    pub(crate) fn new(command: CommandBorrow<'root>, id: QueueItemId) -> Self {
        Self {
            command,
            id,
        }
    }

    /// Copies command inputs without widening the handle's storage fields beyond queue siblings.
    #[inline]
    pub(in crate::command) fn command_borrow(self) -> CommandBorrow<'root> {
        self.command
    }

    /// Copies the retained item identity without borrowing queue storage.
    #[inline]
    pub(in crate::command) fn item_id(self) -> QueueItemId {
        self.id
    }

    /// Reads the live item record in one short queue-store borrow; the closure must not re-enter the queue.
    fn with_item<R>(self, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        self.command
            .clients()
            .queue()
            .with_item(self.id, use_item)
    }

    /// Copies the invoking client identity retained by this item, or `None` for clientless work.
    pub(crate) fn client_key(self) -> Option<ClientKey> {
        self.with_item(|item| item.client())
    }

    /// Copies the invoking client's raw name; clientless items have an empty name.
    pub(crate) fn client_name(self) -> BString {
        let command = self.command;
        let client = self.client_key();
        command
            .clients()
            .with_clients(|clients| match client.and_then(|key| clients.client(key)) {
                Some(client) => BString::from(client.name()),
                None => BString::default(),
            })
    }

    /// Copies the target identities before parsing or format callbacks re-enter queue storage.
    pub(crate) fn target_keys(self) -> (Option<ClientKey>, FindState) {
        self.with_item(|item| (item.target_client(), FindState::from_target(item.target(), item.target_flags())))
    }

    /// Retains the shared input/current-target state beyond the queue storage borrow.
    pub(crate) fn state(self) -> Rc<QueueState> {
        self.with_item(|item| Rc::clone(item.state()))
    }

    /// Copies the last resolved destination without checking model liveness.
    pub(crate) fn target(self) -> FindState {
        self.with_item(|item| FindState::from_target(item.target(), item.target_flags()))
    }

    /// Copies the last resolved source without checking model liveness.
    pub(crate) fn source(self) -> FindState {
        self.with_item(|item| FindState::from_target(item.source(), item.source_flags()))
    }

    /// Clones the command list so the command remains valid after the queue borrow ends.
    /// Port of `cmdq_get_cmd()`; callbacks return `None`.
    pub(crate) fn command(self) -> Option<(Rc<CmdList>, usize)> {
        self.with_item(|item| match item.kind() {
            QueueItemKind::Command {
                list,
                index,
            } => Some((Rc::clone(list), *index)),
            QueueItemKind::Continuation(_) => None,
        })
    }

    /// Checks current identity without requiring a live item, returning false
    /// for removed/unqueued items or a client queue whose client is no longer active.
    /// Waiting and continued items can both remain current.
    pub(crate) fn is_current(self) -> bool {
        CommandQueues::new(self.command)
            .find_waiting(self.id)
            .is_some()
    }

    /// Routes command output to the invoking client's file, control or pane sink.
    /// Port of `cmdq_print_data()`; item lookup ends before output effects run.
    pub(crate) fn print_data(self, bytes: &[u8]) {
        let command = self.command;
        crate::server::client_print::print_client(command.server(), self.client_key(), true, bytes)
    }

    /// Builds output before client effects, truncating at the first NUL as in `cmdq_print()`.
    pub(crate) fn print_fmt(self, build: impl FnOnce(&mut ByteWriter)) {
        self.print_data(c_string_bytes(&build_bytes(build)));
    }

    /// Reports `error` for this item (tmux `cmdq_error`); whether the command also fails is the caller's choice.
    pub(crate) fn report(self, error: &Error) {
        let client = self.client_key();
        let command = self.command();
        let command = command
            .as_ref()
            .map(|(list, index)| &list.commands()[*index]);
        CommandQueues::new(self.command).report_error(client, command, |message| error.write_message(message))
    }

    /// Writes command framing only for a control client, preserving the command's origin flag.
    /// Port of `cmdq_guard()`; clientless and non-control items produce no guard.
    pub(crate) fn guard(self, guard: ControlGuard, from_control: bool) {
        let command = self.command;
        let (client, time, number) = self.with_item(|item| (item.client(), item.time(), item.number()));
        let Some(client) = client else { return };
        let is_control = command
            .clients()
            .with_clients(|clients| {
                clients
                    .client(client)
                    .is_some_and(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::CONTROL)
                    })
            });
        if !is_control {
            return;
        }
        crate::control::ControlClients::new(
            command
                .server()
                .control(),
        )
        .context(client)
        .write_guard(guard, time, number, from_control);
    }

    /// Fires a command hook after copying every value needed from the queue item.
    /// Port of `cmdq_insert_hook()`; only commands may fire hooks, and `NO_HOOKS`
    /// suppresses them. Argument/flag payloads are prepared before event dispatch.
    pub(crate) fn insert_hook(self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
        let command_pack = self.command;
        let (flags, list, command_index) = self.with_item(|item| {
            let QueueItemKind::Command {
                list,
                index,
            } = item.kind()
            else {
                crate::fatalx!("queue callback cannot fire a command hook")
            };
            (
                item.state()
                    .flags(),
                Rc::clone(list),
                *index,
            )
        });
        if flags.contains(QueueStateFlags::NO_HOOKS) {
            return;
        }
        let name = build_c_string(build);
        let command = &list.commands()[command_index];
        let arguments = command.args();
        let mut payload = NotificationData::new();
        if let Some(current) = current {
            payload.set_target_keys(command_pack.mux(), current.snapshot());
        }
        {
            let payload_ref = &mut *payload;
            payload_ref.set_queue_item(self.id);
            payload_ref.set(
                b"arguments",
                arguments.print(
                    command_pack
                        .mux()
                        .widths(),
                ),
            );

            for index in 0..arguments.count() {
                let key = format!("argument_{index}");
                let value = arguments
                    .string(index)
                    .expect("argument index is in range");
                payload_ref.set(key.as_bytes(), value);
            }
            for flag in arguments.flags() {
                let flag_key = [b'f', b'l', b'a', b'g', b'_', flag];
                match arguments.get(flag) {
                    Some(value) => payload_ref.set(&flag_key, value),
                    None => payload_ref.set(&flag_key, b"1"),
                }
                let mut key = Vec::with_capacity(flag_key.len() + 12);
                for (index, flag_value) in arguments
                    .flag_values(flag)
                    .iter()
                    .enumerate()
                {
                    key.clear();
                    key.extend_from_slice(&flag_key);
                    key.extend_from_slice(format!("_{index}").as_bytes());
                    let value = flag_value
                        .string()
                        .expect("flag values are strings");
                    payload_ref.set(&key, value);
                }
            }
        }
        crate::server::event_dispatch::fire(
            command_pack.server(),
            Notification::custom(name.to_bytes(), payload),
        );
    }

    /// Clientless hooks may use the best session; attached clients keep their current session.
    /// Missing registry clients are treated like clientless work for hook fallback.
    fn has_session_or_no_client(self, client: Option<ClientKey>) -> bool {
        let Some(client) = client else { return true };
        let command = self.command;
        command
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client(client)
                    .is_none()
                    || clients
                        .client_session(models, client)
                        .is_some()
            })
    }

    /// Finishes control framing and success/error hooks after handler or deferred completion.
    /// Port of the completion path in `cmdq_fire_command()`; error hooks precede
    /// the error guard. Success hooks temporarily use `completion_client`, then
    /// restore the item client before the end guard. Stored targets are consulted
    /// only when requested; effect calls never hold command-state borrows.
    pub(super) fn finish_command(
        self,
        retval: &CmdResult,
        completion_client: Option<ClientKey>,
        use_stored_find_state: bool,
    ) {
        // Step 1: capture command state before hook callbacks can reenter queue storage.
        let command_pack = self.command;
        let item = self.id;
        let commands = command_pack
            .clients()
            .queue();
        let snapshot = commands.with_item(item, CommandSnapshot::from_item);
        let command = &snapshot
            .list
            .commands()[snapshot.command_index];
        let entry = command.entry();
        let target = snapshot.target;
        let current = FindState::from_target(
            snapshot
                .state
                .current_target(),
            snapshot
                .state
                .current_flags(),
        );
        let from_control = snapshot
            .state
            .flags()
            .contains(QueueStateFlags::CONTROL);
        let mut from_client = FindState::default();

        // Step 2: error hooks use the original client and precede the error guard.
        if let Err(error) = retval {
            crate::log_debug!(
                "cmdq_report: {}: {}",
                LogBytes::new(
                    entry
                        .name
                        .to_bytes()
                ),
                LogBytes::new(diagnostic(error).as_bytes()),
            );
            let client_has_session = self.has_session_or_no_client(snapshot.client);
            let hook_target = if use_stored_find_state && target.is_valid(command_pack) {
                Some(&target)
            } else if use_stored_find_state && current.is_valid(command_pack) {
                Some(&current)
            } else if client_has_session && self.fill_hook_client_target(&mut from_client, snapshot.client) {
                Some(&from_client)
            } else {
                None
            };
            let queue_item = CommandQueues::new(command_pack).item(item);
            queue_item.insert_hook(hook_target, |name| name.bytes(b"command-error"));
            queue_item.guard(ControlGuard::Error, from_control);
            return;
        }

        // Step 3: success hooks temporarily install the completion client, restoring it before framing ends.
        if entry
            .flags
            .contains(CmdEntryFlags::AFTER_HOOK)
        {
            self.finish_success_hook(command, target, current, completion_client, use_stored_find_state);
        }
        CommandQueues::new(command_pack)
            .item(item)
            .guard(ControlGuard::End, from_control);
    }

    /// Runs `cmdq_fire_command()`'s after-hook with the completion client temporarily installed.
    /// Restores the invoking client even when no usable hook target exists; no storage borrow crosses dispatch.
    fn finish_success_hook(
        self,
        command: &Command,
        target: FindState,
        current: FindState,
        completion_client: Option<ClientKey>,
        use_stored_find_state: bool,
    ) {
        let command_pack = self.command;
        let commands = command_pack
            .clients()
            .queue();
        let saved = commands.with_item_mut(self.id, |item| item.replace_client(completion_client));
        let mut from_client = FindState::default();
        let hook_target = if use_stored_find_state && target.is_valid(command_pack) {
            Some(&target)
        } else if use_stored_find_state && current.is_valid(command_pack) {
            Some(&current)
        } else if self.has_session_or_no_client(completion_client)
            && self.fill_hook_client_target(&mut from_client, completion_client)
        {
            Some(&from_client)
        } else {
            None
        };
        if let Some(hook_target) = hook_target {
            self.insert_hook(Some(hook_target), |name| {
                name.bytes(b"after-");
                name.bytes(
                    command
                        .entry()
                        .name
                        .to_bytes(),
                );
            });
        }
        commands.with_item_mut(self.id, |item| item.set_client(saved));
    }

    /// Resolves the completion hook's client fallback in the original model/process/client borrow order.
    /// Port of `cmdq_fire_command()`'s `cmd_find_from_client()` fallback; target flags are reset even on failure.
    /// # Panics
    /// A supplied client identity must remain live for target selection.
    fn fill_hook_client_target(self, target: &mut FindState, client: Option<ClientKey>) -> bool {
        let command = self.command;
        command
            .mux()
            .with_registry_and_pane_process(|models, processes| {
                command
                    .clients()
                    .with_clients(|clients| {
                        target.fill_from_client(models, processes, clients, client, FindFlags::empty())
                    })
            })
    }
    /// Resolves source before target, then dispatches with an owned item snapshot.
    /// Port of `cmdq_fire_command()`; records the command and begin guard first,
    /// propagates the original lookup/handler result, and restores the invoking
    /// client before finishing. A deferred wait postpones hooks and the final
    /// guard; an abandoned completion is released only after storage borrows end.
    pub(super) fn fire_command(self, io: &mut ServerIo<'_>) -> CmdResult {
        // Step 1: retain the dispatched command and record its original client before framing begins.
        let command_pack = self.command;
        let clients = command_pack.clients();
        let item = self.id;
        let commands = clients.queue();
        let (snapshot, group, key) = commands.with_item(item, |item| {
            (
                CommandSnapshot::from_item(item),
                item.group(),
                item.state()
                    .event()
                    .key,
            )
        });
        let command_list = Rc::clone(&snapshot.list);
        let command = &command_list.commands()[snapshot.command_index];
        let client = snapshot.client;
        let queue_name = clients.with_clients(|clients| cmdq_name(client.and_then(|key| clients.client(key))));
        let saved = client;
        if clients
            .config()
            .is_finished()
        {
            CommandQueues::new(command_pack).record_command(client, command, key);
        }
        if log_get_level() > 1 {
            let printed = command.print(
                command_pack
                    .mux()
                    .widths(),
            );
            crate::log_debug!(
                "cmdq_fire_command {}: ({}) {}",
                LogBytes::new(&queue_name),
                group,
                LogBytes::new(&printed),
            );
        }
        let from_control = snapshot
            .state
            .flags()
            .contains(QueueStateFlags::CONTROL);
        CommandQueues::new(command_pack)
            .item(item)
            .guard(ControlGuard::Begin, from_control);

        let client = if client.is_none() {
            find_client(command_pack, item, None, true).ok()
        } else {
            client
        };
        commands.with_item_mut(item, |item| item.set_client(client));
        // Step 2: resolve the client, source and target in order before invoking the handler.
        let retval = self.dispatch_command(command, &snapshot.state, io);
        // Step 3: restore the invoking client before hooks; deferred waits retain completion ownership.
        let (completion_client, deferred) = commands.with_item_mut(item, |queue_item| {
            let completion_client = queue_item.client();
            queue_item.set_client(saved);
            (completion_client, queue_item.has_deferred_completion())
        });
        if matches!(retval, Ok(QueueFlow::Wait)) && deferred {
            return retval;
        }

        self.finish_command(&retval, completion_client, true);
        // A handler that deferred but finished anyway gives the completion up.
        // Releasing the counted client may re-enter the registry or queue machinery.
        let abandoned = commands.with_item_mut(item, QueueItem::take_deferred_pin);
        if let Some(pin) = abandoned {
            crate::client::ClientView::new(clients, pin.client()).release_pin(pin);
        }
        retval
    }

    /// Resolves `cmdq_fire_command()`'s live client/source/target inputs, then releases storage for dispatch.
    /// The caller restores the invoking client and performs completion even if any lookup fails.
    ///
    /// # Errors
    /// Propagates the first non-quiet client, source, target or handler failure unchanged.
    fn dispatch_command(self, command: &Command, state: &QueueState, io: &mut ServerIo<'_>) -> CmdResult {
        let command_pack = self.command;
        let item = self.id;
        let entry = command.entry();
        let arguments = command.args();
        let quiet = entry
            .flags
            .contains(CmdEntryFlags::CLIENT_CAN_FAIL);
        let find_client_target =
            |target: Option<&BStr>| find_client(command_pack, item, target.map(BStr::as_ref), quiet);
        let has_client_flag = entry
            .flags
            .intersects(CmdEntryFlags::CLIENT_C_FLAG | CmdEntryFlags::CLIENT_T_FLAG);
        let target_client = if entry
            .flags
            .contains(CmdEntryFlags::CLIENT_C_FLAG)
        {
            find_client_target(arguments.get(b'c'))
        } else if entry
            .flags
            .contains(CmdEntryFlags::CLIENT_T_FLAG)
        {
            find_client_target(arguments.get(b't'))
        } else {
            find_client(command_pack, item, None, true)
        };
        let target_client = match target_client {
            Err(error) if has_client_flag && !quiet => return Err(error),
            result => result.ok(),
        };
        let current = FindState::from_target(state.current_target(), state.current_flags());
        let source = cmdq_find_flag(command_pack, item, command, target_client, current, &entry.source)?;
        let target = cmdq_find_flag(command_pack, item, command, target_client, current, &entry.target)?;
        let snapshot = command_pack
            .clients()
            .queue()
            .with_item_mut(item, |queue_item| {
                queue_item.set_target_client(target_client);
                queue_item.set_source(source.snapshot());
                queue_item.set_source_flags(source.flags());
                queue_item.set_target(target.snapshot());
                queue_item.set_target_flags(target.flags());
                CommandSnapshot::from_item(queue_item)
            });
        let mut context = CmdCtx::new(command_pack, item, snapshot, io);
        crate::command::table::dispatch(entry.id, command, &mut context)
    }
}
/// Resolves the target an entry's `-s`/`-t` flag names into `state`, or the
/// target client's current state for an entry without that flag.
/// Port of `cmdq_find_flag()`; returns the original resolution error without
/// committing it to item storage. Target lookup may consult current queue state.
fn cmdq_find_flag(
    command_pack: CommandBorrow<'_>,
    item: QueueItemId,
    command: &Command,
    target_client: Option<ClientKey>,
    current: FindState,
    flag: &CommandTargetSpec,
) -> Result<FindState> {
    let Some(letter) = flag.flag else {
        let mut state = FindState::default();
        command_pack
            .mux()
            .with_registry_and_pane_process(|models, processes| {
                command_pack
                    .clients()
                    .with_clients(|clients| {
                        state.fill_from_client(models, processes, clients, target_client, FindFlags::empty())
                    })
            });
        return Ok(state);
    };
    let arguments = command.args();
    find_target_bytes(
        command_pack,
        item,
        current,
        arguments
            .get(letter)
            .map(BStr::as_ref),
        flag.r#type,
        flag.flags,
    )
}
#[cfg(test)]
pub(crate) mod tests {
    mod waiter_names {
        use super::super::CommandQueues;
        use crate::client::test_support::register_test_client;
        use crate::command::queue::cmdq_next;

        /// Given named and clientless waiters, when listed by identity, then raw names and empty names survive.
        #[test]
        fn names_come_from_the_invoking_client() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"waiter-\xff");
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for (client, expected) in [(Some(client), b"waiter-\xff".as_slice()), (None, b"")] {
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(client, crate::command::test_support::empty_command(core));
                    // When / Then
                    let name = CommandQueues::new(core.command_borrow())
                        .item(item)
                        .client_name();
                    assert_eq!(name.as_slice(), expected);
                    cmdq_next(core.command_borrow(), client, &mut driver.io_context());
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    /// Reads the identity of the first pending item without exposing batch storage outside this file.
    fn batch_id(batch: &crate::queue::QueueItemBatch) -> super::QueueItemId {
        batch
            .items()
            .front()
            .expect("queue item batch is empty")
            .id()
    }

    mod buffer_failures {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::client;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::parse_command;
        use crate::config::test_support::finish_loading;
        use crate::language::{ArgString, ArgValue};
        use crate::queue::cmdq_get_command;
        use crate::runtime::{ModelLink, NativeEndpoint};

        /// Queues real argv bytes, with a same-group command that must be pruned after failure.
        fn assert_failure(
            core: &CoreState,
            words: &[&[u8]],
            current: Option<&FindState>,
            expected: &[u8],
            io: &mut ServerIo<'_>,
        ) {
            let mut values: Vec<_> = words
                .iter()
                .map(|word| ArgValue::String(ArgString::from(*word)))
                .collect();
            let command = parse_command(&mut values, None, 0, Default::default()).unwrap();
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            list.append(command);
            let mut pruned =
                crate::command::parser::parse(core.command_borrow(), b"set-buffer -b pruned unreachable", None)
                    .unwrap_or_else(|error| panic!("pruned command fixture: {:?}", error.message()));
            list.append_all(Rc::get_mut(&mut pruned).unwrap());
            let state = Rc::new(
                core.mux_borrow()
                    .with_registry(|registry| {
                        QueueState::new(
                            current.and_then(|current| current.live_snapshot(registry)),
                            None,
                            QueueStateFlags::NO_HOOKS,
                        )
                    }),
            );
            core.client_borrow()
                .admission()
                .append(None, cmdq_get_command(Rc::new(list), Some(state)));
            let ui = core.ui_borrow();
            let before = ui
                .message_log()
                .newest_first()
                .len();

            // When
            assert_eq!(cmdq_next(core.command_borrow(), None, io), 1, "command {words:?}");

            // Then
            let formats = core.format_borrow();
            assert!(
                formats
                    .buffers()
                    .get(b"pruned")
                    .is_none(),
                "failed group continued: {words:?}"
            );
            let messages = ui
                .message_log()
                .newest_first();
            assert_eq!(messages.len(), before + 2, "report count for {words:?}");
            assert_eq!(
                messages[0]
                    .text
                    .as_slice(),
                [b"message: ".as_slice(), expected].concat()
            );
            assert!(
                messages[1]
                    .text
                    .starts_with(b"command: "),
                "command log missing for {words:?}"
            );
        }

        /// Given empty buffers and raw-byte names, when commands fail, then each reports once and prunes its group.
        #[test]
        fn lookup_wording_and_group_pruning() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());
                let cases: &[(&[&[u8]], &[u8])] = &[
                    (&[b"delete-buffer"], b"no buffer"),
                    (&[b"delete-buffer", b"-b", b"missing-\xff"], b"unknown buffer: missing-\xff"),
                    (&[b"set-buffer", b"-n", b"renamed"], b"no buffer"),
                    (
                        &[b"set-buffer", b"-b", b"missing-\xfe", b"-n", b"renamed"],
                        b"unknown buffer: missing-\xfe",
                    ),
                    (&[b"show-buffer"], b"no buffers"),
                    (&[b"show-buffer", b"-b", b"missing-\xff"], b"no buffer missing-\xff"),
                    (&[b"save-buffer", b"unused"], b"no buffers"),
                    (&[b"save-buffer", b"-b", b"missing-\xfe", b"unused"], b"no buffer missing-\xfe"),
                    (&[b"list-buffers", b"-O", b"invalid"], b"invalid sort order"),
                ];
                for &(words, expected) in cases {
                    assert_failure(core, words, None, expected, &mut driver.io_context());
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a live pane and no buffers, when pasting, then unnamed absence is silent and named absence fails.
        /// An exited pane fails before buffer lookup, even when the requested buffer is also missing.
        #[test]
        fn pane_exit_precedes_buffer_lookup() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let root = owner.shared_state();
                let core = root.as_ref();
                let (window, pane, _) = crate::mux::layout::test_support::split_window(core, 80, 24);
                let mux = core.mux_borrow();
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    processes
                        .get_mut(pane.model_key())
                        .unwrap()
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(
                            socket.into(),
                            ModelLink::Pane(pane.id()),
                            true,
                            true,
                        ));
                });
                let session = client::test_support::session(core, b"buffers");
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
                let mut current = FindState::default();
                mux.with_registry(|registry| {
                    current.fill_from_winlink_pane(registry, link, pane, FindFlags::empty())
                });
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());
                let list = crate::command::parser::parse(core.command_borrow(), b"paste-buffer", None)
                    .unwrap_or_else(|error| panic!("paste command fixture: {:?}", error.message()));
                let state = Rc::new(mux.with_registry(|registry| {
                    QueueState::new(current.live_snapshot(registry), None, QueueStateFlags::NO_HOOKS)
                }));
                core.client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(list, Some(state)));
                let ui = core.ui_borrow();
                let before = ui
                    .message_log()
                    .newest_first()
                    .len();

                // When / Then
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                let messages = ui
                    .message_log()
                    .newest_first();
                assert_eq!(
                    messages.len(),
                    before + 1,
                    "messages: {:?}",
                    messages
                        .iter()
                        .map(|entry| &entry.text)
                        .collect::<Vec<_>>()
                );
                assert_failure(
                    core,
                    &[b"paste-buffer", b"-b", b"missing-\xff"],
                    Some(&current),
                    b"no buffer missing-\xff",
                    &mut driver.io_context(),
                );
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let process = processes
                        .get_mut(pane)
                        .unwrap()
                        .process_mut();
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .record_exit_status(process, 0);
                });
                assert_failure(
                    core,
                    &[b"paste-buffer", b"-b", b"missing-\xff"],
                    Some(&current),
                    b"target pane has exited",
                    &mut driver.io_context(),
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod finder_failures {
        use super::super::*;
        use crate::config::test_support::finish_loading;
        use crate::kernel::error::{Code, CommandError, TargetObject};
        use crate::queue::QueueOwner;
        use crate::queue::cmdq_get_command;

        /// Given unresolved command targets, when dispatched, then the reported error reaches the queue unchanged.
        #[test]
        fn original_error_reaches_queue() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                for (command, expected) in [
                    (
                        b"switch-client -c missing-client:".as_slice(),
                        b"can't find client: missing-client".as_slice(),
                    ),
                    (b"switch-client".as_slice(), b"no current client".as_slice()),
                    (b"select-window".as_slice(), b"no current target".as_slice()),
                    (b"move-window -s missing -t ignored".as_slice(), b"no current target".as_slice()),
                ] {
                    let list = crate::command::parser::parse(core.command_borrow(), command, None)
                        .unwrap_or_else(|error| panic!("finder command fixture: {:?}", error.message()));
                    let queues = CommandQueues::new(core.command_borrow());
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    let ui = core.ui_borrow();
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();
                    // When
                    let result = queues
                        .item(item)
                        .fire_command(&mut driver.io_context());
                    // Then
                    let error = result.unwrap_err();
                    assert_eq!(error.message(), expected, "command {command:?}");
                    assert!(matches!(
                        error.code(),
                        Code::Command(
                            CommandError::TargetNotFound {
                                object: TargetObject::Client,
                                ..
                            } | CommandError::TargetCurrentMissing {
                                object: TargetObject::Client
                            } | CommandError::TargetCurrentUnavailable
                        )
                    ));
                    let messages = ui
                        .message_log()
                        .newest_first();
                    // The command's own `command:` entry, then exactly one report.
                    assert_eq!(messages.len(), before + 2, "command {command:?} report count");
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        [b"message: ".as_slice(), expected].concat()
                    );
                    assert_eq!(
                        messages[1]
                            .text
                            .as_slice(),
                        [b"command: ".as_slice(), command].concat()
                    );
                    let commands = core
                        .client_borrow()
                        .queue();
                    let removed = commands.with_queue(QueueOwner::Global, |queue| {
                        queue
                            .items_mut()
                            .pop_front()
                    });
                    assert_eq!(removed, Some(item));
                    queues.release_removed([*commands.remove_item(item)]);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod handler_contracts {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::client::Client;
        use crate::command::queue::cmd_ctx::CommandSnapshot;
        use crate::config::test_support::finish_loading;

        /// Given client-bound and clientless items, when reading their identity, then the target is not substituted.
        #[test]
        fn item_client_key_preserves_clientless_and_invoking_identities() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let key = core
                .client_borrow()
                .with_clients_mut(|clients| clients.insert_client(Box::new(Client::empty())));
            for client in [Some(key), None] {
                let mut items = crate::command::test_support::empty_command(&core).into_inner();
                let mut item = items
                    .pop_front()
                    .unwrap();
                item.set_client(client);
                item.set_target_client(Some(key));
                let id = item.id();
                core.client_borrow()
                    .queue()
                    .insert_item(item);

                // When
                let queues = CommandQueues::new(core.command_borrow());
                let handle = queues.item(id);
                let actual = handle.client_key();
                // Then
                assert_eq!(actual, client, "target client must not replace {client:?}");
                assert_eq!(
                    handle
                        .target_keys()
                        .0,
                    Some(key)
                );
                queues.release_removed([*core
                    .client_borrow()
                    .queue()
                    .remove_item(id)]);
            }
        }

        /// Runs a parsed handler with the same owned snapshot used by the dispatcher, without target lookup.
        pub(super) fn execute(core: &CoreState, source: &[u8], io: &mut ServerIo<'_>) -> CmdResult {
            execute_targets(core, source, FindState::default(), FindState::default(), io)
        }

        /// Runs a handler against resolved live targets, without changing production dispatch.
        fn execute_targets(
            core: &CoreState,
            command: &[u8],
            source: FindState,
            target: FindState,
            io: &mut ServerIo<'_>,
        ) -> CmdResult {
            let command_pack = core.command_borrow();
            let list = crate::command::parser::parse(command_pack, command, None)
                .unwrap_or_else(|error| panic!("handler fixture: {:?}", error.message()));
            let state = Rc::new(QueueState::default());
            let item = QueueItem::allocate(
                b"handler-fixture",
                QueueItemKind::Command {
                    list: Rc::clone(&list),
                    index: 0,
                },
                0,
                Rc::clone(&state),
            );
            let item_id = item.id();
            core.client_borrow()
                .queue()
                .insert_item(item);
            let snapshot = CommandSnapshot {
                list: Rc::clone(&list),
                command_index: 0,
                client: None,
                target_client: None,
                state,
                source,
                target,
            };
            let mut context = CmdCtx::new(command_pack, item_id, snapshot, io);
            let command = &list.commands()[0];
            let result = crate::command::table::dispatch(
                command
                    .entry()
                    .id,
                command,
                &mut context,
            );
            CommandQueues::new(command_pack).release_removed([*core
                .client_borrow()
                .queue()
                .remove_item(item_id)]);
            result
        }

        mod pane_orders {
            use super::*;
            use crate::client;

            /// Real command handlers need the same inherited option defaults as server startup.
            fn initialize_options(core: &CoreState) {
                use crate::config::options::{OPTIONS_TABLE, OptionScope};
                let mux = core.mux_borrow();
                for definition in OPTIONS_TABLE {
                    for (scope, options) in [
                        (
                            OptionScope::SERVER,
                            mux.globals()
                                .global_options(),
                        ),
                        (
                            OptionScope::SESSION,
                            mux.globals()
                                .global_session_options(),
                        ),
                        (
                            OptionScope::WINDOW,
                            mux.globals()
                                .global_window_options(),
                        ),
                    ] {
                        if definition
                            .scope
                            .contains(scope)
                        {
                            let command = definition
                                .default_command()
                                .and_then(|bytes| {
                                    crate::command::parser::parse(core.command_borrow(), bytes, None).ok()
                                });
                            options
                                .borrow_mut()
                                .set_default(definition, command);
                        }
                    }
                }
            }

            /// Given different index and stacking orders, when moving before, then both precede the target.
            #[test]
            fn same_window_moves_insert_before_in_both_orders() {
                assert_move_orders(b"move-pane -b", true);
            }

            /// Given different index and stacking orders, when moving after, then both follow the target.
            #[test]
            fn same_window_moves_insert_after_in_both_orders() {
                assert_move_orders(b"move-pane", false);
            }

            /// Executes one real move in its own process-local driver.
            fn assert_move_orders(command: &[u8], before: bool) {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    initialize_options(core);
                    let (window, source_pane, target_pane) =
                        crate::mux::layout::test_support::split_window(core, 81, 24);
                    let session = client::test_support::session(core, b"orders");
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    let mux = core.mux_borrow();
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .move_pane_in_z_order(target_pane, 0);
                    });
                    let mut source = FindState::default();
                    mux.with_registry(|registry| {
                        source.fill_from_winlink_pane(registry, link, source_pane, FindFlags::empty())
                    });
                    let mut target = FindState::default();
                    mux.with_registry(|registry| {
                        target.fill_from_winlink_pane(registry, link, target_pane, FindFlags::empty())
                    });
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                    // When
                    let result = execute_targets(core, command, source, target, &mut driver.io_context());

                    // Then
                    assert_eq!(result.ok(), Some(QueueFlow::Normal), "command {command:?}");
                    let expected = if before {
                        [source_pane, target_pane]
                    } else {
                        [target_pane, source_pane]
                    };
                    mux.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.panes(), expected, "index order for {command:?}");
                        assert_eq!(window.z_order(), expected, "stacking order for {command:?}");
                    });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given two pane geometries, when rotated up, then only index order and positions exchange.
            #[test]
            fn rotation_up_exchanges_geometry_without_rotating_stacking_order() {
                assert_rotation(b"rotate-window");
            }

            /// Given two pane geometries, when rotated down, then only index order and positions exchange.
            #[test]
            fn rotation_down_exchanges_geometry_without_rotating_stacking_order() {
                assert_rotation(b"rotate-window -D");
            }

            /// Executes one real rotation in its own process-local driver.
            fn assert_rotation(command: &[u8]) {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    initialize_options(core);
                    let (window, first, second) = crate::mux::layout::test_support::split_window(core, 81, 24);
                    let session = client::test_support::session(core, b"rotation");
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    let mux = core.mux_borrow();
                    let geometry = mux.with_registry(|registry| {
                        [first, second].map(|key| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            (pane.position(), pane.size(), pane.layout_cell())
                        })
                    });
                    let mut target = FindState::default();
                    mux.with_registry(|registry| {
                        target.fill_from_winlink_pane(registry, link, first, FindFlags::empty())
                    });
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                    // When
                    let result =
                        execute_targets(core, command, FindState::default(), target, &mut driver.io_context());

                    // Then
                    assert_eq!(result.ok(), Some(QueueFlow::Normal), "command {command:?}");
                    mux.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.panes(), [second, first], "index order");
                        assert_eq!(window.z_order(), [first, second], "stacking order");
                        for (key, expected) in [(first, geometry[1]), (second, geometry[0])] {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                (pane.position(), pane.size(), pane.layout_cell()),
                                expected,
                                "pane {key:?}"
                            );
                        }
                    });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// Given invalid handler arguments, when dispatched, then their raw diagnostics and error results stay exact.
        #[test]
        fn handler_errors_keep_bytes_and_failure_results() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                let cases: &[(&[u8], &[u8])] = &[
                    (b"bind-key NotAKey", b"unknown key: NotAKey"),
                    (b"unbind-key", b"missing key"),
                    (b"unbind-key -a x", b"key given with -a"),
                    (b"list-commands not-a-command", b"unknown command: not-a-command"),
                    (b"set-buffer", b"no data specified"),
                    (b"delete-buffer -b missing-\xfe", b"unknown buffer: missing-\xfe"),
                    (b"set-environment '' value", b"empty variable name"),
                    (b"set-environment A=B value", b"variable name contains ="),
                    (b"set-environment -u A value", b"can't specify a value with -u"),
                    (b"set-environment -r A value", b"can't specify a value with -r"),
                    (b"set-environment A", b"no value specified"),
                    (b"show-environment", b"no current session"),
                    (b"show-prompt-history -T invalid", b"invalid type: invalid"),
                    (b"attach-session", b"no sessions"),
                    (b"display-message -F '#{pane_id}' ignored", b"only one of -F or argument must be given"),
                    (b"save-buffer -b missing-\xfe -", b"no buffer missing-\xfe"),
                    (b"set-hook", b"missing argument"),
                    (b"set-hook -B invalid", b"invalid subscription: invalid"),
                    (b"server-access", b"missing user or group argument"),
                ];
                for &(source, diagnostic) in cases {
                    // When
                    let result = execute(core, source, &mut driver.io_context());
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    let expected = [b"message: ".as_slice(), diagnostic].concat();
                    // Then
                    assert!(result.is_err(), "source {:?}", source);
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "source {:?}",
                        source
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        mod command_rendering {
            use super::*;

            /// Given aliases and an empty format, when listed, then both one entry and the full table succeed.
            #[test]
            fn empty_command_formats_suppress_output_without_losing_aliases() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    // When / Then
                    for command in [b"list-commands -F '' capturep".as_slice(), b"list-commands -F ''"] {
                        assert_eq!(
                            execute(&core, command, &mut driver.io_context()).ok(),
                            Some(QueueFlow::Normal),
                            "{command:?}"
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given visible and hidden environment entries, when shown globally, then either filter succeeds.
            #[test]
            fn environment_filters_accept_visible_hidden_and_shell_forms() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    for command in
                        [b"set-environment -g RAW value-\xff".as_slice(), b"set-environment -gh SECRET value"]
                    {
                        assert_eq!(
                            execute(&core, command, &mut driver.io_context()).ok(),
                            Some(QueueFlow::Normal)
                        );
                    }
                    // When / Then
                    for command in
                        [b"show-environment -g".as_slice(), b"show-environment -gh", b"show-environment -gs RAW"]
                    {
                        assert_eq!(
                            execute(&core, command, &mut driver.io_context()).ok(),
                            Some(QueueFlow::Normal),
                            "{command:?}"
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// Given byte-valued environment and buffers, when handlers mutate them, then values and success stay exact.
        #[test]
        fn handler_mutations_keep_non_utf8_values() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                // When / Then
                for source in [b"set-environment -g RAW value-\xfe".as_slice(), b"set-buffer -b raw value-\xfe"]
                {
                    assert_eq!(
                        execute(core, source, &mut driver.io_context()).ok(),
                        Some(QueueFlow::Normal),
                        "{source:?}"
                    );
                }
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let environment = globals
                        .global_environment()
                        .borrow();
                    assert_eq!(
                        environment
                            .find(b"RAW")
                            .unwrap()
                            .value(),
                        Some(BString::from(b"value-\xfe"))
                    );
                }
                let formats = core.format_borrow();
                {
                    let buffer = formats
                        .buffers()
                        .get(b"raw")
                        .unwrap();
                    assert_eq!(buffer.data(), b"value-\xfe");
                }
                assert_eq!(
                    execute(core, b"delete-buffer -b raw", &mut driver.io_context()).ok(),
                    Some(QueueFlow::Normal)
                );
                assert!(
                    formats
                        .buffers()
                        .get(b"raw")
                        .is_none(),
                    "buffer was not deleted"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a named raw-byte buffer, when appended and renamed, then bytes and replacement order stay exact.
        #[test]
        fn buffer_append_and_rename_keep_raw_bytes() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                assert_eq!(
                    execute(core, b"set-buffer -b raw first-\xfe", &mut driver.io_context()).ok(),
                    Some(QueueFlow::Normal)
                );

                // When
                assert_eq!(
                    execute(core, b"set-buffer -a -b raw second-\xfd", &mut driver.io_context()).ok(),
                    Some(QueueFlow::Normal)
                );
                assert_eq!(
                    execute(core, b"set-buffer -b raw -n renamed", &mut driver.io_context()).ok(),
                    Some(QueueFlow::Normal)
                );

                // Then
                let formats = core.format_borrow();
                assert!(
                    formats
                        .buffers()
                        .get(b"raw")
                        .is_none(),
                    "rename kept the old buffer"
                );
                let buffer = formats
                    .buffers()
                    .get(b"renamed")
                    .unwrap();
                assert_eq!(buffer.data(), b"first-\xfesecond-\xfd", "buffer bytes changed");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod context_snapshots {
        use super::super::*;
        use crate::config::test_support::finish_loading;

        /// Given a clientless context, when it runs a literal display command, then it logs the unchanged bytes.
        #[test]
        fn clientless_display_keeps_literal_non_utf8_bytes() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());

                // When
                let result = super::handler_contracts::execute(
                    core,
                    b"display-message -l raw-\xfe",
                    &mut driver.io_context(),
                );

                // Then
                assert_eq!(result.ok(), Some(QueueFlow::Normal), "clientless display failed");
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: raw-\xfe",
                    "display bytes changed"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod ordering {
        use super::super::*;
        use crate::command::queue::cmdq_next;
        use crate::control::ControlClients;
        use crate::queue::QueueItemBatch;
        use crate::queue::QueueOwner;

        /// Given pending and waiting callbacks, when continued, then pending work still runs and waits run once.
        #[test]
        fn continuing_callbacks_preserves_pending_work_and_never_repeats_waiting_work() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let queues = CommandQueues::new(command);
                let client = crate::client::test_support::register_test_client(core, b"continuation-wait");
                let first = queues.queue_startup_barrier(client);
                let calls = Rc::new(QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        crate::command::test_support::recording_command(core, Rc::clone(&calls), b"tail"),
                    );

                // When / Then
                clients
                    .queue()
                    .continue_item(first);
                assert_eq!(
                    cmdq_next(command, Some(client), &mut driver.io_context()),
                    0,
                    "pending callback skipped its wait"
                );
                let first_number = clients
                    .queue()
                    .with_item(first, |item| item.number());
                assert_eq!(first_number, 1, "pending work did not run once");
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    None,
                    "waiting item was reported as running"
                );
                assert!(!queues.defer_completion(first), "callbacks cannot defer command completion");
                assert_eq!(
                    cmdq_next(command, Some(client), &mut driver.io_context()),
                    0,
                    "waiting queue advanced"
                );
                assert_eq!(
                    clients
                        .queue()
                        .with_item(first, |item| item.number()),
                    first_number
                );
                clients
                    .queue()
                    .continue_item(first);
                clients
                    .queue()
                    .continue_item(first);
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    Some(first),
                    "continued item lost its current identity"
                );
                assert_eq!(
                    cmdq_next(command, Some(client), &mut driver.io_context()),
                    1,
                    "tail did not run after continuation"
                );
                assert_eq!(
                    first_number as usize + 10 * crate::command::test_support::recorded_runs(&calls, b"tail"),
                    11,
                    "waiting callback ran twice or tail was skipped"
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    None,
                    "drained queue retained a running item"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given appended callbacks, when another batch is inserted after the first, then it precedes the tail.
        #[test]
        fn insert_after_preserves_batch_order_and_returns_its_last_item() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let callback = || crate::command::test_support::empty_command(&core);
            let first = clients
                .admission()
                .append(None, callback());
            let tail = clients
                .admission()
                .append(None, callback());
            let mut batch = callback();
            let inserted_first = super::batch_id(&batch);
            let second = callback();
            let inserted_last = super::batch_id(&second);
            batch
                .items_mut()
                .extend(second.into_inner());

            // When
            let last = clients
                .admission()
                .insert_after(first, batch);
            let order = clients
                .queue()
                .with_queue(QueueOwner::Global, |queue| std::mem::take(queue.items_mut()));

            // Then
            assert_eq!(last, inserted_last, "inserted batch must return its tail");
            assert_eq!(order, [first, inserted_first, inserted_last, tail], "queue order changed");
            for item in order {
                CommandQueues::new(core.command_borrow()).release_removed([*clients
                    .queue()
                    .remove_item(item)]);
            }
        }

        /// Pins C cmdq_remove_group's group-zero exemption and cmdq_next's non-pruning callback errors.
        #[test]
        fn group_zero_callback_errors_leave_later_callbacks_in_order() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = crate::client::test_support::register_test_client(core, b"callback-errors");
                crate::command::test_support::initialize_options(core);
                let clients = core.client_borrow();
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty())
                });
                ControlClients::new(core.control_borrow())
                    .context(client)
                    .start();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut first = None;
                for label in ["error", "middle", "tail"] {
                    let continuation = if label == "error" {
                        crate::queue::Continuation::RejectReadOnly
                    } else {
                        crate::queue::Continuation::ReportError {
                            error: crate::kernel::error::CommandError::SyntaxCommandUnknown {
                                name: BString::from(label),
                            }
                            .into(),
                        }
                    };
                    let item = clients
                        .admission()
                        .append(Some(client), QueueItemBatch::continuation(label.as_bytes(), continuation));
                    first.get_or_insert(item);
                    assert_eq!(
                        clients
                            .queue()
                            .with_item(item, |item| item.group()),
                        0
                    );
                }
                let removed = clients
                    .queue()
                    .remove_group(first.unwrap());
                assert!(removed.is_empty());
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(4));

                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 3);
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                let trace: Vec<_> = messages
                    .iter()
                    .rev()
                    .map(|message| {
                        if message
                            .text
                            .ends_with(b"middle")
                        {
                            "middle"
                        } else if message
                            .text
                            .ends_with(b"tail")
                        {
                            "tail"
                        } else {
                            "error"
                        }
                    })
                    .collect();
                assert_eq!(trace, ["error", "middle", "tail"]);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Pins C cmdq_get_command's empty-list callback, which ignores the supplied list and state.
        #[test]
        fn empty_lists_queue_one_successful_callback_without_retaining_inputs() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = crate::client::test_support::register_test_client(core, b"empty-list");
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                let command = core.command_borrow();
                let list = Rc::new(CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                ));
                let state = Rc::new(QueueState::default());
                let list_owner = Rc::downgrade(&list);
                let state_owner = Rc::downgrade(&state);
                let batch = crate::queue::cmdq_get_command(list, Some(state));
                assert_eq!((list_owner.strong_count(), state_owner.strong_count()), (0, 0));
                let queues = CommandQueues::new(command);
                let item = clients
                    .admission()
                    .append(Some(client), batch);
                assert_eq!(
                    clients
                        .queue()
                        .with_queue(QueueOwner::Client(client), |queue| queue
                            .items()
                            .len()),
                    1
                );
                assert!(
                    queues
                        .item(item)
                        .command()
                        .is_none()
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    None
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    pub(crate) mod completion_behavior_tests {
        use std::ffi::CStr;
        use std::ptr;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::super::*;
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::KeyEvent;
        use crate::client::test_support::register_test_client;
        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::config::test_support::finish_loading;
        use crate::events::Events;
        use crate::format::{FormatFlags, FormatTag};
        use crate::kernel::error::{Error, MuxError, ProcessError};
        use crate::kernel::target::ResolvedTarget;
        use crate::language::ArgumentParseSpec;
        use crate::language::{CommandId, CommandSpec};
        use crate::platform::log::{log_add_level, log_open};
        use crate::queue::{ItemLifecycle, QueueItemBatch, QueueOwner, cmdq_get_command};

        static FOLLOWUP_COUNT: AtomicUsize = AtomicUsize::new(0);
        static PRUNED_COUNT: AtomicUsize = AtomicUsize::new(0);
        static SURVIVOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        static WAIT_COUNT: AtomicUsize = AtomicUsize::new(0);
        static LATE_COMPLETION_LOG: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

        /// A queued tree owner is released when its continuation dispatches, before the queue empties.
        #[test]
        fn draining_global_continuations_releases_tree_owners() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let tree = crate::ui::mode::list::test_support::tree();
                let capture = crate::ui::mode::list::test_support::lifetime(&tree);
                let token = owner
                    .command_borrow()
                    .tree_continuations()
                    .insert(tree);
                owner
                    .client_borrow()
                    .admission()
                    .append(
                        None,
                        QueueItemBatch::continuation(
                            b"tree-owner",
                            crate::queue::Continuation::TreeRefresh {
                                token,
                            },
                        ),
                    );
                assert_eq!(Rc::strong_count(&capture), 2);
                let mut driver = RoleDriver::start(owner).unwrap();

                // When / Then
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(Rc::strong_count(&capture), 1);
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        const DEFERRED_COMPLETION_CHILD_ENV: &str = "SOMA_WP7_CMDQ_COMPLETION_CHILD";
        const DEFERRED_COMPLETION_CHILD_TEST: &str = "command::queue::queue_item_handle::tests::completion_behavior_tests::deferred_completion_queue_transitions_child";
        const LOST_CLIENT_COMPLETION_CHILD_ENV: &str = "SOMA_CMDQ_LOST_CLIENT_COMPLETION_CHILD";
        const LOST_CLIENT_COMPLETION_CHILD_TEST: &str = concat!(
            "command::queue::queue_item_handle::tests::completion_behavior_tests::",
            "lost_client_late_completion_keeps_remaining_queue_order_child"
        );

        fn run_isolated_child(environment: &str, test: &str) {
            let output = isolated_child_output(environment, test);
            assert!(
                output
                    .status
                    .success(),
                "isolated cmdq child failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }

        fn isolated_child_output(environment: &str, test: &str) -> std::process::Output {
            let root = crate::test_support::repo_root();
            let executable = std::env::current_exe().expect("missing unit-test executable");
            std::process::Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=2s",
                    "10s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    environment,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .output()
                .expect("failed to launch isolated cmdq child")
        }

        /// A registry entry for a test command: no arguments, no targets.
        const fn test_entry(name: &'static CStr) -> CommandSpec {
            CommandSpec {
                id: CommandId::AttachSession,
                name,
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
                flags: CmdEntryFlags::empty(),
            }
        }

        static DEFER_ENTRY: CommandSpec = test_entry(c"test-deferred");
        static LATE_DEFER_ENTRY: CommandSpec = test_entry(c"test-late-deferred");

        fn defer_command(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            assert!(ctx.defer_completion());
            Ok(QueueFlow::Wait)
        }

        fn late_defer_command(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            LATE_COMPLETION_LOG
                .lock()
                .expect("late completion log poisoned")
                .push("deferred-dispatched");
            assert!(ctx.defer_completion());
            Ok(QueueFlow::Wait)
        }

        fn count_followup(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            FOLLOWUP_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(QueueFlow::Normal)
        }

        fn count_pruned(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            PRUNED_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(QueueFlow::Normal)
        }

        fn count_survivor(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            SURVIVOR_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(QueueFlow::Normal)
        }

        fn wait_once(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(QueueFlow::Wait)
        }

        fn test_client(core: &CoreState) -> ClientKey {
            register_test_client(core, b"")
        }

        /// Explicit release consumes exactly its extra pin, leaving the client's base owner intact.
        #[test]
        fn cleanup_releases_only_its_retained_client_pin() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            test_client(&core);
            let clients = core.client_borrow();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let retained = clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap();
            assert_eq!(retained.client(), client);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));

            // When
            crate::client::ClientView::new(clients, client).release_pin(retained);

            // Then
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
        }

        /// Given optional clients and several pins, when retained, then only the requested live client changes.
        #[test]
        fn retaining_multiple_pins_preserves_optional_clients() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let client = test_client(&core);
            let clients = core.client_borrow();
            // When
            let pins: Vec<_> = [None, Some(client), Some(client), Some(client)]
                .into_iter()
                .flatten()
                .map(|client| {
                    clients
                        .with_clients_mut(|clients| clients.retain(client))
                        .unwrap()
                })
                .collect();
            // Then
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(4));
            for pin in pins {
                crate::client::ClientView::new(clients, pin.client()).release_pin(pin);
            }
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
        }

        /// Wholesale queue shutdown must not reach the independently owned client repository.
        #[test]
        fn shutdown_queue_store_does_not_release_other_repository_pins() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let client = test_client(&core);
            let store = crate::queue::QueueStore::new();
            let clients = core.client_borrow();
            let admission = crate::client::queue_admission::QueueAdmission::new(clients.clients(), &store);
            admission.append(Some(client), crate::command::test_support::empty_command(&core));
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
            // Ordering has the existing empty-before-free contract; item owners remain in the store.
            store.with_queue(QueueOwner::Client(client), |queue| {
                queue
                    .items_mut()
                    .clear()
            });

            // When
            drop(store);

            // Then
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
        }

        fn assert_queue_empty(core: &CoreState, key: ClientKey) {
            assert!(
                core.client_borrow()
                    .queue()
                    .with_queue(QueueOwner::Client(key), |queue| queue
                        .items()
                        .is_empty())
            );
        }

        fn free_test_client(core: &CoreState, key: ClientKey) {
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(key)),
                Some(1)
            );
            assert_queue_empty(core, key);
            assert!(
                core.client_borrow()
                    .with_clients_mut(|clients| clients.detach_client(key))
            );
            release_test_client(core, key);
        }

        /// Releases empty client storage after its production detach operation.
        fn release_test_client(core: &CoreState, key: ClientKey) {
            let clients = core.client_borrow();
            assert_eq!(clients.with_clients_mut(|clients| clients.unpin_client(key)), Ok(0));
            clients
                .queue()
                .remove_client_queue(key);
            let owner = clients
                .with_clients_mut(|clients| clients.remove_client(key))
                .expect("test client owner was not removed");
            drop(owner);
        }

        fn reset_counts() {
            for count in [&FOLLOWUP_COUNT, &PRUNED_COUNT, &SURVIVOR_COUNT, &WAIT_COUNT] {
                count.store(0, Ordering::SeqCst);
            }
        }

        #[test]
        fn deferred_completion_exercises_real_queue_state_transitions() {
            run_isolated_child(DEFERRED_COMPLETION_CHILD_ENV, DEFERRED_COMPLETION_CHILD_TEST);
        }

        #[test]
        fn deferred_completion_queue_transitions_child() {
            if std::env::var_os(DEFERRED_COMPLETION_CHILD_ENV).is_none() {
                return;
            }

            reset_counts();
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = test_client(core);
                let clients = core.client_borrow();
                let commands = clients.queue();
                let command = core.command_borrow();
                let queues = CommandQueues::new(command);
                let pins = || {
                    clients.with_clients(|clients| {
                        clients
                            .client_pins(client)
                            .unwrap()
                    })
                };

                let item = command_batch(core, &[&[&DEFER_ENTRY]]);
                let item_id = clients
                    .admission()
                    .append(Some(client), item);
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&FOLLOWUP_ENTRY]]));
                assert!(
                    queues
                        .find_waiting(item_id)
                        .is_none()
                );
                assert_eq!(pins(), 3);
                assert!(!queues.defer_completion(item_id), "defer is only valid during dispatch");
                assert_eq!(pins(), 3);

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(item_id)
                        .is_some()
                );
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(commands.with_item(item_id, |item| item.lifecycle()), ItemLifecycle::Waiting);
                assert!(commands.with_item(item_id, |item| { item.has_deferred_completion() }));
                assert_eq!(pins(), 4);
                assert!(!queues.complete_pending(item_id, Ok(QueueFlow::Wait), &mut driver.io_context()));
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                assert!(queues.complete_pending(item_id, Ok(QueueFlow::Normal), &mut driver.io_context()));
                assert!(
                    queues
                        .find_waiting(item_id)
                        .is_none()
                );
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let error_item = command_batch(core, &[&[&DEFER_ENTRY, &PRUNED_ENTRY]]);
                clients
                    .admission()
                    .append(Some(client), error_item);
                let error_id = commands.with_queue(QueueOwner::Client(client), |queue| {
                    *queue
                        .items()
                        .front()
                        .unwrap()
                });
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&SURVIVOR_ENTRY]]));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                let error = Error::from(MuxError::PaneExited);
                assert!(queues.complete_pending(error_id, Err(error), &mut driver.io_context()));
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let waiting = command_batch(core, &[&[&WAIT_ENTRY]]);
                let waiting_id = clients
                    .admission()
                    .append(Some(client), waiting);
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&FOLLOWUP_ENTRY]]));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(waiting_id)
                        .is_some()
                );
                assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(commands.with_item(waiting_id, |item| item.lifecycle()), ItemLifecycle::Waiting);
                assert!(commands.with_item(waiting_id, |item| { !item.has_deferred_completion() }));
                assert!(clients.with_clients_mut(|clients| clients.detach_client(client)));
                assert!(
                    queues
                        .find_waiting(waiting_id)
                        .is_none()
                );
                // A detached client's pinned queue can still drain; it never re-enters the live client order.
                commands.continue_item(waiting_id);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);

                let global_waiting = command_batch(core, &[&[&WAIT_ENTRY]]);
                let global_id = clients
                    .admission()
                    .append(None, global_waiting);
                assert_ne!(global_id, item_id);
                assert!(
                    queues
                        .find_waiting(global_id)
                        .is_none()
                );
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(global_id)
                        .is_some()
                );
                commands.continue_item(global_id);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(global_id)
                        .is_none()
                );
                assert_eq!(pins(), 1);
                assert_queue_empty(core, client);
                assert!(clients.with_clients(|clients| {
                    clients
                        .active_client(client)
                        .is_none()
                }));
                release_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        #[test]
        fn lost_client_late_completion_keeps_remaining_queue_order() {
            run_isolated_child(LOST_CLIENT_COMPLETION_CHILD_ENV, LOST_CLIENT_COMPLETION_CHILD_TEST);
        }

        #[test]
        fn lost_client_late_completion_keeps_remaining_queue_order_child() {
            if std::env::var_os(LOST_CLIENT_COMPLETION_CHILD_ENV).is_none() {
                return;
            }
            LATE_COMPLETION_LOG
                .lock()
                .expect("late completion log poisoned")
                .clear();

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let lost_client = test_client(core);
                let remaining_client = test_client(core);
                let clients = core.client_borrow();
                let command = core.command_borrow();
                let queues = CommandQueues::new(command);
                let pending = command_batch(core, &[&[&LATE_DEFER_ENTRY]]);
                let pending_id = clients
                    .admission()
                    .append(Some(lost_client), pending);
                clients
                    .admission()
                    .append(Some(lost_client), late_recorded(core, b"lost-client-followup"));
                clients
                    .admission()
                    .append(Some(remaining_client), late_recorded(core, b"other-before-completion"));

                assert_eq!(cmdq_next(command, Some(lost_client), &mut driver.io_context()), 0);
                assert!(clients.with_clients_mut(|clients| clients.detach_client(lost_client)));
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("client-lost");
                assert!(
                    queues
                        .find_waiting(pending_id)
                        .is_none()
                );
                assert_eq!(cmdq_next(command, Some(remaining_client), &mut driver.io_context()), 1);
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("completion-arrived");
                assert!(queues.complete_pending(pending_id, Ok(QueueFlow::Normal), &mut driver.io_context()));
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("completion-returned");
                assert!(
                    queues
                        .find_waiting(pending_id)
                        .is_none()
                );

                clients
                    .admission()
                    .append(Some(remaining_client), late_recorded(core, b"other-after-completion"));
                assert_eq!(cmdq_next(command, Some(remaining_client), &mut driver.io_context()), 1);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(lost_client)), Some(1));
                clients
                    .queue()
                    .remove_client_queue(lost_client);
                let lost_owner = clients.with_clients_mut(|clients| {
                    assert_eq!(clients.unpin_client(lost_client), Ok(0));
                    clients
                        .remove_client(lost_client)
                        .expect("lost test client owner was not removed")
                });
                drop(lost_owner);
                free_test_client(core, remaining_client);

                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");

            assert_eq!(
                LATE_COMPLETION_LOG
                    .lock()
                    .expect("late completion log poisoned")
                    .as_slice(),
                [
                    "deferred-dispatched",
                    "client-lost",
                    "other-before-completion",
                    "completion-arrived",
                    "lost-client-followup",
                    "completion-returned",
                    "other-after-completion",
                ],
            );
        }

        const EXEC_RESULT_CHILD_ENV: &str = "SOMA_B5T3_CMDQ_EXEC_RESULT_CHILD";
        const EXEC_RESULT_CHILD_TEST: &str = "command::queue::queue_item_handle::tests::completion_behavior_tests::exec_results_steer_the_queue_child";

        static NORMAL_ENTRY: CommandSpec = test_entry(c"test-normal");
        static STOP_ENTRY: CommandSpec = test_entry(c"test-stop");
        static ERROR_ENTRY: CommandSpec = test_entry(c"test-error");
        static FOLLOWUP_ENTRY: CommandSpec = test_entry(c"test-followup");
        static PRUNED_ENTRY: CommandSpec = test_entry(c"test-pruned");
        static SURVIVOR_ENTRY: CommandSpec = test_entry(c"test-survivor");
        static WAIT_ENTRY: CommandSpec = test_entry(c"test-wait");
        static LATE_RECORD_ENTRY: CommandSpec = CommandSpec {
            args: ArgumentParseSpec {
                template: c"",
                lower: 1,
                upper: 1,
                cb: None,
            },
            ..test_entry(c"test-late-record")
        };

        fn late_recorded(core: &CoreState, label: &[u8]) -> QueueItemBatch {
            crate::command::test_support::synthetic_command(core, &LATE_RECORD_ENTRY, &[label], None)
        }

        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
            (&DEFER_ENTRY, defer_command),
            (&LATE_DEFER_ENTRY, late_defer_command),
            (&NORMAL_ENTRY, |_, _| Ok(QueueFlow::Normal)),
            (&STOP_ENTRY, |_, _| Ok(QueueFlow::Stop)),
            (&ERROR_ENTRY, |_, _| {
                let error = Error::from(MuxError::PaneExited);
                Err(error)
            }),
            (&FOLLOWUP_ENTRY, count_followup),
            (&PRUNED_ENTRY, count_pruned),
            (&SURVIVOR_ENTRY, count_survivor),
            (&WAIT_ENTRY, wait_once),
            (&LATE_RECORD_ENTRY, |command, _| {
                let argument = command
                    .args()
                    .string(0)
                    .unwrap();
                let bytes: &[u8] = argument.as_ref();
                let label = match bytes {
                    b"lost-client-followup" => "lost-client-followup",
                    b"other-before-completion" => "other-before-completion",
                    b"other-after-completion" => "other-after-completion",
                    _ => unreachable!("known late-completion trace label"),
                };
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push(label);
                Ok(QueueFlow::Normal)
            }),
            (&TYPED_ERROR_ENTRY, typed_error),
            (&BOUND_ENTRY, |_, _| {
                BOUND_RUNS.fetch_add(1, Ordering::SeqCst);
                Ok(QueueFlow::Normal)
            }),
            (&Q_B1, record_command),
            (&Q_B2, record_command),
            (&Q_OK1, record_command),
            (&Q_FAIL, record_command),
            (&Q_OK2, record_command),
            (&Q_OK3, record_command),
            (&Q_STOP, record_command),
            (&Q_AFTER_STOP, record_command),
            (&Q_STATE_FIRST, record_state),
            (&Q_STATE_SECOND, record_state),
            (&Q_RECORD, record_callback),
            (&Q_SPAWN, spawn_nested),
            (&Q_WAIT, record_and_wait),
        ];

        /// Commands grouped by the production list operations, with hooks disabled.
        fn command_batch(core: &CoreState, groups: &[&[&'static CommandSpec]]) -> QueueItemBatch {
            let list = command_list(core.command_borrow(), groups);
            let state = Rc::new(
                core.mux_borrow()
                    .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
            );
            cmdq_get_command(list, Some(state))
        }

        /// Pins C cmdq_remove_group's scan past intervening groups and release before surviving work.
        #[test]
        fn noncontiguous_group_successors_are_pruned_before_survivors_run() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = test_client(core);
                let mut driver = RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                PRUNED_COUNT.store(0, Ordering::SeqCst);
                SURVIVOR_COUNT.store(0, Ordering::SeqCst);
                let batch = command_batch(core, &[&[&ERROR_ENTRY, &PRUNED_ENTRY, &PRUNED_ENTRY]]);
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
                let first = predecessors[0];
                let first_pruned = predecessors[1];
                let snapshot = clients
                    .queue()
                    .with_item(first, CommandSnapshot::from_item);
                let list_owner = Rc::downgrade(&snapshot.list);
                let state_owner = Rc::downgrade(&snapshot.state);
                drop(snapshot);
                let trace = Rc::new(QueueState::default());
                let mut observers = Vec::new();
                for (anchor, label, expected_pins) in
                    [(Some(first), "first-gap", 4), (Some(first_pruned), "second-gap", 3), (None, "tail", 2)]
                {
                    observers.push(
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(
                            label.as_bytes(),
                            crate::events::probe::sink(move |context| {
                                let clients = context
                                    .server()
                                    .clients();
                                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                                assert_eq!(
                                    clients.with_clients(|clients| clients.client_pins(client)),
                                    Some(expected_pins)
                                );
                            }),
                        ),
                    );
                    let callback = crate::command::queue::queues::tests::lifecycle_traces::tail_observer(
                        core,
                        Rc::clone(&trace),
                        label.as_bytes(),
                        &predecessors,
                    );
                    match anchor {
                        Some(anchor) => clients
                            .admission()
                            .insert_after(anchor, callback),
                        None => clients
                            .admission()
                            .append(Some(client), callback),
                    };
                }
                clients
                    .admission()
                    .insert_after(first, command_batch(core, &[&[&SURVIVOR_ENTRY]]));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(8));

                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 5);
                assert_eq!(
                    crate::command::test_support::queue_trace(&trace),
                    ["first-gap", "second-gap", "tail"]
                );
                assert_eq!((list_owner.strong_count(), state_owner.strong_count()), (0, 0));
                for observer in observers {
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(observer);
                }
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                free_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Normal and stop both let the queue go on; an error drops the rest
        /// of its group and nothing else.
        #[test]
        fn exec_results_steer_the_queue() {
            run_isolated_child(EXEC_RESULT_CHILD_ENV, EXEC_RESULT_CHILD_TEST);
        }

        #[test]
        fn exec_results_steer_the_queue_child() {
            if std::env::var_os(EXEC_RESULT_CHILD_ENV).is_none() {
                return;
            }

            reset_counts();
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = test_client(core);
                let batch = command_batch(
                    core,
                    &[
                        &[&NORMAL_ENTRY, &FOLLOWUP_ENTRY],
                        &[&ERROR_ENTRY, &PRUNED_ENTRY],
                        &[&SURVIVOR_ENTRY],
                        &[&STOP_ENTRY, &FOLLOWUP_ENTRY],
                    ],
                );
                core.client_borrow()
                    .admission()
                    .append(Some(client), batch);

                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 6);
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            crate::client::ExitReply::Exit {
                                status: 0,
                                ..
                            }
                        )),
                    "the handler reported nothing itself"
                );
                free_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const TYPED_ERROR_CHILD_ENV: &str = "SOMA_B19_CMDQ_TYPED_ERROR_CHILD";
        const TYPED_ERROR_CHILD_TEST: &str =
            "command::queue::queue_item_handle::tests::completion_behavior_tests::typed_failure_logged_child";

        static TYPED_ERROR_ENTRY: CommandSpec = test_entry(c"test-typed-error");

        fn typed_error(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let source = std::io::Error::from_raw_os_error(2);
            let error = Error::from(ProcessError::JobFork {
                source,
            });
            ctx.report(&error);
            Err(error)
        }

        /// Given a handler that reports and returns a typed failure, when the queue runs it, then the report is
        /// written once and the `-v` log gets both the `cmdq_error` and xerror's `cmdq_report` line.
        #[test]
        fn typed_failure_logged() {
            use crate::app::test_support::{child_log, new_run_root, run_child};
            // Given
            let root = new_run_root("cmdq-typed-error");
            // When
            let output = run_child(&root, TYPED_ERROR_CHILD_ENV, TYPED_ERROR_CHILD_TEST);
            // Then
            assert!(
                output
                    .status
                    .success(),
                "typed error child failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let log = child_log(&root, "tmux-typed-error-");
            assert!(
                log.contains("cmdq_error: fork error: No such file or directory\n"),
                "cmdq_error line: {log}"
            );
            assert!(
                log.contains("cmdq_report: test-typed-error: fork error: No such file or directory\n"),
                "cmdq_report line: {log}"
            );
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn typed_failure_logged_child() {
            if std::env::var_os(TYPED_ERROR_CHILD_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"typed-error");
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = RoleDriver::start(owner).unwrap();
                finish_loading(core, &mut driver.io_context());
                let batch = command_batch(core, &[&[&TYPED_ERROR_ENTRY, &PRUNED_ENTRY]]);
                core.client_borrow()
                    .admission()
                    .append(None, batch);

                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0, "the failure dropped the rest of its group");
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert!(
                    messages[0]
                        .text
                        .ends_with(b"No such file or directory"),
                    "the report reached the server messages: {:?}",
                    BStr::new(&messages[0].text)
                );
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        static BOUND_RUNS: AtomicUsize = AtomicUsize::new(0);

        const REBIND_CHILD_ENV: &str = "SOMA_B5T2_CMDQ_REBIND_CHILD";
        const REBIND_CHILD_TEST: &str = "command::queue::queue_item_handle::tests::completion_behavior_tests::rebound_key_commands_run_while_queued_child";

        static BOUND_ENTRY: CommandSpec = test_entry(c"test-bound");

        /// A key's command list is shared between the binding and the items
        /// queued from it: rebinding the key while they wait must neither
        /// free the commands under them nor keep the list once they are done.
        #[test]
        fn rebound_key_commands_run_while_queued() {
            run_isolated_child(REBIND_CHILD_ENV, REBIND_CHILD_TEST);
        }

        #[test]
        fn rebound_key_commands_run_while_queued_child() {
            use std::rc::Rc;

            use crate::command::interaction::key_dispatch::key_bindings_dispatch;
            use crate::config::key_bindings::KeyTableRef;
            use crate::language::CmdList;

            if std::env::var_os(REBIND_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).expect("failed to start cmdq test driver");
                let clients = core.client_borrow();
                {
                    let client = test_client(core);
                    let table = c"cmdq-rebind";
                    let key = crate::kernel::key::Key::from_char('q');

                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    list.append(Command::new(&BOUND_ENTRY, Default::default(), None, 0, Default::default()));
                    let list = Rc::new(list);
                    let bound = Rc::downgrade(&list);
                    clients
                        .bindings()
                        .add(
                            core.format_borrow()
                                .characters(),
                            table.to_bytes(),
                            key,
                            None,
                            false,
                            Some(list),
                        );
                    let table_reference = KeyTableRef::lookup(clients.bindings(), table.to_bytes(), false)
                        .expect("bound table exists");
                    let binding = table_reference
                        .table()
                        .binding_cloned(key)
                        .expect("bound key exists");
                    key_bindings_dispatch(core.command_borrow(), &binding, None, Some(client), None, None);
                    drop(binding);
                    assert_eq!(bound.strong_count(), 2, "the binding and the queued item");

                    // Rebinding drops the old binding and its share of the list.
                    clients
                        .bindings()
                        .add(
                            core.format_borrow()
                                .characters(),
                            table.to_bytes(),
                            key,
                            None,
                            false,
                            Some(Rc::new(CmdList::new(
                                clients
                                    .queue()
                                    .list_groups(),
                                core.mux_borrow()
                                    .widths(),
                            ))),
                        );
                    assert_eq!(bound.strong_count(), 1, "the queued item keeps the list");

                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    assert_eq!(BOUND_RUNS.load(Ordering::SeqCst), 1);
                    assert_eq!(bound.strong_count(), 0, "the list went with its last item");

                    crate::client::remove_key_table(clients, table.to_bytes());
                    table_reference.release();
                    free_test_client(core, client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const QUEUE_ORDER_CHILD_ENV: &str = "SOMA_B5T5_CMDQ_ORDER_CHILD";
        const QUEUE_ORDER_CHILD_TEST: &str =
            "command::queue::queue_item_handle::tests::completion_behavior_tests::queue_order_and_state_child";

        /// What the queue ran, in order, as the handlers and callbacks saw it.
        static QUEUE_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        /// The allocation identity of the state the shared-state list uses.
        static SHARED_STATE: AtomicUsize = AtomicUsize::new(0);

        fn record(event: impl Into<String>) {
            QUEUE_LOG
                .lock()
                .expect("queue log poisoned")
                .push(event.into());
        }

        /// A queued item's name without its address, which changes between runs.
        fn item_label(command: CommandBorrow<'_>, item: QueueItemId) -> String {
            let name = command
                .clients()
                .queue()
                .with_item(item, |item| {
                    if let Some(command) = item.command()
                        && std::ptr::eq(command.entry(), &Q_RECORD)
                    {
                        let mut name = vec![b'['];
                        let label = command
                            .args()
                            .string(0)
                            .unwrap();
                        name.extend_from_slice(label);
                        return name;
                    }
                    item.name()
                        .to_vec()
                });
            let name = String::from_utf8(name).expect("test queue item names are UTF-8");
            name.split('/')
                .next()
                .unwrap_or_default()
                .to_owned()
        }

        static Q_B1: CommandSpec = test_entry(c"q-b1");
        static Q_B2: CommandSpec = test_entry(c"q-b2");
        static Q_OK1: CommandSpec = test_entry(c"q-ok1");
        static Q_FAIL: CommandSpec = test_entry(c"q-fail");
        static Q_OK2: CommandSpec = test_entry(c"q-ok2");
        static Q_OK3: CommandSpec = test_entry(c"q-ok3");
        static Q_STOP: CommandSpec = test_entry(c"q-stop");
        static Q_AFTER_STOP: CommandSpec = test_entry(c"q-after-stop");
        static Q_STATE_FIRST: CommandSpec = test_entry(c"q-state-first");
        static Q_STATE_SECOND: CommandSpec = test_entry(c"q-state-second");
        static Q_RECORD: CommandSpec = CommandSpec {
            args: ArgumentParseSpec {
                template: c"",
                lower: 1,
                upper: 1,
                cb: None,
            },
            ..test_entry(c"q-record")
        };
        static Q_SPAWN: CommandSpec = test_entry(c"q-spawn");
        static Q_WAIT: CommandSpec = test_entry(c"q-wait");

        /// Records the command's name; `q-fail` and `q-stop` end as named.
        fn record_command(command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            record(name.as_str());
            match name.as_str() {
                "q-fail" => {
                    let error = Error::from(MuxError::PaneExited);
                    Err(error)
                }
                "q-stop" => Ok(QueueFlow::Stop),
                _ => Ok(QueueFlow::Normal),
            }
        }

        /// Records what an item sees of the state it shares with the rest of
        /// its list; the first one moves the shared current target.
        fn record_state(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            // The production borrow panics if an event borrow survived dispatch.
            drop(
                ctx.state()
                    .event_mut(),
            );
            let mut current = ctx.current_target();
            let key = ctx
                .state()
                .event()
                .key
                .name(
                    ctx.command_borrow()
                        .formats()
                        .characters(),
                    false,
                );
            let mut formats = crate::format::FormatTree::new_no_jobs(
                ctx.command_borrow()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            let clients = ctx
                .command_borrow()
                .clients();
            let entries = clients
                .queue()
                .with_item(ctx.item_id(), crate::queue::QueueItem::format_entries);
            for (key, value) in entries {
                formats.add_owned(&key, value);
            }
            let command = format_value(&mut formats, b"command");
            let shared = format_value(&mut formats, b"queue_shared");
            record(format!(
                "{name}: idx {:?} key {} flags {:#x} same-state {} command {command} shared {shared}",
                current.index(),
                String::from_utf8_lossy(&key),
                ctx.flags()
                    .bits(),
                ptr::from_ref(ctx.state()).addr() == SHARED_STATE.load(Ordering::SeqCst),
            ));
            current.import_target(ResolvedTarget {
                index: Some(7),
                ..current.snapshot()
            });
            ctx.set_current_target(current);
            Ok(QueueFlow::Normal)
        }

        fn format_value(formats: &mut crate::format::FormatTree, wanted: &[u8]) -> String {
            let mut found = String::from("-");
            formats.each(|key, value| {
                if key == wanted {
                    found = value.map_or_else(
                        || String::from("(null)"),
                        |value| {
                            std::str::from_utf8(value)
                                .expect("test format value is UTF-8")
                                .to_owned()
                        },
                    );
                }
            });
            found
        }

        /// Records the label carried by the command argument.
        fn record_callback(command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let label = command
                .args()
                .string(0)
                .unwrap();
            record(String::from_utf8_lossy(label));
            Ok(QueueFlow::Normal)
        }

        fn record_and_wait(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            record("q-wait");
            Ok(QueueFlow::Wait)
        }

        /// Queues around itself while it runs: a command list after itself,
        /// a callback after that list's last item, one at the end of the
        /// queue and one straight after itself.
        fn spawn_nested(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            record("q-spawn");
            let command = ctx.command_borrow();
            let clients = command.clients();
            let item = ctx.item_id();
            let client_key = CommandQueues::new(command)
                .item(item)
                .client_key();
            let owner = match client_key {
                Some(client) => QueueOwner::Client(client),
                None => QueueOwner::Global,
            };
            record(format!(
                "running is self {}",
                clients
                    .queue()
                    .running(owner)
                    == Some(item)
            ));
            let list = command_list(command, &[&[&Q_B1, &Q_B2]]);
            let state = Rc::new(
                command
                    .mux()
                    .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
            );
            let last = clients
                .admission()
                .insert_after(item, cmdq_get_command(list, Some(state)));
            record(format!("insert_after returned {}", item_label(command, last)));
            clients
                .admission()
                .insert_after(last, recorded(command, c"q-d"));
            let appended = clients
                .admission()
                .append(client_key, recorded(command, c"q-c"));
            record(format!("append returned {}", item_label(command, appended)));
            clients
                .admission()
                .insert_after(item, recorded(command, c"q-e"));
            Ok(QueueFlow::Normal)
        }

        fn recorded(command: CommandBorrow<'_>, label: &CStr) -> QueueItemBatch {
            crate::command::test_support::synthetic_batch(
                command.clients(),
                &Q_RECORD,
                &[label.to_bytes()],
                None,
            )
        }

        /// A shared list with one group per slice.
        fn command_list(command: CommandBorrow<'_>, groups: &[&[&'static CommandSpec]]) -> Rc<CmdList> {
            let mut list = CmdList::new(
                command
                    .clients()
                    .queue()
                    .list_groups(),
                command
                    .mux()
                    .widths(),
            );
            for group in groups {
                list.start_group(
                    command
                        .clients()
                        .queue()
                        .list_groups(),
                );
                for &entry in *group {
                    list.append(Command::new(entry, Default::default(), None, 0, Default::default()));
                }
            }
            Rc::new(list)
        }

        fn queue_list(
            core: &CoreState,
            client: Option<ClientKey>,
            groups: &[&[&'static CommandSpec]],
            state: Rc<QueueState>,
        ) {
            let list = command_list(core.command_borrow(), groups);
            core.client_borrow()
                .admission()
                .append(client, cmdq_get_command(list, Some(state)));
        }

        /// Given nested insertions and a waiting command, when drained and continued, then the queue keeps
        /// the order the queue runs items in, how waiting, stopping and a
        /// failure in a group steer it, what a list's items share, and that
        /// each client's queue runs on its own.
        #[test]
        fn queue_order_and_state() {
            run_isolated_child(QUEUE_ORDER_CHILD_ENV, QUEUE_ORDER_CHILD_TEST);
        }

        #[test]
        fn queue_order_and_state_child() {
            if std::env::var_os(QUEUE_ORDER_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                let command = core.command_borrow();
                core.set_socket_path(
                    b"/nonexistent/soma-cmdq-order"
                        .as_slice()
                        .into(),
                );
                let client = test_client(core);
                let other = test_client(core);
                let no_hooks = || {
                    Rc::new(
                        core.mux_borrow()
                            .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
                    )
                };
                let mut next = |client: Option<ClientKey>| {
                    let ran = cmdq_next(command, client, &mut driver.io_context());
                    record(format!("next -> {ran}"));
                };

                // Nested insertion around the running item.
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&Q_SPAWN]]));
                let appended = clients
                    .admission()
                    .append(Some(client), recorded(command, c"q-x"));
                record(format!("append returned {}", item_label(command, appended)));
                next(Some(client));

                // A failure drops the rest of its group only.
                queue_list(core, Some(client), &[&[&Q_OK1, &Q_FAIL, &Q_OK2], &[&Q_OK3]], no_hooks());
                next(Some(client));

                // A waiting item holds the queue until it is continued.
                let waiting = command_batch(core, &[&[&Q_WAIT]]);
                let waiting_id = clients
                    .admission()
                    .append(Some(client), waiting);
                clients
                    .admission()
                    .append(Some(client), recorded(command, c"q-after-wait"));
                next(Some(client));
                record(format!(
                    "running while waiting {}",
                    clients
                        .queue()
                        .running(QueueOwner::Client(client))
                        .is_some()
                ));
                next(Some(client));
                clients
                    .queue()
                    .continue_item(waiting_id);
                next(Some(client));

                // Stop lets the queue go on.
                queue_list(core, Some(client), &[&[&Q_STOP, &Q_AFTER_STOP]], no_hooks());
                next(Some(client));

                // One state for every item of a list, outliving the queueing scope.
                let event = KeyEvent {
                    key: crate::kernel::key::Key::from_char('x'),
                    ..KeyEvent::default()
                };
                let state = Rc::new(
                    core.mux_borrow()
                        .with_registry(|_registry| {
                            QueueState::new(None, Some(&event), QueueStateFlags::NO_HOOKS)
                        }),
                );
                state.add_format(b"queue_shared", |value| value.bytes(b"yes"));
                SHARED_STATE.store(Rc::as_ptr(&state).addr(), Ordering::SeqCst);
                queue_list(core, Some(client), &[&[&Q_STATE_FIRST], &[&Q_STATE_SECOND]], state);
                next(Some(client));

                // Each client, and the global queue, runs on its own.
                clients
                    .admission()
                    .append(Some(other), recorded(command, c"q-other"));
                clients
                    .admission()
                    .append(Some(client), recorded(command, c"q-mine"));
                clients
                    .admission()
                    .append(None, recorded(command, c"q-global"));
                let pins = || {
                    clients.with_clients(|clients| {
                        (
                            clients
                                .client_pins(client)
                                .unwrap(),
                            clients
                                .client_pins(other)
                                .unwrap(),
                        )
                    })
                };
                let (client_pins, other_pins) = pins();
                record(format!("references {client_pins} {other_pins}"));
                next(Some(other));
                next(Some(client));
                next(None);
                let (client_pins, other_pins) = pins();
                record(format!("references {client_pins} {other_pins}"));
                free_test_client(core, other);
                free_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");

            let log = std::mem::take(
                &mut *QUEUE_LOG
                    .lock()
                    .expect("queue log poisoned"),
            );
            let expected = [
                "append returned [q-x",
                "q-spawn",
                "running is self true",
                "insert_after returned [q-b2",
                "append returned [q-c",
                "q-e",
                "q-b1",
                "q-b2",
                "q-d",
                "q-x",
                "q-c",
                "next -> 7",
                "q-ok1",
                "q-fail",
                "q-ok3",
                "next -> 3",
                "q-wait",
                "next -> 0",
                "running while waiting false",
                "next -> 0",
                "q-after-wait",
                "next -> 1",
                "q-stop",
                "q-after-stop",
                "next -> 2",
                "q-state-first: idx None key x flags 0x4 same-state true command q-state-first shared yes",
                "q-state-second: idx Some(7) key x flags 0x4 same-state true command q-state-second shared yes",
                "next -> 2",
                "references 2 2",
                "q-other",
                "next -> 1",
                "q-mine",
                "next -> 1",
                "q-global",
                "next -> 1",
                "references 1 1",
            ];
            assert_eq!(log, expected);
        }

        const PENDING_FREE_CHILD_ENV: &str = "SOMA_B5T5_CMDQ_PENDING_FREE_CHILD";
        const PENDING_FREE_CHILD_TEST: &str = "command::queue::queue_item_handle::tests::completion_behavior_tests::freeing_a_queue_with_pending_items_child";
        const PENDING_FREE_SURVIVED: &str = "freed a queue with a pending item";

        /// A client's queue is only freed empty; one still holding an item
        /// ends the server instead of dropping the item.
        #[test]
        fn freeing_a_queue_with_pending_items_is_fatal() {
            let output = isolated_child_output(PENDING_FREE_CHILD_ENV, PENDING_FREE_CHILD_TEST);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "stdout:\n{stdout}"
            );
            assert!(!stdout.contains(PENDING_FREE_SURVIVED), "stdout:\n{stdout}");
        }

        #[test]
        fn freeing_a_queue_with_pending_items_child() {
            if std::env::var_os(PENDING_FREE_CHILD_ENV).is_none() {
                return;
            }
            let core = crate::app::core::test_support::test_core();
            let client = test_client(&core);
            core.client_borrow()
                .admission()
                .append(Some(client), recorded(core.command_borrow(), c"q-pending"));
            core.client_borrow()
                .queue()
                .remove_client_queue(client);
            println!("{PENDING_FREE_SURVIVED}");
        }
    }

    mod insert_hook_tests {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::events::{Events, Notification, probe};
        use crate::language::Args;
        use crate::language::catalogue::session::CMD_NEW_SESSION_ENTRY;
        use crate::queue::QueueOwner;
        use crate::queue::cmdq_get_command;
        use std::cell::{Cell, RefCell};

        fn hook_item(core: &CoreState, flags: QueueStateFlags) -> QueueItemId {
            // The hook only reads the arguments; any real entry will do.
            let entry = &CMD_NEW_SESSION_ENTRY;
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            list.append(Command::new(entry, Args::default(), None, 0, Default::default()));
            let state = Rc::new(
                core.mux_borrow()
                    .with_registry(|_registry| QueueState::new(None, None, flags)),
            );
            let item = cmdq_get_command(Rc::new(list), Some(state));
            core.client_borrow()
                .admission()
                .append(None, item)
        }

        fn free_hook_item(core: &CoreState, item: QueueItemId) {
            let commands = core
                .client_borrow()
                .queue();
            commands.with_queue(QueueOwner::Global, |queue| {
                let position = queue.position(item);
                queue
                    .items_mut()
                    .remove(position);
            });
            CommandQueues::new(core.command_borrow()).release_removed([*commands.remove_item(item)]);
        }

        fn capture_name(notification: &Notification, captured: &RefCell<Vec<Vec<u8>>>) {
            captured
                .borrow_mut()
                .push(
                    notification
                        .name()
                        .to_vec(),
                );
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            let core = crate::app::core::test_support::test_core();
            let built = Cell::new(false);
            let item = hook_item(&core, QueueStateFlags::NO_HOOKS);
            CommandQueues::new(core.command_borrow())
                .item(item)
                .insert_hook(None, |name| {
                    built.set(true);
                    name.bytes(b"command-error");
                });
            free_hook_item(&core, item);
            assert!(!built.get(), "NO_HOOKS must return before the name is built",);
        }

        #[test]
        fn cmdq_insert_hook_fires_raw_and_dynamic_names() {
            let core = crate::app::core::test_support::test_core();
            let events = core.events_borrow();
            let captured = Rc::new(RefCell::new(Vec::new()));
            let item = hook_item(&core, QueueStateFlags::empty());
            let raw_capture = Rc::clone(&captured);
            let dynamic_capture = Rc::clone(&captured);
            let truncated_capture = Rc::clone(&captured);
            let raw = Events::new(events.dispatch()).add_sink(
                b"cmdq-hook-\xff",
                probe::sink(move |notification| capture_name(notification, &raw_capture)),
            );
            let dynamic = Events::new(events.dispatch()).add_sink(
                b"after-new-session",
                probe::sink(move |notification| capture_name(notification, &dynamic_capture)),
            );
            let truncated = Events::new(events.dispatch()).add_sink(
                b"visible",
                probe::sink(move |notification| capture_name(notification, &truncated_capture)),
            );

            CommandQueues::new(core.command_borrow())
                .item(item)
                .insert_hook(None, |name| name.bytes(b"cmdq-hook-\xff"));
            let entry_name = b"new-session\0";
            CommandQueues::new(core.command_borrow())
                .item(item)
                .insert_hook(None, |name| {
                    name.bytes(b"after-");
                    name.bytes(c_string_bytes(entry_name));
                });
            CommandQueues::new(core.command_borrow())
                .item(item)
                .insert_hook(None, |name| name.bytes(b"visible\0hidden"));

            Events::new(events.dispatch()).remove_sink(raw);
            Events::new(events.dispatch()).remove_sink(dynamic);
            Events::new(events.dispatch()).remove_sink(truncated);
            free_hook_item(&core, item);
            assert_eq!(
                *captured.borrow(),
                vec![b"cmdq-hook-\xff".to_vec(), b"after-new-session".to_vec(), b"visible".to_vec(),],
            );
        }

        /// Given a long hook name, when fired, then its matching sink receives the complete name.
        #[test]
        fn long_hook_names_reach_their_matching_sink() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let text = vec![b'x'; 6193];
            let fired = Rc::new(Cell::new(false));
            let captured = Rc::clone(&fired);
            let expected = text.clone();
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                &text,
                probe::sink(move |notification| {
                    captured.set(notification.name() == expected);
                }),
            );
            let item = hook_item(&core, QueueStateFlags::empty());
            // When
            CommandQueues::new(core.command_borrow())
                .item(item)
                .insert_hook(None, |name| name.bytes(&text));
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
            free_hook_item(&core, item);
            // Then
            assert!(fired.get(), "the long hook name did not reach its sink");
        }
    }

    mod print_paths {
        //! Isolate logging to observe composed and copied messages at the print sink.

        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};

        use crate::command::queue::queues::CommandQueues;
        use crate::platform::log::{log_add_level, log_open};
        use crate::queue::QueueOwner;

        const MESSAGE_SIZE: usize = 6151;

        /// Leading text of every payload, so the log line the sink would have produced
        /// is recognisable.
        const MARKER: &str = "print-path-marker";

        const CHILD_ENV: &str = "SOMA_CMDQ_PRINT_CHILD";
        const COMPOSED_CHILD: &str =
            "command::queue::queue_item_handle::tests::print_paths::composed_message_child";
        const COPIED_CHILD: &str = "command::queue::queue_item_handle::tests::print_paths::copied_message_child";

        /// Given long composed and copied messages, when printed, then both reach the sink.
        #[test]
        fn both_print_paths_reach_the_sink() {
            for (case, child) in [("composed", COMPOSED_CHILD), ("copied", COPIED_CHILD)] {
                let run_root = new_run_root(&format!("control-{case}"));

                let output = run_child(&run_root, child);
                let log = child_log(&run_root);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(0),
                    "{case} control child did not finish normally: {}\n{log}",
                    output.status,
                );
                assert!(
                    !log.contains("fatal:"),
                    "{case} control child reported a fatal without an injected failure:\n{log}",
                );
                assert!(
                    log.contains(&format!("server_client_print: {MARKER}")),
                    "{case} control child never handed a message to the sink:\n{log}",
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean control print failure directory");
            }
        }

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = crate::test_support::repo_root()
                .join("_ref/tmp")
                .join(format!("print-paths-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&run_root).expect("failed to create print failure test directory");
            run_root
        }

        fn run_child(run_root: &Path, child_test: &str) -> Output {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let mut child = Command::new("/usr/bin/timeout");
            child
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                .env("LC_ALL", "C")
                .current_dir(run_root);
            child
                .output()
                .expect("failed to launch print failure child")
        }

        /// The child's log, or an empty string when the run produced none.
        fn child_log(run_root: &Path) -> String {
            std::fs::read_dir(run_root)
                .expect("failed to inspect print failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect print failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-print-paths-"))
                })
                .map(|path| std::fs::read_to_string(path).expect("failed to read print failure log"))
                .unwrap_or_default()
        }

        /// Gives the child somewhere to write, since `fatal` and the sink's own log line
        /// both go to the log file rather than to a standard stream.
        fn open_child_log() {
            log_add_level();
            log_open(b"print-paths");
        }

        /// Builds a payload of `length` bytes that starts with [`MARKER`].
        fn payload(length: usize) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(length);
            bytes.extend_from_slice(MARKER.as_bytes());
            bytes.resize(length, b'x');
            bytes
        }

        #[test]
        fn composed_message_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            let message = payload(MESSAGE_SIZE);
            // A global queue item has no client, which keeps the case to the print path.
            let core = crate::app::core::test_support::test_core();
            let commands = core
                .client_borrow()
                .queue();
            let batch = crate::command::test_support::empty_command(&core);
            let item = core
                .client_borrow()
                .admission()
                .append(None, batch);
            CommandQueues::new(core.command_borrow())
                .item(item)
                .print_fmt(|writer| {
                    writer.bytes(&message);
                    write!(writer, " [{MESSAGE_SIZE}]");
                });
            let removed = commands.with_queue(QueueOwner::Global, |queue| {
                queue
                    .items_mut()
                    .pop_front()
            });
            assert_eq!(removed, Some(item));
            CommandQueues::new(core.command_borrow()).release_removed([*commands.remove_item(item)]);
        }

        #[test]
        fn copied_message_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // A null client keeps the case to the copy itself.
            let message = payload(MESSAGE_SIZE - 1);
            let core = crate::app::core::CoreState::new();
            crate::server::client_print::print_client(core.server_borrow(), None, true, &message);
        }
    }
}
