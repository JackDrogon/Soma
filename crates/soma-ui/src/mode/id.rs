use soma_id::mode_instance::ModeInstance;
use soma_id::model_key::PaneKey;

use crate::ui_timer::UiTimerOwner;

/// Non-owning identity of a pane's mode instance, distinct from the reusable mode descriptor.
/// The instance component keeps deadlines for an old entry separate from later entries in the same pane.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ModeId {
    pane: PaneKey,
    instance: ModeInstance,
}

impl ModeId {
    /// Identifies one mode instance within its hosting pane.
    pub fn new(pane: PaneKey, instance: ModeInstance) -> Self {
        Self {
            pane,
            instance,
        }
    }

    /// Returns the non-owning key of the hosting pane.
    pub fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Returns the instance component used to distinguish entries in the same pane.
    pub(crate) fn instance(&self) -> ModeInstance {
        self.instance
    }

    /// Names this exact entry as a timer owner without extending its lifetime.
    pub fn deadline_owner(self) -> UiTimerOwner {
        UiTimerOwner::Mode(self)
    }
}
