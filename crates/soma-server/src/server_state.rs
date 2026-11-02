use std::cell::{Cell, RefCell};

use soma_client::client_flags::ClientFlags;
use soma_timer::deadlines::DeadlineDispatchOrder;

use crate::acl::server_acl_map::ServerAclMap;
use crate::pane_editor::PaneEditors;
use crate::pane_wait::PaneWaits;
use crate::server_timer::{ServerTimerTable, ServerTimers};

/// Mutable state owned by one server role root.
/// Collects upstream `server.c` globals: shutdown and listener requests,
/// and ACL storage, plus the server's own timers and the work waiting on pane exits. Marked targets belong to mux;
/// the message log to ui; the turn clock to runtime.
pub struct ServerState {
    client_flags: Cell<ClientFlags>,
    exit_requested: Cell<bool>,
    listener_rebuild_requested: Cell<bool>,
    acl_entries: RefCell<ServerAclMap>,
    socket_attached: Cell<Option<bool>>,
    timers: ServerTimerTable,
    tidy_order: Cell<Option<DeadlineDispatchOrder>>,
    redraw_order: Cell<Option<DeadlineDispatchOrder>>,
    pane_waits: PaneWaits,
    // Editor files unlink on drop; teardown has already delivered or abandoned every live editor.
    pane_editors: PaneEditors,
}

impl ServerState {
    /// Creates an idle server state with no sampled attachment state.
    /// Listener creation, ACL initialization and the first turn's wall-clock sample happen later.
    pub fn new() -> Self {
        Self {
            client_flags: Cell::new(ClientFlags::empty()),
            exit_requested: Cell::new(false),
            listener_rebuild_requested: Cell::new(false),
            acl_entries: RefCell::new(ServerAclMap::default()),
            socket_attached: Cell::new(None),
            timers: ServerTimerTable::default(),
            tidy_order: Cell::new(None),
            redraw_order: Cell::new(None),
            pane_waits: PaneWaits::default(),
            pane_editors: PaneEditors::default(),
        }
    }

    /// The server's tidy, redraw and pane resize timers.
    pub fn timers(&self) -> &ServerTimerTable {
        &self.timers
    }

    /// The queue item waiting for each pane's exit.
    pub fn pane_waits(&self) -> &PaneWaits {
        &self.pane_waits
    }

    /// The editor file of each pane running an editor.
    pub fn pane_editors(&self) -> &PaneEditors {
        &self.pane_editors
    }

    /// The tidy timer's rank, allocated on first use and kept across rearming like tmux's one static event.
    pub(crate) fn tidy_order(&self, timers: ServerTimers<'_>) -> DeadlineDispatchOrder {
        Self::kept_order(&self.tidy_order, timers)
    }

    /// The redraw timer's rank, allocated on first use and kept across rearming like tmux's one static event.
    pub(crate) fn redraw_order(&self, timers: ServerTimers<'_>) -> DeadlineDispatchOrder {
        Self::kept_order(&self.redraw_order, timers)
    }

    fn kept_order(
        slot: &Cell<Option<DeadlineDispatchOrder>>,
        timers: ServerTimers<'_>,
    ) -> DeadlineDispatchOrder {
        if let Some(order) = slot.get() {
            return order;
        }
        let order = timers.new_order();
        slot.set(Some(order));
        order
    }

    /// Server's inherited flags for newly accepted clients; the cell lives with this role root.
    pub fn client_flags(&self) -> &Cell<ClientFlags> {
        &self.client_flags
    }

    /// Shutdown request observed by the server turn, not confirmation that cleanup has completed.
    pub fn exit_requested(&self) -> &Cell<bool> {
        &self.exit_requested
    }

    /// Deferred listener-rebuild request consumed by the owning server turn.
    pub fn listener_rebuild_requested(&self) -> &Cell<bool> {
        &self.listener_rebuild_requested
    }

    /// Runs a synchronous ACL mutation while exclusively borrowing this server's entries.
    /// The callback must not re-enter ACL access before this borrow ends.
    pub(crate) fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        use_entries(
            &mut self
                .acl_entries
                .borrow_mut(),
        )
    }

    /// Commits attachment state before filesystem access, retaining tmux's change-only update rule.
    pub(crate) fn socket_attachment_changed(&self, attached: bool) -> bool {
        self.socket_attached
            .replace(Some(attached))
            != Some(attached)
    }
}

impl Default for ServerState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use soma_timer::deadlines::DispatchOrders;
    use soma_timer::timer_table::Timers;

    use super::*;
    use crate::server_timer::{ServerTimer, ServerTimerOwner};

    /// Given the tidy and redraw timers, when each is armed, disarmed and rearmed, then each keeps its own rank.
    #[test]
    fn tidy_and_redraw_keep_separate_ranks_across_rearming() {
        // Given
        let state = ServerState::new();
        let orders = DispatchOrders::default();
        let timers = Timers::new(state.timers(), &orders, Instant::now());
        let tidy = state.tidy_order(timers);
        let redraw = state.redraw_order(timers);
        assert!(tidy < redraw);

        // When / Then
        for (kind, order) in [(ServerTimer::Tidy, tidy), (ServerTimer::Redraw, redraw)] {
            timers.arm(ServerTimerOwner::Server, kind, order, timers.now());
            assert!(timers.disarm(ServerTimerOwner::Server, kind));
        }
        assert_eq!(state.tidy_order(timers), tidy);
        assert_eq!(state.redraw_order(timers), redraw);
        assert_eq!(orders.next(), DeadlineDispatchOrder::new(3).unwrap());
    }
}
