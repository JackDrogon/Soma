use crate::kernel::geometry::{Point, Size};
use crate::kernel::model_key::WindowKey;
use crate::kernel::pane_id::PaneId;

/// Stable identity, geometry and scrollbar policy sampled before a parse/write batch.
/// Alternate-screen repairs return refreshed geometry; dirty flags remain live in the screen store.
/// Paneless writers and parsers receive `None` instead.
#[derive(Clone, Copy, Debug)]
pub struct PaneFacts {
    pub id: PaneId,
    pub position: Point<i32>,
    pub size: Size,
    pub window_size: Size,
    pub window: WindowKey,
    pub window_pixels: Size,
    pub scrollbar_visible: bool,
    pub scrollbar_overlay: bool,
    pub mode_active: bool,
}

impl PaneFacts {
    /// Whether incremental scrolling would move cells under a visible scrollbar overlay.
    pub(in crate::emulator) fn overlay_scrollbar_visible(self) -> bool {
        self.scrollbar_visible && self.scrollbar_overlay
    }
}
