use std::io;

use rustix::io as rustix_io;
use soma_client::client_view::ClientView;
use soma_client::file::client_file_registry::FileScope;
use soma_client::file::client_files::ClientFiles;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_emulator::input::parser::reply_dispatch::input_cancel_requests;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::format_tree::FormatTree;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key::ClientKey;
use soma_ui::status::view::StatusView;

use crate::client_session::replace_lost_latest_client;
use crate::server_actions::ServerActions;
use crate::server_borrow::ServerBorrow;
use crate::server_socket::ServerSocket;
use crate::window_resizes::WindowResizes;
use crate::{client_terminal, event_dispatch, wait_release};

/// Starts `server_client_lost()`, waiting for an open terminal's close barrier before teardown.
/// Sessions/panes remain independent; DEAD prevents new input while the terminal is restored.
pub fn server_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
    if ClientView::new(server.clients(), key).prepare_loss() {
        client_terminal::free(server, key);
        return;
    }
    finish_client_loss(server, key);
}

/// Tears down a lost client once, preserving notification, peer-close and owner-barrier order.
pub(crate) fn finish_client_loss(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let mux = server.mux();
    let client = ClientView::new(clients, key);
    if !client.begin_teardown() {
        return;
    }
    // Step 1: cancel config, timers, prompts and files before leaving the active client order.
    cfg_client_lost(server, key);
    mux.deadlines()
        .remove_owner(DeadlineOwner::Client(key));
    StatusView::new(server.ui()).clear_prompt(key);
    StatusView::new(server.ui()).clear_message(key);
    let files = ClientFiles::new(clients);
    for file in files.keys(FileScope::Client(key)) {
        files.fire_done(file, Err(io::Error::from(rustix_io::Errno::INTR)));
    }
    assert!(
        clients.with_clients_mut(|clients| clients.detach_client(key)),
        "lost client missing from active order"
    );
    // Step 2: unblock waits before synchronous notices can reach their former sinks.
    release_waits_and_notify(server, key);
    // Step 3: stop attached resources and retire format jobs before closing the peer.
    close_loss_resources(server, key);
    client.close_loss_peer();
    // Step 4: release the owner at its existing barrier, then refresh server attachment state.
    if !server
        .control()
        .store()
        .contains(key)
    {
        client.release_loss_owner();
    }
    WindowResizes::new(server).recalculate_all(false);
    ServerActions::new(server).check_unattached();
    ServerSocket::new(server.state(), mux.mux(), server.socket_path()).update();
}

/// Releases the matching initial client's startup wait, even before its barrier fires.
/// Port of `cfg_client_lost()`; only configuration and queue data change here.
pub(crate) fn cfg_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
    let mux = server.mux();
    let clients = server.clients();
    // Step 1: only the initial client's loss clears the startup identity.
    if mux
        .globals()
        .cfg_client()
        != Some(key)
    {
        return;
    }
    mux.globals()
        .set_cfg_client(None);
    // Step 2: release its wait at most once without executing commands.
    if let Some(item) = clients
        .config()
        .take_wait_item()
    {
        clients
            .queue()
            .continue_item(item);
    }
}

/// Samples attachment before wait cleanup, then publishes detached and closed notices from live state.
fn release_waits_and_notify(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    let attached = client.read(|client| {
        soma_platform::log_debug!("lost client {key:#x}");
        client
            .flags()
            .contains(ClientFlags::ATTACHED)
    });
    wait_release::client_lost(server, key);
    if attached {
        replace_lost_latest_client(server, key);
        let target = client.notification_target();
        event_dispatch::fire(
            server,
            Notification::ClientDetached(NotificationData::for_client(
                server
                    .control()
                    .events(),
                key,
                target,
            )),
        );
    }
    let notify_closed = client.read(|client| {
        client
            .assigned_name()
            .is_some()
            && client
                .flags()
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    });
    if notify_closed {
        let target = client.notification_target();
        event_dispatch::fire(
            server,
            Notification::ClientClosed(NotificationData::for_client(
                server
                    .control()
                    .events(),
                key,
                target,
            )),
        );
    }
}

/// Clears attachment before control/TTY stop, then identity, input requests, key table and format jobs.
fn close_loss_resources(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    client.update(|client| {
        client.set_session(None);
        client.set_last_session_key(None);
    });
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::CONTROL)
    }) {
        soma_control::control_clients::ControlClients::new(server.control())
            .context(key)
            .stop();
    }
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::TERMINAL)
    }) {
        client_terminal::free(server, key);
    }
    client.clear_loss_terminal();
    server
        .ui()
        .with_client_and_view_mut(key, |client, view| {
            client.reset_status_entries();
            view.status_line_mut()
                .clear();
        })
        .expect("lost client view disappeared");
    server.with_input(None, |input| input_cancel_requests(input, key));
    let table = server
        .ui()
        .with_client_and_view_mut(key, |client, view| {
            view.clear_title();
            let table = client.clear_loss_state();
            view.clear_message();
            table
        })
        .expect("lost client view disappeared");
    if let Some(table) = table {
        table.release();
    }
    FormatTree::forget_client(server.formats(), key);
}

#[cfg(test)]
mod tests {
    use soma_client::client_messages::ClientIdentify;
    use soma_client::client_view::ClientView;
    use soma_client::file::client_file_registry::FileScope;
    use soma_client::file::client_files::ClientFiles;
    use soma_control::control_clients::ControlClients;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::deferred_free::DeferredFree;
    use soma_kernel::model_key::ClientKey;
    use soma_queue::prepared_command::PreparedCommand;
    use soma_tmux_ipc::message;
    use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
    use soma_ui::prompt::prompt_flags::PromptFlags;
    use soma_ui::prompt::prompt_kind::PromptKind;
    use soma_ui::status::prompt_spec::StatusPromptSpec;
    use soma_ui::status::view::StatusView;

    use super::server_client_lost;
    use crate::server_borrow::ServerBorrow;
    use crate::test_fixtures as S;

    fn install_prompt(server: ServerBorrow<'_>, key: ClientKey) {
        let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
            Box::<PreparedCommand>::default(),
            PromptFlags::empty(),
            PromptKind::PROMPT_TYPE_COMMAND,
            None,
            Vec::new(),
            0,
            Vec::new(),
        ));
        let (_, fire) = StatusView::new(server.ui()).set_prompt(
            key,
            StatusPromptSpec {
                target: None,
                message: Some(b"prompt"),
                input: None,
                flags: PromptFlags::empty(),
                kind: PromptKind::PROMPT_TYPE_COMMAND,
            },
            continuation,
            None,
        );
        assert!(fire.is_none());
    }

    /// C server-client.c:381,405,441–450 orders prompt/control/FD release; Rust latches reentrant loss once.
    #[test]
    fn reentrant_loss_keeps_identified_fds_and_owner_until_the_control_barrier() {
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        use soma_control::transport::control_transport;
        use soma_runtime::runtime_startup;
        use soma_runtime::witness::descriptor::Descriptor;

        use crate::client_lifecycle;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let clients = fixture
            .borrow()
            .clients();
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let mut io = S::ServerIoFixture::new();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = io.connect(&fixture, socket.into());
        let view = ClientView::new(clients, key);
        view.retain();
        let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
        let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
        stdin_peer
            .set_nonblocking(true)
            .unwrap();
        stdout_peer
            .set_nonblocking(true)
            .unwrap();
        view.update(|client| {
            client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
        });
        let identify = ClientIdentify::new(clients, key);
        identify.stdin(Some(Descriptor::owned(stdin.into())));
        identify.stdout(Some(Descriptor::owned(stdout.into())));
        ControlClients::new(
            fixture
                .borrow()
                .control(),
        )
        .context(key)
        .start();
        install_prompt(fixture.borrow(), key);

        server_client_lost(fixture.borrow(), key);
        server_client_lost(fixture.borrow(), key);

        assert!(
            fixture
                .borrow()
                .ui()
                .with_client_view(key, |view| view
                    .prompt()
                    .is_none())
                .unwrap()
        );
        assert!(
            view.send(&message::lifecycle::Ready.encode())
                .is_err()
        );
        assert_eq!(
            stdin_peer
                .read(&mut [0])
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
        assert_eq!(
            stdout_peer
                .read(&mut [0])
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        let deferred = fixture
            .borrow()
            .mux()
            .deferred_frees();
        assert_eq!(deferred.turn_cutoff(64), 0);
        control_transport::control_lifecycle_dispatch(
            fixture
                .borrow()
                .control(),
            io.io_context()
                .io(),
        );
        assert_eq!(
            stdin_peer
                .read(&mut [0])
                .unwrap(),
            0
        );
        assert_eq!(
            stdout_peer
                .read(&mut [0])
                .unwrap(),
            0
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        assert_eq!(deferred.turn_cutoff(64), 0);
        view.release();
        let mut cutoff = deferred.turn_cutoff(64);
        assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut cutoff), None);
        assert!(clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
        client_lifecycle::free_deferred(fixture.borrow(), key);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
    }

    /// Given a prompt and a cancelled pending file on a control client, when loss repeats,
    /// then callbacks see the latched owner, notifications precede peer close, and barriers release pins last.
    #[test]
    fn loss_latches_before_prompt_detaches_before_notifications_and_releases_barrier_pins_last() {
        use std::os::unix::net::UnixStream;

        use rustix::io;
        use soma_client::file::client_files::{FileAdmission, FileCompletionEvent};
        use soma_control::transport::control_transport;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_runtime::runtime_startup;

        use crate::client_lifecycle;
        use crate::event_dispatch::{self, SinkExecutor};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .client_key(b"client")
                .unwrap();
            server
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert!(
                        client
                            .flags()
                            .contains(ClientFlags::DEAD)
                    );
                    assert!(
                        !clients
                            .client_keys()
                            .contains(&key)
                    );
                    assert!(
                        server
                            .control()
                            .store()
                            .contains(key)
                    );
                    assert!(
                        clients
                            .client_pins(key)
                            .unwrap()
                            >= 2
                    );
                });
            assert!(
                server
                    .ui()
                    .with_client_view(key, |view| view
                        .prompt()
                        .is_none())
                    .unwrap()
            );
            server
                .mux()
                .with_registry(|_| ());
            assert!(
                ClientView::new(server.clients(), key)
                    .send(&message::lifecycle::Ready.encode())
                    .is_ok()
            );
            S::record_tag(
                server,
                if notification.name() == b"client-detached" {
                    b"ClientDetached"
                } else {
                    b"ClientClosed"
                },
            );
            server_client_lost(server, key);
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let clients = fixture
            .borrow()
            .clients();
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        S::install_non_command_defaults(globals);
        let mut io = S::ServerIoFixture::new();
        let (socket, _socket_peer) = UnixStream::pair().unwrap();
        let key = io.connect(&fixture, socket.into());
        let view = ClientView::new(clients, key);
        let files = ClientFiles::new(clients);
        let FileAdmission::Admitted {
            file,
            cancellable,
        } = files.read(Some(key), b"/pending-loss", true)
        else {
            panic!("pending read was refused")
        };
        assert!(cancellable);
        // Explicit cancellation keeps Done eligible after DEAD; loss queues INTR but does not deliver it inline.
        files.cancel(file);
        view.update(|client| {
            client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
        });
        let _ = ClientIdentify::new(clients, key).finish();
        ControlClients::new(
            fixture
                .borrow()
                .control(),
        )
        .context(key)
        .start();
        install_prompt(fixture.borrow(), key);
        for name in [b"client-detached".as_slice(), b"client-closed"] {
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(name, SinkKind::HookEvent);
        }

        server_client_lost(fixture.borrow(), key);
        server_client_lost(fixture.borrow(), key);

        assert!(
            view.send(&message::lifecycle::Ready.encode())
                .is_err()
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        let deferred = fixture
            .borrow()
            .mux()
            .deferred_frees();
        assert_eq!(deferred.turn_cutoff(64), 0);
        assert_eq!(S::tags(fixture.borrow()), [b"ClientDetached".to_vec(), b"ClientClosed".to_vec()]);
        let mut file_budget = 64;
        let file_owners = fixture
            .borrow()
            .clients()
            .files();
        assert_eq!(
            file_owners
                .file_done()
                .borrow_mut()
                .pop_before_cutoff(&mut file_budget),
            Some(file)
        );
        let mut completion = files
            .begin_completion(file)
            .unwrap();
        assert_eq!(completion.client(), Some(key));
        let FileCompletionEvent::Done {
            result,
            ..
        } = completion
            .event_mut()
            .take()
            .unwrap()
        else {
            panic!("pending read completed with a nonterminal event")
        };
        assert_eq!(
            result
                .unwrap_err()
                .raw_os_error(),
            Some(io::Errno::INTR.raw_os_error())
        );
        clients.with_clients(|clients| {
            assert!(
                clients
                    .client(key)
                    .unwrap()
                    .flags()
                    .contains(ClientFlags::DEAD)
            );
            assert!(
                !clients
                    .client_keys()
                    .contains(&key)
            );
            assert_eq!(clients.client_pins(key), Some(2));
        });
        fixture
            .borrow()
            .mux()
            .with_registry(|_| ());
        assert!(
            view.send(&message::lifecycle::Ready.encode())
                .is_err()
        );
        S::record_tag(fixture.borrow(), b"file done after peer close");
        files.finish_completion(file);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        assert!(
            files
                .keys(FileScope::Client(key))
                .is_empty()
        );
        control_transport::control_lifecycle_dispatch(
            fixture
                .borrow()
                .control(),
            io.io_context()
                .io(),
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        S::record_tag(fixture.borrow(), b"control barrier pin released");
        let mut cutoff = deferred.turn_cutoff(64);
        assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut cutoff), None);
        client_lifecycle::free_deferred(fixture.borrow(), key);
        assert_eq!(
            S::tags(fixture.borrow()),
            [
                b"ClientDetached".to_vec(),
                b"ClientClosed".to_vec(),
                b"file done after peer close".to_vec(),
                b"control barrier pin released".to_vec(),
            ]
        );
    }

    mod close_order {
        fn assert_control_close_order(shared: bool) {
            use std::io::{ErrorKind, Read};
            use std::os::unix::net::UnixStream;

            use soma_client::client_messages::ClientIdentify;
            use soma_client::client_view::ClientView;
            use soma_control::transport::control_transport;
            use soma_kernel::client_flags::ClientFlags;
            use soma_kernel::deferred_free::DeferredFree;
            use soma_runtime::runtime_startup;
            use soma_runtime::witness::descriptor::Descriptor;

            use crate::{client_lifecycle, client_loss, test_fixtures as S};

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            S::install_non_command_defaults(globals);
            let mut io = S::ServerIoFixture::new();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = io.connect(&fixture, socket.into());
            let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            for peer in [&stdin_peer, &stdout_peer] {
                peer.set_nonblocking(true)
                    .unwrap();
            }
            let clients = fixture
                .borrow()
                .clients();
            let view = ClientView::new(clients, key);
            view.update(|client| {
                let flags = ClientFlags::CONTROL
                    | if shared {
                        ClientFlags::CONTROL_CONTROL
                    } else {
                        ClientFlags::empty()
                    };
                client.apply_flags(flags, ClientFlags::empty());
            });
            let identify = ClientIdentify::new(clients, key);
            identify.stdin(Some(Descriptor::owned(stdin.into())));
            identify.stdout(Some(Descriptor::owned(stdout.into())));
            let controls = fixture
                .borrow()
                .control();
            let store = controls.store();
            let transport = soma_control::control_clients::ControlClients::new(controls).context(key);
            transport.start();
            transport.ready();
            control_transport::control_lifecycle_dispatch(
                controls,
                io.io_context()
                    .io(),
            );
            let snapshot = || {
                clients.with_clients(|clients| {
                    clients
                        .client(key)
                        .unwrap();
                    (
                        store.contains(key),
                        clients
                            .client_pins(key)
                            .unwrap(),
                    )
                })
            };
            let mut log = vec![("before stop", snapshot())];
            assert_eq!(snapshot(), (true, 1));
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                ErrorKind::WouldBlock
            );
            if shared {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap(),
                    0,
                    "-CC retained unused stdout"
                );
            } else {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }

            client_loss::server_client_lost(fixture.borrow(), key);

            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                ErrorKind::WouldBlock
            );
            if !shared {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }
            log.push(("close requested", snapshot()));
            let deferred = fixture
                .borrow()
                .mux()
                .deferred_frees();
            assert_eq!(deferred.turn_cutoff(64), 0);

            control_transport::control_lifecycle_dispatch(
                controls,
                io.io_context()
                    .io(),
            );
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            log.push(("finalized retained", snapshot()));
            assert_eq!(
                log,
                [("before stop", (true, 1)), ("close requested", (true, 1)), ("finalized retained", (false, 0)),]
            );
            let mut cutoff = deferred.turn_cutoff(64);
            assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
            assert_eq!(deferred.pop(&mut cutoff), None);
            client_lifecycle::free_deferred(fixture.borrow(), key);
            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
        }

        /// Separate control directions retain state and the owner pin until both endpoints join.
        #[test]
        fn single_control_keeps_two_endpoints_and_the_owner_pin_until_finalize() {
            assert_control_close_order(false);
        }

        /// Shared control directions close once, while unused stdout closes at admission.
        #[test]
        fn double_control_keeps_one_endpoint_and_the_owner_pin_until_finalize() {
            assert_control_close_order(true);
        }
    }
}
