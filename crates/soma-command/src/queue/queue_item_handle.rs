//! Queue item ownership, shared command state and dispatch from tmux `cmd-queue.c`.
//! Item futures keep their queue-owned lifetimes here.

use std::rc::Rc;
use std::task::{Context, Poll};

use bstr::{BStr, BString};
use soma_client::client_flags::ClientFlags;
use soma_client::queue_admission::cmdq_name;
use soma_control::control_guard::ControlGuard;
use soma_error::error::bytes::{ByteWriter, build_bytes};
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{Error, Message, Result, diagnostic};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_id::model_key::ClientKey;
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_language::cmd_list::CmdList;
use soma_language::command::Command;
use soma_language::command_spec::{CmdEntryFlags, CommandTargetSpec};
use soma_language::target::FindFlags;
use soma_log::log_bytes::LogBytes;
use soma_log::logger::log_get_level;
use soma_queue::queue_item::{ItemLifecycle, QueueItem, QueueItemKind};
use soma_queue::queue_state::{QueueState, QueueStateFlags};
use soma_server::server_io::ServerIo;
use soma_server::{client_print, event_dispatch};
use soma_text::c_string::c_string_bytes;

use super::cmd_ctx::{CmdCtx, CommandSnapshot};
use super::executor::CmdResult;
use super::queues::CommandQueues;
use crate::command_borrow::CommandBorrow;
use crate::queue::cmd_cx::CmdCx;
use crate::queue::command_task::CommandTask;
use crate::target::find_state::{FindState, find_client, find_target_bytes};

/// A queue item identity paired with its command inputs. Each method borrows the
/// command state only for that call, so callbacks never retain a registry guard.
#[derive(Clone, Copy)]
pub struct QueueItemHandle<'root> {
    command: CommandBorrow<'root>,
    id: QueueItemId,
}

/// Whether the queue can remove the item or must stop at its pending future.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ItemRun {
    Done,
    Waits,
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
    pub(crate) fn command_borrow(self) -> CommandBorrow<'root> {
        self.command
    }

    /// Copies the retained item identity without borrowing queue storage.
    #[inline]
    pub fn item_id(self) -> QueueItemId {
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
    pub fn client_key(self) -> Option<ClientKey> {
        self.with_item(|item| item.client())
    }

    /// Copies the invoking client's raw name; clientless items have an empty name.
    pub fn client_name(self) -> BString {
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
    pub fn target_keys(self) -> (Option<ClientKey>, FindState) {
        self.with_item(|item| (item.target_client(), FindState::from_target(item.target(), item.target_flags())))
    }

    /// Retains the shared input/current-target state beyond the queue storage borrow.
    pub fn state(self) -> Rc<QueueState> {
        self.with_item(|item| Rc::clone(item.state()))
    }

    /// Copies the last resolved destination without checking model liveness.
    pub fn target(self) -> FindState {
        self.with_item(|item| FindState::from_target(item.target(), item.target_flags()))
    }

    /// Copies the last resolved source without checking model liveness.
    pub fn source(self) -> FindState {
        self.with_item(|item| FindState::from_target(item.source(), item.source_flags()))
    }

    /// Clones the command list so the command remains valid after the queue borrow ends.
    /// Port of `cmdq_get_cmd()`; callbacks return `None`.
    pub fn command(self) -> Option<(Rc<CmdList>, usize)> {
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
    pub fn is_current(self) -> bool {
        CommandQueues::new(self.command)
            .find_waiting(self.id)
            .is_some()
    }

    /// Routes command output to the invoking client's file, control or pane sink.
    /// Port of `cmdq_print_data()`; item lookup ends before output effects run.
    pub fn print_data(self, bytes: &[u8]) {
        let command = self.command;
        client_print::print_client(command.server(), self.client_key(), true, bytes)
    }

    /// Builds output before client effects, truncating at the first NUL as in `cmdq_print()`.
    pub fn print_fmt(self, build: impl FnOnce(&mut ByteWriter)) {
        self.print_data(c_string_bytes(&build_bytes(build)));
    }

    /// Reports `error` for this item (tmux `cmdq_error`); whether the command also fails is the caller's choice.
    pub fn report(self, error: &Error) {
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
        soma_control::control_clients::ControlClients::new(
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
                soma_log::fatalx!("queue callback cannot fire a command hook")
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
        let name = built_bytes(build);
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
        event_dispatch::fire(command_pack.server(), Notification::custom(&name, payload));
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

    /// Finishes control framing and success/error hooks when the command's block ends.
    /// Port of the completion path in `cmdq_fire_command()`; error hooks precede
    /// the error guard. Success hooks temporarily use `completion_client`, then
    /// restore the item client before the end guard. Effect calls never hold command-state borrows.
    pub(super) fn finish_command(self, retval: &CmdResult, completion_client: Option<ClientKey>) {
        // Step 1: capture command state before hook callbacks can reenter queue storage.
        let command_pack = self.command;
        let item = self.id;
        let commands = command_pack
            .clients()
            .queue();
        commands.with_item_mut(item, QueueItem::close_block);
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
            soma_log::log_debug!(
                "cmdq_report: {}: {}",
                LogBytes::new(
                    entry
                        .name
                        .as_bytes()
                ),
                LogBytes::new(diagnostic(error).as_bytes()),
            );
            let client_has_session = self.has_session_or_no_client(snapshot.client);
            let hook_target = if target.is_valid(command_pack) {
                Some(&target)
            } else if current.is_valid(command_pack) {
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
            self.finish_success_hook(command, target, current, completion_client);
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
    ) {
        let command_pack = self.command;
        let commands = command_pack
            .clients()
            .queue();
        let saved = commands.with_item_mut(self.id, |item| item.replace_client(completion_client));
        let mut from_client = FindState::default();
        let hook_target = if target.is_valid(command_pack) {
            Some(&target)
        } else if current.is_valid(command_pack) {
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
                        .as_bytes(),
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
    /// client before finishing. Async commands use the shared task poll path.
    pub(super) fn fire_command(self, io: &mut ServerIo<'_>) -> ItemRun {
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
            soma_log::log_debug!(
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
        // Step 3: restore the invoking client before hooks or polling the command future.
        let (completion_client, has_open_block) = commands.with_item_mut(item, |queue_item| {
            let completion_client = queue_item.client();
            queue_item.set_client(saved);
            (completion_client, queue_item.has_open_block())
        });
        if has_open_block {
            return self.poll_task(io);
        }

        self.finish_command(&retval, completion_client);
        if retval.is_err() {
            CommandQueues::new(command_pack).release_removed(commands.remove_group(item));
        }

        ItemRun::Done
    }

    /// Polls both newly started and woken item futures; this is the sole async block-completion rule.
    /// Failures are handled here, so the caller only decides whether to stop or remove the item.
    pub(super) fn poll_task(self, io: &mut ServerIo<'_>) -> ItemRun {
        let command = self.command;
        let tasks = command
            .command_state()
            .tasks();
        let mut entry = tasks.take_item(self.id);
        let mut context = Context::from_waker(&entry.waker);
        let (has_open_block, lifecycle) = self.with_item(|item| (item.has_open_block(), item.lifecycle()));
        let original_client = self.client_key();
        let is_first_command_poll = has_open_block && lifecycle == ItemLifecycle::Pending;
        if is_first_command_poll {
            command
                .clients()
                .queue()
                .with_item_mut(self.id, |item| item.set_client(entry.completion_client));
        }

        let result = entry
            .task
            .poll_in(command, io, &mut context);
        let result = result.map(|result| {
            result
                .map(|()| QueueFlow::Normal)
                .map_err(|failure| failure.report_if_needed(self))
        });

        // Initial dispatch lends its fallback client to handler effects, but framing belongs to the invoking client.
        if is_first_command_poll {
            command
                .clients()
                .queue()
                .with_item_mut(self.id, |item| item.set_client(original_client));
        }
        match result {
            Poll::Pending => {
                if has_open_block
                    && entry
                        .task
                        .is_waiting()
                {
                    self.finish_command(&Ok(QueueFlow::Normal), entry.completion_client);
                }

                tasks.put_item(self.id, entry);
                ItemRun::Waits
            }
            Poll::Ready(result) => {
                if has_open_block {
                    self.finish_command(&result, entry.completion_client);
                    if result.is_err() {
                        let removed = command
                            .clients()
                            .queue()
                            .remove_group(self.id);
                        CommandQueues::new(command).release_removed(removed);
                    }
                }

                ItemRun::Done
            }
        }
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
        if let Some(build) = command_pack
            .executor()
            .async_command(entry.id)
        {
            let completion_client = snapshot.client;
            let task = CommandTask::new(|task| build(CmdCx::new(task, item, snapshot)));

            command_pack
                .command_state()
                .tasks()
                .insert_item(item, task, completion_client);
            command_pack
                .clients()
                .queue()
                .with_item_mut(item, QueueItem::open_block);
            // fire_command restores the invoking client before the shared poll path writes hooks and guards.
            return Ok(QueueFlow::Normal);
        }
        let mut context = CmdCtx::new(command_pack, item, snapshot, io);
        command_pack
            .executor()
            .command(entry.id, command, &mut context)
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
    mod async_commands {
        use std::rc::Rc;
        use std::task::{Context, Waker};

        use soma_client::client_flags::ClientFlags;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_queue::queue_item::ItemLifecycle;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_test_harness::local_runtime;

        use crate::parser::entry;
        use crate::queue::queues::{CommandQueues, cmdq_next, run_background};
        use crate::test_fixtures::root::{clients, control};
        use crate::test_fixtures::{self, CommandFixture, IoFixture, async_waits};

        #[test]
        fn first_poll_ready_ok_ready_error_and_pending_keep_queue_framing() {
            local_runtime::run_local(|| async {
                for (mode, completed, tails, errors, ends) in [
                    ("ready", 2, 1, 0, 2),
                    ("error", 1, 0, 1, 0),
                    ("reported", 1, 0, 1, 0),
                    ("pending", 1, 0, 0, 1),
                ] {
                    let owner = test_fixtures::test_core();
                    let core = owner.shared_state();
                    test_fixtures::initialize_options(core.mux_borrow());
                    let client = control::queued_client(&core);
                    // Only a control client's replies are framed with %begin/%end.
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            clients
                                .client_mut(client)
                                .unwrap()
                                .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                        });
                    let mut driver = IoFixture::start(owner).unwrap();
                    let command = core.command_borrow();
                    let state = Rc::new(QueueState::new(
                        None,
                        None,
                        QueueStateFlags::CONTROL | QueueStateFlags::NO_HOOKS,
                    ));
                    let text = format!("display-message {mode}; wait-for -L tail");
                    let list = entry::parse(command, text.as_bytes(), None).unwrap();
                    assert_eq!(list.commands()[0].group(), list.commands()[1].group());
                    command
                        .clients()
                        .admission()
                        .append(Some(client), cmdq_get_command(list, Some(Rc::clone(&state))));
                    // `append` returns the batch's last item; the async command is the first.
                    let item = command
                        .clients()
                        .queue()
                        .with_queue(QueueOwner::Client(client), |queue| {
                            queue
                                .items()
                                .front()
                                .copied()
                        })
                        .unwrap();

                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), completed, "{mode}");
                    assert_eq!(test_fixtures::queue_trace(&state), ["step"], "{mode}");
                    assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), tails, "{mode}");
                    let replies = control::replies(&core, client);
                    assert_eq!(
                        replies
                            .iter()
                            .filter(|line| line.starts_with(b"%error "))
                            .count(),
                        errors,
                        "{mode}"
                    );
                    assert_eq!(
                        replies
                            .iter()
                            .filter(|line| line.starts_with(b"%end "))
                            .count(),
                        ends,
                        "{mode}"
                    );
                    assert_eq!(
                        replies
                            .iter()
                            .filter(|line| line.as_slice() == b"no current target")
                            .count(),
                        errors,
                        "async failures must be reported exactly once: {mode}"
                    );
                    if mode == "pending" {
                        assert_eq!(
                            command
                                .clients()
                                .queue()
                                .with_item(item, |item| item.lifecycle()),
                            ItemLifecycle::Waiting
                        );
                        assert!(
                            command
                                .command_state()
                                .tasks()
                                .poll_woken(&mut Context::from_waker(Waker::noop()))
                                .is_pending()
                        );
                        assert_eq!(
                            command
                                .clients()
                                .queue()
                                .with_queue(QueueOwner::Client(client), |q| q
                                    .items()
                                    .len()),
                            2
                        );
                        let queue = command
                            .clients()
                            .queue();
                        queue.with_queue(QueueOwner::Client(client), |queue| queue.remove(item));
                        CommandQueues::new(command).release_removed([*queue.remove_item(item)]);
                        assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                    } else {
                        assert!(
                            command
                                .command_state()
                                .tasks()
                                .poll_woken(&mut Context::from_waker(Waker::noop()))
                                .is_pending()
                        );
                        assert!(
                            command
                                .clients()
                                .queue()
                                .with_queue(QueueOwner::Client(client), |q| q
                                    .items()
                                    .is_empty())
                        );
                    }
                }
            })
            .unwrap();
        }

        static HOOKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            |server, notification| {
                let append = false;
                server
                    .mux()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@last-hook", notification.name(), append);
            },
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        #[test]
        fn wait_ends_block_but_plain_await_keeps_it_open_until_success_or_error() {
            local_runtime::run_local(|| async {
                for mode in ["wait-ok", "wait-error", "plain-ok", "plain-error", "self-wake"] {
                    assert_block_boundary(mode);
                }
            })
            .unwrap();
        }

        /// Observes guards, hooks and group membership through the same queue call that polls the future.
        fn assert_block_boundary(mode: &str) {
            let owner = Rc::new(CommandFixture::with_tables(&async_waits::EXECUTOR, &HOOKS));
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let session = clients::session(&core, b"async-block");
            let append = false;
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@last-hook", b"", append);
            test_fixtures::link_window(core.server_borrow(), session, 0, b"target");
            let client = control::queued_client(&core);
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    client.set_session(models.session(session));
                });
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            let after = events.add_sink(b"after-display-message", SinkKind::HookEvent);
            let error = events.add_sink(b"command-error", SinkKind::HookEvent);
            let mut driver = IoFixture::start(owner).unwrap();
            let command = core.command_borrow();
            let state = Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL));
            let text = format!("display-message {mode}; wait-for -L tail");
            let list = entry::parse(command, text.as_bytes(), None).unwrap();
            command
                .clients()
                .admission()
                .append(Some(client), cmdq_get_command(list, Some(Rc::clone(&state))));

            assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1, "{mode}");
            let initial = control::replies(&core, client);
            let is_wait = mode.starts_with("wait");
            assert_eq!(initial.len(), if is_wait { 2 } else { 1 }, "{mode}");
            assert!(initial[0].starts_with(b"%begin "));
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), 0);
            let hook = core
                .options(OptionOwner::Global)
                .string(b"@last-hook");
            let initial_hook: &[u8] = if is_wait { b"after-display-message" } else { b"" };
            assert_eq!(hook.as_slice(), initial_hook);

            if mode != "self-wake" {
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert_eq!(control::replies(&core, client), initial, "a wake cannot run the future");
            }

            let prunes_group = mode == "plain-error";
            assert_eq!(
                cmdq_next(command, Some(client), &mut driver.io_context()),
                if prunes_group { 1 } else { 2 }
            );
            assert_eq!(test_fixtures::recorded_runs(&state, b"tail"), usize::from(!prunes_group));
            let replies = control::replies(&core, client);
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"%error "))
                    .count(),
                usize::from(prunes_group)
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"%end "))
                    .count(),
                if prunes_group { 0 } else { 2 }
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.as_slice() == b"no current target")
                    .count(),
                usize::from(mode.ends_with("error"))
            );
            let expected_hook: &[u8] = if prunes_group {
                b"command-error"
            } else {
                b"after-display-message"
            };
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@last-hook"),
                expected_hook
            );
            assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
            events.remove_sink(after);
            events.remove_sink(error);
        }
    }

    mod waiter_names {
        use super::super::CommandQueues;
        use crate::queue::queues::cmdq_next;
        use crate::test_fixtures::root::clients::register_test_client;

        /// Given named and clientless waiters, when listed by identity, then raw names and empty names survive.
        #[test]
        fn names_come_from_the_invoking_client() {
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"waiter-\xff");
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                for (client, expected) in [(Some(client), b"waiter-\xff".as_slice()), (None, b"")] {
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(client, test_fixtures::empty_command(core.client_borrow()));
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

    mod finder_failures {
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;

        use super::super::*;
        use crate::test_fixtures::finish_loading;

        /// Given unresolved command targets, when dispatched, then the reported error reaches the queue unchanged.
        #[test]
        fn original_error_reaches_queue() {
            use soma_config::options;
            use soma_test_harness::local_runtime;

            use crate::{parser, test_fixtures};
            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
                for (command, expected) in [
                    (
                        b"switch-client -c missing-client:".as_slice(),
                        b"can't find client: missing-client".as_slice(),
                    ),
                    (b"switch-client".as_slice(), b"no current client".as_slice()),
                    (b"select-window".as_slice(), b"no current target".as_slice()),
                    (b"move-window -s missing -t ignored".as_slice(), b"no current target".as_slice()),
                ] {
                    let list = parser::entry::parse(core.command_borrow(), command, None)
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
                    assert_eq!(result, ItemRun::Done, "lookup failures finish the item: {command:?}");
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

        /// Given client-bound and clientless items, when reading their identity, then the target is not substituted.
        #[test]
        fn item_client_key_preserves_clientless_and_invoking_identities() {
            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            // Given
            let core = test_fixtures::shared_core();
            let key = clients::register_test_client(&core, b"item-client");
            for client in [Some(key), None] {
                let mut items = test_fixtures::empty_command(core.client_borrow()).into_inner();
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
    }

    mod ordering {
        use soma_control::control_clients::ControlClients;
        use soma_control::transport::control_stdio::{ControlInput, ControlOutput};
        use soma_queue::queue_item_batch::{QueueItemBatch, cmdq_get_command};
        use soma_queue::queue_owner::QueueOwner;

        use super::super::*;
        use crate::parser::entry;
        use crate::queue::queues::cmdq_next;

        /// Given pending and waiting callbacks, when continued, then pending work still runs and waits run once.
        #[test]
        fn continuing_callbacks_preserves_pending_work_and_never_repeats_waiting_work() {
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let queues = CommandQueues::new(command);
                let client = clients::register_test_client(core, b"continuation-wait");
                let first = queues.queue_startup_barrier(client);
                let calls = Rc::new(QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::recording_command(core.client_borrow(), Rc::clone(&calls), b"tail"),
                    );

                // When / Then
                clients
                    .queue()
                    .wake_item(first);
                assert_eq!(
                    cmdq_next(command, Some(client), &mut driver.io_context()),
                    1,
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
                assert!(
                    !clients
                        .queue()
                        .with_item(first, QueueItem::has_open_block),
                    "callback tasks have no command block"
                );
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
                let completed = clients
                    .config()
                    .take_startup_wait()
                    .unwrap();
                assert!(!completed.is_abandoned());
                completed.complete(());
                command
                    .command_state()
                    .tasks()
                    .apply_item_wakes(command);
                clients
                    .queue()
                    .wake_item(first);
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    Some(first),
                    "continued item lost its current identity"
                );
                assert_eq!(
                    cmdq_next(command, Some(client), &mut driver.io_context()),
                    2,
                    "tail did not run after continuation"
                );
                assert_eq!(
                    first_number as usize + 10 * test_fixtures::recorded_runs(&calls, b"tail"),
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
            use std::mem;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let clients = core.client_borrow();
            let callback = || test_fixtures::empty_command(core.client_borrow());
            let first = clients
                .admission()
                .append(None, callback());
            let tail = clients
                .admission()
                .append(None, callback());
            let list = entry::parse(core.command_borrow(), b"wait-for first; wait-for second", None).unwrap();
            let batch = cmdq_get_command(list, None);

            // When
            let last = clients
                .admission()
                .insert_after(first, batch);
            let order = clients
                .queue()
                .with_queue(QueueOwner::Global, |queue| mem::take(queue.items_mut()));

            // Then
            let inserted_first = order[1];
            let inserted_last = order[2];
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
            use soma_error::error::CommandError;
            use soma_queue::continuation::Continuation;
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = clients::register_test_client(core, b"callback-errors");
                test_fixtures::initialize_options(core.mux_borrow());
                let clients = core.client_borrow();
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty())
                });
                ControlClients::new(core.control_borrow())
                    .context(client)
                    .start(ControlInput::Missing, ControlOutput::Unavailable);
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let mut first = None;
                for label in ["error", "middle", "tail"] {
                    let continuation = if label == "error" {
                        Continuation::RejectReadOnly
                    } else {
                        Continuation::ReportError {
                            error: CommandError::SyntaxCommandUnknown {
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
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = clients::register_test_client(core, b"empty-list");
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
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
                let batch = cmdq_get_command(list, Some(state));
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
        use std::{io, process, ptr, str};

        use soma_client::client_view::ClientView;
        use soma_config::options::option_owner::OptionOwner;
        use soma_error::error::{Error, MuxError, ProcessError};
        use soma_format::format_tree;
        use soma_format::format_tree::FormatFlags;
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_id::resolved_target::ResolvedTarget;
        use soma_key::key_event::KeyEvent;
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::command_id::CommandId;
        use soma_log::logger::{log_add_level, log_open};
        use soma_queue::queue_item::ItemLifecycle;
        use soma_queue::queue_item_batch::{QueueItemBatch, cmdq_get_command};
        use soma_queue::queue_owner::QueueOwner;
        use soma_test_harness::child_test::{ChildTest, run_isolated_child};
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::super::*;
        use crate::queue::cmd_cx::CmdCx;
        use crate::queue::executor::{CommandFailure, CommandResult, Executor};
        use crate::queue::queues::{cmdq_next, run_background};
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading, mock};

        static EXECUTOR: Executor = Executor::new(execute_command, mock::continuation, mock::prompt_input)
            .with_async(|id| match id {
                CommandId::WaitFor => Some(|cx| Box::pin(execute_async(cx))),
                _ => None,
            });

        /// Gives each test its own dispatch bindings and trace storage.
        fn test_core() -> Rc<CommandFixture> {
            let core = Rc::new(CommandFixture::with_executor(&EXECUTOR));
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@queue-trace", b"", false);
            core
        }

        /// Reads observations without holding the option store across dispatch.
        fn trace(command: CommandBorrow<'_>) -> Vec<String> {
            let bytes = command
                .formats()
                .options(OptionOwner::Global)
                .string(b"@queue-trace");
            str::from_utf8(&bytes)
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        /// Keeps cross-list observations in the fixture rather than process-global state.
        fn record(command: CommandBorrow<'_>, event: impl AsRef<str>) {
            let mut bytes = command
                .formats()
                .options(OptionOwner::Global)
                .string(b"@queue-trace");
            bytes.extend_from_slice(
                event
                    .as_ref()
                    .as_bytes(),
            );
            bytes.push(b'\n');
            command
                .mux()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@queue-trace", &bytes, false);
        }

        /// Counts only the selected handler's observations in this fixture.
        fn runs(core: &CommandFixture, label: &str) -> usize {
            trace(core.command_borrow())
                .iter()
                .filter(|event| event.as_str() == label)
                .count()
        }

        const DEFERRED_COMPLETION_CHILD_ENV: &str = "SOMA_WP7_CMDQ_COMPLETION_CHILD";
        const DEFERRED_COMPLETION_CHILD_TEST: &str = "queue::queue_item_handle::tests::completion_behavior_tests::async_completion_queue_transitions_child";
        const LOST_CLIENT_COMPLETION_CHILD_ENV: &str = "SOMA_CMDQ_LOST_CLIENT_COMPLETION_CHILD";
        const LOST_CLIENT_COMPLETION_CHILD_TEST: &str = concat!(
            "queue::queue_item_handle::tests::completion_behavior_tests::",
            "lost_client_late_completion_keeps_remaining_queue_order_child"
        );

        fn isolated_child_output(environment: &str, test: &str) -> process::Output {
            ChildTest::new(test)
                .sandboxed()
                .env(environment, "1")
                .output()
        }

        static DEFER_ENTRY: &str = "test-deferred";
        static LATE_DEFER_ENTRY: &str = "test-late-deferred";

        /// Test-only command outcomes use real futures and a source released by the background drain.
        async fn execute_async(cx: CmdCx) -> CommandResult {
            use soma_turn::completion;

            let label = cx
                .step(|ctx| {
                    BString::from(
                        ctx.command()
                            .args()
                            .string(0)
                            .unwrap(),
                    )
                })
                .await;
            let waits = matches!(
                label.as_slice(),
                b"test-deferred" | b"test-deferred-error" | b"test-late-deferred" | b"test-wait" | b"q-wait"
            );
            if !waits {
                return cx
                    .step(|ctx| {
                        let (list, index) = CommandQueues::new(ctx.command_borrow())
                            .item(ctx.item_id())
                            .command()
                            .unwrap();
                        execute_command(CommandId::WaitFor, &list.commands()[index], ctx)
                            .map(|_| ())
                            .map_err(CommandFailure::Reported)
                    })
                    .await;
            }

            let (release, receive) = completion::completion();
            let recorded = label.clone();
            cx.step(move |ctx| {
                match recorded.as_slice() {
                    b"test-late-deferred" => record(ctx.command_borrow(), "deferred-dispatched"),
                    b"test-wait" => record(ctx.command_borrow(), "wait"),
                    b"q-wait" => record(ctx.command_borrow(), "q-wait"),
                    _ => {}
                }

                ctx.command_borrow()
                    .command_state()
                    .tasks()
                    .spawn_detached(|_| {
                        Box::pin(async move {
                            release.complete(());
                            Ok(())
                        })
                    });
            })
            .await;

            if matches!(label.as_slice(), b"test-wait" | b"q-wait") {
                let _ = cx
                    .wait(receive)
                    .await;
            } else {
                let _ = receive.await;
            }

            if label == b"test-deferred-error" {
                return Err(CommandFailure::Reported(MuxError::PaneExited.into()));
            }

            Ok(())
        }

        fn count_followup(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            record(ctx.command_borrow(), "followup");
            Ok(QueueFlow::Normal)
        }

        fn count_pruned(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            record(ctx.command_borrow(), "pruned");
            Ok(QueueFlow::Normal)
        }

        fn count_survivor(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            record(ctx.command_borrow(), "survivor");
            Ok(QueueFlow::Normal)
        }

        fn test_client(core: &CommandFixture) -> ClientKey {
            register_test_client(core, b"")
        }

        /// Explicit release consumes exactly its extra pin, leaving the client's base owner intact.
        #[test]
        fn cleanup_releases_only_its_retained_client_pin() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::shared_core();
            test_client(&core);
            let clients = core.client_borrow();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let retained = clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap();
            assert_eq!(retained.client(), client);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));

            // When
            ClientView::new(clients, client).release_pin(retained);

            // Then
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
        }

        /// Given optional clients and several pins, when retained, then only the requested live client changes.
        #[test]
        fn retaining_multiple_pins_preserves_optional_clients() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::shared_core();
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
                ClientView::new(clients, pin.client()).release_pin(pin);
            }
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
        }

        /// Wholesale queue shutdown must not reach the independently owned client repository.
        #[test]
        fn shutdown_queue_store_does_not_release_other_repository_pins() {
            use soma_queue::queue_store;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::shared_core();
            let client = test_client(&core);
            let store = queue_store::QueueStore::new();
            let clients = core.client_borrow();
            let admission = soma_client::queue_admission::QueueAdmission::new(clients.clients(), &store);
            admission.append(Some(client), test_fixtures::empty_command(core.client_borrow()));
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

        fn assert_queue_empty(core: &CommandFixture, key: ClientKey) {
            assert!(
                core.client_borrow()
                    .queue()
                    .with_queue(QueueOwner::Client(key), |queue| queue
                        .items()
                        .is_empty())
            );
        }

        fn free_test_client(core: &CommandFixture, key: ClientKey) {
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
        fn release_test_client(core: &CommandFixture, key: ClientKey) {
            let clients = core.client_borrow();
            ClientView::new(clients, key).release();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            clients
                .queue()
                .remove_client_queue(key);
            let owner = clients
                .with_clients_mut(|clients| clients.remove_client(key))
                .expect("test client owner was not removed");
            drop(owner);
        }

        #[test]
        fn async_completion_exercises_real_queue_state_transitions() {
            run_isolated_child(DEFERRED_COMPLETION_CHILD_ENV, DEFERRED_COMPLETION_CHILD_TEST);
        }

        #[test]
        fn async_completion_queue_transitions_child() {
            use std::env;
            if env::var_os(DEFERRED_COMPLETION_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(
                    queues
                        .find_waiting(item_id)
                        .is_some()
                );
                assert_eq!(runs(core, "followup"), 0);
                assert_eq!(commands.with_item(item_id, |item| item.lifecycle()), ItemLifecycle::Waiting);
                assert!(commands.with_item(item_id, QueueItem::has_open_block));
                assert_eq!(pins(), 3, "the item owns its future without an extra completion pin");
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(runs(core, "followup"), 0);
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert!(queues.continue_woken(item_id, &mut driver.io_context()));
                assert!(
                    queues
                        .find_waiting(item_id)
                        .is_none()
                );
                assert_eq!(runs(core, "followup"), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let error_item = command_batch(core, &[&[&"test-deferred-error", &PRUNED_ENTRY]]);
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
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert!(queues.continue_woken(error_id, &mut driver.io_context()));
                assert_eq!(runs(core, "pruned"), 0);
                assert_eq!(runs(core, "survivor"), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let waiting = command_batch(core, &[&[&WAIT_ENTRY]]);
                let waiting_id = clients
                    .admission()
                    .append(Some(client), waiting);
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&FOLLOWUP_ENTRY]]));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(
                    queues
                        .find_waiting(waiting_id)
                        .is_some()
                );
                assert_eq!(runs(core, "wait"), 1);
                assert_eq!(runs(core, "followup"), 1);
                assert_eq!(commands.with_item(waiting_id, |item| item.lifecycle()), ItemLifecycle::Waiting);
                assert!(!commands.with_item(waiting_id, QueueItem::has_open_block));
                assert!(clients.with_clients_mut(|clients| clients.detach_client(client)));
                assert!(
                    queues
                        .find_waiting(waiting_id)
                        .is_none()
                );
                // A detached client's pinned queue can still drain; it never re-enters the live client order.
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                assert_eq!(runs(core, "wait"), 1);
                assert_eq!(runs(core, "followup"), 2);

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
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                assert!(
                    queues
                        .find_waiting(global_id)
                        .is_some()
                );
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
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
            use std::env;

            if env::var_os(LOST_CLIENT_COMPLETION_CHILD_ENV).is_none() {
                return;
            }
            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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

                assert_eq!(cmdq_next(command, Some(lost_client), &mut driver.io_context()), 1);
                assert!(clients.with_clients_mut(|clients| clients.detach_client(lost_client)));
                record(command, "client-lost");
                assert!(
                    queues
                        .find_waiting(pending_id)
                        .is_none()
                );
                assert_eq!(cmdq_next(command, Some(remaining_client), &mut driver.io_context()), 1);
                record(command, "completion-arrived");
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                assert!(queues.continue_woken(pending_id, &mut driver.io_context()));
                record(command, "completion-returned");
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
                ClientView::new(clients, lost_client).release();
                let lost_owner = clients.with_clients_mut(|clients| {
                    assert_eq!(clients.client_pins(lost_client), Some(0));
                    clients
                        .remove_client(lost_client)
                        .expect("lost test client owner was not removed")
                });
                drop(lost_owner);
                free_test_client(core, remaining_client);

                assert_eq!(
                    trace(command),
                    [
                        "deferred-dispatched",
                        "client-lost",
                        "other-before-completion",
                        "completion-arrived",
                        "lost-client-followup",
                        "completion-returned",
                        "other-after-completion",
                    ]
                );

                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const EXEC_RESULT_CHILD_ENV: &str = "SOMA_B5T3_CMDQ_EXEC_RESULT_CHILD";
        const EXEC_RESULT_CHILD_TEST: &str =
            "queue::queue_item_handle::tests::completion_behavior_tests::exec_results_steer_the_queue_child";

        static NORMAL_ENTRY: &str = "test-normal";
        static STOP_ENTRY: &str = "test-stop";
        static ERROR_ENTRY: &str = "test-error";
        static FOLLOWUP_ENTRY: &str = "test-followup";
        static PRUNED_ENTRY: &str = "test-pruned";
        static SURVIVOR_ENTRY: &str = "test-survivor";
        static WAIT_ENTRY: &str = "test-wait";

        fn late_recorded(core: &CommandFixture, label: &[u8]) -> QueueItemBatch {
            test_fixtures::catalogue_command(core.client_borrow(), &[b"wait-for", label], None)
        }

        /// Uses targetless catalogue commands while retaining the original queue outcomes.
        fn execute_command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            if id != CommandId::WaitFor {
                return mock::command(id, command, context);
            }
            let label: &[u8] = command
                .args()
                .string(0)
                .unwrap();
            match label {
                b"test-normal" => Ok(QueueFlow::Normal),
                b"test-stop" => Ok(QueueFlow::Stop),
                b"test-error" => Err(MuxError::PaneExited.into()),
                b"test-followup" => count_followup(command, context),
                b"test-pruned" => count_pruned(command, context),
                b"test-survivor" => count_survivor(command, context),
                b"test-typed-error" => typed_error(command, context),
                b"test-bound" => {
                    record(context.command_borrow(), "bound");
                    Ok(QueueFlow::Normal)
                }
                b"q-state-first" | b"q-state-second" => record_state(command, context),
                b"q-spawn" => spawn_nested(command, context),
                _ => record_command(command, context),
            }
        }

        /// Commands grouped by the production list operations, with hooks disabled.
        fn command_batch(core: &CommandFixture, groups: &[&[&&str]]) -> QueueItemBatch {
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
            use crate::test_fixtures;
            run_role(|| async {
                static OBSERVING: Executor = Executor::new(
                    |id, command, context| {
                        let label: Option<&[u8]> = command
                            .args()
                            .string(0)
                            .map(AsRef::as_ref);
                        let expected_pins = match label {
                            Some(b"first-gap") => 4,
                            Some(b"second-gap") => 3,
                            Some(b"tail") => 2,
                            _ => return execute_command(id, command, context),
                        };
                        let core = context.command_borrow();
                        let trace = trace(core);
                        assert_eq!(
                            trace
                                .iter()
                                .filter(|entry| *entry == "survivor")
                                .count(),
                            1
                        );
                        let client = context
                            .client_key()
                            .unwrap();
                        assert_eq!(
                            core.clients()
                                .with_clients(|clients| clients.client_pins(client)),
                            Some(expected_pins)
                        );
                        test_fixtures::record_trace(context.state(), str::from_utf8(label.unwrap()).unwrap());
                        Ok(QueueFlow::Normal)
                    },
                    mock::continuation,
                    mock::prompt_input,
                );
                let owner = Rc::new(CommandFixture::with_executor(&OBSERVING));
                owner
                    .mux_borrow()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@queue-trace", b"", false);
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = test_client(core);
                let mut driver = IoFixture::start(owner).unwrap();
                let clients = core.client_borrow();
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
                for (anchor, label) in
                    [(Some(first), "first-gap"), (Some(first_pruned), "second-gap"), (None, "tail")]
                {
                    let callback = test_fixtures::catalogue_command(
                        core.client_borrow(),
                        &[b"wait-for", label.as_bytes()],
                        Some(Rc::clone(&trace)),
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
                assert_eq!(test_fixtures::queue_trace(&trace), ["first-gap", "second-gap", "tail"]);
                assert_eq!((list_owner.strong_count(), state_owner.strong_count()), (0, 0));
                assert_eq!(runs(core, "pruned"), 0);
                assert_eq!(runs(core, "survivor"), 1);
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
            use std::env;

            use soma_client::exit_reply::ExitReply;

            if env::var_os(EXEC_RESULT_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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
                assert_eq!(runs(core, "followup"), 2);
                assert_eq!(runs(core, "pruned"), 0);
                assert_eq!(runs(core, "survivor"), 1);
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            ExitReply::Exit {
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
            "queue::queue_item_handle::tests::completion_behavior_tests::typed_failure_logged_child";

        static TYPED_ERROR_ENTRY: &str = "test-typed-error";

        fn typed_error(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let source = io::Error::from_raw_os_error(2);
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
            use std::fs;

            use soma_test_harness::child_run::{child_log, new_run_root, run_child};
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
                log.contains("cmdq_report: wait-for: fork error: No such file or directory\n"),
                "cmdq_report line: {log}"
            );
            fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn typed_failure_logged_child() {
            use std::env;

            use soma_config::options;

            if env::var_os(TYPED_ERROR_CHILD_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"typed-error");
            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let batch = command_batch(core, &[&[&TYPED_ERROR_ENTRY, &PRUNED_ENTRY]]);
                core.client_borrow()
                    .admission()
                    .append(None, batch);

                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(runs(core, "pruned"), 0, "the failure dropped the rest of its group");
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

        const REBIND_CHILD_ENV: &str = "SOMA_B5T2_CMDQ_REBIND_CHILD";
        const REBIND_CHILD_TEST: &str = "queue::queue_item_handle::tests::completion_behavior_tests::rebound_key_commands_run_while_queued_child";

        static BOUND_ENTRY: &str = "test-bound";

        /// A key's command list is shared between the binding and the items
        /// queued from it: rebinding the key while they wait must neither
        /// free the commands under them nor keep the list once they are done.
        #[test]
        fn rebound_key_commands_run_while_queued() {
            run_isolated_child(REBIND_CHILD_ENV, REBIND_CHILD_TEST);
        }

        #[test]
        fn rebound_key_commands_run_while_queued_child() {
            use std::env;
            use std::rc::Rc;

            use soma_client::client_view;
            use soma_config::key_bindings::key_table_ref::KeyTableRef;
            use soma_key::key::Key;
            use soma_language::cmd_list::CmdList;

            use crate::queue::queues::BindingPolicy;

            if env::var_os(REBIND_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).expect("failed to start cmdq test driver");
                let clients = core.client_borrow();
                {
                    let client = test_client(core);
                    let table = "cmdq-rebind";
                    let key = Key::from_char('q');

                    let list = command_list(core.command_borrow(), &[&[&BOUND_ENTRY]]);
                    let bound = Rc::downgrade(&list);
                    clients
                        .bindings()
                        .add(
                            core.format_borrow()
                                .characters(),
                            table.as_bytes(),
                            key,
                            None,
                            false,
                            Some(list),
                        );
                    let table_reference = KeyTableRef::lookup(clients.bindings(), table.as_bytes(), false)
                        .expect("bound table exists");
                    let binding = table_reference
                        .table()
                        .binding_cloned(key)
                        .expect("bound key exists");
                    // The binding admission key dispatch uses; the test client is not read-only.
                    CommandQueues::new(core.command_borrow()).queue_binding(
                        binding.command_list(),
                        None,
                        Some(client),
                        None,
                        None,
                        BindingPolicy::new(binding.repeat(), false),
                    );
                    drop(binding);
                    assert_eq!(bound.strong_count(), 2, "the binding and the queued item");

                    // Rebinding drops the old binding and its share of the list.
                    clients
                        .bindings()
                        .add(
                            core.format_borrow()
                                .characters(),
                            table.as_bytes(),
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
                    assert_eq!(runs(core, "bound"), 1);
                    assert_eq!(bound.strong_count(), 0, "the list went with its last item");

                    client_view::remove_key_table(clients, table.as_bytes());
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
            "queue::queue_item_handle::tests::completion_behavior_tests::queue_order_and_state_child";

        /// A queued item's name without its address, which changes between runs.
        fn item_label(command: CommandBorrow<'_>, item: QueueItemId) -> String {
            let name = command
                .clients()
                .queue()
                .with_item(item, |item| {
                    if let QueueItemKind::Command {
                        list,
                        index,
                    } = item.kind()
                    {
                        let command = &list.commands()[*index];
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

        static Q_B1: &str = "q-b1";
        static Q_B2: &str = "q-b2";
        static Q_OK1: &str = "q-ok1";
        static Q_FAIL: &str = "q-fail";
        static Q_OK2: &str = "q-ok2";
        static Q_OK3: &str = "q-ok3";
        static Q_STOP: &str = "q-stop";
        static Q_AFTER_STOP: &str = "q-after-stop";
        static Q_STATE_FIRST: &str = "q-state-first";
        static Q_STATE_SECOND: &str = "q-state-second";
        static Q_SPAWN: &str = "q-spawn";
        static Q_WAIT: &str = "q-wait";

        /// Records the command's name; `q-fail` and `q-stop` end as named.
        fn record_command(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let name = str::from_utf8(
                command
                    .args()
                    .string(0)
                    .unwrap(),
            )
            .unwrap();
            record(ctx.command_borrow(), name);
            match name {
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
            let name = str::from_utf8(
                command
                    .args()
                    .string(0)
                    .unwrap(),
            )
            .unwrap();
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
            let mut formats = format_tree::FormatTree::new_no_jobs(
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
                .with_item(ctx.item_id(), QueueItem::format_entries);
            for (key, value) in entries {
                formats.add_owned(&key, value);
            }
            let command = format_value(&mut formats, b"command");
            let shared = format_value(&mut formats, b"queue_shared");
            let expected_state = {
                let formats = ctx
                    .state()
                    .formats();
                str::from_utf8(&formats[b"expected-state".as_slice()])
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            };
            record(
                ctx.command_borrow(),
                format!(
                    "{name}: idx {:?} key {} flags {:#x} same-state {} command {command} shared {shared}",
                    current.index(),
                    String::from_utf8_lossy(&key),
                    ctx.flags()
                        .bits(),
                    ptr::from_ref(ctx.state()).addr() == expected_state,
                ),
            );
            current.import_target(ResolvedTarget {
                index: Some(7),
                ..current.snapshot()
            });
            ctx.set_current_target(current);
            Ok(QueueFlow::Normal)
        }

        fn format_value(formats: &mut format_tree::FormatTree<'_>, wanted: &[u8]) -> String {
            let mut found = String::from("-");
            formats.each(|key, value| {
                if key == wanted {
                    found = value.map_or_else(
                        || String::from("(null)"),
                        |value| {
                            str::from_utf8(value)
                                .expect("test format value is UTF-8")
                                .to_owned()
                        },
                    );
                }
            });
            found
        }

        /// Queues around itself while it runs: a command list after itself,
        /// a callback after that list's last item, one at the end of the
        /// queue and one straight after itself.
        fn spawn_nested(_command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            let command = ctx.command_borrow();
            record(command, "q-spawn");
            let clients = command.clients();
            let item = ctx.item_id();
            let client_key = CommandQueues::new(command)
                .item(item)
                .client_key();
            let owner = match client_key {
                Some(client) => QueueOwner::Client(client),
                None => QueueOwner::Global,
            };
            record(
                command,
                format!(
                    "running is self {}",
                    clients
                        .queue()
                        .running(owner)
                        == Some(item)
                ),
            );
            let list = command_list(command, &[&[&Q_B1, &Q_B2]]);
            let state = Rc::new(
                command
                    .mux()
                    .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
            );
            let last = clients
                .admission()
                .insert_after(item, cmdq_get_command(list, Some(state)));
            record(command, format!("insert_after returned {}", item_label(command, last)));
            clients
                .admission()
                .insert_after(last, recorded(command, "q-d"));
            let appended = clients
                .admission()
                .append(client_key, recorded(command, "q-c"));
            record(command, format!("append returned {}", item_label(command, appended)));
            clients
                .admission()
                .insert_after(item, recorded(command, "q-e"));
            Ok(QueueFlow::Normal)
        }

        fn recorded(command: CommandBorrow<'_>, label: &str) -> QueueItemBatch {
            test_fixtures::catalogue_command(command.clients(), &[b"wait-for", label.as_bytes()], None)
        }

        /// A shared list with one group per slice.
        fn command_list(command: CommandBorrow<'_>, groups: &[&[&&str]]) -> Rc<CmdList> {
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
                    let mut words = [ArgValue::from("wait-for"), ArgValue::from(*entry)];
                    registration::append_parsed(&mut list, &mut words, None, 0, Default::default()).unwrap();
                }
            }
            Rc::new(list)
        }

        fn queue_list(
            core: &CommandFixture,
            client: Option<ClientKey>,
            groups: &[&[&&str]],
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
            use std::env;

            use soma_key::key::Key;

            if env::var_os(QUEUE_ORDER_CHILD_ENV).is_none() {
                return;
            }

            let log = run_role(|| async {
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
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
                let next = |client: Option<ClientKey>, driver: &mut IoFixture| {
                    let ran = cmdq_next(command, client, &mut driver.io_context());
                    record(command, format!("next -> {ran}"));
                };

                // Nested insertion around the running item.
                clients
                    .admission()
                    .append(Some(client), command_batch(core, &[&[&Q_SPAWN]]));
                let appended = clients
                    .admission()
                    .append(Some(client), recorded(command, "q-x"));
                record(command, format!("append returned {}", item_label(command, appended)));
                next(Some(client), &mut driver);

                // A failure drops the rest of its group only.
                queue_list(core, Some(client), &[&[&Q_OK1, &Q_FAIL, &Q_OK2], &[&Q_OK3]], no_hooks());
                next(Some(client), &mut driver);

                // A waiting item holds the queue until it is continued.
                let waiting = command_batch(core, &[&[&Q_WAIT]]);
                clients
                    .admission()
                    .append(Some(client), waiting);
                clients
                    .admission()
                    .append(Some(client), recorded(command, "q-after-wait"));
                next(Some(client), &mut driver);
                record(
                    command,
                    format!(
                        "running while waiting {}",
                        clients
                            .queue()
                            .running(QueueOwner::Client(client))
                            .is_some()
                    ),
                );
                next(Some(client), &mut driver);
                assert_eq!(run_background(command, &mut driver.io_context()), 1);
                next(Some(client), &mut driver);

                // Stop lets the queue go on.
                queue_list(core, Some(client), &[&[&Q_STOP, &Q_AFTER_STOP]], no_hooks());
                next(Some(client), &mut driver);

                // One state for every item of a list, outliving the queueing scope.
                let event = KeyEvent {
                    key: Key::from_char('x'),
                    ..KeyEvent::default()
                };
                let state = Rc::new(
                    core.mux_borrow()
                        .with_registry(|_registry| {
                            QueueState::new(None, Some(&event), QueueStateFlags::NO_HOOKS)
                        }),
                );
                state.add_format(b"queue_shared", |value| value.bytes(b"yes"));
                state.add_format(b"expected-state", |value| write!(value, "{}", Rc::as_ptr(&state).addr()));
                queue_list(core, Some(client), &[&[&Q_STATE_FIRST], &[&Q_STATE_SECOND]], state);
                next(Some(client), &mut driver);

                // Each client, and the global queue, runs on its own.
                clients
                    .admission()
                    .append(Some(other), recorded(command, "q-other"));
                clients
                    .admission()
                    .append(Some(client), recorded(command, "q-mine"));
                clients
                    .admission()
                    .append(None, recorded(command, "q-global"));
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
                record(command, format!("references {client_pins} {other_pins}"));
                next(Some(other), &mut driver);
                next(Some(client), &mut driver);
                next(None, &mut driver);
                let (client_pins, other_pins) = pins();
                record(command, format!("references {client_pins} {other_pins}"));
                free_test_client(core, other);
                free_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
                trace(command)
            })
            .expect("failed to create cmdq test runtime");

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
                "next -> 1",
                "running while waiting false",
                "next -> 0",
                "q-after-wait",
                "next -> 2",
                "q-stop",
                "q-after-stop",
                "next -> 2",
                "q-state-first: idx None key x flags 0x4 same-state true command wait-for shared yes",
                "q-state-second: idx Some(7) key x flags 0x4 same-state true command wait-for shared yes",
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
        const PENDING_FREE_CHILD_TEST: &str = "queue::queue_item_handle::tests::completion_behavior_tests::freeing_a_queue_with_pending_items_child";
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
            use std::env;
            if env::var_os(PENDING_FREE_CHILD_ENV).is_none() {
                return;
            }
            let core = test_core();
            let client = test_client(&core);
            core.client_borrow()
                .admission()
                .append(Some(client), recorded(core.command_borrow(), "q-pending"));
            core.client_borrow()
                .queue()
                .remove_client_queue(client);
            println!("{PENDING_FREE_SURVIVED}");
        }
    }

    mod insert_hook_tests {
        use std::cell::Cell;

        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;

        use super::super::*;
        use crate::test_fixtures;
        use crate::test_fixtures::{CommandFixture, mock};

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            capture_name,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        /// Captures notifications at the same recipient positions without retaining closures.
        fn hook_core() -> Rc<CommandFixture> {
            Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &SINKS))
        }

        fn hook_item(core: &CommandFixture, flags: QueueStateFlags) -> QueueItemId {
            // The hook only reads the arguments; any real entry will do.
            let list = test_fixtures::catalogue_list(core.client_borrow(), &[b"new-session"]);
            let state = Rc::new(
                core.mux_borrow()
                    .with_registry(|_registry| QueueState::new(None, None, flags)),
            );
            let item = cmdq_get_command(list, Some(state));
            core.client_borrow()
                .admission()
                .append(None, item)
        }

        fn free_hook_item(core: &CommandFixture, item: QueueItemId) {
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

        /// Preserves raw notification names in the fixture's user-option store.
        fn capture_name(server: ServerBorrow<'_>, notification: &Notification) {
            let options = server
                .formats()
                .options(OptionOwner::Global);
            let mut captured = options.with_entry(b"@hook-names", |entry| {
                entry
                    .map(|entry| {
                        entry
                            .required_string(b"@hook-names")
                            .to_vec()
                    })
                    .unwrap_or_default()
            });
            captured.extend_from_slice(notification.name());
            captured.push(b'\n');
            server
                .mux()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@hook-names", &captured, false);
        }

        /// Decodes only the test recorder's separators, leaving name bytes unchanged.
        fn captured_names(core: &CommandFixture) -> Vec<Vec<u8>> {
            let bytes = core
                .options(OptionOwner::Global)
                .string(b"@hook-names");
            bytes
                .strip_suffix(b"\n")
                .unwrap()
                .split(|byte| *byte == b'\n')
                .map(<[u8]>::to_vec)
                .collect()
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            use crate::test_fixtures;
            let core = test_fixtures::test_core();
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
            let core = hook_core();
            let events = core.events_borrow();
            let item = hook_item(&core, QueueStateFlags::empty());
            let raw = Events::new(events.dispatch()).add_sink(b"cmdq-hook-\xff", SinkKind::HookEvent);
            let dynamic = Events::new(events.dispatch()).add_sink(b"after-new-session", SinkKind::HookEvent);
            let truncated = Events::new(events.dispatch()).add_sink(b"visible", SinkKind::HookEvent);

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
                captured_names(&core),
                vec![b"cmdq-hook-\xff".to_vec(), b"after-new-session".to_vec(), b"visible".to_vec(),],
            );
        }

        /// Given a long hook name, when fired, then its matching sink receives the complete name.
        #[test]
        fn long_hook_names_reach_their_matching_sink() {
            // Given
            let core = hook_core();
            let text = vec![b'x'; 6193];
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(&text, SinkKind::HookEvent);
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
            assert_eq!(captured_names(&core), [text], "the long hook name did not reach its sink");
        }
    }

    mod print_paths {
        //! Isolate logging to observe composed and copied messages at the print sink.

        use std::path::{Path, PathBuf};
        use std::process::Output;
        use std::time::Duration;
        use std::{fs, process};

        use soma_log::logger::{log_add_level, log_open};
        use soma_queue::queue_owner::QueueOwner;
        use soma_test_harness::child_test;
        use soma_test_harness::child_test::ChildTest;

        use crate::queue::queues::CommandQueues;

        const MESSAGE_SIZE: usize = 6151;

        /// Leading text of every payload, so the log line the sink would have produced
        /// is recognisable.
        const MARKER: &str = "print-path-marker";

        const CHILD_ENV: &str = "SOMA_CMDQ_PRINT_CHILD";
        const COMPOSED_CHILD: &str = "queue::queue_item_handle::tests::print_paths::composed_message_child";
        const COPIED_CHILD: &str = "queue::queue_item_handle::tests::print_paths::copied_message_child";

        /// Given long composed and copied messages, when printed, then both reach the sink.
        #[test]
        fn both_print_paths_reach_the_sink() {
            use std::fs;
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

                fs::remove_dir_all(&run_root).expect("failed to clean control print failure directory");
            }
        }

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("print-paths-{case}-{}", process::id()));
            fs::create_dir_all(&run_root).expect("failed to create print failure test directory");
            run_root
        }

        fn run_child(run_root: &Path, child_test: &str) -> Output {
            let child = ChildTest::new(child_test)
                .env(CHILD_ENV, "1")
                .env("LC_ALL", "C")
                .current_dir(run_root);
            child
                .timeout(Duration::from_secs(5))
                .output()
        }

        /// The child's log, or an empty string when the run produced none.
        fn child_log(run_root: &Path) -> String {
            fs::read_dir(run_root)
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
                .map(|path| fs::read_to_string(path).expect("failed to read print failure log"))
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
            use std::env;

            use crate::test_fixtures;
            if env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            let message = payload(MESSAGE_SIZE);
            // A global queue item has no client, which keeps the case to the print path.
            let core = test_fixtures::test_core();
            let commands = core
                .client_borrow()
                .queue();
            let batch = test_fixtures::empty_command(core.client_borrow());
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
            use std::env;

            use soma_server::client_print;

            use crate::test_fixtures;
            if env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // A null client keeps the case to the copy itself.
            let message = payload(MESSAGE_SIZE - 1);
            let core = test_fixtures::CommandFixture::new();
            client_print::print_client(core.server_borrow(), None, true, &message);
        }
    }
}
