use crate::app::core::test_support::test_core;
use crate::app::{CoreOwner, core::CoreState};
use crate::client::test_support::register_test_client;
use crate::config::options::OptionDef;
use crate::kernel::identity::{IoEpoch, ResourceId};
use crate::kernel::model_key::ClientKey;
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer, TransportProgress, data_entry};
use crate::runtime::{DeadlineOwner, IoResources, ModelLink, UnregisteredResource};
use crate::tty::Tty;
use crate::tty::client_tty::tty_driver::TtyTransport;
use crate::tty::driver::{tty_event_channel, tty_output_channel};
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

pub(crate) struct Fixture {
    core: CoreOwner,
    tty: Box<Tty>,
    client: ClientKey,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let core = test_core();
        let handle = core.handle();
        let key = register_test_client(&core, b"tty-deadline-test");

        let mut tty = Box::new(Tty::new());
        tty.set_client_identity(handle, key);
        let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
        let source = ResourceEpoch::new(resource, IoEpoch::INITIAL);
        let progress = Rc::new(TransportProgress::default());
        tty.native_mut()
            .register(source, Rc::clone(&progress));
        core.client_borrow()
            .with_clients_mut(|clients| {
                let terminal = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                terminal.set_client_identity(handle, key);
                terminal
                    .native_mut()
                    .register(source, progress);
            });
        Self {
            core,
            tty,
            client: key,
        }
    }

    pub(crate) fn core(&self) -> &CoreOwner {
        &self.core
    }

    pub(crate) fn client_key(&self) -> ClientKey {
        self.client
    }

    pub(crate) fn with_tty<R>(&mut self, use_tty: impl FnOnce(&CoreState, &mut Tty) -> R) -> R {
        use_tty(&self.core, &mut self.tty)
    }

    pub(crate) fn tty(&self) -> &Tty {
        &self.tty
    }

    /// Borrows registered terminal fields for key/deadline setup and state assertions only.
    pub(crate) fn with_registered_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
        self.core
            .client_borrow()
            .with_clients_mut(|clients| {
                use_tty(
                    clients
                        .client_mut(self.client)
                        .unwrap()
                        .tty_mut(),
                )
            })
    }

    pub(crate) fn tty_mut(&mut self) -> &mut Tty {
        &mut self.tty
    }

    pub(super) fn owner(&self) -> DeadlineOwner {
        self.tty
            .native()
            .deadline_owner()
            .expect("test TTY has no resource epoch")
    }
}

/// Flushes queued bytes through the production transport to an owned socket, outside the registry borrow.
pub(crate) fn tty_bytes(core: &CoreState, key: ClientKey) -> Vec<u8> {
    let runtime = crate::runtime::build_current_thread().expect("TTY output runtime");
    runtime.block_on(async {
        let (stream, mut reader) = UnixStream::pair().expect("TTY output socket");
        stream
            .set_nonblocking(true)
            .expect("nonblocking TTY output");
        reader
            .set_nonblocking(true)
            .expect("nonblocking TTY reader");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(stream.into()), ModelLink::Role)
            .expect("register TTY output socket");
        let source = resources
            .source(resource)
            .expect("TTY output epoch");
        let progress = resources
            .transport_progress(resource)
            .expect("TTY output progress");
        let (sender, receiver) = tty_output_channel();
        let length = core
            .client_borrow()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("TTY output client");
                let tty = client.tty_mut();
                let length = tty.output_len();
                tty.native_mut()
                    .connect_output(sender, Rc::clone(&progress));
                tty.submit_output();
                length
            });
        if length == 0 {
            return Vec::new();
        }
        let lease = resources
            .try_lease_pollable(resource)
            .expect("lease TTY output socket");
        let (events, _receiver) = tty_event_channel();
        let (cancel, cancelled) = tokio::sync::watch::channel(false);
        let (data, _data_receiver) = data_entry();
        let transport = TtyTransport::new(
            source,
            lease,
            receiver,
            events,
            cancelled,
            progress,
            ResourceFlowProducer::new(source, data),
        )
        .run();
        tokio::pin!(transport);
        let read = async {
            let mut bytes = Vec::with_capacity(length);
            let mut buffer = [0; 4096];
            while bytes.len() < length {
                match reader.read(&mut buffer) {
                    Ok(0) => panic!("TTY output socket closed before all bytes arrived"),
                    Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        tokio::task::yield_now().await;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => panic!("TTY output read: {error}"),
                }
            }
            bytes
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {
                _ = &mut transport => panic!("TTY output transport exited before all bytes arrived"),
                bytes = read => {
                    cancel.send(true).expect("stop TTY output transport");
                    transport.await;
                    bytes
                }
            }
        })
        .await
        .expect("TTY output deadline")
    })
}

pub(crate) fn drawing_core() -> CoreOwner {
    let core = test_core();
    let extended_keys = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
    let globals = core
        .mux_borrow()
        .globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(extended_keys, None);
    core
}
