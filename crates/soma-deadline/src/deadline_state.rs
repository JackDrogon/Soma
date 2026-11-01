use std::array;
use std::cell::{Cell, RefCell};

use soma_runtime::deadlines;
use soma_runtime::deadlines::{DeadlineDispatchOrder, DeadlineRevision};
use tokio::time::Instant;

use crate::deadline_kind::DeadlineKind;
use crate::deadline_owner::DeadlineOwner;

/// The role's deadline table, keyed by domain owner and kind.
pub type Deadlines = deadlines::Deadlines<DeadlineKind>;
/// A due deadline popped from the role's table.
pub type DueDeadline = deadlines::DueDeadline<DeadlineKind>;

/// Role-local deadline records and the issuer of stable equal-time dispatch ranks.
/// Callers borrow the records only for table operations, never across callbacks or owner destruction.
pub struct DeadlineState {
    records: RefCell<Deadlines>,
    next_deadline_order: Cell<u64>,
    role_deadline_orders: [Cell<Option<DeadlineDispatchOrder>>; 3],
}

impl DeadlineState {
    /// Starts an empty role-local table with the first stable dispatch rank set to one.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(Deadlines::default()),
            next_deadline_order: Cell::new(1),
            role_deadline_orders: array::from_fn(|_| Cell::new(None)),
        }
    }

    /// Lends the original cell without a guard so dispatch and parser teardown may rearm or disarm.
    pub fn records(&self) -> &RefCell<Deadlines> {
        &self.records
    }

    /// Arms or resets one deadline immediately, releasing the table borrow before returning.
    pub fn arm(
        &self,
        owner: DeadlineOwner,
        kind: DeadlineKind,
        order: DeadlineDispatchOrder,
        at: Instant,
    ) -> DeadlineRevision {
        self.records
            .borrow_mut()
            .register(owner, kind, order, at)
    }

    /// Disarms one deadline immediately, returning whether it was armed.
    pub fn disarm(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.records
            .borrow_mut()
            .cancel(owner, kind)
    }

    /// Hands one armed deadline to a new owner identity unchanged, returning whether it was armed.
    pub fn transfer(&self, from: DeadlineOwner, to: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.records
            .borrow_mut()
            .transfer(from, to, kind)
    }

    /// Removes every deadline for a retiring owner immediately, returning the number removed.
    pub fn remove_owner(&self, owner: DeadlineOwner) -> usize {
        self.records
            .borrow_mut()
            .remove_owner(owner)
    }

    /// Reports whether one owner/kind deadline is armed, borrowing the table only for the query.
    pub fn is_armed(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.records
            .borrow()
            .is_armed(owner, kind)
    }

    /// Returns the role owner's persistent rank for one of its three deadlines.
    /// Accepts only tidy, redraw and alerts deadlines; another kind panics.
    pub fn role_deadline_order(&self, kind: DeadlineKind) -> DeadlineDispatchOrder {
        let index = match kind {
            DeadlineKind::ServerTidy => 0,
            DeadlineKind::Redraw => 1,
            DeadlineKind::AlertsDispatch => 2,
            _ => panic!("{kind:?} is not a role deadline"),
        };
        if let Some(order) = self.role_deadline_orders[index].get() {
            return order;
        }
        let order = self.new_deadline_order();
        self.role_deadline_orders[index].set(Some(order));
        order
    }

    /// Allocates a stable tie-break rank retained across disarm and rearm.
    /// The u64 sequence starts at 1 and cannot run out within a process lifetime.
    pub fn new_deadline_order(&self) -> DeadlineDispatchOrder {
        let rank = self
            .next_deadline_order
            .get();
        self.next_deadline_order
            .set(rank + 1);
        DeadlineDispatchOrder::new(rank).expect("deadline ranks start at 1")
    }
}

impl Default for DeadlineState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use soma_runtime::flow::write_protocol::ResourceEpoch;
    use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    use soma_runtime::io_resources::lifecycle::QuiesceIntent;

    use super::*;

    /// Obtains both parts of the timer identity from the resource's real lifecycle owner.
    fn registered_resource() -> (IoResources, ResourceEpoch) {
        let (socket, _peer) = UnixStream::pair().unwrap();
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(socket.into()))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        (resources, source)
    }

    #[test]
    fn arm_disarm_and_retire_release_the_table_borrow() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let deadlines = DeadlineState::new();
        let (_resources, source) = registered_resource();
        let owner = DeadlineOwner::Tty {
            resource: source.resource(),
            epoch: source.epoch(),
        };
        let order = deadlines.new_deadline_order();
        let now = Instant::now();

        let first = deadlines.arm(owner, DeadlineKind::TtyKey, order, now);
        let second = deadlines.arm(owner, DeadlineKind::TtyKey, order, now);
        assert!(second > first, "rearming issues a new revision");
        assert!(deadlines.disarm(owner, DeadlineKind::TtyKey));
        assert!(!deadlines.disarm(owner, DeadlineKind::TtyKey));

        deadlines.arm(owner, DeadlineKind::TtyKey, order, now);
        deadlines.arm(owner, DeadlineKind::TtyClipboard, deadlines.new_deadline_order(), now);
        assert_eq!(deadlines.remove_owner(owner), 2);
        assert_eq!(deadlines.remove_owner(owner), 0);
        assert!(
            !deadlines
                .records()
                .borrow()
                .is_armed(owner, DeadlineKind::TtyKey)
        );
    }

    #[test]
    fn transfer_moves_the_same_arm_to_the_new_owner() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let deadlines = DeadlineState::new();
        let (mut resources, source) = registered_resource();
        let resource = source.resource();
        let old = DeadlineOwner::Tty {
            resource,
            epoch: source.epoch(),
        };
        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .unwrap();
        resources
            .finish_quiesce(resource)
            .unwrap();
        let resumed = resources
            .resume(resource)
            .unwrap();
        let new = DeadlineOwner::Tty {
            resource,
            epoch: resumed.epoch(),
        };
        let now = Instant::now();
        let revision = deadlines.arm(old, DeadlineKind::TtyKey, deadlines.new_deadline_order(), now);

        assert!(deadlines.transfer(old, new, DeadlineKind::TtyKey));
        assert!(!deadlines.is_armed(old, DeadlineKind::TtyKey));
        assert!(!deadlines.transfer(old, new, DeadlineKind::TtyKey), "nothing left to move");
        // The moved record fires as the original arm: same due time and revision, now owned by `new`.
        let due = deadlines
            .records()
            .borrow_mut()
            .pop_due(now, revision)
            .expect("the transferred deadline is due");
        assert_eq!((due.owner, due.kind, due.revision), (new, DeadlineKind::TtyKey, revision));
    }
}
