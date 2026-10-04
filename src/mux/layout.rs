use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::arguments::Args;
use crate::command::cmd_find::{FindFlags, FindState};
use crate::command::cmd_queue::QueueItemId;
use crate::events::{Notification, NotificationData};
use crate::geometry::{Point, Size};
use crate::mux::layout_nodes::LayoutNodes;
use crate::mux::model::{LayoutNodeKey, ModelRegistry, PaneKey, WindowKey};
use crate::mux::spawn::SpawnFlags;
pub use crate::mux::window::LayoutCellKind;
pub use crate::mux::window::LayoutGeometry;
pub use crate::mux::window::PaneBorderLines;
pub use crate::mux::window::Window;
use crate::mux::window::{
    MAX_PANE_SIZE, MIN_PANE_SIZE, PaneStatus, ScrollbarMode, ScrollbarPosition, window_pane_resize,
};
use crate::runtime::slots::GenerationalKey;
use std::{collections::BTreeMap, ptr};
/// Current and saved layouts share one window-owned arena.
#[derive(Default)]
pub struct LayoutTree {
    cells: LayoutNodes,
}

#[derive(Clone, Copy)]
pub(crate) struct LayoutResizeRules {
    pub(crate) root: Option<LayoutNodeKey>,
    pub(crate) pane_status: PaneStatus,
    pub(crate) horizontal_minimum: u32,
}

#[derive(Clone, Copy)]
struct PaneLayoutStyle {
    status: PaneStatus,
    scrollbar: Option<(i32, i32)>,
    scrollbar_left: bool,
}

struct LayoutSplit {
    kind: LayoutCellKind,
    size: i32,
    full_size: bool,
    before: bool,
}

impl LayoutTree {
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
    pub(super) fn remove_root(&mut self, root: Option<LayoutNodeKey>) -> Vec<PaneKey> {
        let mut detached_panes = Vec::new();
        if let Some(root) = root {
            self.remove_subtree(root, false, &mut detached_panes);
        }
        detached_panes
    }

    /// Clears detached panes after tree mutation, outside the registry borrow used by teardown.
    pub(crate) fn clear_pane_cells(core: &CoreState, detached_panes: &[PaneKey]) {
        core.with_registry_mut(|registry| {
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
    pub(crate) fn kind(&self, cell: LayoutNodeKey) -> LayoutCellKind {
        self.cells
            .kind(cell)
    }
    pub(crate) fn set_kind(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) {
        self.cells
            .set_kind(cell, kind);
    }
    pub(crate) fn is_floating(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_floating(cell)
    }
    pub(crate) fn set_floating(&mut self, cell: LayoutNodeKey, floating: bool) {
        self.cells
            .set_floating(cell, floating);
    }
    pub(crate) fn geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.cells
            .geometry(cell)
    }
    pub(crate) fn floating_geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.cells
            .floating_geometry(cell)
    }
    pub(crate) fn set_floating_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.cells
            .set_floating_geometry(cell, geometry);
    }
    pub(crate) fn pane_key(&self, cell: LayoutNodeKey) -> Option<PaneKey> {
        self.cells
            .pane_key(cell)
    }
    pub(crate) fn set_pane(&mut self, cell: LayoutNodeKey, pane: Option<PaneKey>) {
        self.cells
            .set_pane(cell, pane);
    }
    pub(crate) fn set_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.cells
            .set_geometry(cell, geometry);
    }
    pub(crate) fn set_size(&mut self, cell: LayoutNodeKey, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        self.cells
            .set_size(cell, sx, sy, xoff, yoff);
    }
    pub(crate) fn set_dimensions(&mut self, cell: LayoutNodeKey, width: u32, height: u32) {
        self.cells
            .set_dimensions(cell, width, height);
    }
    pub(crate) fn set_width(&mut self, cell: LayoutNodeKey, width: u32) {
        self.cells
            .set_width(cell, width);
    }
    pub(crate) fn set_height(&mut self, cell: LayoutNodeKey, height: u32) {
        self.cells
            .set_height(cell, height);
    }
    pub(crate) fn set_xoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.cells
            .set_xoff(cell, offset);
    }
    pub(crate) fn set_yoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.cells
            .set_yoff(cell, offset);
    }
    pub(crate) fn parent(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .parent(cell)
    }
    pub(crate) fn set_parent(&mut self, cell: LayoutNodeKey, parent: Option<LayoutNodeKey>) {
        self.cells
            .set_parent(cell, parent);
    }
    pub(crate) fn children(&self, cell: LayoutNodeKey) -> &[LayoutNodeKey] {
        self.cells
            .children(cell)
    }
    pub(crate) fn first_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .first_child(cell)
    }
    pub(crate) fn last_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .last_child(cell)
    }
    pub(crate) fn next(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .next(cell)
    }
    pub(crate) fn append(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .append(parent, child);
    }
    pub(crate) fn prepend(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .prepend(parent, child);
    }
    pub(crate) fn insert_before(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .insert_before(sibling, child);
    }
    pub(crate) fn insert_after(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        self.cells
            .insert_after(sibling, child);
    }
    pub(crate) fn replace(&mut self, old: LayoutNodeKey, replacement: LayoutNodeKey) {
        self.cells
            .replace(old, replacement);
    }
    pub(crate) fn detach(&mut self, cell: LayoutNodeKey) {
        self.cells
            .detach(cell);
    }
    pub(crate) fn remove(&mut self, cell: LayoutNodeKey) {
        self.cells
            .remove(cell);
    }
    pub(crate) fn is_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_tiled(cell)
    }
    pub(crate) fn has_tiled_child(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .has_tiled_child(cell)
    }
    pub(crate) fn first_tiled(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .first_tiled(cell)
    }
    pub(crate) fn is_last_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.cells
            .is_last_tiled(cell)
    }
    pub(crate) fn add_horizontal_border(
        &self,
        root: LayoutNodeKey,
        cell: LayoutNodeKey,
        status: PaneStatus,
    ) -> bool {
        self.cells
            .add_horizontal_border(root, cell, status)
    }
    fn add_horizontal_border_for_root(
        &self,
        root: Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        status: PaneStatus,
    ) -> bool {
        self.cells
            .add_horizontal_border_for_root(root, cell, status)
    }
    pub(crate) fn fix_offsets(&mut self, root: LayoutNodeKey) {
        self.cells
            .fix_offsets(root);
    }
    pub(crate) fn count_cells(&self, cell: LayoutNodeKey, with_floating: bool) -> u32 {
        self.cells
            .count_cells(cell, with_floating)
    }
    pub(crate) fn search_by_border(&self, cell: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
        self.cells
            .search_by_border(cell, x, y)
    }
    pub(crate) fn neighbour_in_direction(&self, cell: LayoutNodeKey, forward: bool) -> Option<LayoutNodeKey> {
        self.cells
            .neighbour_in_direction(cell, forward)
    }
    pub(crate) fn neighbour(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.cells
            .neighbour(cell)
    }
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
    pub(crate) fn make_leaf(&mut self, cell: LayoutNodeKey, pane: PaneKey) {
        self.cells
            .make_leaf(cell, pane);
    }
    pub(crate) fn make_node(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) -> Option<PaneKey> {
        self.cells
            .make_node(cell, kind)
    }
    pub(crate) fn remove_subtree(
        &mut self,
        cell: LayoutNodeKey,
        only_nodes: bool,
        detached_panes: &mut Vec<PaneKey>,
    ) {
        self.cells
            .remove_subtree(cell, only_nodes, detached_panes);
    }
}

/// A user resize delta may cross zero before the existing bounds check rejects it.
fn apply_size_change(size: u32, change: i32) -> u32 {
    size.wrapping_add_signed(change)
}

/// Custom `%u` layouts may contain arbitrary dimensions before validation.
pub(super) fn size_delta(left: u32, right: u32) -> i32 {
    left.wrapping_sub(right) as i32
}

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
    crate::log_debug!(
        "{}:{:>width$}{:p}#{} type {} [parent {:p}#{}] wp={:p} [{},{} {}x{}]",
        LogBytes(header),
        " ",
        tree as *const LayoutTree,
        cell.slot(),
        LogBytes(kind_name),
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

pub(super) fn layout_changed(core: &CoreState, window_key: WindowKey) -> Notification {
    let mut target = FindState::default();
    target.fill_from_window(core, window_key, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_window_key(core, b"window", window_key);
    Notification::WindowLayoutChanged(payload)
}

pub fn layout_fix_panes(core: &CoreState, window_key: WindowKey, skip: Option<PaneKey>) {
    let (root, panes, scrollbar_left) = core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("layout window must be live");
        (
            window.layout_root(),
            window
                .panes()
                .to_vec(),
            window
                .scrollbar()
                .1
                == ScrollbarPosition::Left,
        )
    });
    let mut changed = false;
    for pane_key in panes {
        if Some(pane_key) == skip {
            continue;
        }
        let snapshot = core.with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let cell = pane.layout_cell()?;
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            let scrollbar = if pane.reserves_scrollbar(window, registry) {
                Some((
                    pane.scrollbar_style()
                        .scrollbar_width()
                        .max(1),
                    pane.scrollbar_style()
                        .scrollbar_pad()
                        .max(0),
                ))
            } else {
                None
            };
            Some((cell, (pane.position(), pane.size()), scrollbar))
        });
        let Some((cell, old_geometry, scrollbar)) = snapshot else {
            continue;
        };
        // Panes without a layout cell are skipped before their inherited status option is read.
        let style = PaneLayoutStyle {
            status: core
                .panes()
                .pane_status(pane_key),
            scrollbar,
            scrollbar_left,
        };
        let geometry = core.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            window
                .layout()
                .pane_geometry(cell, root, style)
        });
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("layout pane must be live");
            pane.set_position(Point {
                x: geometry.xoff,
                y: geometry.yoff,
            });
            if style
                .scrollbar
                .is_some()
            {
                pane.insert_flags(crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
            }
        });
        window_pane_resize(
            core,
            pane_key,
            crate::geometry::Size {
                width: geometry.sx,
                height: geometry.sy,
            },
        );
        let new_geometry = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("resized layout pane must be live");
            (pane.position(), pane.size())
        });
        changed |= new_geometry != old_geometry;
    }
    if changed {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .bump_redraw_scene_generation();
        });
    }
}

impl LayoutTree {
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
}
impl LayoutResizeRules {
    pub(crate) fn for_window_key(core: &CoreState, window_key: WindowKey) -> Self {
        let (root, scrollbars, active) = core.with_registry(|registry| {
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
        });
        if root.is_none() {
            return Self {
                root,
                pane_status: PaneStatus::Off,
                horizontal_minimum: MIN_PANE_SIZE,
            };
        }
        let pane_status = core.window_pane_status(window_key);
        let horizontal_minimum = if scrollbars == ScrollbarMode::On {
            let active = active.expect("layout window must have an active pane");
            core.with_registry(|registry| {
                let pane = registry
                    .pane(active)
                    .expect("active pane must be live");
                let style = pane.scrollbar_style();
                MIN_PANE_SIZE + (style.scrollbar_width() + style.scrollbar_pad()) as u32
            })
        } else {
            MIN_PANE_SIZE
        };
        LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        }
    }
}

impl LayoutTree {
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
}
pub fn layout_init(core: &CoreState, window_key: WindowKey, pane_key: PaneKey) {
    core.with_registry_mut(|registry| {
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
    layout_fix_panes(core, window_key, None);
}

pub(super) fn layout_clamp_floating_panes(core: &CoreState, window_key: WindowKey, width: u32, height: u32) {
    let panes = core.with_registry(|registry| {
        registry
            .window_storage(window_key)
            .expect("layout window must be live")
            .z_order()
            .to_vec()
    });
    for pane_key in panes {
        let snapshot = core.with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let cell = pane.layout_cell()?;
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            if !window
                .layout()
                .is_floating(cell)
            {
                return None;
            }
            Some((
                cell,
                window
                    .layout()
                    .geometry(cell),
            ))
        });
        let Some((cell, mut geometry)) = snapshot else { continue };
        let pad = u32::from(
            core.panes()
                .pane_border_lines(pane_key)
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
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .layout_mut()
                .set_geometry(cell, geometry);
        });
    }
}
impl LayoutTree {
    /// Applies split-axis deltas using the window's already captured resize rules.
    pub(super) fn resize_window(&mut self, width: u32, height: u32, rules: LayoutResizeRules) {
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
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatingResizeError {
    NotFloating,
    SizeOutOfRange,
    ChangeOutOfRange,
}

impl FloatingResizeError {
    pub fn message(self) -> &'static [u8] {
        match self {
            Self::NotFloating => b"pane is not floating",
            Self::SizeOutOfRange => b"size is too big or too small",
            Self::ChangeOutOfRange => b"change is too big or too small",
        }
    }
}

pub fn layout_resize_floating_pane_to(
    core: &CoreState,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    mut size: u32,
) -> Result<(), FloatingResizeError> {
    let (window_key, cell) = core.with_registry(|registry| {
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
            return Err(FloatingResizeError::NotFloating);
        }
        Ok((window_key, cell))
    })?;
    if core
        .panes()
        .pane_border_lines(pane_key)
        != PaneBorderLines::PANE_LINES_NONE
        && size >= MIN_PANE_SIZE + 2
    {
        size -= 2;
    }
    if !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&size) {
        return Err(FloatingResizeError::SizeOutOfRange);
    }
    core.with_registry_mut(|registry| {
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
pub fn layout_resize_floating_pane(
    core: &CoreState,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) -> Result<(), FloatingResizeError> {
    core.with_registry_mut(|registry| {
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
            return Err(FloatingResizeError::NotFloating);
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
                return Err(FloatingResizeError::ChangeOutOfRange);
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
                return Err(FloatingResizeError::ChangeOutOfRange);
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
pub fn layout_resize_layout(
    core: &CoreState,
    window_key: WindowKey,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    let context = LayoutResizeRules::for_window_key(core, window_key);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        window
            .layout_mut()
            .resize_pane(cell, kind, change, opposite, context);
        window.fix_layout_offsets();
    });
    layout_fix_panes(core, window_key, None);
    let mut target = FindState::default();
    target.fill_from_window(core, window_key, FindFlags::empty());
    let mut notification = NotificationData::new();
    notification.set_target_keys(core, &target);
    notification.set_window_key(core, b"window", window_key);
    core.events()
        .fire(Notification::WindowLayoutChanged(notification));
}

impl LayoutTree {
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
}
pub fn layout_resize_pane(
    core: &CoreState,
    pane_key: PaneKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    let target = core.with_registry(|registry| {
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
    if let Some((window, cell)) = target {
        layout_resize_layout(core, window, cell, kind, change, opposite);
    }
}
impl LayoutTree {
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
}
pub fn layout_assign_pane(
    core: &CoreState,
    window_key: WindowKey,
    cell: LayoutNodeKey,
    pane_key: PaneKey,
    do_not_resize: bool,
) {
    core.with_registry_mut(|registry| {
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
    let skip = if do_not_resize { Some(pane_key) } else { None };
    layout_fix_panes(core, window_key, skip);
}
impl LayoutTree {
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
}
impl LayoutTree {
    /// Checks split space using metadata captured before the tree's exclusive borrow.
    fn split_has_space(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        context: LayoutResizeRules,
        scrollbar_width: Option<u32>,
    ) -> bool {
        if self.is_floating(cell) {
            crate::fatalx!("floating cells cannot be split")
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
            _ => crate::fatalx!("bad layout type"),
        };
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx >= minimum
        } else {
            geometry.sy >= minimum
        }
    }

    fn split_pane(
        &mut self,
        root: &mut Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        split: LayoutSplit,
        context: LayoutResizeRules,
    ) -> Option<LayoutNodeKey> {
        let LayoutSplit {
            kind,
            mut size,
            full_size,
            before,
        } = split;
        let LayoutResizeRules {
            root: layout_root,
            pane_status,
            horizontal_minimum,
        } = context;
        let geometry = self.geometry(cell);
        let (size1, size2, saved_size) = self.split_sizes(cell, size, before, kind);
        let new_size = if before { size2 } else { size1 };
        if full_size
            && !self.size_can_fit(cell, kind, new_size as i32, layout_root, pane_status, horizontal_minimum)
        {
            return None;
        }
        let parent = self.parent(cell);
        let mut resize_first = false;
        let new_cell = if let Some(parent) = parent {
            if self.kind(parent) == kind {
                let new_cell = self.create(Some(parent));
                if before {
                    self.insert_before(cell, new_cell);
                } else {
                    self.insert_after(cell, new_cell);
                }
                new_cell
            } else {
                let parent = self.replace_with_node(cell, kind, root);
                let new_cell = self.create(Some(parent));
                if before {
                    self.prepend(parent, new_cell);
                } else {
                    self.append(parent, new_cell);
                }
                new_cell
            }
        } else if full_size && self.kind(cell) == kind {
            if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                self.set_width(cell, new_size);
                self.resize_children(cell, *root, pane_status, horizontal_minimum);
                self.set_width(cell, saved_size);
            } else {
                self.set_height(cell, new_size);
                self.resize_children(cell, *root, pane_status, horizontal_minimum);
                self.set_height(cell, saved_size);
            }
            resize_first = true;
            let new_cell = self.create(Some(cell));
            size = (saved_size as i64 - 1 - new_size as i64) as i32;
            if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                self.set_size(new_cell, size as u32, geometry.sy, 0, 0);
            } else {
                self.set_size(new_cell, geometry.sx, size as u32, 0, 0);
            }
            if before {
                self.prepend(cell, new_cell);
            } else {
                self.append(cell, new_cell);
            }
            new_cell
        } else {
            let parent = self.replace_with_node(cell, kind, root);
            let new_cell = self.create(Some(parent));
            if before {
                self.prepend(parent, new_cell);
            } else {
                self.append(parent, new_cell);
            }
            new_cell
        };
        let (first, second) = if before { (new_cell, cell) } else { (cell, new_cell) };
        if !resize_first && kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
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
        } else if !resize_first && kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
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
        if full_size {
            if !resize_first {
                self.resize_children(cell, *root, pane_status, horizontal_minimum);
            }
            self.fix_offsets(root.expect("split layout root"));
        }
        Some(new_cell)
    }
}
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
pub fn layout_close_pane(core: &CoreState, pane_key: PaneKey) {
    let target = core.with_registry_mut(|registry| {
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
    let Some((window_key, cell)) = target else { return };
    let context = LayoutResizeRules::for_window_key(core, window_key);
    let root = core.with_registry_mut(|registry| {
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
    if root.is_some() {
        layout_fix_panes(core, window_key, None);
    }
    let mut target = FindState::default();
    target.fill_from_window(core, window_key, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_window_key(core, b"window", window_key);
    crate::events::Events::new(core).fire(Notification::WindowLayoutChanged(payload));
}
impl LayoutTree {
    pub(crate) fn spread_cell(&mut self, parent: LayoutNodeKey, context: LayoutResizeRules) -> bool {
        let LayoutResizeRules {
            root,
            pane_status,
            horizontal_minimum,
        } = context;
        let mut number = 0;
        for &cell in self.children(parent) {
            number += u32::from(self.is_tiled(cell));
        }
        if number <= 1 {
            return false;
        }
        let mut size = match self.kind(parent) {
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
        for cell in children {
            if !self.is_tiled(cell) {
                continue;
            }
            let change = if self.kind(parent) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                let mut change = size_delta(
                    each,
                    self.geometry(cell)
                        .sx,
                );
                if remainder > 0 {
                    change += 1;
                    remainder -= 1;
                }
                self.resize_adjust(
                    cell,
                    LayoutCellKind::LAYOUT_LEFTRIGHT,
                    change,
                    root,
                    pane_status,
                    horizontal_minimum,
                );
                change
            } else {
                let mut height = if self.add_horizontal_border_for_root(root, cell, pane_status) {
                    each + 1
                } else {
                    each
                };
                if remainder > 0 {
                    height += 1;
                    remainder -= 1;
                }
                let change = size_delta(
                    height,
                    self.geometry(cell)
                        .sy,
                );
                self.resize_adjust(
                    cell,
                    LayoutCellKind::LAYOUT_TOPBOTTOM,
                    change,
                    root,
                    pane_status,
                    horizontal_minimum,
                );
                change
            };
            changed |= change != 0;
        }
        changed
    }
}
pub fn layout_spread_out(core: &CoreState, pane_key: PaneKey) {
    let target = core.with_registry(|registry| {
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
    let Some((window_key, mut parent)) = target else { return };
    let rules = LayoutResizeRules::for_window_key(core, window_key);
    let changed = core.with_registry_mut(|registry| {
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
    if changed {
        layout_fix_panes(core, window_key, None);
    }
}
pub(crate) fn layout_get_tiled_cell(
    core: &CoreState,
    item: QueueItemId,
    arguments: &Args,
    window_key: WindowKey,
    pane_key: PaneKey,
    flags: SpawnFlags,
) -> Result<LayoutNodeKey, bstr::BString> {
    let kind = if flags.contains(SpawnFlags::HORIZONTAL) {
        LayoutCellKind::LAYOUT_LEFTRIGHT
    } else {
        LayoutCellKind::LAYOUT_TOPBOTTOM
    };
    let current_value = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("split pane must be registered");
        let window = registry
            .window(window_key)
            .expect("split window must be registered");
        if pane.is_floating(window.layout()) {
            return Err(bstr::BString::from("can't split a floating pane"));
        }
        let mut current_value = 0;
        if arguments.flag_count(b'l') != 0 || arguments.flag_count(b'p') != 0 {
            if flags.contains(SpawnFlags::FULLSIZE) {
                if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                    current_value = window
                        .size()
                        .height;
                } else {
                    current_value = window
                        .size()
                        .width;
                }
            } else if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                current_value = pane
                    .size()
                    .height;
            } else {
                current_value = pane
                    .size()
                    .width;
            }
        }
        Ok(current_value)
    })?;
    let size = if arguments.flag_count(b'l') != 0 {
        arguments
            .percentage_and_expand(core, item, b'l', 0, i64::from(i32::MAX), current_value as i64)
            .map(|size| size as i32)
    } else if arguments.flag_count(b'p') != 0 {
        arguments
            .number_and_expand(core, item, b'p', 0, 100)
            .map(|percentage| (current_value * percentage as u32 / 100) as i32)
    } else {
        Ok(-1)
    };
    let size = size.map_err(|error| {
        bstr::BString::from([b"invalid tiled geometry ".as_slice(), error.as_ref()].concat())
    })?;
    if core
        .windows()
        .active_pane_is_over_zoom(window_key)
    {
        core.windows()
            .push_zoom(window_key, false, true);
    } else {
        core.windows()
            .push_zoom(window_key, true, flags.contains(SpawnFlags::ZOOM));
    }
    let full_size = flags.contains(SpawnFlags::FULLSIZE);
    let before = flags.contains(SpawnFlags::BEFORE);
    let context = LayoutResizeRules::for_window_key(core, window_key);
    let cell = core.with_registry_mut(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("split pane must be registered");
        let window = registry
            .window(window_key)
            .expect("split window must be registered");
        let target = if full_size {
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
            .split_has_space(target, kind, context, scrollbar_width)
        {
            return None;
        }
        let window = registry
            .window_mut(window_key)
            .expect("split window must be registered");
        let mut root = window.layout_root();
        let cell = window
            .layout_mut()
            .split_pane(
                &mut root,
                target,
                LayoutSplit {
                    kind,
                    size,
                    full_size,
                    before,
                },
                context,
            );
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
    });
    cell.ok_or_else(|| bstr::BString::from("no space for a new pane"))
}
pub(crate) fn layout_get_floating_cell(
    core: &CoreState,
    item: QueueItemId,
    arguments: &Args,
    lines: PaneBorderLines,
    window_key: WindowKey,
    pane_key: PaneKey,
    flags: SpawnFlags,
) -> Result<LayoutNodeKey, bstr::BString> {
    let mut floating_geometry = LayoutGeometry {
        sx: u32::MAX,
        sy: u32::MAX,
        xoff: i32::MAX,
        yoff: i32::MAX,
    };
    if flags.contains(SpawnFlags::SPLIT) {
        // Only splitting reads the target's cell; a pane hidden by zoom has none and is not split here.
        floating_geometry = core.with_registry_mut(|registry| {
            let cell = registry
                .pane(pane_key)
                .expect("split pane must be registered")
                .layout_cell()
                .expect("split target pane must have a layout cell");
            let window = registry
                .window_mut(window_key)
                .expect("split window must be registered");
            layout_split_floating_cell(window, cell, lines, flags).map_err(bstr::BString::from)
        })?;
    } else {
        floating_geometry =
            layout_floating_args_parse(core, item, arguments, lines, window_key, floating_geometry)?;
    }
    let pane_window = core.with_registry(|registry| {
        registry
            .pane(pane_key)
            .expect("floating pane must be registered")
            .window_key()
            .expect("floating pane must have a window")
    });
    if flags.contains(SpawnFlags::FLOATOVERZOOM)
        || core
            .windows()
            .active_pane_is_over_zoom(window_key)
    {
        core.windows()
            .push_zoom(pane_window, false, true);
    } else {
        core.windows()
            .push_zoom(pane_window, true, flags.contains(SpawnFlags::ZOOM));
    }
    let cell = core.with_registry_mut(|registry| {
        let cell = registry
            .pane(pane_key)
            .expect("floating pane must be registered")
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be registered");
        layout_floating_pane(window, Some(cell), floating_geometry)
    });
    Ok(cell)
}
pub fn layout_floating_args_parse(
    core: &CoreState,
    item: QueueItemId,
    arguments: &Args,
    lines: PaneBorderLines,
    window_key: WindowKey,
    mut geometry: LayoutGeometry,
) -> Result<LayoutGeometry, bstr::BString> {
    let Size {
        width: window_width,
        height: window_height,
    } = core.with_registry(|registry| {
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
    let position_error =
        |error: &bstr::BStr| bstr::BString::from([b"position ".as_slice(), error.as_ref()].concat());
    if arguments.flag_count(b'x') != 0 {
        width = arguments
            .percentage_and_expand(core, item, b'x', 0, MAX_PANE_SIZE.into(), window_width as i64)
            .map_err(position_error)? as i32;
        if lines != PaneBorderLines::PANE_LINES_NONE {
            width -= 2;
        }
    }
    if arguments.flag_count(b'y') != 0 {
        height = arguments
            .percentage_and_expand(core, item, b'y', 0, MAX_PANE_SIZE.into(), window_height as i64)
            .map_err(position_error)? as i32;
        if lines != PaneBorderLines::PANE_LINES_NONE {
            height -= 2;
        }
    }
    if arguments.flag_count(b'X') != 0 {
        x_offset = arguments
            .percentage_and_expand(core, item, b'X', -width as i64, window_width as i64, window_width as i64)
            .map_err(position_error)? as i32;
    }
    if arguments.flag_count(b'Y') != 0 {
        y_offset = arguments
            .percentage_and_expand(core, item, b'Y', -height as i64, window_height as i64, window_height as i64)
            .map_err(position_error)? as i32;
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be registered");
        let last_new_pane = window.last_new_pane();
        let size = window.size();
        if x_offset == i32::MAX {
            if last_new_pane.x == 0 {
                x_offset = 4;
            } else {
                x_offset = (last_new_pane.x + 4) as i32;
                if last_new_pane.x > size.width {
                    x_offset = 4;
                }
            }
            window.note_split_offset(LayoutCellKind::LAYOUT_LEFTRIGHT, x_offset as u32);
        } else if arguments.flag_count(b'X') != 0 && lines != PaneBorderLines::PANE_LINES_NONE {
            x_offset += 1;
        }
        if y_offset == i32::MAX {
            if last_new_pane.y == 0 {
                y_offset = 2;
            } else {
                y_offset = (last_new_pane.y + 2) as i32;
                if last_new_pane.y > size.height {
                    y_offset = 2;
                }
            }
            window.note_split_offset(LayoutCellKind::LAYOUT_TOPBOTTOM, y_offset as u32);
        } else if arguments.flag_count(b'Y') != 0 && lines != PaneBorderLines::PANE_LINES_NONE {
            y_offset += 1;
        }
    });
    if !(MIN_PANE_SIZE as i32..=MAX_PANE_SIZE as i32).contains(&width) {
        return Err(bstr::BString::from("invalid width"));
    }
    if !(MIN_PANE_SIZE as i32..=MAX_PANE_SIZE as i32).contains(&height) {
        return Err(bstr::BString::from("invalid height"));
    }
    geometry.sx = width as u32;
    geometry.sy = height as u32;
    geometry.xoff = x_offset;
    geometry.yoff = y_offset;
    Ok(geometry)
}
fn layout_split_floating_cell(
    window: &mut Window,
    cell: LayoutNodeKey,
    lines: PaneBorderLines,
    flags: SpawnFlags,
) -> Result<LayoutGeometry, &'static [u8]> {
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
        return Err(b"no space for a new pane");
    }
    window
        .layout_mut()
        .set_geometry(cell, old);
    Ok(new)
}
/// Gives a tiled cell's space to its neighbour without borrowing the window across option reads.
pub(crate) fn layout_remove_tile(core: &CoreState, window: WindowKey, cell: LayoutNodeKey) {
    let context = LayoutResizeRules::for_window_key(core, window);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        window
            .layout_mut()
            .remove_tile(cell, context);
    });
}

/// Retiles a cell using one rules snapshot and one exclusive tree borrow.
pub(crate) fn layout_insert_tile(core: &CoreState, window: WindowKey, cell: LayoutNodeKey) -> bool {
    let context = LayoutResizeRules::for_window_key(core, window);
    let (size, scrollbar_widths) = core.with_registry(|registry| {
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
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        window
            .layout_mut()
            .insert_tile(cell, size, context, scrollbar_widths.as_ref())
    })
}

impl LayoutTree {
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

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionScope};
    use crate::mux::window::test_support::window as test_window;

    /// A registered window with the inherited defaults required by production pane creation.
    pub(super) fn pane_window(core: &CoreState, size: Size) -> WindowKey {
        for definition in OPTIONS_TABLE {
            if !definition
                .scope
                .contains(OptionScope::WINDOW)
                || definition
                    .kind
                    .is_command()
            {
                continue;
            }
            core.global_window_options()
                .borrow_mut()
                .set_default(core, definition);
        }
        core.global_options()
            .borrow_mut()
            .set_default(core, OptionDef::find(b"extended-keys").unwrap());
        core.with_registry_mut(|registry| {
            let key = registry
                .window_registry_mut()
                .create_window(Box::new(test_window(core, size)));
            // The fixture has no session link; keep its window alive across resize notifications.
            registry
                .pin_window(key)
                .unwrap();
            key
        })
    }

    /// A registered horizontal split with sparse pane IDs 3/7 and the left pane active.
    pub(crate) fn split_window(core: &CoreState, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        let window_key = pane_window(
            core,
            Size {
                width: sx,
                height: sy,
            },
        );
        let [left, right] = [(); 2].map(|_| {
            // Consumed IDs model panes that have already gone away; IDs are not pane indices.
            core.with_registry_mut(|registry| {
                for _ in 0..3 {
                    registry.allocate_pane_id();
                }
            });
            core.panes()
                .add(window_key, None, 0, SpawnFlags::FULLSIZE)
        });
        let left_width = (sx - 1) / 2;
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            let root = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
            window
                .layout_mut()
                .set_size(root, sx, sy, 0, 0);
            window.set_layout_root(Some(root));
            let cells = [(left, left_width, 0), (right, sx - left_width - 1, left_width + 1)].map(
                |(key, width, xoff)| {
                    let cell = window
                        .layout_mut()
                        .create(Some(root));
                    window
                        .layout_mut()
                        .set_size(cell, width, sy, xoff as i32, 0);
                    window
                        .layout_mut()
                        .append(root, cell);
                    window
                        .layout_mut()
                        .make_leaf(cell, key);
                    (key, cell)
                },
            );
            window.set_active(Some(left));
            for (key, cell) in cells {
                registry
                    .pane_mut(key)
                    .unwrap()
                    .set_layout_cell(Some(cell));
            }
        });
        layout_fix_panes(core, window_key, None);
        (window_key, left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::test_support::window_empty;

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
            core.with_registry(|registry| {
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
            core.with_registry(|registry| {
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
            let (window, left, right) = test_support::split_window(&core, 81, 24);
            let (left, right) = core.with_registry(|registry| {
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
            layout_remove_tile(&core, window, right);

            // Then
            core.with_registry_mut(|registry| {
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
            assert!(layout_insert_tile(&core, window, right));
            core.with_registry(|registry| {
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

    fn resize_rules(root: LayoutNodeKey) -> LayoutResizeRules {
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
    fn splitting_and_closing_restore_the_single_leaf() {
        let mut tree = LayoutTree::default();
        let leaf = tree.create(None);
        tree.set_size(leaf, 80, 24, 0, 0);
        let mut root = Some(leaf);
        let new_leaf = tree
            .split_pane(
                &mut root,
                leaf,
                LayoutSplit {
                    kind: LayoutCellKind::LAYOUT_LEFTRIGHT,
                    size: -1,
                    full_size: false,
                    before: false,
                },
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
        use super::*;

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
                    .split_pane(
                        &mut root,
                        leaf,
                        LayoutSplit {
                            kind,
                            size: 5,
                            full_size: false,
                            before: true,
                        },
                        resize_rules(leaf),
                    )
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
    fn missing_layout_root_does_not_add_a_horizontal_border() {
        let mut tree = LayoutTree::default();
        let cell = tree.create(None);

        assert!(!tree.add_horizontal_border_for_root(None, cell, PaneStatus::Top));
    }

    #[test]
    fn fixing_panes_in_an_empty_window_is_a_noop() {
        let core = crate::app::core::test_support::test_core();
        let key = core.with_registry_mut(|registry| registry.insert_window(Box::new(window_empty())));
        layout_fix_panes(&core, key, None);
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
            let pane_key = core
                .panes()
                .add(window_key, None, 0, SpawnFlags::empty());
            let cell = core.with_registry_mut(|registry| {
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
            layout_assign_pane(core, window_key, cell, pane_key, false);
            pane_key
        }

        /// Given a floating pane, when resized from the opposite edge, then only that edge moves and errors
        /// leave its geometry intact.
        #[test]
        fn opposite_edge_and_rejected_delta_keep_geometry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = pane_leaf(&core, true);
            // When
            assert_eq!(
                layout_resize_floating_pane(&core, key, LayoutCellKind::LAYOUT_LEFTRIGHT, 3, true),
                Ok(())
            );
            let error = layout_resize_floating_pane(&core, key, LayoutCellKind::LAYOUT_TOPBOTTOM, -5, false)
                .unwrap_err();
            assert_eq!(error.message(), b"change is too big or too small");
            // Then
            core.with_registry(|registry| {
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
        fn tiled_panes_keep_both_rejection_messages() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = pane_leaf(&core, false);
            // When / Then
            let error =
                layout_resize_floating_pane_to(&core, key, LayoutCellKind::LAYOUT_LEFTRIGHT, 20).unwrap_err();
            assert_eq!(error.message(), b"pane is not floating");
            let error =
                layout_resize_floating_pane(&core, key, LayoutCellKind::LAYOUT_TOPBOTTOM, 0, false).unwrap_err();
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
