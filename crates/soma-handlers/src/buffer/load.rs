use bstr::BString;
use soma_client::client_flags::ClientFlags;
use soma_client::file::client_files::ClientFiles;
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::file_operation::FileOperation;
use soma_command::pending::file_wait::FileDone;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::command_pins::CommandPins;
use soma_command::queue::executor::{CmdAsync, CommandResult};
use soma_format::expander::format_single_from_target;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_turn::completion::Completion;

/// Builds load-buffer's read and selection delivery in its command task.
pub(crate) const LOAD_BUFFER: CmdAsync = |cx| Box::pin(load_buffer(cx));

/// Waits outside the initial control block; completion errors do not prune the remaining group.
async fn load_buffer(cx: CmdCx) -> CommandResult {
    // Step 1: expand the path and retain the selection target before starting the read.
    let (request, wait) = cx
        .step(LoadBufferRequest::prepare)
        .await;

    let Some(done) = cx
        .wait(wait)
        .await
    else {
        return Ok(());
    };

    // Step 2: store the buffer before checking whether its selection target is still attached.
    cx.step(move |ctx| request.complete(ctx.command_borrow(), done))
        .await
}

/// Owns the destination name and optional selection pin until completion or item cancellation.
struct LoadBufferRequest {
    pins: CommandPins,
    name: Option<BString>,
}

impl LoadBufferRequest {
    /// Captures exec's inputs without retaining role borrows across the file wait.
    fn prepare(ctx: &mut CmdCtx<'_, '_>) -> (Self, Completion<FileDone>) {
        let arguments = ctx
            .command()
            .args();
        let command = ctx.command_borrow();

        let path = format_single_from_target(
            command.formats(),
            ctx.item_id(),
            arguments
                .string(0)
                .expect("load-buffer requires a path"),
        );

        let selection_client = if arguments.flag_count(b'w') != 0 {
            ctx.target_client_key()
        } else {
            None
        };
        let request = Self {
            pins: CommandPins::retain(command, selection_client, None, b"cmd_load_buffer_exec"),
            name: arguments
                .get(b'b')
                .map(BString::from),
        };

        let admission =
            ClientFiles::new(command.clients()).read(ctx.client_key(), &path, /* continuation */ true);
        (request, FileOperation::awaited(command, ctx.client_key(), admission))
    }

    /// Returns failures to the task's sole reporter; empty reads leave all buffers unchanged.
    fn complete(self, command: CommandBorrow<'_>, done: FileDone) -> CommandResult {
        let buffer = done.into_bytes()?;
        if buffer.is_empty() {
            return Ok(());
        }

        let name = self
            .name
            .as_ref()
            .map(|name| name.as_slice());
        command
            .server()
            .buffer_use_case()
            .set(buffer.clone(), name)?;

        // With `-w`, the new buffer is mirrored to the target client's terminal while it is still attached and live.
        let Some(client) = self
            .pins
            .client()
        else {
            return Ok(());
        };
        let is_attached = command
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(client)
                    .expect("selection client is pinned");
                client
                    .session_key()
                    .is_some()
                    && !client
                        .flags()
                        .contains(ClientFlags::DEAD)
            });
        if is_attached {
            command
                .clients()
                .output()
                .send(client, TtyOutputCommand::Selection(b"", &buffer));
        }

        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;

    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_client::file::client_file_registry::FileScope;
    use soma_client::file::client_files::ClientFiles;
    use soma_command::parser::entry;
    use soma_command::pending::file_operation;
    use soma_command::queue::executor::Executor;
    use soma_command::queue::queues;
    use soma_events::event_registry::SinkKind;
    use soma_events::payload::notification::Notification;
    use soma_id::queue_item::QueueItemId;
    use soma_language::command_id::CommandId;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_owner::QueueOwner;
    use soma_server::event_dispatch::SinkExecutor;
    use soma_server::server_borrow::ServerBorrow;
    use soma_server::{client_loss, event_dispatch};
    use soma_test_harness::local_runtime;
    use soma_tty::client_terminal::ClientTerminal;
    use soma_tty::client_tty::tty::TtyFlags;
    use soma_tty::term::{TermDiscoveryInput, tty_term_create};

    use super::BString;
    use crate::test_fixtures;
    use crate::test_fixtures::buffer_files::BufferFileScene;
    use crate::test_fixtures::root::clients;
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
        mock::prompt_input,
    );
    static SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        event_dispatch::hook_event,
        event_dispatch::hook_monitor,
        observe_selection,
    );

    /// Exercises the unclosed remote-file path whose Done callback is suppressed after client loss.
    async fn assert_lost_file_command_finishes(command_name: &str) {
        let mut scene = BufferFileScene::new();
        let path = scene.write(b"lost", b"set-buffer -b sourced must-not-run");
        let (socket, _peer) = UnixStream::pair().unwrap();
        let lost = scene
            .driver
            .connect(socket.into());
        let command = scene
            .core
            .command_borrow();
        let source = format!("{command_name} '{}'; set-buffer -b tail must-not-run", path.display());
        let list = entry::parse(command, source.as_bytes(), None).unwrap();
        command
            .clients()
            .admission()
            .append(Some(lost), cmdq_get_command(list, None));
        assert_eq!(
            queues::cmdq_next(
                command,
                Some(lost),
                &mut scene
                    .driver
                    .io_context()
            ),
            1
        );
        assert_eq!(
            queues::cmdq_next(
                command,
                Some(lost),
                &mut scene
                    .driver
                    .io_context()
            ),
            0
        );

        let files = ClientFiles::new(command.clients());
        let keys = files.keys(FileScope::Client(lost));
        assert_eq!(keys.len(), 1, "the remote read is still open when its client is lost");
        let ui = scene
            .core
            .ui_borrow();
        let messages_before = ui
            .message_log()
            .newest_first()
            .len();

        client_loss::server_client_lost(command.server(), lost);
        assert_eq!(
            queues::cmdq_next(
                command,
                Some(lost),
                &mut scene
                    .driver
                    .io_context()
            ),
            0
        );
        assert!(file_operation::deliver_completion(command, keys[0]));
        assert!(!file_operation::deliver_completion(command, keys[0]));
        assert_eq!(
            queues::cmdq_next(
                command,
                Some(lost),
                &mut scene
                    .driver
                    .io_context()
            ),
            2
        );
        scene.apply_releases();

        assert!(
            files
                .keys(FileScope::Client(lost))
                .is_empty()
        );
        let clients = command.clients();
        assert!(
            clients
                .queue()
                .with_queue(QueueOwner::Client(lost), |queue| queue
                    .items()
                    .is_empty())
        );
        assert_eq!(scene.pins(lost), 0, "the silent completion releases the dead client's final pins");
        let buffers = scene
            .core
            .format_borrow()
            .buffers();
        for name in [b"lost".as_slice(), b"sourced", b"tail"] {
            assert!(
                buffers
                    .get(name)
                    .is_none(),
                "a lost client's command produced {name:?}"
            );
        }
        assert_eq!(
            ui.message_log()
                .newest_first()
                .len(),
            messages_before
        );
        assert_eq!(
            queues::cmdq_next(
                command,
                Some(lost),
                &mut scene
                    .driver
                    .io_context()
            ),
            0
        );

        scene
            .driver
            .shutdown()
            .await
            .unwrap();
    }

    #[test]
    fn lost_load_buffer_client_finishes_silently_and_releases_all_pins() {
        local_runtime::run_local(|| assert_lost_file_command_finishes("load-buffer -b lost")).unwrap();
    }

    #[test]
    fn lost_source_file_client_finishes_silently_and_releases_all_pins() {
        local_runtime::run_local(|| assert_lost_file_command_finishes("source-file")).unwrap();
    }

    #[test]
    fn named_and_automatic_buffers_wait_for_terminal_delivery_and_empty_reads_change_nothing() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            let path = scene.write(b"input", b"value-\xff");
            for destination in ["-b named", ""] {
                scene.enqueue(
                    format!("load-buffer {destination} '{}'; display-message -p tail", path.display())
                        .as_bytes(),
                );
                assert_eq!(scene.drain(), 1);
                assert_eq!(scene.drain(), 0);
                scene.deliver_local();
                assert_eq!(scene.drain(), 2);
                let formats = scene
                    .core
                    .format_borrow();
                let buffer = if destination.is_empty() {
                    formats
                        .buffers()
                        .get_top()
                } else {
                    formats
                        .buffers()
                        .get(b"named")
                };
                assert_eq!(
                    buffer
                        .unwrap()
                        .data(),
                    b"value-\xff"
                );
                assert_eq!(scene.drain(), 0);
            }
            let path = scene.write(b"empty", b"");
            scene.enqueue(format!("load-buffer -b named '{}'", path.display()).as_bytes());
            assert_eq!(scene.drain(), 1);
            scene.deliver_local();
            assert_eq!(scene.drain(), 1);
            assert_eq!(
                scene
                    .core
                    .format_borrow()
                    .buffers()
                    .get(b"named")
                    .unwrap()
                    .data(),
                b"value-\xff"
            );
            assert_eq!(scene.drain(), 0);
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn file_and_buffer_errors_report_once_outside_the_block_and_keep_the_group() {
        use std::os::unix::ffi::OsStrExt;

        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            let missing = scene
                .directory
                .join("missing");
            let path = scene.write(b"present", b"value");
            let cases = [
                (
                    format!("load-buffer -b failed '{}'", missing.display()),
                    [
                        b"No such file or directory: ".as_slice(),
                        missing
                            .as_os_str()
                            .as_bytes(),
                    ]
                    .concat(),
                ),
                (format!("load-buffer -b '' '{}'", path.display()), b"empty buffer name".to_vec()),
            ];
            for (source, error) in cases {
                let before = scene
                    .replies()
                    .len();
                scene.enqueue(format!("{source}; display-message -p tail").as_bytes());
                assert_eq!(scene.drain(), 1);
                let replies = scene.replies();
                assert!(
                    replies
                        .last()
                        .unwrap()
                        .starts_with(b"%end ")
                );
                scene.deliver_local();
                assert_eq!(scene.drain(), 2);
                let replies = scene.replies();
                let lines = &replies[before..];
                assert_eq!(
                    lines
                        .iter()
                        .filter(|line| **line == error)
                        .count(),
                    1
                );
                assert!(
                    !lines
                        .iter()
                        .any(|line| line.starts_with(b"%error "))
                );
                assert!(
                    lines
                        .iter()
                        .position(|line| line.starts_with(b"%end "))
                        .unwrap()
                        < lines
                            .iter()
                            .position(|line| **line == error)
                            .unwrap()
                );
                assert!(
                    lines
                        .iter()
                        .any(|line| line == b"tail")
                );
            }
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn live_selection_target_is_pinned_until_the_next_release_boundary() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            let session = clients::session(&scene.core, b"selection");
            test_fixtures::link_window(
                scene
                    .core
                    .server_borrow(),
                session,
                0,
                b"selection",
            );
            let selected = clients::register_test_client_with_session(&scene.core, b"selection", session);
            let capabilities =
                [b"clear=clear".as_slice(), b"cup=cursor", b"Ms=clipboard:%p1%s:%p2%s"].map(BString::from);
            let mut terminal = ClientTerminal::new();
            let term = tty_term_create(
                scene
                    .core
                    .client_borrow()
                    .tty(),
                &mut terminal,
                TermDiscoveryInput {
                    client_name: b"selection",
                    name: b"test",
                    capabilities: &capabilities,
                    colorterm: None,
                    configured_features: Vec::new(),
                    overrides: Vec::new(),
                },
            )
            .term
            .unwrap();
            ClientView::new(
                scene
                    .core
                    .client_borrow(),
                selected,
            )
            .update(|client| {
                let tty = client.tty_mut();
                tty.install_term(term);
                tty.insert_flags(TtyFlags::STARTED);
            });
            let path = scene.write(b"selection", b"value");
            scene.enqueue(format!("load-buffer -w -t selection -b selection '{}'", path.display()).as_bytes());
            assert_eq!(scene.drain(), 1);
            assert_eq!(scene.pins(selected), 2);
            scene.deliver_local();
            assert_eq!(scene.drain(), 1);
            assert_eq!(scene.pins(selected), 2, "request destruction only submits a release fact");
            assert_eq!(
                ClientView::new(
                    scene
                        .core
                        .client_borrow(),
                    selected
                )
                .read(|client| client
                    .tty()
                    .output_len()),
                b"clipboard::dmFsdWU=".len()
            );
            scene.apply_releases();
            assert_eq!(scene.pins(selected), 1);
            assert_eq!(scene.drain(), 0);
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn refused_read_reports_in_the_first_block_and_prunes_the_group() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .begin_shutdown();
            scene.enqueue(b"load-buffer /refused; display-message -p pruned");
            assert_eq!(scene.drain(), 1);
            let replies = scene.replies();
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"Interrupted system call: /refused"))
                    .count(),
                1
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"%error "))
                    .count(),
                1
            );
            assert!(
                !replies
                    .iter()
                    .any(|line| line == b"pruned")
            );
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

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
        use std::io;

        use soma_command::queue::executor::CommandFailure;
        use soma_command::queue::queues::CommandQueues;

        use super::super::{BString, CommandPins, FileDone, LoadBufferRequest};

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
                        let waiting = test_fixtures::waiting_command(core.command_borrow(), None);
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                        let pin = clients
                            .with_clients_mut(|clients| clients.retain(client))
                            .unwrap();
                        let completion = LoadBufferRequest {
                            pins: CommandPins::from_client_pin(core.command_borrow(), pin),
                            name: None,
                        };
                        let result = if failed {
                            Err(io::Error::from(rustix_io::Errno::NOENT))
                        } else {
                            Ok(Vec::new())
                        };
                        let result = completion.complete(
                            core.command_borrow(),
                            FileDone {
                                path: BString::from(b"empty"),
                                result,
                            },
                        );
                        assert_eq!(result.is_err(), failed);
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                        core.command_borrow()
                            .command_state()
                            .apply_releases(core.command_borrow());
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        assert!(
                            !waiting
                                .release
                                .is_abandoned()
                        );
                        waiting
                            .release
                            .complete(());
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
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
                    let completion = LoadBufferRequest {
                        pins: CommandPins::retain(core.command_borrow(), None, None, b"load test"),
                        name: Some(BString::from(b"failed")),
                    };

                    // When
                    let result = completion.complete(
                        core.command_borrow(),
                        FileDone {
                            path: BString::from(b"file-\xfe"),
                            result: Err(io::Error::from(rustix_io::Errno::NOENT)),
                        },
                    );
                    let Err(CommandFailure::Report(error)) = result else {
                        panic!("load completion must return the unreported I/O error");
                    };
                    CommandQueues::new(core.command_borrow())
                        .item(item)
                        .report(&error);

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
                // When / Then
                for bytes in [b"".as_slice(), b"value-\xff"] {
                    let completion = LoadBufferRequest {
                        pins: CommandPins::retain(core.command_borrow(), None, None, b"load test"),
                        name: Some(BString::from(b"raw")),
                    };
                    assert!(
                        completion
                            .complete(
                                core.command_borrow(),
                                FileDone {
                                    path: BString::from(b"file-\xfe"),
                                    result: Ok(bytes.to_vec()),
                                }
                            )
                            .is_ok()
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
                use soma_key::key_event;
                use soma_queue::queue_owner::QueueOwner;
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
                        let waiting = test_fixtures::waiting_command(core.command_borrow(), None);
                        let item = waiting.item;
                        let events = clients
                            .queue()
                            .with_item(item, |item| Rc::clone(item.state()));
                        *events.event_mut() = event;
                        if detach {
                            events.add_format(b"detach", |value| value.bytes(b"1"));
                        }
                        clients
                            .admission()
                            .append(None, tracing_command(core.client_borrow(), Rc::clone(&events), "continue"));
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                        let sink = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(b"paste-buffer-changed", SinkKind::WaitFor(item));
                        let completion = LoadBufferRequest {
                            pins: CommandPins::from_client_pin(core.command_borrow(), pin),
                            name: Some(BString::from(b"selection")),
                        };
                        assert!(
                            completion
                                .complete(
                                    core.command_borrow(),
                                    FileDone {
                                        path: BString::from(b"file"),
                                        result: Ok(b"value".to_vec()),
                                    }
                                )
                                .is_ok()
                        );
                        assert_eq!(queue_trace(&events), ["set"]);
                        core.command_borrow()
                            .command_state()
                            .apply_releases(core.command_borrow());
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        assert!(
                            !waiting
                                .release
                                .is_abandoned()
                        );
                        waiting
                            .release
                            .complete(());
                        assert_eq!(
                            clients
                                .queue()
                                .running(QueueOwner::Global),
                            None,
                            "a wake only records readiness until the queue applies it"
                        );
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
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
