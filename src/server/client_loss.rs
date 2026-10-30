use crate::client::ClientView;
use crate::client::file::{ClientFiles, FileScope};
use crate::deadline::DeadlineOwner;
use crate::emulator::input::input_cancel_requests;
use crate::events::{Notification, NotificationData};
use crate::format::FormatTree;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::ClientKey;
use crate::server::ServerBorrow;
use crate::server::client_terminal;
use crate::server::wait_release;
use crate::server::window_resizes::WindowResizes;
use crate::server::{ServerActions, ServerSocket, replace_lost_latest_client};
use crate::ui::status::view::StatusView;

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
        files.fire_done(file, Err(std::io::Error::from(rustix::io::Errno::INTR)));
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
        crate::log_debug!("lost client {key:#x}");
        client
            .flags()
            .contains(ClientFlags::ATTACHED)
    });
    wait_release::client_lost(server, key);
    if attached {
        replace_lost_latest_client(server, key);
        let target = client.notification_target();
        crate::server::event_dispatch::fire(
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
        crate::server::event_dispatch::fire(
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
        crate::control::ControlClients::new(server.control())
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
    use crate::client::ClientView;
    use crate::client::file::{ClientFiles, FileScope};
    use crate::client::test_support::{client, identified_descriptors};
    use crate::control::ControlClients;
    use crate::events::Events;
    use crate::kernel::DeferredFree;
    use crate::kernel::client_flags::ClientFlags;
    use crate::server::server_client_lost;
    use crate::server::test_support::{self as S, probe};
    use crate::ui::prompt::Prompt;
    use crate::ui::test_support as U;
    use bstr::BString;
    use soma_tmux_ipc::message;
    use std::rc::Rc;

    /// C server-client.c:381,405,441–450 orders prompt/control/FD release; Rust latches reentrant loss once.
    #[test]
    fn reentrant_loss_keeps_identified_fds_and_owner_until_the_control_barrier() {
        use crate::runtime::witness::Descriptor;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{PromptContinuation, continuation::probe::PromptProbe};
        use std::cell::Cell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = Rc::new(S::ServerFixture::new());
        let clients = fixture
            .borrow()
            .clients();
        crate::config::test_support::install_non_command_defaults(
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
            identified_descriptors::replace_stdin(client.identified(), Some(Descriptor::owned(stdin.into())));
            identified_descriptors::replace_stdout(client.identified(), Some(Descriptor::owned(stdout.into())));
        });
        ControlClients::new(
            fixture
                .borrow()
                .control(),
        )
        .context(key)
        .start();
        let calls = Rc::new(Cell::new(0));
        let callback_calls = Rc::clone(&calls);
        let callback_fixture = Rc::clone(&fixture);
        let prompt = Prompt::new(
            fixture
                .borrow()
                .ui()
                .prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                    (),
                    Some(Box::new(move || {
                        callback_calls.set(callback_calls.get() + 1);
                        server_client_lost(callback_fixture.borrow(), key);
                        assert_eq!(
                            callback_fixture
                                .borrow()
                                .clients()
                                .with_clients(|clients| clients.client_pins(key)),
                            Some(2)
                        );
                    })),
                ))),
                ..PromptOptions::default()
            },
        );
        fixture
            .borrow()
            .ui()
            .with_client_view_mut(key, |view| U::client_view::install_prompt(view, prompt))
            .unwrap();
        let peer = view
            .read(client::peer_sender)
            .unwrap();

        server_client_lost(fixture.borrow(), key);
        server_client_lost(fixture.borrow(), key);

        assert_eq!(calls.get(), 1);
        assert!(
            peer.send(&message::Ready.encode(), None)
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
        crate::control::control_lifecycle_dispatch(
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
        crate::server::client_lifecycle::free_deferred(fixture.borrow(), key);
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
        use crate::client::file::{FileAdmission, FileCompletionEvent};
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{PromptContinuation, continuation::probe::PromptProbe};
        use std::cell::RefCell;
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = Rc::new(S::ServerFixture::new());
        let clients = fixture
            .borrow()
            .clients();
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
        let mut io = S::ServerIoFixture::new();
        let (socket, _socket_peer) = UnixStream::pair().unwrap();
        let key = io.connect(&fixture, socket.into());
        let view = ClientView::new(clients, key);
        let peer = view
            .read(client::peer_sender)
            .unwrap();
        let log = Rc::new(RefCell::new(Vec::new()));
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
            crate::client::test_support::client::identify_name(client, Some(BString::from(b"loss-order")));
            client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
        });
        ControlClients::new(
            fixture
                .borrow()
                .control(),
        )
        .context(key)
        .start();
        let prompt_fixture = Rc::clone(&fixture);
        let prompt_log = Rc::clone(&log);
        let prompt_peer = peer.clone();
        let prompt = Prompt::new(
            fixture
                .borrow()
                .ui()
                .prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                    (),
                    Some(Box::new(move || {
                        prompt_fixture
                            .borrow()
                            .clients()
                            .with_clients(|clients| {
                                let client = clients
                                    .client(key)
                                    .unwrap();
                                assert!(crate::client::test_support::client::teardown_started(client));
                                assert!(
                                    client
                                        .flags()
                                        .contains(ClientFlags::DEAD)
                                );
                                assert!(
                                    prompt_fixture
                                        .borrow()
                                        .ui()
                                        .with_client_view(key, |view| view
                                            .prompt()
                                            .is_none())
                                        .unwrap()
                                );
                                assert!(
                                    clients
                                        .client_keys()
                                        .contains(&key)
                                );
                                assert_eq!(clients.client_pins(key), Some(2));
                            });
                        prompt_fixture
                            .borrow()
                            .mux()
                            .with_registry(|_| ());
                        assert_eq!(
                            ClientFiles::new(
                                prompt_fixture
                                    .borrow()
                                    .clients()
                            )
                            .keys(FileScope::Client(key)),
                            [file]
                        );
                        assert!(
                            prompt_peer
                                .send(&message::Ready.encode(), None)
                                .is_ok()
                        );
                        prompt_log
                            .borrow_mut()
                            .push("latched prompt on_free before detach");
                    })),
                ))),
                ..PromptOptions::default()
            },
        );
        fixture
            .borrow()
            .ui()
            .with_client_view_mut(key, |view| U::client_view::install_prompt(view, prompt))
            .unwrap();
        for (name, entry) in
            [(b"client-detached".as_slice(), "ClientDetached"), (b"client-closed".as_slice(), "ClientClosed")]
        {
            let notification_log = Rc::clone(&log);
            let notification_peer = peer.clone();
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(
                name,
                probe::sink(move |context| {
                    let server = context.server();
                    server
                        .clients()
                        .with_clients(|clients| {
                            let client = clients
                                .client(key)
                                .unwrap();
                            assert!(crate::client::test_support::client::teardown_started(client));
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
                    server
                        .mux()
                        .with_registry(|_| ());
                    assert!(
                        notification_peer
                            .send(&message::Ready.encode(), None)
                            .is_ok()
                    );
                    notification_log
                        .borrow_mut()
                        .push(entry);
                }),
            );
        }

        server_client_lost(fixture.borrow(), key);
        server_client_lost(fixture.borrow(), key);

        assert!(
            peer.send(&message::Ready.encode(), None)
                .is_err()
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        let deferred = fixture
            .borrow()
            .mux()
            .deferred_frees();
        assert_eq!(deferred.turn_cutoff(64), 0);
        assert_eq!(*log.borrow(), ["latched prompt on_free before detach", "ClientDetached", "ClientClosed"]);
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
            Some(rustix::io::Errno::INTR.raw_os_error())
        );
        clients.with_clients(|clients| {
            assert!(crate::client::test_support::client::teardown_started(
                clients
                    .client(key)
                    .unwrap()
            ));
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
            peer.send(&message::Ready.encode(), None)
                .is_err()
        );
        log.borrow_mut()
            .push("file done after peer close");
        files.finish_completion(file);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        assert!(
            files
                .keys(FileScope::Client(key))
                .is_empty()
        );
        crate::control::control_lifecycle_dispatch(
            fixture
                .borrow()
                .control(),
            io.io_context()
                .io(),
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        log.borrow_mut()
            .push("control barrier pin released");
        let mut cutoff = deferred.turn_cutoff(64);
        assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut cutoff), None);
        crate::server::client_lifecycle::free_deferred(fixture.borrow(), key);
        assert_eq!(
            *log.borrow(),
            [
                "latched prompt on_free before detach",
                "ClientDetached",
                "ClientClosed",
                "file done after peer close",
                "control barrier pin released",
            ]
        );
    }

    mod close_order {
        use super::S;
        use crate::client::ClientView;
        use crate::client::test_support::identified_descriptors;
        use crate::control::test_support as C;
        use crate::control::test_support::transport::{ControlEndpoint, ControlLifecycle};
        use crate::kernel::client_flags::ClientFlags;
        use crate::runtime::NativeEndpoint;
        use crate::runtime::witness::Descriptor;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        fn assert_control_close_order(shared: bool) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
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
                identified_descriptors::replace_stdin(
                    client.identified(),
                    Some(Descriptor::owned(stdin.into())),
                );
                identified_descriptors::replace_stdout(
                    client.identified(),
                    Some(Descriptor::owned(stdout.into())),
                );
            });
            let controls = fixture
                .borrow()
                .control();
            let store = controls.store();
            let transport = crate::control::ControlClients::new(controls).context(key);
            transport.start();
            transport.ready();
            crate::control::control_lifecycle_dispatch(
                controls,
                io.io_context()
                    .io(),
            );
            let expected_endpoints = if shared { 1 } else { 2 };
            let snapshot = || {
                clients.with_clients(|clients| {
                    clients
                        .client(key)
                        .unwrap();
                    (
                        store.contains(key),
                        store
                            .state(key)
                            .map_or(0, |state| C::control_state::endpoints(&state).len()),
                        clients
                            .client_pins(key)
                            .unwrap(),
                    )
                })
            };
            let mut log = vec![("before stop", snapshot())];
            assert_eq!(snapshot(), (true, expected_endpoints, 1));
            let (endpoints, monitor) = view.read(|_| {
                let state = store
                    .state(key)
                    .unwrap();
                assert_eq!(C::control_state::lifecycle(&state), ControlLifecycle::Active);
                (C::control_state::endpoints(&state), C::control_state::monitor(&state).unwrap())
            });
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

            crate::server::server_client_lost(fixture.borrow(), key);

            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            view.read(|_| {
                let state = store
                    .state(key)
                    .unwrap();
                assert_eq!(C::control_state::lifecycle(&state), ControlLifecycle::CloseRequested);
                assert!(C::control_state::monitor(&state).is_none());
            });
            assert!(
                fixture
                    .ui()
                    .events()
                    .with_monitors_mut(|monitors| {
                        monitors
                            .get_mut(monitor)
                            .is_none()
                    })
            );
            assert!(
                endpoints
                    .iter()
                    .all(|endpoint| endpoint
                        .borrow()
                        .source()
                        .is_some())
            );
            log.push(("close requested", snapshot()));
            let deferred = fixture
                .borrow()
                .mux()
                .deferred_frees();
            assert_eq!(deferred.turn_cutoff(64), 0);

            // Advance the real close-set boundary separately so joined endpoints can be observed
            // before the lifecycle dispatcher invokes finalize in the same synchronous turn.
            let mut borrowed: Vec<_> = endpoints
                .iter()
                .map(ControlEndpoint::borrow_mut)
                .collect();
            let mut close_endpoints: Vec<_> = borrowed
                .iter_mut()
                .map(|endpoint| &mut **endpoint)
                .collect();
            NativeEndpoint::begin_close_set(
                io.io_context()
                    .io()
                    .resources_mut(),
                &mut close_endpoints,
            )
            .unwrap();
            drop(close_endpoints);
            drop(borrowed);
            assert!(
                endpoints
                    .iter()
                    .all(|endpoint| endpoint
                        .borrow()
                        .source()
                        .is_none())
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
            log.push(("joined before finalize", snapshot()));
            drop(endpoints);

            crate::control::control_lifecycle_dispatch(
                controls,
                io.io_context()
                    .io(),
            );

            log.push(("finalized retained", snapshot()));
            assert_eq!(
                log,
                [
                    ("before stop", (true, expected_endpoints, 1)),
                    ("close requested", (true, expected_endpoints, 1)),
                    ("joined before finalize", (true, expected_endpoints, 1)),
                    ("finalized retained", (false, 0, 0)),
                ]
            );
            let mut cutoff = deferred.turn_cutoff(64);
            assert_eq!(deferred.pop(&mut cutoff), Some(crate::kernel::DeferredFree::Client(key)));
            assert_eq!(deferred.pop(&mut cutoff), None);
            crate::server::client_lifecycle::free_deferred(fixture.borrow(), key);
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
