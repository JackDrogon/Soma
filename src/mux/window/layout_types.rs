use super::*;

/// Current and saved layouts share one window-owned arena.
#[derive(Default)]
pub struct LayoutTree {
    pub(crate) nodes: GenerationalSlots<LayoutNodeKey, LayoutNode>,
    pub(crate) model: Option<ModelHandle>,
}

pub(crate) struct LayoutNode {
    pub(crate) kind: LayoutCellKind,
    pub(crate) floating: bool,
    pub(crate) parent: Option<LayoutNodeKey>,
    pub(crate) children: Vec<LayoutNodeKey>,
    pub(crate) geometry: LayoutGeometry,
    pub(crate) floating_geometry: LayoutGeometry,
    pub(crate) pane: Option<PaneKey>,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct LayoutGeometry {
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct LayoutCellKind(pub u32);

impl LayoutCellKind {
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
    pub const LAYOUT_WINDOWPANE: Self = Self(2);
}
