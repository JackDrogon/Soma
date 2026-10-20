//! Window-owned layout trees and pane geometry orchestration, ported from tmux `layout.c`.
//!
//! A cell is either a pane leaf or an ordered left/right or top/bottom partition. Floating leaves
//! keep their tree position but consume no tiled span. Along a split, child spans plus one cell per
//! separator fill the parent; on the other axis, tiled children share the parent's extent. Cell
//! bounds include reserved status/scrollbar space, whereas floating outer borders lie outside them.
//!
//! Geometry changes have three passes: resize/split/spread assigns dimensions, `fix_offsets` places
//! tiled children after their predecessors and separators, then `layout_fix_panes` removes reserved
//! decorations and resizes pane endpoints. Keeping these passes separate avoids mixing tree mutation
//! with option reads, endpoint updates or scene invalidation.

use super::{LayoutArguments, LayoutResizeRules};

use crate::fatalx;
use crate::kernel::PaneModeFacts;
use crate::kernel::border::PaneBorderLines;
use crate::kernel::error::{CommandError, Error, MuxError, NumberArgument, NumberRefusal, Result};
use crate::kernel::geometry::{Point, Size};
use crate::kernel::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use crate::kernel::slots::{GenerationalKey, GenerationalSlots};
use crate::log_debug;
use crate::mux::options::OptionViews;
use crate::mux::spawn::SpawnFlags;
pub use crate::mux::window::LayoutCellKind;
pub use crate::mux::window::LayoutGeometry;
pub use crate::mux::window::Window;
use crate::mux::window::{MAX_PANE_SIZE, MIN_PANE_SIZE, PaneStatus, Panes, ScrollbarMode, ScrollbarPosition};
use crate::mux::{ModelRegistry, MuxBorrow};
use crate::platform::log::LogBytes;
use std::{collections::BTreeMap, ptr};
/// Window-owned arena shared by the current and saved layouts.
///
/// Mirrors tmux's `layout_cell` trees; node keys belong only to this arena, including unassigned
/// parser candidates. Pane bindings and the active root are committed by the owning window.
/// All cell operations require live keys from this arena; stale or foreign keys panic rather than aliasing nodes.
#[derive(Default)]
pub struct LayoutTree {
    cells: LayoutNodes,
}

/// Window-owned cells, their links and the geometry propagated through those links.
///
/// Owns tmux `layout_cell` equivalents for live, saved and candidate trees. Keys are local to this
/// arena and must remain live for all operations; callers maintain acyclic, ordered parent links.
#[derive(Default)]
struct LayoutNodes {
    nodes: GenerationalSlots<LayoutNodeKey, LayoutNode>,
}

/// One owned tmux `struct layout_cell`, either a pane leaf or an ordered split container.
///
/// Parent/child keys borrow this arena, while an optional pane key names a separately owned pane.
/// Candidate leaves may be unassigned. New geometry is sentinel-valued until explicitly sized;
/// floating geometry is retained separately from the current cell bounds.
struct LayoutNode {
    kind: LayoutCellKind,
    floating: bool,
    parent: Option<LayoutNodeKey>,
    children: Vec<LayoutNodeKey>,
    geometry: LayoutGeometry,
    floating_geometry: LayoutGeometry,
    pane: Option<PaneKey>,
}

/// The unallocated part of a split while proportional sizes are assigned in child order.
///
/// Mirrors `count_left` and `size_left` in `layout_new_pane_size()`; the current child is included,
/// and the last child receives the entire remaining span rather than another rounded proportion.
struct RemainingSpan {
    cells: u32,
    size: u32,
}

/// Captured tiled split request, independent of window options and registry borrows.
///
/// Mirrors the axis, size hint and placement flags of tmux `layout_split_pane()`. A negative size
/// requests a half split; `before` puts the new pane first, and `full_size` targets the layout root.
pub struct LayoutSplit {
    kind: LayoutCellKind,
    size: i32,
    full_size: bool,
    before: bool,
}

impl LayoutSplit {
    /// Captures a split axis, size hint and placement without reading or changing the layout.
    ///
    /// The caller must choose a split axis, reject floating cells and check available space before
    /// applying the request; a full-size request must target the root of the same tree.
    fn new(kind: LayoutCellKind, size: i32, full_size: bool, before: bool) -> Self {
        Self {
            kind,
            size,
            full_size,
            before,
        }
    }
}

/// Captured pane decorations used to derive terminal geometry without querying window options.
///
/// Status rows apply only to tiled cells; a reserved scrollbar keeps at least `MIN_PANE_SIZE` columns.
#[derive(Clone, Copy)]
struct PaneLayoutStyle {
    status: PaneStatus,
    scrollbar: Option<(i32, i32)>,
    scrollbar_left: bool,
}

impl LayoutTree {
    /// Captures status and scrollbar minima before an exclusive tree borrow.
    ///
    /// Rootless windows do not read inherited status; only enabled scrollbars read the active style.
    pub(in crate::mux) fn resize_rules(input: MuxBorrow<'_>, window_key: WindowKey) -> LayoutResizeRules {
        let mux = input.mux();
        let (root, scrollbars, active) = {
            let registry = mux.borrow_registry();
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            (
                window.layout_root(),
                window
                    .scrollbar()
                    .0,
                window.active_key(),
            )
        };
        if root.is_none() {
            return LayoutResizeRules {
                root,
                pane_status: PaneStatus::Off,
                horizontal_minimum: MIN_PANE_SIZE,
            };
        }
        let pane_status = PaneStatus::for_window(OptionViews::new(mux, input.globals()), window_key);
        let horizontal_minimum = if scrollbars == ScrollbarMode::On {
            let active = active.expect("layout window must have an active pane");
            let registry = mux.borrow_registry();
            let pane = registry
                .pane(active)
                .expect("active pane must be live");
            let style = pane.scrollbar_style();
            MIN_PANE_SIZE + (style.scrollbar_width() + style.scrollbar_pad()) as u32
        } else {
            MIN_PANE_SIZE
        };
        LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        }
    }

    /// Finds the last leaf in child order, used when pruning a parsed candidate.
    pub(super) fn bottom_right_leaf(&self, mut cell: LayoutNodeKey) -> LayoutNodeKey {
        while self.kind(cell) != LayoutCellKind::LAYOUT_WINDOWPANE {
            cell = self
                .last_child(cell)
                .expect("layout node must have a child");
        }
        cell
    }

    /// Removes a current root and returns its pane bindings for the caller to clear.
    pub(in crate::mux) fn remove_root(&mut self, root: Option<LayoutNodeKey>) -> Vec<PaneKey> {
        let mut detached_panes = Vec::new();
        if let Some(root) = root {
            self.remove_subtree(root, false, &mut detached_panes);
        }
        detached_panes
    }

    /// Clears detached panes after tree mutation, outside the registry borrow used by teardown.
    pub fn clear_pane_cells(input: MuxBorrow<'_>, detached_panes: &[PaneKey]) {
        input.with_registry_mut(|registry| {
            for &pane_key in detached_panes {
                if let Some(pane) = registry.pane_mut(pane_key) {
                    pane.set_layout_cell(None);
                }
            }
        });
    }

    /// Sizes a preset partition along its split axis.
    pub(super) fn set_partition_size(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        span: u32,
        cross: u32,
    ) {
        let (width, height) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            (span, cross)
        } else {
            (cross, span)
        };
        self.set_size(cell, width, height, 0, 0);
    }

    /// Carries floating leaves through preset arrangements without changing their geometry.
    pub(super) fn link_floating_cells(&mut self, root: LayoutNodeKey, cells: &[LayoutNodeKey]) {
        for &cell in cells {
            if !self.is_tiled(cell) {
                self.append(root, cell);
            }
        }
    }

    /// Allocates a cell in this window's node storage.
    pub(crate) fn create(&mut self, parent: Option<LayoutNodeKey>) -> LayoutNodeKey {
        self.cells
            .create(parent)
    }
    /// The live cell's leaf/split kind; independent of its floating flag.
    pub fn kind(&self, cell: LayoutNodeKey) -> LayoutCellKind {
        self.cells
            .kind(cell)
    }
    /// Changes a live cell's kind without rebuilding its child list or pane binding.
    pub(crate) fn set_kind(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) {
        self.cells
            .set_kind(cell, kind);
    }
    /// Whether a live cell is excluded from tiled-space calculations.
    pub fn is_floating(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_floating(cell)
    }
    /// Changes a live cell's floating classification without moving it or changing geometry.
    pub fn set_floating(&mut self, cell: LayoutNodeKey, floating: bool) {
        self.cells
            .set_floating(cell, floating);
    }
    /// A live cell's current terminal-cell dimensions and signed window-relative offsets.
    pub fn geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.cells
            .geometry(cell)
    }
    /// The live cell's saved floating bounds, distinct from its current tiled geometry.
    pub fn floating_geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.cells
            .floating_geometry(cell)
    }
    /// Saves floating bounds for a live cell without applying them to its current geometry.
    pub fn set_floating_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.cells
            .set_floating_geometry(cell, geometry);
    }
    /// The live cell's assigned pane identity, or `None` for an unassigned candidate/container.
    pub(crate) fn pane_key(&self, cell: LayoutNodeKey) -> Option<PaneKey> {
        self.cells
            .pane_key(cell)
    }
    /// Replaces only a live cell's pane binding; callers synchronize the pane's layout key separately.
    pub fn set_pane(&mut self, cell: LayoutNodeKey, pane: Option<PaneKey>) {
        self.cells
            .set_pane(cell, pane);
    }
    /// Replaces a live cell's current bounds without propagating to child cells or pane endpoints.
    pub fn set_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.cells
            .set_geometry(cell, geometry);
    }
    /// Port of `layout_set_size()`: sets live cell bounds in terminal cells; offsets may be negative.
    pub fn set_size(&mut self, cell: LayoutNodeKey, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        self.cells
            .set_size(cell, sx, sy, xoff, yoff);
    }
    /// Changes a live cell's width/height in terminal cells, preserving its offsets.
    pub(crate) fn set_dimensions(&mut self, cell: LayoutNodeKey, width: u32, height: u32) {
        self.cells
            .set_dimensions(cell, width, height);
    }
    /// Sets only a live cell's width in terminal columns.
    pub(crate) fn set_width(&mut self, cell: LayoutNodeKey, width: u32) {
        self.cells
            .set_width(cell, width);
    }
    /// Sets only a live cell's height in terminal rows.
    pub(crate) fn set_height(&mut self, cell: LayoutNodeKey, height: u32) {
        self.cells
            .set_height(cell, height);
    }
    /// Sets a live cell's signed horizontal offset from the window origin, in columns.
    pub fn set_xoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.cells
            .set_xoff(cell, offset);
    }
    /// Sets a live cell's signed vertical offset from the window origin, in rows.
    pub fn set_yoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.cells
            .set_yoff(cell, offset);
    }
    /// The live cell's parent, or `None` for a root or detached candidate.
    pub fn parent(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .parent(cell)
    }
    /// Changes only a live cell's parent key; callers maintain the matching ordered child entry.
    pub(crate) fn set_parent(&mut self, cell: LayoutNodeKey, parent: Option<LayoutNodeKey>) {
        self.cells
            .set_parent(cell, parent);
    }
    /// Borrows the live cell's ordered child keys for this tree borrow.
    pub fn children(&self, cell: LayoutNodeKey) -> &[LayoutNodeKey] {
        self.cells
            .children(cell)
    }
    /// The live cell's first ordered child, or `None` when its child list is empty.
    pub(crate) fn first_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .first_child(cell)
    }
    /// The live cell's last ordered child, or `None` when its child list is empty.
    pub(crate) fn last_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .last_child(cell)
    }
    /// The next sibling of a live, consistently linked cell; `None` at the tail or without a parent.
    pub fn next(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .next(cell)
    }
    /// Links a live unlinked child at a live parent's tail and records its parent; geometry is unchanged.
    pub(crate) fn append(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .append(parent, child);
    }
    /// Links a live unlinked child at a live parent's head and records its parent; geometry is unchanged.
    pub(crate) fn prepend(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .prepend(parent, child);
    }
    /// Links an unlinked child before a sibling, updating its parent without changing geometry.
    /// # Panics
    /// Keys must be live and the sibling must have a consistent parent entry.
    pub(crate) fn insert_before(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .insert_before(sibling, child);
    }
    /// Links an unlinked child after a sibling, updating its parent without changing geometry.
    /// # Panics
    /// Keys must be live and the sibling must have a consistent parent entry.
    pub(crate) fn insert_after(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .insert_after(sibling, child);
    }
    /// Replaces a child entry, leaving `old`'s parent field for its caller to reconnect or clear.
    /// # Panics
    /// Keys must be live and `old` must have a consistent parent entry; replacement must be unlinked.
    pub(crate) fn replace(&mut self, old: LayoutNodeKey, replacement: LayoutNodeKey) {
        self.cells
            .replace(old, replacement);
    }
    /// Detaches a child and clears its parent, retaining its subtree and pane binding.
    /// # Panics
    /// The live cell must have a consistent parent entry.
    pub(crate) fn detach(&mut self, cell: LayoutNodeKey) {
        self.cells
            .detach(cell);
    }
    /// Frees one live cell slot; callers first detach its links and handle its subtree/pane binding.
    pub(crate) fn remove(&mut self, cell: LayoutNodeKey) {
        self.cells
            .remove(cell);
    }
    /// Whether the live cell is a nonfloating pane leaf, rather than a split containing tiled leaves.
    pub fn is_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_tiled(cell)
    }
    /// Port of `layout_cell_has_tiled_child()`: searches live descendants for tiled leaves, excluding this cell.
    pub(crate) fn has_tiled_child(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .has_tiled_child(cell)
    }
    /// Port of `layout_cell_get_first_tiled()`: first live tiled leaf in depth-first order, including this cell.
    pub(crate) fn first_tiled(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .first_tiled(cell)
    }
    /// Whether the live cell is its parent's last sibling containing tiled space (or a tiled root).
    pub(crate) fn is_last_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_last_tiled(cell)
    }
    /// Tests whether a tiled cell reserves a status row relative to the live root.
    ///
    /// Port of `layout_add_horizontal_border()`; the root and cell must belong to this tree.
    pub fn add_horizontal_border(&self, root: LayoutNodeKey, cell: LayoutNodeKey, status: PaneStatus) -> bool {
        self.cells
            .add_horizontal_border(root, cell, status)
    }
    /// Applies the status-row rule to a live root or returns false for a rootless candidate.
    ///
    /// Uses `layout_add_horizontal_border()` semantics without reading window options.
    fn add_horizontal_border_for_root(
        &self,
        root: Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        status: PaneStatus,
    ) -> bool {
        self.cells
            .add_horizontal_border_for_root(root, cell, status)
    }
    /// Port of `layout_fix_offsets()`: propagates geometry through a live root without resizing pane endpoints.
    pub(crate) fn fix_offsets(&mut self, root: LayoutNodeKey) {
        self.cells
            .fix_offsets(root);
    }
    /// Counts live pane leaves in the subtree, optionally including floating leaves; split nodes do not count.
    pub(crate) fn count_cells(&self, cell: LayoutNodeKey, with_floating: bool) -> u32 {
        self.cells
            .count_cells(cell, with_floating)
    }
    /// Port of `layout_search_by_border()`: finds a tiled border at window-relative terminal-cell coordinates.
    /// The supplied live subtree must have initialized geometry; absence returns `None`.
    pub fn search_by_border(&self, cell: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
        self.cells
            .search_by_border(cell, x, y)
    }
    /// Finds the next/previous tiled sibling up a live, consistently linked cell's ancestry without wrapping.
    pub(crate) fn neighbour_in_direction(&self, cell: LayoutNodeKey, forward: bool) -> Option<LayoutNodeKey> {
        self.cells
            .neighbour_in_direction(cell, forward)
    }
    /// Chooses the preceding tiled neighbor, otherwise the following one, for a live linked cell.
    pub(crate) fn neighbour(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .neighbour(cell)
    }
    /// Computes the removable span on an axis while preserving captured pane decoration minima.
    ///
    /// Port of `layout_resize_check()`; visits descendants without changing geometry.
    pub(crate) fn resize_check(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) -> u32 {
        self.cells
            .resize_check(cell, kind, root, pane_status, horizontal_minimum)
    }
    /// Distributes an axis delta through the cell's subtree using captured minimum-size rules.
    ///
    /// Port of `layout_resize_adjust()`; mutates dimensions in child order, not pane endpoints.
    pub(crate) fn resize_adjust(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        change: i32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        self.cells
            .resize_adjust(cell, kind, change, root, pane_status, horizontal_minimum);
    }
    /// Converts an absolute axis span into a subtree adjustment using captured resize rules.
    ///
    /// Port of `layout_resize_set_size()`; mutates cell dimensions without fixing pane geometry.
    pub(crate) fn resize_set_size(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: u32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        self.cells
            .resize_set_size(cell, kind, size, root, pane_status, horizontal_minimum);
    }
    /// Checks recursively whether a subtree fits the requested axis span without changing it.
    ///
    /// Port of `layout_set_size_check()`; false rejects a full-size split before tree mutation.
    pub(crate) fn size_can_fit(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: i32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) -> bool {
        self.cells
            .size_can_fit(cell, kind, size, root, pane_status, horizontal_minimum)
    }
    /// Resizes tiled descendants proportionally to this cell's geometry in existing child order.
    ///
    /// Port of `layout_resize_child_cells()`; floating leaves retain their geometry.
    pub(crate) fn resize_children(
        &mut self,
        cell: LayoutNodeKey,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        self.cells
            .resize_children(cell, root, pane_status, horizontal_minimum);
    }
    /// Calculates first/second axis spans and the original span without changing the cell.
    ///
    /// Port of `layout_split_sizes()`: a negative hint halves the span, and `before` assigns an
    /// explicit hint to the first child. The caller must have checked space for two minimum panes.
    pub(crate) fn split_sizes(
        &self,
        cell: LayoutNodeKey,
        size: i32,
        before: bool,
        kind: LayoutCellKind,
    ) -> (u32, u32, u32) {
        self.cells
            .split_sizes(cell, size, before, kind)
    }
    /// Binds a cell to one pane and clears its child entries, as in `layout_make_leaf()`.
    pub(crate) fn make_leaf(&mut self, cell: LayoutNodeKey, pane: PaneKey) {
        self.cells
            .make_leaf(cell, pane);
    }
    /// Converts a cell to a split node, clearing children and returning any old pane binding.
    ///
    /// Port of `layout_make_node()`; a leaf kind is an internal contract violation.
    pub(crate) fn make_node(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) -> Option<PaneKey> {
        self.cells
            .make_node(cell, kind)
    }
    /// Removes descendants then the cell, collecting pane bindings for cleanup outside the tree borrow.
    ///
    /// Port of `layout_free_cell()`; `only_nodes` retains leaves, and keys removed from this arena
    /// must not be used again. Pane registry state is not changed here.
    pub(crate) fn remove_subtree(
        &mut self,
        cell: LayoutNodeKey,
        only_nodes: bool,
        detached_panes: &mut Vec<PaneKey>,
    ) {
        self.cells
            .remove_subtree(cell, only_nodes, detached_panes);
    }

    /// Derives pane content bounds from a live cell and already captured status/scrollbar style.
    ///
    /// Geometry portion of `layout_fix_panes()`: floating cells have no tiled status row, and a
    /// reserved scrollbar never reduces content below `MIN_PANE_SIZE`. Does not mutate the cell.
    fn pane_geometry(
        &self,
        cell: LayoutNodeKey,
        root: Option<LayoutNodeKey>,
        style: PaneLayoutStyle,
    ) -> LayoutGeometry {
        let mut geometry = self.geometry(cell);
        if !self.is_floating(cell) && self.add_horizontal_border_for_root(root, cell, style.status) {
            if style.status == PaneStatus::Top {
                geometry.yoff += 1;
            }
            if geometry.sy > 1 {
                geometry.sy -= 1;
            }
        }
        let Some((width, pad)) = style.scrollbar else {
            return geometry;
        };
        if geometry.sx as i32 - width - pad < MIN_PANE_SIZE as i32 {
            if style.scrollbar_left {
                geometry.xoff += geometry.sx as i32 - MIN_PANE_SIZE as i32;
            }
            geometry.sx = MIN_PANE_SIZE;
        } else {
            geometry.sx -= width as u32 + pad as u32;
            if style.scrollbar_left {
                geometry.xoff += width + pad;
            }
        }
        geometry
    }

    /// Removes a cell, gives tiled space to its neighbour and collapses a single-child parent.
    ///
    /// Port of `layout_destroy_cell()`; updates the supplied root when removing or collapsing it.
    /// The caller clears pane registry bindings and fixes offsets after this tree-only mutation.
    fn destroy_cell(
        &mut self,
        cell: LayoutNodeKey,
        root: &mut Option<LayoutNodeKey>,
        context: LayoutResizeRules,
    ) {
        let Some(parent) = self.parent(cell) else {
            if *root == Some(cell) {
                *root = None;
            }
            let mut detached_panes = Vec::new();
            self.remove_subtree(cell, false, &mut detached_panes);
            return;
        };
        if !self.is_tiled(cell) {
            self.detach(cell);
            let mut detached_panes = Vec::new();
            self.remove_subtree(cell, false, &mut detached_panes);
        } else {
            if let Some(neighbour) = self.neighbour(cell) {
                let kind = self.kind(parent);
                let geometry = self.geometry(cell);
                let change = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    geometry.sx as i32 + 1
                } else {
                    geometry.sy as i32 + 1
                };
                let LayoutResizeRules {
                    root: layout_root,
                    pane_status,
                    horizontal_minimum,
                } = context;
                self.resize_adjust(neighbour, kind, change, layout_root, pane_status, horizontal_minimum);
            } else {
                self.remove_tile(parent, context);
            }
            self.detach(cell);
            let mut detached_panes = Vec::new();
            self.remove_subtree(cell, false, &mut detached_panes);
        }
        if let Some(only_child) = self.first_child(parent)
            && self
                .next(only_child)
                .is_none()
        {
            let grandparent = self.parent(parent);
            self.detach(only_child);
            self.set_parent(only_child, grandparent);
            if grandparent.is_none() {
                if self.is_tiled(only_child) {
                    self.set_xoff(only_child, 0);
                    self.set_yoff(only_child, 0);
                }
                *root = Some(only_child);
            } else {
                self.replace(parent, only_child);
            }
            self.remove(parent);
        }
    }

    /// Gives a tiled cell's span to its nearest neighbour, recursing upward when needed.
    ///
    /// Port of `layout_remove_tile()`; returns false for a floating cell, otherwise zeros a
    /// parented cell's geometry without unlinking it or changing its pane binding.
    fn remove_tile(&mut self, cell: LayoutNodeKey, context: LayoutResizeRules) -> bool {
        if self.is_floating(cell) {
            return false;
        }
        if let Some(neighbour) = self.neighbour(cell) {
            if let Some(parent) = self.parent(neighbour) {
                let kind = self.kind(parent);
                let geometry = self.geometry(cell);
                let change = if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                    geometry.sy as i32 + 1
                } else {
                    geometry.sx as i32 + 1
                };
                let LayoutResizeRules {
                    root,
                    pane_status,
                    horizontal_minimum,
                } = context;
                self.resize_adjust(neighbour, kind, change, root, pane_status, horizontal_minimum);
            }
        } else if let Some(parent) = self.parent(cell) {
            self.remove_tile(parent, context);
        }
        if self
            .parent(cell)
            .is_some()
        {
            self.set_size(cell, 0, 0, 0, 0);
        }
        true
    }

    /// Applies split-axis deltas using the window's already captured resize rules.
    ///
    /// Tree portion of `layout_resize()`; requires a live root, adjusts width before height and
    /// clamps shrinking to pane minima. The caller fixes offsets and pane geometry afterwards.
    pub(in crate::mux) fn resize_window(&mut self, width: u32, height: u32, rules: LayoutResizeRules) {
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = rules;
        let root = root.expect("layout window must have a root");
        let root_geometry = self.geometry(root);
        for (kind, requested, current) in [
            (LayoutCellKind::LAYOUT_LEFTRIGHT, width, root_geometry.sx),
            (LayoutCellKind::LAYOUT_TOPBOTTOM, height, root_geometry.sy),
        ] {
            let limit = self.resize_check(root, kind, Some(root), pane_status, horizontal_minimum) as i32;
            let change = size_delta(requested, current).max(-limit);
            if change != 0 {
                self.resize_adjust(root, kind, change, Some(root), pane_status, horizontal_minimum);
            }
        }
    }

    /// Transfers axis space between tiled neighbours until the delta is exhausted or no room remains.
    ///
    /// Tree portion of `layout_resize_layout()`; positive deltas grow and negative deltas shrink,
    /// respecting captured minima without fixing offsets or notifying panes.
    fn resize_pane(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        change: i32,
        opposite: bool,
        context: LayoutResizeRules,
    ) {
        let mut needed = change;
        while needed != 0 {
            let size = if change > 0 {
                let size = self.grow_pane(cell, kind, needed, opposite, context);
                needed -= size;
                size
            } else {
                let size = self.shrink_pane(cell, kind, needed, context);
                needed += size;
                size
            };
            if size == 0 {
                break;
            }
        }
    }

    /// Grows a tiled cell from the first shrinkable forward neighbour, then backward if permitted.
    ///
    /// Port of `layout_resize_pane_grow()`; returns the transferred span, or zero when no donor fits.
    /// Applies the recipient's growth before the donor's shrink using the captured minima.
    fn grow_pane(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        needed: i32,
        opposite: bool,
        context: LayoutResizeRules,
    ) -> i32 {
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = context;
        let mut remove = self.neighbour_in_direction(cell, true);
        let mut size = 0;
        while let Some(candidate) = remove {
            size = self.resize_check(candidate, kind, root, pane_status, horizontal_minimum);
            if size > 0 {
                break;
            }
            remove = self.neighbour_in_direction(candidate, true);
        }
        if opposite && remove.is_none() {
            remove = self.neighbour_in_direction(cell, false);
            while let Some(candidate) = remove {
                size = self.resize_check(candidate, kind, root, pane_status, horizontal_minimum);
                if size > 0 {
                    break;
                }
                remove = self.neighbour_in_direction(candidate, false);
            }
        }
        let Some(remove) = remove else {
            return 0;
        };
        size = size.min(needed as u32);
        self.resize_adjust(cell, kind, size as i32, root, pane_status, horizontal_minimum);
        self.resize_adjust(remove, kind, size_delta(0, size), root, pane_status, horizontal_minimum);
        size as i32
    }

    /// Shrinks this cell or a preceding donor and gives the released span to the next tiled neighbour.
    ///
    /// Port of `layout_resize_pane_shrink()`; `needed` is negative. Returns zero without a donor or
    /// recipient, otherwise grows the recipient before shrinking the donor and returns the span.
    fn shrink_pane(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        needed: i32,
        context: LayoutResizeRules,
    ) -> i32 {
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = context;
        let mut remove = Some(cell);
        let mut size;
        loop {
            let Some(candidate) = remove else {
                return 0;
            };
            size = self.resize_check(candidate, kind, root, pane_status, horizontal_minimum);
            if size != 0 {
                break;
            }
            remove = self.neighbour_in_direction(candidate, false);
        }
        let Some(add) = self.neighbour_in_direction(cell, true) else {
            return 0;
        };
        size = size.min((-needed) as u32);
        self.resize_adjust(add, kind, size as i32, root, pane_status, horizontal_minimum);
        self.resize_adjust(
            remove.expect("resize source"),
            kind,
            size_delta(0, size),
            root,
            pane_status,
            horizontal_minimum,
        );
        size as i32
    }

    /// Redistributes a split parent's span evenly among tiled children, assigning remainder in order.
    ///
    /// Port of `layout_spread_cell()`; keeps floating geometry unchanged and respects captured status
    /// rows. Only direct tiled leaves share the budget, not split children containing tiled leaves.
    /// Returns false for a non-split/undersized partition or when no child dimension changes.
    /// The caller fixes offsets and pane endpoints after this dimension-only pass.
    /// # Panics
    /// The parent and captured root must be live in this tree with initialized geometry.
    pub(crate) fn spread_cell(&mut self, parent: LayoutNodeKey, context: LayoutResizeRules) -> bool {
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = context;
        // Step 1: count direct tiled leaves before reserving separators and the outer status row.
        let mut number = 0;
        for &cell in self.children(parent) {
            number += u32::from(self.is_tiled(cell));
        }
        if number <= 1 {
            return false;
        }
        let kind = self.kind(parent);
        let mut size = match kind {
            LayoutCellKind::LAYOUT_LEFTRIGHT => {
                self.geometry(parent)
                    .sx
            }
            LayoutCellKind::LAYOUT_TOPBOTTOM => {
                let height = self
                    .geometry(parent)
                    .sy;
                if self.add_horizontal_border_for_root(root, parent, pane_status) {
                    height - 1
                } else {
                    height
                }
            }
            _ => return false,
        };
        if size < number - 1 {
            return false;
        }
        // Step 2: divide the content budget; the first leaves receive any indivisible remainder.
        size -= number - 1;
        let each = size / number;
        if each == 0 {
            return false;
        }
        let mut remainder = size % number;
        let mut changed = false;
        let children = self
            .children(parent)
            .to_vec();
        // Step 3: restore each leaf's reserved status row before applying its axis delta.
        for cell in children {
            if !self.is_tiled(cell) {
                continue;
            }
            let geometry = self.geometry(cell);
            let (current, status_row) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                (geometry.sx, 0)
            } else {
                (geometry.sy, u32::from(self.add_horizontal_border_for_root(root, cell, pane_status)))
            };
            let extra = u32::from(remainder > 0);
            if extra != 0 {
                remainder -= 1;
            }
            let change = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                size_delta(each, current) + extra as i32
            } else {
                size_delta(each + status_row + extra, current)
            };
            self.resize_adjust(cell, kind, change, root, pane_status, horizontal_minimum);
            changed |= change != 0;
        }
        changed
    }

    /// Wraps a live cell in a split node with the same geometry and position in child order.
    ///
    /// Port of `layout_replace_with_node()`: replaces the root when the cell has no parent, otherwise
    /// replaces its parent's child entry. The old cell becomes the wrapper's first child.
    fn replace_with_node(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        root: &mut Option<LayoutNodeKey>,
    ) -> LayoutNodeKey {
        let old_parent = self.parent(cell);
        let parent = self.create(old_parent);
        self.make_node(parent, kind);
        self.set_geometry(parent, self.geometry(cell));
        if old_parent.is_none() {
            *root = Some(parent);
        } else {
            self.replace(cell, parent);
        }
        self.prepend(parent, cell);
        parent
    }

    /// Checks whether a tiled cell can hold two panes and their captured decorations on the axis.
    ///
    /// Port of `layout_split_check_space()`. Returns false below the pane/status/scrollbar minimum;
    /// floating cells and non-split axes are internal contract violations. Does not mutate the tree
    /// or read registry metadata, so it can run inside the caller's existing window borrow.
    fn split_has_space(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        context: LayoutResizeRules,
        scrollbar_width: Option<u32>,
    ) -> bool {
        if self.is_floating(cell) {
            fatalx!("floating cells cannot be split")
        }
        let geometry = self.geometry(cell);
        let minimum = match kind {
            LayoutCellKind::LAYOUT_LEFTRIGHT => match scrollbar_width {
                Some(width) => MIN_PANE_SIZE * 2 + width,
                None => MIN_PANE_SIZE * 2 + 1,
            },
            LayoutCellKind::LAYOUT_TOPBOTTOM => {
                let border = self.add_horizontal_border_for_root(context.root, cell, context.pane_status);
                MIN_PANE_SIZE * 2 + 1 + u32::from(border)
            }
            _ => fatalx!("bad layout type"),
        };
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx >= minimum
        } else {
            geometry.sy >= minimum
        }
    }

    /// Inserts an unassigned tiled leaf while retaining the split's axis and before/after order.
    ///
    /// Pure tree portion of `layout_split_pane()`. The caller must first check split space and later
    /// assign the returned cell to its pane. A full-size split returns `None` without mutation when
    /// the existing subtree cannot fit; otherwise it resizes children and fixes root offsets.
    /// Reusing a same-axis root resizes its existing children before allocating the new leaf.
    /// # Panics
    /// The cell, root and captured rules must belong to this tree, with space for two minimum panes.
    fn split_pane(
        &mut self,
        root: &mut Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        split: LayoutSplit,
        context: LayoutResizeRules,
    ) -> Option<LayoutNodeKey> {
        let LayoutSplit {
            kind,
            size,
            full_size,
            before,
        } = split;
        let LayoutResizeRules {
            root: layout_root,
            pane_status,
            horizontal_minimum,
        } = context;
        // Step 1: budget both spans and their separator, rejecting full-size splits before mutation.
        let geometry = self.geometry(cell);
        let (size1, size2, saved_size) = self.split_sizes(cell, size, before, kind);
        let new_size = if before { size2 } else { size1 };
        if full_size
            && !self.size_can_fit(cell, kind, new_size as i32, layout_root, pane_status, horizontal_minimum)
        {
            return None;
        }

        // Step 2: reuse a matching split or wrap the target, preserving before/after child order.
        let (parent, sibling, resize_first) = match self.parent(cell) {
            Some(parent) if self.kind(parent) == kind => (parent, Some(cell), false),
            None if full_size && self.kind(cell) == kind => {
                // Existing children see the reduced span, but the root keeps its original geometry.
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    self.set_width(cell, new_size);
                    self.resize_children(cell, *root, pane_status, horizontal_minimum);
                    self.set_width(cell, saved_size);
                } else {
                    self.set_height(cell, new_size);
                    self.resize_children(cell, *root, pane_status, horizontal_minimum);
                    self.set_height(cell, saved_size);
                }
                (cell, None, true)
            }
            _ => (self.replace_with_node(cell, kind, root), None, false),
        };
        let new_cell = self.create(Some(parent));
        if resize_first {
            let size = (saved_size as i64 - 1 - new_size as i64) as i32;
            if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                self.set_size(new_cell, size as u32, geometry.sy, 0, 0);
            } else {
                self.set_size(new_cell, geometry.sx, size as u32, 0, 0);
            }
        }
        match (sibling, before) {
            (Some(sibling), true) => self.insert_before(sibling, new_cell),
            (Some(sibling), false) => self.insert_after(sibling, new_cell),
            (None, true) => self.prepend(parent, new_cell),
            (None, false) => self.append(parent, new_cell),
        }

        // Step 3: position the pair, then fit descendants and repair offsets for a full-size split.
        if !resize_first {
            let cells = if before { (new_cell, cell) } else { (cell, new_cell) };
            self.size_split_pair(cells, kind, geometry, (size1, size2));
        }
        if full_size {
            if !resize_first {
                self.resize_children(cell, *root, pane_status, horizontal_minimum);
            }
            self.fix_offsets(root.expect("split layout root"));
        }
        Some(new_cell)
    }

    /// Places the top/left and bottom/right cells within the original bounds, separated by one cell.
    /// Geometry stage of `layout_split_pane()`; spans exclude the separator and share the cross axis.
    /// # Panics
    /// Both cells must be live in this tree; the caller has already budgeted their spans.
    fn size_split_pair(
        &mut self,
        (first, second): (LayoutNodeKey, LayoutNodeKey),
        kind: LayoutCellKind,
        geometry: LayoutGeometry,
        (size1, size2): (u32, u32),
    ) {
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.set_size(first, size1, geometry.sy, geometry.xoff, geometry.yoff);
            let first_width = self
                .geometry(first)
                .sx;
            self.set_size(
                second,
                size2,
                geometry.sy,
                (geometry.xoff as i64 + first_width as i64 + 1) as i32,
                geometry.yoff,
            );
        } else if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            self.set_size(first, geometry.sx, size1, geometry.xoff, geometry.yoff);
            let first_height = self
                .geometry(first)
                .sy;
            self.set_size(
                second,
                geometry.sx,
                size2,
                geometry.xoff,
                (geometry.yoff as i64 + first_height as i64 + 1) as i32,
            );
        }
    }

    /// Restores a non-tiled cell's span from its neighbour or recursively from its parent.
    ///
    /// Tree portion of `layout_insert_tile()`; uses captured window size and scrollbar widths.
    /// Returns false for an already tiled cell or insufficient neighbour space, without changing
    /// that cell; parent-recursion failure is deliberately ignored before sizing from the parent.
    fn insert_tile(
        &mut self,
        cell: LayoutNodeKey,
        window_size: Size,
        context: LayoutResizeRules,
        scrollbar_widths: Option<&BTreeMap<PaneKey, u32>>,
    ) -> bool {
        if self.is_tiled(cell) {
            return false;
        }
        let Some(parent) = self.parent(cell) else {
            self.set_size(cell, window_size.width, window_size.height, 0, 0);
            return true;
        };
        let kind = self.kind(parent);
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = context;
        if let Some(neighbour) = self.neighbour(cell) {
            let tiled = self
                .first_tiled(neighbour)
                .expect("layout neighbour must contain a tiled pane");
            let pane = self
                .pane_key(tiled)
                .expect("tiled leaf must have a pane");
            let scrollbar_width = scrollbar_widths.map(|widths| widths[&pane]);
            if !self.split_has_space(neighbour, kind, context, scrollbar_width) {
                return false;
            }
            let (first, second, _) = self.split_sizes(neighbour, -1, false, kind);
            self.resize_set_size(cell, kind, first, root, pane_status, horizontal_minimum);
            self.resize_set_size(neighbour, kind, second, root, pane_status, horizontal_minimum);
        } else {
            // tmux ignores the parent's result and sizes this cell from the resulting parent geometry.
            let _ = self.insert_tile(parent, window_size, context, scrollbar_widths);
            let geometry = self.geometry(parent);
            let size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                geometry.sx
            } else {
                geometry.sy
            };
            self.resize_set_size(cell, kind, size, root, pane_status, horizontal_minimum);
        }

        let geometry = self.geometry(parent);
        let (cross_kind, size) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            (LayoutCellKind::LAYOUT_TOPBOTTOM, geometry.sy)
        } else {
            (LayoutCellKind::LAYOUT_LEFTRIGHT, geometry.sx)
        };
        self.resize_set_size(cell, cross_kind, size, root, pane_status, horizontal_minimum);
        true
    }
}

/// A user resize delta may cross zero before the existing bounds check rejects it.
fn apply_size_change(size: u32, change: i32) -> u32 {
    size.wrapping_add_signed(change)
}

/// Custom `%u` layouts may contain arbitrary dimensions before validation.
pub(in crate::mux) fn size_delta(left: u32, right: u32) -> i32 {
    left.wrapping_sub(right) as i32
}

/// Logs a layout cell and its descendants in child order for layout diagnostics.
///
/// Port of `layout_print_cell()`; bound panes require their registry, while unassigned parser
/// candidates may be logged without one. Does not mutate the tree or pane state.
pub fn layout_print_tree(
    registry: Option<&ModelRegistry>,
    tree: &LayoutTree,
    cell: LayoutNodeKey,
    header: &[u8],
    depth: u32,
) {
    let kind_name: &[u8] = match tree.kind(cell) {
        LayoutCellKind::LAYOUT_LEFTRIGHT => b"LEFTRIGHT",
        LayoutCellKind::LAYOUT_TOPBOTTOM => b"TOPBOTTOM",
        LayoutCellKind::LAYOUT_WINDOWPANE => b"WINDOWPANE",
        _ => b"UNKNOWN",
    };
    let parent = tree.parent(cell);
    let parent_slot = match parent {
        Some(parent) => parent.slot(),
        None => 0,
    };
    let geometry = tree.geometry(cell);
    // Unassigned parser candidates have no pane metadata or root dependency.
    let pane_address = match tree.pane_key(cell) {
        Some(key) => registry
            .expect("assigned layout has a registry")
            .pane(key)
            .map_or(ptr::null(), ptr::from_ref),
        None => ptr::null(),
    };
    log_debug!(
        "{}:{:>width$}{:p}#{} type {} [parent {:p}#{}] wp={:p} [{},{} {}x{}]",
        LogBytes::new(header),
        " ",
        tree as *const LayoutTree,
        cell.slot(),
        LogBytes::new(kind_name),
        tree as *const LayoutTree,
        parent_slot,
        pane_address,
        geometry.xoff,
        geometry.yoff,
        geometry.sx,
        geometry.sy,
        width = depth as usize,
    );
    match tree.kind(cell) {
        LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
            for &child in tree.children(cell) {
                layout_print_tree(registry, tree, child, header, depth + 1);
            }
        }
        _ => {}
    };
}

/// Resolves reserved layout columns with the base-screen fact under the caller's model borrow.
/// Port of the scrollbar decoration phase of `layout_fix_panes()`; absent fixtures keep a primary base.
fn pane_layout_scrollbar(
    input: MuxBorrow<'_>,
    pane: &crate::mux::window::Pane,
    window: &Window,
    active_hides: bool,
) -> Option<(i32, i32)> {
    let alternate = input
        .screens()
        .is_alternate(pane.model_key());
    if !pane.reserves_scrollbar(window, active_hides, alternate) {
        return None;
    }
    let style = pane.scrollbar_style();
    Some((
        style
            .scrollbar_width()
            .max(1),
        style
            .scrollbar_pad()
            .max(0),
    ))
}

/// Window-wide decoration policy sampled once before a `layout_fix_panes()` pass.
/// Holds the layout root, the stored pane order, the scrollbar side and whether the active pane's
/// mode hides scrollbars; later per-pane steps project against this snapshot, not live window state.
pub struct PaneFixPolicy {
    window: WindowKey,
    root: Option<LayoutNodeKey>,
    panes: Vec<PaneKey>,
    scrollbar_left: bool,
    active_hides: bool,
}

impl PaneFixPolicy {
    /// Samples the policy of a live window before any of its panes is projected or resized.
    /// # Panics
    /// The window and its active pane, if any, must be live.
    pub fn sample(input: MuxBorrow<'_>, window_key: WindowKey) -> Self {
        input.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            Self {
                window: window_key,
                root: window.layout_root(),
                panes: window
                    .panes()
                    .to_vec(),
                scrollbar_left: window
                    .scrollbar()
                    .1
                    == ScrollbarPosition::Left,
                active_hides: window
                    .active_key()
                    .is_some_and(|active| {
                        let pane = registry
                            .pane(active)
                            .expect("active pane disappeared");
                        pane.scrollbar_mode()
                            .hides
                    }),
            }
        })
    }

    /// The window's panes in stored order, as sampled before the pass.
    pub fn panes(&self) -> &[PaneKey] {
        &self.panes
    }

    /// Projects one assigned cell into pane content bounds and commits its origin before any resize.
    /// Per-pane phase of `layout_fix_panes()`; missing panes/cells return `None` before reading
    /// inherited status options. The caller resizes to [`PaneFix::size`] and then calls [`PaneFix::finish`].
    /// # Panics
    /// The owning window and assigned cell must be live.
    pub fn commit_pane_origin(
        &self,
        input: MuxBorrow<'_>,
        pane_key: PaneKey,
        mode: PaneModeFacts,
    ) -> Option<PaneFix> {
        // Step 1: reject unassigned panes before option reads, then remove reserved decoration space.
        let (cell, old_geometry, scrollbar) = input.with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let cell = pane.layout_cell()?;
            let window = registry
                .window_storage(self.window)
                .expect("layout window must be live");
            let scrollbar = pane_layout_scrollbar(input, pane, window, self.active_hides);
            Some((cell, (pane.position(), pane.size()), scrollbar))
        })?;
        let style = PaneLayoutStyle {
            status: Panes::new(input).pane_status(pane_key, mode),
            scrollbar,
            scrollbar_left: self.scrollbar_left,
        };
        let geometry = input.with_registry(|registry| {
            let window = registry
                .window_storage(self.window)
                .expect("layout window must be live");
            window
                .layout()
                .pane_geometry(cell, self.root, style)
        });

        // Step 2: commit the origin before resizing; endpoint effects must run without a model borrow.
        input.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("layout pane must be live");
            pane.set_position(Point {
                x: geometry.xoff,
                y: geometry.yoff,
            });
        });
        Some(PaneFix {
            pane: pane_key,
            size: Size {
                width: geometry.sx,
                height: geometry.sy,
            },
            old_geometry,
            scrollbar: scrollbar.is_some(),
        })
    }
}

/// One pane whose origin was committed by [`PaneFixPolicy::commit_pane_origin`] and awaits its resize.
/// Retains the pre-pass bounds so the final comparison sees the actual resized geometry.
pub struct PaneFix {
    pane: PaneKey,
    size: Size,
    old_geometry: (Point<i32>, Size),
    scrollbar: bool,
}

impl PaneFix {
    /// The content size the caller must resize the pane to.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Compares the actual resized bounds with the pre-pass bounds and returns whether either changed.
    /// Unchanged panes keep their scrollbars; a changed pane that reserves one is marked for scrollbar redraw.
    /// # Panics
    /// Resizing must retain the pane until this comparison.
    pub fn finish(self, input: MuxBorrow<'_>) -> bool {
        let new_geometry = input.with_registry(|registry| {
            let pane = registry
                .pane(self.pane)
                .expect("resized layout pane must be live");
            (pane.position(), pane.size())
        });
        if new_geometry == self.old_geometry {
            return false;
        }
        if self.scrollbar {
            input
                .screens()
                .insert_flags(self.pane, crate::emulator::pane_screens::ScreenFlags::REDRAWSCROLLBAR);
        }
        true
    }
}

/// Invalidates a live window's redraw scene after a pane fix pass changed any pane geometry.
/// # Panics
/// The window must be live.
pub fn layout_invalidate_scene(input: MuxBorrow<'_>, window_key: WindowKey) {
    input.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("layout window must be live")
            .bump_redraw_scene_generation();
    });
}

/// Tree step of `layout_init()`: creates a root leaf sized to the window and binds it to the pane.
/// The caller then fixes the window's pane geometry.
/// # Panics
/// The window and pane must be registered.
pub fn step_layout_init(input: MuxBorrow<'_>, window_key: WindowKey, pane_key: PaneKey) {
    input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be registered");
        let size = window.size();
        let root = window
            .layout_mut()
            .create(None);
        window.set_layout_root(Some(root));
        window
            .layout_mut()
            .set_size(root, size.width, size.height, 0, 0);
        window
            .layout_mut()
            .make_leaf(root, pane_key);
        registry
            .pane_mut(pane_key)
            .expect("layout pane must be registered")
            .set_layout_cell(Some(root));
    });
}

/// Clamps live floating cells to window bounds, keeping pane minima and configured border padding.
///
/// Port of `layout_clamp_floating_panes()`; visits the window's stacking order and skips missing or
/// tiled cells. Only tree geometry changes here; the caller subsequently fixes pane geometry.
pub(in crate::mux) fn layout_clamp_floating_panes(
    input: MuxBorrow<'_>,
    window_key: WindowKey,
    width: u32,
    height: u32,
) {
    let mux = input.mux();
    let panes = {
        let registry = mux.borrow_registry();
        let window = registry
            .window_storage(window_key)
            .expect("layout window must be live");
        window
            .z_order()
            .to_vec()
    };
    for pane_key in panes {
        let (cell, mut geometry) = {
            let registry = mux.borrow_registry();
            let Some(pane) = registry.pane(pane_key) else { continue };
            let Some(cell) = pane.layout_cell() else { continue };
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            if !window
                .layout()
                .is_floating(cell)
            {
                continue;
            }
            (
                cell,
                window
                    .layout()
                    .geometry(cell),
            )
        };
        let pad = u32::from(
            crate::mux::window::pane_border_lines(mux, input.globals(), pane_key)
                != PaneBorderLines::PANE_LINES_NONE,
        );
        let available_width = width.saturating_sub(2 * pad);
        geometry.sx = geometry
            .sx
            .min(available_width.max(MIN_PANE_SIZE));
        let available_height = height.saturating_sub(2 * pad);
        geometry.sy = geometry
            .sy
            .min(available_height.max(MIN_PANE_SIZE));
        // C promotes the signed offset to `u32` before adding the cell.
        let pane_right = (geometry.xoff as i64 + geometry.sx as i64 + pad as i64) as u32;
        if pane_right > width {
            if geometry.sx + 2 * pad >= width {
                geometry.xoff = pad as i32;
            } else {
                geometry.xoff = (width - geometry.sx - pad) as i32;
            }
        }
        let pane_bottom = (geometry.yoff as i64 + geometry.sy as i64 + pad as i64) as u32;
        if pane_bottom > height {
            if geometry.sy + 2 * pad >= height {
                geometry.yoff = pad as i32;
            } else {
                geometry.yoff = (height - geometry.sy - pad) as i32;
            }
        }
        {
            let mut registry = mux
                .registry()
                .borrow_mut();
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            window
                .layout_mut()
                .set_geometry(cell, geometry);
        }
    }
}
/// Sets a floating pane's axis size after removing any requested outer border allowance.
///
/// Port of `layout_resize_floating_pane_to()`; rejects a tiled pane or an out-of-range content size
/// without mutation. A changed size invalidates the window scene but does not resize its endpoint.
pub fn layout_resize_floating_pane_to(
    input: MuxBorrow<'_>,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    mut size: u32,
) -> Result<()> {
    let (window_key, cell) = input.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("layout pane must be live");
        let window_key = pane
            .window_key()
            .expect("layout pane has a window");
        let window = registry
            .window_storage(window_key)
            .expect("layout window must be live");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        if !window
            .layout()
            .is_floating(cell)
        {
            return Err(Error::from(MuxError::PaneNotFloating));
        }
        Ok((window_key, cell))
    })?;
    if crate::mux::window::pane_border_lines(input.mux(), input.globals(), pane_key)
        != PaneBorderLines::PANE_LINES_NONE
        && size >= MIN_PANE_SIZE + 2
    {
        size -= 2;
    }
    if !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&size) {
        return Err(MuxError::LayoutFloatingSizeOutOfRange.into());
    }
    input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        let geometry = window
            .layout()
            .geometry(cell);
        if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            if geometry.sy == size {
                return;
            }
            window
                .layout_mut()
                .set_height(cell, size);
        } else {
            if geometry.sx == size {
                return;
            }
            window
                .layout_mut()
                .set_width(cell, size);
        }
        window.bump_redraw_scene_generation();
    });
    Ok(())
}
/// Applies a floating pane's axis delta, moving its origin when resizing from the opposite edge.
///
/// Port of `layout_resize_floating_pane()`; rejects tiled panes before the zero-delta no-op, and
/// rejects out-of-range sizes without mutation. A nonzero accepted delta invalidates the scene.
pub fn layout_resize_floating_pane(
    input: MuxBorrow<'_>,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) -> Result<()> {
    input.with_registry_mut(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("layout pane must be live");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let window_key = pane
            .window_key()
            .expect("layout pane has a window");
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        if !window
            .layout()
            .is_floating(cell)
        {
            return Err(MuxError::PaneNotFloating.into());
        }
        if change == 0 {
            return Ok(());
        }
        let geometry = window
            .layout()
            .geometry(cell);
        if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            let size = apply_size_change(geometry.sy, change);
            if !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&size) {
                return Err(MuxError::LayoutFloatingChangeOutOfRange.into());
            }
            window
                .layout_mut()
                .set_height(cell, size);
            if opposite {
                window
                    .layout_mut()
                    .set_yoff(cell, geometry.yoff - change);
            }
        } else {
            let size = apply_size_change(geometry.sx, change);
            if !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&size) {
                return Err(MuxError::LayoutFloatingChangeOutOfRange.into());
            }
            window
                .layout_mut()
                .set_width(cell, size);
            if opposite {
                window
                    .layout_mut()
                    .set_xoff(cell, geometry.xoff - change);
            }
        }
        window.bump_redraw_scene_generation();
        Ok(())
    })
}
/// Tree step of `layout_resize_layout()`: resizes a live tiled subtree and fixes its offsets.
/// Captures option rules before the exclusive tree borrow; the caller then fixes pane geometry and
/// emits the layout-change notice.
/// # Panics
/// The window must be live and own the cell.
pub fn step_layout_resize_layout(
    input: MuxBorrow<'_>,
    window_key: WindowKey,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    let context = LayoutTree::resize_rules(input, window_key);
    input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        window
            .layout_mut()
            .resize_pane(cell, kind, change, opposite, context);
        window.fix_layout_offsets();
    });
}

/// Tree step of `layout_resize()`: resizes a live window's tiled tree to the new dimensions, fixes its
/// offsets, then clamps floating panes to the new bounds. A sole floating root skips the tiled resize.
/// The caller then fixes pane geometry; `layout_resize()` sends no layout-change notice.
/// # Panics
/// The window must be live and have a layout root.
pub fn step_layout_resize(input: MuxBorrow<'_>, window_key: WindowKey, width: u32, height: u32) {
    let floating_root = input.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        let root = window
            .layout_root()
            .expect("layout window must have a root");
        let tree = window.layout();
        tree.kind(root) == LayoutCellKind::LAYOUT_WINDOWPANE && tree.is_floating(root)
    });
    if !floating_root {
        let rules = LayoutTree::resize_rules(input, window_key);
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            window
                .layout_mut()
                .resize_window(width, height, rules);
            window.fix_layout_offsets();
        });
    }
    layout_clamp_floating_panes(input, window_key, width, height);
}

/// Tree step of `layout_resize_pane()`: finds a pane's enclosing split on the requested axis and resizes
/// at its tiled neighbour boundary, returning the window whose panes need fixing.
/// A live pane must have a cell. With no matching parent or usable neighbour it changes nothing and
/// returns `None`; otherwise the caller fixes panes and emits the layout-change notice.
pub fn step_layout_resize_pane(
    input: MuxBorrow<'_>,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) -> Option<WindowKey> {
    let target = input.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("layout pane must be live");
        let window_key = pane
            .window_key()
            .expect("layout pane window key");
        let window = registry
            .window_storage(window_key)
            .expect("layout window must be live");
        let mut cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let mut parent = window
            .layout()
            .parent(cell);
        while let Some(parent_cell) = parent {
            if window
                .layout()
                .kind(parent_cell)
                == kind
            {
                break;
            }
            cell = parent_cell;
            parent = window
                .layout()
                .parent(cell);
        }
        parent?;
        if window
            .layout()
            .is_last_tiled(cell)
        {
            let neighbour = window
                .layout()
                .neighbour_in_direction(cell, false)?;
            cell = neighbour;
        }
        Some((window_key, cell))
    });
    let (window, cell) = target?;
    step_layout_resize_layout(input, window, cell, kind, change, opposite);
    Some(window)
}

/// Computes the change that resizes the nearest split on the requested axis to an absolute pane size.
/// Step of `layout_resize_pane_to()`; requires a registered pane, window, and layout cell. No matching
/// ancestor split returns `None`; a last tiled child reverses the adjustment direction. The caller applies
/// the change as an opposite-edge `layout_resize_pane()`.
pub fn layout_resize_pane_to_change(
    input: MuxBorrow<'_>,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    new_size: u32,
) -> Option<i32> {
    let registry = input
        .mux()
        .borrow_registry();
    let pane = registry
        .pane(pane_key)
        .expect("layout pane must be live");
    let window_key = pane
        .window_key()
        .expect("layout pane window key");
    let window = registry
        .window_storage(window_key)
        .expect("layout window must be live");
    let tree = window.layout();
    let mut cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut parent = tree.parent(cell);
    while let Some(parent_cell) = parent {
        if tree.kind(parent_cell) == kind {
            break;
        }
        cell = parent_cell;
        parent = tree.parent(cell);
    }
    parent?;
    let geometry = tree.geometry(cell);
    let size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
        geometry.sx
    } else {
        geometry.sy
    };
    if tree.is_last_tiled(cell) {
        Some(size_delta(size, new_size))
    } else {
        Some(size_delta(new_size, size))
    }
}
/// Tree step of `layout_assign_pane()`: binds a cell of the window's tree and a registered pane in both
/// directions. The caller then fixes the window's pane geometry.
/// # Panics
/// The window and pane must be registered.
pub fn step_layout_assign_pane(
    input: MuxBorrow<'_>,
    window_key: WindowKey,
    cell: LayoutNodeKey,
    pane_key: PaneKey,
) {
    input.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("layout window must be registered")
            .layout_mut()
            .make_leaf(cell, pane_key);
        registry
            .pane_mut(pane_key)
            .expect("layout pane must be registered")
            .set_layout_cell(Some(cell));
    });
}
/// Inserts an unassigned floating leaf after a live cell, creating a root wrapper if necessary.
///
/// Port of `layout_floating_pane()`; `None` targets the window's existing root. Stores the supplied
/// geometry unchanged; the caller must assign the returned cell to its pane before further use.
pub fn layout_floating_pane(
    window: &mut Window,
    cell: Option<LayoutNodeKey>,
    geometry: LayoutGeometry,
) -> LayoutNodeKey {
    let cell = if let Some(cell) = cell {
        cell
    } else {
        window
            .layout_root()
            .expect("layout window must have a root")
    };
    let parent = match window
        .layout()
        .parent(cell)
    {
        Some(parent) => parent,
        None => {
            let parent = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .make_node(parent, LayoutCellKind::LAYOUT_TOPBOTTOM);
            let old_geometry = window
                .layout()
                .geometry(cell);
            window
                .layout_mut()
                .set_geometry(parent, old_geometry);
            window
                .layout_mut()
                .prepend(parent, cell);
            window.set_layout_root(Some(parent));
            parent
        }
    };
    let new_cell = window
        .layout_mut()
        .create(Some(parent));
    window
        .layout_mut()
        .insert_after(cell, new_cell);
    window
        .layout_mut()
        .set_floating(new_cell, true);
    window
        .layout_mut()
        .set_geometry(new_cell, geometry);
    new_cell
}
/// The window whose tree lost a pane's cell in [`step_layout_close_pane`].
pub struct ClosedPaneCell {
    /// The window that owned the destroyed cell; it still gets the layout-change notice.
    pub window: WindowKey,
    /// Whether a root survived the removal, so the remaining panes need their geometry fixed.
    pub root_survives: bool,
}

/// Tree step of `layout_close_pane()`: clears a pane's cell binding, destroys its tree cell and fixes the
/// surviving root's offsets. A registered pane with no cell changes nothing and returns `None`.
/// Captures options after clearing the binding; the caller then fixes panes if the root survived and emits
/// the layout-change notice either way.
/// # Panics
/// The pane must be live and, when it has a cell, its window too.
pub fn step_layout_close_pane(input: MuxBorrow<'_>, pane_key: PaneKey) -> Option<ClosedPaneCell> {
    let target = input.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("layout pane must be live");
        let cell = pane.layout_cell()?;
        let window_key = pane
            .window_key()
            .expect("layout pane must have a window");
        pane.set_layout_cell(None);
        Some((window_key, cell))
    });
    let (window_key, cell) = target?;
    let context = LayoutTree::resize_rules(input, window_key);
    let root = input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        let mut root = window.layout_root();
        window
            .layout_mut()
            .destroy_cell(cell, &mut root, context);
        window.set_layout_root(root);
        if root.is_some() {
            window.fix_layout_offsets();
        }
        root
    });
    Some(ClosedPaneCell {
        window: window_key,
        root_survives: root.is_some(),
    })
}
/// Tree step of `layout_spread_out()`: spreads the nearest usable ancestor of a pane and fixes offsets,
/// returning the window whose panes need fixing.
/// Requires a live pane with a cell. A root leaf or ancestors that cannot redistribute space change
/// nothing and return `None`; option reads precede the tree mutation.
/// # Panics
/// The pane must be live with a cell, and its window too.
pub fn step_layout_spread_out(input: MuxBorrow<'_>, pane_key: PaneKey) -> Option<WindowKey> {
    let target = input.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("layout pane must be live");
        let window_key = pane
            .window_key()
            .expect("layout pane window key");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window_storage(window_key)
            .expect("layout window must be live");
        Some((
            window_key,
            window
                .layout()
                .parent(cell)?,
        ))
    });
    let (window_key, mut parent) = target?;
    let rules = LayoutTree::resize_rules(input, window_key);
    let changed = input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        loop {
            if window
                .layout_mut()
                .spread_cell(parent, rules)
            {
                window.fix_layout_offsets();
                return true;
            }
            let Some(next_parent) = window
                .layout()
                .parent(parent)
            else {
                return false;
            };
            parent = next_parent;
        }
    });
    changed.then_some(window_key)
}
/// Parses a tiled split request against the pre-zoom pane/window extent.
///
/// Port of the parsing phase of `layout_get_tiled_cell()`; rejects floating targets before size expansion.
/// The caller applies zoom policy before allocating the parsed split.
/// # Errors
/// Returns the floating-target refusal or the first size expansion error.
/// # Panics
/// The window and target pane must be registered with a live root/cell for the selected split.
pub fn parse_tiled_split(
    input: MuxBorrow<'_>,
    arguments: &impl LayoutArguments,
    window_key: WindowKey,
    pane_key: PaneKey,
    flags: SpawnFlags,
) -> Result<LayoutSplit> {
    // Step 1: reject floating targets and expand the size against the pre-zoom pane/window extent.
    let kind = if flags.contains(SpawnFlags::HORIZONTAL) {
        LayoutCellKind::LAYOUT_LEFTRIGHT
    } else {
        LayoutCellKind::LAYOUT_TOPBOTTOM
    };
    let current_value = input.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("split pane must be registered");
        let window = registry
            .window(window_key)
            .expect("split window must be registered");
        if pane.is_floating(window.layout()) {
            return Err(Error::from(MuxError::PaneFloatingSplit));
        }
        if !arguments.has_flag(b'l') && !arguments.has_flag(b'p') {
            return Ok(0);
        }
        let size = if flags.contains(SpawnFlags::FULLSIZE) {
            window.size()
        } else {
            pane.size()
        };
        let current_value = if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            size.height
        } else {
            size.width
        };
        Ok(current_value)
    })?;
    let size = if arguments.has_flag(b'l') {
        arguments
            .percentage(b'l', 0, i64::from(i32::MAX), current_value as i64)
            .map(|size| size as i32)
    } else if arguments.has_flag(b'p') {
        arguments
            .number(b'p', 0, 100)
            .map(|percentage| (current_value * percentage as u32 / 100) as i32)
    } else {
        Ok(-1)
    };
    let size = size.map_err(|refusal| {
        Error::from(MuxError::LayoutTiledGeometryInvalid {
            refusal,
        })
    })?;
    Ok(LayoutSplit::new(kind, size, flags.contains(SpawnFlags::FULLSIZE), flags.contains(SpawnFlags::BEFORE)))
}

/// Allocates an unassigned tiled leaf after the caller has applied zoom policy.
/// Allocation step of `layout_get_tiled_cell()`; a non-full-size target retains its pane binding.
/// # Errors
/// Returns `LayoutNoSpace` without changing the tree when the split does not fit.
pub fn allocate_tiled_split(
    input: MuxBorrow<'_>,
    window_key: WindowKey,
    pane_key: PaneKey,
    split: LayoutSplit,
) -> Result<LayoutNodeKey> {
    let context = LayoutTree::resize_rules(input, window_key);
    let cell =
        input.with_registry_mut(|registry| split_tiled_pane(registry, window_key, pane_key, split, context));
    cell.ok_or_else(|| MuxError::LayoutNoSpace.into())
}

/// Checks decorations and inserts the requested tiled split without callbacks or additional model borrows.
/// Mutation phase of `layout_get_tiled_cell()`; failed space checks leave the tree unchanged. A successful
/// non-full-size split restores the target pane's reverse binding; the returned leaf remains unassigned.
/// # Panics
/// The pane/window/root/cell must be registered and consistently linked in the same layout tree.
fn split_tiled_pane(
    registry: &mut ModelRegistry,
    window_key: WindowKey,
    pane_key: PaneKey,
    split: LayoutSplit,
    context: LayoutResizeRules,
) -> Option<LayoutNodeKey> {
    let pane = registry
        .pane(pane_key)
        .expect("split pane must be registered");
    let window = registry
        .window(window_key)
        .expect("split window must be registered");
    let target = if split.full_size {
        window
            .layout_root()
            .expect("layout window must have a root")
    } else {
        pane.layout_cell()
            .expect("pane must have a layout cell")
    };
    let scrollbar_width = if window
        .scrollbar()
        .0
        == ScrollbarMode::On
    {
        let style = pane.scrollbar_style();
        Some((style.scrollbar_width() + style.scrollbar_pad()) as u32)
    } else {
        None
    };
    if !window
        .layout()
        .split_has_space(target, split.kind, context, scrollbar_width)
    {
        return None;
    }
    let window = registry
        .window_mut(window_key)
        .expect("split window must be registered");
    let mut root = window.layout_root();
    let full_size = split.full_size;
    let cell = window
        .layout_mut()
        .split_pane(&mut root, target, split, context);
    window.set_layout_root(root);
    if cell.is_some() && !full_size {
        window
            .layout_mut()
            .make_leaf(target, pane_key);
        registry
            .pane_mut(pane_key)
            .expect("split pane must be registered")
            .set_layout_cell(Some(target));
    }
    cell
}
/// Derives floating placement from a split or arguments before the caller applies zoom policy.
///
/// Port of `layout_get_floating_cell()`; split targets require a live cell. Placement errors return
/// before zoom or insertion, although successful split placement updates the old cell first. The
/// caller allocates the returned geometry after applying zoom policy.
pub fn parse_floating_split(
    input: MuxBorrow<'_>,
    arguments: &impl LayoutArguments,
    lines: PaneBorderLines,
    window_key: WindowKey,
    pane_key: PaneKey,
    flags: SpawnFlags,
) -> Result<LayoutGeometry> {
    let mut floating_geometry = LayoutGeometry {
        sx: u32::MAX,
        sy: u32::MAX,
        xoff: i32::MAX,
        yoff: i32::MAX,
    };
    if flags.contains(SpawnFlags::SPLIT) {
        // Only splitting reads the target's cell; a pane hidden by zoom has none and is not split here.
        floating_geometry = input.with_registry_mut(|registry| {
            let cell = registry
                .pane(pane_key)
                .expect("split pane must be registered")
                .layout_cell()
                .expect("split target pane must have a layout cell");
            let window = registry
                .window_mut(window_key)
                .expect("split window must be registered");
            layout_split_floating_cell(window, cell, lines, flags)
        })?;
    } else {
        floating_geometry = layout_floating_args_parse(input, arguments, lines, window_key, floating_geometry)?;
    }
    Ok(floating_geometry)
}

/// Allocates an unassigned floating leaf after the caller has applied zoom policy.
/// Allocation step of `layout_get_floating_cell()`; the caller then assigns the cell to a pane.
pub fn allocate_floating_split(
    input: MuxBorrow<'_>,
    window_key: WindowKey,
    pane_key: PaneKey,
    floating_geometry: LayoutGeometry,
) -> LayoutNodeKey {
    input.with_registry_mut(|registry| {
        let cell = registry
            .pane(pane_key)
            .expect("floating pane must be registered")
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be registered");
        layout_floating_pane(window, Some(cell), floating_geometry)
    })
}
/// Expands floating dimensions and offsets, resolving unset values from window size and cascade state.
///
/// Port of `layout_floating_args_parse()`; checks arguments in x/y/X/Y order, accounting for borders.
/// Cascade offsets are recorded before final width/height range validation, so those errors may
/// still advance placement state. Returns the resolved geometry or the original argument refusal.
/// # Errors
/// Returns the first x/y/X/Y expansion refusal, then invalid width before invalid height.
/// # Panics
/// The window and its ordered panes must be registered for the whole operation.
pub fn layout_floating_args_parse(
    input: MuxBorrow<'_>,
    arguments: &impl LayoutArguments,
    lines: PaneBorderLines,
    window_key: WindowKey,
    mut geometry: LayoutGeometry,
) -> Result<LayoutGeometry> {
    // Step 1: resolve content dimensions before offsets, whose lower bounds depend on those dimensions.
    let Size {
        width: window_width,
        height: window_height,
    } = input.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("floating window must be registered");
        window.size()
    });
    let mut width = if geometry.sx == u32::MAX {
        window_width / 2
    } else {
        geometry.sx
    } as i32;
    let mut height = if geometry.sy == u32::MAX {
        window_height / 4
    } else {
        geometry.sy
    } as i32;
    let mut x_offset = geometry.xoff;
    let mut y_offset = geometry.yoff;
    let position_error = |refusal: NumberRefusal| {
        Error::from(CommandError::ArgumentsNumber {
            argument: NumberArgument::Position,
            refusal,
        })
    };
    for (flag, dimension, window_span) in [(b'x', &mut width, window_width), (b'y', &mut height, window_height)]
    {
        if arguments.has_flag(flag) {
            *dimension = arguments
                .percentage(flag, 0, MAX_PANE_SIZE.into(), window_span as i64)
                .map_err(position_error)? as i32;
            if lines != PaneBorderLines::PANE_LINES_NONE {
                *dimension -= 2;
            }
        }
    }
    if arguments.has_flag(b'X') {
        x_offset = arguments
            .percentage(b'X', -width as i64, window_width as i64, window_width as i64)
            .map_err(position_error)? as i32;
    }
    if arguments.has_flag(b'Y') {
        y_offset = arguments
            .percentage(b'Y', -height as i64, window_height as i64, window_height as i64)
            .map_err(position_error)? as i32;
    }
    // Step 2: advance unset cascade positions before range checks, even if the final size is rejected.
    let position = layout_floating_offsets(
        input,
        arguments,
        lines,
        window_key,
        (width, height),
        Point {
            x: x_offset,
            y: y_offset,
        },
    );
    // Step 3: validate content sizes in width/height order before returning the resolved geometry.
    if !(MIN_PANE_SIZE as i32..=MAX_PANE_SIZE as i32).contains(&width) {
        return Err(MuxError::LayoutFloatingWidthOutOfRange.into());
    }
    if !(MIN_PANE_SIZE as i32..=MAX_PANE_SIZE as i32).contains(&height) {
        return Err(MuxError::LayoutFloatingHeightOutOfRange.into());
    }
    geometry.sx = width as u32;
    geometry.sy = height as u32;
    geometry.xoff = position.x;
    geometry.yoff = position.y;
    Ok(geometry)
}

/// Resolves unset floating origins from the cascade and explicit origins from outer-border coordinates.
/// Placement phase of `layout_floating_args_parse()`; records only defaulted offsets, x before y.
/// Presence checks remain lazy at the explicit-offset branch and do not expand argument values.
/// # Panics
/// The window and its ordered panes must be registered; dimensions are signed until final validation.
fn layout_floating_offsets(
    input: MuxBorrow<'_>,
    arguments: &dyn LayoutArguments,
    lines: PaneBorderLines,
    window_key: WindowKey,
    (width, height): (i32, i32),
    Point {
        x: mut x_offset,
        y: mut y_offset,
    }: Point<i32>,
) -> Point<i32> {
    let has_floating_panes = input.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("floating window must be registered");
        window
            .pane_keys()
            .any(|key| {
                window.pane_is_floating(
                    registry
                        .pane(key)
                        .expect("ordered pane must be registered"),
                )
            })
    });
    input.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be registered");
        if !has_floating_panes {
            window.note_split_offset(LayoutCellKind::LAYOUT_LEFTRIGHT, 0);
            window.note_split_offset(LayoutCellKind::LAYOUT_TOPBOTTOM, 0);
        }
        let last_new_pane = window.last_new_pane();
        let size = window.size();
        let border = i32::from(lines != PaneBorderLines::PANE_LINES_NONE);
        if x_offset == i32::MAX {
            if last_new_pane.x == 0 {
                x_offset = 4;
            } else {
                x_offset = (last_new_pane.x + 4) as i32;
                if x_offset + width + border > size.width as i32 {
                    x_offset = 4;
                }
            }
            window.note_split_offset(LayoutCellKind::LAYOUT_LEFTRIGHT, x_offset as u32);
        } else if arguments.has_flag(b'X') && lines != PaneBorderLines::PANE_LINES_NONE {
            x_offset += 1;
        }
        if y_offset == i32::MAX {
            if last_new_pane.y == 0 {
                y_offset = 2;
            } else {
                y_offset = (last_new_pane.y + 2) as i32;
                if y_offset + height + border > size.height as i32 {
                    y_offset = 2;
                }
            }
            window.note_split_offset(LayoutCellKind::LAYOUT_TOPBOTTOM, y_offset as u32);
        } else if arguments.has_flag(b'Y') && lines != PaneBorderLines::PANE_LINES_NONE {
            y_offset += 1;
        }
    });
    Point {
        x: x_offset,
        y: y_offset,
    }
}
/// Calculates floating split placement and commits the adjusted target only when both panes fit.
///
/// Port of `layout_split_floating_cell()`; honours axis, before and full-size flags with border
/// padding. Returns `LayoutNoSpace` without changing the old cell when either pane falls below its
/// minimum; the returned new geometry is not inserted into the tree here.
/// # Errors
/// Returns `LayoutNoSpace` if either resulting cell is smaller than the pane minimum.
/// # Panics
/// The target cell must be live in the supplied window's layout tree.
fn layout_split_floating_cell(
    window: &mut Window,
    cell: LayoutNodeKey,
    lines: PaneBorderLines,
    flags: SpawnFlags,
) -> Result<LayoutGeometry> {
    // Step 1: bound the old cell, retaining the pre-clamp copy used for the new cell's ideal position.
    let mut old = window
        .layout()
        .geometry(cell);
    let mut new = old;
    let top_border = 1;
    let size = window.size();
    let bottom_border = size.height as i32 - 1;
    let left_border = 3;
    let right_border = size.width as i32 - 3;
    let pane_border = i32::from(lines != PaneBorderLines::PANE_LINES_NONE);
    if left_border > old.xoff - pane_border {
        old.xoff = left_border + pane_border;
    }
    if right_border < old.xoff + old.sx as i32 + pane_border {
        old.xoff = right_border - old.sx as i32 - pane_border;
    }
    if top_border > old.yoff - pane_border {
        old.yoff = top_border + pane_border;
    }
    if bottom_border < old.yoff + old.sy as i32 + pane_border {
        old.yoff = bottom_border - old.sy as i32 - pane_border;
    }
    if flags.contains(SpawnFlags::HORIZONTAL) {
        if flags.contains(SpawnFlags::BEFORE) {
            new.xoff -= old.sx as i32 + 2 * pane_border;
        } else {
            new.xoff += old.sx as i32 + 2 * pane_border;
        }
    } else if flags.contains(SpawnFlags::BEFORE) {
        new.yoff -= old.sy as i32 + 2 * pane_border;
    } else {
        new.yoff += old.sy as i32 + 2 * pane_border;
    }
    // Step 2: if the ideal placement crosses an edge, divide the available content span between both cells.
    fit_floating_split(
        &mut old,
        &mut new,
        (left_border, right_border),
        (top_border, bottom_border),
        pane_border,
    );
    // Step 3: full-size fills the remaining side; commit only after both cells meet their minima.
    if flags.contains(SpawnFlags::FULLSIZE) {
        if flags.contains(SpawnFlags::HORIZONTAL) {
            new.yoff = top_border + pane_border;
            new.sy = (bottom_border - top_border - 2 * pane_border) as u32;
            if flags.contains(SpawnFlags::BEFORE) {
                new.xoff = left_border + pane_border;
                new.sx = (old.xoff - new.xoff - 2 * pane_border) as u32;
            } else {
                new.sx = (right_border - new.xoff - pane_border) as u32;
            }
        } else {
            new.xoff = left_border + pane_border;
            new.sx = (right_border - left_border - 2 * pane_border) as u32;
            if flags.contains(SpawnFlags::BEFORE) {
                new.yoff = top_border + pane_border;
                new.sy = (old.yoff - new.yoff - 2 * pane_border) as u32;
            } else {
                new.sy = (bottom_border - new.yoff - pane_border) as u32;
            }
        }
    }
    if new.sx < MIN_PANE_SIZE || new.sy < MIN_PANE_SIZE || old.sx < MIN_PANE_SIZE || old.sy < MIN_PANE_SIZE {
        return Err(MuxError::LayoutNoSpace.into());
    }
    window
        .layout_mut()
        .set_geometry(cell, old);
    Ok(new)
}

/// Divides space at the first crossed edge in left/right/top/bottom order, changing only local geometry.
/// Fitting phase of `layout_split_floating_cell()`; offsets name content origins, so three border
/// widths are removed from the available half-span and the trailing cell absorbs odd-space rounding.
/// Tiny spans retain C's unsigned subtraction; the caller performs the final minimum-size check.
fn fit_floating_split(
    old: &mut LayoutGeometry,
    new: &mut LayoutGeometry,
    (left_border, right_border): (i32, i32),
    (top_border, bottom_border): (i32, i32),
    pane_border: i32,
) {
    // A tiny split can reach zero before C's unsigned odd-space adjustment.
    if left_border > new.xoff - pane_border {
        let available_space = old.xoff + old.sx as i32 - left_border - 3 * pane_border + 1;
        let pane_size = available_space / 2;
        new.sx = pane_size as u32;
        old.sx = pane_size as u32;
        new.xoff = left_border + pane_border;
        old.xoff = new.xoff + new.sx as i32 + 2 * pane_border;
        if available_space % 2 == 0 {
            old.sx = old
                .sx
                .wrapping_sub(1);
        }
    } else if right_border < new.xoff + new.sx as i32 + pane_border {
        let available_space = right_border - old.xoff - 3 * pane_border + 1;
        let pane_size = available_space / 2;
        new.sx = pane_size as u32;
        old.sx = pane_size as u32;
        new.xoff = old.xoff + old.sx as i32 + 2 * pane_border;
        if available_space % 2 == 0 {
            new.sx = new
                .sx
                .wrapping_sub(1);
        }
    } else if top_border > new.yoff - pane_border {
        let available_space = old.sy as i32 + old.yoff - top_border - 3 * pane_border + 1;
        let pane_size = available_space / 2;
        new.sy = pane_size as u32;
        old.sy = pane_size as u32;
        new.yoff = top_border + pane_border;
        old.yoff = new.yoff + new.sy as i32 + 2 * pane_border;
        if available_space % 2 == 0 {
            old.sy = old
                .sy
                .wrapping_sub(1);
        }
    } else if bottom_border < new.yoff + new.sy as i32 + pane_border {
        let available_space = bottom_border - old.yoff - 3 * pane_border + 1;
        let pane_size = available_space / 2;
        new.sy = pane_size as u32;
        old.sy = pane_size as u32;
        new.yoff = old.yoff + old.sy as i32 + 2 * pane_border;
        if available_space % 2 == 0 {
            new.sy = new
                .sy
                .wrapping_sub(1);
        }
    }
}
/// Gives a tiled cell's space to its neighbour without borrowing the window across option reads.
///
/// Port of `layout_remove_tile()`; requires a live window/cell and leaves floating cells unchanged.
/// This updates tree geometry only; the caller manages floating state, offsets and pane resizes.
pub fn layout_remove_tile(input: MuxBorrow<'_>, window: WindowKey, cell: LayoutNodeKey) {
    let context = LayoutTree::resize_rules(input, window);
    input.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        window
            .layout_mut()
            .remove_tile(cell, context);
    });
}

/// Retiles a cell using one rules snapshot and one exclusive tree borrow.
///
/// Port of `layout_insert_tile()`; captures neighbour scrollbar widths before mutation. Returns
/// false for an already tiled cell or insufficient neighbour split space. The caller manages cell
/// flags and subsequent pane geometry updates.
pub fn layout_insert_tile(input: MuxBorrow<'_>, window: WindowKey, cell: LayoutNodeKey) -> bool {
    let context = LayoutTree::resize_rules(input, window);
    let (size, scrollbar_widths) = input.with_registry(|registry| {
        let window = registry
            .window_storage(window)
            .expect("layout window must be live");
        let size = window.size();
        let widths = if window
            .scrollbar()
            .0
            == ScrollbarMode::On
        {
            let mut widths = BTreeMap::new();
            for &key in window.panes() {
                let pane = registry
                    .pane(key)
                    .expect("layout pane must be live");
                let style = pane.scrollbar_style();
                widths.insert(key, (style.scrollbar_width() + style.scrollbar_pad()) as u32);
            }
            Some(widths)
        } else {
            None
        };
        (size, widths)
    });
    input.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        window
            .layout_mut()
            .insert_tile(cell, size, context, scrollbar_widths.as_ref())
    })
}

impl LayoutNodes {
    fn node(&self, cell: LayoutNodeKey) -> &LayoutNode {
        self.nodes
            .get(cell)
            .expect("live layout cell")
    }

    fn node_mut(&mut self, cell: LayoutNodeKey) -> &mut LayoutNode {
        self.nodes
            .get_mut(cell)
            .expect("live layout cell")
    }

    /// Adds an unlinked pane cell with unset geometry.
    ///
    /// Port of `layout_create_cell()`: records the parent key but does not insert a child entry.
    /// The caller must initialize geometry before using the cell in layout calculations.
    fn create(&mut self, parent: Option<LayoutNodeKey>) -> LayoutNodeKey {
        let geometry = LayoutGeometry {
            sx: u32::MAX,
            sy: u32::MAX,
            xoff: i32::MAX,
            yoff: i32::MAX,
        };
        let node = LayoutNode {
            kind: LayoutCellKind::LAYOUT_WINDOWPANE,
            floating: false,
            parent,
            children: Vec::new(),
            geometry,
            floating_geometry: geometry,
            pane: None,
        };
        self.nodes
            .insert(node)
    }

    fn kind(&self, cell: LayoutNodeKey) -> LayoutCellKind {
        self.node(cell)
            .kind
    }
    fn set_kind(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) {
        self.node_mut(cell)
            .kind = kind;
    }
    fn is_floating(&self, cell: LayoutNodeKey) -> bool {
        self.node(cell)
            .floating
    }
    fn set_floating(&mut self, cell: LayoutNodeKey, floating: bool) {
        self.node_mut(cell)
            .floating = floating;
    }
    fn geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .geometry
    }
    fn geometry_mut(&mut self, cell: LayoutNodeKey) -> &mut LayoutGeometry {
        &mut self
            .node_mut(cell)
            .geometry
    }
    /// Replaces cell bounds in terminal-cell units without propagating them to children or panes.
    ///
    /// Port of `layout_set_size()`; signed offsets allow floating cells outside the window.
    fn set_size(&mut self, cell: LayoutNodeKey, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        *self.geometry_mut(cell) = LayoutGeometry {
            sx,
            sy,
            xoff,
            yoff,
        };
    }
    fn floating_geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .floating_geometry
    }
    fn set_floating_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .floating_geometry = geometry;
    }
    fn pane_key(&self, cell: LayoutNodeKey) -> Option<PaneKey> {
        self.node(cell)
            .pane
    }
    fn set_pane(&mut self, cell: LayoutNodeKey, pane: Option<PaneKey>) {
        self.node_mut(cell)
            .pane = pane;
    }
    fn set_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .geometry = geometry;
    }
    fn set_dimensions(&mut self, cell: LayoutNodeKey, width: u32, height: u32) {
        let geometry = self.geometry_mut(cell);
        geometry.sx = width;
        geometry.sy = height;
    }
    fn set_width(&mut self, cell: LayoutNodeKey, width: u32) {
        self.geometry_mut(cell)
            .sx = width;
    }
    fn set_height(&mut self, cell: LayoutNodeKey, height: u32) {
        self.geometry_mut(cell)
            .sy = height;
    }
    fn set_xoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .xoff = offset;
    }
    fn set_yoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .yoff = offset;
    }
    fn parent(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.node(cell)
            .parent
    }
    fn set_parent(&mut self, cell: LayoutNodeKey, parent: Option<LayoutNodeKey>) {
        self.node_mut(cell)
            .parent = parent;
    }
    fn children(&self, cell: LayoutNodeKey) -> &[LayoutNodeKey] {
        &self
            .node(cell)
            .children
    }
    fn child_count(&self, cell: LayoutNodeKey) -> usize {
        self.children(cell)
            .len()
    }
    fn first_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .first()
            .copied()
    }
    fn last_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .last()
            .copied()
    }

    /// Finds a linked cell's parent and ordered child index, or `None` for a parentless cell.
    ///
    /// A parented cell must occur in that parent's child list; transient unlinked cells must not
    /// use sibling queries until their caller has completed insertion.
    fn position(&self, cell: LayoutNodeKey) -> Option<(LayoutNodeKey, usize)> {
        let parent = self.parent(cell)?;
        let index = self
            .children(parent)
            .iter()
            .position(|child| *child == cell)
            .expect("linked layout cell");
        Some((parent, index))
    }

    /// Finds the following sibling, or `None` at the tail or for a parentless cell.
    fn next(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        self.children(parent)
            .get(index + 1)
            .copied()
    }

    /// Finds the preceding sibling, or `None` at the head or for a parentless cell.
    fn previous(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        if index == 0 {
            return None;
        }
        Some(self.children(parent)[index - 1])
    }

    /// Inserts an unlinked child at a valid ordered position and records its parent key.
    ///
    /// The caller must detach any existing child entry first; geometry and pane bindings are untouched.
    fn insert(&mut self, parent: LayoutNodeKey, index: usize, child: LayoutNodeKey) {
        self.node_mut(parent)
            .children
            .insert(index, child);
        self.set_parent(child, Some(parent));
    }

    /// Links an unlinked child at the parent's tail without changing its geometry.
    fn append(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.insert(
            parent,
            self.children(parent)
                .len(),
            child,
        );
    }
    fn prepend(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.insert(parent, 0, child);
    }
    /// Links an unlinked child immediately before a sibling that already has a parent entry.
    fn insert_before(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index, child);
    }
    /// Links an unlinked child immediately after a sibling that already has a parent entry.
    fn insert_after(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index + 1, child);
    }
    /// Replaces a linked child entry and sets the replacement's parent without freeing either cell.
    ///
    /// The caller reconnects or removes `old`; its parent field is deliberately not cleared here.
    fn replace(&mut self, old: LayoutNodeKey, replacement: LayoutNodeKey) {
        let (parent, index) = self
            .position(old)
            .expect("linked cell");
        self.node_mut(parent)
            .children[index] = replacement;
        self.set_parent(replacement, Some(parent));
    }
    /// Removes a linked child's ordered entry and clears its parent, retaining its subtree and pane.
    fn detach(&mut self, cell: LayoutNodeKey) {
        let (parent, index) = self
            .position(cell)
            .expect("linked cell");
        self.node_mut(parent)
            .children
            .remove(index);
        self.set_parent(cell, None);
    }
    fn clear_children(&mut self, cell: LayoutNodeKey) {
        self.node_mut(cell)
            .children
            .clear();
    }
    fn remove(&mut self, cell: LayoutNodeKey) {
        self.nodes
            .remove(cell)
            .expect("live layout cell");
    }

    fn is_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE && !self.is_floating(cell)
    }
    /// Detects tiled leaves in a split's descendants; a leaf itself has no tiled children.
    ///
    /// Port of `layout_cell_has_tiled_child()`; floating leaves never satisfy the search.
    fn has_tiled_child(&self, cell: LayoutNodeKey) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return false;
        }
        self.children(cell)
            .iter()
            .any(|&child| self.is_tiled(child) || self.has_tiled_child(child))
    }
    /// Finds the first tiled leaf in depth-first child order, including the supplied cell itself.
    ///
    /// Port of `layout_cell_get_first_tiled()`; returns `None` for floating-only subtrees.
    fn first_tiled(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        if self.is_tiled(cell) {
            return Some(cell);
        }
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return None;
        }
        for &child in self.children(cell) {
            if self.is_tiled(child) {
                return Some(child);
            }
            if self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE
                && let Some(tiled) = self.first_tiled(child)
            {
                return Some(tiled);
            }
        }
        None
    }
    /// Tests whether this cell is the first sibling containing tiled space.
    ///
    /// Port of `layout_cell_is_first_tiled()`; a parentless cell qualifies only if it is a tiled leaf.
    fn is_first_tiled(&self, cell: LayoutNodeKey) -> bool {
        let Some(parent) = self.parent(cell) else {
            return self.is_tiled(cell);
        };
        let mut children = self
            .children(parent)
            .iter()
            .copied();
        children.find(|&child| self.is_tiled(child) || self.has_tiled_child(child)) == Some(cell)
    }
    /// Tests whether this cell is the last sibling containing tiled space.
    ///
    /// Port of `layout_cell_is_last_tiled()`; a parentless cell qualifies only if it is a tiled leaf.
    fn is_last_tiled(&self, cell: LayoutNodeKey) -> bool {
        let Some(parent) = self.parent(cell) else {
            return self.is_tiled(cell);
        };
        let mut children = self
            .children(parent)
            .iter()
            .rev()
            .copied();
        children.find(|&child| self.is_tiled(child) || self.has_tiled_child(child)) == Some(cell)
    }
    /// Checks whether the cell reaches this root through the first tiled side of every vertical split.
    ///
    /// Port of `layout_cell_is_top()`; a disconnected path or a nonleading vertical child returns false.
    fn is_top(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
        while cell != root {
            let Some(parent) = self.parent(cell) else {
                return false;
            };
            if self.kind(parent) == LayoutCellKind::LAYOUT_TOPBOTTOM && !self.is_first_tiled(cell) {
                return false;
            }
            cell = parent;
        }
        true
    }
    /// Checks whether the cell reaches this root through the last tiled side of every vertical split.
    ///
    /// Port of `layout_cell_is_bottom()`; a disconnected path or a nontrailing vertical child returns false.
    fn is_bottom(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
        while cell != root {
            let Some(parent) = self.parent(cell) else {
                return false;
            };
            if self.kind(parent) == LayoutCellKind::LAYOUT_TOPBOTTOM && !self.is_last_tiled(cell) {
                return false;
            }
            cell = parent;
        }
        true
    }
    /// Determines whether a status row needs extra space at the root's upper or lower tiled edge.
    ///
    /// Port of `layout_add_horizontal_border()`; the cell and root must be live in this arena.
    fn add_horizontal_border(&self, root: LayoutNodeKey, cell: LayoutNodeKey, status: PaneStatus) -> bool {
        match status {
            PaneStatus::Top => self.is_top(root, cell),
            PaneStatus::Bottom => self.is_bottom(root, cell),
            PaneStatus::Off => false,
        }
    }
    /// Applies the status-row rule to a live root; rootless parser candidates reserve no status row.
    ///
    /// Uses `layout_add_horizontal_border()` semantics without consulting window options.
    fn add_horizontal_border_for_root(
        &self,
        root: Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        status: PaneStatus,
    ) -> bool {
        let Some(root) = root else {
            return false;
        };
        self.add_horizontal_border(root, cell, status)
    }
    /// Anchors a nonfloating root at zero and propagates ordered tiled offsets through its descendants.
    ///
    /// Port of `layout_fix_offsets()`; a floating root and floating-only subtrees retain their offsets.
    fn fix_offsets(&mut self, root: LayoutNodeKey) {
        if self.is_floating(root) {
            return;
        }
        self.set_xoff(root, 0);
        self.set_yoff(root, 0);
        self.fix_child_offsets(root);
    }
    /// Positions tiled children along the split axis with one separator, then recurses into nodes.
    ///
    /// Port of `layout_fix_offsets1()`; uses the parent's initialized geometry and leaves floating-only
    /// subtrees unchanged. Sizes and pane endpoint state are not changed.
    fn fix_child_offsets(&mut self, parent: LayoutNodeKey) {
        let parent_geometry = self.geometry(parent);
        let horizontal = self.kind(parent) == LayoutCellKind::LAYOUT_LEFTRIGHT;
        let mut offset = if horizontal {
            parent_geometry.xoff
        } else {
            parent_geometry.yoff
        };
        for index in 0..self.child_count(parent) {
            let child = self.children(parent)[index];
            if !self.is_tiled(child) && !self.has_tiled_child(child) {
                continue;
            }
            if horizontal {
                self.set_xoff(child, offset);
                self.set_yoff(child, parent_geometry.yoff);
                offset += self
                    .geometry(child)
                    .sx as i32
                    + 1;
            } else {
                self.set_xoff(child, parent_geometry.xoff);
                self.set_yoff(child, offset);
                offset += self
                    .geometry(child)
                    .sy as i32
                    + 1;
            }
            if self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE {
                self.fix_child_offsets(child);
            }
        }
    }
    /// Counts pane leaves recursively, optionally including floating leaves, without changing the tree.
    ///
    /// Port of `layout_count_cells()`; a non-layout kind is an internal contract violation.
    fn count_cells(&self, cell: LayoutNodeKey, with_floating: bool) -> u32 {
        match self.kind(cell) {
            LayoutCellKind::LAYOUT_WINDOWPANE => u32::from(with_floating || !self.is_floating(cell)),
            LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => self
                .children(cell)
                .iter()
                .map(|&child| self.count_cells(child, with_floating))
                .sum(),
            _ => fatalx!("bad layout type"),
        }
    }
    /// Finds the cell preceding an internal border at window-relative terminal coordinates.
    ///
    /// Port of `layout_search_by_border()`; descends into containing children first and returns `None`
    /// when no internal border matches. Requires already fixed offsets and sizes.
    fn search_by_border(&self, cell: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
        let mut previous = None;
        for &child in self.children(cell) {
            let geometry = self.geometry(child);
            if x as i32 >= geometry.xoff
                && (x as i32) < geometry.xoff + geometry.sx as i32
                && y as i32 >= geometry.yoff
                && (y as i32) < geometry.yoff + geometry.sy as i32
            {
                return self.search_by_border(child, x, y);
            }
            if let Some(previous) = previous {
                let previous_geometry = self.geometry(previous);
                let on_border = match self.kind(cell) {
                    LayoutCellKind::LAYOUT_LEFTRIGHT => {
                        (x as i32) < geometry.xoff
                            && x as i32 >= previous_geometry.xoff + previous_geometry.sx as i32
                    }
                    LayoutCellKind::LAYOUT_TOPBOTTOM => {
                        (y as i32) < geometry.yoff
                            && y as i32 >= previous_geometry.yoff + previous_geometry.sy as i32
                    }
                    _ => false,
                };
                if on_border {
                    return Some(previous);
                }
            }
            previous = Some(child);
        }
        None
    }
    /// Finds the next tiled sibling or tiled-containing node in the requested child-order direction.
    ///
    /// Port of `layout_cell_get_neighbour_dir()`; skips floating-only siblings and returns `None`
    /// when the list ends or the starting cell has no parent.
    fn neighbour_in_direction(&self, mut cell: LayoutNodeKey, forward: bool) -> Option<LayoutNodeKey> {
        loop {
            cell = if forward {
                self.next(cell)?
            } else {
                self.previous(cell)?
            };
            if self.is_tiled(cell) || self.has_tiled_child(cell) {
                return Some(cell);
            }
        }
    }
    /// Chooses a tiled neighbour, preferring following siblings except when the cell is the tail.
    ///
    /// Port of `layout_cell_get_neighbour()`; falls back to the other direction and returns `None`
    /// without a parent or any sibling containing tiled space.
    fn neighbour(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let parent = self.parent(cell)?;
        let forward = self.last_child(parent) != Some(cell);
        match self.neighbour_in_direction(cell, forward) {
            Some(neighbour) => Some(neighbour),
            None => self.neighbour_in_direction(cell, !forward),
        }
    }
    /// Computes removable axis space while preserving captured pane/status/scrollbar minima.
    ///
    /// Port of `layout_resize_check()`; floating-only subtrees contribute zero, same-axis nodes sum
    /// their children, and cross-axis nodes take the smallest tiled allowance. Does not mutate cells.
    fn resize_check(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) -> u32 {
        if !self.is_tiled(cell) && !self.has_tiled_child(cell) {
            return 0;
        }
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            let geometry = self.geometry(cell);
            let (available, minimum) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                (geometry.sx, horizontal_minimum)
            } else {
                let border = u32::from(self.add_horizontal_border_for_root(root, cell, pane_status));
                (geometry.sy, MIN_PANE_SIZE + border)
            };
            return available.saturating_sub(minimum);
        }
        if self.kind(cell) == kind {
            return self
                .children(cell)
                .iter()
                .map(|&child| self.resize_check(child, kind, root, pane_status, horizontal_minimum))
                .sum();
        }
        let mut minimum = u32::MAX;
        for &child in self.children(cell) {
            if self.is_tiled(child) || self.has_tiled_child(child) {
                minimum = minimum.min(self.resize_check(child, kind, root, pane_status, horizontal_minimum));
            }
        }
        minimum
    }
    /// Applies an axis delta to this cell, then distributes it recursively through tiled descendants.
    ///
    /// Port of `layout_resize_adjust()`; the caller bounds the delta to available space. Same-axis
    /// children receive one cell per pass in stored order; cross-axis children receive the full delta.
    /// Only tree dimensions change, not offsets, pane endpoints or notifications.
    fn resize_adjust(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        mut change: i32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        // User resize deltas may cross zero before the existing bounds check rejects them.
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.set_width(
                cell,
                self.geometry(cell)
                    .sx
                    .wrapping_add_signed(change),
            );
        } else {
            self.set_height(
                cell,
                self.geometry(cell)
                    .sy
                    .wrapping_add_signed(change),
            );
        }
        if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        if self.kind(cell) != kind {
            for index in 0..self.child_count(cell) {
                let child = self.children(cell)[index];
                if self.is_tiled(child) || self.has_tiled_child(child) {
                    self.resize_adjust(child, kind, change, root, pane_status, horizontal_minimum);
                }
            }
            return;
        }
        if !self.has_tiled_child(cell) {
            return;
        }
        while change != 0 {
            let mut changed = false;
            for index in 0..self.child_count(cell) {
                if change == 0 {
                    break;
                }
                let child = self.children(cell)[index];
                if !self.is_tiled(child) && !self.has_tiled_child(child) {
                    continue;
                }
                if change > 0 {
                    self.resize_adjust(child, kind, 1, root, pane_status, horizontal_minimum);
                    change -= 1;
                    changed = true;
                } else if self.resize_check(child, kind, root, pane_status, horizontal_minimum) > 0 {
                    self.resize_adjust(child, kind, -1, root, pane_status, horizontal_minimum);
                    change += 1;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    /// Converts an absolute axis span into a recursive dimension adjustment without fixing offsets.
    ///
    /// Port of `layout_resize_set_size()`; uses the unsigned custom-layout delta and captured minima.
    fn resize_set_size(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: u32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        let current = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.geometry(cell)
                .sx
        } else {
            self.geometry(cell)
                .sy
        };
        // Custom %u layouts may contain arbitrary dimensions before validation.
        self.resize_adjust(cell, kind, size.wrapping_sub(current) as i32, root, pane_status, horizontal_minimum);
    }
    /// Calculates one proportional axis span against the unchanged previous span and remaining budget.
    ///
    /// Port of `layout_new_pane_size()`: the last child takes the entire remainder; earlier children
    /// are rounded down, limited by remaining minima and clamped to `MIN_PANE_SIZE`. The previous
    /// span must be nonzero when a proportion is needed. Does not mutate geometry.
    fn new_pane_size(
        &self,
        previous: u32,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: u32,
        remaining: RemainingSpan,
        rules: LayoutResizeRules,
    ) -> u32 {
        if remaining.cells == 1 {
            return remaining.size;
        }
        let available = self.resize_check(cell, kind, rules.root, rules.pane_status, rules.horizontal_minimum);
        let mut minimum = (MIN_PANE_SIZE + 1) * (remaining.cells - 1);
        let geometry = self.geometry(cell);
        let current = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx
        } else {
            geometry.sy
        };
        // A %u custom layout can give a child more free space than its parent size.
        minimum = minimum.max(current.wrapping_sub(available));
        let mut new_size = current * size / previous;
        // Resizing nested cells may leave less room than their existing minimum.
        new_size = new_size.min(
            remaining
                .size
                .wrapping_sub(minimum),
        );
        new_size.max(MIN_PANE_SIZE)
    }
    /// Checks the requested axis span recursively without changing geometry.
    ///
    /// Port of `layout_set_size_check()`: same-axis splits budget every child, including floating
    /// leaves; cross-axis splits recurse only into nodes. Returns false at the first insufficient
    /// span. The cell and optional status root must belong to this arena.
    fn size_can_fit(
        &self,
        cell: LayoutNodeKey,
        axis: LayoutCellKind,
        size: i32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return size >= MIN_PANE_SIZE as i32;
        }
        if self.kind(cell) == axis {
            return self.children_can_fit(
                cell,
                axis,
                size as u32,
                LayoutResizeRules {
                    root,
                    pane_status,
                    horizontal_minimum,
                },
            );
        }
        for &child in self.children(cell) {
            if self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE
                && !self.size_can_fit(child, axis, size, root, pane_status, horizontal_minimum)
            {
                return false;
            }
        }
        true
    }

    /// Checks a same-axis split's proportional child spans in their stored order.
    ///
    /// Budget stage of `layout_set_size_check()`: every child consumes its span and, except for the
    /// last child, a separator before recursive validation. Unlike resize, this does not filter
    /// floating children. Requires a split node with initialized geometry.
    fn children_can_fit(
        &self,
        cell: LayoutNodeKey,
        axis: LayoutCellKind,
        requested_span: u32,
        rules: LayoutResizeRules,
    ) -> bool {
        let child_count = self.child_count(cell) as u32;
        if requested_span < child_count * 2 - 1 {
            return false;
        }
        let previous_span = if axis == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.geometry(cell)
                .sx
        } else {
            self.geometry(cell)
                .sy
        };
        let mut remaining_span = requested_span;
        for (index, &child) in self
            .children(cell)
            .iter()
            .enumerate()
        {
            let children_left = child_count - index as u32;
            let child_span = self.new_pane_size(
                previous_span,
                child,
                axis,
                requested_span,
                RemainingSpan {
                    cells: children_left,
                    size: remaining_span,
                },
                rules,
            );
            // A %u custom layout can make the proportional cell size wrap here.
            let consumed_span = if children_left == 1 {
                child_span
            } else {
                child_span.wrapping_add(1)
            };
            if consumed_span > remaining_span {
                return false;
            }
            remaining_span -= consumed_span;
            if !self.size_can_fit(
                child,
                axis,
                child_span as i32,
                rules.root,
                rules.pane_status,
                rules.horizontal_minimum,
            ) {
                return false;
            }
        }
        true
    }

    /// Counts tiled children and their occupied axis span, including intervening separators.
    ///
    /// First pass of `layout_resize_child_cells()`: floating-only subtrees do not contribute to
    /// either the count or the span. The caller uses this unchanged total for each proportion.
    fn tiled_children_span(&self, cell: LayoutNodeKey, axis: LayoutCellKind) -> (u32, u32) {
        let mut tiled_count = 0;
        let mut previous_span = 0;
        for &child in self.children(cell) {
            if !self.is_tiled(child) && !self.has_tiled_child(child) {
                continue;
            }
            tiled_count += 1;
            let geometry = self.geometry(child);
            previous_span += if axis == LayoutCellKind::LAYOUT_LEFTRIGHT {
                geometry.sx
            } else {
                geometry.sy
            };
        }
        if tiled_count > 0 {
            previous_span += tiled_count - 1;
        }
        (tiled_count, previous_span)
    }

    /// Fits tiled descendants proportionally into this node's current geometry, in child order.
    ///
    /// Port of `layout_resize_child_cells()`: counts tiled children before any mutation, preserves
    /// floating-only geometry, and recurses after each child's dimensions and cross-axis offset are
    /// committed. Does not fix split-axis offsets or pane endpoints. Requires initialized geometry.
    fn resize_children(
        &mut self,
        cell: LayoutNodeKey,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        let axis = self.kind(cell);
        let (tiled_count, previous_span) = self.tiled_children_span(cell, axis);
        let mut remaining_span = if axis == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.geometry(cell)
                .sx
        } else {
            self.geometry(cell)
                .sy
        };
        let rules = LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        };
        let mut tiled_index = 0;
        for index in 0..self.child_count(cell) {
            let child = self.children(cell)[index];
            if !self.is_tiled(child) && !self.has_tiled_child(child) {
                continue;
            }
            let parent_geometry = self.geometry(cell);
            let parent_span = if axis == LayoutCellKind::LAYOUT_LEFTRIGHT {
                parent_geometry.sx
            } else {
                parent_geometry.sy
            };
            let remaining = RemainingSpan {
                cells: tiled_count - tiled_index,
                size: remaining_span,
            };
            let child_span = self.new_pane_size(previous_span, child, axis, parent_span, remaining, rules);
            if axis == LayoutCellKind::LAYOUT_TOPBOTTOM {
                self.set_width(child, parent_geometry.sx);
                self.set_xoff(child, parent_geometry.xoff);
                self.set_height(child, child_span);
            } else {
                self.set_width(child, child_span);
                self.set_height(child, parent_geometry.sy);
                self.set_yoff(child, parent_geometry.yoff);
            }
            // Custom %u layouts can make a child larger than the remaining span.
            remaining_span = remaining_span.wrapping_sub(child_span.wrapping_add(1));
            self.resize_children(child, root, pane_status, horizontal_minimum);
            tiled_index += 1;
        }
    }
    /// Calculates first/second child spans and the original axis span without changing geometry.
    ///
    /// Port of `layout_split_sizes()`; a negative hint requests halves, and `before` assigns an
    /// explicit hint to the first child. The caller must have checked space for two minimum panes.
    fn split_sizes(
        &self,
        cell: LayoutNodeKey,
        size: i32,
        before: bool,
        kind: LayoutCellKind,
    ) -> (u32, u32, u32) {
        let geometry = self.geometry(cell);
        let saved_size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx
        } else {
            geometry.sy
        };
        let mut second = if size < 0 {
            saved_size.div_ceil(2) - 1
        } else if before {
            // An oversized split-window -b -l wraps before the clamp below.
            saved_size
                .wrapping_sub(size as u32)
                .wrapping_sub(1)
        } else {
            size as u32
        };
        second = second.clamp(MIN_PANE_SIZE, saved_size - 2);
        (saved_size - 1 - second, second, saved_size)
    }
    /// Converts a cell to a pane leaf, clearing child entries but not freeing their storage.
    ///
    /// Tree portion of `layout_make_leaf()`; the caller maintains the pane's reverse cell binding.
    fn make_leaf(&mut self, cell: LayoutNodeKey, pane: PaneKey) {
        self.set_kind(cell, LayoutCellKind::LAYOUT_WINDOWPANE);
        self.clear_children(cell);
        self.set_pane(cell, Some(pane));
    }
    /// Converts a cell to a split node, clearing child entries and returning any previous pane binding.
    ///
    /// Port of `layout_make_node()`; a leaf kind is an internal contract violation. The caller handles
    /// old children and the returned pane's reverse binding; this method does not free either.
    fn make_node(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) -> Option<PaneKey> {
        if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
            fatalx!("bad layout type")
        }
        self.set_kind(cell, kind);
        self.clear_children(cell);
        let pane = self.pane_key(cell);
        self.set_pane(cell, None);
        pane
    }
    /// Removes descendants before this cell, collecting pane bindings for cleanup outside the arena.
    ///
    /// Port of `layout_free_cell()`; `only_nodes` retains leaves and skips their pane bindings.
    /// The caller handles retained leaves and pane registry cleanup. Removed keys must not be reused.
    fn remove_subtree(&mut self, cell: LayoutNodeKey, only_nodes: bool, detached_panes: &mut Vec<PaneKey>) {
        if only_nodes && self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        if self.kind(cell) != LayoutCellKind::LAYOUT_WINDOWPANE {
            let children = self
                .children(cell)
                .to_vec();
            for child in children {
                if !only_nodes || self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE {
                    self.detach(child);
                    self.remove_subtree(child, only_nodes, detached_panes);
                }
            }
        } else if let Some(pane) = self.pane_key(cell) {
            detached_panes.push(pane);
        }
        self.remove(cell);
    }
}

#[cfg(test)]
mod tests {
    mod layout_nodes {
        use super::super::{LayoutCellKind, LayoutNodeKey, LayoutNodes, MIN_PANE_SIZE, PaneStatus};

        fn geometry_snapshot(cells: &LayoutNodes, cell: LayoutNodeKey) -> (u32, u32, i32, i32) {
            let geometry = cells.geometry(cell);
            (geometry.sx, geometry.sy, geometry.xoff, geometry.yoff)
        }

        /// Three ordered leaves with a ten-cell cross span and one separator between neighbours.
        fn partition(kind: LayoutCellKind, spans: [u32; 3]) -> (LayoutNodes, LayoutNodeKey, [LayoutNodeKey; 3]) {
            let mut cells = LayoutNodes::default();
            let root = cells.create(None);
            cells.set_kind(root, kind);
            let size = spans
                .iter()
                .sum::<u32>()
                + 2;
            let (width, height) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                (size, 10)
            } else {
                (10, size)
            };
            cells.set_size(root, width, height, 0, 0);
            let leaves = spans.map(|span| {
                let leaf = cells.create(Some(root));
                let (width, height) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    (span, 10)
                } else {
                    (10, span)
                };
                cells.set_size(leaf, width, height, 0, 0);
                cells.append(root, leaf);
                leaf
            });
            (cells, root, leaves)
        }

        #[test]
        fn proportional_rounding_leaves_the_remainder_to_the_last_child() {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                for reorder in [false, true] {
                    let (mut cells, root, [first, second, last]) = partition(kind, [3, 3, 3]);
                    if reorder {
                        cells.detach(last);
                        cells.prepend(root, last);
                    }
                    if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                        cells.set_width(root, 14);
                    } else {
                        cells.set_height(root, 14);
                    }
                    cells.resize_children(root, Some(root), PaneStatus::Off, MIN_PANE_SIZE);
                    cells.fix_offsets(root);
                    let order = if reorder {
                        [last, first, second]
                    } else {
                        [first, second, last]
                    };
                    assert_eq!(cells.children(root), order);
                    let expected = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                        [(3, 10, 0, 0), (3, 10, 4, 0), (6, 10, 8, 0)]
                    } else {
                        [(10, 3, 0, 0), (10, 3, 0, 4), (10, 6, 0, 8)]
                    };
                    assert_eq!(order.map(|cell| geometry_snapshot(&cells, cell)), expected);
                }
            }
        }

        #[test]
        fn shrinking_reserves_minimum_spans_and_separators_for_remaining_children() {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                for (size, first_span) in [(5, 1), (7, 3)] {
                    let (mut cells, root, leaves) = partition(kind, [8, 1, 1]);
                    assert!(!cells.size_can_fit(root, kind, 4, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                    assert!(cells.size_can_fit(root, kind, size, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                    if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                        cells.set_width(root, size as u32);
                    } else {
                        cells.set_height(root, size as u32);
                    }
                    cells.resize_children(root, Some(root), PaneStatus::Off, MIN_PANE_SIZE);
                    cells.fix_offsets(root);
                    let expected = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                        [
                            (first_span, 10, 0, 0),
                            (1, 10, first_span as i32 + 1, 0),
                            (1, 10, first_span as i32 + 3, 0),
                        ]
                    } else {
                        [
                            (10, first_span, 0, 0),
                            (10, 1, 0, first_span as i32 + 1),
                            (10, 1, 0, first_span as i32 + 3),
                        ]
                    };
                    assert_eq!(leaves.map(|cell| geometry_snapshot(&cells, cell)), expected);
                }
            }
        }

        #[test]
        fn fitting_counts_floating_children_but_resizing_preserves_their_geometry() {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                let (mut cells, root, [first, floating, last]) = partition(kind, [3, 3, 3]);
                cells.set_floating(floating, true);
                cells.set_xoff(floating, 17);
                cells.set_yoff(floating, 19);
                let untouched = geometry_snapshot(&cells, floating);
                assert!(!cells.size_can_fit(root, kind, 3, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                assert!(cells.size_can_fit(root, kind, 5, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    cells.set_width(root, 3);
                } else {
                    cells.set_height(root, 3);
                }
                cells.resize_children(root, Some(root), PaneStatus::Off, MIN_PANE_SIZE);
                cells.fix_offsets(root);
                let expected = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    [(1, 10, 0, 0), (1, 10, 2, 0)]
                } else {
                    [(10, 1, 0, 0), (10, 1, 0, 2)]
                };
                assert_eq!([first, last].map(|cell| geometry_snapshot(&cells, cell)), expected);
                assert_eq!(geometry_snapshot(&cells, floating), untouched);
                assert_eq!(cells.children(root), [first, floating, last]);
            }
        }

        #[test]
        fn fitting_a_cross_axis_split_checks_nested_partitions_without_mutation() {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                let (mut cells, nested, leaves) = partition(kind, [3, 3, 3]);
                let root = cells.create(None);
                let cross_kind = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    LayoutCellKind::LAYOUT_TOPBOTTOM
                } else {
                    LayoutCellKind::LAYOUT_LEFTRIGHT
                };
                cells.set_kind(root, cross_kind);
                cells.set_size(root, 21, 21, 0, 0);
                cells.append(root, nested);
                let leaf = cells.create(Some(root));
                cells.set_size(leaf, 10, 10, 0, 0);
                cells.append(root, leaf);
                let original = leaves.map(|cell| geometry_snapshot(&cells, cell));
                assert!(!cells.size_can_fit(root, kind, 4, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                assert!(cells.size_can_fit(root, kind, 5, Some(root), PaneStatus::Off, MIN_PANE_SIZE));
                assert_eq!(leaves.map(|cell| geometry_snapshot(&cells, cell)), original);
                assert_eq!(cells.children(root), [nested, leaf]);
            }
        }

        mod removal {
            use super::{LayoutCellKind, LayoutNodes};

            /// Given a split with two leaves, when discarded, then all node storage is released.
            #[test]
            fn removing_a_split_releases_every_node() {
                // Given
                let mut cells = LayoutNodes::default();
                let root = cells.create(None);
                cells.set_kind(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
                for _ in 0..2 {
                    let leaf = cells.create(Some(root));
                    cells.append(root, leaf);
                }
                assert_eq!(
                    cells
                        .nodes
                        .keys()
                        .count(),
                    3
                );

                // When
                cells.remove_subtree(root, false, &mut Vec::new());

                // Then
                assert_eq!(
                    cells
                        .nodes
                        .keys()
                        .count(),
                    0,
                    "discard retained a node"
                );
            }
        }
    }

    use super::*;
    use crate::kernel::error::Message;
    use crate::mux::layout::test_support;
    use crate::mux::window::test_support::window_empty;

    /// Observable geometry fields for exact before/after comparisons without changing the value type.
    fn geometry_snapshot(tree: &LayoutTree, cell: LayoutNodeKey) -> (u32, u32, i32, i32) {
        let geometry = tree.geometry(cell);
        (geometry.sx, geometry.sy, geometry.xoff, geometry.yoff)
    }

    /// A two-leaf split with 40/39 axis spans and a 24-cell cross span.
    fn partition(kind: LayoutCellKind) -> (LayoutTree, LayoutNodeKey, [LayoutNodeKey; 2]) {
        let mut tree = LayoutTree::default();
        let root = tree.create(None);
        tree.make_node(root, kind);
        tree.set_partition_size(root, kind, 80, 24);
        let leaves = [40, 39].map(|span| {
            let cell = tree.create(Some(root));
            tree.set_partition_size(cell, kind, span, 24);
            tree.append(root, cell);
            cell
        });
        tree.fix_offsets(root);
        (tree, root, leaves)
    }

    #[test]
    fn existing_parent_reuses_axis_or_wraps_only_the_target() {
        for parent_kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                for before in [false, true] {
                    let (mut tree, parent, [leaf, untouched]) = partition(parent_kind);
                    let untouched_geometry = geometry_snapshot(&tree, untouched);
                    let mut root = Some(parent);
                    let new_leaf = tree
                        .split_pane(
                            &mut root,
                            leaf,
                            LayoutSplit::new(kind, 5, false, before),
                            resize_rules(parent),
                        )
                        .unwrap();
                    let host = tree
                        .parent(leaf)
                        .unwrap();
                    let ordered = if before { [new_leaf, leaf] } else { [leaf, new_leaf] };
                    assert_eq!(root, Some(parent));
                    assert!(tree.kind(host) == kind);
                    if parent_kind == kind {
                        assert_eq!(host, parent);
                        assert_eq!(tree.children(parent), [ordered[0], ordered[1], untouched]);
                    } else {
                        assert_ne!(host, parent);
                        assert_eq!(tree.parent(host), Some(parent));
                        assert_eq!(tree.children(parent), [host, untouched]);
                        assert_eq!(tree.children(host), ordered);
                    }
                    let original_span = if parent_kind == kind { 40 } else { 24 };
                    let first_span = if before { 5 } else { original_span - 6 };
                    let second_span = original_span - first_span - 1;
                    let first = tree.geometry(ordered[0]);
                    let second = tree.geometry(ordered[1]);
                    if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                        assert_eq!(
                            (first.sx, first.xoff, second.sx, second.xoff),
                            (first_span, 0, second_span, first_span as i32 + 1)
                        );
                    } else {
                        assert_eq!(
                            (first.sy, first.yoff, second.sy, second.yoff),
                            (first_span, 0, second_span, first_span as i32 + 1)
                        );
                    }
                    assert_eq!(geometry_snapshot(&tree, untouched), untouched_geometry);
                }
            }
        }
    }

    #[test]
    fn full_size_same_axis_restores_root_before_inserting_at_either_end() {
        for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
            for before in [false, true] {
                let (mut tree, parent, [first, second]) = partition(kind);
                let original = geometry_snapshot(&tree, parent);
                let mut root = Some(parent);
                let new_leaf = tree
                    .split_pane(&mut root, parent, LayoutSplit::new(kind, 5, true, before), resize_rules(parent))
                    .unwrap();
                assert_eq!(root, Some(parent));
                assert_eq!(geometry_snapshot(&tree, parent), original);
                assert_eq!(tree.parent(new_leaf), Some(parent));
                let expected_order = if before {
                    [new_leaf, first, second]
                } else {
                    [first, second, new_leaf]
                };
                assert_eq!(tree.children(parent), expected_order);
                let start = if before { 6 } else { 0 };
                let new_offset = if before { 0 } else { 75 };
                let first_geometry = tree.geometry(first);
                let second_geometry = tree.geometry(second);
                let new_geometry = tree.geometry(new_leaf);
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    assert_eq!((first_geometry.sx, first_geometry.xoff), (37, start));
                    assert_eq!((second_geometry.sx, second_geometry.xoff), (36, start + 38));
                    assert_eq!((new_geometry.sx, new_geometry.xoff, new_geometry.sy), (5, new_offset, 24));
                } else {
                    assert_eq!((first_geometry.sy, first_geometry.yoff), (37, start));
                    assert_eq!((second_geometry.sy, second_geometry.yoff), (36, start + 38));
                    assert_eq!((new_geometry.sy, new_geometry.yoff, new_geometry.sx), (5, new_offset, 24));
                }
            }
        }
    }

    #[test]
    fn full_size_rejection_keeps_root_children_and_geometry() {
        for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
            let (mut tree, parent, leaves) = partition(kind);
            let original = [parent, leaves[0], leaves[1]].map(|cell| geometry_snapshot(&tree, cell));
            let mut root = Some(parent);
            assert!(
                tree.split_pane(
                    &mut root,
                    parent,
                    LayoutSplit::new(kind, 78, true, false),
                    resize_rules(parent),
                )
                .is_none()
            );
            assert_eq!(root, Some(parent));
            assert_eq!(tree.children(parent), leaves);
            assert_eq!([parent, leaves[0], leaves[1]].map(|cell| geometry_snapshot(&tree, cell)), original);
            for leaf in leaves {
                assert_eq!(tree.parent(leaf), Some(parent));
            }
        }
    }

    #[test]
    fn splitting_and_closing_restore_the_single_leaf() {
        let mut tree = LayoutTree::default();
        let leaf = tree.create(None);
        tree.set_size(leaf, 80, 24, 0, 0);
        let mut root = Some(leaf);
        let new_leaf = tree
            .split_pane(
                &mut root,
                leaf,
                LayoutSplit::new(LayoutCellKind::LAYOUT_LEFTRIGHT, -1, false, false),
                resize_rules(leaf),
            )
            .unwrap();
        let parent = root.unwrap();
        let first = tree.geometry(leaf);
        let second = tree.geometry(new_leaf);
        assert_eq!((first.sx, first.xoff, second.sx, second.xoff), (40, 0, 39, 41));
        assert!(tree.size_can_fit(parent, LayoutCellKind::LAYOUT_LEFTRIGHT, 3, root, PaneStatus::Off, 1));
        assert!(!tree.size_can_fit(parent, LayoutCellKind::LAYOUT_LEFTRIGHT, 2, root, PaneStatus::Off, 1));

        tree.destroy_cell(new_leaf, &mut root, resize_rules(parent));
        assert_eq!(root, Some(leaf));
        assert_eq!(tree.parent(leaf), None);
        let geometry = tree.geometry(leaf);
        assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (80, 24, 0, 0));
    }

    mod splitting {
        use super::{LayoutCellKind, LayoutSplit, LayoutTree, resize_rules};

        /// Given one leaf, when a sized pane is split before it, then the new pane leads on either axis.
        #[test]
        fn explicit_before_size_preserves_axis_and_order() {
            for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
                // Given
                let mut tree = LayoutTree::default();
                let leaf = tree.create(None);
                tree.set_size(leaf, 80, 24, 0, 0);
                let mut root = Some(leaf);

                // When
                let new_leaf = tree
                    .split_pane(&mut root, leaf, LayoutSplit::new(kind, 5, false, true), resize_rules(leaf))
                    .expect("split fits the original leaf");

                // Then
                assert_eq!(tree.first_child(root.unwrap()), Some(new_leaf));
                let new_geometry = tree.geometry(new_leaf);
                let old_geometry = tree.geometry(leaf);
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    assert_eq!(
                        (new_geometry.sx, new_geometry.xoff, old_geometry.sx, old_geometry.xoff),
                        (5, 0, 74, 6)
                    );
                } else {
                    assert_eq!(
                        (new_geometry.sy, new_geometry.yoff, old_geometry.sy, old_geometry.yoff),
                        (5, 0, 18, 6)
                    );
                }
            }
        }
    }

    #[test]
    fn floating_cascade_resets_without_visible_floats_and_wraps_at_the_outer_border() {
        use crate::command::args::CommandLayoutArguments;
        use crate::kernel::queue_item::QueueItemId;
        use crate::language::Args;

        let core = crate::app::core::test_support::test_core();
        let (window, left, _) = test_support::split_window(&core, 80, 24);
        let mux = core.mux_borrow();
        let item = QueueItemId::from_raw(std::num::NonZeroU64::new(1).unwrap());
        let unset = LayoutGeometry {
            sx: 20,
            sy: 6,
            xoff: i32::MAX,
            yoff: i32::MAX,
        };
        for (floating, lines, last, expected) in [
            (false, PaneBorderLines::PANE_LINES_SINGLE, (40, 10), (4, 2)),
            (true, PaneBorderLines::PANE_LINES_SINGLE, (40, 10), (44, 12)),
            (true, PaneBorderLines::PANE_LINES_SINGLE, (56, 16), (4, 2)),
            (true, PaneBorderLines::PANE_LINES_NONE, (56, 16), (60, 18)),
            (true, PaneBorderLines::PANE_LINES_NONE, (57, 17), (4, 2)),
        ] {
            mux.with_registry_mut(|registry| {
                let cell = registry
                    .pane(left)
                    .unwrap()
                    .layout_cell()
                    .unwrap();
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window
                    .layout_mut()
                    .set_floating(cell, floating);
                window.note_split_offset(LayoutCellKind::LAYOUT_LEFTRIGHT, last.0);
                window.note_split_offset(LayoutCellKind::LAYOUT_TOPBOTTOM, last.1);
            });
            let arguments = Args::default();
            let arguments = CommandLayoutArguments::new(&arguments, core.command_borrow(), item);
            let geometry = layout_floating_args_parse(mux, &arguments, lines, window, unset).unwrap();
            assert_eq!((geometry.xoff, geometry.yoff), expected);
            mux.with_registry(|registry| {
                let last = registry
                    .window(window)
                    .unwrap()
                    .last_new_pane();
                assert_eq!((last.x, last.y), (expected.0 as u32, expected.1 as u32));
            });
        }
    }

    mod floating_split {
        use super::*;

        /// Given an interior floating cell, when split in either direction, then before and full-size keep geometry.
        #[test]
        fn placement_flags_preserve_floating_split_geometry() {
            // Given
            for (flags, expected) in [
                (SpawnFlags::HORIZONTAL, (10, 4, 42, 10)),
                (SpawnFlags::HORIZONTAL | SpawnFlags::BEFORE, (10, 4, 18, 10)),
                (SpawnFlags::empty(), (10, 4, 30, 16)),
                (SpawnFlags::BEFORE, (10, 4, 30, 4)),
                (SpawnFlags::HORIZONTAL | SpawnFlags::FULLSIZE, (34, 20, 42, 2)),
                (SpawnFlags::HORIZONTAL | SpawnFlags::FULLSIZE | SpawnFlags::BEFORE, (24, 20, 4, 2)),
                (SpawnFlags::FULLSIZE, (72, 6, 4, 16)),
                (SpawnFlags::FULLSIZE | SpawnFlags::BEFORE, (72, 6, 4, 2)),
            ] {
                let mut window = window_empty();
                window.set_size(Size {
                    width: 80,
                    height: 24,
                });
                let cell = window
                    .layout_mut()
                    .create(None);
                window
                    .layout_mut()
                    .set_size(cell, 10, 4, 30, 10);

                // When
                let geometry =
                    layout_split_floating_cell(&mut window, cell, PaneBorderLines::PANE_LINES_SINGLE, flags)
                        .unwrap();

                // Then
                assert_eq!(
                    (geometry.sx, geometry.sy, geometry.xoff, geometry.yoff),
                    expected,
                    "flags {flags:?}"
                );
                let old = window
                    .layout()
                    .geometry(cell);
                assert_eq!((old.sx, old.sy, old.xoff, old.yoff), (10, 4, 30, 10));
            }
        }
    }

    mod tiles {
        use super::*;

        /// Given a window-created layout, when its leaves are queried, then each leaf retains its pane identity.
        #[test]
        fn window_layout_retains_its_leaf_bindings() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (window_key, left, right) = test_support::split_window(&core, 81, 24);

            // When / Then
            core.mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .window(window_key)
                        .unwrap();
                    let tree = window.layout();
                    assert_eq!(window.option_owner(), crate::config::options::OptionOwner::Window(window_key));
                    for pane in [left, right] {
                        let cell = registry
                            .pane(pane)
                            .unwrap()
                            .layout_cell()
                            .unwrap();
                        assert_eq!(tree.pane_key(cell), Some(pane));
                    }
                });
        }

        /// Given a horizontal split, when its panes are inspected, then identity, geometry and both orders agree.
        #[test]
        fn split_fixture_keeps_pane_identity_geometry_and_membership() {
            // Given / When
            let core = crate::app::core::test_support::test_core();
            let (window_key, left, right) = test_support::split_window(&core, 81, 24);

            // Then
            core.mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .window(window_key)
                        .unwrap();
                    assert_eq!(window.panes(), [left, right], "pane index order");
                    assert_eq!(window.z_order(), [left, right], "pane stacking order");
                    assert_eq!(window.active_key(), Some(left), "active pane");
                    for (key, id, x) in [(left, 3, 0), (right, 7, 41)] {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(
                            pane.id()
                                .get(),
                            id,
                            "pane ID"
                        );
                        assert_eq!(pane.window_key(), Some(window_key), "parent window");
                        assert_eq!(
                            pane.size(),
                            Size {
                                width: 40,
                                height: 24
                            },
                            "pane size"
                        );
                        assert_eq!(
                            pane.position(),
                            Point {
                                x,
                                y: 0
                            },
                            "pane position"
                        );
                        assert_eq!(pane.model_key(), key, "pane registry identity");
                    }
                });
        }

        /// Given two tiled panes, when one is floated and retiled, then the split fills its original extent.
        #[test]
        fn remove_then_insert_keeps_the_split() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let (window, left, right) = test_support::split_window(&core, 81, 24);
            let (left, right) = mux.with_registry(|registry| {
                (
                    registry
                        .pane(left)
                        .unwrap()
                        .layout_cell()
                        .unwrap(),
                    registry
                        .pane(right)
                        .unwrap()
                        .layout_cell()
                        .unwrap(),
                )
            });

            // When
            layout_remove_tile(mux, window, right);

            // Then
            mux.with_registry_mut(|registry| {
                let tree = registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut();
                let left = tree.geometry(left);
                let removed = tree.geometry(right);
                assert_eq!((left.sx, left.sy), (81, 24));
                assert_eq!((removed.sx, removed.sy), (0, 0));
                tree.set_floating(right, true);
            });

            // When / Then
            assert!(layout_insert_tile(mux, window, right));
            mux.with_registry(|registry| {
                let tree = registry
                    .window(window)
                    .unwrap()
                    .layout();
                let left = tree.geometry(left);
                let right = tree.geometry(right);
                assert_eq!(left.sx + right.sx + 1, 81);
                assert_eq!((left.sy, right.sy), (24, 24));
            });
        }
    }

    pub(super) fn resize_rules(root: LayoutNodeKey) -> LayoutResizeRules {
        LayoutResizeRules {
            root: Some(root),
            pane_status: PaneStatus::Off,
            horizontal_minimum: 1,
        }
    }

    #[test]
    fn pane_geometry_accounts_for_status_scrollbar_minimum_and_floating_cells() {
        let mut tree = LayoutTree::default();
        let cell = tree.create(None);
        tree.set_size(cell, 10, 3, 2, 4);
        let style = PaneLayoutStyle {
            status: PaneStatus::Top,
            scrollbar: Some((12, 1)),
            scrollbar_left: true,
        };
        let geometry = tree.pane_geometry(cell, Some(cell), style);
        assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (1, 2, 11, 5));
        let style = PaneLayoutStyle {
            status: PaneStatus::Bottom,
            scrollbar: Some((2, 1)),
            scrollbar_left: true,
        };
        let geometry = tree.pane_geometry(cell, Some(cell), style);
        assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (7, 2, 5, 4));
        tree.set_floating(cell, true);
        let geometry = tree.pane_geometry(cell, Some(cell), style);
        assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (7, 3, 5, 4));
    }

    #[test]
    fn spreading_keeps_rounding_order_and_floating_geometry() {
        let mut tree = LayoutTree::default();
        let root = tree.create(None);
        tree.make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
        tree.set_size(root, 100, 20, 0, 0);
        let mut leaves = Vec::new();
        for width in [10, 5, 20, 30] {
            let cell = tree.create(Some(root));
            tree.set_size(cell, width, 20, -5, 7);
            tree.append(root, cell);
            leaves.push(cell);
        }
        tree.set_floating(leaves[1], true);

        assert!(tree.spread_cell(root, resize_rules(root)));
        tree.fix_offsets(root);
        for (cell, width, offset) in [(leaves[0], 33, 0), (leaves[2], 33, 34), (leaves[3], 32, 68)] {
            let geometry = tree.geometry(cell);
            assert_eq!((geometry.sx, geometry.xoff, geometry.yoff), (width, offset, 0));
        }
        let floating = tree.geometry(leaves[1]);
        assert_eq!((floating.sx, floating.xoff, floating.yoff), (5, -5, 7));
        assert!(!tree.spread_cell(root, resize_rules(root)));
    }

    #[test]
    fn missing_layout_root_does_not_add_a_horizontal_border() {
        let mut tree = LayoutTree::default();
        let cell = tree.create(None);

        assert!(!tree.add_horizontal_border_for_root(None, cell, PaneStatus::Top));
    }

    #[test]
    fn fixing_panes_in_an_empty_window_is_a_noop() {
        let core = crate::app::core::test_support::test_core();
        let key = core
            .mux_borrow()
            .with_registry_mut(|registry| registry.insert_window(Box::new(window_empty())));
        crate::server::layout_fix::fix_panes(core.server_borrow(), key, None);
    }

    #[test]
    fn fixing_panes_redraws_scrollbars_only_when_geometry_changes() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let (window, left, right) = test_support::split_window(&core, 81, 24);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
        });
        crate::server::layout_fix::fix_panes(core.server_borrow(), window, None);
        mux.with_registry_mut(|registry| {
            for key in [left, right] {
                mux.screens()
                    .remove_flags(key, crate::emulator::pane_screens::ScreenFlags::REDRAWSCROLLBAR);
            }
            let cell = registry
                .pane(right)
                .unwrap()
                .layout_cell()
                .unwrap();
            let layout = registry
                .window_mut(window)
                .unwrap()
                .layout_mut();
            let x = layout
                .geometry(cell)
                .xoff;
            layout.set_xoff(cell, x + 1);
        });
        crate::server::layout_fix::fix_panes(core.server_borrow(), window, None);
        use crate::emulator::pane_screens::ScreenFlags;
        assert!(
            !mux.screens()
                .flags(left)
                .contains(ScreenFlags::REDRAWSCROLLBAR)
        );
        assert!(
            mux.screens()
                .flags(right)
                .contains(ScreenFlags::REDRAWSCROLLBAR)
        );
    }

    mod floating_resize {
        use super::*;

        /// A registered pane with one layout leaf and no process or terminal endpoint.
        fn pane_leaf(core: &crate::app::core::CoreState, floating: bool) -> PaneKey {
            let window_key = test_support::pane_window(
                core,
                Size {
                    width: 10,
                    height: 5,
                },
            );
            let pane_key = crate::server::pane_create::add_pane(
                core.server_borrow(),
                window_key,
                None,
                0,
                SpawnFlags::empty(),
            );
            let cell = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window_key)
                        .unwrap();
                    let cell = window
                        .layout_mut()
                        .create(None);
                    window
                        .layout_mut()
                        .set_size(cell, 10, 5, 4, 3);
                    window
                        .layout_mut()
                        .set_floating(cell, floating);
                    window.set_layout_root(Some(cell));
                    cell
                });
            crate::server::layout_fix::assign_pane(core.server_borrow(), window_key, cell, pane_key, false);
            pane_key
        }

        /// Given a floating pane, when resized from the opposite edge, then only that edge moves and errors
        /// leave its geometry intact.
        #[test]
        fn rejected_delta_keeps_geometry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let key = pane_leaf(&core, true);
            // When
            layout_resize_floating_pane(mux, key, LayoutCellKind::LAYOUT_LEFTRIGHT, 3, true).unwrap();
            let error =
                layout_resize_floating_pane(mux, key, LayoutCellKind::LAYOUT_TOPBOTTOM, -5, false).unwrap_err();
            assert_eq!(error.message(), b"change is too big or too small");
            // Then
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                let window = registry
                    .window(
                        pane.window_key()
                            .unwrap(),
                    )
                    .unwrap();
                let geometry = window
                    .layout()
                    .geometry(
                        pane.layout_cell()
                            .unwrap(),
                    );
                assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (13, 5, 1, 3));
            });
        }

        /// Given a tiled pane, when either floating resize entry is called, then the exact rejection is preserved.
        #[test]
        fn tiled_panes_refused() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = pane_leaf(&core, false);
            // When / Then
            let error =
                layout_resize_floating_pane_to(core.mux_borrow(), key, LayoutCellKind::LAYOUT_LEFTRIGHT, 20)
                    .unwrap_err();
            assert_eq!(error.message(), b"pane is not floating");
            let error =
                layout_resize_floating_pane(core.mux_borrow(), key, LayoutCellKind::LAYOUT_TOPBOTTOM, 0, false)
                    .unwrap_err();
            assert_eq!(error.message(), b"pane is not floating");
        }
    }

    #[test]
    fn resizing_a_rootless_candidate_cell_matches_pointer_layout_adjustment() {
        let mut window = window_empty();
        let cell = window
            .layout_mut()
            .create(None);
        window
            .layout_mut()
            .set_size(cell, 10, 5, 0, 0);

        window
            .layout_mut()
            .resize_adjust(cell, LayoutCellKind::LAYOUT_LEFTRIGHT, 2, None, PaneStatus::Off, MIN_PANE_SIZE);

        assert_eq!(
            window
                .layout()
                .geometry(cell)
                .sx,
            12
        );
    }

    mod distribution {
        use super::*;

        /// Three equal tiled leaves under a horizontal root.
        fn tied_leaves() -> (LayoutTree, LayoutNodeKey, Vec<LayoutNodeKey>) {
            let mut tree = LayoutTree::default();
            let root = tree.create(None);
            tree.make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
            tree.set_size(root, 32, 10, 0, 0);
            let mut cells = Vec::with_capacity(3);
            for _ in 0..3 {
                let cell = tree.create(Some(root));
                tree.set_size(cell, 10, 10, 0, 0);
                tree.append(root, cell);
                cells.push(cell);
            }
            (tree, root, cells)
        }

        /// Given equal leaves, when grown or shrunk by two columns, then distribution starts at the first child.
        #[test]
        fn resize_ties_follow_child_order() {
            for (change, expected) in [(2, [11, 11, 10]), (-2, [9, 9, 10])] {
                // Given
                let (mut tree, root, cells) = tied_leaves();
                let rules = resize_rules(root);
                // When
                tree.resize_adjust(
                    root,
                    LayoutCellKind::LAYOUT_LEFTRIGHT,
                    change,
                    rules.root,
                    rules.pane_status,
                    rules.horizontal_minimum,
                );
                // Then
                let actual: Vec<_> = cells
                    .iter()
                    .map(|&cell| {
                        tree.geometry(cell)
                            .sx
                    })
                    .collect();
                assert_eq!(actual, expected, "change {change}");
            }
        }
    }
}
