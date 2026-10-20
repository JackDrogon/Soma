use super::OwnerFamily;

/// One complete accounting of everything a role owns natively.
///
/// Every field is a live count: it falls to its baseline only when the owner
/// actually releases the resource, never because a table entry was cleared.
/// `tasks_live`, `join_debt`, `roots`, `leases`, `owned_fds` and
/// `registrations` come only from the lifetime witnesses; `payload_bytes` and
/// `payload_storage` combine those witnesses with what each owner reports
/// about its own buffers. The rest are read from the owners directly.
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
    pub msg_capacity: usize,
    pub msg_available: usize,
    pub msg_reserved: usize,
    pub msg_queued: usize,
    pub byte_capacity: usize,
    pub byte_available: usize,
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
    pub reported: u16,
    pub faults: usize,
    pub first_fault: Option<&'static str>,
}

impl NativeResourceSnapshot {
    /// Families that never reported, as a stable comma-joined list. The parser
    /// rejects anything but `complete`.
    pub(super) fn coverage(self) -> String {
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

    /// Formats stable probe fields, including coverage gaps and the first fault; reads no live owners.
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
