use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct ModeId {
    pub(crate) pane: PaneKey,
    pub(crate) instance: ModeInstance,
}

impl ModeId {
    pub(crate) fn deadline_owner(self) -> DeadlineOwner {
        DeadlineOwner::UiMode {
            pane: self.pane,
            instance: self.instance,
        }
    }
}
