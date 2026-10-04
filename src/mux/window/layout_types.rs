pub use crate::mux::layout::LayoutTree;

#[derive(Copy, Clone)]
pub struct LayoutGeometry {
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LayoutCellKind(u32);

impl LayoutCellKind {
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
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
