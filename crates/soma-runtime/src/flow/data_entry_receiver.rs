use std::task;

use tokio::sync::mpsc;

use super::DATA_ENTRY_MESSAGE_CAPACITY;
use super::data_entry_sender::DataEntrySender;
use super::write_protocol::DataFact;

/// Nonblocking queue observation, distinguishing temporary emptiness from final disconnection.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
///
/// let (sender, mut receiver) = data_entry();
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
/// drop(sender);
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
/// ```
pub enum TryDataEntry {
    /// One published write acknowledgement was removed from the queue for driver consumption.
    Ready(DataFact),
    /// No fact is queued now, but a producer can still publish one later.
    Empty,
    /// The queue is drained and disconnected, so no further acknowledgement can arrive.
    Closed,
}

/// Driver-owned exclusive consumer of write acknowledgements from resource tasks.
/// Consuming a fact advances protocol state separately from observing that task's join result.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// # use soma_runtime::io_resources::io_resources::IoResources;
/// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # runtime.block_on(async {
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// # let source = resources.source(resource).unwrap();
/// let (sender, mut receiver) = data_entry();
/// let mut producer = ResourceFlowProducer::new(source, sender);
/// producer.report_write(4).await.unwrap();
/// drop(producer);
/// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
/// assert_eq!(fact.physical_offset().get(), 4);
/// assert_eq!(resources.observe_data(fact), Ok(Some(false)));
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
/// # });
/// ```
pub struct DataEntryReceiver {
    receiver: mpsc::Receiver<DataFact>,
}

impl DataEntryReceiver {
    /// Poll for progress; pending registers the driver waker and `None` means the closed queue is drained.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// use std::task::{Context, Poll, Waker};
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// let mut cx = Context::from_waker(Waker::noop());
    /// assert!(receiver.poll_recv(&mut cx).is_pending());
    /// producer.report_write(3).await.unwrap();
    /// let Poll::Ready(Some(fact)) = receiver.poll_recv(&mut cx) else { panic!("missing fact") };
    /// assert_eq!(fact.physical_offset().get(), 3);
    /// drop(producer);
    /// assert!(matches!(receiver.poll_recv(&mut cx), Poll::Ready(None)));
    /// # });
    /// ```
    pub fn poll_recv(&mut self, cx: &mut task::Context<'_>) -> task::Poll<Option<DataFact>> {
        self.receiver
            .poll_recv(cx)
    }

    /// Take one fact without waiting, preserving the empty-versus-disconnected distinction.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// producer.report_write(2).await.unwrap();
    /// let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else { panic!("missing fact") };
    /// assert_eq!(fact.physical_offset().get(), 2);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
    /// drop(producer);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
    /// # });
    /// ```
    pub fn try_recv_entry(&mut self) -> TryDataEntry {
        match self
            .receiver
            .try_recv()
        {
            Ok(fact) => TryDataEntry::Ready(fact),
            Err(mpsc::error::TryRecvError::Empty) => TryDataEntry::Empty,
            Err(mpsc::error::TryRecvError::Disconnected) => TryDataEntry::Closed,
        }
    }

    /// Number of published acknowledgements still queued, excluding producers' outstanding permits.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, mut receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender);
    /// assert_eq!(receiver.queued(), 0);
    /// producer.report_write(3).await.unwrap();
    /// assert_eq!(receiver.queued(), 1);
    /// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));
    /// assert_eq!(receiver.queued(), 0);
    /// # });
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn queued(&self) -> usize {
        self.receiver
            .len()
    }
}

/// Create the role's shared write-progress queue with the fixed message-slot capacity.
/// The driver retains the receiver while per-resource producers hold sender clones.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
///
/// let (sender, mut receiver) = data_entry();
/// let other_sender = sender.clone();
/// drop(sender);
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
/// drop(other_sender);
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
/// ```
pub fn data_entry() -> (DataEntrySender, DataEntryReceiver) {
    let (sender, receiver) = mpsc::channel(DATA_ENTRY_MESSAGE_CAPACITY);
    (
        DataEntrySender::new(sender),
        DataEntryReceiver {
            receiver,
        },
    )
}
