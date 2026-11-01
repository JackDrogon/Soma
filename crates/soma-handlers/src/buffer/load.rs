use std::io;

use bstr::{BStr, BString};
use soma_client::client_state::ClientState;
use soma_client::client_view::ClientView;
use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::ClientFiles;
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::file_operation::{FileOperation, LoadBufferCompletion};
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_format::expander::format_single_from_target;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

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
    complete_load(completion, clients.clients(), command, path, result)
}

/// Finishes a client-file read: reports I/O or buffer errors and resumes the waiting queue item.
/// Nonempty successful reads replace the buffer and may publish a selection to the pinned client.
/// Effects run outside file/client borrows: store/report, publish, release the pin, then continue.
/// # Panics
/// The waiting item and optional pinned client must remain registered with no conflicting borrows.
fn complete_load(
    completion: &mut LoadBufferCompletion,
    clients: &ClientState,
    command: CommandBorrow<'_>,
    path: &BStr,
    result: io::Result<&[u8]>,
) -> usize {
    let item = completion.item();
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
        let name = completion
            .name()
            .map(BString::as_ref);
        if let Err(error) = command
            .server()
            .buffer_use_case()
            .set(buffer.to_vec(), name)
        {
            CommandQueues::new(command)
                .item(item)
                .report(&error);
        } else if let Some(pin) = completion.client() {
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
    if let Some(pin) = completion
        .client_mut()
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
            .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin selection client"))
    });
    let path_format = arguments
        .string(0)
        .expect("load-buffer requires a path");
    let item = ctx.item_id();
    let completion = LoadBufferCompletion::new(callback_client, item, buffer_name);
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
    use std::rc::Rc;

    use soma_command::queue::executor::Executor;
    use soma_events::event_registry::SinkKind;
    use soma_events::payload::notification::Notification;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::queue_item::QueueItemId;
    use soma_language::command_id::CommandId;
    use soma_queue::queue_owner::QueueOwner;
    use soma_server::event_dispatch;
    use soma_server::event_dispatch::SinkExecutor;
    use soma_server::server_borrow::ServerBorrow;

    use crate::test_fixtures::{CommandFixture, mock, queue_trace, record_trace, tracing_command};

    static EXECUTOR: Executor = Executor::new(
        |id, command, context| {
            if id == CommandId::WaitFor {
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
            }
            mock::command(id, command, context)
        },
        mock::continuation,
        mock::file_event,
        mock::prompt_input,
    );
    static SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        event_dispatch::hook_event,
        event_dispatch::hook_monitor,
        observe_selection,
    );

    fn observe_selection(server: ServerBorrow<'_>, _: &Notification, item: QueueItemId) {
        let clients = server.clients();
        let state = clients
            .queue()
            .with_item(item, |item| Rc::clone(item.state()));
        let client = state
            .event()
            .client
            .unwrap();
        assert_eq!(
            server
                .formats()
                .buffers()
                .get(b"selection")
                .unwrap()
                .data(),
            b"value"
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
        assert_eq!(
            clients
                .queue()
                .running(QueueOwner::Global),
            None
        );
        record_trace(&state, "set");
        let detach = state
            .formats()
            .contains_key(b"detach".as_slice());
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
    mod load_buffer_completion {
        use super::super::{BStr, BString, LoadBufferCompletion, complete_load, io};

        mod completion {
            use soma_command::queue::queues::cmdq_next;

            use super::super::{CommandFixture, EXECUTOR, SINKS, SinkKind, queue_trace, tracing_command};
            use super::*;
            use crate::test_fixtures::{drain_global_queue, finish_loading};

            #[test]
            fn selection_client_pin_is_released_for_empty_and_failed_reads() {
                use rustix::io as rustix_io;
                use soma_test_harness::local_runtime;

                use crate::test_fixtures;
                use crate::test_fixtures::root::clients;
                local_runtime::run_local(|| async {
                    let owner = test_fixtures::test_core();
                    test_fixtures::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let clients = core.client_borrow();
                    let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let client = clients::register_test_client(core, b"selection");
                    for failed in [false, true] {
                        let item = clients
                            .admission()
                            .append(None, test_fixtures::waiting_command(core.client_borrow()));
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                        let pin = clients
                            .with_clients_mut(|clients| clients.retain(client))
                            .unwrap();
                        let mut completion = LoadBufferCompletion::new(Some(pin), item, None);
                        let result = if failed {
                            Err(io::Error::from(rustix_io::Errno::NOENT))
                        } else {
                            Ok(b"".as_slice())
                        };
                        complete_load(
                            &mut completion,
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
                use rustix::io as rustix_io;
                use soma_config::options;
                use soma_test_harness::local_runtime;

                use crate::test_fixtures;
                local_runtime::run_local(|| async {
                    // Given
                    let core = test_fixtures::test_core();
                    let root = core.shared_state();
                    let mut driver = test_fixtures::IoFixture::start(core).unwrap();
                    let core = root.as_ref();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(None, test_fixtures::empty_command(core.client_borrow()));
                    let mut completion = LoadBufferCompletion::new(None, item, Some(BString::from(b"failed")));

                    // When
                    assert_eq!(
                        complete_load(
                            &mut completion,
                            core.client_borrow()
                                .clients(),
                            core.command_borrow(),
                            BStr::new(b"file-\xfe"),
                            Err(io::Error::from(rustix_io::Errno::NOENT))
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
                use crate::test_fixtures;
                // Given
                let core = test_fixtures::test_core();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, test_fixtures::empty_command(core.client_borrow()));

                // When / Then
                let mut completion = LoadBufferCompletion::new(None, item, Some(BString::from(b"raw")));
                for bytes in [b"".as_slice(), b"value-\xff"] {
                    assert_eq!(
                        complete_load(
                            &mut completion,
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
                use std::rc::Rc;

                use soma_events::events::Events;
                use soma_kernel::key_event;
                use soma_queue::queue_owner::QueueOwner;
                use soma_queue::queue_state;
                use soma_test_harness::local_runtime;
                use soma_tty::client_tty::tty;

                use crate::test_fixtures;
                use crate::test_fixtures::root::clients;
                local_runtime::run_local(|| async {
                    let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                    test_fixtures::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let session = clients::session(core, b"selection");
                    let clients = core.client_borrow();
                    for detach in [false, true] {
                        let client = clients::register_test_client_with_session(core, b"selection", session);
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
                                .insert_flags(tty::TtyFlags::STARTED);
                            pin
                        });
                        let event = key_event::KeyEvent {
                            client: Some(client),
                            ..Default::default()
                        };
                        let events = Rc::new(queue_state::QueueState::new(
                            None,
                            Some(&event),
                            queue_state::QueueStateFlags::empty(),
                        ));
                        if detach {
                            events.add_format(b"detach", |value| value.bytes(b"1"));
                        }
                        let item = clients
                            .admission()
                            .append(
                                None,
                                test_fixtures::catalogue_command(
                                    core.client_borrow(),
                                    &[b"kill-server"],
                                    Some(Rc::clone(&events)),
                                ),
                            );
                        clients
                            .admission()
                            .append(None, tracing_command(core.client_borrow(), Rc::clone(&events), "continue"));
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                        let sink = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(b"paste-buffer-changed", SinkKind::WaitFor(item));
                        let mut completion =
                            LoadBufferCompletion::new(Some(pin), item, Some(BString::from(b"selection")));
                        assert_eq!(
                            complete_load(
                                &mut completion,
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
                                .running(QueueOwner::Global),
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
