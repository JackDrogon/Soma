//! Model-facing projections of the current pane presentation state, never stored in the model.

/// Facts consumed by application-input admission and pane status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneModeFacts {
    pub active: bool,
    pub hide_status: bool,
}
