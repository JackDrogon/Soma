//! The role's timer tables seen as one: each domain owns a table of its own kinds, and the driver dispatches their due
//! records in the single `(due time, rank)` order one shared table had (plans/crate-decoupling.md §5).

use std::cell::RefCell;
use std::time::Instant;

use soma_client::client_timer::ClientTimer;
use soma_command::pending::run_shell_timer::RunShellTimer;
use soma_emulator::emulator_timer::EmulatorTimer;
use soma_events::monitor::monitor_timer::MonitorTimer;
use soma_mux::mux_timer::MuxTimer;
use soma_server::server_timer::ServerTimer;
use soma_timer::deadlines::{DeadlineDispatchOrder, DeadlineRevision, Deadlines, DueDeadline, TimerKind};
use soma_tty::tty_timer::TtyTimer;
use soma_ui::ui_timer::UiTimer;

/// How many timer tables a role has; [`RoleCutoffs`] keeps one revision per table, in table order.
pub(crate) const ROLE_TIMER_TABLES: usize = 8;

/// One due timer, routed by the table that owned its kind.
pub(crate) enum RoleDue {
    /// The server's tidy or redraw timer, or a pane's resize delay.
    Server(DueDeadline<ServerTimer>),
    /// An input parser's or a pane screen's timer.
    Emulator(DueDeadline<EmulatorTimer>),
    /// A session's, window's or pane's model timer, or the alert queue's.
    Mux(DueDeadline<MuxTimer>),
    /// A client's key, click, exit, status, message or format-cycle timer.
    Client(DueDeadline<ClientTimer>),
    /// A monitor's subscription scan.
    Monitor(DueDeadline<MonitorTimer>),
    /// A window's viewport-offset timer or a pane mode's timer.
    Ui(DueDeadline<UiTimer>),
    /// A delayed run-shell request's start.
    RunShell(DueDeadline<RunShellTimer>),
    /// A client terminal's timer.
    Tty(DueDeadline<TtyTimer>),
}

/// A timer kind whose due records the role knows how to route.
pub(crate) trait RoleTimerKind: TimerKind {
    /// Wraps one due record for dispatch.
    fn into_role(due: DueDeadline<Self>) -> RoleDue;
}

impl RoleTimerKind for ServerTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Server(due)
    }
}

impl RoleTimerKind for EmulatorTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Emulator(due)
    }
}

impl RoleTimerKind for MuxTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Mux(due)
    }
}

impl RoleTimerKind for ClientTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Client(due)
    }
}

impl RoleTimerKind for MonitorTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Monitor(due)
    }
}

impl RoleTimerKind for UiTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Ui(due)
    }
}

impl RoleTimerKind for RunShellTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::RunShell(due)
    }
}

impl RoleTimerKind for TtyTimer {
    fn into_role(due: DueDeadline<Self>) -> RoleDue {
        RoleDue::Tty(due)
    }
}

/// One table as the driver sees it: due times, ranks and dispatchable values, never the kinds themselves.
/// Every call borrows the records only for its own duration, so dispatch may rearm or disarm afterwards.
pub(crate) trait RoleTimerTable {
    /// The table's latest revision, frozen for one turn.
    fn cutoff(&self) -> DeadlineRevision;
    /// The due time and rank of the record [`RoleTimerTable::pop_due`] would remove next.
    fn peek_due(&self, now: Instant, cutoff: DeadlineRevision) -> Option<(Instant, DeadlineDispatchOrder)>;
    /// Removes the earliest eligible record.
    fn pop_due(&self, now: Instant, cutoff: DeadlineRevision) -> Option<RoleDue>;
    /// The earliest due time of any armed record, including ones armed after the cutoff.
    fn next_due(&self) -> Option<Instant>;
}

impl<K: RoleTimerKind> RoleTimerTable for RefCell<Deadlines<K>> {
    fn cutoff(&self) -> DeadlineRevision {
        self.borrow()
            .revision_cutoff()
    }

    fn peek_due(&self, now: Instant, cutoff: DeadlineRevision) -> Option<(Instant, DeadlineDispatchOrder)> {
        self.borrow()
            .peek_due(now, cutoff)
    }

    fn pop_due(&self, now: Instant, cutoff: DeadlineRevision) -> Option<RoleDue> {
        self.borrow_mut()
            .pop_due(now, cutoff)
            .map(K::into_role)
    }

    fn next_due(&self) -> Option<Instant> {
        self.borrow()
            .next_due()
    }
}

/// Revision cutoffs of every timer table, frozen together so timers armed during dispatch wait for a later turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoleCutoffs([DeadlineRevision; ROLE_TIMER_TABLES]);

/// Freezes the cutoff of every table at once.
pub(crate) fn cutoffs(tables: [&dyn RoleTimerTable; ROLE_TIMER_TABLES]) -> RoleCutoffs {
    RoleCutoffs(tables.map(|table| table.cutoff()))
}

/// Removes the eligible record with the earliest `(due time, rank)` across all tables. Ranks come from one role-wide
/// issuer, so this is the order a single table had.
pub(crate) fn pop_due(
    tables: [&dyn RoleTimerTable; ROLE_TIMER_TABLES],
    now: Instant,
    cutoffs: RoleCutoffs,
) -> Option<RoleDue> {
    let (index, _) = tables
        .iter()
        .zip(cutoffs.0)
        .enumerate()
        .filter_map(|(index, (table, cutoff))| Some((index, table.peek_due(now, cutoff)?)))
        .min_by_key(|(_, due)| *due)?;
    tables[index].pop_due(now, cutoffs.0[index])
}

/// The earliest due time across every table, for the driver's one sleep; `None` when nothing is armed.
pub(crate) fn next_due(tables: [&dyn RoleTimerTable; ROLE_TIMER_TABLES]) -> Option<Instant> {
    tables
        .iter()
        .filter_map(|table| table.next_due())
        .min()
}
