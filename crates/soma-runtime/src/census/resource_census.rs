//! Native resource accounting behind the cfg-gated diagnostic probe.
//!
//! The resource gate asks one question: once a lifecycle has finished, does the
//! role still own something it should have released? Answering it means
//! counting the real owners -- live tasks, unobserved joins, resource roots,
//! owned descriptors, reactor registrations, flow credits and payload -- rather
//! than the size of any bookkeeping table. A retained task, permit or root then
//! shows up as a nonzero count and keeps failing acceptance until it is
//! genuinely released.
//!
//! Three rules keep the numbers from lying:
//!
//! * Lifetimes that outlive the tables that used to hold them -- live futures, unobserved exits,
//!   resource roots, leases, owned descriptors, reactor registrations and payload -- are counted by
//!   the witnesses each value carries (`super::witness`), not by walking a table. A root whose
//!   entry is gone while a lease still holds it, a descriptor moved into a handoff endpoint, and a
//!   task nobody joined therefore stay counted.
//! * The gate treats the required family table as a contract. Every family in it reports itself.
//!   A family that is not wired leaves the snapshot incomplete
//!   instead of contributing a clean zero, and an incomplete snapshot can never pass the gate.
//! * Every subtraction is checked, and every witness is cross-checked against the owner it
//!   describes. An underflow or a disagreement becomes a recorded fault instead of being saturated
//!   away.
//!
//! The observer keeps diagnostic state only. It never clones a `Sender`, holds
//! a descriptor or retains a lease, so taking a census cannot extend any
//! resource's lifetime.

use super::native_resource_snapshot::NativeResourceSnapshot;
use crate::witness;

/// Owner families that each contribute part of the census.
///
/// The gate treats the census's required table as a contract: every family in it
/// must report, so adding a family without wiring it fails closed.
///
/// # Examples
///
/// ```
/// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
///
/// const READER: OwnerFamily = OwnerFamily::new("reader");
/// let mut census = ResourceCensus::new(&[READER]);
/// census.cover(READER);
/// let snapshot = census.finish();
/// assert_eq!(snapshot.reported, 1);
/// assert_eq!(snapshot.faults, 0);
/// let fields = snapshot.fields();
/// assert!(fields.contains("coverage=complete "));
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnerFamily(&'static str);

impl OwnerFamily {
    /// The tasks `IoResources` is still expecting to join. Its roots, leases,
    /// descriptors and registrations report through their own witnesses.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::RESOURCES]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=resources "));
    /// assert_eq!(snapshot.tracked_tasks, 0);
    /// ```
    pub const RESOURCES: Self = Self::new("resources");
    /// The shared data-entry message slots and byte credits.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::PUBLIC_FLOW]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=public-flow "));
    /// assert_eq!(snapshot.msg_capacity, 0);
    /// ```
    pub const PUBLIC_FLOW: Self = Self::new("public-flow");
    /// Control, pane and pipe endpoints reachable from their model owners.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::ENDPOINT]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=endpoint "));
    /// ```
    pub const ENDPOINT: Self = Self::new("endpoint");
    /// Payload that has left a task but has not reached its owner yet.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::TRANSIT]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=transit "));
    /// ```
    pub const TRANSIT: Self = Self::new("transit");
    /// Bytes a running I/O task holds in its own locals, such as a write it
    /// has not finished. A task is not a table, so each of these carries its
    /// own witness instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::TRANSPORT_LOCALS]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=transport-locals "));
    /// ```
    pub const TRANSPORT_LOCALS: Self = Self::new("transport-locals");
    /// The per-owner output and event channels, whose message slots and byte
    /// capacity are separate pools from the shared data entry. Only their
    /// payload is reported today, not their own slots.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::OWNER_CHANNELS]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=owner-channels "));
    /// ```
    pub const OWNER_CHANNELS: Self = Self::new("owner-channels");

    /// Names a family using its stable probe label.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// const WRITER: OwnerFamily = OwnerFamily::new("writer");
    /// assert_eq!(WRITER, OwnerFamily::new("writer"));
    /// assert_ne!(WRITER, OwnerFamily::new("reader"));
    /// let snapshot = ResourceCensus::new(&[WRITER]).finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=writer "));
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    /// Stable probe label identifying a missing owner family in coverage diagnostics.
    pub(super) const fn name(self) -> &'static str {
        self.0
    }
}

/// Accumulator handed to each owner family.
///
/// Contributors only add what they genuinely own; the checked helpers turn a
/// disagreement into a fault so that a broken observer fails the gate instead
/// of reporting a comfortable zero. The required table is the gate's completeness contract.
///
/// # Examples
///
/// ```
/// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// let mut resources = IoResources::default();
/// let _resource = resources
///     .try_register(UnregisteredResource::stream(socket))
///     .unwrap();
/// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
/// resources.census(&mut census);
/// let snapshot = census.finish();
/// assert_eq!((snapshot.roots, snapshot.owned_fds, snapshot.registrations), (1, 1, 1));
/// assert_eq!(snapshot.faults, 0);
/// let fields = snapshot.fields();
/// assert!(fields.contains("coverage=complete "));
/// ```
pub struct ResourceCensus {
    snapshot: NativeResourceSnapshot,
}

impl ResourceCensus {
    /// Starts an empty census with no covered families; zero counts alone do not imply completeness.
    /// Panics if the required table exceeds the 16-bit coverage mask.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let snapshot = ResourceCensus::new(&[OwnerFamily::RESOURCES, OwnerFamily::ENDPOINT]).finish();
    /// assert_eq!(snapshot.reported, 0);
    /// assert_eq!(snapshot.faults, 0);
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=resources,endpoint "));
    /// ```
    pub fn new(required: &'static [OwnerFamily]) -> Self {
        assert!(required.len() <= 16, "census required table exceeds the coverage mask");
        Self {
            snapshot: NativeResourceSnapshot {
                required,
                ..NativeResourceSnapshot::default()
            },
        }
    }

    /// Record that `family` has reported. Contributors call this even when they
    /// own nothing, which is what distinguishes a true zero from a gap.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES, OwnerFamily::ENDPOINT]);
    /// census.cover(OwnerFamily::RESOURCES);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.reported, 1);
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=endpoint "));
    ///
    /// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
    /// census.cover(OwnerFamily::ENDPOINT);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.reported, 0);
    /// assert_eq!(snapshot.faults, 1);
    /// assert_eq!(snapshot.first_fault, Some("census family outside the required table"));
    /// ```
    pub fn cover(&mut self, family: OwnerFamily) {
        let Some(index) = self
            .snapshot
            .required
            .iter()
            .position(|required| *required == family)
        else {
            self.fault("census family outside the required table");
            return;
        };
        self.snapshot
            .reported |= 1 << index;
    }

    /// Counts an accounting inconsistency while retaining the first reason for the final diagnostic.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    ///
    /// let mut census = ResourceCensus::new(&[]);
    /// census.fault("buffer count mismatch");
    /// census.fault("slot count mismatch");
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.faults, 2);
    /// assert_eq!(snapshot.first_fault, Some("buffer count mismatch"));
    /// ```
    pub fn fault(&mut self, reason: &'static str) {
        self.snapshot
            .faults += 1;
        self.snapshot
            .first_fault
            .get_or_insert(reason);
    }

    /// Subtract with the failure recorded rather than saturated: a negative
    /// difference means the two sides of an invariant disagree.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    ///
    /// let mut census = ResourceCensus::new(&[]);
    /// assert_eq!(census.checked_difference(5, 2, "excess slots"), 3);
    /// assert_eq!(census.checked_difference(1, 2, "excess slots"), 0);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.faults, 1);
    /// assert_eq!(snapshot.first_fault, Some("excess slots"));
    /// ```
    pub fn checked_difference(&mut self, larger: usize, smaller: usize, reason: &'static str) -> usize {
        match larger.checked_sub(smaller) {
            Some(difference) => difference,
            None => {
                self.fault(reason);
                0
            }
        }
    }

    /// Adopt the counts the witnesses carry, as the last step of every census.
    ///
    /// These are the lifetimes no table walk can see through: a future between
    /// completion and reaping, an exit nobody observed, a root or a lease that
    /// outlived the entry pointing at it, a descriptor moved into a handoff
    /// endpoint, a registration held by an `AsyncFd`, payload in flight.
    /// Most counts are assigned rather than accumulated because the witnesses
    /// are their only source. Payload is added instead, because owners also
    /// report the buffers they hold themselves.
    fn adopt_witnessed_lifetimes(&mut self) {
        let live = witness::ledger::live_counts();
        if live.imbalances != 0 {
            self.fault("a lifetime witness was released without a matching hold");
        }
        self.snapshot
            .tasks_live = live.tasks;
        self.snapshot
            .join_debt = live.join_debt;
        self.snapshot
            .roots = live.roots;
        self.snapshot
            .leases = live.leases;
        self.snapshot
            .owned_fds = live.descriptors;
        self.snapshot
            .registrations = live.registrations;
        self.snapshot
            .payload_bytes += live.payload_bytes;
        self.snapshot
            .payload_storage += live.payload_storage;
    }

    /// Tasks a resource table is still expecting to join.
    ///
    /// This is the one half of the lease invariant no witness can supply: a
    /// lease is held by a running task, so a lease with no task behind it is a
    /// borrower that outlived the task it was leased for.
    pub(crate) fn add_tracked_tasks(&mut self, tracked: usize) {
        self.snapshot
            .tracked_tasks += tracked;
    }

    /// Message slots of one bounded channel. `reserved` is what neither the
    /// queue nor the free pool accounts for: permits a producer still holds.
    pub(crate) fn add_message_slots(&mut self, capacity: usize, available: usize, queued: usize) {
        let accounted = available + queued;
        let reserved = self.checked_difference(capacity, accounted, "message slots exceed the channel capacity");
        self.snapshot
            .msg_capacity += capacity;
        self.snapshot
            .msg_available += available;
        self.snapshot
            .msg_queued += queued;
        self.snapshot
            .msg_reserved += reserved;
    }

    /// Payload an owner currently holds, with the storage that backs it.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    ///
    /// # let baseline = ResourceCensus::new(&[]).finish();
    /// let mut census = ResourceCensus::new(&[]);
    /// census.add_payload(4, 8);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.payload_bytes, baseline.payload_bytes + 4);
    /// assert_eq!(snapshot.payload_storage, baseline.payload_storage + 8);
    /// assert_eq!(snapshot.faults, 0);
    ///
    /// let mut census = ResourceCensus::new(&[]);
    /// census.add_payload(16, 8);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.faults, 1);
    /// assert_eq!(snapshot.first_fault, Some("payload exceeds the storage holding it"));
    /// ```
    pub fn add_payload(&mut self, bytes: usize, storage: usize) {
        if storage < bytes {
            self.fault("payload exceeds the storage holding it");
        }
        self.snapshot
            .payload_bytes += bytes;
        self.snapshot
            .payload_storage += storage;
    }

    /// Payload an owner has accepted but whose storage it cannot point at,
    /// such as bytes handed to a task and not yet acknowledged. Reporting the
    /// byte count as its own capacity would invent an allocation, so the
    /// storage side is left to whoever really holds the buffer.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::ResourceCensus;
    ///
    /// # let baseline = ResourceCensus::new(&[]).finish();
    /// let mut census = ResourceCensus::new(&[]);
    /// census.add_unbacked_payload(48);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.payload_bytes, baseline.payload_bytes + 48);
    /// assert_eq!(snapshot.payload_storage, baseline.payload_storage);
    /// assert_eq!(snapshot.faults, 0);
    /// ```
    pub fn add_unbacked_payload(&mut self, bytes: usize) {
        self.snapshot
            .payload_bytes += bytes;
    }

    /// Consumes the census after owner contributions, adopts current witnesses and checks lease/task balance.
    /// Missing families remain visible rather than being filled with inferred zeroes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    /// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// # let mut resources = IoResources::default();
    /// # let _resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
    /// let mut live = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
    /// resources.census(&mut live);
    /// let live = live.finish();
    /// assert_eq!(live.roots, 1);
    ///
    /// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
    /// resources.census(&mut census);
    /// drop(resources);
    /// // Witnesses are sampled now, not when the owner contributed.
    /// let released = census.finish();
    /// assert_eq!((released.roots, released.owned_fds, released.registrations), (0, 0, 0));
    /// assert_eq!(released.faults, 0);
    /// let fields = released.fields();
    /// assert!(fields.contains("coverage=complete "));
    /// ```
    pub fn finish(mut self) -> NativeResourceSnapshot {
        self.adopt_witnessed_lifetimes();
        if self
            .snapshot
            .leases
            > self
                .snapshot
                .tracked_tasks
        {
            self.fault("a root lease outlived every tracked task");
        }
        self.snapshot
    }
}

/// What the role still owns once its driver is gone.
///
/// After the driver drops there is no owner left to interrogate, which is
/// exactly why this reads the witnesses instead: whatever they still count --
/// a live future, an unobserved exit, a root, a lease, a descriptor, a
/// registration, payload -- is something the role failed to release, and
/// dropping the driver is what made the table walk stop being able to say so.
/// The families that need a live owner cannot report here, so this snapshot is
/// deliberately incomplete and can never be mistaken for a passing census.
///
/// # Examples
///
/// ```
/// use soma_runtime::census::resource_census::{OwnerFamily, collect_after_owners};
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
/// const REQUIRED: &[OwnerFamily] = &[OwnerFamily::RESOURCES, OwnerFamily::OWNER_CHANNELS];
/// let lease = resources
///     .try_lease_transport(resource)
///     .unwrap();
/// drop(resources);
/// let retained = collect_after_owners(REQUIRED);
/// assert_eq!(
///     (retained.roots, retained.owned_fds, retained.registrations, retained.leases),
///     (1, 1, 1, 1)
/// );
/// assert_eq!(retained.first_fault, Some("a root lease outlived every tracked task"));
/// let fields = retained.fields();
/// assert!(fields.contains("coverage=resources "));
///
/// drop(lease);
/// let released = collect_after_owners(REQUIRED);
/// assert_eq!(
///     (released.roots, released.owned_fds, released.registrations, released.leases),
///     (0, 0, 0, 0)
/// );
/// assert_eq!(released.faults, 0);
/// ```
pub fn collect_after_owners(required: &'static [OwnerFamily]) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new(required);
    crate::channel::ledger::census(&mut census);
    census.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::OWNER_FAMILIES;

    #[test]
    fn an_unreported_family_keeps_the_snapshot_incomplete() {
        let mut census = ResourceCensus::new(&OWNER_FAMILIES);
        for family in OWNER_FAMILIES {
            if family != OwnerFamily::new("peer") {
                census.cover(family);
            }
        }
        assert_eq!(
            census
                .finish()
                .coverage(),
            "peer"
        );
    }

    #[test]
    fn a_fully_reported_census_is_complete_and_keeps_zeroes_visible() {
        let mut census = ResourceCensus::new(&OWNER_FAMILIES);
        for family in OWNER_FAMILIES {
            census.cover(family);
        }
        let snapshot = census.finish();
        assert_eq!(snapshot.coverage(), "complete");
        assert!(
            snapshot
                .fields()
                .contains("roots=0")
        );
        assert!(
            snapshot
                .fields()
                .contains("first_fault=none")
        );
    }

    #[test]
    fn disagreeing_witnesses_fault_instead_of_saturating() {
        let mut census = ResourceCensus::new(&OWNER_FAMILIES);
        census.add_message_slots(4, 3, 2);
        census.add_payload(16, 8);
        let snapshot = census.finish();
        assert_eq!(snapshot.faults, 2);
        assert_eq!(snapshot.first_fault, Some("message slots exceed the channel capacity"));
        assert_eq!(snapshot.msg_reserved, 0);
        assert_eq!(snapshot.byte_held, 0);
    }

    #[test]
    fn unbacked_payload_does_not_invent_the_storage_behind_it() {
        let mut census = ResourceCensus::new(&OWNER_FAMILIES);
        census.add_unbacked_payload(48);
        let snapshot = census.finish();
        assert_eq!(snapshot.payload_bytes, 48 + baseline().payload_bytes);
        assert_eq!(
            snapshot.payload_storage,
            baseline().payload_storage,
            "bytes with no observable allocation must not claim one"
        );
    }

    /// What the witnesses already hold on this thread, which every field a
    /// witness feeds is measured against.
    fn baseline() -> NativeResourceSnapshot {
        ResourceCensus::new(&OWNER_FAMILIES).finish()
    }

    #[cfg(soma_internal_resource_probe)]
    mod owner {
        //! Negative controls for the native census.
        //!
        //! Each test drives a real carrier -- a registered socket root, a leased
        //! transport, a tracked task, the shared data entry, a native endpoint -- and
        //! checks that the census stays nonzero while the resource is retained and
        //! only returns to its baseline once the owner genuinely releases it. Nothing
        //! here edits a report; the counters have to move on their own.
        //!
        //! The witnessed counts are per-thread and cumulative, so every assertion is
        //! made against a baseline taken at the start of the test rather than against
        //! an absolute zero.

        use std::future::pending;
        use std::io::{ErrorKind, Read};
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::time::Duration;

        use tokio::net::UnixStream;
        use tokio::task::{JoinSet, LocalSet};

        use super::super::*;
        use crate::flow::core_flow_state::IoTaskExit;
        use crate::flow::data_entry_receiver::data_entry;
        use crate::flow::resource_flow_producer::ResourceFlowProducer;
        use crate::flow::transit_bytes::TransitBytes;
        use crate::io_resources::io_resources::{IoResources, IoTaskKind, TaskMetadata, UnregisteredResource};
        use crate::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, TaskFailure};
        use crate::native_endpoint::native_endpoint::NativeEndpoint;
        use crate::runtime_startup::build_current_thread;
        use crate::test_fixtures::OWNER_FAMILIES;
        use crate::witness::lifetime::watch;

        fn tokio_stream(stream: StdUnixStream) -> UnixStream {
            stream
                .set_nonblocking(true)
                .expect("failed to make the census test stream nonblocking");
            UnixStream::from_std(stream).expect("failed to create the census test stream")
        }

        /// What the witnesses already hold on this thread. Nothing in a test is an
        /// absolute count; everything is a movement away from here and back.
        fn baseline() -> NativeResourceSnapshot {
            ResourceCensus::new(&OWNER_FAMILIES).finish()
        }

        #[test]
        fn finish_samples_witnesses_after_contributors_release_their_payload() {
            let start = baseline();
            let payload = TransitBytes::hold(b"live-until-contributors-finish".to_vec());
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            for family in OWNER_FAMILIES {
                census.cover(family);
            }
            assert!(baseline().payload_bytes > start.payload_bytes);
            drop(payload);
            let finished = census.finish();
            assert_eq!(finished.payload_bytes, start.payload_bytes);
            assert_eq!(finished.payload_storage, start.payload_storage);
            assert_eq!(finished.coverage(), "complete");
        }

        fn census_of(resources: &IoResources) -> NativeResourceSnapshot {
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            resources.census(&mut census);
            census.finish()
        }

        #[test]
        fn a_retained_task_lease_and_root_only_clear_when_they_are_released() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                assert_eq!(start.faults, 0);
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");
                let lease = resources
                    .try_lease_transport(resource)
                    .expect("failed to lease the census test stream");

                let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
                resources
                    .try_reserve_task(metadata)
                    .unwrap_or_else(|_| panic!("failed to reserve the census test task"));
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(watch(pending::<IoTaskExit>()));
                resources.track_reserved_task(handle.id(), metadata);

                let live = census_of(&resources);
                assert_eq!(live.roots, start.roots + 1);
                assert_eq!(live.owned_fds, start.owned_fds + 1);
                assert_eq!(live.registrations, start.registrations + 1, "a Tokio socket root stays registered");
                assert_eq!(live.leases, start.leases + 1);
                assert_eq!(live.tasks_live, start.tasks_live + 1);
                assert_eq!(live.join_debt, start.join_debt + 1);
                assert_eq!(live.faults, 0);

                // Requesting an abort is not a reclaim: the future is still alive
                // until it is really dropped, and the join debt stays until its exit
                // is observed.
                handle.abort();
                let aborted = census_of(&resources);
                assert_eq!(aborted.tasks_live, start.tasks_live + 1);
                assert_eq!(aborted.join_debt, start.join_debt + 1);

                let error = match tasks
                    .join_next_with_id()
                    .await
                    .expect("the census test task vanished")
                {
                    Ok(_) => panic!("the aborted census test task succeeded"),
                    Err(error) => error,
                };
                resources
                    .observe_task_failure(error.id(), TaskFailure::Cancelled)
                    .expect("the census test task failure was not observed");

                // The task is gone but the lease is still held, which is exactly the
                // leak the gate must refuse to call clean.
                let leaked = census_of(&resources);
                assert_eq!(leaked.tasks_live, start.tasks_live);
                assert_eq!(leaked.join_debt, start.join_debt);
                assert_eq!(leaked.leases, start.leases + 1);
                assert_eq!(leaked.faults, 1);
                assert_eq!(leaked.first_fault, Some("a root lease outlived every tracked task"));

                // The cancelled task faulted the resource, so release runs through the
                // failed-close path; it still refuses to close while the lease is held.
                assert!(
                    resources
                        .try_close_failed(resource)
                        .is_err()
                );
                drop(lease);
                resources
                    .try_close_failed(resource)
                    .expect("failed to close the census test resource");

                // The closed root leaves its slot behind; the slot is not a root.
                let released = census_of(&resources);
                assert_eq!(released.roots, start.roots);
                assert_eq!(released.owned_fds, start.owned_fds);
                assert_eq!(released.registrations, start.registrations);
                assert_eq!(released.leases, start.leases);
                assert_eq!(released.payload_bytes, start.payload_bytes);
                assert_eq!(released.faults, 0);
            }));
        }

        #[test]
        fn a_finished_task_stops_being_live_while_its_join_debt_remains() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                assert_eq!(start.faults, 0);
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");

                let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
                resources
                    .try_reserve_task(metadata)
                    .unwrap_or_else(|_| panic!("failed to reserve the census test task"));
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(watch(async move {
                    IoTaskExit::new(
                        source,
                        ResourceFlowProducer::new(source, data_entry().0)
                            .write_fence(crate::flow::write_protocol::TerminalCause::Drained),
                    )
                }));
                resources.track_reserved_task(handle.id(), metadata);

                // Let the task run to completion without reaping it. Tokio has
                // dropped the future and is only holding the output, so counting the
                // `JoinSet` length here would call a settled task live.
                tokio::task::yield_now().await;
                assert_eq!(tasks.len(), 1, "the finished task is still unreaped");

                let settled = census_of(&resources);
                assert_eq!(settled.faults, 0);
                assert_eq!(settled.tasks_live, start.tasks_live);
                assert_eq!(settled.join_debt, start.join_debt + 1, "an unobserved exit is still debt");

                let (task, exit) = tasks
                    .join_next_with_id()
                    .await
                    .expect("the census test task vanished")
                    .unwrap_or_else(|_| panic!("the census test task failed"));
                resources
                    .observe_task_exit(task, exit)
                    .expect("the census test exit was not observed");
                let released = census_of(&resources);
                assert_eq!(released.join_debt, start.join_debt);
                assert_eq!(released.faults, 0);
            }));
        }

        /// Dropping the table that tracks a task is not joining that task. The debt is
        /// owed to a real exit observation, so nothing about losing the bookkeeping --
        /// or even reaping the `JoinSet` behind its back -- is allowed to clear it.
        #[test]
        fn an_abandoned_task_keeps_owing_its_exit_after_its_table_is_gone() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                assert_eq!(start.faults, 0);
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");

                let metadata = TaskMetadata::new(source, IoTaskKind::Transport);
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(watch(pending::<IoTaskExit>()));
                resources
                    .try_reserve_task(metadata)
                    .unwrap_or_else(|_| panic!("failed to reserve the census test task"));
                resources.track_reserved_task(handle.id(), metadata);

                drop(resources);
                let abandoned = collect_after_owners(&OWNER_FAMILIES);
                assert_eq!(abandoned.faults, 0);
                assert_eq!(abandoned.join_debt, start.join_debt + 1);
                assert_eq!(abandoned.tasks_live, start.tasks_live + 1);
                assert_ne!(
                    abandoned.coverage(),
                    "complete",
                    "a census taken with no owners left can never pass the gate"
                );

                // Reaping destroys the future, so the live count falls -- but no owner
                // observed the exit, so the debt is exactly what stays behind.
                tasks.abort_all();
                while tasks
                    .join_next()
                    .await
                    .is_some()
                {}
                let reaped = collect_after_owners(&OWNER_FAMILIES);
                assert_eq!(reaped.tasks_live, start.tasks_live);
                assert_eq!(reaped.join_debt, start.join_debt + 1, "only an observed exit settles the debt");
            }));
        }

        #[test]
        fn a_task_cancelled_before_its_first_poll_is_live_until_it_is_reaped() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                let mut tasks = JoinSet::new();
                let handle = tasks.spawn_local(watch(async {
                    panic!("a task cancelled before its first poll must never run");
                }));

                // Nothing has polled the future, so it exists in full and so does its
                // witness. Requesting the abort does not destroy it either.
                assert_eq!(baseline().tasks_live, start.tasks_live + 1);
                handle.abort();
                assert_eq!(baseline().tasks_live, start.tasks_live + 1);

                assert!(
                    tasks
                        .join_next()
                        .await
                        .expect("the cancelled task vanished")
                        .is_err_and(|error| error.is_cancelled())
                );
                assert_eq!(baseline().tasks_live, start.tasks_live);
                assert_eq!(baseline().faults, 0);
            }));
        }

        #[test]
        fn a_panicking_task_releases_its_witness_with_its_future() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                let mut tasks = JoinSet::new();
                tasks.spawn_local(watch(async {
                    panic!("census panic control");
                }));

                assert!(
                    tasks
                        .join_next()
                        .await
                        .expect("the panicking task vanished")
                        .is_err_and(|error| error.is_panic())
                );
                // Unwinding runs the destructor like any other exit, so a panicking
                // task must not leave a live count behind.
                assert_eq!(baseline().tasks_live, start.tasks_live);
            }));
        }

        #[test]
        fn a_leased_descriptor_survives_the_owner_that_registered_it() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                assert_eq!(start.faults, 0);
                let (stream, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                let lease = resources
                    .try_lease_transport(resource)
                    .expect("failed to lease the census test stream");

                // Dropping the whole resource table destroys the only table a walking
                // observer could consult, but the lease keeps the socket alive.
                drop(resources);
                let abandoned = collect_after_owners(&OWNER_FAMILIES);
                assert_eq!(abandoned.faults, 1);
                assert_eq!(abandoned.owned_fds, start.owned_fds + 1);
                assert_eq!(abandoned.registrations, start.registrations + 1);
                assert_eq!(
                    abandoned.roots,
                    start.roots + 1,
                    "a root a borrower still holds open was never released"
                );
                assert_eq!(abandoned.leases, start.leases + 1);
                assert_eq!(
                    abandoned.first_fault,
                    Some("a root lease outlived every tracked task"),
                    "no task is left to justify the lease"
                );
                assert_peer_open(&mut peer);

                drop(lease);
                let released = collect_after_owners(&OWNER_FAMILIES);
                assert_eq!(released.owned_fds, start.owned_fds);
                assert_eq!(released.registrations, start.registrations);
                assert_eq!(released.roots, start.roots);
                assert_eq!(released.leases, start.leases);
                assert_eq!(released.faults, 0);
                assert_peer_closed(&mut peer);
            }));
        }

        /// The bounded check must not treat a still-open copy as EOF. A timeout or
        /// WouldBlock here is the leak being rejected, not a close.
        #[test]
        fn a_retained_descriptor_is_rejected_by_the_bounded_eof_check() {
            let (_held, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
            let error = bounded_peer_read(&mut peer).expect_err("a retained descriptor produced EOF");
            assert!(
                error.kind() == ErrorKind::TimedOut || error.kind() == ErrorKind::WouldBlock,
                "bounded EOF check accepted a retained descriptor: {error:?}"
            );
        }

        #[test]
        fn a_suspended_root_still_owns_its_descriptor() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let start = baseline();
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                resources
                    .begin_quiesce(resource, QuiesceIntent::Suspend)
                    .expect("failed to suspend the census test resource");
                resources
                    .finish_quiesce(resource)
                    .expect("failed to finish suspending the census test resource");

                let suspended = census_of(&resources);
                assert_eq!(suspended.roots, start.roots + 1);
                assert_eq!(suspended.owned_fds, start.owned_fds + 1);
                assert_eq!(suspended.faults, 0);
            }));
        }

        #[test]
        fn an_epoch_advanced_write_is_ignored_without_faulting() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (stream, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
                let mut resources = IoResources::default();
                let resource = resources
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register the census test stream");
                let source = resources
                    .source(resource)
                    .expect("resource disappeared");

                let (sender, mut receiver) = data_entry();
                let mut producer = ResourceFlowProducer::new(source, sender);
                producer
                    .report_write(12)
                    .await
                    .expect("failed to publish the census test write");

                // A previous epoch cannot advance the resumed resource's write fence.
                resources
                    .begin_quiesce(resource, QuiesceIntent::Suspend)
                    .expect("failed to begin census test suspension");
                assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Suspended)));
                resources
                    .resume(resource)
                    .expect("failed to resume the census test resource");

                let crate::flow::data_entry_receiver::TryDataEntry::Ready(stale) = receiver.try_recv_entry()
                else {
                    panic!("the stale census test payload disappeared");
                };
                assert!(
                    resources
                        .observe_data(stale)
                        .expect("the stale fact was rejected as a protocol violation")
                        .is_none(),
                    "the epoch-advanced fact was not treated as stale"
                );

                assert_eq!(baseline().faults, 0);
            }));
        }

        #[test]
        fn dropping_an_observer_carrier_does_not_hide_retained_payload_or_storage() {
            let start = baseline();
            let mut retained_bytes = Vec::with_capacity(64);
            retained_bytes.extend_from_slice(b"retained-leak");
            let retained_len = retained_bytes.len();
            let retained_storage = retained_bytes.capacity();
            let retained = TransitBytes::hold(retained_bytes);

            let mut observer_bytes = Vec::with_capacity(128);
            observer_bytes.extend_from_slice(b"observer-request");
            let observer_len = observer_bytes.len();
            let observer_storage = observer_bytes.capacity();
            let observer = TransitBytes::hold(observer_bytes);

            let both = baseline();
            assert_eq!(both.payload_bytes, start.payload_bytes + retained_len + observer_len);
            assert_eq!(both.payload_storage, start.payload_storage + retained_storage + observer_storage);

            drop(observer);
            let leak_stays_visible = baseline();
            assert_eq!(leak_stays_visible.payload_bytes, start.payload_bytes + retained_len);
            assert_eq!(leak_stays_visible.payload_storage, start.payload_storage + retained_storage);

            drop(retained);
            let released = baseline();
            assert_eq!(released.payload_bytes, start.payload_bytes);
            assert_eq!(released.payload_storage, start.payload_storage);
        }

        /// Given an unopened endpoint, when output is queued, then it owns the descriptor and counts the backlog once.
        #[test]
        fn an_endpoint_owns_its_descriptor_and_backlog_before_it_opens() {
            // Given
            let start = baseline();
            let (owned, _peer) = StdUnixStream::pair().expect("failed to create a socket pair");
            let descriptor = OwnedFd::from(owned);

            // No task or resource root observes this endpoint before it is freed.
            let mut endpoint = NativeEndpoint::create(descriptor, true, true);
            let census_endpoint = |endpoint: &NativeEndpoint| {
                let mut census = ResourceCensus::new(&OWNER_FAMILIES);
                endpoint.census(&mut census);
                census.finish()
            };

            // Then
            let pending_state = census_endpoint(&endpoint);
            assert_eq!(pending_state.owned_fds, start.owned_fds + 1, "a pending endpoint holds its FD");
            assert_eq!(pending_state.roots, start.roots, "no resource root exists yet");
            assert_eq!(
                pending_state.registrations, start.registrations,
                "a pending descriptor has not registered with the reactor"
            );
            assert_eq!(pending_state.payload_bytes, start.payload_bytes);

            // When
            endpoint.write(b"queued-before-open");
            let backlogged = census_endpoint(&endpoint);
            // Then
            assert_eq!(backlogged.owned_fds, start.owned_fds + 1);
            assert_eq!(
                backlogged.payload_bytes,
                start.payload_bytes + "queued-before-open".len(),
                "backlog bytes are counted once, not again as unwritten"
            );
            assert_eq!(backlogged.faults, 0);

            drop(endpoint);
            assert_eq!(baseline().owned_fds, start.owned_fds);
        }

        fn assert_peer_open(peer: &mut StdUnixStream) {
            peer.set_nonblocking(true)
                .expect("failed to make the census test peer nonblocking");
            let mut byte = [0_u8; 1];
            let error = peer
                .read(&mut byte)
                .expect_err("the retained descriptor was unexpectedly closed");
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
        }

        /// Cross-check a descriptor the census claims to have released. The wait is
        /// bounded because a child forked by a parallel test can briefly inherit a
        /// copy; only a real close can eventually make this read return zero.
        fn assert_peer_closed(peer: &mut StdUnixStream) {
            assert_eq!(
                bounded_peer_read(peer).expect("census test peer read failed"),
                0,
                "the descriptor was reported closed but the peer saw no EOF"
            );
        }

        fn bounded_peer_read(peer: &mut StdUnixStream) -> std::io::Result<usize> {
            peer.set_nonblocking(false)
                .expect("failed to make the census test peer blocking");
            peer.set_read_timeout(Some(Duration::from_secs(5)))
                .expect("failed to bound the census descriptor close observation");
            peer.read(&mut [0_u8; 1])
        }
    }
}
