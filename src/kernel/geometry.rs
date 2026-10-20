//! Cell-grid coordinates and extents shared by the terminal, mux and ui domains.
//!
//! Group coordinates that travel together (`x`/`y`, `width`/`height`, offset plus size) instead of spreading
//! them over separate fields, parameters or out-pointers. Origins are unsigned unless the value can really be
//! negative (floating panes placed partly off-screen use `Point<i32>`).

/// A cell position; `T = i32` for origins that may lie left of or above the visible area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point<T = u32> {
    pub x: T,
    pub y: T,
}

/// A width and height in cells (or pixels where a field says so).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// An area: its top-left origin and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect<T = u32> {
    pub origin: Point<T>,
    pub size: Size,
}
