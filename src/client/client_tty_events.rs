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
    use crate::client::test_support::ClientFixture;
    use std::rc::Rc;

    mod tty_dispatch {
        use super::*;
        use crate::runtime::flow::{TransitBytes, TransportProgress};
        use crate::runtime::test_support;
        use crate::tty::test_support::tty;

        /// Given a reused resource with a newer epoch, stale events must not reach any operation.
        #[test]
        fn stale_epoch_events_do_not_invoke_key_output_or_loss_operations() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let key = fixture.client(b"tty-epoch");
            let resource = test_support::resource(1);
            let stale = test_support::resource_epoch(resource, test_support::INITIAL_EPOCH);
            let current =
                test_support::resource_epoch(resource, test_support::next_epoch(test_support::INITIAL_EPOCH));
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
                assert!(tty::input(tty).is_empty(), "stale input reached the key buffer");
                assert_eq!(
                    tty.native()
                        .source(),
                    Some(current)
                );
            });
        }
    }
}
