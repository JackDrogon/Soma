//! Cell-grid coordinates and extents shared by the terminal, mux and ui domains.
//!
//! Group coordinates that travel together (`x`/`y`, `width`/`height`, offset plus size) instead of spreading
//! them over separate fields, parameters or out-pointers. Origins are unsigned unless the value can really be
//! negative (floating panes placed partly off-screen use `Point<i32>`).

/// A cell position; `T = i32` for origins that may lie left of or above the visible area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point<T = u32> {
    /// Horizontal cell offset from the coordinate system's origin, increasing to the right.
    pub x: T,
    /// Vertical cell offset from the coordinate system's origin, increasing downward.
    pub y: T,
}

/// A width and height in cells (or pixels where a field says so).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Size {
    /// Horizontal extent in cells, unless the containing field specifies pixels.
    pub width: u32,
    /// Vertical extent in cells, unless the containing field specifies pixels.
    pub height: u32,
}

/// An area: its top-left origin and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect<T = u32> {
    /// Top-left position in the enclosing coordinate system.
    pub origin: Point<T>,
    /// Horizontal and vertical extents measured from the origin.
    pub size: Size,
}
