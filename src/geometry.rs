//! Cell-grid coordinates and extents shared by the terminal, mux and ui domains.
//!
//! Group coordinates that travel together (`x`/`y`, `width`/`height`, offset plus size) instead of spreading
//! them over separate fields, parameters or out-pointers. Origins are unsigned unless the value can really be
//! negative (floating panes placed partly off-screen use `Point<i32>`).

/// A cell position; `T = i32` for origins that may lie left of or above the visible area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Point<T = u32> {
    pub(crate) x: T,
    pub(crate) y: T,
}

/// A width and height in cells (or pixels where a field says so).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Size {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// An area: its top-left origin and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Rect<T = u32> {
    pub(crate) origin: Point<T>,
    pub(crate) size: Size,
}
