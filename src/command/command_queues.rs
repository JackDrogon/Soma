use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::file::FileOutput;
use crate::app::log::LogBytes;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::{ClientFlags, ClientView};
use crate::command::cmd::{CmdFlow, CmdList, CmdResult, Command};
use crate::config::cfg::ConfigState;
use crate::config::key_string::Key;
use crate::mux::model::ClientKey;
use crate::platform::account;
use crate::platform::bytes::{ByteWriter, build_bytes, build_c_string, c_string_bytes};
use crate::ui::status::status_message_plain;
use bstr::BString;
use rustix::process::{Uid, getuid};
use std::ffi::CString;
use std::rc::Rc;

use super::cmd_queue::{
    QueueItem, QueueItemBatch, QueueItemHandle, QueueItemId, QueueOwner, QueueState, cmdq_get_command,
    cmdq_name, cmdq_next,
};

/// Queue orchestration over a role root, with storage borrows released before command effects.
#[derive(Clone, Copy)]
pub(crate) struct CommandQueues<'a> {
    core: &'a CoreState,
}

impl<'a> CommandQueues<'a> {
    /// Borrows the root without retaining a command-state or registry guard.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Binds a queue item's identity to the root that owns it.
    pub(crate) fn item(&self, id: QueueItemId) -> QueueItemHandle<'a> {
        QueueItemHandle {
            core: self.core,
            id,
        }
    }

    /// Finds an item only while current in the global or a live client's queue.
    pub(crate) fn find_waiting(&self, id: QueueItemId) -> Option<QueueItemHandle<'a>> {
        let item = self.item(id);
        item.is_current()
            .then_some(item)
    }

    /// Reports an error without attributing it to an item or source command.
    pub(crate) fn report_queue_error(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.report_error(None, None, build)
    }

    /// Takes the client pins owned by queued or deferred work.
    pub(super) fn retain_client(&self, client: Option<ClientKey>, count: usize) {
        let Some(client) = client else { return };
        self.core
            .with_registry_mut(|registry| {
                for _ in 0..count {
                    registry
                        .pin_client(client)
                        .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
                }
            });
    }

    /// Builds an error before choosing its source, direct-output or status-line sink.
    pub(super) fn report_error(
        &self,
        client: Option<ClientKey>,
        command: Option<&Command>,
        build: impl FnOnce(&mut ByteWriter),
    ) {
        let core = self.core;
        let message = build_c_string(build);
        let text = message.as_bytes();
        crate::log_debug!("cmdq_error: {}", LogBytes(text));
        let direct_output = core.with_registry(|registry| {
            let key = client?;
            let client = registry.client(key)?;
            Some(
                registry
                    .client_session(key)
                    .is_none()
                    || client
                        .flags()
                        .intersects(ClientFlags::CONTROL),
            )
        });
        let (Some(client), Some(direct_output)) = (client, direct_output) else {
            self.record_source_error(command, text);
            return;
        };
        if direct_output {
            self.write_client_error(client, text);
            return;
        }
        // Empty messages capitalise their own terminator and remain empty, as in C.
        let message = message.as_bytes_with_nul();
        status_message_plain(core, Some(client), |line| {
            line.narrow_char(i32::from(message[0].to_ascii_uppercase()));
            line.bytes(c_string_bytes(&message[1..]));
        });
    }

    /// Source errors remain config causes until startup ends, then become server messages.
    fn record_source_error(&self, command: Option<&Command>, text: &[u8]) {
        let core = self.core;
        let write_source = |message: &mut ByteWriter| {
            if let Some(file) = command.and_then(Command::file) {
                message.bytes(file);
                write!(message, ":{}: ", command.map_or(0, Command::line));
            }
            message.bytes(text);
        };
        if !core.with_config_state(ConfigState::is_finished) {
            core.with_config_state(|state| state.push_cause(build_bytes(write_source)));
            return;
        }
        ServerActions::new(core).add_message(|message| {
            message.bytes(b"message: ");
            write_source(message);
        });
    }

    /// Direct errors log the original bytes, sanitize for the client and set its failure status.
    fn write_client_error(&self, client_key: ClientKey, text: &[u8]) {
        let core = self.core;
        let (name, flags, can_print) = core.with_registry(|registry| {
            let client = registry
                .client(client_key)
                .expect("queue-retained client is live");
            (BString::from(client.name()), client.flags(), client.can_print_file())
        });
        ServerActions::new(core).add_message(|message| {
            message.bytes(&name);
            message.bytes(b" message: ");
            message.bytes(text);
        });
        // A client that never announced UTF-8 support gets a sanitized copy.
        let sanitized = (!flags.intersects(ClientFlags::UTF8)).then(|| {
            core.utf8()
                .sanitize(text)
        });
        let text = match sanitized.as_ref() {
            Some(sanitized) => sanitized.as_slice(),
            None => text,
        };
        if flags.intersects(ClientFlags::CONTROL) {
            core.control_clients()
                .context(client_key)
                .write_fmt(|line| line.bytes(text));
        } else if can_print {
            let message = build_bytes(|message| {
                message.bytes(text);
                message.bytes(b"\n");
            });
            core.client_files()
                .print_file_bytes(client_key, FileOutput::Stderr, c_string_bytes(&message));
        }
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .expect("queue-retained client is live")
                .set_exit_status(1);
        });
    }

    /// Records the command and its invoking client, including an attached client's triggering key.
    pub(super) fn record_command(&self, client: Option<ClientKey>, command: &Command, key: Key) {
        let core = self.core;
        let printed = command.print(core.utf8());
        let client = core.with_registry(|registry| {
            let client = registry.client(client?)?;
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
            ServerActions::new(core).add_message(|message| {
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
            let key = key.name(core.utf8(), false);
            ServerActions::new(core).add_message(|message| {
                message.bytes(&name);
                message.bytes(user.as_bytes());
                message.bytes(b" key ");
                message.bytes(&key);
                message.bytes(b": ");
                message.bytes(&printed);
            });
        } else {
            ServerActions::new(core).add_message(|message| {
                message.bytes(&name);
                message.bytes(user.as_bytes());
                message.bytes(b" command: ");
                message.bytes(&printed);
            });
        }
    }

    /// Appends a batch to the named client's queue, or to the global queue for `None`.
    pub(crate) fn append(&self, client: Option<ClientKey>, batch: QueueItemBatch) -> QueueItemId {
        let core = self.core;
        let (owner, queue_name) = core.with_registry(|registry| {
            let client = client.map(|key| {
                registry
                    .client(key)
                    .expect("queued client is registered")
            });
            (QueueOwner::for_client(client), cmdq_name(client))
        });
        let items = batch.0;
        self.retain_client(client, items.len());
        let commands = core.command_state();
        let mut last = None;
        for mut owned in items {
            let (id, name) = owned.attach_queue(core, client, owner);
            commands.insert_item(owned);
            commands.with_queue(owner, |queue| queue.append(id));
            crate::log_debug!("cmdq_append {}: {}", LogBytes(&queue_name), LogBytes(name.as_slice()));
            last = Some(id);
        }
        last.expect("queue item batch is empty")
    }

    /// Parses command text as one group and appends its commands, run with `state`, to the named client's
    /// queue; nothing is queued when the text does not parse.
    pub(crate) fn parse_and_append(
        &self,
        text: &[u8],
        client: Option<ClientKey>,
        state: Rc<QueueState>,
    ) -> crate::error::Result<()> {
        let list = CmdList::parse(self.core, text, None)?;
        self.append(client, cmdq_get_command(list, Some(state)));
        Ok(())
    }

    /// Inserts a batch after `after` without reversing its items; returns its last item.
    pub(crate) fn insert_after(&self, after: QueueItemId, batch: QueueItemBatch) -> QueueItemId {
        let core = self.core;
        let commands = core.command_state();
        let (item_client, owner, mut after_name) = commands.with_item(after, QueueItem::insertion_anchor);
        let client = match owner {
            QueueOwner::Global => None,
            QueueOwner::Client(client) => Some(client),
        };
        let items = batch.0;
        self.retain_client(client, items.len());
        let queue_name = core.with_registry(|registry| cmdq_name(client.and_then(|key| registry.client(key))));
        let position = commands.with_queue(owner, |queue| queue.position(after));
        let mut last = after;
        for (offset, mut owned) in items
            .into_iter()
            .enumerate()
        {
            let (id, name) = owned.attach_queue(core, item_client, owner);
            commands.insert_item(owned);
            let position = position + offset + 1;
            commands.with_queue(owner, |queue| queue.insert(position, id));
            crate::log_debug!(
                "cmdq_insert_after {}: {} after {}",
                LogBytes(&queue_name),
                LogBytes(name.as_slice()),
                LogBytes(after_name.as_slice()),
            );
            last = id;
            after_name = name;
        }
        last
    }

    /// Releases a waiting item; other lifecycle states remain unchanged.
    pub(crate) fn continue_item(&self, id: QueueItemId) {
        self.core
            .command_state()
            .with_item_mut(id, QueueItem::continue_item);
    }

    /// Retains a dispatched command's client until its deferred completion arrives.
    pub(crate) fn defer_completion(&self, id: QueueItemId) -> bool {
        let core = self.core;
        let commands = core.command_state();
        let Some((owner, client)) = commands.with_item(id, QueueItem::deferred_queue) else {
            return false;
        };
        if !commands.with_queue(owner, |queue| queue.current() == Some(id)) {
            return false;
        }
        self.retain_client(client, 1);
        commands.with_item_mut(id, |item| item.defer_completion(core));
        true
    }

    /// Finishes deferred effects and drains the item's queue, including a lost client's retained queue.
    pub(crate) fn complete_pending(&self, item: QueueItemId, result: CmdResult, io: &mut IoContext<'_>) -> bool {
        if matches!(result, Ok(CmdFlow::Wait)) {
            return false;
        }
        let core = self.core;
        let commands = core.command_state();
        let Some((completion, queue_client)) = commands.with_item_mut(item, QueueItem::take_deferred_completion)
        else {
            return false;
        };
        // Keep the queue's client alive until draining ends, even when it has detached.
        self.retain_client(queue_client, 1);
        self.item(item)
            .finish_command(&result, completion.client(), false);
        if result.is_err() {
            drop(commands.remove_group(item));
        }
        drop(completion);
        self.continue_item(item);
        cmdq_next(queue_client, io);
        io.request_core_turn();
        if let Some(client) = queue_client {
            ClientView::new(io.core(), client).release();
        }
        true
    }

    /// The item a client's queue is running, or none while idle or waiting.
    pub(crate) fn running(&self, client: Option<ClientKey>) -> Option<QueueItemId> {
        let owner = match client {
            Some(client) => QueueOwner::Client(client),
            None => QueueOwner::Global,
        };
        let core = self.core;
        let commands = core.command_state();
        let current = commands.with_queue(owner, |queue| queue.current())?;
        (!commands.with_item(current, QueueItem::is_waiting)).then_some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod source_errors {
        use super::*;

        /// Given a source command, when a clientless error is reported, then its position and raw bytes survive.
        #[test]
        fn source_position_and_nul_cut_are_preserved() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
                let core = root.as_ref();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                let command = Command::new(
                    &crate::command::cmd_display_message::CMD_DISPLAY_MESSAGE_ENTRY,
                    Default::default(),
                    Some(Rc::from(b"source-\xff.conf".as_slice())),
                    17,
                    Default::default(),
                );

                // When
                CommandQueues::new(core)
                    .report_error(None, Some(&command), |message| message.bytes(b"bad-\xfe\0hidden"));

                // Then
                let messages = ServerActions::new(core).messages_newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: source-\xff.conf:17: bad-\xfe"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod current_item {
        use super::*;

        /// Given an empty root queue, when queried, then neither an unknown item nor a running item is found.
        #[test]
        fn empty_queues_have_no_current_item() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let queues = CommandQueues::new(&core);

            // When / Then
            assert!(
                queues
                    .find_waiting(crate::command::cmd_queue::test_support::completed_item())
                    .is_none(),
                "unknown item was found"
            );
            assert_eq!(queues.running(None), None, "empty global queue has no running item");
        }
    }
}
