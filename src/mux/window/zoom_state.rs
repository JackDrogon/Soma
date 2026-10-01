use super::LayoutNodeKey;

/// The original layout retained while a window temporarily shows its zoom layout.
#[derive(Default)]
pub(super) struct ZoomState {
    saved_root: Option<LayoutNodeKey>,
}

impl ZoomState {
    pub(super) fn saved_root(&self) -> Option<LayoutNodeKey> {
        self.saved_root
    }

    pub(super) fn save_layout(&mut self, root: Option<LayoutNodeKey>) {
        self.saved_root = root;
    }

    pub(super) fn restore_layout(&mut self) -> Option<LayoutNodeKey> {
        self.saved_root
            .take()
    }
}
