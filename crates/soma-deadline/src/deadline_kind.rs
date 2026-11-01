use soma_runtime::deadlines::TimerKind;

use crate::deadline_owner::DeadlineOwner;

/// Domain operation to dispatch when an owner's timer expires.
/// Each kind belongs to one owner category; the table stores no callbacks or domain objects.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeadlineKind {
    /// Runs periodic server maintenance and reclamation checks.
    ServerTidy,
    /// Ends the client's repeat-key window.
    ClientKeyRepeat,
    /// Resolves a pending mouse click after the multi-click interval.
    ClientClick,
    /// Forces exit progress after a client's flush or disconnect timeout.
    ClientExit,
    /// Requests the client's periodic status-line refresh.
    ClientStatus,
    /// Clears the client's timed status message.
    ClientMessage,
    /// Advances time-dependent format cycles used by the client's status line.
    ClientFormatCycle,
    /// Ends the server's redraw deferral interval.
    Redraw,
    /// Ends the pane's throttle interval before another queued PTY resize.
    PaneResize,
    /// Checks whether session inactivity requires locking attached clients.
    SessionLock,
    /// Marks a monitored window as silent after its configured interval.
    WindowSilenceAlert,
    /// Delivers queued window alerts to their linked sessions.
    AlertsDispatch,
    /// Ends the debounce interval for automatic window renaming.
    WindowName,
    /// Refreshes client viewports after window-offset deferral.
    WindowOffset,
    /// Flushes pane drawing held by an unfinished synchronized-output sequence.
    PaneSynchronizedOutput,
    /// Expires the pane's temporary scrollbar visibility.
    PaneScrollbar,
    /// Abandons an input sequence that has not returned to the ground state in time.
    InputGround,
    /// Expires unanswered terminal queries and releases replies queued behind them.
    InputRequest,
    /// Resolves an incomplete terminal key sequence after its wait interval.
    TtyKey,
    /// Finishes terminal startup queries, applying fallback features when needed.
    TtyStart,
    /// Clears the outstanding OSC 52 clipboard-query wait.
    TtyClipboard,
    /// Rechecks terminal output after a backpressure blocking interval.
    TtyBlock,
    /// Closes the timed pane-number display.
    DisplayPanes,
    /// Refreshes the clock displayed by a clock-mode instance.
    WindowClock,
    /// Continues copy-mode selection scrolling while the mouse is dragged.
    CopyDrag,
    /// Refreshes copy-mode backing when live pane output has changed.
    CopyRefresh,
    /// Scans a monitor's subscriptions for changed format values.
    MonitorSubscriptions,
    /// Resumes a delayed or repeating run-shell operation.
    RunShell,
}

impl TimerKind for DeadlineKind {
    type Owner = DeadlineOwner;

    /// Check the kind/owner pairing required by registration without consulting domain state.
    fn belongs_to(self, owner: DeadlineOwner) -> bool {
        use DeadlineKind::{
            AlertsDispatch, ClientClick, ClientExit, ClientFormatCycle, ClientKeyRepeat, ClientMessage,
            ClientStatus, CopyDrag, CopyRefresh, DisplayPanes, InputGround, InputRequest, MonitorSubscriptions,
            PaneResize, PaneScrollbar, PaneSynchronizedOutput, Redraw, ServerTidy, SessionLock, TtyBlock,
            TtyClipboard, TtyKey, TtyStart, WindowClock, WindowName, WindowOffset, WindowSilenceAlert,
        };
        use DeadlineOwner::{Client, Input, Monitor, Pane, Role, Session, Tty, UiMode, Window};

        matches!(
            (self, owner),
            (ServerTidy | Redraw | AlertsDispatch, Role)
                | (
                    ClientKeyRepeat
                        | ClientClick
                        | ClientExit
                        | ClientStatus
                        | ClientMessage
                        | ClientFormatCycle,
                    Client(_)
                )
                | (SessionLock, Session(_))
                | (WindowSilenceAlert | WindowName | WindowOffset, Window(_))
                | (PaneResize | PaneSynchronizedOutput | PaneScrollbar, Pane(_))
                | (InputGround | InputRequest, Input(_))
                | (TtyKey | TtyStart | TtyClipboard | TtyBlock, Tty { .. })
                | (DisplayPanes | WindowClock | CopyDrag | CopyRefresh, UiMode { .. })
                | (MonitorSubscriptions, Monitor(_))
                | (DeadlineKind::RunShell, DeadlineOwner::RunShell(_))
        )
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::model_key::ClientKey;
    use soma_runtime::deadlines::DeadlineDispatchOrder;
    use soma_slots::slot_map::SlotMap;
    use tokio::runtime::Builder;
    use tokio::time::Instant;

    use crate::deadline_kind::DeadlineKind;
    use crate::deadline_owner::DeadlineOwner;
    use crate::deadline_state::Deadlines;

    /// A kind armed for an owner of another type is a programming error, not a recoverable registration result.
    #[test]
    #[should_panic(expected = "is not a deadline of")]
    fn a_kind_of_another_owner_type_panics() {
        let runtime = Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("failed to build paused deadline runtime");
        let _entered = runtime.enter();
        let mut clients = SlotMap::<ClientKey, ()>::new();
        let client = clients.insert(());
        let mut deadlines = Deadlines::default();
        deadlines.register(
            DeadlineOwner::Client(client),
            DeadlineKind::SessionLock,
            DeadlineDispatchOrder::new(1).expect("test dispatch rank is nonzero"),
            Instant::now(),
        );
    }
}
