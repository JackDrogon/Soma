use super::client_state::ClientState;
use crate::kernel::model_key::ClientKey;
use crate::tty::driver::{TtyDriverEvent, TtyTerminalCause};

/// TTY event dispatch over stable client identities, ending each borrow before key or output dispatch.
pub struct ClientTtyEvents<'a> {
    clients: &'a ClientState,
    key: ClientKey,
}

impl ClientTtyEvents<'_> {
    /// Routes one TTY event to its epoch-matched client after ending the lookup borrow.
    pub fn dispatch_event(
        clients: &ClientState,
        event: TtyDriverEvent,
        mut next_key: impl FnMut(ClientKey) -> bool,
        mut block_output: impl FnMut(ClientKey),
        mut lost_client: impl FnMut(ClientKey),
    ) {
        let source = match &event {
            TtyDriverEvent::Input {
                source,
                ..
            }
            | TtyDriverEvent::Ack {
                source,
                ..
            }
            | TtyDriverEvent::Terminal {
                source,
                ..
            } => *source,
        };
        let key = {
            clients.assert_registry_unborrowed();
            let clients = clients
                .registry()
                .borrow();
            clients
                .client_keys()
                .into_iter()
                .find(|&key| {
                    let client = clients
                        .client(key)
                        .expect("active client disappeared");
                    client
                        .tty()
                        .native()
                        .source()
                        == Some(source)
                })
        };
        if let Some(key) = key {
            ClientTtyEvents {
                clients,
                key,
            }
            .handle(event, &mut next_key, &mut block_output, &mut lost_client);
        }
    }

    /// Applies one epoch-matched event to a registered client: feeds/parses
    /// input, accounts redraw acknowledgements before block checks, or starts
    /// loss on an unsolicited terminal failure. Cancellation/requested stops
    /// do not restart teardown; key and output dispatch run after borrows end.
    fn handle(
        &self,
        event: TtyDriverEvent,
        next_key: &mut impl FnMut(ClientKey) -> bool,
        block_output: &mut impl FnMut(ClientKey),
        lost_client: &mut impl FnMut(ClientKey),
    ) {
        match event {
            TtyDriverEvent::Input {
                bytes,
                ..
            } => {
                {
                    let mut clients = self
                        .clients
                        .registry()
                        .borrow_mut();
                    let client = clients
                        .client_mut(self.key)
                        .expect("TTY client disappeared");
                    client
                        .tty_mut()
                        .feed_input(&bytes);
                }
                while next_key(self.key) {}
            }
            TtyDriverEvent::Ack {
                bytes,
                ..
            } => {
                let check_block = {
                    let mut clients = self
                        .clients
                        .registry()
                        .borrow_mut();
                    let client = clients
                        .client_mut(self.key)
                        .expect("TTY client disappeared");
                    client.acknowledge_redraw(bytes)
                };
                if check_block {
                    block_output(self.key);
                }
            }
            TtyDriverEvent::Terminal {
                cause,
                ..
            } => {
                if matches!(cause, TtyTerminalCause::Cancelled) {
                    return;
                }
                let requested_stop = {
                    self.clients
                        .assert_registry_unborrowed();
                    let clients = self
                        .clients
                        .registry()
                        .borrow();
                    let client = clients
                        .client(self.key)
                        .expect("TTY client disappeared");
                    client
                        .tty()
                        .native()
                        .stop_intent()
                };
                if requested_stop.is_none() {
                    lost_client(self.key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ClientView;
    use crate::client::test_support::create_client_from_fd;
    use crate::kernel::DeferredFree;
    use crate::kernel::client_flags::ClientFlags;
    use crate::runtime::{ModelLink, UnregisteredResource};
    use crate::server::{server_client_dispatch, server_client_loop};
    use crate::tty::{TtyFlags, TtyOutputCommand};
    use crate::ui::prompt::Prompt;
    use std::rc::Rc;

    mod tty_dispatch {
        use super::*;
        use crate::kernel::identity::{IoEpoch, ResourceId};
        use crate::runtime::flow::{ResourceEpoch, TransitBytes, TransportProgress};

        /// Given a reused resource with a newer epoch, stale events must not reach any operation.
        #[test]
        fn stale_epoch_events_do_not_invoke_key_output_or_loss_operations() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let key = crate::client::test_support::register_test_client(&core, b"tty-epoch");
            let resource = ResourceId::new(1, 1).unwrap();
            let stale = ResourceEpoch::new(resource, IoEpoch::INITIAL);
            let current = ResourceEpoch::new(
                resource,
                IoEpoch::INITIAL
                    .checked_next()
                    .unwrap(),
            );
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .native_mut()
                    .register(current, Rc::new(TransportProgress::default()));
            });

            for event in [
                TtyDriverEvent::Input {
                    source: stale,
                    bytes: TransitBytes::hold(b"key".to_vec()),
                },
                TtyDriverEvent::Ack {
                    source: stale,
                    bytes: 1,
                },
                TtyDriverEvent::Terminal {
                    source: stale,
                    cause: TtyTerminalCause::Eof,
                },
            ] {
                ClientTtyEvents::dispatch_event(
                    clients.clients(),
                    event,
                    |_| panic!("stale epoch decoded a key"),
                    |_| panic!("stale epoch blocked output"),
                    |_| panic!("stale epoch started client loss"),
                );
            }

            clients.with_clients(|clients| {
                let tty = clients
                    .client(key)
                    .unwrap()
                    .tty();
                assert!(
                    tty.input()
                        .is_empty(),
                    "stale input reached the key buffer"
                );
                assert_eq!(
                    tty.native()
                        .source(),
                    Some(current)
                );
            });
        }

        /// Given terminal failure and peer EOF in one turn, when events precede the close drive,
        /// then DEAD retains the active owner and only Closed permits prompt teardown and final unpin.
        #[test]
        fn terminal_failure_and_peer_eof_keep_the_owner_pinned_until_the_driver_closes() {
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
            for name in [b"extended-keys".as_slice(), b"clear-on-attach"] {
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
            }
            let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = create_client_from_fd(&core, socket.into(), &mut driver.io_context());
            let (terminal, mut terminal_peer) = UnixStream::pair().unwrap();
            terminal_peer
                .set_nonblocking(true)
                .unwrap();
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
                client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
                client
                    .tty_mut()
                    .native_mut()
                    .register(source, progress);
            });
            let log = Rc::new(RefCell::new(Vec::new()));
            let callback_core = core.clone();
            let callback_log = Rc::clone(&log);
            let ui = core.ui_borrow();
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                        Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                        Some(Box::new(move || {
                            callback_core
                                .client_borrow()
                                .with_clients(|clients| {
                                    let client = clients
                                        .client(key)
                                        .unwrap();
                                    assert!(
                                        client
                                            .tty()
                                            .native()
                                            .is_closed()
                                    );
                                    assert!(client.teardown_started());
                                    assert!(
                                        clients
                                            .client_keys()
                                            .contains(&key)
                                    );
                                    assert_eq!(clients.client_pins(key), Some(1));
                                });
                            callback_core
                                .mux_borrow()
                                .with_registry(|_| ());
                            assert_eq!(std::io::Read::read(&mut terminal_peer, &mut [0]).unwrap(), 0);
                            callback_log
                                .borrow_mut()
                                .push("Closed before prompt on_free");
                        })),
                    ))),
                    ..PromptOptions::default()
                },
            );
            ui.with_client_view_mut(key, |view| view.install_prompt(prompt))
                .unwrap();
            let mut io = driver.io_context();
            let (_, events, _, _) = io.tty_task_parts();
            let events = events.clone();
            events
                .try_send(TtyDriverEvent::Terminal {
                    source,
                    cause: TtyTerminalCause::Failed(std::io::ErrorKind::BrokenPipe, None),
                })
                .unwrap_or_else(|_| panic!("terminal queue full"));

            driver.dispatch_tty_events();
            server_client_dispatch(
                core.server_borrow(),
                key,
                None,
                driver
                    .io_context()
                    .process_io(),
            );

            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD)
                );
                assert!(!client.teardown_started());
                assert!(
                    !client
                        .tty()
                        .native()
                        .is_closed()
                );
                assert!(
                    ui.with_client_view(key, |view| view
                        .prompt()
                        .is_some())
                        .unwrap()
                );
                assert!(
                    clients
                        .client_keys()
                        .contains(&key)
                );
                assert_eq!(clients.client_pins(key), Some(1));
            });
            assert_eq!(core.deferred_free_turn_cutoff(64), 0);
            assert!(
                log.borrow()
                    .is_empty()
            );
            log.borrow_mut()
                .push("DEAD and peer EOF retained owner");

            driver.dispatch_client_deadlines();
            server_client_loop(core.server_borrow(), &mut driver.io_context());

            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            assert_eq!(*log.borrow(), ["DEAD and peer EOF retained owner", "Closed before prompt on_free"]);
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
        }

        /// Given pending redraw bytes, when an oversized ack and cancellation arrive, then neither blocks output nor tears down the client.
        #[test]
        fn redraw_ack_saturates_and_cancellation_does_not_restart_teardown() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let clients = core.client_borrow();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let source = ResourceEpoch::new(ResourceId::new(1, 1).unwrap(), IoEpoch::INITIAL);
            let key = crate::control::test_support::queued_client(core);
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"draw"));
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                assert_eq!(client.finish_redraw(), 4, "redraw did not charge its output");
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::NO_BLOCK);
                client
                    .tty_mut()
                    .native_mut()
                    .register(source, std::rc::Rc::new(crate::runtime::flow::TransportProgress::default()));
            });
            let mut io = driver.io_context();
            let (_, events, _, _) = io.tty_task_parts();
            let events = events.clone();
            events
                .try_send(TtyDriverEvent::Ack {
                    source,
                    bytes: 12,
                })
                .unwrap_or_else(|_| panic!("ack queue full"));
            events
                .try_send(TtyDriverEvent::Terminal {
                    source,
                    cause: TtyTerminalCause::Cancelled,
                })
                .unwrap_or_else(|_| panic!("terminal queue full"));

            // When
            driver.dispatch_tty_events();

            // Then
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                assert!(client.acknowledge_redraw(0), "oversized ack retained a redraw charge");
                assert!(
                    client
                        .tty()
                        .flags()
                        .contains(TtyFlags::NO_BLOCK),
                    "redraw ack attempted output blocking"
                );
                assert!(
                    !client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "cancelled event started teardown"
                );
            });
            assert!(
                clients.with_clients(|clients| clients
                    .client_keys()
                    .contains(&key)),
                "cancelled event detached the client"
            );
        }
    }
}
