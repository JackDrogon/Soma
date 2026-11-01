use soma_kernel::geometry::{Point, Size};
use soma_kernel::model_key::WindowKey;
use soma_kernel::pane_id::PaneId;

/// Stable identity, geometry and scrollbar policy sampled before a parse/write batch.
/// Alternate-screen repairs return refreshed geometry; dirty flags remain live in the screen store.
/// Paneless writers and parsers receive `None` instead.
#[derive(Clone, Copy, Debug)]
pub struct PaneFacts {
    /// User-visible pane number used in terminal-input notifications and diagnostics.
    pub id: PaneId,
    /// Signed top-left position in window cells, including floating-pane offsets.
    pub position: Point<i32>,
    /// Pane width and height in terminal cells at the sampling point.
    pub size: Size,
    /// Owning window's width and height in terminal cells.
    pub window_size: Size,
    /// Owning window's generation-checked registry identity.
    pub window: WindowKey,
    /// Width and height of one terminal cell in pixels, not the whole window.
    pub window_pixels: Size,
    /// Whether the resolved scrollbar policy currently shows this pane's scrollbar.
    pub scrollbar_visible: bool,
    /// Whether the resolved scrollbar policy places it over pane content.
    pub scrollbar_overlay: bool,
    /// Whether a UI mode is active instead of the pane's normal application view.
    pub mode_active: bool,
}

impl PaneFacts {
    /// Whether incremental scrolling would move cells under a visible scrollbar overlay.
    pub(crate) fn overlay_scrollbar_visible(self) -> bool {
        self.scrollbar_visible && self.scrollbar_overlay
    }
}
