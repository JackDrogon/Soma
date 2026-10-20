use std::future::Future;
use std::sync::Arc;

use tokio::task::{AbortHandle, JoinSet};

use crate::runtime::flow::{DataEntrySender, IoTaskExit};
use crate::runtime::witness::watch;
use crate::runtime::{EndpointReadyQueue, IoResources, TaskMetadata, TrackTaskError};

/// Borrows the runtime facilities for one synchronous operation, without any domain owner or role root.
pub struct IoContext<'a> {
    resources: &'a mut IoResources,
    tasks: &'a mut JoinSet<IoTaskExit>,
    data_sender: &'a DataEntrySender,
    endpoint_ready: &'a Arc<EndpointReadyQueue>,
    peer_ready: &'a Arc<EndpointReadyQueue>,
    turn_requested: &'a mut bool,
}

impl<'a> IoContext<'a> {
    /// Assembles disjoint runtime borrows without transferring ownership or cloning routes.
    pub fn new(
        resources: &'a mut IoResources,
        tasks: &'a mut JoinSet<IoTaskExit>,
        data_sender: &'a DataEntrySender,
        endpoint_ready: &'a Arc<EndpointReadyQueue>,
        peer_ready: &'a Arc<EndpointReadyQueue>,
        turn_requested: &'a mut bool,
    ) -> Self {
        Self {
            resources,
            tasks,
            data_sender,
            endpoint_ready,
            peer_ready,
            turn_requested,
        }
    }

    /// Borrows resource epochs and descriptor leases owned by this role.
    pub const fn resources(&self) -> &IoResources {
        self.resources
    }

    /// Exclusively borrows the role's resource lifecycle and task metadata table.
    pub fn resources_mut(&mut self) -> &mut IoResources {
        self.resources
    }

    /// Splits the facilities needed to admit a fused endpoint without cloning its ready queue.
    pub fn resources_and_endpoint_ready(&mut self) -> (&mut IoResources, &Arc<EndpointReadyQueue>) {
        (self.resources, self.endpoint_ready)
    }

    /// Splits the runtime facilities needed to admit a fused peer at its process owner.
    pub fn resources_and_peer_ready(&mut self) -> (&mut IoResources, &Arc<EndpointReadyQueue>) {
        (self.resources, self.peer_ready)
    }

    /// Splits task admission facilities so domain transports can borrow their own event routes separately.
    pub fn task_parts(&mut self) -> (&mut IoResources, &DataEntrySender, &mut JoinSet<IoTaskExit>) {
        (self.resources, self.data_sender, self.tasks)
    }

    /// Requests one non-waiting role turn; repeated requests coalesce until consumed.
    pub fn request_core_turn(&mut self) {
        *self.turn_requested = true;
    }

    /// Clones the bounded write-progress route; the returned sender owns its channel hold.
    pub fn data_entry(&self) -> DataEntrySender {
        self.data_sender
            .clone()
    }

    /// Reserves metadata before spawning and tracking a future in the role-owned join set.
    /// Admission failure drops the future without spawning; no other admission may interleave.
    pub fn try_spawn_io_task<F>(
        resources: &mut IoResources,
        tasks: &mut JoinSet<IoTaskExit>,
        metadata: TaskMetadata,
        future: F,
    ) -> std::result::Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        resources.try_reserve_task(metadata)?;
        let handle = tasks.spawn_local(watch(future));
        resources.track_reserved_task(handle.id(), metadata);
        Ok(handle)
    }
}
