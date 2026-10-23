use super::{Client, ClientBorrow, ClientView};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::ClientError;
use crate::kernel::error::Result;
use crate::kernel::model_key::ClientKey;
use crate::kernel::model_key::SessionKey;
use crate::mux::session::SessionTime;
use crate::platform::log::LogBytes;
use crate::runtime::IoContext;
use crate::runtime::witness::Descriptor;
use crate::runtime::{QuiesceIntent, UnregisteredResource};
use crate::text::c_string_bytes;
use crate::tty::features::{TerminalFeatures, tty_get_features};
use bstr::BString;
use nix::unistd::Pid;
use std::os::fd::{AsRawFd, OwnedFd};

/// Committed identify facts; connection starts control or installs the transferred terminal input next.
pub enum IdentifiedClient {
    Control,
    Terminal(Option<crate::runtime::witness::Descriptor<std::os::fd::OwnedFd>>),
}

/// A successfully initialized terminal; connection calls server-side resize before publishing identity.
#[must_use]
pub struct InstalledTerminal;

impl InstalledTerminal {
    /// Marks the resized terminal ready, then closes identify stdout at the original handoff point.
    pub fn finish(self, client: &ClientView<'_>) {
        client.update(|client| {
            client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
            client
                .identified()
                .replace_stdout(None);
        });
    }
}

/// Identification commits client fields separately from descriptor registration and notifications.
pub struct ClientIdentify<'a> {
    client: ClientView<'a>,
}

impl<'a> ClientIdentify<'a> {
    /// Binds identify handling to a retained client; no registry guard survives this constructor.
    pub fn new(core: ClientBorrow<'a>, key: ClientKey) -> Self {
        Self {
            client: ClientView::new(core, key),
        }
    }

    /// Reports whether identity has already been committed, before any further field is accepted.
    pub fn is_identified(&self) -> bool {
        self.client
            .read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::IDENTIFIED)
            })
    }

    /// Adds the reported feature bits without discarding unknown bits.
    pub fn features(&self, features: i32) {
        let features = TerminalFeatures::from_bits_retain(features);
        let names = tty_get_features(features);
        self.client
            .update(|client| {
                client
                    .terminal_mut()
                    .add_features(features);
                crate::log_debug!(
                    "client {:#x} IDENTIFY_FEATURES {}",
                    self.client
                        .key(),
                    LogBytes::new(&names)
                );
            });
    }

    /// Applies the legacy 32-bit flags, already sign-extended as C assigns its `int` to the 64-bit set.
    pub fn flags(&self, flags: ClientFlags) {
        // C logs the original `int`; its low 32 bits print the same `%#x` text.
        let logged = flags.bits() as u32;
        self.client
            .update(|client| {
                client.apply_flags(flags, ClientFlags::empty());
                crate::log_debug!(
                    "client {:#x} IDENTIFY_FLAGS {logged:#x}",
                    self.client
                        .key()
                );
            });
    }

    /// Applies the full-width reported flags without discarding unknown bits.
    pub fn long_flags(&self, flags: ClientFlags) {
        self.client
            .update(|client| {
                client.apply_flags(flags, ClientFlags::empty());
                crate::log_debug!(
                    "client {:#x} IDENTIFY_LONGFLAGS {:#x}",
                    self.client
                        .key(),
                    flags.bits()
                );
            });
    }

    /// Owns the reported terminal name without requiring UTF-8.
    pub fn term(&self, name: &[u8]) {
        let name = BString::from(name);
        self.client
            .update(|client| {
                crate::log_debug!(
                    "client {:#x} IDENTIFY_TERM {}",
                    self.client
                        .key(),
                    LogBytes::new(&name)
                );
                client
                    .terminal_mut()
                    .set_term_name(name);
            });
    }

    /// Appends a capability to the client's own terminal description snapshot.
    pub fn terminfo(&self, capability: &[u8]) {
        let capability = BString::from(capability);
        self.client
            .update(|client| {
                crate::log_debug!(
                    "client {:#x} IDENTIFY_TERMINFO {}",
                    self.client
                        .key(),
                    LogBytes::new(&capability)
                );
                client
                    .terminal_mut()
                    .push_term_cap(capability);
            });
    }

    /// Owns the reported terminal path for identity naming at completion.
    pub fn ttyname(&self, name: &[u8]) {
        let name = BString::from(name);
        self.client
            .update(|client| {
                crate::log_debug!(
                    "client {:#x} IDENTIFY_TTYNAME {}",
                    self.client
                        .key(),
                    LogBytes::new(&name)
                );
                client
                    .terminal_mut()
                    .set_ttyname(name);
            });
    }

    /// Falls back to HOME (or `/`) when the reported working directory lacks execute access.
    pub fn cwd(&self, cwd: &[u8]) {
        let client = &self.client;
        let cwd = BString::from(cwd);
        let accessible = rustix::fs::access(c_string_bytes(&cwd), rustix::fs::Access::EXEC_OK).is_ok();
        let home = if accessible {
            None
        } else {
            let home = client
                .core()
                .home();
            Some(
                home.get()
                    .unwrap_or_else(|| BString::from("/")),
            )
        };
        client.update(|client| {
            crate::log_debug!(
                "client {:#x} IDENTIFY_CWD {}",
                self.client
                    .key(),
                LogBytes::new(&cwd)
            );
            client.set_cwd(Some(home.unwrap_or(cwd)));
        });
    }

    /// Owns the latest identified stdin, closing any previous descriptor; `None` clears the slot.
    pub fn stdin(&self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.client
            .update(|client| {
                let fd = descriptor
                    .as_ref()
                    .map_or(-1, |descriptor| descriptor.as_raw_fd());
                client
                    .identified()
                    .replace_stdin(descriptor);
                crate::log_debug!(
                    "client {:#x} IDENTIFY_STDIN {fd}",
                    self.client
                        .key()
                );
            });
    }

    /// Owns the latest identified stdout, closing any previous descriptor; `None` clears the slot.
    pub fn stdout(&self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.client
            .update(|client| {
                let fd = descriptor
                    .as_ref()
                    .map_or(-1, |descriptor| descriptor.as_raw_fd());
                client
                    .identified()
                    .replace_stdout(descriptor);
                crate::log_debug!(
                    "client {:#x} IDENTIFY_STDOUT {fd}",
                    self.client
                        .key()
                );
            });
    }

    /// Accepts only entries containing `=`, without changing the existing environment for other entries.
    pub fn environ(&self, entry: &[u8]) {
        let entry = BString::from(entry);
        self.client
            .update(|client| {
                if entry.contains(&b'=') {
                    client
                        .environ_mut()
                        .put(&entry, false);
                }
                crate::log_debug!(
                    "client {:#x} IDENTIFY_ENVIRON {}",
                    self.client
                        .key(),
                    LogBytes::new(&entry)
                );
            });
    }

    /// Records the reported process ID before completion chooses a fallback client name.
    pub fn client_pid(&self, pid: i32) {
        let pid = Pid::from_raw(pid);
        self.client
            .update(|client| {
                client
                    .peer_identity_mut()
                    .set_pid(pid);
                crate::log_debug!(
                    "client {:#x} IDENTIFY_CLIENTPID {pid}",
                    self.client
                        .key()
                );
            });
    }

    /// Finalizes identity before connection starts transport, publishes client-created and starts configuration.
    pub fn finish(&self) -> IdentifiedClient {
        let client = &self.client;
        // Step 1: commit the visible identity before control/TTY startup can observe it.
        let control = client.update(|client| {
            client.apply_flags(ClientFlags::IDENTIFIED, ClientFlags::empty());
            if client
                .term_name()
                .is_none_or(|name| name.is_empty())
            {
                client
                    .terminal_mut()
                    .set_term_name(BString::from(b"unknown"));
            }
            let terminal_name = match client.tty_name() {
                b"" => None,
                name => Some(BString::from(name)),
            };
            client.identify_name(terminal_name);
            client
                .flags()
                .contains(ClientFlags::CONTROL)
        });
        // Step 2: transfer stdin into the selected transport before releasing identify stdout.
        if control {
            return IdentifiedClient::Control;
        }
        IdentifiedClient::Terminal(client.update(|client| {
            client
                .identified()
                .take_stdin()
        }))
    }
}

/// Registers identify stdin and initializes its TTY; connection calls server-side resize before finishing handoff.
/// Failed initialization closes identify stdout here; successful initialization returns its handoff token.
/// # Errors
/// Resource admission failure closes the rejected stdin and leaves stdout untouched.
/// # Panics
/// A freshly registered resource must expose its epoch, progress and descriptor.
pub fn install_identified_terminal(
    client: &ClientView<'_>,
    stdin: Option<crate::runtime::witness::Descriptor<std::os::fd::OwnedFd>>,
    io: &mut IoContext<'_>,
) -> Result<Option<InstalledTerminal>> {
    let Some(stdin) = stdin else { return Ok(None) };
    // Step 1: register stdin before initializing the terminal from its descriptor.
    let descriptor = stdin.release_ownership();
    let raw_fd = descriptor.as_raw_fd();
    let resource = match io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor))
    {
        Ok(resource) => resource,
        Err(error) => {
            drop(error.into_resource());
            return Err(ClientError::ConnectionMessageInvalid.into());
        }
    };
    let source = io
        .resources()
        .source(resource)
        .expect("new TTY root has no epoch");
    let progress = io
        .resources()
        .transport_progress(resource)
        .expect("new TTY root has no transport progress");
    let descriptor = io
        .resources()
        .descriptor(resource)
        .expect("new TTY root has no descriptor");
    let initialized = client.update(|client| {
        client
            .peer_identity_mut()
            .set_fd(raw_fd);
        let native = client
            .tty_mut()
            .native_mut();
        native.register(source, progress);
        client
            .tty_mut()
            .initialize_from_fd(descriptor)
            .is_ok()
    });
    if initialized {
        return Ok(Some(InstalledTerminal));
    }
    // Step 2: failed initialization retains the client-side quiesce and stdout-close order.
    let _ = io
        .resources_mut()
        .begin_quiesce(resource, QuiesceIntent::Close);
    let _ = io
        .resources_mut()
        .finish_quiesce(resource);
    client.update(Client::forget_fd);
    client.update(|client| {
        client
            .identified()
            .replace_stdout(None)
    });
    Ok(None)
}

/// Called by connection after publishing client-created: expires paste, then returns whether this client
/// starts configuration in the same identify frame.
/// Client-created observers may have changed the client, which must still be registered.
pub fn finish_identified_client(client: &ClientView<'_>) -> bool {
    let core = client.core();
    let key = client.key();
    // Step 1: expire paste before testing the surviving client's startup eligibility.
    let now = core
        .clock()
        .now();
    let start_config = client.update(|client| {
        if client
            .flags()
            .intersects(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING)
            && client
                .input_mut()
                .paste_expired(now)
        {
            crate::log_debug!("{}: paste time limit exceeded", LogBytes::new(client.name()));
            client.apply_flags(ClientFlags::empty(), ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING);
        }
        !client
            .flags()
            .contains(ClientFlags::EXIT)
    });
    // Step 2: connection starts configuration immediately when the surviving first client is eligible.
    start_config
        && !core
            .config()
            .is_finished()
        && core.with_clients(|clients| {
            clients
                .client_keys()
                .first()
                .copied()
        }) == Some(key)
}

/// Marks the resized client for redraw and reports its current attachment without notifying observers.
pub fn redraw_resized_client(client: &ClientView<'_>) -> bool {
    client
        .core()
        .with_registry_and_clients_mut(|models, clients| {
            let attached = clients
                .client_session(models, client.key())
                .is_some();
            if let Some(client) = clients.client_mut(client.key()) {
                client.request_redraw();
            }
            attached
        })
}

/// Clears suspension before checking fd/session, then commits client activity, startup intent and redraw.
/// Returns the activity sample for server size recalculation and subsequent session propagation.
pub fn resume_client(client: &ClientView<'_>) -> Option<(SessionKey, SessionTime)> {
    let core = client.core();
    let key = client.key();
    core.with_registry_and_clients_mut(|models, clients| {
        let session = clients
            .client_session(models, key)
            .and_then(|session| session.key());
        let client = clients
            .client_mut(key)
            .expect("waking client disappeared");
        if !client
            .flags()
            .contains(ClientFlags::SUSPENDED)
        {
            return None;
        }
        client.resume();
        client.fd()?;
        let session = session?;
        let now = SessionTime::now();
        client.touch_activity(now);
        client
            .tty_mut()
            .request_start();
        client.request_redraw();
        Some((session, now))
    })
}

#[cfg(test)]
mod tests {
    mod client_identify {
        use bstr::BStr;
        use std::io::{ErrorKind, Read};
        use std::os::fd::{AsRawFd, OwnedFd};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use super::super::{BString, Client, ClientIdentify};
        #[cfg(soma_internal_resource_probe)]
        use crate::runtime::test_support::live_counts;
        use crate::runtime::witness::Descriptor;
        use crate::tmux_transport::PeerMessage;
        use crate::tmux_transport::test_support::received_message;
        use soma_tmux_ipc::{FrameHeader, MessageType, WIRE_HEADER_LEN};

        mod messages {
            use super::*;

            /// Given executable, non-executable and missing paths, when cwd is identified, then access decides fallback.
            #[test]
            fn cwd_requires_execute_access_without_requiring_a_directory() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let _entered = runtime.enter();
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let _driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let key = crate::control::test_support::queued_client(&core);
                let clients = core.client_borrow();
                let fallback = clients
                    .home()
                    .get()
                    .unwrap_or_else(|| BString::from("/"));
                for (path, executable) in
                    [(b"/".as_slice(), true), (b"/bin/sh", true), (b"/dev/null", false), (b"", false)]
                {
                    // When
                    ClientIdentify::new(clients, key).cwd(path);
                    // Then
                    let actual = clients.with_clients(|clients| {
                        let client = clients
                            .client(key)
                            .unwrap();
                        client
                            .cwd()
                            .map(|cwd| cwd.to_owned())
                    });
                    let expected = if executable {
                        BString::from(path)
                    } else {
                        fallback.clone()
                    };
                    assert_eq!(actual, Some(expected), "path={path:?}");
                }
            }

            /// Given a fresh client, when term identification contains non-UTF-8 bytes, then they survive exactly.
            #[test]
            fn terminal_bytes_survive() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let _entered = runtime.enter();
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let _driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let key = crate::control::test_support::queued_client(&core);
                let clients = core.client_borrow();
                // When / Then
                ClientIdentify::new(clients, key).term(b"x-\xff");
                assert_eq!(
                    clients.with_clients(|clients| {
                        let client = clients
                            .client(key)
                            .unwrap();
                        client
                            .term_name()
                            .map(BStr::to_owned)
                    }),
                    Some(BString::from(b"x-\xff"))
                );
            }
        }

        struct IdentifyingClient {
            client: Client,
        }

        impl IdentifyingClient {
            fn new() -> Self {
                let mut client = Client::empty();
                client.forget_fd();
                Self {
                    client,
                }
            }

            /// Deliver one identification message carrying `descriptor`, or none
            /// at all, and report the raw number the server logged.
            fn identify(&mut self, slot: Slot, descriptor: Option<UnixStream>) -> i32 {
                let mut message = identify_message(descriptor);
                let descriptor = message.take_descriptor();
                let logged = descriptor
                    .as_ref()
                    .map_or(-1, |descriptor| descriptor.as_raw_fd());
                let identified = self
                    .client
                    .identified();
                match slot {
                    Slot::Stdin => identified.replace_stdin(descriptor),
                    Slot::Stdout => identified.replace_stdout(descriptor),
                }
                assert!(
                    message
                        .take_descriptor()
                        .is_none(),
                    "the carrier must be left with nothing to close"
                );
                drop(message);
                logged
            }

            fn take(&mut self, slot: Slot) -> Option<Descriptor<OwnedFd>> {
                match slot {
                    Slot::Stdin => self
                        .client
                        .identified()
                        .take_stdin(),
                    Slot::Stdout => self
                        .client
                        .identified()
                        .take_stdout(),
                }
            }

            fn holds(&mut self, slot: Slot) -> bool {
                let descriptor = self.take(slot);
                let held = descriptor.is_some();
                let identified = self
                    .client
                    .identified();
                match slot {
                    Slot::Stdin => identified.replace_stdin(descriptor),
                    Slot::Stdout => identified.replace_stdout(descriptor),
                }
                held
            }
        }

        #[derive(Clone, Copy)]
        enum Slot {
            Stdin,
            Stdout,
        }

        /// One `MSG_IDENTIFY_STDIN`/`STDOUT` frame as the dispatch delivers it:
        /// no payload, and the descriptor owned by the message until a consumer
        /// takes it.
        fn identify_message(descriptor: Option<UnixStream>) -> PeerMessage {
            received_message(
                FrameHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_STDIN),
                    encoded_len: WIRE_HEADER_LEN as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                &[],
                descriptor.map(|descriptor| Descriptor::owned(OwnedFd::from(descriptor))),
            )
        }

        fn socket_pair() -> (UnixStream, UnixStream) {
            UnixStream::pair().expect("failed to create an identify socket pair")
        }

        fn assert_open(peer: &mut UnixStream) {
            peer.set_nonblocking(true)
                .expect("failed to make the identify peer nonblocking");
            let error = peer
                .read(&mut [0_u8; 1])
                .expect_err("the descriptor was closed while the client still owned it");
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
        }

        fn assert_closed(peer: &mut UnixStream) {
            peer.set_nonblocking(false)
                .expect("failed to make the identify peer blocking");
            peer.set_read_timeout(Some(Duration::from_secs(5)))
                .expect("failed to bound the identify peer read");
            assert_eq!(
                peer.read(&mut [0_u8; 1])
                    .expect("identify peer read failed"),
                0,
                "the descriptor was reported closed but the peer saw no EOF"
            );
        }

        /// Either arrival order leaves the client owning both descriptors, because
        /// each message fills its own slot.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn both_identify_orders_leave_the_client_owning_both_descriptors() {
            for order in [[Slot::Stdin, Slot::Stdout], [Slot::Stdout, Slot::Stdin]] {
                let baseline = live_counts().descriptors;
                let mut client = IdentifyingClient::new();
                let (first, mut first_peer) = socket_pair();
                let (second, mut second_peer) = socket_pair();

                client.identify(order[0], Some(first));
                client.identify(order[1], Some(second));
                assert_eq!(live_counts().descriptors, baseline + 2);
                assert!(client.holds(Slot::Stdin) && client.holds(Slot::Stdout));
                assert_open(&mut first_peer);
                assert_open(&mut second_peer);

                drop(client);
                assert_eq!(live_counts().descriptors, baseline);
                assert_closed(&mut first_peer);
                assert_closed(&mut second_peer);
            }
        }

        /// A second `MSG_IDENTIFY_STDIN` still wins, as it does upstream, but the
        /// descriptor it displaces is closed here instead of being left open with
        /// nothing naming it.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn a_repeated_identify_closes_the_descriptor_it_replaces() {
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (first, mut first_peer) = socket_pair();
            let (second, mut second_peer) = socket_pair();

            client.identify(Slot::Stdin, Some(first));
            client.identify(Slot::Stdin, Some(second));
            assert_eq!(
                live_counts().descriptors,
                baseline + 1,
                "the replaced descriptor is still being counted"
            );
            assert_closed(&mut first_peer);
            assert_open(&mut second_peer);

            drop(client);
            assert_closed(&mut second_peer);
            assert_eq!(live_counts().descriptors, baseline);
        }

        /// A message with no descriptor empties the slot, and emptying it is what
        /// closes whatever was there: nothing would name it afterwards.
        #[test]
        fn an_identify_without_a_descriptor_closes_the_one_it_clears() {
            for slot in [Slot::Stdin, Slot::Stdout] {
                #[cfg(soma_internal_resource_probe)]
                let baseline = live_counts().descriptors;
                let mut client = IdentifyingClient::new();
                let (descriptor, mut peer) = socket_pair();

                assert!(client.identify(slot, Some(descriptor)) >= 0);
                assert_eq!(
                    client.identify(slot, None),
                    -1,
                    "a message with no descriptor logs -1, as upstream does"
                );
                assert!(!client.holds(slot));
                #[cfg(soma_internal_resource_probe)]
                assert_eq!(live_counts().descriptors, baseline);
                assert_closed(&mut peer);
            }
        }

        /// Handing a descriptor to a native owner must not close it: the TTY
        /// resource and the control endpoints both take the bare descriptor and
        /// witness it themselves from there.
        #[test]
        fn handing_a_descriptor_on_leaves_it_open_for_its_new_owner() {
            #[cfg(soma_internal_resource_probe)]
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (stdin, mut peer) = socket_pair();
            client.identify(Slot::Stdin, Some(stdin));

            let handed_on = client
                .take(Slot::Stdin)
                .expect("identification parked no descriptor")
                .release_ownership();
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(
                live_counts().descriptors,
                baseline,
                "a handed-over descriptor must stop being counted here"
            );
            assert_open(&mut peer);

            drop(handed_on);
            assert_closed(&mut peer);
        }

        /// Why these descriptors are witnessed instead of read out of the client:
        /// a client can leave every table that names it while still holding what
        /// identification gave it, and a walk over those tables would report zero.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn a_descriptor_outliving_its_client_is_still_counted() {
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (stdin, mut peer) = socket_pair();
            client.identify(Slot::Stdin, Some(stdin));

            // The client is gone from anything that could be walked, but the
            // descriptor it never handed on is still open.
            let orphaned = client.take(Slot::Stdin);
            drop(client);
            assert_eq!(
                live_counts().descriptors,
                baseline + 1,
                "a retained descriptor must survive the loss of its owner table"
            );
            assert_open(&mut peer);

            drop(orphaned);
            assert_eq!(live_counts().descriptors, baseline);
            assert_closed(&mut peer);
        }
    }

    use super::*;
    use crate::client::test_support;

    mod command_errors {
        use super::{ClientError, ClientFlags, ClientView, test_support};
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::kernel::error::Error;

        /// Given a read-only command callback, when its queue runs, then it reports once and fails.
        #[test]
        fn read_only_failure_reported() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let client = crate::control::test_support::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let list =
                    crate::command::parser::parse(core.command_borrow(), b"set-buffer refused", None).unwrap();
                CommandQueues::new(core.command_borrow()).queue_binding(
                    &list,
                    None,
                    Some(client),
                    None,
                    None,
                    crate::command::queue::BindingPolicy {
                        repeat: false,
                        read_only: true,
                    },
                );
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                // When
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // Then
                let replies = crate::control::test_support::replies(&core, client);
                assert_eq!(
                    replies
                        .iter()
                        .filter(|line| line.as_slice() == b"client is read-only")
                        .count(),
                    1,
                    "{replies:?}"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given two clients, when an error is queued for one, then only that client exits.
        #[test]
        fn an_error_exits_only_its_command_client() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
            let failed = test_support::register_test_client(&core, b"failed");
            let other = test_support::register_test_client(&core, b"other");

            // When
            ClientView::new(core.client_borrow(), failed)
                .queue_command_error(Error::from(ClientError::ConnectionCommandTooLong));

            // Then
            assert!(ClientView::new(core.client_borrow(), failed).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert!(!ClientView::new(core.client_borrow(), other).read(|client| {
                client
                    .flags()
                    .contains(ClientFlags::EXIT)
            }));
            assert_eq!(cmdq_next(core.command_borrow(), Some(failed), &mut driver.io_context()), 1);
        }
    }
}
