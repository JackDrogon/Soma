use super::*;
use crate::geometry::{Point, Size};
use crate::mux::alerts::AlertFlags;
use crate::mux::model::ModelRegistry;
use crate::mux::names::NAME_INTERVAL;
use bstr::{BStr, ByteSlice};
use jiff::{SignedDuration, Timestamp};

bitflags::bitflags! {
    /// Window state bits matching the fixed tmux flags, including the combined alert mask.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct WindowFlags: i32 {
        const BELL = 0x1;
        const ACTIVITY = 0x2;
        const SILENCE = 0x4;
        const ZOOMED = 0x8;
        const WASZOOMED = 0x10;
        const RESIZE = 0x20;
        const ALERTFLAGS = Self::BELL.bits() | Self::ACTIVITY.bits() | Self::SILENCE.bits();
    }
}

impl From<AlertFlags> for WindowFlags {
    fn from(alerts: AlertFlags) -> Self {
        let mut flags = Self::empty();
        flags.set(Self::BELL, alerts.contains(AlertFlags::BELL));
        flags.set(Self::ACTIVITY, alerts.contains(AlertFlags::ACTIVITY));
        flags.set(Self::SILENCE, alerts.contains(AlertFlags::SILENCE));
        flags
    }
}

pub struct Window {
    id: WindowId,
    key: Option<WindowKey>,
    destroyed: bool,
    pending_lifecycle: Option<Box<WindowPendingLifecycle>>,
    latest: Option<ClientKey>,
    name: BString,
    name_deadline_order: Option<DeadlineDispatchOrder>,
    name_time: Timestamp,
    silence_deadline_order: Option<DeadlineDispatchOrder>,
    offset_deadline_order: Option<DeadlineDispatchOrder>,
    activity_time: Timestamp,
    creation_time: Timestamp,
    active: Option<PaneKey>,
    modal: Option<PaneKey>,
    modal_last: Option<PaneKey>,
    was_zoomed: Option<PaneKey>,
    last_panes: Vec<PaneKey>,
    z_order: Vec<PaneKey>,
    panes: Vec<PaneKey>,
    last_layout: Option<usize>,
    layout: LayoutTree,
    layout_root: Option<LayoutNodeKey>,
    zoom: ZoomState,
    old_layout: Option<BString>,
    size: Size,
    manual_size: Size,
    pixels: Size,
    pending_size: Size,
    pending_pixels: Size,
    redraw_scene_generation: u64,
    menu: Option<Box<MenuState>>,
    menu_last_px: u32,
    menu_last_py: u32,
    last_new_pane_x: u32,
    last_new_pane_y: u32,
    scrollbar_mode: ScrollbarMode,
    scrollbar_position: ScrollbarPosition,
    inside_cell: Cell,
    outside_cell: Cell,
    flags: WindowFlags,
    alerts_queued: bool,
    options: Box<OptionStore>,
    winlinks: Vec<WinLinkKey>,
}

impl Window {
    /// Whether scrollbar visibility follows the modal or auto-hide policy.
    pub(crate) fn scrollbar_auto_hides(&self) -> bool {
        matches!(self.scrollbar_mode, ScrollbarMode::Modal | ScrollbarMode::AutoHide)
    }

    /// Handles the name-timer phase without reading another registry object.
    pub(crate) fn handle_name_deadline(&self, due: DueDeadline) {
        let Some(key) = self.key else {
            return;
        };
        if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowName {
            return;
        }
        crate::log_debug!(
            "@{} name timer expired",
            self.id
                .get()
        );
    }

    /// Remaining rename debounce time in microseconds; clock reversal makes the name immediately due.
    pub(crate) fn name_time_remaining(&self, now: Timestamp) -> i64 {
        let elapsed = SignedDuration::from_micros(
            now.as_microsecond()
                - self
                    .name_time
                    .as_microsecond(),
        );
        if elapsed < SignedDuration::ZERO || elapsed.as_micros() > i128::from(NAME_INTERVAL) {
            return 0;
        }
        NAME_INTERVAL - elapsed.as_micros() as i64
    }

    /// Recomputes cell positions after this window's layout structure changes.
    pub(crate) fn fix_layout_offsets(&mut self) {
        let root = self
            .layout_root
            .expect("layout window must have a root");
        self.layout
            .fix_offsets(root);
    }

    // Share the empty state without allocating a throwaway option tree during creation.
    fn with_options(options: Box<OptionStore>) -> Self {
        Self {
            id: WindowId::new(0),
            key: None,
            destroyed: false,
            pending_lifecycle: None,
            latest: None,
            name: BString::default(),
            name_deadline_order: None,
            name_time: Timestamp::UNIX_EPOCH,
            silence_deadline_order: None,
            offset_deadline_order: None,
            activity_time: Timestamp::UNIX_EPOCH,
            creation_time: Timestamp::UNIX_EPOCH,
            active: None,
            modal: None,
            modal_last: None,
            was_zoomed: None,
            last_panes: Vec::new(),
            z_order: Vec::new(),
            panes: Vec::new(),
            last_layout: Some(0),
            layout: LayoutTree::default(),
            layout_root: None,
            zoom: ZoomState::default(),
            old_layout: None,
            size: Size::default(),
            manual_size: Size::default(),
            pixels: Size::default(),
            pending_size: Size::default(),
            pending_pixels: Size::default(),
            redraw_scene_generation: 0,
            menu: None,
            menu_last_px: 0,
            menu_last_py: 0,
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            scrollbar_mode: ScrollbarMode::Off,
            scrollbar_position: ScrollbarPosition::Right,
            inside_cell: Cell::ZEROED,
            outside_cell: Cell::ZEROED,
            flags: WindowFlags::empty(),
            alerts_queued: false,
            options,
            winlinks: Vec::new(),
        }
    }

    /// Initializes window-owned state; registration, activity alerts and notifications stay with the caller.
    /// Deadline orders are supplied in allocation order: silence, name, then offset.
    pub(crate) fn create(
        size: Size,
        pixels: Size,
        orders: (DeadlineDispatchOrder, DeadlineDispatchOrder, DeadlineDispatchOrder),
        options: Box<OptionStore>,
        scrollbar: (ScrollbarMode, ScrollbarPosition),
    ) -> Self {
        let mut window = Self::with_options(options);
        let (silence, name, offset) = orders;
        window.silence_deadline_order = Some(silence);
        window.name_deadline_order = Some(name);
        window.offset_deadline_order = Some(offset);
        window.last_layout = None;
        window.set_size(size);
        window.set_manual_size(size);
        window.set_pixels(Size {
            width: if pixels.width == 0 {
                DEFAULT_XPIXEL as u32
            } else {
                pixels.width
            },
            height: if pixels.height == 0 {
                DEFAULT_YPIXEL as u32
            } else {
                pixels.height
            },
        });
        window.set_scrollbar(scrollbar.0, scrollbar.1);
        window.creation_time = Timestamp::now();
        window
    }

    pub(crate) fn bind(&mut self, id: WindowId, key: WindowKey) {
        self.id = id;
        self.key = Some(key);
    }

    pub(crate) fn layout(&self) -> &LayoutTree {
        &self.layout
    }

    pub(crate) fn layout_mut(&mut self) -> &mut LayoutTree {
        &mut self.layout
    }

    pub(crate) fn options(&self) -> &OptionStore {
        &self.options
    }

    pub(crate) fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    pub(crate) fn menu(&self) -> Option<&MenuState> {
        self.menu
            .as_deref()
    }

    pub(crate) fn menu_mut(&mut self) -> &mut Option<Box<MenuState>> {
        &mut self.menu
    }

    pub(crate) fn install_menu(&mut self, menu: Box<MenuState>) {
        self.menu = Some(menu);
    }

    pub(super) fn pending_lifecycle(&self) -> Option<&WindowPendingLifecycle> {
        self.pending_lifecycle
            .as_deref()
    }

    pub(super) fn pending_lifecycle_mut(&mut self) -> &mut Option<Box<WindowPendingLifecycle>> {
        &mut self.pending_lifecycle
    }

    pub(super) fn start_pending_lifecycle(&mut self, state: WindowPendingLifecycle) {
        self.pending_lifecycle = Some(Box::new(state));
    }

    pub(crate) fn id(&self) -> WindowId {
        self.id
    }

    pub(crate) fn key(&self) -> Option<WindowKey> {
        self.key
    }

    pub(crate) fn name(&self) -> &BStr {
        self.name
            .as_bstr()
    }

    pub(crate) fn activity_time(&self) -> Timestamp {
        self.activity_time
    }

    pub(crate) fn creation_time(&self) -> Timestamp {
        self.creation_time
    }

    pub(crate) fn winlinks(&self) -> &[WinLinkKey] {
        &self.winlinks
    }

    pub(crate) fn destroyed(&self) -> bool {
        self.destroyed
    }

    pub(crate) fn name_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.name_deadline_order
    }

    pub(crate) fn silence_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.silence_deadline_order
    }

    pub(crate) fn offset_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.offset_deadline_order
    }

    pub(crate) fn redraw_scene_generation(&self) -> u64 {
        self.redraw_scene_generation
    }

    pub(crate) fn panes(&self) -> &[PaneKey] {
        &self.panes
    }

    pub(crate) fn z_order(&self) -> &[PaneKey] {
        &self.z_order
    }

    /// Replaces a pane in both orders, swapping positions when both panes belong to this window.
    pub(crate) fn swap_panes(&mut self, from: PaneKey, to: PaneKey) {
        for order in [&mut self.panes, &mut self.z_order] {
            let index = order
                .iter()
                .position(|&key| key == from)
                .expect("ordered swap pane");
            if let Some(other) = order
                .iter()
                .position(|&key| key == to)
            {
                order.swap(index, other);
            } else {
                order[index] = to;
            }
        }
    }

    pub(crate) fn last_panes(&self) -> &[PaneKey] {
        &self.last_panes
    }

    pub(crate) fn last_panes_mut(&mut self) -> &mut Vec<PaneKey> {
        &mut self.last_panes
    }

    pub(crate) fn set_active_key(&mut self, key: Option<PaneKey>) {
        self.set_active(key);
    }

    /// Clears lost-pane references in upstream order; selection and history are committed separately.
    pub(crate) fn forget_pane(&mut self, key: PaneKey) {
        if self.modal_last == Some(key) {
            self.modal_last = None;
        }
        if self.was_zoomed == Some(key) {
            self.was_zoomed = None;
        }
        if self.modal == Some(key) {
            self.modal = None;
            self.modal_last = None;
        }
    }

    pub(crate) fn clear_was_zoomed(&mut self) {
        self.was_zoomed = None;
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn set_size(&mut self, size: Size) {
        self.resize_geometry(size.width, size.height);
    }

    pub(crate) fn manual_size(&self) -> Size {
        self.manual_size
    }

    pub(crate) fn set_manual_size(&mut self, size: Size) {
        self.manual_size = size;
    }

    pub(crate) fn pixels(&self) -> Size {
        self.pixels
    }

    pub(crate) fn set_pixels(&mut self, pixels: Size) {
        self.pixels = pixels;
    }

    pub(crate) fn request_resize(&mut self, size: Size, pixels: Size) {
        self.pending_size = size;
        self.pending_pixels = pixels;
        self.flags
            .insert(WindowFlags::RESIZE);
    }

    pub(crate) fn pending_resize(&self) -> Option<(Size, Size)> {
        if !self
            .flags()
            .contains(WindowFlags::RESIZE)
        {
            return None;
        }
        Some((self.pending_size, self.pending_pixels))
    }

    pub(crate) fn finish_resize(&mut self) {
        self.flags
            .remove(WindowFlags::RESIZE);
    }

    pub(crate) fn note_split_offset(&mut self, kind: LayoutCellKind, offset: u32) {
        match kind {
            LayoutCellKind::LAYOUT_LEFTRIGHT => self.last_new_pane_x = offset,
            LayoutCellKind::LAYOUT_TOPBOTTOM => self.last_new_pane_y = offset,
            _ => unreachable!("split offset requires an axis"),
        }
    }

    pub(crate) fn last_new_pane(&self) -> Point {
        Point {
            x: self.last_new_pane_x,
            y: self.last_new_pane_y,
        }
    }

    pub(crate) fn flags(&self) -> WindowFlags {
        self.flags
    }

    pub(crate) fn set_zoomed(&mut self, zoomed: bool) {
        self.flags
            .set(WindowFlags::ZOOMED, zoomed);
    }

    pub(crate) fn clear_was_zoomed_flag(&mut self) {
        self.flags
            .remove(WindowFlags::WASZOOMED);
    }

    pub(crate) fn add_alerts(&mut self, flags: AlertFlags) {
        self.flags
            .insert(WindowFlags::from(flags));
    }

    pub(crate) fn clear_alerts(&mut self) {
        self.flags
            .remove(WindowFlags::ALERTFLAGS);
    }

    pub(crate) fn clear_silence(&mut self) {
        self.flags
            .remove(WindowFlags::SILENCE);
    }

    pub(crate) fn mark_alerts_queued(&mut self) {
        self.alerts_queued = true;
    }

    pub(crate) fn finish_alerts(&mut self) {
        self.alerts_queued = false;
        self.clear_alerts();
    }

    /// Commits a cleaned name and returns its previous bytes for the rename notification.
    pub(crate) fn rename(&mut self, name: BString) -> BString {
        mem::replace(&mut self.name, name)
    }

    pub(crate) fn latest_client(&self) -> Option<ClientKey> {
        self.latest
    }

    pub(crate) fn set_latest_client(&mut self, key: Option<ClientKey>) {
        self.latest = key;
    }

    pub(crate) fn scrollbar(&self) -> (ScrollbarMode, ScrollbarPosition) {
        (self.scrollbar_mode, self.scrollbar_position)
    }

    pub(crate) fn set_scrollbar(&mut self, mode: ScrollbarMode, position: ScrollbarPosition) {
        self.scrollbar_mode = mode;
        self.scrollbar_position = position;
    }

    pub(crate) fn border_cells(&self) -> (Cell, Cell) {
        (self.inside_cell, self.outside_cell)
    }

    pub(crate) fn set_border_cells(&mut self, inside: Cell, outside: Cell) {
        self.inside_cell = inside;
        self.outside_cell = outside;
    }

    pub(crate) fn last_layout(&self) -> Option<usize> {
        self.last_layout
    }

    pub(crate) fn set_last_layout(&mut self, layout: Option<usize>) {
        self.last_layout = layout;
    }

    pub(crate) fn replace_old_layout(&mut self, layout: Option<BString>) -> Option<BString> {
        mem::replace(&mut self.old_layout, layout)
    }

    pub(crate) fn menu_last(&self) -> Point {
        Point {
            x: self.menu_last_px,
            y: self.menu_last_py,
        }
    }

    pub(crate) fn set_menu_last(&mut self, point: Point) {
        self.menu_last_px = point.x;
        self.menu_last_py = point.y;
    }

    pub(crate) fn touch_activity(&mut self) {
        self.activity_time = Timestamp::now();
    }

    pub(crate) fn touch_name_time(&mut self, now: Timestamp) {
        self.name_time = now;
    }

    pub(crate) fn bump_redraw_scene_generation(&mut self) {
        // Scene generations are modular invalidation tokens, not sizes.
        self.redraw_scene_generation = self
            .redraw_scene_generation
            .wrapping_add(1);
    }

    pub(crate) fn mark_destroyed(&mut self) {
        self.destroyed = true;
    }
}

impl Window {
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

    /// Returns the stored active-pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn active_key(&self) -> Option<PaneKey> {
        self.active
    }

    /// Names this registered window as the start of an option lookup.
    pub(crate) fn option_owner(&self) -> OptionOwner {
        OptionOwner::Window(
            self.key
                .expect("registered window has no model key"),
        )
    }

    /// Updates only the selection; notification and focus are handled by Windows::set_active_pane.
    #[inline]
    pub fn set_active(&mut self, pane: Option<PaneKey>) {
        self.active = pane;
    }

    /// Returns the stored modal-pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn modal_key(&self) -> Option<PaneKey> {
        self.modal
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

    /// Whether a pane's current layout cell is floating in this window.
    pub(crate) fn pane_is_floating(&self, pane: &Pane) -> bool {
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
        self.size = Size {
            width,
            height,
        };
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
                    (PaneStatus::Top, 1) => {
                        self.size
                            .height as i32
                            + 1
                    }
                    (PaneStatus::Bottom, 0) => {
                        self.size
                            .height as i32
                    }
                    (PaneStatus::Top | PaneStatus::Bottom, y) => y,
                    (_, 0) => {
                        self.size
                            .height as i32
                            + 1
                    }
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
                let limit = self
                    .size
                    .height as i32
                    - i32::from(status == PaneStatus::Bottom);
                if edge >= limit {
                    edge = i32::from(status == PaneStatus::Top);
                }
                // Down/right use the pane interior, not its scrollbar-expanded range.
                (
                    edge,
                    pane.position()
                        .x,
                    pane.position()
                        .x
                        + pane
                            .size()
                            .width as i32,
                )
            }
            Direction::Left => {
                let edge = if geometry
                    .origin
                    .x
                    == 0
                {
                    self.size
                        .width as i32
                        + 1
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
                let edge = if edge
                    >= self
                        .size
                        .width as i32
                {
                    0
                } else {
                    edge
                };
                (
                    edge,
                    pane.position()
                        .y,
                    pane.position()
                        .y
                        + pane
                            .size()
                            .height as i32,
                )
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
            if best.is_none_or(|(_, activity)| candidate.active_point() > activity) {
                best = Some((key, candidate.active_point()));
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
        let mut bottom = self
            .size
            .height
            - 1;
        if status == PaneStatus::Bottom {
            // A one-row window with a bottom pane border has no interior row.
            bottom = bottom.wrapping_sub(1);
        }
        match target {
            CoordinateTarget::Top => (
                self.size
                    .width
                    / 2,
                top,
            ),
            CoordinateTarget::Bottom => (
                self.size
                    .width
                    / 2,
                bottom,
            ),
            CoordinateTarget::Left => (
                0,
                self.size
                    .height
                    / 2,
            ),
            CoordinateTarget::Right => (
                self.size
                    .width
                    - 1,
                self.size
                    .height
                    / 2,
            ),
            CoordinateTarget::TopLeft => (0, top),
            CoordinateTarget::TopRight => (
                self.size
                    .width
                    - 1,
                top,
            ),
            CoordinateTarget::BottomLeft => (0, bottom),
            CoordinateTarget::BottomRight => (
                self.size
                    .width
                    - 1,
                bottom,
            ),
        }
    }

    pub(crate) fn zoomed_pane(&self, registry: &ModelRegistry) -> Option<PaneKey> {
        if !self
            .flags
            .contains(WindowFlags::ZOOMED)
        {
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
        self.flags
            .contains(WindowFlags::ZOOMED)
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
        if preserve
            && (always
                || self
                    .flags
                    .contains(WindowFlags::ZOOMED))
        {
            self.flags
                .insert(WindowFlags::WASZOOMED);
            self.was_zoomed = target;
        } else {
            self.flags
                .remove(WindowFlags::WASZOOMED);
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

impl Window {
    /// Removes a pane from both the index and stacking orders (C `TAILQ_REMOVE` on `panes` and `z_index`).
    pub(crate) fn remove_pane_order(&mut self, key: PaneKey) {
        self.panes
            .retain(|&pane| pane != key);
        self.z_order
            .retain(|&pane| pane != key);
    }

    /// Inserts a pane at the given positions of the index and stacking orders.
    pub(crate) fn insert_pane_at(&mut self, index: usize, z_index: usize, key: PaneKey) {
        self.panes
            .insert(index, key);
        self.z_order
            .insert(z_index, key);
    }

    /// Rotates the index order by one; `down` moves the last pane first (rotate-window `-D`).
    pub(crate) fn rotate_panes(&mut self, down: bool) {
        if down {
            self.panes
                .rotate_right(1);
        } else {
            self.panes
                .rotate_left(1);
        }
    }

    /// Takes the first pane out of the index order only: respawn keeps it stacked while the others are
    /// destroyed (C `spawn_window`).
    pub(crate) fn take_first_pane(&mut self) -> PaneKey {
        self.panes
            .remove(0)
    }

    /// Puts a pane taken by `take_first_pane` back at the head of the index order.
    pub(crate) fn restore_first_pane(&mut self, key: PaneKey) {
        self.panes
            .insert(0, key);
    }

    /// Removes panes from the stacking order only; a custom layout re-stacks its floating panes.
    pub(crate) fn remove_from_z_order(&mut self, keys: &[PaneKey]) {
        self.z_order
            .retain(|key| !keys.contains(key));
    }

    pub(crate) fn push_z_first(&mut self, key: PaneKey) {
        self.z_order
            .insert(0, key);
    }

    pub(crate) fn add_winlink_key(&mut self, key: WinLinkKey) {
        self.winlinks
            .push(key);
    }

    pub(crate) fn modal_last_key(&self) -> Option<PaneKey> {
        self.modal_last
    }

    pub(crate) fn alerts_queued(&self) -> bool {
        self.alerts_queued
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// An unregistered zero-state window with its ordinary window option store.
    pub(crate) fn window_empty() -> Window {
        Window::with_options(Box::new(OptionStore::new(Some(OptionScope::WINDOW))))
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::window_empty;
    use super::*;

    mod zoom {
        use super::*;

        mod saved_layout {
            use super::*;

            /// Given a saved layout root, when the snapshot is cleared, then the live layout is untouched.
            #[test]
            fn clearing_the_snapshot_preserves_the_live_root() {
                // Given
                let mut window = window_empty();
                let saved = window
                    .layout_mut()
                    .create(None);
                let live = window
                    .layout_mut()
                    .create(None);
                window.set_layout_root(Some(live));
                window.set_saved_layout_root(Some(saved));
                assert_eq!(window.saved_layout_root(), Some(saved), "saved root {saved:?}");

                // When
                window.set_saved_layout_root(None);

                // Then
                assert_eq!(window.saved_layout_root(), None, "the snapshot has been cleared");
                assert_eq!(window.layout_root(), Some(live), "live root {live:?} is untouched");
            }
        }

        mod saved_target {
            use super::*;
            use crate::runtime::slots::GenerationalKey;

            /// Given a zoomed window, when preservation is disabled, then its saved target and flag are cleared.
            #[test]
            fn disabling_preservation_clears_the_target() {
                // Given
                let mut window = window_empty();
                let key = PaneKey::from_parts(1, 1).unwrap();
                window.set_zoomed(true);
                window.add_alerts(crate::mux::alerts::AlertFlags::ACTIVITY);
                window.push_zoom_target(false, true, Some(key));
                assert_eq!(window.was_zoomed_key(), Some(key), "saved zoom target");

                // When
                window.push_zoom_target(true, false, Some(key));

                // Then
                assert_eq!(window.was_zoomed_key(), None, "discarded zoom target");
                assert_eq!(
                    window.flags(),
                    WindowFlags::ZOOMED | WindowFlags::ACTIVITY,
                    "unrelated flags stay set"
                );
            }

            /// Given an unzoomed window, when always-preserve is requested, then it records the target for pop.
            #[test]
            fn always_preserve_records_an_unzoomed_target() {
                // Given
                let mut window = window_empty();
                let key = PaneKey::from_parts(1, 1).unwrap();

                // When
                window.push_zoom_target(true, true, Some(key));

                // Then
                assert_eq!(window.was_zoomed_key(), Some(key), "target for later pop");
                assert_eq!(window.flags(), WindowFlags::WASZOOMED, "only the restore flag is set");
            }
        }
    }

    mod order {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        /// Given distinct pane and z orders, when traversing and cycling, then each order and wrap is preserved.
        #[test]
        fn traversal_keeps_both_orders_and_wraps_at_each_end() {
            // Given
            let [first, middle, last] = [1, 2, 3].map(|slot| PaneKey::from_parts(slot, 1).unwrap());
            let mut window = window_empty();
            for (index, key) in [first, middle, last]
                .into_iter()
                .enumerate()
            {
                window.insert_pane_at(index, index, key);
            }
            window.move_pane_in_z_order(last, 0);

            // When / Then
            assert_eq!(
                window
                    .pane_keys()
                    .collect::<Vec<_>>(),
                [first, middle, last]
            );
            assert_eq!(
                window
                    .z_order_keys()
                    .rev()
                    .collect::<Vec<_>>(),
                [middle, first, last]
            );
            assert_eq!(window.ordered_pane_neighbor(window.panes(), first, false), None);
            assert_eq!(window.ordered_pane_neighbor(window.panes(), last, true), None);
            assert_eq!(window.advance_pane(last, 1, true), first);
            assert_eq!(window.advance_pane(first, 1, false), last);
            assert_eq!(window.advance_pane(middle, 3, true), middle);
        }

        /// Given one pane, when cycling in either direction, then its identity never changes.
        #[test]
        fn a_single_pane_wraps_to_itself() {
            // Given
            let key = PaneKey::from_parts(1, 1).unwrap();
            let mut window = window_empty();
            window.insert_pane_at(0, 0, key);

            // When / Then
            for forward in [false, true] {
                assert_eq!(window.advance_pane(key, 7, forward), key, "forward={forward}");
            }
        }

        /// Given an empty window, when resolving an index or history entry, then neither is present.
        #[test]
        fn empty_orders_have_no_index_or_history() {
            // Given
            let window = window_empty();
            let key = PaneKey::from_parts(1, 1).unwrap();

            // When / Then
            assert_eq!(window.pane_at_index(0, 0), None, "empty pane order");
            assert_eq!(window.pane_index(key, 0), None, "missing pane {key:?}");
            assert_eq!(
                window
                    .history_keys()
                    .position(|candidate| candidate == key),
                None,
                "empty pane history"
            );
        }

        /// Given three panes with a reordered z order and history, when queried by key, then no registry is needed.
        #[test]
        fn pane_orders_indexes_and_cycles_use_keys_without_registry_reentry() {
            let first = PaneKey::from_parts(1, 1).unwrap();
            let second = PaneKey::from_parts(2, 1).unwrap();
            let third = PaneKey::from_parts(3, 1).unwrap();
            let missing = PaneKey::from_parts(4, 1).unwrap();
            let mut window = window_empty();
            assert_eq!(window.pane_at_index(7, 7), None);
            for (index, key) in [first, second, third]
                .into_iter()
                .enumerate()
            {
                window.insert_pane_at(index, index, key);
            }
            window.move_pane_in_z_order(third, 0);
            *window.last_panes_mut() = vec![second, first];
            assert_eq!(
                window
                    .pane_keys()
                    .collect::<Vec<_>>(),
                [first, second, third]
            );
            assert_eq!(
                window
                    .z_order_keys()
                    .collect::<Vec<_>>(),
                [third, first, second]
            );
            assert_eq!(
                window
                    .history_keys()
                    .collect::<Vec<_>>(),
                [second, first]
            );
            assert_eq!(window.pane_at_index(6, 7), None);
            assert_eq!(window.pane_at_index(8, 7), Some(second));
            assert_eq!(window.pane_at_index(10, 7), None);
            assert_eq!(window.pane_index(third, 7), Some(9));
            assert_eq!(window.pane_index(missing, 7), None);
            assert_eq!(
                window
                    .history_keys()
                    .position(|candidate| candidate == first),
                Some(1)
            );
            assert_eq!(
                window
                    .history_keys()
                    .position(|candidate| candidate == third),
                None
            );
            assert_eq!(window.ordered_pane_neighbor(window.panes(), first, false), None);
            assert_eq!(window.ordered_pane_neighbor(window.z_order(), third, true), Some(first));
            assert_eq!(window.advance_pane(third, 1, true), first);
            assert_eq!(window.advance_pane(first, 4, false), third);
            assert_eq!(window.advance_pane(second, 0, false), second);
        }
    }

    mod selection {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        #[test]
        fn coordinate_targets_respect_status_rows_and_the_one_row_bottom_sentinel() {
            let mut window = window_empty();
            window.set_size(crate::geometry::Size {
                width: 80,
                height: 24,
            });
            assert_eq!(window.target_coordinates(CoordinateTarget::TopLeft, PaneStatus::Top), (0, 1));
            assert_eq!(window.target_coordinates(CoordinateTarget::BottomRight, PaneStatus::Bottom), (79, 22));
            assert_eq!(window.target_coordinates(CoordinateTarget::Left, PaneStatus::Off), (0, 12));
            window.set_size(crate::geometry::Size {
                width: 80,
                height: 1,
            });
            assert_eq!(window.target_coordinates(CoordinateTarget::Bottom, PaneStatus::Bottom), (40, u32::MAX));
        }

        #[test]
        fn modal_selection_and_unchanged_active_panes_are_rejected() {
            let first = PaneKey::from_parts(1, 1).unwrap();
            let second = PaneKey::from_parts(2, 1).unwrap();
            let mut window = window_empty();
            window.set_active_key(Some(first));
            assert!(!window.allows_selection(first));
            assert!(window.allows_selection(second));
            window.begin_modal(first);
            assert!(!window.allows_selection(second));
            window.begin_modal(second);
            assert!(window.allows_selection(second));
        }
    }

    mod creation {
        use super::*;
        use crate::mux::session::SessionTime;

        /// Given window defaults and independent pixel axes, when created, then geometry and owner state match C.
        #[test]
        fn creation_initializes_geometry_orders_scrollbar_and_time() {
            // Given
            let core = crate::app::core::test_support::test_core();
            for (xpixel, ypixel, expected) in
                [(0, 0, (16, 32)), (9, 0, (9, 32)), (0, 11, (16, 11)), (9, 11, (9, 11))]
            {
                let before = SessionTime::now();

                // When
                let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
                let window = Window::create(
                    Size {
                        width: 81,
                        height: 25,
                    },
                    Size {
                        width: xpixel,
                        height: ypixel,
                    },
                    orders,
                    Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
                    (ScrollbarMode::On, ScrollbarPosition::Left),
                );
                let after = SessionTime::now();

                // Then
                {
                    assert_eq!(
                        (
                            window
                                .size
                                .width,
                            window
                                .size
                                .height
                        ),
                        (81, 25),
                        "cell size"
                    );
                    assert_eq!(
                        (
                            window
                                .manual_size
                                .width,
                            window
                                .manual_size
                                .height
                        ),
                        (81, 25),
                        "initial manual size"
                    );
                    assert_eq!(
                        (
                            window
                                .pixels
                                .width,
                            window
                                .pixels
                                .height
                        ),
                        expected,
                        "pixel request {xpixel}x{ypixel}"
                    );
                    assert_eq!(window.last_layout(), None, "no previous preset");
                    assert_eq!(
                        window.scrollbar(),
                        (ScrollbarMode::On, ScrollbarPosition::Left),
                        "inherited scrollbar settings"
                    );
                    assert_eq!(window.key(), None, "registration is a later phase");
                    assert_eq!(window.layout_root(), None, "layout initialization is a later phase");
                    let silence = window
                        .silence_deadline_order
                        .unwrap();
                    let name = window
                        .name_deadline_order
                        .unwrap();
                    let offset = window
                        .offset_deadline_order
                        .unwrap();
                    assert!(
                        silence < name && name < offset,
                        "deadline allocation order: {silence:?}, {name:?}, {offset:?}"
                    );
                    let created = window.creation_time;
                    assert!(
                        before <= created && created <= after,
                        "creation time {created:?} outside {before:?}..={after:?}"
                    );
                }
            }
        }
    }

    mod forgotten_panes {
        use super::*;

        /// A window with two independent pane identities, without pane-order side effects.
        fn window_with_panes() -> (ModelRegistry, WindowKey, PaneKey, PaneKey) {
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            let first = registry.insert_pane(Box::new(Pane::empty()));
            let second = registry.insert_pane(Box::new(Pane::empty()));
            (registry, window, first, second)
        }

        /// Given a lost modal pane, when forgotten, then both modal references clear but unrelated zoom survives.
        #[test]
        fn losing_the_modal_pane_clears_its_previous_selection() {
            // Given
            let (mut registry, key, lost, retained) = window_with_panes();
            let window = registry
                .window_mut(key)
                .unwrap();
            window.active = Some(retained);
            window.modal = Some(lost);
            window.modal_last = Some(retained);
            window.was_zoomed = Some(retained);
            window.flags = WindowFlags::WASZOOMED;

            // When
            registry
                .window_mut(key)
                .unwrap()
                .forget_pane(lost);

            // Then
            let window = registry
                .window(key)
                .unwrap();
            assert_eq!(window.modal, None, "lost modal cleared");
            assert_eq!(window.modal_last, None, "modal history cleared with modal");
            assert_eq!(window.was_zoomed, Some(retained), "unrelated zoom target");
            assert_eq!(window.active, Some(retained), "unrelated active selection");
            assert_eq!(window.flags, WindowFlags::WASZOOMED, "zoom flag is independent of its target");
        }

        /// Given references to a lost nonmodal pane, when forgotten, then only matching references clear.
        #[test]
        fn losing_a_nonmodal_pane_preserves_the_modal_pane() {
            // Given
            let (mut registry, key, lost, retained) = window_with_panes();
            let window = registry
                .window_mut(key)
                .unwrap();
            window.active = Some(retained);
            window.modal = Some(retained);
            window.modal_last = Some(lost);
            window.was_zoomed = Some(lost);
            window.flags = WindowFlags::WASZOOMED;

            // When
            registry
                .window_mut(key)
                .unwrap()
                .forget_pane(lost);

            // Then
            let window = registry
                .window(key)
                .unwrap();
            assert_eq!(window.modal, Some(retained), "unrelated modal pane");
            assert_eq!(window.modal_last, None, "lost previous selection cleared");
            assert_eq!(window.was_zoomed, None, "lost zoom target cleared");
            assert_eq!(window.active, Some(retained), "unrelated active selection");
            assert_eq!(window.flags, WindowFlags::WASZOOMED, "zoom flag remains until unzoom");
        }

        /// Given only unrelated selection references, when a pane is forgotten, then every reference survives.
        #[test]
        fn losing_an_unreferenced_pane_leaves_selection_unchanged() {
            // Given
            let (mut registry, key, lost, retained) = window_with_panes();
            let window = registry
                .window_mut(key)
                .unwrap();
            window.active = Some(retained);
            window.modal = Some(retained);
            window.modal_last = Some(retained);
            window.was_zoomed = Some(retained);

            // When
            registry
                .window_mut(key)
                .unwrap()
                .forget_pane(lost);

            // Then
            let window = registry
                .window(key)
                .unwrap();
            assert_eq!(window.modal, Some(retained), "modal pane");
            assert_eq!(window.modal_last, Some(retained), "previous selection");
            assert_eq!(window.was_zoomed, Some(retained), "zoom target");
            assert_eq!(window.active, Some(retained), "active selection");
        }
    }

    mod pending_resize {
        use super::*;
        use crate::geometry::Size;

        /// Given stale pending dimensions, when the resize flag is absent, then no request is visible.
        #[test]
        fn dimensions_are_pending_only_while_the_resize_flag_is_set() {
            // Given
            let mut window = window_empty();
            window.pending_size = Size {
                width: 100,
                height: 40,
            };
            window.pending_pixels = Size {
                width: 9,
                height: 11,
            };
            window.flags = WindowFlags::ZOOMED;

            // When / Then
            assert_eq!(window.pending_resize(), None, "stale pending dimensions");
            window.request_resize(
                Size {
                    width: 100,
                    height: 40,
                },
                Size {
                    width: 9,
                    height: 11,
                },
            );
            assert_eq!(
                window.pending_resize(),
                Some((
                    Size {
                        width: 100,
                        height: 40
                    },
                    Size {
                        width: 9,
                        height: 11
                    }
                )),
                "flag exposes pending dimensions"
            );
        }

        /// Given an existing resize request, when another is recorded, then the latest request wins without resizing.
        #[test]
        fn requests_replace_pending_geometry_without_committing_it() {
            // Given
            let mut window = window_empty();
            window.size = Size {
                width: 80,
                height: 24,
            };
            window.pixels = Size {
                width: 16,
                height: 32,
            };
            window.pending_size = Size {
                width: 90,
                height: 30,
            };
            window.flags = WindowFlags::ZOOMED | WindowFlags::RESIZE;

            // When
            window.request_resize(
                Size {
                    width: 100,
                    height: 40,
                },
                Size {
                    width: 9,
                    height: 11,
                },
            );

            // Then
            assert_eq!(
                window.pending_resize(),
                Some((
                    Size {
                        width: 100,
                        height: 40
                    },
                    Size {
                        width: 9,
                        height: 11
                    }
                )),
                "latest request"
            );
            assert_eq!(
                (
                    window
                        .size
                        .width,
                    window
                        .size
                        .height,
                    window
                        .pixels
                        .width,
                    window
                        .pixels
                        .height
                ),
                (80, 24, 16, 32),
                "committed geometry unchanged"
            );
            assert_eq!(window.flags, WindowFlags::ZOOMED | WindowFlags::RESIZE, "unrelated flags preserved");
        }

        /// Given a pending resize, when it finishes, then only the resize flag clears and stale values stay hidden.
        #[test]
        fn finishing_a_resize_preserves_other_flags_and_stored_dimensions() {
            // Given
            let mut window = window_empty();
            window.pending_size = Size {
                width: 100,
                height: 40,
            };
            window.pending_pixels = Size {
                width: 9,
                height: 11,
            };
            window.flags = WindowFlags::ACTIVITY | WindowFlags::ZOOMED | WindowFlags::RESIZE;

            // When
            window.finish_resize();

            // Then
            assert_eq!(window.pending_resize(), None, "finished request is not pending");
            assert_eq!(window.flags, WindowFlags::ACTIVITY | WindowFlags::ZOOMED, "only resize cleared");
            assert_eq!(
                (
                    window
                        .pending_size
                        .width,
                    window
                        .pending_size
                        .height,
                    window
                        .pending_pixels
                        .width,
                    window
                        .pending_pixels
                        .height
                ),
                (100, 40, 9, 11),
                "stored values are not erased"
            );
        }
    }

    mod alert_flags {
        use super::*;

        /// Given the fixed tmux bit assignments, when inspected, then every state bit and alert mask is unchanged.
        #[test]
        fn bits_match_the_fixed_tmux_window_flags() {
            // Given / When / Then
            assert_eq!(WindowFlags::BELL.bits(), 0x1, "bell");
            assert_eq!(WindowFlags::ACTIVITY.bits(), 0x2, "activity");
            assert_eq!(WindowFlags::SILENCE.bits(), 0x4, "silence");
            assert_eq!(WindowFlags::ZOOMED.bits(), 0x8, "zoomed");
            assert_eq!(WindowFlags::WASZOOMED.bits(), 0x10, "was zoomed");
            assert_eq!(WindowFlags::RESIZE.bits(), 0x20, "resize");
            assert_eq!(WindowFlags::ALERTFLAGS.bits(), 0x7, "combined alert mask");
        }

        /// Given queued alerts and unrelated state bits, when dispatch finishes, then only alert state clears.
        #[test]
        fn finishing_alerts_clears_the_queue_marker_and_only_alert_bits() {
            // Given
            let mut window = window_empty();
            window.alerts_queued = true;
            let retained = WindowFlags::ZOOMED | WindowFlags::WASZOOMED | WindowFlags::RESIZE;
            window.flags = retained | WindowFlags::ALERTFLAGS;

            // When
            window.finish_alerts();

            // Then
            assert!(!window.alerts_queued, "queue marker cleared");
            assert_eq!(window.flags(), retained, "unrelated state bits retained");
        }
    }

    mod retained_selection {
        use super::*;

        /// Given a pane and window retained after detachment, when selection is read by key, then storage resolves.
        #[test]
        fn active_and_modal_keys_keep_detached_storage_addressable() {
            // Given
            let mut registry = ModelRegistry::new();
            let window_key = registry.insert_window(Box::new(window_empty()));
            let mut pane = Box::new(Pane::empty());
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.key = Some(window_key);
            pane.move_to_window(window_key);
            let pane_key = PaneRecordsMut::new(&mut registry).create_pane(pane);
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.set_active(Some(pane_key));
            window.begin_modal(pane_key);
            assert_eq!(registry.index_window(window_key), None);

            // When
            registry.detach_pane_index(pane_key);
            registry.detach_window_index(window_key);
            registry
                .window_mut(window_key)
                .unwrap()
                .destroyed = true;

            // Then
            assert!(
                registry
                    .window(window_key)
                    .is_none(),
                "detached window is not indexed"
            );
            let window = registry
                .window_storage(window_key)
                .unwrap();
            assert_eq!(window.active_key(), Some(pane_key));
            assert_eq!(window.modal_key(), Some(pane_key));
            for key in [window.active_key(), window.modal_key()] {
                let pane = registry
                    .pane(key.unwrap())
                    .unwrap();
                assert_eq!(pane.window_key(), Some(window_key));
                assert!(
                    registry
                        .window_storage(
                            pane.window_key()
                                .unwrap()
                        )
                        .is_some()
                );
            }
        }
    }
}
