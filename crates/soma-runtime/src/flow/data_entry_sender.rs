use tokio::sync::mpsc;

use super::write_protocol::DataFact;

/// Cloneable producer handle for the role's bounded shared write-acknowledgement queue.
/// Its capacity bounds facts, not bytes; dropping this handle does not join a producer task.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
///
/// let (sender, mut receiver) = data_entry();
/// let producer_route = sender.clone();
/// drop(sender);
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Empty));
/// drop(producer_route);
/// assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Closed));
/// ```
#[derive(Clone)]
pub struct DataEntrySender {
    sender: mpsc::Sender<DataFact>,
}

impl DataEntrySender {
    /// Wraps the sending half of the role's shared write-progress queue.
    pub(crate) fn new(sender: mpsc::Sender<DataFact>) -> Self {
        Self {
            sender,
        }
    }

    /// Borrows the queue sender without reserving capacity or publishing a fact.
    pub(crate) fn sender(&self) -> &mpsc::Sender<DataFact> {
        &self.sender
    }

    /// Report the shared write acknowledgement entry's message slots.
    ///
    /// `queued` comes from the receiver because the sender cannot tell a
    /// message already in the queue from a permit a producer still holds; the
    /// difference is what makes an unreleased reservation visible.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    /// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    /// use soma_runtime::flow::data_entry_receiver::data_entry;
    /// # use soma_runtime::io_resources::io_resources::IoResources;
    /// # use soma_runtime::io_resources::io_resources::UnregisteredResource;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// # let source = resources.source(resource).unwrap();
    /// let (sender, receiver) = data_entry();
    /// let mut producer = ResourceFlowProducer::new(source, sender.clone());
    /// producer.report_write(3).await.unwrap();
    /// let mut census = ResourceCensus::new(&[]);
    /// sender.census(&mut census, receiver.queued());
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.msg_capacity, 64);
    /// assert_eq!(snapshot.msg_available, 63);
    /// assert_eq!(snapshot.msg_queued, 1);
    /// assert_eq!(snapshot.msg_reserved, 0);
    /// assert_eq!(snapshot.faults, 0);
    /// # });
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::census::resource_census::ResourceCensus, queued: usize) {
        census.add_message_slots(
            self.sender
                .max_capacity(),
            self.sender
                .capacity(),
            queued,
        );
    }
}
