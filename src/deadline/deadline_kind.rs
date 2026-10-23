use crate::deadline::DeadlineOwner;
use crate::runtime::TimerKind;

/// Domain operation to dispatch when an owner's timer expires.
/// Each kind belongs to one owner category; the table stores no callbacks or domain objects.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeadlineKind {
    ServerTidy,
    ClientKeyRepeat,
    ClientClick,
    ClientExit,
    ClientStatus,
    ClientMessage,
    ClientFormatCycle,
    Redraw,
    PaneResize,
    SessionLock,
    WindowSilenceAlert,
    AlertsDispatch,
    WindowName,
    WindowOffset,
    PaneSynchronizedOutput,
    PaneScrollbar,
    InputGround,
    InputRequest,
    TtyKey,
    TtyStart,
    TtyClipboard,
    TtyBlock,
    DisplayPanes,
    WindowClock,
    CopyDrag,
    CopyRefresh,
    MonitorSubscriptions,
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
    use tokio::runtime::Builder;
    use tokio::time::Instant;

    use crate::deadline::{DeadlineKind, DeadlineOwner, Deadlines};
    use crate::kernel::model_key::ClientKey;
    use crate::runtime::DeadlineDispatchOrder;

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
        let client = ClientKey::from_parts(1, 1).expect("test client identity is nonzero");
        let mut deadlines = Deadlines::default();
        deadlines.register(
            DeadlineOwner::Client(client),
            DeadlineKind::SessionLock,
            DeadlineDispatchOrder::new(1).expect("test dispatch rank is nonzero"),
            Instant::now(),
        );
    }
}
