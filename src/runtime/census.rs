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
//! * Every owner family reports itself. A family that is not wired leaves the snapshot incomplete
//!   instead of contributing a clean zero, and an incomplete snapshot can never pass the gate.
//! * Every subtraction is checked, and every witness is cross-checked against the owner it
//!   describes. An underflow or a disagreement becomes a recorded fault instead of being saturated
//!   away.
//!
//! The observer keeps diagnostic state only. It never clones a `Sender`, holds
//! a descriptor or retains a lease, so taking a census cannot extend any
//! resource's lifetime.

use crate::app::driver::IoContext;
use crate::runtime::witness;

/// Owner families that each contribute part of the census.
///
/// The gate treats the set as a contract: `OwnerFamily::ALL` must all report,
/// so adding a family without wiring it fails closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OwnerFamily {
    /// The tasks `IoResources` is still expecting to join. Its roots, leases,
    /// descriptors and registrations report through their own witnesses.
    Resources,
    /// The shared data-entry message slots and byte credits.
    PublicFlow,
    /// Control, pane and pipe endpoints reachable from their model owners.
    Endpoint,
    /// Control clients: reply lines queued in blocks and notifications held
    /// back behind an open guard block. Neither has reached an endpoint yet,
    /// so neither is part of the endpoint family's backlog.
    Control,
    /// Registry jobs and their pending input.
    Job,
    /// Client files: buffered bytes and immediate pending writes.
    File,
    /// IPC peers: message backlog and the descriptors those messages carry.
    Peer,
    /// Client TTYs: pending input, output backlog and submitted-but-unwritten
    /// bytes.
    Tty,
    /// Payload that has left a task but has not reached its owner yet.
    Transit,
    /// Bytes a running transport task holds in its own locals: a partial codec
    /// frame, the current read batch, a decoded message the input route could
    /// not take, an encoded or queued write it has not finished. A task is not
    /// a table, so each of these carries its own witness instead.
    TransportLocals,
    /// The per-owner output and event channels, whose message slots and byte
    /// capacity are separate pools from the shared data entry. Only their
    /// payload is reported today, not their own slots.
    OwnerChannels,
    /// Descriptors passed over a peer socket as `SCM_RIGHTS`. Each one carries
    /// its own witness from the moment the role acquires it -- a raw fd handed
    /// to `proc_send`, or a descriptor `recvmsg` produced -- and keeps it
    /// across every handover: a dispatch consumer that keeps one parks it in a
    /// carrier of its own, so the count follows the descriptor rather than the
    /// table that happens to name it.
    ScmRights,
}

impl OwnerFamily {
    const ALL: [Self; 12] = [
        Self::Resources,
        Self::PublicFlow,
        Self::Endpoint,
        Self::Control,
        Self::Job,
        Self::File,
        Self::Peer,
        Self::Tty,
        Self::Transit,
        Self::TransportLocals,
        Self::OwnerChannels,
        Self::ScmRights,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Resources => "resources",
            Self::PublicFlow => "public-flow",
            Self::Endpoint => "endpoint",
            Self::Control => "control",
            Self::Job => "job",
            Self::File => "file",
            Self::Peer => "peer",
            Self::Tty => "tty",
            Self::Transit => "transit",
            Self::TransportLocals => "transport-locals",
            Self::OwnerChannels => "owner-channels",
            Self::ScmRights => "scm-rights",
        }
    }

    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// One complete accounting of everything a role owns natively.
///
/// Every field is a live count: it falls to its baseline only when the owner
/// actually releases the resource, never because a table entry was cleared.
/// `tasks_live`, `join_debt`, `roots`, `leases`, `owned_fds` and
/// `registrations` come only from the lifetime witnesses; `payload_bytes` and
/// `payload_storage` combine those witnesses with what each owner reports
/// about its own buffers. The rest are read from the owners directly.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct NativeResourceSnapshot {
    /// Spawned futures that still exist, including one never polled and one
    /// whose abort has only been requested. A task that has finished has
    /// already dropped its future, so it is no longer live even though it is
    /// still unreaped -- that debt is `join_debt`.
    pub(crate) tasks_live: usize,
    /// Tracked tasks whose exit has not been observed yet. A finished but
    /// unreaped task keeps this nonzero, and so does a task table thrown away
    /// without joining: only a real exit observation settles the debt.
    pub(crate) join_debt: usize,
    /// Real resource roots. A closed root leaves an empty slot behind; the
    /// empty slot is not a root, and suspending a root does not remove one.
    /// Dropping the table that held a root does not remove one either, as long
    /// as a lease still holds the root open.
    pub(crate) roots: usize,
    /// Owned descriptors counted once each, wherever they currently live --
    /// in a root, in a lease that outlived its entry, or in a handoff
    /// endpoint.
    pub(crate) owned_fds: usize,
    /// Reactor registrations, which are independent of descriptors: an
    /// immediate descriptor and a restore lease never fabricate one.
    pub(crate) registrations: usize,
    /// Outstanding leases handed to tasks, witnessed on each borrower.
    pub(crate) leases: usize,
    pub(crate) msg_capacity: usize,
    pub(crate) msg_available: usize,
    pub(crate) msg_reserved: usize,
    pub(crate) msg_queued: usize,
    pub(crate) byte_capacity: usize,
    pub(crate) byte_available: usize,
    pub(crate) byte_held: usize,
    /// Bytes still waiting to be consumed or written, counted once at whichever
    /// owner currently holds them.
    pub(crate) payload_bytes: usize,
    /// Storage capacity backing that payload, kept separate from the payload
    /// itself because committing a read can shorten one without the other.
    pub(crate) payload_storage: usize,
    /// Tasks the resource table still expects to join. Not reported as a
    /// count of its own: it exists so that `leases` has something to be
    /// cross-checked against.
    tracked_tasks: usize,
    reported: u16,
    faults: usize,
    first_fault: Option<&'static str>,
}

impl NativeResourceSnapshot {
    /// Families that never reported, as a stable comma-joined list. The parser
    /// rejects anything but `complete`.
    fn coverage(self) -> String {
        let missing: Vec<&'static str> = OwnerFamily::ALL
            .into_iter()
            .filter(|family| self.reported & family.bit() == 0)
            .map(OwnerFamily::name)
            .collect();
        if missing.is_empty() {
            "complete".to_string()
        } else {
            missing.join(",")
        }
    }

    pub(crate) fn fields(self) -> String {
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
            self.first_fault.unwrap_or("none"),
        )
    }
}

/// Accumulator handed to each owner family.
///
/// Contributors only add what they genuinely own; the checked helpers turn a
/// disagreement into a fault so that a broken observer fails the gate instead
/// of reporting a comfortable zero.
pub(crate) struct ResourceCensus {
    snapshot: NativeResourceSnapshot,
}

impl ResourceCensus {
    fn new() -> Self {
        Self {
            snapshot: NativeResourceSnapshot::default(),
        }
    }

    /// Record that `family` has reported. Contributors call this even when they
    /// own nothing, which is what distinguishes a true zero from a gap.
    pub(crate) fn cover(&mut self, family: OwnerFamily) {
        self.snapshot.reported |= family.bit();
    }

    pub(crate) fn fault(&mut self, reason: &'static str) {
        self.snapshot.faults += 1;
        self.snapshot.first_fault.get_or_insert(reason);
    }

    /// Subtract with the failure recorded rather than saturated: a negative
    /// difference means the two sides of an invariant disagree.
    pub(crate) fn checked_difference(
        &mut self,
        larger: usize,
        smaller: usize,
        reason: &'static str,
    ) -> usize {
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
        let live = witness::live_counts();
        if live.imbalances != 0 {
            self.fault("a lifetime witness was released without a matching hold");
        }
        self.snapshot.tasks_live = live.tasks;
        self.snapshot.join_debt = live.join_debt;
        self.snapshot.roots = live.roots;
        self.snapshot.leases = live.leases;
        self.snapshot.owned_fds = live.descriptors;
        self.snapshot.registrations = live.registrations;
        self.snapshot.payload_bytes += live.payload_bytes;
        self.snapshot.payload_storage += live.payload_storage;
    }

    /// Tasks a resource table is still expecting to join.
    ///
    /// This is the one half of the lease invariant no witness can supply: a
    /// lease is held by a running task, so a lease with no task behind it is a
    /// borrower that outlived the task it was leased for.
    pub(crate) fn add_tracked_tasks(&mut self, tracked: usize) {
        self.snapshot.tracked_tasks += tracked;
    }

    /// Message slots of one bounded channel. `reserved` is what neither the
    /// queue nor the free pool accounts for: permits a producer still holds.
    pub(crate) fn add_message_slots(&mut self, capacity: usize, available: usize, queued: usize) {
        let accounted = available + queued;
        let reserved = self.checked_difference(
            capacity,
            accounted,
            "message slots exceed the channel capacity",
        );
        self.snapshot.msg_capacity += capacity;
        self.snapshot.msg_available += available;
        self.snapshot.msg_queued += queued;
        self.snapshot.msg_reserved += reserved;
    }

    pub(crate) fn add_byte_credits(&mut self, capacity: usize, available: usize) {
        let held =
            self.checked_difference(capacity, available, "byte credits exceed the credit pool");
        self.snapshot.byte_capacity += capacity;
        self.snapshot.byte_available += available;
        self.snapshot.byte_held += held;
    }

    /// Payload an owner currently holds, with the storage that backs it.
    pub(crate) fn add_payload(&mut self, bytes: usize, storage: usize) {
        if storage < bytes {
            self.fault("payload exceeds the storage holding it");
        }
        self.snapshot.payload_bytes += bytes;
        self.snapshot.payload_storage += storage;
    }

    /// Payload an owner has accepted but whose storage it cannot point at,
    /// such as bytes handed to a task and not yet acknowledged. Reporting the
    /// byte count as its own capacity would invent an allocation, so the
    /// storage side is left to whoever really holds the buffer.
    pub(crate) fn add_unbacked_payload(&mut self, bytes: usize) {
        self.snapshot.payload_bytes += bytes;
    }

    fn finish(mut self) -> NativeResourceSnapshot {
        self.adopt_witnessed_lifetimes();
        if self.snapshot.leases > self.snapshot.tracked_tasks {
            self.fault("a root lease outlived every tracked task");
        }
        self.snapshot
    }
}

/// Control, pane and pipe endpoints, reached through the model owners that
/// hold them.
///
/// A `-CC` control client uses one endpoint for both directions, so the walk
/// must visit each endpoint once rather than once per handle.
fn census_endpoints(io: &mut IoContext<'_>, census: &mut ResourceCensus) {
    let mut visited: Vec<*mut crate::app::endpoint::NativeEndpoint> = Vec::new();
    let mut visit = |handle: crate::app::endpoint::EndpointHandle, census: &mut ResourceCensus| {
        let endpoint = handle.get();
        if endpoint.is_null() || visited.contains(&endpoint) {
            return;
        }
        visited.push(endpoint);
        // SAFETY: model owners keep their endpoint allocations until close
        // completes, and the census runs on the role thread between turns.
        unsafe { (*endpoint).census(census) };
    };

    let (clients, panes) = unsafe {
        io.model_handle()
            .with_registry(|registry| (registry.client_pointers(), registry.pane_pointers()))
    };
    for client in clients {
        let control = unsafe { (*client).control_state };
        if control.is_null() {
            continue;
        }
        visit(unsafe { (*control).read_endpoint }, census);
        visit(unsafe { (*control).write_endpoint }, census);
    }
    for pane in panes {
        visit(unsafe { (*pane).endpoint }, census);
        visit(unsafe { (*pane).pipe_endpoint }, census);
    }
    census.cover(OwnerFamily::Endpoint);
}

/// Walk every owner family once, in the order a reader would follow the data:
/// the shared flow and resource table first, then the owners that hold payload.
///
/// Payload that has left a task rides its own witness from the moment it is
/// enqueued, so the transit family has nothing left to walk and only has to
/// declare that it reported. The bytes a task holds in its own locals are the
/// same story from the other side: no owner can reach into a running future,
/// so each local carrier witnesses itself and the transport-locals family also
/// only declares. A passed `SCM_RIGHTS` descriptor is the same story once
/// more: it rides a witness while it is in flight, and a dispatch consumer
/// that keeps one -- identification parking stdin or stdout on a client --
/// moves it into a carrier of its own rather than storing a plain number, so
/// that family only declares as well.
pub(crate) fn collect(io: &mut IoContext<'_>) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new();

    io.census_flow(&mut census);
    crate::runtime::channel::census(&mut census);
    io.resources().census(&mut census);
    census_endpoints(io, &mut census);
    crate::control::census(io, &mut census);
    io.jobs.census(&mut census);
    crate::app::file::census(io, &mut census);
    crate::process::proc::census(&mut census);
    crate::terminal::tty::census(io, &mut census);
    census.cover(OwnerFamily::Transit);
    census.cover(OwnerFamily::TransportLocals);
    census.cover(OwnerFamily::ScmRights);

    census.finish()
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
pub(crate) fn collect_after_owners() -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new();
    crate::runtime::channel::census(&mut census);
    census.finish()
}

/// TEST-ONLY one-line observation of a real native snapshot.
///
/// libtest captures stdout unless `--nocapture` is set, so this stays out of
/// ordinary test output. The prefix is the stable parse key; the rest is
/// [`NativeResourceSnapshot::fields`] taken from the snap the test already
/// holds. Nothing here edits a count.
#[cfg(test)]
pub(crate) fn emit_native_resource_proof(
    case: &'static str,
    phase: &'static str,
    snapshot: NativeResourceSnapshot,
) {
    println!(
        "native-resource-proof case={case} phase={phase} {}",
        snapshot.fields()
    );
}

#[cfg(test)]
#[path = "census_tests.rs"]
mod owner_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreported_family_keeps_the_snapshot_incomplete() {
        let mut census = ResourceCensus::new();
        for family in OwnerFamily::ALL {
            if family != OwnerFamily::Peer {
                census.cover(family);
            }
        }
        assert_eq!(census.finish().coverage(), "peer");
    }

    #[test]
    fn a_fully_reported_census_is_complete_and_keeps_zeroes_visible() {
        let mut census = ResourceCensus::new();
        for family in OwnerFamily::ALL {
            census.cover(family);
        }
        let snapshot = census.finish();
        assert_eq!(snapshot.coverage(), "complete");
        assert!(snapshot.fields().contains("roots=0"));
        assert!(snapshot.fields().contains("first_fault=none"));
    }

    #[test]
    fn disagreeing_witnesses_fault_instead_of_saturating() {
        let mut census = ResourceCensus::new();
        census.add_message_slots(4, 3, 2);
        census.add_byte_credits(10, 12);
        census.add_payload(16, 8);
        let snapshot = census.finish();
        assert_eq!(snapshot.faults, 3);
        assert_eq!(
            snapshot.first_fault,
            Some("message slots exceed the channel capacity")
        );
        assert_eq!(snapshot.msg_reserved, 0);
        assert_eq!(snapshot.byte_held, 0);
    }

    #[test]
    fn unbacked_payload_does_not_invent_the_storage_behind_it() {
        let mut census = ResourceCensus::new();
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
        ResourceCensus::new().finish()
    }
}
