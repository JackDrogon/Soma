/// Owned cell geometry snapshot matching tmux's `struct layout_geometry`.
/// Sizes are terminal cells and offsets are signed window-relative cell coordinates;
/// floating panes may extend beyond the window. This value retains no layout node.
#[derive(Copy, Clone)]
pub struct LayoutGeometry {
    /// Horizontal extent in terminal cells, excluding surrounding borders.
    pub sx: u32,
    /// Vertical extent in terminal cells, excluding surrounding borders.
    pub sy: u32,
    /// Signed horizontal origin in window-relative terminal cells.
    pub xoff: i32,
    /// Signed vertical origin in window-relative terminal cells.
    pub yoff: i32,
}

/// Split axis or pane-leaf tag matching tmux's `enum layout_type`.
/// Only the declared constants represent layout kinds; node ownership stays with `LayoutTree`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LayoutCellKind(u32);

impl LayoutCellKind {
    /// A horizontal split arranging child cells side by side (`LAYOUT_LEFTRIGHT`).
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    /// A vertical split stacking child cells from top to bottom (`LAYOUT_TOPBOTTOM`).
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
    /// A leaf cell assigned to one pane rather than further children (`LAYOUT_WINDOWPANE`).
    pub const LAYOUT_WINDOWPANE: Self = Self(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_directions_and_pane_leaves_remain_distinct() {
        assert!(LayoutCellKind::LAYOUT_LEFTRIGHT != LayoutCellKind::LAYOUT_TOPBOTTOM);
        assert!(LayoutCellKind::LAYOUT_LEFTRIGHT != LayoutCellKind::LAYOUT_WINDOWPANE);
        assert!(LayoutCellKind::LAYOUT_TOPBOTTOM != LayoutCellKind::LAYOUT_WINDOWPANE);
    }
}
