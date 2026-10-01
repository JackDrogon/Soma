use super::*;
use crate::mux::model::ModelRegistry;

pub struct Window {
    pub id: WindowId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<WindowKey>,
    pub(crate) destroyed: bool,
    pub(super) pending_lifecycle: Option<Box<WindowPendingLifecycle>>,
    pub latest: Option<ClientKey>,
    pub name: BString,
    pub(crate) name_deadline_order: Option<DeadlineDispatchOrder>,
    pub name_time: timeval,
    pub(crate) silence_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) offset_deadline_order: Option<DeadlineDispatchOrder>,
    pub activity_time: timeval,
    pub creation_time: timeval,
    pub(super) active: Option<PaneKey>,
    pub(super) modal: Option<PaneKey>,
    pub(super) modal_last: Option<PaneKey>,
    pub(super) was_zoomed: Option<PaneKey>,
    pub last_panes: Vec<PaneKey>,
    pub z_order: Vec<PaneKey>,
    pub panes: Vec<PaneKey>,
    pub lastlayout: i32,
    pub layout: LayoutTree,
    pub layout_root: Option<LayoutNodeKey>,
    zoom: ZoomState,
    pub old_layout: Option<BString>,
    pub sx: u32,
    pub sy: u32,
    pub manual_sx: u32,
    pub manual_sy: u32,
    pub xpixel: u32,
    pub ypixel: u32,
    pub new_sx: u32,
    pub new_sy: u32,
    pub new_xpixel: u32,
    pub new_ypixel: u32,
    pub redraw_scene_generation: u64,
    pub menu: Option<Box<MenuState>>,
    pub menu_last_px: u32,
    pub menu_last_py: u32,
    pub last_new_pane_x: u32,
    pub last_new_pane_y: u32,
    pub sb: i32,
    pub sb_pos: i32,
    pub inside_cell: Cell,
    pub outside_cell: Cell,
    pub flags: i32,
    pub(crate) alerts_queued: bool,
    pub options: Box<OptionStore>,
    pub winlinks: Vec<WinLinkKey>,
}

impl Window {
    pub(super) fn empty() -> Self {
        Self {
            id: WindowId::new(0),
            model: None,
            key: None,
            destroyed: false,
            pending_lifecycle: None,
            latest: None,
            name: BString::default(),
            name_deadline_order: None,
            name_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            silence_deadline_order: None,
            offset_deadline_order: None,
            activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            creation_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            active: None,
            modal: None,
            modal_last: None,
            was_zoomed: None,
            last_panes: Vec::new(),
            z_order: Vec::new(),
            panes: Vec::new(),
            lastlayout: 0,
            layout: LayoutTree::default(),
            layout_root: None,
            zoom: ZoomState::default(),
            old_layout: None,
            sx: 0,
            sy: 0,
            manual_sx: 0,
            manual_sy: 0,
            xpixel: 0,
            ypixel: 0,
            new_sx: 0,
            new_sy: 0,
            new_xpixel: 0,
            new_ypixel: 0,
            redraw_scene_generation: 0,
            menu: None,
            menu_last_px: 0,
            menu_last_py: 0,
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            sb: 0,
            sb_pos: 0,
            inside_cell: Cell::ZEROED,
            outside_cell: Cell::ZEROED,
            flags: 0,
            alerts_queued: false,
            options: Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
            winlinks: Vec::new(),
        }
    }

    /// Borrows the window-owned tree for APIs that still use raw option handles.
    pub fn options(&self) -> *mut OptionStore {
        ptr::from_ref(
            self.options
                .as_ref(),
        )
        .cast_mut()
    }

    #[inline]
    pub(crate) fn layout_root(&self) -> Option<LayoutNodeKey> {
        self.layout_root
    }

    #[inline]
    pub(crate) fn set_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.layout_root = root;
    }

    /// Replaces the split nodes while retaining pane leaves for a preset arrangement.
    pub(crate) fn new_arranged_root(
        &mut self,
        core: &CoreState,
        kind: LayoutCellKind,
        width: u32,
        height: u32,
    ) -> LayoutNodeKey {
        self.clear_layout(core, true);
        let root = self
            .layout
            .create(None);
        self.layout
            .make_node(root, kind);
        self.layout
            .set_size(root, width, height, 0, 0);
        self.set_layout_root(Some(root));
        root
    }

    /// Removes the current layout, optionally retaining pane leaves for rearrangement.
    pub(crate) fn clear_layout(&mut self, core: &CoreState, only_nodes: bool) {
        if self
            .layout_root()
            .is_none()
        {
            return;
        }
        let detached_panes = self.remove_layout(only_nodes);
        if !only_nodes {
            // Leaf teardown re-enters the registry; rearranging only nodes does not.
            LayoutTree::clear_pane_cells(core, &detached_panes);
        }
    }

    /// Detaches layout nodes; the caller clears returned pane cells after releasing the window borrow.
    pub(crate) fn remove_layout(&mut self, only_nodes: bool) -> Vec<PaneKey> {
        let Some(root) = self.layout_root() else {
            return Vec::new();
        };
        let mut detached_panes = Vec::new();
        self.layout
            .remove_subtree(root, only_nodes, &mut detached_panes);
        if only_nodes {
            return Vec::new();
        }
        self.set_layout_root(None);
        detached_panes
    }

    /// Whether any pane still owns a process endpoint with a live descriptor.
    pub(crate) fn has_running_pane(&self, registry: &ModelRegistry) -> bool {
        self.pane_keys()
            .any(|key| {
                let pane = registry
                    .pane(key)
                    .expect("window pane is registered");
                pane.endpoint()
                    .is_some_and(|endpoint| {
                        endpoint
                            .descriptor()
                            .is_some()
                    })
            })
    }

    #[inline]
    pub(crate) fn saved_layout_root(&self) -> Option<LayoutNodeKey> {
        self.zoom
            .saved_root()
    }

    #[inline]
    pub(crate) fn set_saved_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.zoom
            .save_layout(root);
    }

    pub(super) fn restore_zoom_layout_root(&mut self) {
        self.layout_root = self
            .zoom
            .restore_layout();
    }

    // Resolve through pane storage, not window membership: teardown may retain a detached pane.
    pub(super) fn selected_pane(&self, key: Option<PaneKey>) -> *mut Pane {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        resolve_mode_pane(self.model(), Some(key))
    }

    /// Returns the stored active-pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn active_key(&self) -> Option<PaneKey> {
        self.active
    }

    /// The role handle of this registered window.
    pub(crate) fn model(&self) -> ModelHandle {
        self.model
            .expect("registered window has no model owner")
    }

    /// Names this registered window as the start of an option lookup.
    pub(crate) fn option_owner(&self) -> OptionOwner {
        OptionOwner::Window(
            self.key
                .expect("registered window has no model key"),
        )
    }

    /// Returns the selected pane, including one retained after detachment.
    #[inline]
    pub fn active(&self) -> *mut Pane {
        self.selected_pane(self.active_key())
    }

    /// Updates only the selection; notification and focus are handled by window_set_active_pane.
    #[inline]
    pub fn set_active(&mut self, pane: Option<PaneKey>) {
        self.active = pane;
    }

    /// Returns the stored modal-pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn modal_key(&self) -> Option<PaneKey> {
        self.modal
    }

    /// Returns the modal pane while its storage is retained.
    #[inline]
    pub fn modal(&self) -> *mut Pane {
        self.selected_pane(self.modal_key())
    }

    /// Installs a modal pane while remembering the previous selection without registry lookups.
    pub(crate) fn begin_modal(&mut self, pane: PaneKey) {
        self.modal_last = self.active;
        self.modal = Some(pane);
    }

    /// Returns the stored zoom-target key without checking whether it still resolves.
    #[inline]
    pub(crate) fn was_zoomed_key(&self) -> Option<PaneKey> {
        self.was_zoomed
    }

    pub(crate) fn move_pane_in_z_order(&mut self, key: PaneKey, index: usize) {
        let order = &mut self.z_order;
        let previous = order
            .iter()
            .position(|&candidate| candidate == key)
            .expect("pane not in z order");
        order.remove(previous);
        order.insert(index.min(order.len()), key);
    }

    pub(crate) fn pane_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.panes
            .iter()
            .copied()
    }

    pub(crate) fn z_order_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.z_order
            .iter()
            .copied()
    }

    pub(crate) fn history_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.last_panes
            .iter()
            .copied()
    }

    pub(crate) fn ordered_pane_neighbor(
        &self,
        order: &[PaneKey],
        key: PaneKey,
        forward: bool,
    ) -> Option<PaneKey> {
        let index = order
            .iter()
            .position(|&candidate| candidate == key)?;
        let neighbor = if forward { index + 1 } else { index.checked_sub(1)? };
        let key = *order.get(neighbor)?;
        self.panes
            .contains(&key)
            .then_some(key)
    }

    pub(crate) fn pane_at_index(&self, index: u32, base: u32) -> Option<PaneKey> {
        let offset = index.checked_sub(base)?;
        self.panes
            .get(offset as usize)
            .copied()
    }

    pub(crate) fn pane_index(&self, key: PaneKey, base: u32) -> Option<u32> {
        let index = self
            .panes
            .iter()
            .position(|&candidate| candidate == key)?;
        Some(base + index as u32)
    }

    pub(crate) fn advance_pane(&self, mut key: PaneKey, count: u32, forward: bool) -> PaneKey {
        for _ in 0..count {
            key = match self.ordered_pane_neighbor(&self.panes, key, forward) {
                Some(key) => key,
                None => {
                    let mut panes = self.pane_keys();
                    if forward { panes.next() } else { panes.next_back() }.expect("cycling an empty window")
                }
            };
        }
        key
    }

    pub(super) fn pane_is_floating(&self, pane: &Pane) -> bool {
        match pane.layout_cell() {
            Some(cell) => self
                .layout
                .is_floating(cell),
            None => false,
        }
    }

    pub(crate) fn count_panes(&self, registry: &ModelRegistry, with_floating: bool) -> usize {
        self.pane_keys()
            .filter(|&key| {
                with_floating
                    || !self.pane_is_floating(
                        registry
                            .pane(key)
                            .expect("ordered pane disappeared"),
                    )
            })
            .count()
    }

    pub(crate) fn resize_geometry(&mut self, width: u32, height: u32) {
        self.sx = width;
        self.sy = height;
    }

    pub(crate) fn has_pane(&self, key: PaneKey) -> bool {
        self.panes
            .contains(&key)
    }

    pub(crate) fn adjacent_pane(
        &self,
        registry: &ModelRegistry,
        pane: &Pane,
        direction: Direction,
        status: PaneStatus,
    ) -> Option<PaneKey> {
        let geometry = pane.full_geometry(self, registry);
        let (edge, start, end) = match direction {
            Direction::Up => {
                let edge = match (
                    status,
                    geometry
                        .origin
                        .y,
                ) {
                    (PaneStatus::Top, 1) => self.sy as i32 + 1,
                    (PaneStatus::Bottom, 0) => self.sy as i32,
                    (PaneStatus::Top | PaneStatus::Bottom, y) => y,
                    (_, 0) => self.sy as i32 + 1,
                    (_, y) => y,
                };
                (
                    edge,
                    geometry
                        .origin
                        .x,
                    geometry
                        .origin
                        .x
                        + geometry
                            .size
                            .width as i32,
                )
            }
            Direction::Down => {
                let mut edge = geometry
                    .origin
                    .y
                    + geometry
                        .size
                        .height as i32
                    + 1;
                let limit = self.sy as i32 - i32::from(status == PaneStatus::Bottom);
                if edge >= limit {
                    edge = i32::from(status == PaneStatus::Top);
                }
                // Down/right use the pane interior, not its scrollbar-expanded range.
                (edge, pane.xoff, pane.xoff + pane.sx as i32)
            }
            Direction::Left => {
                let edge = if geometry
                    .origin
                    .x
                    == 0
                {
                    self.sx as i32 + 1
                } else {
                    geometry
                        .origin
                        .x
                };
                (
                    edge,
                    geometry
                        .origin
                        .y,
                    geometry
                        .origin
                        .y
                        + geometry
                            .size
                            .height as i32,
                )
            }
            Direction::Right => {
                let edge = geometry
                    .origin
                    .x
                    + geometry
                        .size
                        .width as i32
                    + 1;
                let edge = if edge >= self.sx as i32 { 0 } else { edge };
                (edge, pane.yoff, pane.yoff + pane.sy as i32)
            }
        };
        let mut best = None;
        for key in self.pane_keys() {
            if key == pane.model_key() {
                continue;
            }
            let candidate = registry
                .pane(key)
                .expect("ordered pane disappeared");
            let geometry = candidate.full_geometry(self, registry);
            let (candidate_edge, candidate_start, candidate_end) = match direction {
                Direction::Up => (
                    geometry
                        .origin
                        .y
                        + geometry
                            .size
                            .height as i32
                        + 1,
                    geometry
                        .origin
                        .x,
                    geometry
                        .origin
                        .x
                        + geometry
                            .size
                            .width as i32
                        - 1,
                ),
                Direction::Down => (
                    geometry
                        .origin
                        .y,
                    geometry
                        .origin
                        .x,
                    geometry
                        .origin
                        .x
                        + geometry
                            .size
                            .width as i32
                        - 1,
                ),
                Direction::Left => (
                    geometry
                        .origin
                        .x
                        + geometry
                            .size
                            .width as i32
                        + 1,
                    geometry
                        .origin
                        .y,
                    geometry
                        .origin
                        .y
                        + geometry
                            .size
                            .height as i32
                        - 1,
                ),
                Direction::Right => (
                    geometry
                        .origin
                        .x,
                    geometry
                        .origin
                        .y,
                    geometry
                        .origin
                        .y
                        + geometry
                            .size
                            .height as i32
                        - 1,
                ),
            };
            let overlaps = candidate_start < start && candidate_end > end
                || candidate_start >= start && candidate_start <= end
                || candidate_end >= start && candidate_end <= end;
            if candidate_edge != edge || !overlaps {
                continue;
            }
            // Strict comparison preserves the first candidate on activity ties.
            if best.is_none_or(|(_, activity)| candidate.active_point > activity) {
                best = Some((key, candidate.active_point));
            }
        }
        best.map(|(key, _)| key)
    }

    pub(super) fn allows_selection(&self, key: PaneKey) -> bool {
        self.active_key() != Some(key)
            && self
                .modal_key()
                .is_none_or(|modal| modal == key)
    }

    pub(crate) fn target_coordinates(&self, target: CoordinateTarget, status: PaneStatus) -> (u32, u32) {
        let top = u32::from(status == PaneStatus::Top);
        let mut bottom = self.sy - 1;
        if status == PaneStatus::Bottom {
            // A one-row window with a bottom pane border has no interior row.
            bottom = bottom.wrapping_sub(1);
        }
        match target {
            CoordinateTarget::Top => (self.sx / 2, top),
            CoordinateTarget::Bottom => (self.sx / 2, bottom),
            CoordinateTarget::Left => (0, self.sy / 2),
            CoordinateTarget::Right => (self.sx - 1, self.sy / 2),
            CoordinateTarget::TopLeft => (0, top),
            CoordinateTarget::TopRight => (self.sx - 1, top),
            CoordinateTarget::BottomLeft => (0, bottom),
            CoordinateTarget::BottomRight => (self.sx - 1, bottom),
        }
    }

    pub(crate) fn zoomed_pane(&self, registry: &ModelRegistry) -> Option<PaneKey> {
        if self.flags & WINDOW_ZOOMED == 0 {
            return None;
        }
        self.z_order_keys()
            .rev()
            .find(|&key| {
                let pane = registry
                    .pane(key)
                    .expect("ordered pane disappeared");
                pane.layout_cell()
                    .is_some()
                    && !pane.is_floating(&self.layout)
            })
    }

    pub(crate) fn active_pane_is_over_zoom(&self, registry: &ModelRegistry) -> bool {
        self.flags & WINDOW_ZOOMED != 0
            && self
                .active_key()
                .is_some_and(|key| {
                    registry
                        .pane(key)
                        .expect("active pane disappeared")
                        .floats_over_zoom(&self.layout)
                })
    }

    pub(super) fn push_zoom_target(&mut self, always: bool, preserve: bool, target: Option<PaneKey>) {
        if preserve && (always || self.flags & WINDOW_ZOOMED != 0) {
            self.flags |= WINDOW_WASZOOMED;
            self.was_zoomed = target;
        } else {
            self.flags &= !WINDOW_WASZOOMED;
            self.was_zoomed = None;
        }
    }

    pub(crate) fn winlink_keys(&self) -> impl Iterator<Item = WinLinkKey> + '_ {
        self.winlinks
            .iter()
            .copied()
    }

    pub(super) fn remove_winlink_key(&mut self, key: WinLinkKey) {
        let index = self
            .winlinks
            .iter()
            .position(|&candidate| candidate == key)
            .expect("window owns winlink");
        self.winlinks
            .remove(index);
    }
}
