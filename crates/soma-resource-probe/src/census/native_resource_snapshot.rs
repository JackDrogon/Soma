use super::resource_census::OwnerFamily;

/// One complete accounting of everything a role owns natively.
///
/// The scheduler reports live task futures and the resource table reports stream entries.
/// `owned_fds` and `registrations` come only from lifetime witnesses; `payload_bytes` and
/// `payload_storage` combine those witnesses with each owner's buffers. Observing retains no resource.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::census::native_resource_snapshot::NativeResourceSnapshot;
/// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
/// use soma_resource_probe::witness::payload::Payload;
///
/// const BUFFERS: OwnerFamily = OwnerFamily::new("buffers");
/// let payload = Payload::hold(4, 8);
/// let mut census = ResourceCensus::new(&[BUFFERS]);
/// census.cover(BUFFERS);
/// let snapshot: NativeResourceSnapshot = census.finish();
/// assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), (4, 8));
/// assert_eq!(snapshot.faults, 0);
///
/// drop(payload);
/// // A snapshot retains the observation, not the resource.
/// assert_eq!(snapshot.payload_bytes, 4);
/// let released = ResourceCensus::new(&[]).finish();
/// assert_eq!(released.payload_bytes, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeResourceSnapshot {
    /// Task futures still alive on this role thread, including those not yet polled or awaiting cancellation.
    pub tasks_live: usize,
    /// Resource-table entries, including failed streams whose owners have not closed them.
    pub streams: usize,
    /// Owned descriptors counted once each, wherever they currently live --
    /// in a stream, a handoff carrier or a retained owner.
    pub owned_fds: usize,
    /// Reactor registrations, which are independent of descriptors: an
    /// immediate descriptor never fabricates one.
    pub registrations: usize,
    /// Bytes still waiting to be consumed or written, counted once at whichever
    /// owner currently holds them.
    pub payload_bytes: usize,
    /// Storage capacity backing that payload, kept separate from the payload
    /// itself because committing a read can shorten one without the other.
    pub payload_storage: usize,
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
    /// use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
    ///
    /// const STREAMS: OwnerFamily = OwnerFamily::new("streams");
    /// const TASKS: OwnerFamily = OwnerFamily::new("tasks");
    /// let mut census = ResourceCensus::new(&[STREAMS, TASKS]);
    /// census.cover(STREAMS);
    /// census.add_payload(4, 8);
    /// census.fault("buffer count mismatch");
    /// census.fault("slot count mismatch");
    /// let snapshot = census.finish();
    /// let fields = snapshot.fields();
    /// assert!(fields.contains("payload_bytes=4 payload_storage=8 "));
    /// assert!(fields.ends_with("coverage=tasks faults=2 first_fault=buffer count mismatch"));
    /// ```
    pub fn fields(self) -> String {
        format!(
            "tasks_live={} streams={} owned_fds={} registrations={} \
             payload_bytes={} payload_storage={} coverage={} faults={} first_fault={}",
            self.tasks_live,
            self.streams,
            self.owned_fds,
            self.registrations,
            self.payload_bytes,
            self.payload_storage,
            self.coverage(),
            self.faults,
            self.first_fault
                .unwrap_or("none"),
        )
    }
}
