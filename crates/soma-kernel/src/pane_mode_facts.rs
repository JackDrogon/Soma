//! Model-facing projections of the current pane presentation state, never stored in the model.

/// Facts consumed by application-input admission and pane status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneModeFacts {
    /// A mode currently owns the pane's input instead of the application.
    pub active: bool,
    /// The current mode requests that the pane-border status line be hidden.
    pub hide_status: bool,
}
