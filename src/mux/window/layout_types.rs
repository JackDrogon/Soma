pub use crate::mux::layout::LayoutTree;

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
