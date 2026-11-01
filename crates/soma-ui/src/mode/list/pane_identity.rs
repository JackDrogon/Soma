use soma_kernel::model_key::PaneKey;
use soma_mux::window::pane::Pane;

/// Non-owning registry identity of the pane hosting a mode tree.
/// An empty value is used by standalone fixtures; production initialization supplies a pane key.
#[derive(Clone, Copy, Default)]
pub struct ModePane {
    key: Option<PaneKey>,
}

impl ModePane {
    /// Non-owning hosting-pane key; standalone fixtures may have no registered pane.
    pub fn key(self) -> Option<PaneKey> {
        self.key
    }
    /// Captures pane identity without retaining a registry borrow or pinning the pane.
    pub(crate) fn new(pane: &Pane) -> Self {
        Self {
            key: Some(pane.model_key()),
        }
    }
}

/// Test access to capturing a registered pane's non-owning tree identity.
#[cfg(test)]
pub mod test_hooks {
    use super::{ModePane, Pane};

    /// Captures the hosting pane's non-owning registry identity.
    pub fn new(pane: &Pane) -> ModePane {
        ModePane::new(pane)
    }
}
