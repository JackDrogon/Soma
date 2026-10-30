use crate::client::ClientView;
use crate::client::client_state::ClientState;
use crate::client::file::{ClientFileEvent, ClientFiles};
use crate::command::CommandBorrow;
use crate::command::file_operations::FileOperation;
use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::format_single_from_target;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Error};
use crate::kernel::model_key::ClientPin;
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::language::Command;
use crate::tty::TtyOutputCommand;
use bstr::{BStr, BString};
use std::io;

/// Captured file-read completion state; only the optional selection client is pinned separately.
pub(crate) struct LoadBufferCompletion {
    client: Option<ClientPin>,
    item: QueueItemId,
    name: Option<BString>,
}

/// Applies load-buffer's terminal file event at the original completion point.
pub(crate) fn on_file_load(
    command: CommandBorrow<'_>,
    completion: &mut LoadBufferCompletion,
    event: ClientFileEvent<'_>,
) -> usize {
    let ClientFileEvent::Done {
        path,
        result,
    } = event
    else {
        return 0;
    };
    let clients = command.clients();
    completion.complete(clients.clients(), command, path, result)
}

impl LoadBufferCompletion {
    /// Finishes a client-file read: reports I/O or buffer errors and resumes the waiting queue item.
    /// Nonempty successful reads replace the buffer and may publish a selection to the pinned client.
    /// Effects run outside file/client borrows: store/report, publish, release the pin, then continue.
    /// # Panics
    /// The waiting item and optional pinned client must remain registered with no conflicting borrows.
    fn complete(
        &mut self,
        clients: &ClientState,
        command: CommandBorrow<'_>,
        path: &BStr,
        result: io::Result<&[u8]>,
    ) -> usize {
        let item = self.item;
        if let Err(source) = result {
            let error = Error::from(ClientError::FileIo {
                path: BString::from(path),
                source,
            });
            CommandQueues::new(command)
                .item(item)
                .report(&error);
        } else if let Ok(buffer) = result
            && !buffer.is_empty()
        {
            let name = self
                .name
                .as_ref()
                .map(BString::as_ref);
            if let Err(error) = command
                .server()
                .buffer_use_case()
                .set(buffer.to_vec(), name)
            {
                CommandQueues::new(command)
                    .item(item)
                    .report(&error);
            } else if let Some(pin) = &self.client {
                let client = pin.client();
                clients.assert_registry_unborrowed();
                let attached = {
                    let registry = clients
                        .registry()
                        .borrow();
                    let client = registry
                        .client(client)
                        .expect("selection client is pinned");
                    client
                        .session_key()
                        .is_some()
                        && !client
                            .flags()
                            .contains(ClientFlags::DEAD)
                };
                if attached {
                    command
                        .clients()
                        .output()
                        .send(client, TtyOutputCommand::Selection(b"", buffer));
                }
            }
        }
        if let Some(pin) = self
            .client
            .take()
        {
            ClientView::new(command.clients(), pin.client()).release_pin(pin);
        }
        command
            .clients()
            .queue()
            .continue_item(item);
        0
    }
}

pub(crate) const CMD_LOAD_BUFFER_EXEC: CmdExec = cmd_load_buffer_exec;
/// Executes `load-buffer`, port of `cmd_load_buffer_exec()` in `cmd-load-buffer.c`.
/// Expands the path, reads asynchronously into `-b`, and with `-w` pins the `-t` client for selection
/// output. Returns `Wait`; the file completion reports errors and continues the queue.
fn cmd_load_buffer_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let buffer_name = arguments
        .get(b'b')
        .map(BString::from);
    let callback_client = if arguments.flag_count(b'w') != 0 {
        ctx.target_client_key()
    } else {
        None
    };
    let callback_client = callback_client.map(|client| {
        command_pack
            .clients()
            .with_clients_mut(|clients| clients.retain(client))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin selection client"))
    });
    let path_format = arguments
        .string(0)
        .expect("load-buffer requires a path");
    let item = ctx.item_id();
    let completion = LoadBufferCompletion {
        client: callback_client,
        item,
        name: buffer_name,
    };
    let path = format_single_from_target(command_pack.formats(), item, path_format);
    let operation = FileOperation::LoadBuffer {
        completion,
    };
    let admission = ClientFiles::new(command_pack.clients()).read(ctx.client_key(), &path, true);
    operation.admit(command_pack, ctx.client_key(), admission);
    Ok(QueueFlow::Wait)
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::command::table::CmdExec;
    use crate::command::test_support::{queue_trace, record_trace, synthetic_command};
    use crate::language::CommandSpec;

    static TAIL: CommandSpec = CommandSpec {
        name: "test-load-tail",
        ..crate::command::test_support::WAIT_ENTRY
    };
    pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&TAIL, |_, context| {
        let client = context
            .key_event()
            .client
            .unwrap();
        assert_eq!(
            context
                .command_borrow()
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(1)
        );
        record_trace(context.state(), "continue");
        Ok(crate::kernel::queue_item::QueueFlow::Normal)
    })];
    mod load_buffer_completion {
        use super::super::{BStr, BString, LoadBufferCompletion, io};

        mod completion {
            use super::super::{TAIL, queue_trace, record_trace, synthetic_command};
            use super::*;
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::drain_global_queue;
            use crate::command::test_support::finish_loading;

            #[test]
            fn selection_client_pin_is_released_for_empty_and_failed_reads() {
                crate::command::test_support::run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    crate::command::test_support::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let clients = core.client_borrow();
                    let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let client =
                        crate::command::test_support::root::clients::register_test_client(core, b"selection");
                    for failed in [false, true] {
                        let item = clients
                            .admission()
                            .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                        let pin = clients
                            .with_clients_mut(|clients| clients.retain(client))
                            .unwrap();
                        let mut completion = LoadBufferCompletion {
                            client: Some(pin),
                            item,
                            name: None,
                        };
                        let result = if failed {
                            Err(io::Error::from(rustix::io::Errno::NOENT))
                        } else {
                            Ok(b"".as_slice())
                        };
                        completion.complete(
                            clients.clients(),
                            core.command_borrow(),
                            BStr::new(b"empty"),
                            result,
                        );
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given a failed read with a raw-byte path, when completed, then the error is recorded and no buffer appears.
            #[test]
            fn failed_reads_keep_path() {
                crate::command::test_support::run_role(|| async {
                    // Given
                    let core = crate::command::test_support::test_core();
                    let root = core.shared_state();
                    let mut driver = crate::command::test_support::IoFixture::start(core).unwrap();
                    let core = root.as_ref();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(None, crate::command::test_support::empty_command(core.client_borrow()));
                    let mut completion = LoadBufferCompletion {
                        client: None,
                        item,
                        name: Some(BString::from(b"failed")),
                    };

                    // When
                    assert_eq!(
                        completion.complete(
                            core.client_borrow()
                                .clients(),
                            core.command_borrow(),
                            BStr::new(b"file-\xfe"),
                            Err(io::Error::from(rustix::io::Errno::NOENT))
                        ),
                        0
                    );

                    // Then
                    let formats = core.format_borrow();
                    assert!(
                        formats
                            .buffers()
                            .get(b"failed")
                            .is_none(),
                        "failed read created a buffer"
                    );
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        b"message: No such file or directory: file-\xfe"
                    );
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given an empty or raw-byte file, when reading completes, then only nonempty data creates a buffer.
            #[test]
            fn empty_files_skip_raw_bytes_survive() {
                // Given
                let core = crate::command::test_support::test_core();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core.client_borrow()));

                // When / Then
                let mut completion = LoadBufferCompletion {
                    client: None,
                    item,
                    name: Some(BString::from(b"raw")),
                };
                for bytes in [b"".as_slice(), b"value-\xff"] {
                    assert_eq!(
                        completion.complete(
                            core.client_borrow()
                                .clients(),
                            core.command_borrow(),
                            BStr::new(b"file-\xfe"),
                            Ok(bytes)
                        ),
                        0
                    );
                    let buffer = core
                        .format_borrow()
                        .buffers()
                        .get(b"raw");
                    if bytes.is_empty() {
                        assert!(buffer.is_none(), "empty file created a buffer");
                    } else {
                        assert_eq!(
                            buffer
                                .unwrap()
                                .data(),
                            bytes,
                            "file bytes changed"
                        );
                    }
                }
                drain_global_queue(core);
            }

            #[test]
            fn clients_that_die_or_detach_during_set_do_not_publish() {
                use crate::events::Events;
                use crate::kernel::client_flags::ClientFlags;
                use crate::server::test_support::probe;
                use std::rc::Rc;

                crate::command::test_support::run_role(|| async {
                    let owner = crate::command::test_support::test_core();
                    crate::command::test_support::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let session = crate::command::test_support::root::clients::session(core, b"selection");
                    let clients = core.client_borrow();
                    for detach in [false, true] {
                        let client =
                            crate::command::test_support::root::clients::register_test_client_with_session(
                                core,
                                b"selection",
                                session,
                            );
                        let pin = clients.with_clients_mut(|clients| {
                            let pin = clients
                                .retain(client)
                                .unwrap();
                            // Any selection dispatch would require the deliberately absent terminal description.
                            let client = clients
                                .client_mut(client)
                                .unwrap();
                            client
                                .tty_mut()
                                .insert_flags(crate::tty::TtyFlags::STARTED);
                            pin
                        });
                        let item = clients
                            .admission()
                            .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                        let event = crate::kernel::key_event::KeyEvent {
                            client: Some(client),
                            ..Default::default()
                        };
                        let events = Rc::new(crate::queue::QueueState::new(
                            None,
                            Some(&event),
                            crate::queue::QueueStateFlags::empty(),
                        ));
                        clients
                            .admission()
                            .append(
                                None,
                                synthetic_command(core.client_borrow(), &TAIL, &[], Some(Rc::clone(&events))),
                            );
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                        let sink = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(
                            b"paste-buffer-changed",
                            probe::sink({
                                let events = Rc::clone(&events);
                                move |context| {
                                    let server = context.server();
                                    let formats = server.formats();
                                    let clients = server.clients();
                                    let buffer = formats
                                        .buffers()
                                        .get(b"selection");
                                    assert_eq!(
                                        buffer
                                            .unwrap()
                                            .data(),
                                        b"value"
                                    );
                                    assert_eq!(
                                        clients.with_clients(|clients| clients.client_pins(client)),
                                        Some(2)
                                    );
                                    assert_eq!(
                                        clients
                                            .queue()
                                            .running(crate::queue::QueueOwner::Global),
                                        None
                                    );
                                    record_trace(&events, "set");
                                    clients.with_clients_mut(|clients| {
                                        let client = clients
                                            .client_mut(client)
                                            .unwrap();
                                        if detach {
                                            client.set_session(None);
                                        } else {
                                            client.apply_flags(ClientFlags::DEAD, ClientFlags::empty());
                                        }
                                    });
                                }
                            }),
                        );
                        let mut completion = LoadBufferCompletion {
                            client: Some(pin),
                            item,
                            name: Some(BString::from(b"selection")),
                        };
                        assert_eq!(
                            completion.complete(
                                clients.clients(),
                                core.command_borrow(),
                                BStr::new(b"file"),
                                Ok(b"value")
                            ),
                            0
                        );
                        assert_eq!(queue_trace(&events), ["set"]);
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        assert_eq!(
                            clients
                                .queue()
                                .running(crate::queue::QueueOwner::Global),
                            Some(item)
                        );
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                        assert_eq!(queue_trace(&events), ["set", "continue"]);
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
    }
}
