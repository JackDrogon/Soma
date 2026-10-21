use super::{Client, ClientBorrow};
use crate::config::key_bindings::KeyTableRef;
use crate::kernel::colour::{Colour, ThemeColour};
use crate::kernel::model_key::ClientKey;
use crate::kernel::theme::ClientTheme;
use crate::process::ProcessIo;
use crate::tmux_transport::{AcceptedConnection, PeerSender, PeerTarget, Peers};
use jiff::Timestamp;
use std::os::fd::OwnedFd;

/// Registers the inherited socket as a nonblocking peer before creating its client state.
pub fn create_client_from_fd(
    core: ClientBorrow<'_>,
    fd: OwnedFd,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream
        .set_nonblocking(true)
        .unwrap_or_else(|error| crate::fatal!(error, "set peer nonblocking"));
    let stream = tokio::net::UnixStream::from_std(stream)
        .unwrap_or_else(|error| crate::fatal!(error, "register peer stream"));
    create_client(core, AcceptedConnection::new(stream), peers, io)
}

/// Creates a client for an accepted socket; the role owns both until deferred teardown completes.
pub fn create_client(
    core: ClientBorrow<'_>,
    connection: AcceptedConnection,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    server_client_create_inner(core, |client_key| {
        let dispatch = PeerTarget::ServerClient(client_key);
        let peer = peers.add_peer(
            connection,
            dispatch,
            io.io()
                .resources_mut(),
        );
        let credentials = peers
            .peer(peer.id())
            .expect("new client peer disappeared")
            .credential_ids();
        (peer, credentials)
    })
}

/// Ports `server_client_create()` initialization, publishing the registry
/// identity/owner pin before peer registration can refer to it. Then captures
/// peer credentials, allocates ordered deadlines and installs root key-table
/// ownership, initial timestamps and focus without terminal I/O.
fn server_client_create_inner(
    core: ClientBorrow<'_>,
    add_peer: impl FnOnce(ClientKey) -> (PeerSender, (u32, u32)),
) -> ClientKey {
    let client_key = core.with_clients_mut(|clients| clients.insert_client(Box::new(Client::empty())));
    let [repeat_order, click_order, exit_order] = [(); 3].map(|()| {
        core.mux()
            .deadlines()
            .new_deadline_order()
    });
    let (peer, (peer_uid, peer_gid)) = add_peer(client_key);
    let creation_time = Timestamp::now();
    let key_table = KeyTableRef::lookup(core.bindings(), b"root", true).expect("root key table should exist");
    core.with_clients_mut(|clients| {
        let client = clients
            .client_mut(client_key)
            .expect("new client disappeared");
        client.set_registry_identity(core.root(), client_key);
        client
            .input_mut()
            .set_repeat_deadline_order(repeat_order);
        client
            .input_mut()
            .set_click_deadline_order(click_order);
        client
            .peer_identity_mut()
            .set_exit_deadline_order(exit_order);
        client
            .peer_identity_mut()
            .set_peer(peer);
        client
            .peer_identity_mut()
            .set_peer_uid(peer_uid);
        client
            .peer_identity_mut()
            .set_peer_gid(peer_gid);
        client
            .peer_identity_mut()
            .set_creation_time(creation_time);
        client.touch_activity(client.creation_time());
        client.forget_fd();
        client.set_theme_colours([Colour::Default; ThemeColour::COUNT]);
        client.set_theme(ClientTheme::THEME_UNKNOWN);
        client.set_focused(true);
        assert!(
            client
                .set_key_table(key_table)
                .is_none()
        );
        crate::log_debug!("new client {client:p}");
    });
    client_key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::connect_client;
    use crate::client::ClientView;
    use crate::client::ExitReply;
    use crate::client::file::{ClientFiles, FileScope};
    use crate::control::ControlClients;
    use crate::events::{Events, probe};
    use crate::kernel::DeferredFree;
    use crate::kernel::client_flags::ClientFlags;
    use crate::server::server_client_lost;
    use crate::ui::prompt::Prompt;
    use bstr::BString;
    use soma_tmux_ipc::message;
    use std::rc::Rc;

    /// C server-client.c:400,408 frees TTY before final unref; Rust currently waits for close before Closed.
    #[test]
    fn repeated_terminal_loss_waits_for_native_close_before_closed_notice_and_reclaim() {
        use crate::runtime::{ModelLink, UnregisteredResource};
        use std::cell::Cell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = crate::app::core::test_support::test_core();
        let core = root.shared_state();
        let clients = core.client_borrow();
        crate::command::test_support::initialize_options(&core);
        let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = connect_client(&core, &mut driver, socket.into());
        let (terminal, terminal_peer) = UnixStream::pair().unwrap();
        terminal_peer
            .set_nonblocking(true)
            .unwrap();
        let terminal_peer = std::cell::RefCell::new(terminal_peer);
        let (source, progress) = {
            let mut io = driver.io_context();
            let io = io.io();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::fd(terminal.into()), ModelLink::Role)
                .unwrap();
            (
                io.resources()
                    .source(resource)
                    .unwrap(),
                io.resources()
                    .transport_progress(resource)
                    .unwrap(),
            )
        };
        let view = ClientView::new(clients, key);
        view.update(|client| {
            client.identify_name(Some(BString::from("terminal-loss")));
            client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
            client
                .tty_mut()
                .native_mut()
                .register(source, progress);
        });
        let calls = Rc::new(Cell::new(0));
        let callback_calls = Rc::clone(&calls);
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"client-closed",
            probe::sink(move |context| {
                let server = context.server();
                let view = ClientView::new(server.clients(), key);
                assert!(view.read(|client| {
                    client
                        .tty()
                        .native()
                        .is_closed()
                }));
                assert_eq!(
                    terminal_peer
                        .borrow_mut()
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
                assert!(view.read(Client::teardown_started));
                assert!(
                    view.read(Client::peer_sender)
                        .is_some()
                );
                server_client_lost(server, key);
                callback_calls.set(callback_calls.get() + 1);
            }),
        );

        server_client_lost(core.server_borrow(), key);
        server_client_lost(core.server_borrow(), key);

        assert!(view.read(|client| {
            client
                .flags()
                .contains(ClientFlags::DEAD)
        }));
        assert!(!view.read(Client::teardown_started));
        assert!(clients.with_clients(|clients| {
            clients
                .client_keys()
                .contains(&key)
        }));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        assert_eq!(core.deferred_free_turn_cutoff(64), 0);
        assert_eq!(calls.get(), 0);
        driver.dispatch_client_deadlines();
        crate::server::server_client_loop(core.server_borrow(), &mut driver.io_context());
        assert_eq!(calls.get(), 1);
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
    }

    /// C server-client.c:392 clears waits before notices; Rust currently defers the C :393 queue drain.
    #[test]
    fn loss_unblocks_waits_before_notices_without_running_the_queue_inline() {
        use crate::command::queue::cmdq_next;
        use crate::queue::{cmdq_get_command, cmdq_get_error};
        use std::cell::{Cell, RefCell};
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = crate::app::core::test_support::test_core();
        let core = root.shared_state();
        let clients = core.client_borrow();
        crate::command::test_support::initialize_options(&core);
        let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
        crate::config::test_support::finish_loading(&core, &mut driver.io_context());
        for command in
            [b"wait-for loss-channel".as_slice(), b"wait-for -E client-detached", b"wait-for -E client-closed"]
        {
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let view = ClientView::new(clients, key);
            view.update(|client| {
                client.identify_name(Some(BString::from("waiting-client")));
                client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
            });
            ControlClients::new(core.control_borrow())
                .context(key)
                .start();
            let current = Rc::new(Cell::new(None));
            let notices = Rc::new(RefCell::new(Vec::new()));
            // Register observers before the real wait handler installs its event sink.
            let mut observers = Vec::new();
            for name in [b"client-detached".as_slice(), b"client-closed"] {
                let current = Rc::clone(&current);
                let notices = Rc::clone(&notices);
                observers.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        name,
                        probe::sink(move |context| {
                            let server = context.server();
                            let clients = server.clients();
                            assert_eq!(
                                clients
                                    .queue()
                                    .running(crate::queue::QueueOwner::Client(key)),
                                current.get()
                            );
                            assert!(
                                clients.with_clients(|clients| matches!(
                                    clients
                                        .client(key)
                                        .unwrap()
                                        .exit_reply(),
                                    ExitReply::Exit {
                                        status: 0,
                                        ..
                                    }
                                )),
                                "loss drained the queue before its notice"
                            );
                            assert!(!clients.with_clients(|clients| {
                                clients
                                    .client_keys()
                                    .contains(&key)
                            }));
                            server_client_lost(server, key);
                            notices
                                .borrow_mut()
                                .push(BString::from(name));
                        }),
                    ),
                );
            }
            let list = crate::command::parser::parse(core.command_borrow(), command, None).unwrap();
            let item = clients
                .admission()
                .append(Some(key), cmdq_get_command(list, None));
            current.set(Some(item));
            clients
                .admission()
                .append(Some(key), cmdq_get_error(crate::kernel::error::ClientError::ConnectionReadOnly.into()));
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 0);
            assert_eq!(
                clients
                    .queue()
                    .running(crate::queue::QueueOwner::Client(key)),
                None
            );

            server_client_lost(core.server_borrow(), key);
            server_client_lost(core.server_borrow(), key);

            assert_eq!(*notices.borrow(), [BString::from("client-detached"), BString::from("client-closed")]);
            assert!(clients.with_clients(|clients| matches!(
                clients.client(key).unwrap().exit_reply(),
                ExitReply::Exit { status: 0, .. }
            )));
            for observer in observers {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(observer);
            }
            crate::control::control_lifecycle_dispatch(
                core.control_borrow(),
                driver
                    .io_context()
                    .io(),
            );
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);
            assert!(
                clients.with_clients(|clients| matches!(
                    clients
                        .client(key)
                        .unwrap()
                        .exit_reply(),
                    ExitReply::Exit {
                        status: 1,
                        ..
                    }
                )),
                "lost-client continuation must execute"
            );
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
            crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
            assert!(!clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_some()
            }));
        }
        runtime
            .block_on(driver.shutdown())
            .unwrap();
    }

    /// C server-client.c:381,405,441–450 orders prompt/control/FD release; Rust latches reentrant loss once.
    #[test]
    fn reentrant_loss_keeps_identified_fds_and_owner_until_the_control_barrier() {
        use crate::runtime::witness::Descriptor;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{PromptContinuation, PromptResult, continuation::probe::PromptProbe};
        use std::cell::Cell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = crate::app::core::test_support::test_core();
        let core = root.shared_state();
        let clients = core.client_borrow();
        crate::command::test_support::initialize_options(&core);
        let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = connect_client(&core, &mut driver, socket.into());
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
            client
                .identified()
                .replace_stdin(Some(Descriptor::owned(stdin.into())));
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
        });
        ControlClients::new(core.control_borrow())
            .context(key)
            .start();
        let calls = Rc::new(Cell::new(0));
        let callback_calls = Rc::clone(&calls);
        let callback_core = core.clone();
        let prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                    Some(Box::new(move || {
                        callback_calls.set(callback_calls.get() + 1);
                        server_client_lost(callback_core.server_borrow(), key);
                        assert_eq!(
                            callback_core
                                .client_borrow()
                                .with_clients(|clients| clients.client_pins(key)),
                            Some(2)
                        );
                    })),
                ))),
                ..PromptOptions::default()
            },
        );
        core.ui_borrow()
            .with_client_view_mut(key, |view| view.install_prompt(prompt))
            .unwrap();
        let peer = view
            .read(Client::peer_sender)
            .unwrap();

        server_client_lost(core.server_borrow(), key);
        server_client_lost(core.server_borrow(), key);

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
        assert_eq!(core.deferred_free_turn_cutoff(64), 0);
        crate::control::control_lifecycle_dispatch(
            core.control_borrow(),
            driver
                .io_context()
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
        assert_eq!(core.deferred_free_turn_cutoff(64), 0);
        view.release();
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        assert!(clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
        crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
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
        use crate::ui::prompt::{PromptContinuation, PromptResult, continuation::probe::PromptProbe};
        use std::cell::RefCell;
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = crate::app::core::test_support::test_core();
        let core = root.shared_state();
        let clients = core.client_borrow();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
        let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
        let (socket, _socket_peer) = UnixStream::pair().unwrap();
        let key = connect_client(&core, &mut driver, socket.into());
        let view = ClientView::new(clients, key);
        let peer = view
            .read(Client::peer_sender)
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
            client.identify_name(Some(BString::from(b"loss-order")));
            client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
        });
        ControlClients::new(core.control_borrow())
            .context(key)
            .start();
        let prompt_core = core.clone();
        let prompt_log = Rc::clone(&log);
        let prompt_peer = peer.clone();
        let prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                    Some(Box::new(move || {
                        prompt_core
                            .client_borrow()
                            .with_clients(|clients| {
                                let client = clients
                                    .client(key)
                                    .unwrap();
                                assert!(client.teardown_started());
                                assert!(
                                    client
                                        .flags()
                                        .contains(ClientFlags::DEAD)
                                );
                                assert!(
                                    prompt_core
                                        .ui_borrow()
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
                        prompt_core
                            .mux_borrow()
                            .with_registry(|_| ());
                        assert_eq!(
                            ClientFiles::new(prompt_core.client_borrow()).keys(FileScope::Client(key)),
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
        core.ui_borrow()
            .with_client_view_mut(key, |view| view.install_prompt(prompt))
            .unwrap();
        for (name, entry) in
            [(b"client-detached".as_slice(), "ClientDetached"), (b"client-closed".as_slice(), "ClientClosed")]
        {
            let notification_log = Rc::clone(&log);
            let notification_peer = peer.clone();
            Events::new(
                core.events_borrow()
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
                            assert!(client.teardown_started());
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

        server_client_lost(core.server_borrow(), key);
        server_client_lost(core.server_borrow(), key);

        assert!(
            peer.send(&message::Ready.encode(), None)
                .is_err()
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        assert_eq!(core.deferred_free_turn_cutoff(64), 0);
        assert_eq!(*log.borrow(), ["latched prompt on_free before detach", "ClientDetached", "ClientClosed"]);
        let mut file_budget = 64;
        assert_eq!(core.pop_file_done(&mut file_budget), Some(file));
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
            assert!(
                clients
                    .client(key)
                    .unwrap()
                    .teardown_started()
            );
            assert!(
                !clients
                    .client_keys()
                    .contains(&key)
            );
            assert_eq!(clients.client_pins(key), Some(2));
        });
        core.mux_borrow()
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
            core.control_borrow(),
            driver
                .io_context()
                .io(),
        );
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        log.borrow_mut()
            .push("control barrier pin released");
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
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

    mod creation {
        use super::*;
        use std::cell::Cell;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        /// Given an inherited blocking socket, when registered, then it becomes nonblocking and owns a client pin.
        #[test]
        fn inherited_socket_becomes_a_nonblocking_client_peer() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let observed = stream
                .try_clone()
                .unwrap();
            assert!(
                !rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
            );
            // When
            let key = connect_client(&core, &mut driver, stream.into());
            // Then
            assert!(
                rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(key)),
                Some(1)
            );
            assert!(
                core.client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(key)
                            .is_some()
                    })
            );
        }

        /// Given a peer factory, when a client is created, then identity is published before peer registration.
        #[test]
        fn identity_precedes_peer_registration() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let registered = Cell::new(None);

            // When
            let result = catch_unwind(AssertUnwindSafe(|| {
                server_client_create_inner(clients, |key| {
                    assert!(
                        clients.with_clients(|clients| clients
                            .client(key)
                            .is_some()),
                        "peer saw no client"
                    );
                    registered.set(Some(key));
                    panic!("stop before registering a real peer");
                });
            }));

            // Then
            assert!(result.is_err(), "fixture unexpectedly registered a real peer");
            let key = registered
                .get()
                .expect("peer registration did not run");
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1), "owner pin missing");
            assert_eq!(
                clients.with_clients(|clients| clients.client_keys()),
                [key],
                "the registered client must already be in dispatch order"
            );
        }
    }
}
