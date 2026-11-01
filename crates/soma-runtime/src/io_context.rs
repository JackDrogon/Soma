use std::future::Future;
use std::sync::Arc;

use tokio::task::{AbortHandle, JoinSet};

use crate::flow::core_flow_state::IoTaskExit;
use crate::flow::data_entry_sender::DataEntrySender;
use crate::io_resources::io_resources::{IoResources, TaskMetadata, TrackTaskError};
use crate::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use crate::witness::lifetime::watch;

/// Borrows the runtime facilities for one synchronous operation, without any domain owner or role root.
///
/// # Examples
///
/// ```
/// use soma_runtime::io_context::IoContext;
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
/// # use soma_runtime::flow::data_entry_receiver::data_entry;
/// # use std::sync::Arc;
/// # use tokio::task::JoinSet;
/// # let mut resources = IoResources::default();
/// # let mut tasks = JoinSet::new();
/// # let (sender, _receiver) = data_entry();
/// # let ready = Arc::new(EndpointReadyQueue::default());
/// let mut turn_requested = false;
/// {
///     let mut io =
///         IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
///     io.request_core_turn();
/// }
/// assert!(turn_requested);
/// assert!(tasks.is_empty());
/// ```
pub struct IoContext<'a> {
    resources: &'a mut IoResources,
    tasks: &'a mut JoinSet<IoTaskExit>,
    data_sender: &'a DataEntrySender,
    endpoint_ready: &'a Arc<EndpointReadyQueue>,
    turn_requested: &'a mut bool,
}

impl<'a> IoContext<'a> {
    /// Assembles disjoint runtime borrows without transferring ownership or cloning routes.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use tokio::task::JoinSet;
    ///
    /// let mut resources = IoResources::default();
    /// let mut tasks = JoinSet::new();
    /// let (sender, mut receiver) = data_entry();
    /// let ready = Arc::new(EndpointReadyQueue::default());
    /// let mut turn_requested = false;
    /// {
    ///     let io = IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    ///     assert_eq!(
    ///         io.resources()
    ///             .tracked_task_count(),
    ///         0
    ///     );
    ///     assert_eq!(Arc::strong_count(&ready), 1);
    /// }
    /// assert!(!turn_requested);
    /// drop(sender);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
    /// ```
    pub fn new(
        resources: &'a mut IoResources,
        tasks: &'a mut JoinSet<IoTaskExit>,
        data_sender: &'a DataEntrySender,
        endpoint_ready: &'a Arc<EndpointReadyQueue>,
        turn_requested: &'a mut bool,
    ) -> Self {
        Self {
            resources,
            tasks,
            data_sender,
            endpoint_ready,
            turn_requested,
        }
    }

    /// Borrows resource epochs and descriptor leases owned by this role.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, _receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let mut turn_requested = false;
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// let io = IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    /// let source = io.resources().source(resource).unwrap();
    /// assert_eq!(source.resource(), resource);
    /// assert_eq!(source.epoch().get(), 1);
    /// ```
    pub const fn resources(&self) -> &IoResources {
        self.resources
    }

    /// Exclusively borrows the role's resource lifecycle and task metadata table.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, _receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let mut turn_requested = false;
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let resource = {
    ///     let mut io =
    ///         IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    ///     io.resources_mut()
    ///         .try_register(UnregisteredResource::fd(socket.into()))
    ///         .unwrap()
    /// };
    /// assert_eq!(
    ///     resources
    ///         .source(resource)
    ///         .unwrap()
    ///         .resource(),
    ///     resource
    /// );
    /// ```
    pub fn resources_mut(&mut self) -> &mut IoResources {
        self.resources
    }

    /// Splits the facilities needed to admit a fused endpoint without cloning its ready queue.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, _receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let mut turn_requested = false;
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut io = IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    /// let mut endpoint = NativeEndpoint::create(socket.into(), true, true);
    /// let (resources, endpoint_ready) = io.resources_and_endpoint_ready();
    /// assert!(Arc::ptr_eq(endpoint_ready, &ready));
    /// endpoint.open(resources, endpoint_ready);
    /// let source = endpoint.source().unwrap();
    /// assert_eq!(endpoint_ready.pop(), Some(source));
    /// assert_eq!(resources.source(source.resource()).unwrap(), source);
    /// NativeEndpoint::begin_close_set(resources, &mut [&mut endpoint]).unwrap();
    /// ```
    pub fn resources_and_endpoint_ready(&mut self) -> (&mut IoResources, &Arc<EndpointReadyQueue>) {
        (self.resources, self.endpoint_ready)
    }

    /// Splits task admission facilities so domain transports can borrow their own event routes separately.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, _receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let mut turn_requested = false;
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut io = IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    /// let (table, route, joins) = io.task_parts();
    /// assert!(std::ptr::eq(route, &sender));
    /// assert!(joins.is_empty());
    /// let resource = table.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// assert_eq!(io.resources().source(resource).unwrap().resource(), resource);
    /// ```
    pub fn task_parts(&mut self) -> (&mut IoResources, &DataEntrySender, &mut JoinSet<IoTaskExit>) {
        (self.resources, self.data_sender, self.tasks)
    }

    /// Requests one non-waiting role turn; repeated requests coalesce until consumed.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// # use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, _receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// let mut turn_requested = false;
    /// {
    ///     let mut io =
    ///         IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    ///     io.request_core_turn();
    ///     io.request_core_turn();
    /// }
    /// assert!(turn_requested);
    /// ```
    pub fn request_core_turn(&mut self) {
        *self.turn_requested = true;
    }

    /// Clones the bounded write-progress route; the returned sender owns its channel hold.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    /// # use std::sync::Arc;
    /// # use tokio::task::JoinSet;
    /// # let mut resources = IoResources::default();
    /// # let mut tasks = JoinSet::new();
    /// # let (sender, mut receiver) = data_entry();
    /// # let ready = Arc::new(EndpointReadyQueue::default());
    /// # let mut turn_requested = false;
    /// let route = {
    ///     let io = IoContext::new(&mut resources, &mut tasks, &sender, &ready, &mut turn_requested);
    ///     io.data_entry()
    /// };
    /// drop(sender);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// drop(route);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
    /// ```
    pub fn data_entry(&self) -> DataEntrySender {
        self.data_sender
            .clone()
    }

    /// Reserves metadata before spawning and tracking a future in the role-owned join set.
    /// Admission failure drops the future without spawning; no other admission may interleave.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_context::IoContext;
    /// use soma_runtime::io_resources::io_resources::IoResources;
    /// use soma_runtime::io_resources::io_resources::IoTaskKind;
    /// use soma_runtime::io_resources::io_resources::TaskMetadata;
    /// use soma_runtime::io_resources::io_resources::TrackTaskError;
    /// use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// use soma_runtime::flow::core_flow_state::IoTaskExit;
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::write_protocol::TerminalCause;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// use tokio::task::{JoinSet, LocalSet};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(LocalSet::new().run_until(async {
    /// # let mut resources = IoResources::default();
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// # let (sender, _receiver) = data_entry();
    /// # let producer = ResourceFlowProducer::new(source, sender);
    /// # let exit = IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained));
    /// let mut tasks = JoinSet::new();
    /// let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
    /// let admitted = IoContext::try_spawn_io_task(&mut resources, &mut tasks, metadata, async move { exit });
    /// assert!(admitted.is_ok());
    /// assert_eq!(resources.tracked_task_count(), 1);
    /// let duplicate = IoContext::try_spawn_io_task(
    ///     &mut resources, &mut tasks, metadata, std::future::pending::<IoTaskExit>(),
    /// );
    /// assert!(matches!(duplicate, Err(TrackTaskError::Resource)));
    /// assert_eq!(tasks.len(), 1);
    /// let (task, exit) = tasks.join_next_with_id().await.unwrap().unwrap();
    /// resources.observe_task_exit(task, exit).unwrap();
    /// assert_eq!(resources.tracked_task_count(), 0);
    /// # }));
    /// ```
    pub fn try_spawn_io_task<F>(
        resources: &mut IoResources,
        tasks: &mut JoinSet<IoTaskExit>,
        metadata: TaskMetadata,
        future: F,
    ) -> Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        resources.try_reserve_task(metadata)?;
        let handle = tasks.spawn_local(watch(future));
        resources.track_reserved_task(handle.id(), metadata);
        Ok(handle)
    }
}
