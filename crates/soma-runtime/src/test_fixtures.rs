use std::future::poll_fn;
use std::io;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use soma_slots::slot_map::SlotMap;
use tokio::task::JoinSet;

use crate::flow;
use crate::flow::core_flow_state::IoTaskExit;
use crate::flow::data_entry_receiver::DataEntryReceiver;
use crate::flow::data_entry_sender::DataEntrySender;
use crate::flow::write_protocol::ResourceEpoch;
use crate::identity::{IoEpoch, ResourceId};
use crate::io_context::IoContext;
use crate::io_resources::io_resources::IoResources;
use crate::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use crate::native_endpoint::native_endpoint::NativeEndpoint;

/// Issues a first-generation identity from an independent resource store.
pub(crate) fn resource(slot: u32) -> ResourceId {
    assert_ne!(slot, 0, "test resource slot is nonzero");
    let mut resources = SlotMap::<ResourceId, ()>::new();
    for _ in 1..slot {
        resources.insert(());
    }
    resources.insert(())
}

/// Pairs an issued resource identity with a nonzero I/O epoch.
pub(crate) fn source(slot: u32, epoch: u64) -> ResourceEpoch {
    ResourceEpoch::new(resource(slot), IoEpoch::new(epoch).expect("test epoch is nonzero"))
}

/// Test table mirroring the role's family names and order, so a census here covers what the role's does.
#[cfg(soma_internal_resource_probe)]
pub(crate) const OWNER_FAMILIES: [super::census::resource_census::OwnerFamily; 12] = [
    super::census::resource_census::OwnerFamily::new("resources"),
    super::census::resource_census::OwnerFamily::new("public-flow"),
    super::census::resource_census::OwnerFamily::new("endpoint"),
    super::census::resource_census::OwnerFamily::new("control"),
    super::census::resource_census::OwnerFamily::new("job"),
    super::census::resource_census::OwnerFamily::new("file"),
    super::census::resource_census::OwnerFamily::new("peer"),
    super::census::resource_census::OwnerFamily::new("tty"),
    super::census::resource_census::OwnerFamily::new("transit"),
    super::census::resource_census::OwnerFamily::new("transport-locals"),
    super::census::resource_census::OwnerFamily::new("owner-channels"),
    super::census::resource_census::OwnerFamily::new("scm-rights"),
];

/// A role-owned endpoint with the same nonblocking descriptor setup as production creation.
pub(crate) fn pending_endpoint(fd: OwnedFd, read_enabled: bool, write_enabled: bool) -> Box<NativeEndpoint> {
    Box::new(NativeEndpoint::create(fd, read_enabled, write_enabled))
}

/// Opens a PTY master and slave without close-on-exec or controlling-terminal acquisition.
pub(crate) fn open_pty() -> io::Result<(OwnedFd, OwnedFd)> {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    let master = openpt(flags)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let slave = ioctl_tiocgptpeer(&master, flags)?;
    Ok((master, slave))
}

/// The role driver's endpoint path and nothing else: resource table, ready queue, one dispatch turn, waiting for readiness.
pub(crate) struct EndpointHarness {
    resources: IoResources,
    tasks: JoinSet<IoTaskExit>,
    data_sender: DataEntrySender,
    // Retain the receiving half so the fixture's data route stays open.
    _data_receiver: DataEntryReceiver,
    endpoint_ready: Arc<EndpointReadyQueue>,
    turn_requested: bool,
}

impl EndpointHarness {
    /// Creates an empty resource table, data route and endpoint readiness queue.
    pub(crate) fn start() -> io::Result<Self> {
        let (data_sender, data_receiver) = flow::data_entry_receiver::data_entry();
        Ok(Self {
            resources: IoResources::default(),
            tasks: JoinSet::new(),
            data_sender,
            _data_receiver: data_receiver,
            endpoint_ready: Arc::default(),
            turn_requested: false,
        })
    }

    /// Borrows the fixture's runtime facilities without any application state.
    pub(crate) fn io_context(&mut self) -> HarnessIo<'_> {
        HarnessIo(IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.turn_requested,
        ))
    }

    /// Dispatches at most the entry queue length so requeued readiness waits for the next turn.
    pub(crate) fn dispatch_endpoint_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoResources, ResourceEpoch),
    ) -> usize {
        let cutoff = self
            .endpoint_ready
            .len();
        let mut dispatched = 0;
        while dispatched < cutoff {
            let Some(source) = self
                .endpoint_ready
                .pop()
            else {
                break;
            };
            dispatch(&mut self.resources, source);
            dispatched += 1;
        }
        dispatched
    }

    /// Consumes an explicitly requested turn or waits until an endpoint queues readiness.
    pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
        if self.turn_requested {
            self.turn_requested = false;
            return Ok(());
        }
        poll_fn(|context| {
            self.endpoint_ready
                .poll_ready(context)
        })
        .await;
        Ok(())
    }

    /// Aborts all fixture tasks and waits until every task has been joined.
    pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
        self.tasks
            .abort_all();
        while self
            .tasks
            .join_next()
            .await
            .is_some()
        {}
        Ok(())
    }
}

/// A temporary runtime I/O view matching the endpoint tests' existing borrowing shape.
pub(crate) struct HarnessIo<'a>(IoContext<'a>);

impl<'a> HarnessIo<'a> {
    /// Borrows the wrapped runtime context for one synchronous endpoint operation.
    pub(crate) fn io(&mut self) -> &mut IoContext<'a> {
        &mut self.0
    }
}
