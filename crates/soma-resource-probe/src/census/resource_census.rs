//! Native resource accounting behind the cfg-gated diagnostic probe.
//!
//! The resource gate asks one question: once a lifecycle has finished, does the
//! role still own something it should have released? Answering it means
//! counting live task futures, resource-table stream entries, owned descriptors,
//! reactor registrations and payload. A retained resource stays nonzero until
//! its owner genuinely releases it.
//!
//! Three rules keep the numbers from lying:
//!
//! * Task futures are counted by the scheduler and streams by the resource table. Descriptors,
//!   registrations and payload carry witnesses (`crate::witness`) that remain visible across handoffs.
//! * The gate treats the required family table as a contract. Every family in it reports itself.
//!   A family that is not wired leaves the snapshot incomplete
//!   instead of contributing a clean zero, and an incomplete snapshot can never pass the gate.
//! * Every subtraction is checked, and every witness is cross-checked against the owner it
//!   describes. An underflow or a disagreement becomes a recorded fault instead of being saturated
//!   away.
//!
//! The observer keeps diagnostic state only. It never holds a descriptor or a task,
//! so taking a census cannot extend any
//! resource's lifetime.

use crate::census::native_resource_snapshot::NativeResourceSnapshot;
use crate::witness::ledger;

/// Owner families that each contribute part of the census.
///
/// The gate treats the census's required table as a contract: every family in it
/// must report, so adding a family without wiring it fails closed.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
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
    /// Names a family using its stable probe label.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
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
/// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
/// use soma_resource_probe::witness::payload::Payload;
///
/// const BUFFERS: OwnerFamily = OwnerFamily::new("buffers");
/// let _payload = Payload::hold(4, 8);
/// let mut census = ResourceCensus::new(&[BUFFERS]);
/// census.cover(BUFFERS);
/// let snapshot = census.finish();
/// assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), (4, 8));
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
    /// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// const STREAMS: OwnerFamily = OwnerFamily::new("streams");
    /// const TASKS: OwnerFamily = OwnerFamily::new("tasks");
    /// let snapshot = ResourceCensus::new(&[STREAMS, TASKS]).finish();
    /// assert_eq!(snapshot.reported, 0);
    /// assert_eq!(snapshot.faults, 0);
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=streams,tasks "));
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
    /// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// const STREAMS: OwnerFamily = OwnerFamily::new("streams");
    /// const TASKS: OwnerFamily = OwnerFamily::new("tasks");
    /// let mut census = ResourceCensus::new(&[STREAMS, TASKS]);
    /// census.cover(STREAMS);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.reported, 1);
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("coverage=tasks "));
    ///
    /// let mut census = ResourceCensus::new(&[STREAMS]);
    /// census.cover(TASKS);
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
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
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
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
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
    /// These are the lifetimes no table walk can see through: a descriptor moved into a handoff
    /// carrier, a registration held by an `AsyncFd`, payload in flight.
    /// Most counts are assigned rather than accumulated because the witnesses
    /// are their only source. Payload is added instead, because owners also
    /// report the buffers they hold themselves.
    fn adopt_witnessed_lifetimes(&mut self) {
        let live = ledger::live_counts();
        if live.imbalances != 0 {
            self.fault("a lifetime witness was released without a matching hold");
        }
        self.snapshot
            .owned_fds = live.descriptors;
        self.snapshot
            .registrations = live.registrations;
        self.snapshot
            .payload_bytes += live.payload_bytes;
        self.snapshot
            .payload_storage += live.payload_storage;
    }

    /// Adds task futures still alive on the role thread, as reported by their scheduler.
    pub fn add_live_tasks(&mut self, tasks: usize) {
        self.snapshot
            .tasks_live += tasks;
    }

    /// Adds entries still present in a role's resource table, including failed but unclosed streams.
    pub fn add_streams(&mut self, streams: usize) {
        self.snapshot
            .streams += streams;
    }

    /// Payload an owner currently holds, with the storage that backs it.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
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
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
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

    /// Consumes the census after owner contributions and adopts current descriptor, registration and payload witnesses.
    /// Missing families remain visible rather than being filled with inferred zeroes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// const BUFFERS: OwnerFamily = OwnerFamily::new("buffers");
    /// let payload = Payload::hold(4, 8);
    /// let mut live = ResourceCensus::new(&[BUFFERS]);
    /// live.cover(BUFFERS);
    /// let live = live.finish();
    /// assert_eq!(live.payload_bytes, 4);
    ///
    /// let mut census = ResourceCensus::new(&[BUFFERS]);
    /// census.cover(BUFFERS);
    /// drop(payload);
    /// // Witnesses are sampled now, not when the owner contributed.
    /// let released = census.finish();
    /// assert_eq!((released.payload_bytes, released.payload_storage), (0, 0));
    /// assert_eq!(released.faults, 0);
    /// let fields = released.fields();
    /// assert!(fields.contains("coverage=complete "));
    /// ```
    pub fn finish(mut self) -> NativeResourceSnapshot {
        self.adopt_witnessed_lifetimes();
        self.snapshot
    }
}

/// What the role still owns once its driver is gone.
///
/// After the driver drops there is no owner left to interrogate, which is
/// exactly why this reads the witnesses instead: whatever they still count --
/// a descriptor, a registration or payload -- is something the role failed to release, and
/// dropping the driver is what made the table walk stop being able to say so.
/// The families that need a live owner cannot report here, so this snapshot is
/// deliberately incomplete and can never be mistaken for a passing census.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::census::resource_census::{OwnerFamily, collect_after_owners};
/// use soma_resource_probe::witness::payload::Payload;
///
/// const REQUIRED: &[OwnerFamily] = &[OwnerFamily::new("buffers")];
/// let payload = Payload::hold(4, 8);
/// let retained = collect_after_owners(REQUIRED);
/// assert_eq!((retained.payload_bytes, retained.payload_storage), (4, 8));
/// let fields = retained.fields();
/// assert!(fields.contains("coverage=buffers "));
///
/// drop(payload);
/// let released = collect_after_owners(REQUIRED);
/// assert_eq!((released.payload_bytes, released.payload_storage), (0, 0));
/// assert_eq!(released.faults, 0);
/// ```
pub fn collect_after_owners(required: &'static [OwnerFamily]) -> NativeResourceSnapshot {
    ResourceCensus::new(required).finish()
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
                .starts_with("tasks_live=0 streams=0 owned_fds=0 registrations=0 ")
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
        assert_eq!(census.checked_difference(4, 5, "owner count underflow"), 0);
        census.add_payload(16, 8);
        let snapshot = census.finish();
        assert_eq!(snapshot.faults, 2);
        assert_eq!(snapshot.first_fault, Some("owner count underflow"));
    }

    #[test]
    fn task_and_stream_contributions_accumulate_and_survive_witness_adoption() {
        let mut census = ResourceCensus::new(&[]);
        census.add_live_tasks(2);
        census.add_live_tasks(3);
        census.add_streams(4);
        census.add_streams(1);
        let snapshot = census.finish();
        assert_eq!((snapshot.tasks_live, snapshot.streams), (5, 5));
        assert_eq!(snapshot.faults, 0);
    }

    #[test]
    fn a_post_owner_census_does_not_infer_family_coverage() {
        let snapshot = collect_after_owners(&OWNER_FAMILIES);
        assert_eq!(snapshot.reported, 0);
        assert_eq!(snapshot.coverage(), "streams,tasks,control,job,file,peer,tty,scm-rights");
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
        //! Payload witnesses stay visible until their carriers release them, even after another observer drops.
        //!
        //! The witnessed counts are per-thread and cumulative, so every assertion is
        //! made against a baseline taken at the start of the test rather than against
        //! an absolute zero.

        use crate::census::native_resource_snapshot::NativeResourceSnapshot;
        use crate::census::resource_census::ResourceCensus;
        use crate::test_fixtures::OWNER_FAMILIES;
        use crate::witness::payload::Payload;

        /// What the witnesses already hold on this thread. Nothing in a test is an
        /// absolute count; everything is a movement away from here and back.
        fn baseline() -> NativeResourceSnapshot {
            ResourceCensus::new(&OWNER_FAMILIES).finish()
        }

        #[test]
        fn finish_samples_witnesses_after_contributors_release_their_payload() {
            let start = baseline();
            let bytes = b"live-until-contributors-finish".to_vec();
            let payload = Payload::hold(bytes.len(), bytes.capacity());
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

        #[test]
        fn dropping_an_observer_carrier_does_not_hide_retained_payload_or_storage() {
            let start = baseline();
            let mut retained_bytes = Vec::with_capacity(64);
            retained_bytes.extend_from_slice(b"retained-leak");
            let retained_len = retained_bytes.len();
            let retained_storage = retained_bytes.capacity();
            let retained = Payload::hold(retained_len, retained_storage);

            let mut observer_bytes = Vec::with_capacity(128);
            observer_bytes.extend_from_slice(b"observer-request");
            let observer_len = observer_bytes.len();
            let observer_storage = observer_bytes.capacity();
            let observer = Payload::hold(observer_len, observer_storage);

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
    }
}
