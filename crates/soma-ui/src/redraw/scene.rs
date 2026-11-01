use soma_kernel::cell::Cell;
use soma_kernel::geometry::Rect;
use soma_kernel::model_key::{ClientKey, WindowKey};

use super::screen_redraw::{REDRAW_SPAN_TYPES, RedrawSpanContent};

/// Client-owned cached geometry of the visible window, mirroring `struct redraw_scene`.
/// Holds registry keys and POD menu/fill snapshots, not borrows or screen content; window, generation,
/// offset and size validate reuse.
/// Client status and popup overlays are drawn separately and are not scene spans.
pub struct RedrawScene {
    client: ClientKey,
    window: Option<WindowKey>,
    lines: Vec<RedrawLine>,
    generation: u64,
    menu_geometry: Option<Rect>,
    inside_cell: Cell,
    outside_cell: Cell,
    sx: u32,
    sy: u32,
    ox: u32,
    oy: u32,
}

/// Caller-supplied identity, fill snapshots and viewport for a new cached scene.
pub(crate) struct RedrawSceneInit {
    pub client: ClientKey,
    pub window: Option<WindowKey>,
    pub generation: u64,
    pub menu_geometry: Option<Rect>,
    pub inside_cell: Cell,
    pub outside_cell: Cell,
    pub sx: u32,
    pub sy: u32,
    pub ox: u32,
    pub oy: u32,
}

impl RedrawScene {
    /// Starts an empty cached scene with space reserved for its visible rows.
    pub(crate) fn new(init: RedrawSceneInit) -> Self {
        Self {
            client: init.client,
            window: init.window,
            lines: Vec::with_capacity(init.sy as usize),
            generation: init.generation,
            menu_geometry: init.menu_geometry,
            inside_cell: init.inside_cell,
            outside_cell: init.outside_cell,
            sx: init.sx,
            sy: init.sy,
            ox: init.ox,
            oy: init.oy,
        }
    }

    /// Returns the client that owns this cached scene.
    pub(crate) fn client(&self) -> ClientKey {
        self.client
    }

    /// Returns the window captured when this scene was built.
    pub(crate) fn window(&self) -> Option<WindowKey> {
        self.window
    }

    /// Borrows the cached rows in their drawing order.
    pub(crate) fn lines(&self) -> &Vec<RedrawLine> {
        &self.lines
    }

    /// Borrows the cached rows for scene construction.
    pub(crate) fn lines_mut(&mut self) -> &mut Vec<RedrawLine> {
        &mut self.lines
    }

    /// Returns the window generation captured by this scene.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the window menu geometry captured by this scene.
    pub(crate) fn menu_geometry(&self) -> Option<Rect> {
        self.menu_geometry
    }

    /// Returns the fill cell for unoccupied positions inside the window.
    pub(crate) fn inside_cell(&self) -> Cell {
        self.inside_cell
    }

    /// Returns the fill cell for positions outside the window.
    pub(crate) fn outside_cell(&self) -> Cell {
        self.outside_cell
    }

    /// Returns the visible scene width.
    pub(crate) fn sx(&self) -> u32 {
        self.sx
    }

    /// Returns the visible scene height.
    pub(crate) fn sy(&self) -> u32 {
        self.sy
    }

    /// Returns the horizontal window offset captured by this scene.
    pub(crate) fn ox(&self) -> u32 {
        self.ox
    }

    /// Returns the vertical window offset captured by this scene.
    pub(crate) fn oy(&self) -> u32 {
        self.oy
    }

    /// Whether this cached scene belongs to `window`; size and generation still require validation.
    pub fn has_window(&self, window: WindowKey) -> bool {
        self.window == Some(window)
    }
}
/// One visible scene row with spans bucketed in the upstream `redraw_span_type` drawing order.
/// Mirrors `struct redraw_line`; each bucket preserves ascending horizontal span order.
#[derive(Default)]
pub struct RedrawLine {
    /// Spans bucketed by upstream drawing type, ordered left to right within each bucket.
    pub spans: [Vec<RedrawSpan>; REDRAW_SPAN_TYPES],
}
/// Half-open horizontal run of similarly drawn cells, mirroring `struct redraw_span`.
/// `x` is scene-relative; the payload records the source coordinate at the run's first cell.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RedrawSpan {
    /// Zero-based starting column relative to the scene's viewport.
    pub x: u32,
    /// Number of terminal columns covered by this horizontal run.
    pub width: u32,
    /// Drawing source at the first cell, without retaining screen content or model ownership.
    pub data: RedrawSpanContent,
}

/// Test access to cached rows, menu geometry and inside/outside fill cells.
#[cfg(test)]
pub mod test_hooks {
    use super::{Cell, Rect, RedrawLine, RedrawScene};

    /// The scene's fill cell outside the window.
    pub fn outside_cell(scene: &RedrawScene) -> Cell {
        scene.outside_cell()
    }

    /// The window menu geometry captured by the scene.
    pub fn menu_geometry(scene: &RedrawScene) -> Option<Rect> {
        scene.menu_geometry()
    }

    /// The scene's fill cell for unoccupied positions inside the window.
    pub fn inside_cell(scene: &RedrawScene) -> Cell {
        scene.inside_cell()
    }

    /// The scene's cached rows in drawing order.
    pub fn lines(scene: &RedrawScene) -> &Vec<RedrawLine> {
        scene.lines()
    }
}
