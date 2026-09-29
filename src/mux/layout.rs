use crate::app::log::LogBytes;
use crate::command::arguments::Args;
use crate::command::arguments::{args_percentage_and_expand, args_strtonum_and_expand};
use crate::command::cmd_queue::QueueItemId;
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::model::{LayoutNodeKey, PaneKey};
pub use crate::mux::window::LayoutCellKind;
pub use crate::mux::window::LayoutGeometry;
use crate::mux::window::LayoutNode;
pub use crate::mux::window::LayoutTree;
pub use crate::mux::window::PaneBorderLines;
use crate::mux::window::window_pane_get_pane_lines;
use crate::mux::window::{
    PANE_STATUS_OFF, window_active_pane_is_over_zoom, window_get_pane_status, window_pane_get_pane_status,
    window_pane_is_floating, window_pane_resize, window_pane_scrollbar_reserve, window_push_zoom, window_resize,
};
pub use crate::mux::window::{Pane, Window};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{INT_MAX, UINT_MAX};
use crate::platform::xmalloc::{xmemdup, xstrdup};
use crate::runtime::slots::GenerationalKey;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use std::ffi::c_char;
use std::ptr;
pub const PANE_MINIMUM: i32 = 1;
pub const PANE_MAXIMUM: i32 = 10000;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_ALWAYS: i32 = 2;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const SPAWN_BEFORE: i32 = 0x8;
pub const SPAWN_FULLSIZE: i32 = 0x20;
pub const SPAWN_ZOOM: i32 = 0x80;
pub const SPAWN_HORIZONTAL: i32 = 0x200;
pub const SPAWN_SPLIT: i32 = 0x400;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000;

/// Cell access by key; a key is only ever used with the window tree that issued it.
impl LayoutTree {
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

    /// Adds a pane cell with unset geometry under `parent`; the caller links it into the child list.
    pub(crate) fn create(&mut self, parent: Option<LayoutNodeKey>) -> LayoutNodeKey {
        let geometry = LayoutGeometry {
            sx: UINT_MAX,
            sy: UINT_MAX,
            xoff: INT_MAX,
            yoff: INT_MAX,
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
        match self
            .nodes
            .try_insert(node)
        {
            Ok(cell) => cell,
            Err(_) => crate::fatalx!("out of memory"),
        }
    }

    pub(crate) fn kind(&self, cell: LayoutNodeKey) -> LayoutCellKind {
        self.node(cell)
            .kind
    }

    pub(crate) fn set_kind(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) {
        self.node_mut(cell)
            .kind = kind;
    }

    pub(crate) fn is_floating(&self, cell: LayoutNodeKey) -> bool {
        self.node(cell)
            .floating
    }

    pub(crate) fn set_floating(&mut self, cell: LayoutNodeKey, floating: bool) {
        self.node_mut(cell)
            .floating = floating;
    }

    pub(crate) fn geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .geometry
    }

    pub(crate) fn geometry_mut(&mut self, cell: LayoutNodeKey) -> &mut LayoutGeometry {
        &mut self
            .node_mut(cell)
            .geometry
    }

    pub(crate) fn set_size(&mut self, cell: LayoutNodeKey, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        *self.geometry_mut(cell) = LayoutGeometry {
            sx,
            sy,
            xoff,
            yoff,
        };
    }

    /// The geometry a floating pane returns to when it is floated again.
    pub(crate) fn floating_geometry(&self, cell: LayoutNodeKey) -> LayoutGeometry {
        self.node(cell)
            .floating_geometry
    }

    pub(crate) fn set_floating_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .floating_geometry = geometry;
    }

    /// The pane shown in a leaf, or null for a node or an unassigned leaf.
    pub(crate) fn pane(&self, cell: LayoutNodeKey) -> *mut Pane {
        let Some(pane) = self.pane_key(cell) else {
            return ptr::null_mut();
        };
        let model = self
            .model
            .expect("layout tree must have a model owner");
        // SAFETY: a window tree's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            model.with_registry(|registry| {
                registry
                    .pane(pane)
                    .map_or(ptr::null_mut(), |pane| (pane as *const Pane).cast_mut())
            })
        }
    }

    pub(crate) fn pane_key(&self, cell: LayoutNodeKey) -> Option<PaneKey> {
        self.node(cell)
            .pane
    }

    /// Points a leaf at a pane without changing which cell the pane itself uses.
    pub(crate) fn set_pane(&mut self, cell: LayoutNodeKey, pane: Option<PaneKey>) {
        self.node_mut(cell)
            .pane = pane;
    }

    pub(crate) fn set_geometry(&mut self, cell: LayoutNodeKey, geometry: LayoutGeometry) {
        self.node_mut(cell)
            .geometry = geometry;
    }

    pub(crate) fn set_dimensions(&mut self, cell: LayoutNodeKey, width: u32, height: u32) {
        let geometry = self.geometry_mut(cell);
        geometry.sx = width;
        geometry.sy = height;
    }

    pub(crate) fn set_width(&mut self, cell: LayoutNodeKey, width: u32) {
        self.geometry_mut(cell)
            .sx = width;
    }

    pub(crate) fn set_height(&mut self, cell: LayoutNodeKey, height: u32) {
        self.geometry_mut(cell)
            .sy = height;
    }

    pub(crate) fn set_xoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .xoff = offset;
    }

    pub(crate) fn set_yoff(&mut self, cell: LayoutNodeKey, offset: i32) {
        self.geometry_mut(cell)
            .yoff = offset;
    }

    pub(crate) fn parent(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.node(cell)
            .parent
    }

    pub(crate) fn set_parent(&mut self, cell: LayoutNodeKey, parent: Option<LayoutNodeKey>) {
        self.node_mut(cell)
            .parent = parent;
    }

    pub(crate) fn children(&self, cell: LayoutNodeKey) -> &[LayoutNodeKey] {
        &self
            .node(cell)
            .children
    }

    pub(crate) fn child_count(&self, cell: LayoutNodeKey) -> usize {
        self.children(cell)
            .len()
    }

    pub(crate) fn first_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .first()
            .copied()
    }

    pub(crate) fn last_child(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        self.children(cell)
            .last()
            .copied()
    }

    /// The parent of a linked cell and the cell's position among its siblings.
    fn position(&self, cell: LayoutNodeKey) -> Option<(LayoutNodeKey, usize)> {
        let parent = self.parent(cell)?;
        let index = self
            .children(parent)
            .iter()
            .position(|child| *child == cell)
            .expect("linked layout cell");
        Some((parent, index))
    }

    pub(crate) fn next(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        self.children(parent)
            .get(index + 1)
            .copied()
    }

    pub(crate) fn previous(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let (parent, index) = self.position(cell)?;
        if index == 0 {
            return None;
        }
        Some(self.children(parent)[index - 1])
    }

    /// Links `child` at `index` among the children of `parent`.
    fn insert(&mut self, parent: LayoutNodeKey, index: usize, child: LayoutNodeKey) {
        self.node_mut(parent)
            .children
            .insert(index, child);
        self.set_parent(child, Some(parent));
    }

    pub(crate) fn append(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        let index = self
            .children(parent)
            .len();
        self.insert(parent, index, child);
    }

    pub(crate) fn prepend(&mut self, parent: LayoutNodeKey, child: LayoutNodeKey) {
        self.insert(parent, 0, child);
    }

    pub(crate) fn insert_before(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index, child);
    }

    pub(crate) fn insert_after(&mut self, sibling: LayoutNodeKey, child: LayoutNodeKey) {
        let (parent, index) = self
            .position(sibling)
            .expect("linked sibling");
        self.insert(parent, index + 1, child);
    }

    /// Puts `replacement` at the sibling position of `old`, which keeps its own parent link.
    pub(crate) fn replace(&mut self, old: LayoutNodeKey, replacement: LayoutNodeKey) {
        let (parent, index) = self
            .position(old)
            .expect("linked cell");
        self.node_mut(parent)
            .children[index] = replacement;
        self.set_parent(replacement, Some(parent));
    }

    pub(crate) fn detach(&mut self, cell: LayoutNodeKey) {
        let (parent, index) = self
            .position(cell)
            .expect("linked cell");
        self.node_mut(parent)
            .children
            .remove(index);
        self.set_parent(cell, None);
    }

    /// Reset the child list when changing a cell between a leaf and a node.
    pub(crate) fn clear_children(&mut self, cell: LayoutNodeKey) {
        self.node_mut(cell)
            .children
            .clear();
    }

    pub(crate) fn remove(&mut self, cell: LayoutNodeKey) {
        self.nodes
            .remove(cell)
            .expect("live layout cell");
    }

    /// A pane cell that takes part in tiling rather than floating above it.
    pub(crate) fn is_tiled(&self, cell: LayoutNodeKey) -> bool {
        self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE && !self.is_floating(cell)
    }

    pub(crate) fn has_tiled_child(&self, cell: LayoutNodeKey) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return false;
        }
        self.children(cell)
            .iter()
            .any(|&child| self.is_tiled(child) || self.has_tiled_child(child))
    }

    pub(crate) fn first_tiled(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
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
            if self.kind(child) != LayoutCellKind::LAYOUT_WINDOWPANE {
                if let Some(tiled) = self.first_tiled(child) {
                    return Some(tiled);
                }
            }
        }
        None
    }

    pub(crate) fn is_first_tiled(&self, cell: LayoutNodeKey) -> bool {
        let Some(parent) = self.parent(cell) else {
            return self.is_tiled(cell);
        };
        self.children(parent)
            .iter()
            .copied()
            .find(|&child| self.is_tiled(child) || self.has_tiled_child(child))
            == Some(cell)
    }

    pub(crate) fn is_last_tiled(&self, cell: LayoutNodeKey) -> bool {
        let Some(parent) = self.parent(cell) else {
            return self.is_tiled(cell);
        };
        self.children(parent)
            .iter()
            .rev()
            .copied()
            .find(|&child| self.is_tiled(child) || self.has_tiled_child(child))
            == Some(cell)
    }

    pub(crate) fn is_top(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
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

    pub(crate) fn is_bottom(&self, root: LayoutNodeKey, mut cell: LayoutNodeKey) -> bool {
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

    pub(crate) fn add_horizontal_border(&self, root: LayoutNodeKey, cell: LayoutNodeKey, status: i32) -> bool {
        match status {
            PANE_STATUS_TOP => self.is_top(root, cell),
            PANE_STATUS_BOTTOM => self.is_bottom(root, cell),
            _ => false,
        }
    }

    fn add_horizontal_border_for_root(
        &self,
        root: Option<LayoutNodeKey>,
        cell: LayoutNodeKey,
        status: i32,
    ) -> bool {
        let Some(root) = root else {
            return false;
        };
        self.add_horizontal_border(root, cell, status)
    }

    pub(crate) fn fix_offsets(&mut self, root: LayoutNodeKey) {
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

    pub(crate) fn count_cells(&self, cell: LayoutNodeKey, with_floating: bool) -> u32 {
        match self.kind(cell) {
            LayoutCellKind::LAYOUT_WINDOWPANE => u32::from(with_floating || !self.is_floating(cell)),
            LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => self
                .children(cell)
                .iter()
                .map(|&child| self.count_cells(child, with_floating))
                .sum(),
            _ => {
                crate::fatalx!("bad layout type")
            }
        }
    }

    pub(crate) fn search_by_border(&self, cell: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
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

    pub(crate) fn neighbour_in_direction(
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

    pub(crate) fn neighbour(&self, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let parent = self.parent(cell)?;
        let forward = self.last_child(parent) != Some(cell);
        match self.neighbour_in_direction(cell, forward) {
            Some(neighbour) => Some(neighbour),
            None => self.neighbour_in_direction(cell, !forward),
        }
    }

    pub(crate) fn resize_check(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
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
                (geometry.sy, PANE_MINIMUM as u32 + border)
            };
            return if available > minimum { available - minimum } else { 0 };
        }
        if self.kind(cell) == kind {
            return self
                .children(cell)
                .iter()
                .map(|&child| self.resize_check(child, kind, root, pane_status, horizontal_minimum))
                .sum();
        }
        let mut minimum = UINT_MAX;
        for &child in self.children(cell) {
            if self.is_tiled(child) || self.has_tiled_child(child) {
                let available = self.resize_check(child, kind, root, pane_status, horizontal_minimum);
                minimum = minimum.min(available);
            }
        }
        minimum
    }

    pub(crate) fn resize_adjust(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        mut change: i32,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
        horizontal_minimum: u32,
    ) {
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.set_width(
                cell,
                apply_size_change(
                    self.geometry(cell)
                        .sx,
                    change,
                ),
            );
        } else {
            self.set_height(
                cell,
                apply_size_change(
                    self.geometry(cell)
                        .sy,
                    change,
                ),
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

    pub(crate) fn resize_set_size(
        &mut self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: u32,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
        horizontal_minimum: u32,
    ) {
        let current = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            self.geometry(cell)
                .sx
        } else {
            self.geometry(cell)
                .sy
        };
        self.resize_adjust(cell, kind, size_delta(size, current), root, pane_status, horizontal_minimum);
    }

    fn new_pane_size(
        &self,
        previous: u32,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: u32,
        count_left: u32,
        size_left: u32,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
        horizontal_minimum: u32,
    ) -> u32 {
        if count_left == 1 {
            return size_left;
        }
        let available = self.resize_check(cell, kind, root, pane_status, horizontal_minimum);
        let mut minimum = (PANE_MINIMUM as u32 + 1) * (count_left - 1);
        let geometry = self.geometry(cell);
        let current = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx
        } else {
            geometry.sy
        };
        // A `%u` custom layout can give a child more free space than its parent size.
        minimum = minimum.max(current.wrapping_sub(available));
        let mut new_size = current * size / previous;
        // Resizing nested cells may leave less room than their existing minimum.
        new_size = new_size.min(size_left.wrapping_sub(minimum));
        new_size.max(PANE_MINIMUM as u32)
    }

    pub(crate) fn size_can_fit(
        &self,
        cell: LayoutNodeKey,
        kind: LayoutCellKind,
        size: i32,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
        horizontal_minimum: u32,
    ) -> bool {
        if self.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
            return size >= PANE_MINIMUM;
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
                    count_left,
                    available,
                    root,
                    pane_status,
                    horizontal_minimum,
                );
                let span = if count_left == 1 {
                    new_size
                } else {
                    // A `%u` custom layout can make the proportional cell size wrap here.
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

    pub(crate) fn resize_children(
        &mut self,
        cell: LayoutNodeKey,
        root: Option<LayoutNodeKey>,
        pane_status: i32,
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
            let new_size = self.new_pane_size(
                previous,
                child,
                kind,
                if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    parent_geometry.sx
                } else {
                    parent_geometry.sy
                },
                tiled_count - tiled_index,
                available,
                root,
                pane_status,
                horizontal_minimum,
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
            // Custom `%u` layouts can make a child larger than the remaining span.
            available = available.wrapping_sub(new_size.wrapping_add(1));
            self.resize_children(child, root, pane_status, horizontal_minimum);
            tiled_index += 1;
        }
    }

    pub(crate) fn split_sizes(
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
            (saved_size + 1) / 2 - 1
        } else if before {
            // An oversized `split-window -b -l` wraps before the clamp below.
            saved_size
                .wrapping_sub(size as u32)
                .wrapping_sub(1)
        } else {
            size as u32
        };
        second = second.clamp(PANE_MINIMUM as u32, saved_size - 2);
        (saved_size - 1 - second, second, saved_size)
    }

    pub(crate) fn make_leaf(&mut self, cell: LayoutNodeKey, pane: PaneKey) {
        self.set_kind(cell, LayoutCellKind::LAYOUT_WINDOWPANE);
        self.clear_children(cell);
        self.set_pane(cell, Some(pane));
    }

    pub(crate) fn make_node(&mut self, cell: LayoutNodeKey, kind: LayoutCellKind) -> Option<PaneKey> {
        if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
            crate::fatalx!("bad layout type")
        }
        self.set_kind(cell, kind);
        self.clear_children(cell);
        let pane = self.pane_key(cell);
        self.set_pane(cell, None);
        pane
    }

    pub(crate) fn remove_subtree(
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

/// Adopt the constructed root's dimensions after an arranged layout is installed.
pub fn layout_resize_window_to_root(window: &mut Window, root: LayoutNodeKey) {
    let geometry = window
        .layout
        .geometry(root);
    let window_pointer = window as *mut Window;
    // SAFETY: the borrowed window remains live for the resize call.
    unsafe { window_resize(window_pointer, geometry.sx, geometry.sy, -1, -1) };
}

/// A user resize delta may cross zero before the existing bounds check rejects it.
fn apply_size_change(size: u32, change: i32) -> u32 {
    size.wrapping_add_signed(change)
}

/// Custom `%u` layouts may contain arbitrary dimensions before validation.
fn size_delta(left: u32, right: u32) -> i32 {
    left.wrapping_sub(right) as i32
}

pub fn layout_print_tree(tree: &LayoutTree, cell: LayoutNodeKey, header: *const c_char, depth: u32) {
    let mut r#type: *const c_char = ptr::null();
    match tree.kind(cell) {
        LayoutCellKind::LAYOUT_LEFTRIGHT => {
            r#type = c"LEFTRIGHT".as_ptr();
        }
        LayoutCellKind::LAYOUT_TOPBOTTOM => {
            r#type = c"TOPBOTTOM".as_ptr();
        }
        LayoutCellKind::LAYOUT_WINDOWPANE => {
            r#type = c"WINDOWPANE".as_ptr();
        }
        _ => {
            r#type = c"UNKNOWN".as_ptr();
        }
    }
    let parent = tree.parent(cell);
    let parent_slot = match parent {
        Some(parent) => parent.slot(),
        None => 0,
    };
    let geometry = tree.geometry(cell);
    // SAFETY: `header` and `type` are live C strings for this call.
    crate::log_debug!(
        "{}:{:>width$}{:p}#{} type {} [parent {:p}#{}] wp={:p} [{},{} {}x{}]",
        unsafe { LogBytes::c_str(header) },
        " ",
        tree as *const LayoutTree,
        cell.slot(),
        unsafe { LogBytes::c_str(r#type) },
        tree as *const LayoutTree,
        parent_slot,
        tree.pane(cell),
        geometry.xoff,
        geometry.yoff,
        geometry.sx,
        geometry.sy,
        width = depth as usize,
    );
    match tree.kind(cell) {
        LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
            for &child in tree.children(cell) {
                layout_print_tree(tree, child, header, depth + 1);
            }
        }
        LayoutCellKind::LAYOUT_WINDOWPANE | _ => {}
    };
}

pub fn layout_search_by_border(tree: &LayoutTree, root: LayoutNodeKey, x: u32, y: u32) -> Option<LayoutNodeKey> {
    tree.search_by_border(root, x, y)
}

pub fn layout_fix_offsets(window: &mut Window) {
    let root = window
        .layout_root()
        .expect("layout window must have a root");
    window
        .layout
        .fix_offsets(root);
}
pub fn layout_add_horizontal_border(
    tree: &LayoutTree,
    root: LayoutNodeKey,
    cell: LayoutNodeKey,
    status: i32,
) -> bool {
    tree.add_horizontal_border(root, cell, status)
}
pub fn layout_fix_panes(window: &mut Window, skip: Option<PaneKey>) {
    let root = window.layout_root();
    if window
        .panes
        .is_empty()
    {
        return;
    }
    let model = window
        .model
        .expect("layout window must have a model owner");
    let mut changed = false;
    for pane_key in window
        .panes
        .clone()
    {
        if Some(pane_key) == skip {
            continue;
        }
        // SAFETY: the window owns this pane key and the registry keeps each pane at a stable address.
        let pane_pointer = unsafe {
            model.with_registry(|registry| {
                registry
                    .pane_mut(pane_key)
                    .map_or(ptr::null_mut(), |pane| pane as *mut Pane)
            })
        };
        if pane_pointer.is_null() {
            continue;
        }
        // SAFETY: this iteration is the only mutable access to the resolved pane.
        let pane = unsafe { &mut *pane_pointer };
        let Some(cell) = pane.layout_cell() else {
            continue;
        };
        let old_geometry = (pane.xoff, pane.yoff, pane.sx, pane.sy);
        let geometry = window
            .layout
            .geometry(cell);
        pane.xoff = geometry.xoff;
        pane.yoff = geometry.yoff;
        let mut width = geometry.sx;
        let mut height = geometry.sy;
        // SAFETY: the pane remains live and both queries only inspect pane/window state.
        let status = unsafe { window_pane_get_pane_status(pane_pointer) };
        let floating = unsafe { window_pane_is_floating(pane_pointer) } != 0;
        if !floating
            && window
                .layout
                .add_horizontal_border_for_root(root, cell, status)
        {
            if status == PANE_STATUS_TOP {
                pane.yoff += 1;
            }
            if height > 1 {
                height -= 1;
            }
        }
        // SAFETY: the pane remains live and the query does not retain its pointer.
        if unsafe { window_pane_scrollbar_reserve(pane_pointer) } != 0 {
            let scrollbar_width = pane
                .scrollbar_style
                .scrollbar_width()
                .max(1);
            let scrollbar_pad = pane
                .scrollbar_style
                .scrollbar_pad()
                .max(0);
            if window.sb_pos == PANE_SCROLLBARS_LEFT {
                if width as i32 - scrollbar_width - scrollbar_pad < PANE_MINIMUM {
                    pane.xoff += width as i32 - PANE_MINIMUM;
                    width = PANE_MINIMUM as u32;
                } else {
                    width -= scrollbar_width as u32 + scrollbar_pad as u32;
                    pane.xoff += scrollbar_width + scrollbar_pad;
                }
            } else if width as i32 - scrollbar_width - scrollbar_pad < PANE_MINIMUM {
                width = PANE_MINIMUM as u32;
            } else {
                width -= scrollbar_width as u32 + scrollbar_pad as u32;
            }
            pane.flags
                .insert(crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        }
        // SAFETY: the pane is exclusively borrowed for this iteration.
        unsafe { window_pane_resize(pane_pointer, width, height) };
        changed |= (pane.xoff, pane.yoff, pane.sx, pane.sy) != old_geometry;
    }
    if changed {
        let window_pointer = window as *mut Window;
        // SAFETY: the borrowed window remains live for scene invalidation.
        unsafe { redraw_invalidate_scene(window_pointer) };
    }
}
fn layout_resize_context(window: &Window) -> (Option<LayoutNodeKey>, i32, u32) {
    let root = window.layout_root();
    let window_pointer = (window as *const Window).cast_mut();
    let pane_status = if root.is_some() {
        // SAFETY: the borrowed window remains live and the status query does not mutate it.
        unsafe { window_get_pane_status(window_pointer) }
    } else {
        PANE_STATUS_OFF
    };
    let horizontal_minimum = if root.is_some() && window.sb == PANE_SCROLLBARS_ALWAYS {
        let active_pointer = window.active();
        // SAFETY: every live window has an active pane; only its style is read here.
        let scrollbar_style = unsafe { &(*active_pointer).scrollbar_style };
        (PANE_MINIMUM + scrollbar_style.scrollbar_width() + scrollbar_style.scrollbar_pad()) as u32
    } else {
        PANE_MINIMUM as u32
    };
    (root, pane_status, horizontal_minimum)
}

fn layout_resize_check(window: &Window, cell: LayoutNodeKey, kind: LayoutCellKind) -> u32 {
    let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
    window
        .layout
        .resize_check(cell, kind, root, pane_status, horizontal_minimum)
}
pub fn layout_resize_adjust(window: &mut Window, cell: LayoutNodeKey, kind: LayoutCellKind, change: i32) {
    let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
    window
        .layout
        .resize_adjust(cell, kind, change, root, pane_status, horizontal_minimum);
}
pub fn layout_resize_set_size(window: &mut Window, cell: LayoutNodeKey, kind: LayoutCellKind, size: u32) {
    let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
    window
        .layout
        .resize_set_size(cell, kind, size, root, pane_status, horizontal_minimum);
}
fn layout_destroy_cell(window: &mut Window, cell: LayoutNodeKey, root: &mut Option<LayoutNodeKey>) {
    let Some(parent) = window
        .layout
        .parent(cell)
    else {
        if *root == Some(cell) {
            *root = None;
        }
        let mut detached_panes = Vec::new();
        window
            .layout
            .remove_subtree(cell, false, &mut detached_panes);
        return;
    };
    if !window
        .layout
        .is_tiled(cell)
    {
        window
            .layout
            .detach(cell);
        let mut detached_panes = Vec::new();
        window
            .layout
            .remove_subtree(cell, false, &mut detached_panes);
    } else {
        if let Some(neighbour) = window
            .layout
            .neighbour(cell)
        {
            let kind = window
                .layout
                .kind(parent);
            let geometry = window
                .layout
                .geometry(cell);
            let change = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                geometry.sx as i32 + 1
            } else {
                geometry.sy as i32 + 1
            };
            let (layout_root, pane_status, horizontal_minimum) = layout_resize_context(window);
            window
                .layout
                .resize_adjust(neighbour, kind, change, layout_root, pane_status, horizontal_minimum);
        } else {
            layout_remove_tile_key(window, parent);
        }
        window
            .layout
            .detach(cell);
        let mut detached_panes = Vec::new();
        window
            .layout
            .remove_subtree(cell, false, &mut detached_panes);
    }
    if let Some(only_child) = window
        .layout
        .first_child(parent)
    {
        if window
            .layout
            .next(only_child)
            .is_none()
        {
            let grandparent = window
                .layout
                .parent(parent);
            window
                .layout
                .detach(only_child);
            window
                .layout
                .set_parent(only_child, grandparent);
            if grandparent.is_none() {
                if window
                    .layout
                    .is_tiled(only_child)
                {
                    window
                        .layout
                        .set_xoff(only_child, 0);
                    window
                        .layout
                        .set_yoff(only_child, 0);
                }
                *root = Some(only_child);
            } else {
                window
                    .layout
                    .replace(parent, only_child);
            }
            window
                .layout
                .remove(parent);
        }
    }
}

fn layout_remove_tile_key(window: &mut Window, cell: LayoutNodeKey) -> bool {
    if window
        .layout
        .is_floating(cell)
    {
        return false;
    }
    if let Some(neighbour) = window
        .layout
        .neighbour(cell)
    {
        if let Some(parent) = window
            .layout
            .parent(neighbour)
        {
            let kind = window
                .layout
                .kind(parent);
            let geometry = window
                .layout
                .geometry(cell);
            let change = if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                geometry.sy as i32 + 1
            } else {
                geometry.sx as i32 + 1
            };
            let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
            window
                .layout
                .resize_adjust(neighbour, kind, change, root, pane_status, horizontal_minimum);
        }
    } else if let Some(parent) = window
        .layout
        .parent(cell)
    {
        layout_remove_tile_key(window, parent);
    }
    if window
        .layout
        .parent(cell)
        .is_some()
    {
        window
            .layout
            .set_size(cell, 0, 0, 0, 0);
    }
    true
}
pub fn layout_init(window: &mut Window, pane: &mut Pane) {
    let root = window
        .layout
        .create(None);
    window.set_layout_root(Some(root));
    window
        .layout
        .set_size(root, window.sx, window.sy, 0, 0);
    window
        .layout
        .make_leaf(root, pane.model_key());
    pane.set_layout_cell(Some(root));
    layout_fix_panes(window, None);
}
impl Window {
    /// Removes the current layout while optionally retaining its pane leaves for rearrangement.
    pub(crate) fn clear_layout(&mut self, only_nodes: bool) {
        let Some(root) = self.layout_root() else {
            return;
        };
        let mut detached_panes = Vec::new();
        self.layout
            .remove_subtree(root, only_nodes, &mut detached_panes);
        if only_nodes {
            return;
        }
        self.set_layout_root(None);
        let model = self
            .model
            .expect("layout window must have a model owner");
        for pane_key in detached_panes {
            // SAFETY: the window's model handle names the live registry; each detached pane is updated once.
            unsafe {
                model.with_registry(|registry| {
                    if let Some(pane) = registry.pane_mut(pane_key) {
                        pane.set_layout_cell(None);
                    }
                });
            }
        }
    }
}
fn layout_clamp_floating_panes(window: &mut Window, width: u32, height: u32) {
    let model = window
        .model
        .expect("layout window must have a model owner");
    for pane_key in window
        .z_order
        .clone()
    {
        // SAFETY: z-order keys resolve to stable, live panes while the window is registered.
        let pane_pointer = unsafe {
            model.with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .map_or(ptr::null_mut(), |pane| (pane as *const Pane).cast_mut())
            })
        };
        if pane_pointer.is_null() {
            continue;
        }
        // SAFETY: this loop only reads the resolved pane.
        let pane = unsafe { &*pane_pointer };
        let Some(cell) = pane.layout_cell() else {
            continue;
        };
        if !window
            .layout
            .is_floating(cell)
        {
            continue;
        }
        // SAFETY: the pane remains live for this query.
        let pad =
            u32::from(unsafe { window_pane_get_pane_lines(pane_pointer) } != PaneBorderLines::PANE_LINES_NONE);
        let mut geometry = window
            .layout
            .geometry(cell);
        let available_width = if width > 2 * pad { width - 2 * pad } else { 0 };
        geometry.sx = geometry
            .sx
            .min(available_width.max(PANE_MINIMUM as u32));
        let available_height = if height > 2 * pad { height - 2 * pad } else { 0 };
        geometry.sy = geometry
            .sy
            .min(available_height.max(PANE_MINIMUM as u32));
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
        window
            .layout
            .set_geometry(cell, geometry);
    }
}
pub fn layout_resize(window: &mut Window, width: u32, height: u32) {
    let root = window
        .layout_root()
        .expect("layout window must have a root");
    if window
        .layout
        .kind(root)
        == LayoutCellKind::LAYOUT_WINDOWPANE
        && window
            .layout
            .is_floating(root)
    {
        layout_clamp_floating_panes(window, width, height);
        layout_fix_panes(window, None);
        return;
    }
    let root_geometry = window
        .layout
        .geometry(root);
    let mut xchange = size_delta(width, root_geometry.sx);
    let xlimit = layout_resize_check(window, root, LayoutCellKind::LAYOUT_LEFTRIGHT) as i32;
    if xchange < 0 && xchange < -xlimit {
        xchange = -xlimit;
    }
    if xlimit == 0 {
        if width <= root_geometry.sx {
            xchange = 0;
        } else {
            xchange = size_delta(width, root_geometry.sx);
        }
    }
    if xchange != 0 {
        layout_resize_adjust(window, root, LayoutCellKind::LAYOUT_LEFTRIGHT, xchange);
    }
    let mut ychange = size_delta(height, root_geometry.sy);
    let ylimit = layout_resize_check(window, root, LayoutCellKind::LAYOUT_TOPBOTTOM) as i32;
    if ychange < 0 && ychange < -ylimit {
        ychange = -ylimit;
    }
    if ylimit == 0 {
        if height <= root_geometry.sy {
            ychange = 0;
        } else {
            ychange = size_delta(height, root_geometry.sy);
        }
    }
    if ychange != 0 {
        layout_resize_adjust(window, root, LayoutCellKind::LAYOUT_TOPBOTTOM, ychange);
    }
    layout_fix_offsets(window);
    layout_clamp_floating_panes(window, width, height);
    layout_fix_panes(window, None);
}
pub fn layout_resize_pane_to(pane: &Pane, kind: LayoutCellKind, new_size: u32) {
    let window_pointer = pane.window();
    // SAFETY: the pane's registered window remains live during this operation.
    let window = unsafe { &*window_pointer };
    let mut cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut parent = window
        .layout
        .parent(cell);
    while let Some(parent_cell) = parent {
        if window
            .layout
            .kind(parent_cell)
            == kind
        {
            break;
        }
        cell = parent_cell;
        parent = window
            .layout
            .parent(cell);
    }
    if parent.is_none() {
        return;
    }
    let geometry = window
        .layout
        .geometry(cell);
    let size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
        geometry.sx
    } else {
        geometry.sy
    };
    let change = if window
        .layout
        .is_last_tiled(cell)
    {
        size_delta(size, new_size)
    } else {
        size_delta(new_size, size)
    };
    layout_resize_pane(pane, kind, change, true);
}
pub fn layout_resize_floating_pane_to(
    pane: &Pane,
    kind: LayoutCellKind,
    mut size: u32,
    cause: *mut *mut c_char,
) -> i32 {
    let window_pointer = pane.window();
    // SAFETY: the pane's registered window remains live during this operation.
    let window = unsafe { &mut *window_pointer };
    let cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    if !window
        .layout
        .is_floating(cell)
    {
        // SAFETY: cause is the caller-provided error output.
        unsafe { *cause = xstrdup(c"pane is not floating".as_ptr()) };
        return -1;
    }
    let pane_pointer = (pane as *const Pane).cast_mut();
    // SAFETY: the pane remains live for this query.
    if unsafe { window_pane_get_pane_lines(pane_pointer) } != PaneBorderLines::PANE_LINES_NONE
        && size >= (PANE_MINIMUM + 2) as u32
    {
        size -= 2;
    }
    if size < PANE_MINIMUM as u32 || size > PANE_MAXIMUM as u32 {
        // SAFETY: cause is the caller-provided error output.
        unsafe { *cause = xstrdup(c"size is too big or too small".as_ptr()) };
        return -1;
    }
    let geometry = window
        .layout
        .geometry(cell);
    if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
        if geometry.sy == size {
            return 0;
        }
        window
            .layout
            .set_height(cell, size);
    } else {
        if geometry.sx == size {
            return 0;
        }
        window
            .layout
            .set_width(cell, size);
    }
    // SAFETY: the window remains live for scene invalidation.
    unsafe { redraw_invalidate_scene(window_pointer) };
    0
}
pub fn layout_resize_floating_pane(
    pane: &Pane,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
    cause: *mut *mut c_char,
) -> i32 {
    let window_pointer = pane.window();
    // SAFETY: the pane's registered window remains live during this operation.
    let window = unsafe { &mut *window_pointer };
    let cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    if !window
        .layout
        .is_floating(cell)
    {
        // SAFETY: cause is the caller-provided error output.
        unsafe { *cause = xstrdup(c"pane is not floating".as_ptr()) };
        return -1;
    }
    if change == 0 {
        return 0;
    }
    let geometry = window
        .layout
        .geometry(cell);
    if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
        let size = apply_size_change(geometry.sy, change);
        if size < PANE_MINIMUM as u32 || size > PANE_MAXIMUM as u32 {
            // SAFETY: cause is the caller-provided error output.
            unsafe { *cause = xstrdup(c"change is too big or too small".as_ptr()) };
            return -1;
        }
        window
            .layout
            .set_height(cell, size);
        if opposite {
            window
                .layout
                .set_yoff(cell, geometry.yoff - change);
        }
    } else {
        let size = apply_size_change(geometry.sx, change);
        if size < PANE_MINIMUM as u32 || size > PANE_MAXIMUM as u32 {
            // SAFETY: cause is the caller-provided error output.
            unsafe { *cause = xstrdup(c"change is too big or too small".as_ptr()) };
            return -1;
        }
        window
            .layout
            .set_width(cell, size);
        if opposite {
            window
                .layout
                .set_xoff(cell, geometry.xoff - change);
        }
    }
    // SAFETY: the window remains live for scene invalidation.
    unsafe { redraw_invalidate_scene(window_pointer) };
    0
}
pub fn layout_resize_layout(
    window: &mut Window,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    let mut needed = change;
    while needed != 0 {
        let size = if change > 0 {
            let size = layout_resize_pane_grow(window, cell, kind, needed, opposite);
            needed -= size;
            size
        } else {
            let size = layout_resize_pane_shrink(window, cell, kind, needed);
            needed += size;
            size
        };
        if size == 0 {
            break;
        }
    }
    layout_fix_offsets(window);
    layout_fix_panes(window, None);
    let window_pointer = window as *mut Window;
    // SAFETY: the borrowed window remains live during event delivery.
    unsafe {
        events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)))
    };
}
pub fn layout_resize_pane(pane: &Pane, kind: LayoutCellKind, change: i32, opposite: bool) {
    let window_pointer = pane.window();
    // SAFETY: the pane's registered window remains live during this operation.
    let window = unsafe { &mut *window_pointer };
    let mut cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut parent = window
        .layout
        .parent(cell);
    while let Some(parent_cell) = parent {
        if window
            .layout
            .kind(parent_cell)
            == kind
        {
            break;
        }
        cell = parent_cell;
        parent = window
            .layout
            .parent(cell);
    }
    if parent.is_none() {
        return;
    }
    if window
        .layout
        .is_last_tiled(cell)
    {
        let Some(neighbour) = window
            .layout
            .neighbour_in_direction(cell, false)
        else {
            return;
        };
        cell = neighbour;
    }
    layout_resize_layout(window, cell, kind, change, opposite);
}
fn layout_resize_pane_grow(
    window: &mut Window,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    needed: i32,
    opposite: bool,
) -> i32 {
    let mut remove = window
        .layout
        .neighbour_in_direction(cell, true);
    let mut size = 0;
    while let Some(candidate) = remove {
        size = layout_resize_check(window, candidate, kind);
        if size > 0 {
            break;
        }
        remove = window
            .layout
            .neighbour_in_direction(candidate, true);
    }
    if opposite && remove.is_none() {
        remove = window
            .layout
            .neighbour_in_direction(cell, false);
        while let Some(candidate) = remove {
            size = layout_resize_check(window, candidate, kind);
            if size > 0 {
                break;
            }
            remove = window
                .layout
                .neighbour_in_direction(candidate, false);
        }
    }
    let Some(remove) = remove else {
        return 0;
    };
    size = size.min(needed as u32);
    layout_resize_adjust(window, cell, kind, size as i32);
    layout_resize_adjust(window, remove, kind, size_delta(0, size));
    size as i32
}
fn layout_resize_pane_shrink(
    window: &mut Window,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    needed: i32,
) -> i32 {
    let mut remove = Some(cell);
    let mut size = 0;
    loop {
        let Some(candidate) = remove else {
            return 0;
        };
        size = layout_resize_check(window, candidate, kind);
        if size != 0 {
            break;
        }
        remove = window
            .layout
            .neighbour_in_direction(candidate, false);
    }
    let Some(add) = window
        .layout
        .neighbour_in_direction(cell, true)
    else {
        return 0;
    };
    size = size.min((-needed) as u32);
    layout_resize_adjust(window, add, kind, size as i32);
    layout_resize_adjust(window, remove.expect("resize source"), kind, size_delta(0, size));
    size as i32
}
pub fn layout_assign_pane(window: &mut Window, cell: LayoutNodeKey, pane: &mut Pane, do_not_resize: bool) {
    window
        .layout
        .make_leaf(cell, pane.model_key());
    pane.set_layout_cell(Some(cell));
    let skip = if do_not_resize { Some(pane.model_key()) } else { None };
    layout_fix_panes(window, skip);
}
fn layout_set_size_check(window: &Window, cell: LayoutNodeKey, kind: LayoutCellKind, size: i32) -> bool {
    let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
    window
        .layout
        .size_can_fit(cell, kind, size, root, pane_status, horizontal_minimum)
}
fn layout_resize_child_cells(window: &mut Window, cell: LayoutNodeKey) {
    let (root, pane_status, horizontal_minimum) = layout_resize_context(window);
    window
        .layout
        .resize_children(cell, root, pane_status, horizontal_minimum);
}
fn layout_replace_with_node(window: &mut Window, cell: LayoutNodeKey, kind: LayoutCellKind) -> LayoutNodeKey {
    let old_parent = window
        .layout
        .parent(cell);
    let parent = window
        .layout
        .create(old_parent);
    window
        .layout
        .make_node(parent, kind);
    window
        .layout
        .set_geometry(
            parent,
            window
                .layout
                .geometry(cell),
        );
    if old_parent.is_none() {
        window.set_layout_root(Some(parent));
    } else {
        window
            .layout
            .replace(cell, parent);
    }
    window
        .layout
        .prepend(parent, cell);
    parent
}
fn layout_split_check_space(window: &Window, pane: &Pane, cell: LayoutNodeKey, kind: LayoutCellKind) -> bool {
    if window
        .layout
        .is_floating(cell)
    {
        crate::fatalx!("floating cells cannot be split")
    }
    let window_pointer = (window as *const Window).cast_mut();
    // SAFETY: the borrowed window remains live and this query only reads it.
    let status = unsafe { window_get_pane_status(window_pointer) };
    let geometry = window
        .layout
        .geometry(cell);
    let minimum = match kind {
        LayoutCellKind::LAYOUT_LEFTRIGHT => {
            if window.sb == PANE_SCROLLBARS_ALWAYS {
                (PANE_MINIMUM * 2
                    + pane
                        .scrollbar_style
                        .scrollbar_width()
                    + pane
                        .scrollbar_style
                        .scrollbar_pad()) as u32
            } else {
                (PANE_MINIMUM * 2 + 1) as u32
            }
        }
        LayoutCellKind::LAYOUT_TOPBOTTOM => {
            let root = window.layout_root();
            if window
                .layout
                .add_horizontal_border_for_root(root, cell, status)
            {
                (PANE_MINIMUM * 2 + 2) as u32
            } else {
                (PANE_MINIMUM * 2 + 1) as u32
            }
        }
        _ => {
            crate::fatalx!("bad layout type")
        }
    };
    if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
        geometry.sx >= minimum
    } else {
        geometry.sy >= minimum
    }
}
fn layout_split_pane(
    window: &mut Window,
    pane: &mut Pane,
    kind: LayoutCellKind,
    mut size: i32,
    flags: i32,
) -> Option<LayoutNodeKey> {
    let full_size = flags & SPAWN_FULLSIZE != 0;
    let before = flags & SPAWN_BEFORE != 0;
    let cell = if full_size {
        window
            .layout_root()
            .expect("layout window must have a root")
    } else {
        pane.layout_cell()
            .expect("pane must have a layout cell")
    };
    let geometry = window
        .layout
        .geometry(cell);
    if !layout_split_check_space(window, pane, cell, kind) {
        return None;
    }
    let (size1, size2, saved_size) = window
        .layout
        .split_sizes(cell, size, before, kind);
    let new_size = if before { size2 } else { size1 };
    if full_size && !layout_set_size_check(window, cell, kind, new_size as i32) {
        return None;
    }
    let parent = window
        .layout
        .parent(cell);
    let mut resize_first = false;
    let new_cell = if let Some(parent) = parent {
        if window
            .layout
            .kind(parent)
            == kind
        {
            let new_cell = window
                .layout
                .create(Some(parent));
            if before {
                window
                    .layout
                    .insert_before(cell, new_cell);
            } else {
                window
                    .layout
                    .insert_after(cell, new_cell);
            }
            new_cell
        } else {
            let parent = layout_replace_with_node(window, cell, kind);
            let new_cell = window
                .layout
                .create(Some(parent));
            if before {
                window
                    .layout
                    .prepend(parent, new_cell);
            } else {
                window
                    .layout
                    .append(parent, new_cell);
            }
            new_cell
        }
    } else if full_size
        && window
            .layout
            .kind(cell)
            == kind
    {
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            window
                .layout
                .set_width(cell, new_size);
            layout_resize_child_cells(window, cell);
            window
                .layout
                .set_width(cell, saved_size);
        } else {
            window
                .layout
                .set_height(cell, new_size);
            layout_resize_child_cells(window, cell);
            window
                .layout
                .set_height(cell, saved_size);
        }
        resize_first = true;
        let new_cell = window
            .layout
            .create(Some(cell));
        size = (saved_size as i64 - 1 - new_size as i64) as i32;
        if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            window
                .layout
                .set_size(new_cell, size as u32, geometry.sy, 0, 0);
        } else {
            window
                .layout
                .set_size(new_cell, geometry.sx, size as u32, 0, 0);
        }
        if before {
            window
                .layout
                .prepend(cell, new_cell);
        } else {
            window
                .layout
                .append(cell, new_cell);
        }
        new_cell
    } else {
        let parent = layout_replace_with_node(window, cell, kind);
        let new_cell = window
            .layout
            .create(Some(parent));
        if before {
            window
                .layout
                .prepend(parent, new_cell);
        } else {
            window
                .layout
                .append(parent, new_cell);
        }
        new_cell
    };
    let (first, second) = if before { (new_cell, cell) } else { (cell, new_cell) };
    if !resize_first && kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
        window
            .layout
            .set_size(first, size1, geometry.sy, geometry.xoff, geometry.yoff);
        let first_width = window
            .layout
            .geometry(first)
            .sx;
        window
            .layout
            .set_size(
                second,
                size2,
                geometry.sy,
                (geometry.xoff as i64 + first_width as i64 + 1) as i32,
                geometry.yoff,
            );
    } else if !resize_first && kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
        window
            .layout
            .set_size(first, geometry.sx, size1, geometry.xoff, geometry.yoff);
        let first_height = window
            .layout
            .geometry(first)
            .sy;
        window
            .layout
            .set_size(
                second,
                geometry.sx,
                size2,
                geometry.xoff,
                (geometry.yoff as i64 + first_height as i64 + 1) as i32,
            );
    }
    if full_size {
        if !resize_first {
            layout_resize_child_cells(window, cell);
        }
        layout_fix_offsets(window);
    } else {
        window
            .layout
            .make_leaf(cell, pane.model_key());
        pane.set_layout_cell(Some(cell));
    }
    Some(new_cell)
}
pub fn layout_floating_pane(
    window: &mut Window,
    pane: Option<&Pane>,
    geometry: LayoutGeometry,
) -> LayoutNodeKey {
    let cell = if let Some(pane) = pane {
        pane.layout_cell()
            .expect("pane must have a layout cell")
    } else {
        window
            .layout_root()
            .expect("layout window must have a root")
    };
    let parent = match window
        .layout
        .parent(cell)
    {
        Some(parent) => parent,
        None => {
            let parent = window
                .layout
                .create(None);
            window
                .layout
                .make_node(parent, LayoutCellKind::LAYOUT_TOPBOTTOM);
            window
                .layout
                .set_geometry(
                    parent,
                    window
                        .layout
                        .geometry(cell),
                );
            window
                .layout
                .prepend(parent, cell);
            window.set_layout_root(Some(parent));
            parent
        }
    };
    let new_cell = window
        .layout
        .create(Some(parent));
    window
        .layout
        .insert_after(cell, new_cell);
    window
        .layout
        .set_floating(new_cell, true);
    window
        .layout
        .set_geometry(new_cell, geometry);
    new_cell
}
pub unsafe fn layout_close_pane(pane_pointer: *mut Pane) {
    let pane = &mut *pane_pointer;
    let Some(cell) = pane.layout_cell() else {
        return;
    };
    let window_pointer = pane.window();
    let window = &mut *window_pointer;
    let mut root = window.layout_root();
    layout_destroy_cell(window, cell, &mut root);
    window.set_layout_root(root);
    pane.set_layout_cell(None);
    if root.is_some() {
        layout_fix_offsets(window);
        layout_fix_panes(window, None);
    }
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *window_pointer)));
}
pub fn layout_spread_cell(window: &mut Window, parent: LayoutNodeKey) -> i32 {
    let root = window.layout_root();
    let mut number = 0;
    for &cell in window
        .layout
        .children(parent)
    {
        number += u32::from(
            window
                .layout
                .is_tiled(cell),
        );
    }
    if number <= 1 {
        return 0;
    }
    let window_pointer = window as *mut Window;
    // SAFETY: the borrowed window is live and the status query only reads it.
    let pane_status = unsafe { window_get_pane_status(window_pointer) };
    let mut size = match window
        .layout
        .kind(parent)
    {
        LayoutCellKind::LAYOUT_LEFTRIGHT => {
            window
                .layout
                .geometry(parent)
                .sx
        }
        LayoutCellKind::LAYOUT_TOPBOTTOM => {
            let height = window
                .layout
                .geometry(parent)
                .sy;
            if window
                .layout
                .add_horizontal_border_for_root(root, parent, pane_status)
            {
                height - 1
            } else {
                height
            }
        }
        _ => return 0,
    };
    if size < number - 1 {
        return 0;
    }
    size -= number - 1;
    let each = size / number;
    if each == 0 {
        return 0;
    }
    let mut remainder = size % number;
    let mut changed = false;
    let children = window
        .layout
        .children(parent)
        .to_vec();
    for cell in children {
        if !window
            .layout
            .is_tiled(cell)
        {
            continue;
        }
        let change = if window
            .layout
            .kind(parent)
            == LayoutCellKind::LAYOUT_LEFTRIGHT
        {
            let mut change = size_delta(
                each,
                window
                    .layout
                    .geometry(cell)
                    .sx,
            );
            if remainder > 0 {
                change += 1;
                remainder -= 1;
            }
            layout_resize_adjust(window, cell, LayoutCellKind::LAYOUT_LEFTRIGHT, change);
            change
        } else {
            let mut height = if window
                .layout
                .add_horizontal_border_for_root(root, cell, pane_status)
            {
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
                window
                    .layout
                    .geometry(cell)
                    .sy,
            );
            layout_resize_adjust(window, cell, LayoutCellKind::LAYOUT_TOPBOTTOM, change);
            change
        };
        changed |= change != 0;
    }
    changed as i32
}
pub fn layout_spread_out(pane: &Pane) {
    let window_pointer = pane.window();
    // SAFETY: the pane's registered window remains live during this operation.
    let window = unsafe { &mut *window_pointer };
    let cell = pane
        .layout_cell()
        .expect("pane must have a layout cell");
    let Some(mut parent) = window
        .layout
        .parent(cell)
    else {
        return;
    };
    loop {
        if layout_spread_cell(window, parent) != 0 {
            layout_fix_offsets(window);
            layout_fix_panes(window, None);
            break;
        }
        let Some(next_parent) = window
            .layout
            .parent(parent)
        else {
            break;
        };
        parent = next_parent;
    }
}
pub unsafe fn layout_get_tiled_cell(
    item: QueueItemId,
    args_pointer: *mut Args,
    window_pointer: *mut Window,
    pane_pointer: *mut Pane,
    flags: i32,
    cause_pointer: *mut *mut c_char,
) -> Option<LayoutNodeKey> {
    // SAFETY: the command owns its arguments for the duration of layout selection.
    let arguments = &*args_pointer;
    if window_pane_is_floating(pane_pointer) != 0 {
        *cause_pointer = xstrdup(c"can't split a floating pane".as_ptr());
        return None;
    }
    let kind = if flags & SPAWN_HORIZONTAL != 0 {
        LayoutCellKind::LAYOUT_LEFTRIGHT
    } else {
        LayoutCellKind::LAYOUT_TOPBOTTOM
    };
    let mut current_value = 0;
    if arguments.flag_count(b'l') != 0 || arguments.flag_count(b'p') != 0 {
        let window = &*window_pointer;
        let pane = &*pane_pointer;
        if flags & SPAWN_FULLSIZE != 0 {
            if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                current_value = window.sy;
            } else {
                current_value = window.sx;
            }
        } else if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            current_value = pane.sy;
        } else {
            current_value = pane.sx;
        }
    }
    let model = (*window_pointer)
        .model
        .expect("layout window has no core owner");
    let mut size = -1;
    let mut error: *mut c_char = ptr::null_mut();
    if arguments.flag_count(b'l') != 0 {
        size = args_percentage_and_expand(
            model,
            args_pointer,
            b'l',
            0,
            INT_MAX as i64,
            current_value as i64,
            item,
            &raw mut error,
        ) as i32;
    } else if arguments.flag_count(b'p') != 0 {
        size = args_strtonum_and_expand(model, args_pointer, b'p', 0, 100, item, &raw mut error) as i32;
        if error.is_null() {
            size = (current_value * size as u32 / 100) as i32;
        }
    }
    if !error.is_null() {
        let message = build_c_string_or_fatal(|message| {
            message.bytes(b"invalid tiled geometry ");
            message.c_str(error);
        });
        *cause_pointer = xmemdup(
            message
                .as_ptr()
                .cast(),
            message
                .as_bytes()
                .len(),
        );
        free(error.cast());
        return None;
    }
    if window_active_pane_is_over_zoom(window_pointer) != 0 {
        window_push_zoom(window_pointer, 0, 1);
    } else {
        window_push_zoom(window_pointer, 1, flags & SPAWN_ZOOM);
    }
    let window = &mut *window_pointer;
    let pane = &mut *pane_pointer;
    let cell = layout_split_pane(window, pane, kind, size, flags);
    if cell.is_none() {
        *cause_pointer = xstrdup(c"no space for a new pane".as_ptr());
    }
    cell
}
pub unsafe fn layout_get_floating_cell(
    item: QueueItemId,
    args_pointer: *mut Args,
    lines: PaneBorderLines,
    window_pointer: *mut Window,
    pane_pointer: *mut Pane,
    flags: i32,
    cause_pointer: *mut *mut c_char,
) -> Option<LayoutNodeKey> {
    let mut floating_geometry = LayoutGeometry {
        sx: UINT_MAX,
        sy: UINT_MAX,
        xoff: INT_MAX,
        yoff: INT_MAX,
    };
    if flags & SPAWN_SPLIT != 0 {
        // Only splitting reads the target's cell; a pane hidden by zoom has none and is not split here.
        let pane = &*pane_pointer;
        let cell = pane
            .layout_cell()
            .expect("split target pane must have a layout cell");
        let window = &mut *window_pointer;
        if layout_split_floating_cell(window, cell, &mut floating_geometry, lines, flags, cause_pointer) != 0 {
            return None;
        }
    } else if layout_floating_args_parse(
        item,
        args_pointer,
        lines,
        window_pointer,
        &raw mut floating_geometry,
        cause_pointer,
    ) != 0
    {
        return None;
    }
    let pane_window = (*pane_pointer).window();
    if flags & SPAWN_FLOATOVERZOOM != 0 {
        window_push_zoom(pane_window, 0, 1);
    } else if window_active_pane_is_over_zoom(window_pointer) != 0 {
        window_push_zoom(pane_window, 0, 1);
    } else {
        window_push_zoom(pane_window, 1, flags & SPAWN_ZOOM);
    }
    let window = &mut *window_pointer;
    let pane = &*pane_pointer;
    Some(layout_floating_pane(window, Some(pane), floating_geometry))
}
pub unsafe fn layout_floating_args_parse(
    item: QueueItemId,
    args_pointer: *mut Args,
    lines: PaneBorderLines,
    window_pointer: *mut Window,
    geometry_pointer: *mut LayoutGeometry,
    cause_pointer: *mut *mut c_char,
) -> i32 {
    // SAFETY: the command owns its arguments for the duration of geometry parsing.
    let arguments = &*args_pointer;
    let geometry = &mut *geometry_pointer;
    let model = (*window_pointer)
        .model
        .expect("layout window has no core owner");
    let window_width = (*window_pointer).sx;
    let window_height = (*window_pointer).sy;
    let mut width = if geometry.sx == UINT_MAX {
        window_width / 2
    } else {
        geometry.sx
    } as i32;
    let mut height = if geometry.sy == UINT_MAX {
        window_height / 4
    } else {
        geometry.sy
    } as i32;
    let mut x_offset = geometry.xoff;
    let mut y_offset = geometry.yoff;
    let mut error: *mut c_char = ptr::null_mut();
    let position_error = |error| {
        build_c_string_or_fatal(|message| {
            message.bytes(b"position ");
            message.c_str(error);
        })
    };
    if arguments.flag_count(b'x') != 0 {
        width = args_percentage_and_expand(
            model,
            args_pointer,
            b'x',
            0,
            PANE_MAXIMUM as i64,
            window_width as i64,
            item,
            &raw mut error,
        ) as i32;
        if !error.is_null() {
            let message = position_error(error);
            *cause_pointer = xmemdup(
                message
                    .as_ptr()
                    .cast(),
                message
                    .as_bytes()
                    .len(),
            );
            free(error.cast());
            return -1;
        }
        if lines != PaneBorderLines::PANE_LINES_NONE {
            width -= 2;
        }
    }
    if arguments.flag_count(b'y') != 0 {
        height = args_percentage_and_expand(
            model,
            args_pointer,
            b'y',
            0,
            PANE_MAXIMUM as i64,
            window_height as i64,
            item,
            &raw mut error,
        ) as i32;
        if !error.is_null() {
            let message = position_error(error);
            *cause_pointer = xmemdup(
                message
                    .as_ptr()
                    .cast(),
                message
                    .as_bytes()
                    .len(),
            );
            free(error.cast());
            return -1;
        }
        if lines != PaneBorderLines::PANE_LINES_NONE {
            height -= 2;
        }
    }
    if arguments.flag_count(b'X') != 0 {
        x_offset = args_percentage_and_expand(
            model,
            args_pointer,
            b'X',
            -width as i64,
            window_width as i64,
            window_width as i64,
            item,
            &raw mut error,
        ) as i32;
        if !error.is_null() {
            let message = position_error(error);
            *cause_pointer = xmemdup(
                message
                    .as_ptr()
                    .cast(),
                message
                    .as_bytes()
                    .len(),
            );
            free(error.cast());
            return -1;
        }
    }
    if arguments.flag_count(b'Y') != 0 {
        y_offset = args_percentage_and_expand(
            model,
            args_pointer,
            b'Y',
            -height as i64,
            window_height as i64,
            window_height as i64,
            item,
            &raw mut error,
        ) as i32;
        if !error.is_null() {
            let message = position_error(error);
            *cause_pointer = xmemdup(
                message
                    .as_ptr()
                    .cast(),
                message
                    .as_bytes()
                    .len(),
            );
            free(error.cast());
            return -1;
        }
    }
    let window = &mut *window_pointer;
    if x_offset == INT_MAX {
        if window.last_new_pane_x == 0 {
            x_offset = 4;
        } else {
            x_offset = (window.last_new_pane_x + 4) as i32;
            if window.last_new_pane_x > window.sx {
                x_offset = 4;
            }
        }
        window.last_new_pane_x = x_offset as u32;
    } else if arguments.flag_count(b'X') != 0 && lines != PaneBorderLines::PANE_LINES_NONE {
        x_offset += 1;
    }
    if y_offset == INT_MAX {
        if window.last_new_pane_y == 0 {
            y_offset = 2;
        } else {
            y_offset = (window.last_new_pane_y + 2) as i32;
            if window.last_new_pane_y > window.sy {
                y_offset = 2;
            }
        }
        window.last_new_pane_y = y_offset as u32;
    } else if arguments.flag_count(b'Y') != 0 && lines != PaneBorderLines::PANE_LINES_NONE {
        y_offset += 1;
    }
    if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&width) {
        *cause_pointer = xstrdup(c"invalid width".as_ptr());
        return -1;
    }
    if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&height) {
        *cause_pointer = xstrdup(c"invalid height".as_ptr());
        return -1;
    }
    geometry.sx = width as u32;
    geometry.sy = height as u32;
    geometry.xoff = x_offset;
    geometry.yoff = y_offset;
    0
}
fn layout_split_floating_cell(
    window: &mut Window,
    cell: LayoutNodeKey,
    out: &mut LayoutGeometry,
    lines: PaneBorderLines,
    flags: i32,
    cause: *mut *mut c_char,
) -> i32 {
    let mut old = window
        .layout
        .geometry(cell);
    let mut new = old;
    let top_border = 1;
    let bottom_border = window.sy as i32 - 1;
    let left_border = 3;
    let right_border = window.sx as i32 - 3;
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
    if flags & SPAWN_HORIZONTAL != 0 {
        if flags & SPAWN_BEFORE != 0 {
            new.xoff -= old.sx as i32 + 2 * pane_border;
        } else {
            new.xoff += old.sx as i32 + 2 * pane_border;
        }
    } else if flags & SPAWN_BEFORE != 0 {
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
    if flags & SPAWN_FULLSIZE != 0 {
        if flags & SPAWN_HORIZONTAL != 0 {
            new.yoff = top_border + pane_border;
            new.sy = (bottom_border - top_border - 2 * pane_border) as u32;
            if flags & SPAWN_BEFORE != 0 {
                new.xoff = left_border + pane_border;
                new.sx = (old.xoff - new.xoff - 2 * pane_border) as u32;
            } else {
                new.sx = (right_border - new.xoff - pane_border) as u32;
            }
        } else {
            new.xoff = left_border + pane_border;
            new.sx = (right_border - left_border - 2 * pane_border) as u32;
            if flags & SPAWN_BEFORE != 0 {
                new.yoff = top_border + pane_border;
                new.sy = (old.yoff - new.yoff - 2 * pane_border) as u32;
            } else {
                new.sy = (bottom_border - new.yoff - pane_border) as u32;
            }
        }
    }
    if new.sx < PANE_MINIMUM as u32
        || new.sy < PANE_MINIMUM as u32
        || old.sx < PANE_MINIMUM as u32
        || old.sy < PANE_MINIMUM as u32
    {
        // SAFETY: cause is the caller-provided error output.
        unsafe { *cause = xstrdup(c"no space for a new pane".as_ptr()) };
        return -1;
    }
    window
        .layout
        .set_geometry(cell, old);
    *out = new;
    0
}
pub fn layout_remove_tile(window: &mut Window, cell: LayoutNodeKey) -> i32 {
    if layout_remove_tile_key(window, cell) { 0 } else { -1 }
}
pub fn layout_insert_tile(window: &mut Window, cell: LayoutNodeKey) -> i32 {
    if window
        .layout
        .is_tiled(cell)
    {
        return -1;
    }
    let Some(parent) = window
        .layout
        .parent(cell)
    else {
        window
            .layout
            .set_size(cell, window.sx, window.sy, 0, 0);
        return 0;
    };
    let mut kind = window
        .layout
        .kind(parent);
    let mut size;
    if let Some(neighbour) = window
        .layout
        .neighbour(cell)
    {
        let tiled = window
            .layout
            .first_tiled(neighbour)
            .expect("layout neighbour must contain a tiled pane");
        let pane_pointer = window
            .layout
            .pane(tiled);
        // SAFETY: the tiled leaf resolves to a live pane for this window operation.
        let pane = unsafe { &*pane_pointer };
        if !layout_split_check_space(window, pane, neighbour, kind) {
            return -1;
        }
        let (first, second, _) = window
            .layout
            .split_sizes(neighbour, -1, false, kind);
        layout_resize_set_size(window, cell, kind, first);
        layout_resize_set_size(window, neighbour, kind, second);
    } else {
        layout_insert_tile(window, parent);
        let geometry = window
            .layout
            .geometry(parent);
        size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx
        } else {
            geometry.sy
        };
        layout_resize_set_size(window, cell, kind, size);
    }
    let parent_geometry = window
        .layout
        .geometry(parent);
    if window
        .layout
        .kind(parent)
        == LayoutCellKind::LAYOUT_LEFTRIGHT
    {
        size = parent_geometry.sy;
        kind = LayoutCellKind::LAYOUT_TOPBOTTOM;
    } else {
        size = parent_geometry.sx;
        kind = LayoutCellKind::LAYOUT_LEFTRIGHT;
    }
    layout_resize_set_size(window, cell, kind, size);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::window_empty;

    #[test]
    fn missing_layout_root_does_not_add_a_horizontal_border() {
        let mut tree = LayoutTree::default();
        let cell = tree.create(None);

        assert!(!tree.add_horizontal_border_for_root(None, cell, PANE_STATUS_TOP));
    }

    #[test]
    fn fixing_panes_in_an_empty_window_is_a_noop() {
        let mut window = window_empty();

        layout_fix_panes(&mut window, None);
    }

    #[test]
    fn resizing_a_rootless_candidate_cell_matches_pointer_layout_adjustment() {
        let mut window = window_empty();
        let cell = window
            .layout
            .create(None);
        window
            .layout
            .set_size(cell, 10, 5, 0, 0);

        layout_resize_adjust(&mut window, cell, LayoutCellKind::LAYOUT_LEFTRIGHT, 2);

        assert_eq!(
            window
                .layout
                .geometry(cell)
                .sx,
            12
        );
    }
}
