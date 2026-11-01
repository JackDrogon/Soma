use super::resource_census::OwnerFamily;

/// One complete accounting of everything a role owns natively.
///
/// Every field is a live count: it falls to its baseline only when the owner
/// actually releases the resource, never because a table entry was cleared.
/// `tasks_live`, `join_debt`, `roots`, `leases`, `owned_fds` and
/// `registrations` come only from the lifetime witnesses; `payload_bytes` and
/// `payload_storage` combine those witnesses with what each owner reports
/// about its own buffers. The rest are read from the owners directly.
///
/// # Examples
///
/// ```
/// use soma_runtime::census::native_resource_snapshot::NativeResourceSnapshot;
/// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = IoResources::default();
/// # let _resource = resources.try_register(UnregisteredResource::stream(socket)).unwrap();
/// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES]);
/// resources.census(&mut census);
/// let snapshot: NativeResourceSnapshot = census.finish();
/// assert_eq!((snapshot.roots, snapshot.owned_fds, snapshot.registrations), (1, 1, 1));
/// assert_eq!(snapshot.faults, 0);
///
/// drop(resources);
/// // A snapshot retains the observation, not the resource.
/// assert_eq!(snapshot.roots, 1);
/// let released = ResourceCensus::new(&[]).finish();
/// assert_eq!(released.roots, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeResourceSnapshot {
    /// Spawned futures that still exist, including one never polled and one
    /// whose abort has only been requested. A task that has finished has
    /// already dropped its future, so it is no longer live even though it is
    /// still unreaped -- that debt is `join_debt`.
    pub tasks_live: usize,
    /// Tracked tasks whose exit has not been observed yet. A finished but
    /// unreaped task keeps this nonzero, and so does a task table thrown away
    /// without joining: only a real exit observation settles the debt.
    pub join_debt: usize,
    /// Real resource roots. A closed root leaves an empty slot behind; the
    /// empty slot is not a root, and suspending a root does not remove one.
    /// Dropping the table that held a root does not remove one either, as long
    /// as a lease still holds the root open.
    pub roots: usize,
    /// Owned descriptors counted once each, wherever they currently live --
    /// in a root, in a lease that outlived its entry, or in a handoff
    /// endpoint.
    pub owned_fds: usize,
    /// Reactor registrations, which are independent of descriptors: an
    /// immediate descriptor and a restore lease never fabricate one.
    pub registrations: usize,
    /// Outstanding leases handed to tasks, witnessed on each borrower.
    pub leases: usize,
    /// Total message slots reported by the shared data-entry queue and live owner-channel ledgers.
    pub msg_capacity: usize,
    /// Unoccupied, unreserved message slots reported by those queue owners and channel ledgers.
    pub msg_available: usize,
    /// Producer-held permits inferred from reported capacity minus available and queued message slots.
    pub msg_reserved: usize,
    /// Published messages still queued, reported by the data-entry receiver and owner-channel ledgers.
    pub msg_queued: usize,
    /// Total byte-credit capacity; remains zero because no owner currently reports a byte-credit pool.
    pub byte_capacity: usize,
    /// Unclaimed byte credits; remains zero because no owner currently reports a byte-credit pool.
    pub byte_available: usize,
    /// Outstanding byte credits; remains zero because no owner currently reports a byte-credit pool.
    pub byte_held: usize,
    /// Bytes still waiting to be consumed or written, counted once at whichever
    /// owner currently holds them.
    pub payload_bytes: usize,
    /// Storage capacity backing that payload, kept separate from the payload
    /// itself because committing a read can shorten one without the other.
    pub payload_storage: usize,
    /// Tasks the resource table still expects to join. Not reported as a
    /// count of its own: it exists so that `leases` has something to be
    /// cross-checked against.
    pub tracked_tasks: usize,
    /// Required families in coverage-bit order; the gate treats this table as a contract.
    pub required: &'static [OwnerFamily],
    /// Owner-reported coverage mask: bit `i` records that `required[i]` contributed, even with zero counts.
    pub reported: u16,
    /// Accounting inconsistencies recorded by census contributors and final witness cross-checks.
    pub faults: usize,
    /// First recorded accounting fault's diagnostic, or `None` when the census found no inconsistency.
    pub first_fault: Option<&'static str>,
}

impl NativeResourceSnapshot {
    /// Families that never reported, as a stable comma-joined list. The parser
    /// rejects anything but `complete`.
    pub(super) fn coverage(self) -> String {
        let mut missing = Vec::new();
        for (index, family) in self
            .required
            .iter()
            .enumerate()
        {
            if self.reported & (1 << index) == 0 {
                missing.push(family.name());
            }
        }
        if missing.is_empty() {
            "complete".to_string()
        } else {
            missing.join(",")
        }
    }

    /// Formats stable probe fields, including coverage gaps and the first fault; reads no live owners.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// let mut census = ResourceCensus::new(&[OwnerFamily::RESOURCES, OwnerFamily::ENDPOINT]);
    /// census.cover(OwnerFamily::RESOURCES);
    /// census.add_payload(4, 8);
    /// census.fault("buffer count mismatch");
    /// census.fault("slot count mismatch");
    /// let snapshot = census.finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("payload_bytes=4 payload_storage=8 "));
    /// assert!(fields.ends_with("coverage=endpoint faults=2 first_fault=buffer count mismatch"));
    /// ```
    pub fn fields(self) -> String {
        format!(
            "tasks_live={} join_debt={} roots={} owned_fds={} registrations={} leases={} \
             msg_capacity={} msg_available={} msg_reserved={} msg_queued={} \
             byte_capacity={} byte_available={} byte_held={} \
             payload_bytes={} payload_storage={} coverage={} faults={} first_fault={}",
            self.tasks_live,
            self.join_debt,
            self.roots,
            self.owned_fds,
            self.registrations,
            self.leases,
            self.msg_capacity,
            self.msg_available,
            self.msg_reserved,
            self.msg_queued,
            self.byte_capacity,
            self.byte_available,
            self.byte_held,
            self.payload_bytes,
            self.payload_storage,
            self.coverage(),
            self.faults,
            self.first_fault
                .unwrap_or("none"),
        )
    }
}
