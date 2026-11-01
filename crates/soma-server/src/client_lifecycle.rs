use soma_client::lifecycle;
use soma_kernel::model_key::ClientKey;
use soma_process::process_io::ProcessIo;
use soma_tmux_transport::accepted_connection::AcceptedConnection;
use soma_tmux_transport::peers::Peers;

use super::server_borrow::ServerBorrow;

/// Creates client storage and its presentation companion before the accepted peer can be dispatched.
/// Port of `server_client_create()`; registration does not perform terminal I/O.
pub fn create(
    server: ServerBorrow<'_>,
    connection: AcceptedConnection,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> ClientKey {
    let key = lifecycle::create_client(server.clients(), connection, peers, io);
    initialize_view(server, key);
    key
}

/// Finishes client creation for accepted and inherited peers with the same ordered presentation setup.
pub fn initialize_view(server: ServerBorrow<'_>, key: ClientKey) {
    let mux = server.mux();
    let ui = server.ui();
    // Step 1: finish the six-token creation sequence after repeat, click and exit.
    let [status, message, cycle] = [(); 3].map(|()| {
        mux.deadlines()
            .new_deadline_order()
    });
    ui.views()
        .register(key);
    // Step 2: initialize the companion before any peer frame or status redraw can run.
    ui.with_client_and_view_mut(key, |client, view| {
        view.set_status_deadline_order(status);
        view.set_message_deadline_order(message);
        client.set_format_cycle_deadline_order(cycle);
        client.reset_status_entries();
        view.status_line_mut()
            .init(
                ui,
                client
                    .tty()
                    .size()
                    .width,
            );
    })
    .expect("new client and view are registered");
}

/// Reclaims unpinned client storage at the driver's deferred-free boundary.
/// Port of `server_client_free()`: scene, queue, client owners, then presentation owners.
pub fn free_deferred(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let ui = server.ui();
    // Step 1: release the cached scene outside storage borrows, before the command queue.
    let scene = clients.with_clients(|clients| {
        let references = clients
            .client_pins(key)
            .expect("client model registration missing");
        soma_platform::log_debug!("free client {key:#x} ({references} references)");
        ui.with_client_view_mut(key, |view| view.take_redraw_scene())
            .expect("deferred client view disappeared")
    });
    drop(scene);
    clients
        .queue()
        .remove_client_queue(key);
    // Step 2: release terminal/input owners before taking the companion, never from Drop.
    let owner = clients.with_clients_mut(|clients| clients.remove_client(key));
    if let Some(owner) = owner {
        drop(
            server
                .control()
                .store()
                .take(key),
        );
        owner.release_owner(clients.tty());
        let view = ui
            .views()
            .take(key);
        drop(view);
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures as S;

    mod references {
        use soma_client::client_view::ClientView;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_kernel::model_key::ClientKey;

        use super::S;
        use crate::server_borrow::ServerBorrow;

        /// A detached client with the active-list owner's initial pin and no I/O resources.
        fn retained_client(server: ServerBorrow<'_>) -> ClientKey {
            let clients = server.clients();
            let key = S::register_client(server, b"retained", Default::default(), None);
            clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(key), "new client was not active");
            });
            key
        }

        /// Given a retained client, when its final pin is released, then storage stays live until deferred free.
        #[test]
        fn final_release_queues_reclaim_without_removing_storage() {
            use crate::client_lifecycle;
            // Given
            let fixture = S::ServerFixture::new();
            let key = retained_client(fixture.borrow());
            let clients = fixture
                .borrow()
                .clients();
            let deferred = fixture
                .borrow()
                .mux()
                .deferred_frees();
            ClientView::new(clients, key).retain();

            // When / Then
            ClientView::new(clients, key).release();
            assert_eq!(deferred.turn_cutoff(64), 0, "nonfinal release queued reclaim");
            ClientView::new(clients, key).release();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            assert!(
                clients.with_clients(|clients| clients
                    .client(key)
                    .is_some()),
                "storage vanished early"
            );
            let mut cutoff = deferred.turn_cutoff(64);
            assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
            assert_eq!(deferred.pop(&mut cutoff), None, "reclaim was queued twice");

            client_lifecycle::free_deferred(fixture.borrow(), key);
            assert!(
                clients.with_clients(|clients| clients
                    .client(key)
                    .is_none()),
                "reclaim kept storage"
            );
        }

        /// Given a detached client, when deferred free runs, then client storage is gone and both stores are usable.
        #[test]
        fn deferred_free_reclaims_client_and_leaves_model_registry_usable() {
            use crate::client_lifecycle;
            // Given
            let fixture = S::ServerFixture::new();
            let key = retained_client(fixture.borrow());
            ClientView::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            )
            .release();
            let deferred = fixture
                .borrow()
                .mux()
                .deferred_frees();
            let mut cutoff = deferred.turn_cutoff(64);
            assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));

            // When
            client_lifecycle::free_deferred(fixture.borrow(), key);

            // Then
            assert!(
                fixture
                    .borrow()
                    .clients()
                    .with_clients(|clients| clients
                        .client(key)
                        .is_none()),
                "reclaim kept storage"
            );
            assert!(
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|models| {
                        models
                            .first_session_key()
                            .is_none()
                    })
            );
        }
    }

    mod key_tables {
        use soma_client::client::Client;
        use soma_client::client_view::{ClientView, remove_key_table};

        use super::S;

        /// C server-client.c:118,431 and key-bindings.c:173: switching/freeing releases the client owner, not snapshots.
        #[test]
        fn switching_and_freeing_release_client_table_owners_before_the_last_snapshot() {
            use std::rc::Rc;

            use soma_kernel::key::key::Key;
            use soma_language::cmd_list::CmdList;

            use crate::client_lifecycle;

            let fixture = S::ServerFixture::new();
            let clients = fixture
                .borrow()
                .clients();
            for free_client in [false, true] {
                let key = fixture
                    .ui()
                    .client(b"release");
                let client = ClientView::new(clients, key);
                let commands = Rc::new(CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    fixture
                        .borrow()
                        .mux()
                        .widths(),
                ));
                let retained_commands = Rc::downgrade(&commands);
                clients
                    .bindings()
                    .add(
                        fixture
                            .borrow()
                            .formats()
                            .characters(),
                        b"release",
                        Key::from_char('x'),
                        None,
                        false,
                        Some(commands),
                    );
                client.set_key_table(Some(b"release"));
                let snapshot = client
                    .read(Client::key_table_ref)
                    .unwrap();
                assert!(clients.with_clients_mut(|clients| clients.detach_client(key)));
                remove_key_table(clients, b"release");

                if free_client {
                    client.release();
                    client_lifecycle::free_deferred(fixture.borrow(), key);
                    assert!(clients.with_clients(|clients| {
                        clients
                            .client(key)
                            .is_none()
                    }));
                } else {
                    client.set_key_table(None);
                }

                assert!(
                    snapshot
                        .table()
                        .binding_cloned(Key::from_char('x'))
                        .is_some()
                );
                assert_eq!(retained_commands.strong_count(), 1);
                drop(snapshot);
                assert!(
                    retained_commands
                        .upgrade()
                        .is_none(),
                    "the client leaked its retired table owner"
                );
            }
        }
    }

    mod ownership {
        use std::cell::Cell;
        use std::io;

        use soma_client::file::client_file_registry::FileScope;
        use soma_client::file::client_files::{ClientFiles, FileCompletionEvent};

        use super::S;

        /// C file.c:147–164 delivers Done while pinned, removes the file, then unrefs the client's last owner.
        #[test]
        fn terminal_delivery_removes_the_file_before_deferred_client_reclaim() {
            use std::os::unix::net::UnixStream;

            use soma_client::file::client_files::FileAdmission;
            use soma_kernel::deferred_free::DeferredFree;
            use soma_runtime::runtime_startup;

            use crate::{client_lifecycle, client_loss};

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
            let client = io.connect(&fixture, socket.into());
            let calls = Cell::new(0);
            let files = ClientFiles::new(clients);
            let FileAdmission::Admitted {
                file: key,
                ..
            } = files.read(Some(client), b"/pending-loss", true)
            else {
                panic!("pending read was refused")
            };
            files.cancel(key);
            client_loss::server_client_lost(fixture.borrow(), client);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            let mut completion = files
                .begin_completion(key)
                .unwrap();
            assert_eq!(completion.client(), Some(client));
            let FileCompletionEvent::Done {
                result,
                ..
            } = completion
                .event_mut()
                .take()
                .unwrap()
            else {
                panic!("loss received a nonterminal file event")
            };
            assert_eq!(
                result
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::Interrupted
            );
            assert_eq!(files.keys(FileScope::Client(client)), [key]);
            assert_eq!(files.keys(FileScope::Client(client)), [key]);
            clients.with_clients_mut(|clients| {
                assert_eq!(clients.client_pins(client), Some(1));
                assert!(
                    !clients
                        .client_keys()
                        .contains(&client)
                );
            });
            let deferred = fixture
                .borrow()
                .mux()
                .deferred_frees();
            assert_eq!(deferred.turn_cutoff(64), 0);
            assert!(
                files
                    .begin_completion(key)
                    .is_none()
            );
            calls.set(calls.get() + 1);
            files.finish_completion(key);

            assert_eq!(calls.get(), 1);
            assert!(
                files
                    .begin_completion(key)
                    .is_none()
            );
            assert!(
                files
                    .keys(FileScope::Client(client))
                    .is_empty()
            );
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(0));
            let mut cutoff = deferred.turn_cutoff(64);
            assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(client)));
            assert_eq!(deferred.pop(&mut cutoff), None);
            assert!(clients.with_clients(|clients| {
                clients
                    .client(client)
                    .is_some()
            }));
            client_lifecycle::free_deferred(fixture.borrow(), client);
            assert!(!clients.with_clients(|clients| {
                clients
                    .client(client)
                    .is_some()
            }));
        }
    }

    #[test]
    fn loss_releases_prompt_once_and_keeps_view_until_deferred_owner_release() {
        use std::rc::Rc;

        use soma_client::client_view::ClientView;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_language::cmd_list::CmdList;
        use soma_language::list_group_issuer::ListGroupIssuer;
        use soma_queue::prepared_command::PreparedCommand;
        use soma_runtime::runtime_startup;
        use soma_text::width::width_table::WidthTable;
        use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::status::prompt_spec::StatusPromptSpec;
        use soma_ui::status::view::StatusView;
        use tokio::net;

        use super::*;
        use crate::client_loss;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let mut io = S::ServerIoFixture::new();
        let (socket, _peer) = net::UnixStream::pair().unwrap();
        let (mut io, peers) = io.io_context_and_peers();
        let key = create(fixture.borrow(), AcceptedConnection::new(socket), peers, io.process_io());
        let ui = fixture
            .borrow()
            .ui();
        let clients = fixture
            .borrow()
            .clients();
        // The prompt owns the only strong command-block reference; its weak handle witnesses release.
        let commands = Rc::new(CmdList::new(&ListGroupIssuer::default(), &Rc::new(WidthTable::default())));
        let captured = Rc::downgrade(&commands);
        let mut prepared = PreparedCommand::default();
        prepared.set_commands(Some(commands));
        prepared.set_retained_client(Some(
            clients
                .pins()
                .retain(key),
        ));
        let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
            Box::new(prepared),
            PromptFlags::empty(),
            Default::default(),
            None,
            Vec::new(),
            0,
            Vec::new(),
        ));
        let (_, fire) = StatusView::new(ui).set_prompt(
            key,
            StatusPromptSpec {
                target: None,
                message: Some(b"release"),
                input: None,
                flags: PromptFlags::empty(),
                kind: Default::default(),
            },
            continuation,
            None,
        );
        assert!(fire.is_none());
        ClientView::new(clients, key).retain();
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(3));
        assert!(
            captured
                .upgrade()
                .is_some()
        );

        let server = fixture.borrow();
        client_loss::server_client_lost(server, key);
        client_loss::server_client_lost(server, key);
        assert!(
            captured
                .upgrade()
                .is_none()
        );
        assert_eq!(
            ui.with_client_view(key, |view| view
                .prompt()
                .is_none()),
            Some(true)
        );
        assert_eq!(ui.with_client_view(key, |_| ()), Some(()));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        ClientView::new(clients, key).release();
        let deferred = fixture
            .borrow()
            .mux()
            .deferred_frees();
        let mut cutoff = deferred.turn_cutoff(64);
        assert_eq!(deferred.pop(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut cutoff), None);

        free_deferred(server, key);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
        assert_eq!(ui.with_client_view(key, |_| ()), None);
        assert!(
            ui.views()
                .take(key)
                .is_none()
        );
        assert!(
            captured
                .upgrade()
                .is_none()
        );
    }
}
