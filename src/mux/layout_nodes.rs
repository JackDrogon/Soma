use crate::mux::model::{LayoutNodeKey, PaneKey};
use crate::mux::window::{LayoutCellKind, LayoutGeometry, MIN_PANE_SIZE, PaneStatus};
use crate::runtime::slots::GenerationalSlots;

use super::layout::LayoutResizeRules;

/// The unallocated part of a split while proportional sizes are assigned in child order.
struct RemainingSpan {
    cells: u32,
    size: u32,
}

/// Window-owned cells, their links and the geometry propagated through those links.
#[derive(Default)]
pub(super) struct LayoutNodes {
    nodes: GenerationalSlots<LayoutNodeKey, LayoutNode>,
}

struct LayoutNode {
    kind: LayoutCellKind,
    floating: bool,
    parent: Option<LayoutNodeKey>,
    children: Vec<LayoutNodeKey>,
    geometry: LayoutGeometry,
    floating_geometry: LayoutGeometry,
    pane: Option<PaneKey>,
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
    pub(super) fn create(&mut self, parent: Option<LayoutNodeKey>) -> LayoutNodeKey {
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

    pub(super) fn kind(&self, cell: LayoutNodeKey) -> LayoutCellKind {
        self.node(cell)
            .kind
    }
    pub(super) fn set_kind(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) {
        self.node_mut(cell)
            .kind = kind;
    }
    pub(super) fn is_floating(&self, cell: LayoutNodeKey) -> bool {
        self.node(cell)
            .floating
    }
    pub(super) fn set_floating(&mut self, cell: LayoutNodeKey, floating: bool) {
        self.node_mut(cell)
            .floating = floating;
    }
    pub(super) fn geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .geometry
    }
    pub(super) fn geometry_mut(&mut self, cell: LayoutNodeKey) -> &mut LayoutGeometry {
        &mut self
            .node_mut(cell)
            .geometry
    }
    pub(super) fn set_size(&mut self, cell: LayoutNodeKey, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        *self.geometry_mut(cell) = LayoutGeometry {
            sx,
            sy,
            xoff,
            yoff,
        };
    }
    pub(super) fn floating_geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .floating_geometry
    }
    pub(super) fn set_floating_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .floating_geometry = geometry;
    }
    pub(super) fn pane_key(&self, cell: LayoutNodeKey) -> Option<PaneKey> {
        self.node(cell)
            .pane
    }
    pub(super) fn set_pane(&mut self, cell: LayoutNodeKey, pane: Option<PaneKey>) {
        self.node_mut(cell)
            .pane = pane;
    }
    pub(super) fn set_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .geometry = geometry;
    }
    pub(super) fn set_dimensions(&mut self, cell: LayoutNodeKey, width: u32, height: u32) {
        let geometry = self.geometry_mut(cell);
        geometry.sx = width;
        geometry.sy = height;
    }
    pub(super) fn set_width(&mut self, cell: LayoutNodeKey, width: u32) {
        self.geometry_mut(cell)
            .sx = width;
    }
    pub(super) fn set_height(&mut self, cell: LayoutNodeKey, height: u32) {
        self.geometry_mut(cell)
            .sy = height;
    }
    pub(super) fn set_xoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .xoff = offset;
    }
    pub(super) fn set_yoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .yoff = offset;
    }
    pub(super) fn parent(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.node(cell)
            .parent
    }
    pub(super) fn set_parent(&mut self, cell: LayoutNodeKey, parent: Option<LayoutNodeKey>) {
        self.node_mut(cell)
            .parent = parent;
    }
    pub(super) fn children(&self, cell: LayoutNodeKey) -> &[LayoutNodeKey] {
        &self
            .node(cell)
            .children
    }
    pub(super) fn child_count(&self, cell: LayoutNodeKey) -> usize {
        self.children(cell)
            .len()
    }
    pub(super) fn first_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .first()
            .copied()
    }
    pub(super) fn last_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .last()
            .copied()
    }

    fn position(&self, cell: LayoutNodeKey) -> Option<(LayoutNodeKey, usize)> {
        let parent = self.parent(cell)?;
        let index = self
            .children(parent)
            .iter()
            .position(|child| *child == cell)
            .expect("linked layout cell");
        Some((parent, index))
    }

    pub(super) fn next(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        self.children(parent)
            .get(index + 1)
            .copied()
    }

    pub(super) fn previous(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        if index == 0 {
            return None;
        }
        Some(self.children(parent)[index - 1])
    }

    fn insert(&mut self, parent: LayoutNodeKey, index: usize, child: LayoutNodeKey) {
        self.node_mut(parent)
            .children
            .insert(index, child);
        self.set_parent(child, Some(parent));
    }

    pub(super) fn append(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.insert(
            parent,
            self.children(parent)
                .len(),
            child,
        );
    }
    pub(super) fn prepend(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.insert(parent, 0, child);
    }
    pub(super) fn insert_before(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index, child);
    }
    pub(super) fn insert_after(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index + 1, child);
    }
    pub(super) fn replace(&mut self, old: LayoutNodeKey, replacement: LayoutNodeKey) {
        let (parent, index) = self
            .position(old)
            .expect("linked cell");
        self.node_mut(parent)
            .children[index] = replacement;
        self.set_parent(replacement, Some(parent));
    }
    pub(super) fn detach(&mut self, cell: LayoutNodeKey) {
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
    pub(super) fn remove(&mut self, cell: LayoutNodeKey) {
        self.nodes
            .remove(cell)
            .expect("live layout cell");
    }

    pub(super) fn is_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE && !self.is_floating(cell)
    }
    pub(super) fn has_tiled_child(&self, cell: LayoutNodeKey) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return false;
        }
        self.children(cell)
            .iter()
            .any(|&child| self.is_tiled(child) || self.has_tiled_child(child))
    }
    pub(super) fn first_tiled(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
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
    pub(super) fn is_first_tiled(&self, cell: LayoutNodeKey) -> bool {
        let Some(parent) = self.parent(cell) else {
            return self.is_tiled(cell);
        };
        let mut children = self
            .children(parent)
            .iter()
            .copied();
        children.find(|&child| self.is_tiled(child) || self.has_tiled_child(child)) == Some(cell)
    }
    pub(super) fn is_last_tiled(&self, cell: LayoutNodeKey) -> bool {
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
    pub(super) fn is_top(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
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
    pub(super) fn is_bottom(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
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
    pub(super) fn add_horizontal_border(
        &self,
        root: LayoutNodeKey,
        cell: LayoutNodeKey,
        status: PaneStatus,
    ) -> bool {
        match status {
            PaneStatus::Top => self.is_top(root, cell),
            PaneStatus::Bottom => self.is_bottom(root, cell),
            PaneStatus::Off => false,
        }
    }
    pub(super) fn add_horizontal_border_for_root(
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
    pub(super) fn fix_offsets(&mut self, root: LayoutNodeKey) {
        if self.is_floating(root) {
            return;
        }
        self.set_xoff(root, 0);
        self.set_yoff(root, 0);
        self.fix_child_offsets(root);
    }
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
    pub(super) fn count_cells(&self, cell: LayoutNodeKey, with_floating: bool) -> u32 {
        match self.kind(cell) {
            LayoutCellKind::LAYOUT_WINDOWPANE => u32::from(with_floating || !self.is_floating(cell)),
            LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => self
                .children(cell)
                .iter()
                .map(|&child| self.count_cells(child, with_floating))
                .sum(),
            _ => crate::fatalx!("bad layout type"),
        }
    }
    pub(super) fn search_by_border(&self, cell: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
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
    pub(super) fn neighbour_in_direction(
        &self,
        mut cell: LayoutNodeKey,
        forward: bool,
    ) -> Option<LayoutNodeKey> {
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
    pub(super) fn neighbour(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let parent = self.parent(cell)?;
        let forward = self.last_child(parent) != Some(cell);
        match self.neighbour_in_direction(cell, forward) {
            Some(neighbour) => Some(neighbour),
            None => self.neighbour_in_direction(cell, !forward),
        }
    }
    pub(super) fn resize_check(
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
    pub(super) fn resize_adjust(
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
    pub(super) fn resize_set_size(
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
    pub(super) fn size_can_fit(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: i32,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return size >= MIN_PANE_SIZE as i32;
        }
        let mut available = size as u32;
        let count = self.child_count(cell) as u32;
        if self.kind(cell) == kind {
            if available < count * 2 - 1 {
                return false;
            }
            let previous = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                self.geometry(cell)
                    .sx
            } else {
                self.geometry(cell)
                    .sy
            };
            for (index, &child) in self
                .children(cell)
                .iter()
                .enumerate()
            {
                let count_left = count - index as u32;
                let new_size = self.new_pane_size(
                    previous,
                    child,
                    kind,
                    size as u32,
                    RemainingSpan {
                        cells: count_left,
                        size: available,
                    },
                    LayoutResizeRules {
                        root,
                        pane_status,
                        horizontal_minimum,
                    },
                );
                // A %u custom layout can make the proportional cell size wrap here.
                let span = if count_left == 1 {
                    new_size
                } else {
                    new_size.wrapping_add(1)
                };
                if span > available {
                    return false;
                }
                available -= span;
                if !self.size_can_fit(child, kind, new_size as i32, root, pane_status, horizontal_minimum) {
                    return false;
                }
            }
            return true;
        }
        for &child in self.children(cell) {
            if self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE
                && !self.size_can_fit(child, kind, size, root, pane_status, horizontal_minimum)
            {
                return false;
            }
        }
        true
    }
    pub(super) fn resize_children(
        &mut self,
        cell: LayoutNodeKey,
        root: Option<LayoutNodeKey>,
        pane_status: PaneStatus,
        horizontal_minimum: u32,
    ) {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return;
        }
        let kind = self.kind(cell);
        let mut tiled_count = 0;
        let mut previous = 0;
        for &child in self.children(cell) {
            if self.is_tiled(child) || self.has_tiled_child(child) {
                tiled_count += 1;
                let geometry = self.geometry(child);
                previous += if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    geometry.sx
                } else {
                    geometry.sy
                };
            }
        }
        if tiled_count > 0 {
            previous += tiled_count - 1;
        }
        let mut available = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.geometry(cell)
                .sx
        } else {
            self.geometry(cell)
                .sy
        };
        let mut tiled_index = 0;
        for index in 0..self.child_count(cell) {
            let child = self.children(cell)[index];
            if !self.is_tiled(child) && !self.has_tiled_child(child) {
                continue;
            }
            let parent_geometry = self.geometry(cell);
            let parent_size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                parent_geometry.sx
            } else {
                parent_geometry.sy
            };
            let new_size = self.new_pane_size(
                previous,
                child,
                kind,
                parent_size,
                RemainingSpan {
                    cells: tiled_count - tiled_index,
                    size: available,
                },
                LayoutResizeRules {
                    root,
                    pane_status,
                    horizontal_minimum,
                },
            );
            if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                self.set_width(child, parent_geometry.sx);
                self.set_xoff(child, parent_geometry.xoff);
                self.set_height(child, new_size);
            } else {
                self.set_width(child, new_size);
                self.set_height(child, parent_geometry.sy);
                self.set_yoff(child, parent_geometry.yoff);
            }
            // Custom %u layouts can make a child larger than the remaining span.
            available = available.wrapping_sub(new_size.wrapping_add(1));
            self.resize_children(child, root, pane_status, horizontal_minimum);
            tiled_index += 1;
        }
    }
    pub(super) fn split_sizes(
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
    pub(super) fn make_leaf(&mut self, cell: LayoutNodeKey, pane: PaneKey) {
        self.set_kind(cell, LayoutCellKind::LAYOUT_WINDOWPANE);
        self.clear_children(cell);
        self.set_pane(cell, Some(pane));
    }
    pub(super) fn make_node(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) -> Option<PaneKey> {
        if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
            crate::fatalx!("bad layout type")
        }
        self.set_kind(cell, kind);
        self.clear_children(cell);
        let pane = self.pane_key(cell);
        self.set_pane(cell, None);
        pane
    }
    pub(super) fn remove_subtree(
        &mut self,
        cell: LayoutNodeKey,
        only_nodes: bool,
        detached_panes: &mut Vec<PaneKey>,
    ) {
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
    use super::*;

    mod removal {
        use super::*;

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
