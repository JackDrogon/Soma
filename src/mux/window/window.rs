use super::window_pending_lifecycle::WindowPendingLifecycle;
use super::{
    DEFAULT_XPIXEL, DEFAULT_YPIXEL, LayoutCellKind, LayoutTree, Pane, PaneStatus, ScrollbarMode,
    ScrollbarPosition, WindowFlags,
};
use crate::config::options::{OptionOwner, OptionStore};
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::model_key::{ClientKey, LayoutNodeKey, PaneKey, WinLinkKey, WindowKey};
use crate::kernel::mux_id::WindowId;
use crate::mux::ModelRegistry;
use crate::mux::alerts::AlertFlags;
use crate::process::PaneProcessRegistry;
use crate::runtime::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::{BStr, BString, ByteSlice};
use jiff::{SignedDuration, Timestamp};
use std::mem;

const NAME_INTERVAL: i64 = 500_000;
/// Smallest window dimension in cells, the lower clamp of `resize_window()` and `default_window_size()`.
pub const WINDOW_MINIMUM: u32 = 1;
/// Largest window dimension in cells, the upper clamp of `resize_window()` and `default_window_size()`.
pub const WINDOW_MAXIMUM: u32 = 10000;

/// Named edge or corner accepted by tmux's `window_find_string()` pane targeting.
/// This non-owning choice is converted to window cell coordinates before modal/z-order hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoordinateTarget {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Axis and sense used to select an adjacent pane, wrapping at the window edge.
/// Unifies tmux's `window_pane_find_up/down/left/right()` queries without owning a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// The original layout retained while a window temporarily shows its zoom layout.
#[derive(Default)]
struct ZoomState {
    /// Root in the same window-owned tree; `None` also represents an empty saved layout.
    saved_root: Option<LayoutNodeKey>,
}

impl ZoomState {
    fn saved_root(&self) -> Option<LayoutNodeKey> {
        self.saved_root
    }

    fn save_layout(&mut self, root: Option<LayoutNodeKey>) {
        self.saved_root = root;
    }

    fn restore_layout(&mut self) -> Option<LayoutNodeKey> {
        self.saved_root
            .take()
    }
}

/// Window aggregate mirroring tmux's `struct window` in `window.c`.
/// Owns layout nodes, options, naming/alert state and pane order, but refers to registry-owned
/// panes and winlinks by non-owning keys. Session links may share one window; registry link
/// counts and temporary pins must both reach zero before teardown. Destroyed parent storage
/// remains available until retained panes are reclaimed. Layout keys belong only to this tree.
pub struct Window {
    id: WindowId,
    key: Option<WindowKey>,
    destroyed: bool,
    /// Retained until queued endpoint barriers and their owned continuations finish.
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
    /// MRU-first pane history, coordinated with each pane's `VISITED` flag.
    last_panes: Vec<PaneKey>,
    /// Front-to-back stacking order, distinct from numeric pane-index order.
    z_order: Vec<PaneKey>,
    panes: Vec<PaneKey>,
    last_layout: Option<usize>,
    layout: LayoutTree,
    layout_root: Option<LayoutNodeKey>,
    zoom: ZoomState,
    old_layout: Option<BString>,
    size: Size,
    manual_size: Size,
    /// Per-cell pixel dimensions, not the total window's pixel extent.
    pixels: Size,
    pending_size: Size,
    pending_pixels: Size,
    redraw_scene_generation: u64,
    damage: Vec<Rect>,
    last_new_pane_x: u32,
    last_new_pane_y: u32,
    scrollbar_mode: ScrollbarMode,
    scrollbar_position: ScrollbarPosition,
    flags: WindowFlags,
    alerts_queued: bool,
    options: Box<OptionStore>,
    winlinks: Vec<WinLinkKey>,
}

impl Window {
    /// Whether scrollbar visibility follows the modal or auto-hide policy.
    pub fn scrollbar_auto_hides(&self) -> bool {
        matches!(self.scrollbar_mode, ScrollbarMode::Modal | ScrollbarMode::AutoHide)
    }

    /// Handles the name-timer phase without reading another registry object.
    pub fn handle_name_deadline(&self, due: DueDeadline) {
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
    ///
    /// # Panics
    /// Panics if the window has no layout root or its layout keys no longer belong to its tree.
    pub fn fix_layout_offsets(&mut self) {
        let root = self
            .layout_root
            .expect("layout window must have a root");
        self.layout
            .fix_offsets(root);
    }

    /// Builds unregistered empty state using the supplied owned options, avoiding a throwaway option tree.
    /// Identity, deadline orders, geometry and registry ownership are installed by creation/registration.
    pub(in crate::mux) fn with_options(options: Box<OptionStore>) -> Self {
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
            damage: Vec::new(),
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            scrollbar_mode: ScrollbarMode::Off,
            scrollbar_position: ScrollbarPosition::Right,
            flags: WindowFlags::empty(),
            alerts_queued: false,
            options,
            winlinks: Vec::new(),
        }
    }

    /// Initializes window-owned state; registration, activity alerts and notifications stay with the caller.
    /// Deadline orders are supplied in allocation order: silence, name, then offset.
    /// Ports initialization in `window_create()`; zero pixel dimensions use the fixed per-cell defaults.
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

    /// Binds an allocated public ID and non-owning registry key before publishing the window index.
    pub(crate) fn bind(&mut self, id: WindowId, key: WindowKey) {
        self.id = id;
        self.key = Some(key);
    }

    /// Window-owned tree; node keys are valid only against this tree.
    pub fn layout(&self) -> &LayoutTree {
        &self.layout
    }

    /// Lends tree mutation; callers maintain pane-cell bindings and invalidate the redraw scene afterward.
    pub fn layout_mut(&mut self) -> &mut LayoutTree {
        &mut self.layout
    }

    /// Window-local option storage, with inherited resolution delegated to the option view.
    pub fn options(&self) -> &OptionStore {
        &self.options
    }

    /// Lends local options for mutation; propagation and redraw remain caller responsibilities.
    pub fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    /// Active window barrier and deferred actions, absent when no window lifecycle is pending.
    pub(super) fn pending_lifecycle(&self) -> Option<&WindowPendingLifecycle> {
        self.pending_lifecycle
            .as_deref()
    }

    /// Lends lifecycle ownership for take/restore; orchestration keeps its separate window pin balanced.
    pub(super) fn pending_lifecycle_mut(&mut self) -> &mut Option<Box<WindowPendingLifecycle>> {
        &mut self.pending_lifecycle
    }

    /// Installs prepared lifecycle state after orchestration acquires its window pin; executes no actions.
    pub(super) fn start_pending_lifecycle(&mut self, state: WindowPendingLifecycle) {
        self.pending_lifecycle = Some(Box::new(state));
    }

    /// User-visible numeric identity, independent of the generational registry key.
    pub fn id(&self) -> WindowId {
        self.id
    }

    /// Non-owning registry identity, absent before registration.
    pub fn key(&self) -> Option<WindowKey> {
        self.key
    }

    /// Borrowed window-name bytes without requiring UTF-8.
    pub fn name(&self) -> &BStr {
        self.name
            .as_bstr()
    }

    /// Last recorded wall-clock activity sample for ordering and alert policy.
    pub fn activity_time(&self) -> Timestamp {
        self.activity_time
    }

    /// Wall-clock creation sample retained for age and ordering queries.
    pub(crate) fn creation_time(&self) -> Timestamp {
        self.creation_time
    }

    /// Borrowed reverse-link membership; each attached link accounts for one registry link reference.
    pub fn winlinks(&self) -> &[WinLinkKey] {
        &self.winlinks
    }

    /// Whether semantic destruction began; retained pane storage may still keep this allocation alive.
    pub fn destroyed(&self) -> bool {
        self.destroyed
    }

    /// Stable name-timer dispatch rank, absent before creation installs deadline ranks.
    pub(crate) fn name_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.name_deadline_order
    }

    /// Stable silence-timer dispatch rank, absent before creation installs deadline ranks.
    pub(crate) fn silence_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.silence_deadline_order
    }

    /// Stable layout-offset dispatch rank, absent before creation installs deadline ranks.
    pub fn offset_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.offset_deadline_order
    }

    /// Modular invalidation token compared by cached redraw scenes; not an ordered counter.
    pub fn redraw_scene_generation(&self) -> u64 {
        self.redraw_scene_generation
    }

    /// Pending window-cell rectangles retained until every client has drawn or deferred its redraw.
    pub fn damage(&self) -> &[Rect] {
        &self.damage
    }

    /// Cleared only after all clients have drawn or retained a deferred redraw request.
    pub fn clear_damage(&mut self) {
        self.damage
            .clear();
    }

    /// Port of `redraw_damage_window()` and `redraw_collapse_damage()` using owned rectangles.
    /// Clips to window cells, merges the first sufficiently dense touching area, and bounds the queue to 16.
    ///
    /// # Panics
    /// Panics if the collapse path's nonempty-damage invariant is violated.
    pub fn damage_area(&mut self, mut area: Rect) {
        // Step 1: clip before merging so out-of-window or empty damage cannot expand pending redraws.
        let Point {
            x,
            y,
        } = area.origin;
        let Size {
            width,
            height,
        } = self.size;
        if x >= width || y >= height {
            return;
        }
        area.size
            .width = area
            .size
            .width
            .min(width - x);
        area.size
            .height = area
            .size
            .height
            .min(height - y);
        let Size {
            width: sx,
            height: sy,
        } = area.size;
        if sx == 0 || sy == 0 {
            return;
        }

        // Step 2: merge only the first eligible rectangle, preserving upstream queue order and density.
        for pending in &mut self.damage {
            let Rect {
                origin: Point {
                    x: px,
                    y: py,
                },
                size: Size {
                    width: psx,
                    height: psy,
                },
            } = *pending;
            if x > px + psx || px > x + sx || y > py + psy || py > y + sy {
                continue;
            }
            let union = damage_union(area, *pending);
            let covered = sx * sy + psx * psy;
            if union
                .size
                .width
                * union
                    .size
                    .height
                <= 2 * covered
            {
                *pending = union;
                return;
            }
        }

        // Step 3: append unmerged damage, collapsing only after exceeding the fixed queue bound.
        self.damage
            .push(area);
        if self
            .damage
            .len()
            > 16
        {
            let union = self
                .damage
                .iter()
                .copied()
                .reduce(damage_union)
                .expect("damage is nonempty");
            self.damage
                .clear();
            self.damage
                .push(union);
        }
    }

    /// Non-owning pane membership in numeric pane-index order, distinct from stacking and MRU order.
    pub fn panes(&self) -> &[PaneKey] {
        &self.panes
    }

    /// Non-owning pane keys in front-to-back stacking order.
    pub fn z_order(&self) -> &[PaneKey] {
        &self.z_order
    }

    /// Replaces a pane in both orders, swapping positions when both panes belong to this window.
    ///
    /// # Panics
    /// Panics if `from` is missing from either the index or stacking order.
    pub fn swap_panes(&mut self, from: PaneKey, to: PaneKey) {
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

    /// Non-owning pane history in most-recent-first order.
    pub fn last_panes(&self) -> &[PaneKey] {
        &self.last_panes
    }

    /// Lends MRU history for commits that also maintain pane `VISITED` flags.
    pub(crate) fn last_panes_mut(&mut self) -> &mut Vec<PaneKey> {
        &mut self.last_panes
    }

    /// Commits only selection identity; liveness validation, focus and notifications are separate.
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

    /// Forgets the restoration target without changing the `WASZOOMED` flag or current layout.
    pub(crate) fn clear_was_zoomed(&mut self) {
        self.was_zoomed = None;
    }

    /// Committed window width and height in terminal cells, not pending resize dimensions.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Commits cell dimensions only; pane/layout resize, menu clipping and redraw follow separately.
    pub(crate) fn set_size(&mut self, size: Size) {
        self.resize_geometry(size.width, size.height);
    }

    /// Stored manual-policy width and height in terminal cells.
    pub fn manual_size(&self) -> Size {
        self.manual_size
    }

    /// Records manual-policy cell dimensions without applying geometry or resizing panes.
    pub fn set_manual_size(&mut self, size: Size) {
        self.manual_size = size;
    }

    /// Per-cell width and height in pixels, not total window pixel dimensions.
    pub fn pixels(&self) -> Size {
        self.pixels
    }

    /// Commits already resolved per-cell pixel dimensions; does not resize pane PTYs.
    pub(crate) fn set_pixels(&mut self, pixels: Size) {
        self.pixels = pixels;
    }

    /// Replaces the pending cell/per-cell-pixel sizes and marks them for deferred resize application.
    /// Does not apply geometry, resize panes or emit notifications.
    pub fn request_resize(&mut self, size: Size, pixels: Size) {
        self.pending_size = size;
        self.pending_pixels = pixels;
        self.flags
            .insert(WindowFlags::RESIZE);
    }

    /// Snapshots the queued cell/per-cell-pixel sizes, or `None` when no resize is pending.
    pub fn pending_resize(&self) -> Option<(Size, Size)> {
        if !self
            .flags()
            .contains(WindowFlags::RESIZE)
        {
            return None;
        }
        Some((self.pending_size, self.pending_pixels))
    }

    /// Clears only the pending-resize flag after application; stored pending dimensions remain intact.
    pub fn finish_resize(&mut self) {
        self.flags
            .remove(WindowFlags::RESIZE);
    }

    /// Records the last split's window-relative cell offset on its axis; pane-leaf kinds are invalid.
    ///
    /// # Panics
    /// Panics unless `kind` is a horizontal or vertical split.
    pub(crate) fn note_split_offset(&mut self, kind: LayoutCellKind, offset: u32) {
        match kind {
            LayoutCellKind::LAYOUT_LEFTRIGHT => self.last_new_pane_x = offset,
            LayoutCellKind::LAYOUT_TOPBOTTOM => self.last_new_pane_y = offset,
            _ => unreachable!("split offset requires an axis"),
        }
    }

    /// Combines the last horizontal and vertical split offsets, which may come from different splits.
    pub(crate) fn last_new_pane(&self) -> Point {
        Point {
            x: self.last_new_pane_x,
            y: self.last_new_pane_y,
        }
    }

    /// Window-global lifecycle, layout and alert bits; per-session alert bits live on winlinks.
    pub fn flags(&self) -> WindowFlags {
        self.flags
    }

    /// Changes only the zoom-state bit; layout save/restore and pane bindings are separate commits.
    pub(crate) fn set_zoomed(&mut self, zoomed: bool) {
        self.flags
            .set(WindowFlags::ZOOMED, zoomed);
    }

    /// Clears only the zoom-restoration flag, leaving the remembered target unchanged.
    pub(crate) fn clear_was_zoomed_flag(&mut self) {
        self.flags
            .remove(WindowFlags::WASZOOMED);
    }

    /// Adds window-global alert bits without queueing delivery or changing per-session link alerts.
    pub(crate) fn add_alerts(&mut self, flags: AlertFlags) {
        self.flags
            .insert(WindowFlags::from(flags));
    }

    /// Clears window-global alert bits only; queue membership and winlink flags are unchanged.
    pub fn clear_alerts(&mut self) {
        self.flags
            .remove(WindowFlags::ALERTFLAGS);
    }

    /// Clears only the window silence alert when activity restarts its monitoring interval.
    pub(crate) fn clear_silence(&mut self) {
        self.flags
            .remove(WindowFlags::SILENCE);
    }

    /// Marks queue admission; the caller separately owns the queued window pin.
    pub(crate) fn mark_alerts_queued(&mut self) {
        self.alerts_queued = true;
    }

    /// Clears queue admission and global alerts after dispatch, before the caller releases its queue pin.
    pub(crate) fn finish_alerts(&mut self) {
        self.alerts_queued = false;
        self.clear_alerts();
    }

    /// Commits a cleaned name and returns its previous bytes for the rename notification.
    pub fn rename(&mut self, name: BString) -> BString {
        mem::replace(&mut self.name, name)
    }

    /// Non-owning latest-client identity used by window-size policy, or `None` when unassigned.
    pub fn latest_client(&self) -> Option<ClientKey> {
        self.latest
    }

    /// Records size-policy client identity without retaining the client or recalculating dimensions.
    pub fn set_latest_client(&mut self, key: Option<ClientKey>) {
        self.latest = key;
    }

    /// Cached window scrollbar policy and side; pane-specific visible/hover state is presentation-owned.
    pub fn scrollbar(&self) -> (ScrollbarMode, ScrollbarPosition) {
        (self.scrollbar_mode, self.scrollbar_position)
    }

    /// Commits cached scrollbar policy and side; geometry recalculation and redraw are separate.
    pub fn set_scrollbar(&mut self, mode: ScrollbarMode, position: ScrollbarPosition) {
        self.scrollbar_mode = mode;
        self.scrollbar_position = position;
    }

    /// Remembered preset-table index for cycling, absent when no preset is remembered.
    pub fn last_layout(&self) -> Option<usize> {
        self.last_layout
    }

    /// Records preset history after selection effects; does not arrange or validate the supplied index.
    pub(crate) fn set_last_layout(&mut self, layout: Option<usize>) {
        self.last_layout = layout;
    }

    /// Exchanges owned serialized previous-layout bytes for select-layout restoration.
    pub fn replace_old_layout(&mut self, layout: Option<BString>) -> Option<BString> {
        mem::replace(&mut self.old_layout, layout)
    }

    /// Samples wall-clock activity at the caller's publication point without queueing alerts itself.
    pub(crate) fn touch_activity(&mut self) {
        self.activity_time = Timestamp::now();
    }

    /// Records the caller's rename-debounce sample without arming a deadline.
    pub(crate) fn touch_name_time(&mut self, now: Timestamp) {
        self.name_time = now;
    }

    /// Invalidates cached window scenes with a modular token after layout or visible-footprint changes.
    pub fn bump_redraw_scene_generation(&mut self) {
        // Scene generations are modular invalidation tokens, not sizes.
        self.redraw_scene_generation = self
            .redraw_scene_generation
            .wrapping_add(1);
    }

    /// Marks semantic destruction; registry storage remains until links, pins and retained panes permit reclaim.
    pub fn mark_destroyed(&mut self) {
        self.destroyed = true;
    }
    /// Current root in this window's tree, absent for a window without an installed layout.
    #[inline]
    pub fn layout_root(&self) -> Option<LayoutNodeKey> {
        self.layout_root
    }

    /// Commits a root from this window's tree; pane bindings and scene invalidation remain separate.
    #[inline]
    pub(crate) fn set_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.layout_root = root;
    }

    /// Replaces the split nodes while retaining pane leaves for a preset arrangement.
    ///
    /// # Panics
    /// Panics if an existing layout root or its descendants are invalid for this tree.
    pub(crate) fn new_arranged_root(&mut self, kind: LayoutCellKind, width: u32, height: u32) -> LayoutNodeKey {
        self.remove_layout(true);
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

    /// Detaches layout nodes; the caller clears returned pane cells after releasing the window borrow.
    ///
    /// # Panics
    /// Panics if an installed root or its descendants are invalid for this window's tree.
    pub fn remove_layout(&mut self, only_nodes: bool) -> Vec<PaneKey> {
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
    pub fn has_running_pane(&self, processes: &PaneProcessRegistry) -> bool {
        self.pane_keys()
            .any(|key| {
                processes
                    .get(key)
                    .is_some_and(|record| {
                        record
                            .io()
                            .descriptor()
                            .is_some()
                    })
            })
    }

    /// Original same-tree root retained during zoom, absent when no layout is saved.
    #[inline]
    pub fn saved_layout_root(&self) -> Option<LayoutNodeKey> {
        self.zoom
            .saved_root()
    }

    /// Saves or clears a same-tree zoom root without changing current layout or pane-cell bindings.
    #[inline]
    pub(crate) fn set_saved_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.zoom
            .save_layout(root);
    }

    /// Consumes the saved zoom root into the active layout; pane cells are restored separately.
    pub(super) fn restore_zoom_layout_root(&mut self) {
        self.layout_root = self
            .zoom
            .restore_layout();
    }

    /// Returns the stored active-pane key without checking whether it still resolves.
    #[inline]
    pub fn active_key(&self) -> Option<PaneKey> {
        self.active
    }

    /// Names this registered window as the start of an option lookup.
    ///
    /// # Panics
    /// Panics before registry identity has been bound.
    pub fn option_owner(&self) -> OptionOwner {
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
    pub fn modal_key(&self) -> Option<PaneKey> {
        self.modal
    }

    /// Installs a modal pane while remembering the previous selection without registry lookups.
    pub fn begin_modal(&mut self, pane: PaneKey) {
        self.modal_last = self.active;
        self.modal = Some(pane);
    }

    /// Returns the stored zoom-target key without checking whether it still resolves.
    #[inline]
    pub(crate) fn was_zoomed_key(&self) -> Option<PaneKey> {
        self.was_zoomed
    }

    /// Moves an existing pane's stacking entry, clamping the insertion index after removal.
    /// Does not change pane-index order, selection, layout or redraw state.
    ///
    /// # Panics
    /// Panics if the pane has no stacking entry.
    pub fn move_pane_in_z_order(&mut self, key: PaneKey, index: usize) {
        let order = &mut self.z_order;
        let previous = order
            .iter()
            .position(|&candidate| candidate == key)
            .expect("pane not in z order");
        order.remove(previous);
        order.insert(index.min(order.len()), key);
    }

    /// Non-owning pane keys in numeric index order, borrowing membership for iteration.
    pub fn pane_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.panes
            .iter()
            .copied()
    }

    /// Non-owning pane keys from front to back, borrowing stacking order for iteration.
    pub fn z_order_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.z_order
            .iter()
            .copied()
    }

    /// Non-owning pane keys from most to least recently visited, borrowing history for iteration.
    pub fn history_keys(&self) -> impl DoubleEndedIterator<Item = PaneKey> + '_ {
        self.last_panes
            .iter()
            .copied()
    }

    /// Finds a non-wrapping neighbor in a supplied index, stacking or history order.
    /// Returns `None` if the source/neighbor is absent or the neighbor no longer belongs to this window.
    pub fn ordered_pane_neighbor(&self, order: &[PaneKey], key: PaneKey, forward: bool) -> Option<PaneKey> {
        let index = order
            .iter()
            .position(|&candidate| candidate == key)?;
        let neighbor = if forward { index + 1 } else { index.checked_sub(1)? };
        let key = *order.get(neighbor)?;
        self.panes
            .contains(&key)
            .then_some(key)
    }

    /// Port of `window_pane_at_index()` with a pre-resolved pane-base index.
    /// Returns `None` below the base or beyond this window's pane order; does not resolve/pin the key.
    pub fn pane_at_index(&self, index: u32, base: u32) -> Option<PaneKey> {
        let offset = index.checked_sub(base)?;
        self.panes
            .get(offset as usize)
            .copied()
    }

    /// Port of `window_pane_index()` with a pre-resolved base; absent membership returns `None`.
    pub fn pane_index(&self, key: PaneKey, base: u32) -> Option<u32> {
        let index = self
            .panes
            .iter()
            .position(|&candidate| candidate == key)?;
        Some(base + index as u32)
    }

    /// Ports `window_pane_next_by_number()`/`window_pane_previous_by_number()` with index-order wrapping.
    /// The window must be nonempty when advancing; a zero count preserves the supplied key.
    ///
    /// # Panics
    /// Panics when asked to advance in an empty window.
    pub fn advance_pane(&self, mut key: PaneKey, count: u32, forward: bool) -> PaneKey {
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
    ///
    /// # Panics
    /// Panics if a present cell does not belong to this window's tree.
    pub fn pane_is_floating(&self, pane: &Pane) -> bool {
        match pane.layout_cell() {
            Some(cell) => self
                .layout
                .is_floating(cell),
            None => false,
        }
    }

    /// Classifies a hidden pane by its saved cell while retaining the current cell's zoom semantics.
    ///
    /// # Panics
    /// Panics if the selected current/saved cell does not belong to this window's tree.
    pub fn pane_is_floating_with_hidden(&self, pane: &Pane) -> bool {
        pane.layout_cell()
            .or(pane.saved_layout_cell())
            .is_some_and(|cell| {
                self.layout
                    .is_floating(cell)
            })
    }

    /// Ports `window_count_panes()`'s ordered membership count, optionally excluding floating leaves.
    /// Every ordered key must resolve in the registry and use this window's layout tree.
    ///
    /// # Panics
    /// Panics when excluding floats if an ordered pane or its layout cell no longer resolves.
    pub fn count_panes(&self, registry: &ModelRegistry, with_floating: bool) -> usize {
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

    /// Commits only cell dimensions; pane/layout resize, menu clipping and scene invalidation are separate.
    pub(crate) fn resize_geometry(&mut self, width: u32, height: u32) {
        self.size = Size {
            width,
            height,
        };
    }

    /// Tests index-order membership only, without resolving or pinning the pane key.
    pub fn has_pane(&self, key: PaneKey) -> bool {
        self.panes
            .contains(&key)
    }

    /// Ports `window_pane_find_up/down/left/right()` and `window_pane_choose_best()`.
    /// Matches touching, overlapping edges with window-boundary wrapping and resolved status-row offsets.
    /// Uses the highest active rank, preserving pane order on ties; returns `None` with no match.
    /// The source and ordered candidates must belong to this window and resolve in the supplied registry.
    /// Unlike C, selects the best candidate in one pass without allocating a candidate list.
    ///
    /// # Panics
    /// Panics if an ordered candidate disappeared or a pane's layout cell is invalid for this tree.
    pub fn adjacent_pane(
        &self,
        registry: &ModelRegistry,
        screens: &crate::emulator::PaneScreenStore,
        pane: &Pane,
        direction: Direction,
        status: PaneStatus,
        active_hides: bool,
    ) -> Option<PaneKey> {
        // Step 1: resolve the source edge and wrap rules before testing candidates in pane-index order.
        let (edge, start, end) = self.adjacent_search_edge(
            pane,
            direction,
            status,
            active_hides,
            screens.is_alternate(pane.model_key()),
        );

        // Step 2: match touching edges and overlapping spans, retaining the most recently active candidate.
        let mut best = None;
        for key in self.pane_keys() {
            if key == pane.model_key() {
                continue;
            }
            let candidate = registry
                .pane(key)
                .expect("ordered pane disappeared");
            let Rect {
                origin: Point {
                    x,
                    y,
                },
                size: Size {
                    width,
                    height,
                },
            } = candidate.full_geometry(self, active_hides, screens.is_alternate(key));
            let (candidate_edge, candidate_start, candidate_end) = match direction {
                Direction::Up => (y + height as i32 + 1, x, x + width as i32 - 1),
                Direction::Down => (y, x, x + width as i32 - 1),
                Direction::Left => (x + width as i32 + 1, y, y + height as i32 - 1),
                Direction::Right => (x, y, y + height as i32 - 1),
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

    /// Resolves the touching edge and transverse search span for `window_pane_find_up/down/left/right()`.
    /// Up/left include reserved scrollbars; down/right use pane interiors for the transverse span.
    /// Wrap boundaries account for the already resolved status policy without additional registry reads.
    ///
    /// # Panics
    /// Panics if the pane's layout cell is invalid for this window's tree.
    fn adjacent_search_edge(
        &self,
        pane: &Pane,
        direction: Direction,
        status: PaneStatus,
        active_hides: bool,
        alternate: bool,
    ) -> (i32, i32, i32) {
        let Rect {
            origin: Point {
                x,
                y,
            },
            size: Size {
                width,
                height,
            },
        } = pane.full_geometry(self, active_hides, alternate);
        let Size {
            width: window_width,
            height: window_height,
        } = self.size;
        match direction {
            Direction::Up => {
                let edge = match (status, y) {
                    (PaneStatus::Top, 1) => window_height as i32 + 1,
                    (PaneStatus::Bottom, 0) => window_height as i32,
                    (PaneStatus::Top | PaneStatus::Bottom, y) => y,
                    (_, 0) => window_height as i32 + 1,
                    (_, y) => y,
                };
                (edge, x, x + width as i32)
            }
            Direction::Down => {
                let mut edge = y + height as i32 + 1;
                let limit = window_height as i32 - i32::from(status == PaneStatus::Bottom);
                if edge >= limit {
                    edge = i32::from(status == PaneStatus::Top);
                }
                // Down/right use the pane interior, not its scrollbar-expanded range.
                let position = pane.position();
                let size = pane.size();
                (edge, position.x, position.x + size.width as i32)
            }
            Direction::Left => {
                let edge = if x == 0 { window_width as i32 + 1 } else { x };
                (edge, y, y + height as i32)
            }
            Direction::Right => {
                let edge = x + width as i32 + 1;
                let edge = if edge >= window_width as i32 { 0 } else { edge };
                let position = pane.position();
                let size = pane.size();
                (edge, position.y, position.y + size.height as i32)
            }
        }
    }

    /// Applies `window_set_active_pane()`'s unchanged-selection and modal-selection guards.
    /// Membership and liveness validation remain the caller's responsibility.
    pub(super) fn allows_selection(&self, key: PaneKey) -> bool {
        self.active_key() != Some(key)
            && self
                .modal_key()
                .is_none_or(|modal| modal == key)
    }

    /// Ports coordinate placement in `window_find_string()` for a nonzero-sized window.
    /// Edge targets exclude the selected status row; a one-row bottom-status window retains
    /// tmux's unsigned bottom-coordinate wrap, to be rejected or matched by later hit testing.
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

    /// Port of `window_zoomed_pane()`; finds the last stacked live tiled cell while zoomed.
    /// Returns `None` when unzoomed or no tiled cell exists; ordered keys must resolve in the registry.
    ///
    /// # Panics
    /// Panics if a visited stacking entry or its layout cell no longer resolves.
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

    /// Port of `window_active_pane_is_over_zoom()`; tests the selected pane's floating overlay eligibility.
    /// False when unzoomed or unselected; a selected key must resolve and use this layout tree.
    ///
    /// # Panics
    /// Panics if the selected pane or its layout cell no longer resolves while zoomed.
    pub fn active_pane_is_over_zoom(&self, registry: &ModelRegistry) -> bool {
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

    /// Records or clears restoration intent from `window_push_zoom()` without changing the layout.
    /// Preserves the target only when requested and either forced or already zoomed; unzoom follows separately.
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

    /// Non-owning reverse-link keys in stored order, borrowing membership for iteration.
    pub fn winlink_keys(&self) -> impl Iterator<Item = WinLinkKey> + '_ {
        self.winlinks
            .iter()
            .copied()
    }

    /// Removes a required reverse-link entry before its window link count is released by orchestration.
    ///
    /// # Panics
    /// Panics if the link is absent from reverse membership.
    pub(super) fn remove_winlink_key(&mut self, key: WinLinkKey) {
        let index = self
            .winlinks
            .iter()
            .position(|&candidate| candidate == key)
            .expect("window owns winlink");
        self.winlinks
            .remove(index);
    }
    /// Removes a pane from both the index and stacking orders (C `TAILQ_REMOVE` on `panes` and `z_index`).
    pub fn remove_pane_order(&mut self, key: PaneKey) {
        self.panes
            .retain(|&pane| pane != key);
        self.z_order
            .retain(|&pane| pane != key);
    }

    /// Inserts a pane at the given positions of the index and stacking orders.
    ///
    /// # Panics
    /// Panics if either insertion index exceeds its corresponding order's length.
    pub fn insert_pane_at(&mut self, index: usize, z_index: usize, key: PaneKey) {
        self.panes
            .insert(index, key);
        self.z_order
            .insert(z_index, key);
    }

    /// Rotates the index order by one; `down` moves the last pane first (rotate-window `-D`).
    ///
    /// # Panics
    /// Panics if the pane order is empty; callers must check membership before rotating.
    pub fn rotate_panes(&mut self, down: bool) {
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
    ///
    /// # Panics
    /// Panics if the index order is empty.
    pub fn take_first_pane(&mut self) -> PaneKey {
        self.panes
            .remove(0)
    }

    /// Puts a pane taken by `take_first_pane` back at the head of the index order.
    pub fn restore_first_pane(&mut self, key: PaneKey) {
        self.panes
            .insert(0, key);
    }

    /// Removes panes from the stacking order only; a custom layout re-stacks its floating panes.
    pub(crate) fn remove_from_z_order(&mut self, keys: &[PaneKey]) {
        self.z_order
            .retain(|key| !keys.contains(key));
    }

    /// Adds a stacking entry at the front; caller ensures unique membership and handles scene invalidation.
    pub(crate) fn push_z_first(&mut self, key: PaneKey) {
        self.z_order
            .insert(0, key);
    }

    /// Appends reverse membership; caller separately retains the matching registry link reference.
    pub(crate) fn add_winlink_key(&mut self, key: WinLinkKey) {
        self.winlinks
            .push(key);
    }

    /// Non-owning selection remembered before modal entry, possibly detached until selection repair.
    pub(crate) fn modal_last_key(&self) -> Option<PaneKey> {
        self.modal_last
    }

    /// Whether alert scheduling already owns a queue entry and its independent temporary window pin.
    pub(crate) fn alerts_queued(&self) -> bool {
        self.alerts_queued
    }
}

/// Smallest bounding rectangle of two window-cell damage areas; preserves their unsigned cell arithmetic.
fn damage_union(left: Rect, right: Rect) -> Rect {
    let x = left
        .origin
        .x
        .min(
            right
                .origin
                .x,
        );
    let y = left
        .origin
        .y
        .min(
            right
                .origin
                .y,
        );
    Rect {
        origin: Point {
            x,
            y,
        },
        size: Size {
            width: (left
                .origin
                .x
                + left
                    .size
                    .width)
                .max(
                    right
                        .origin
                        .x
                        + right
                            .size
                            .width,
                )
                - x,
            height: (left
                .origin
                .y
                + left
                    .size
                    .height)
                .max(
                    right
                        .origin
                        .y
                        + right
                            .size
                            .height,
                )
                - y,
        },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::test_support::{self, TEST_MODE_DESCRIPTOR, TestMode, test_mode_free, window_empty};
    use super::super::{Key, PaneRecordsMut, Screen};
    use super::*;
    use crate::app::core::CoreState;
    use crate::config::options::OptionScope;
    use crate::format::FormatTree;
    use crate::kernel::geometry::Size;
    use crate::kernel::owners::WindowUsage;
    use crate::kernel::pane_id::PaneId;
    use crate::server::layout_fix::resize_pane;
    use crate::ui::mode::ModeCtx;
    use crate::ui::mode::Modes;
    use crate::ui::mode::WindowModeEntry;
    use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
    use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
    use crate::ui::mode::id::ModeId;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::state::ModeStateScreen;
    use std::cell::RefCell;
    use std::ptr;
    use std::rc::Rc;
    use std::sync::Arc;

    #[test]
    fn arranged_roots_keep_tiled_and_floating_leaf_bindings_across_rearrangements() {
        let mut registry = ModelRegistry::new();
        let window_key = registry.insert_window(Box::new(window_empty()));
        let mut panes = Vec::new();
        for _ in 0..3 {
            let mut pane = Box::new(Pane::empty());
            pane.move_to_window(window_key);
            panes.push(PaneRecordsMut::new(&mut registry).create_pane(pane));
        }
        let cells = {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            for (index, &pane) in panes
                .iter()
                .enumerate()
            {
                window.insert_pane_at(index, index, pane);
            }
            let root = window.new_arranged_root(LayoutCellKind::LAYOUT_TOPBOTTOM, 80, 24);
            let tree = window.layout_mut();
            let split = tree.create(Some(root));
            tree.make_node(split, LayoutCellKind::LAYOUT_LEFTRIGHT);
            tree.append(root, split);
            let mut cells = Vec::new();
            for (index, &pane) in panes
                .iter()
                .enumerate()
            {
                let parent = if index == 2 { root } else { split };
                let cell = tree.create(Some(parent));
                tree.make_leaf(cell, pane);
                tree.set_floating(cell, index == 2);
                tree.set_size(cell, 10, 8, 3, 4);
                tree.append(parent, cell);
                cells.push(cell);
            }
            cells
        };
        for (&pane, &cell) in panes
            .iter()
            .zip(&cells)
        {
            registry
                .pane_mut(pane)
                .unwrap()
                .set_layout_cell(Some(cell));
        }

        for kind in [LayoutCellKind::LAYOUT_LEFTRIGHT, LayoutCellKind::LAYOUT_TOPBOTTOM] {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            let previous = window
                .layout_root()
                .unwrap();
            let root = window.new_arranged_root(kind, 100, 30);
            assert_ne!(root, previous);
            assert_eq!(window.layout_root(), Some(root));
            assert_eq!(window.panes(), panes.as_slice());
            let tree = window.layout_mut();
            assert!(tree.kind(root) == kind);
            assert_eq!(tree.parent(root), None);
            assert_eq!(tree.pane_key(root), None);
            assert!(
                tree.children(root)
                    .is_empty()
            );
            let geometry = tree.geometry(root);
            assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (100, 30, 0, 0));
            for (index, (&pane, &cell)) in panes
                .iter()
                .zip(&cells)
                .enumerate()
            {
                assert!(tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE);
                assert_eq!(tree.pane_key(cell), Some(pane));
                assert_eq!(tree.is_floating(cell), index == 2);
                let geometry = tree.geometry(cell);
                assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (10, 8, 3, 4));
                tree.append(root, cell);
                assert_eq!(tree.parent(cell), Some(root));
            }
            assert_eq!(tree.children(root), cells.as_slice());
            for (&pane, &cell) in panes
                .iter()
                .zip(&cells)
            {
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .layout_cell(),
                    Some(cell)
                );
            }
        }
    }

    #[test]
    fn arranged_root_initializes_a_rootless_window() {
        let mut window = window_empty();
        assert_eq!(window.layout_root(), None);

        let root = window.new_arranged_root(LayoutCellKind::LAYOUT_LEFTRIGHT, 80, 24);

        assert_eq!(window.layout_root(), Some(root));
        let tree = window.layout();
        assert!(tree.kind(root) == LayoutCellKind::LAYOUT_LEFTRIGHT);
        assert_eq!(tree.parent(root), None);
        assert_eq!(tree.pane_key(root), None);
        assert!(
            tree.children(root)
                .is_empty()
        );
        let geometry = tree.geometry(root);
        assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (80, 24, 0, 0));
    }

    #[test]
    fn damage_clips_merges_and_collapses_after_sixteen_rectangles() {
        let mut window = window_empty();
        window.set_size(Size {
            width: 100,
            height: 100,
        });
        window.damage_area(Rect {
            origin: Point {
                x: 98,
                y: 98,
            },
            size: Size {
                width: 10,
                height: 10,
            },
        });
        assert_eq!(
            window.damage()[0].size,
            Size {
                width: 2,
                height: 2
            }
        );
        window.damage_area(Rect {
            origin: Point {
                x: 96,
                y: 98,
            },
            size: Size {
                width: 2,
                height: 2,
            },
        });
        assert_eq!(
            window
                .damage()
                .len(),
            1
        );
        assert_eq!(
            window.damage()[0].size,
            Size {
                width: 4,
                height: 2
            }
        );
        window.clear_damage();
        for x in 0..16 {
            window.damage_area(Rect {
                origin: Point {
                    x: x * 3,
                    y: 2,
                },
                size: Size {
                    width: 1,
                    height: 1,
                },
            });
        }
        assert_eq!(
            window
                .damage()
                .len(),
            16
        );
        window.damage_area(Rect {
            origin: Point {
                x: 48,
                y: 4,
            },
            size: Size {
                width: 1,
                height: 1,
            },
        });
        assert_eq!(
            window.damage(),
            &[Rect {
                origin: Point {
                    x: 0,
                    y: 2
                },
                size: Size {
                    width: 49,
                    height: 3
                }
            }]
        );
    }

    mod geometry {
        use super::{
            Direction, ModelRegistry, Pane, PaneKey, PaneRecordsMut, PaneStatus, Point, Size, WindowId,
            WindowKey, window_empty,
        };
        use crate::process::PaneIo;

        fn fixture(
            width: u32,
            height: u32,
            panes: &[(i32, i32, u32, u32)],
        ) -> (ModelRegistry, WindowKey, Vec<PaneKey>) {
            let mut registry = ModelRegistry::new();
            let mut window = Box::new(window_empty());
            window.set_size(Size {
                width,
                height,
            });
            let window_key = registry.insert_window(window);
            registry
                .window_mut(window_key)
                .unwrap()
                .bind(WindowId::new(0), window_key);
            let mut keys = Vec::new();
            for &(x, y, width, height) in panes {
                let mut pane = Box::new(Pane::empty());
                pane.move_to_window(window_key);
                pane.set_position(Point {
                    x,
                    y,
                });
                pane.queue_resize(&mut PaneIo::default(), width, height);
                let key = PaneRecordsMut::new(&mut registry).create_pane(pane);
                keys.push(key);
            }
            let window = registry
                .window_mut(window_key)
                .unwrap();
            for (index, &key) in keys
                .iter()
                .enumerate()
            {
                window.insert_pane_at(index, index, key);
            }
            (registry, window_key, keys)
        }

        #[test]
        fn directions_find_neighbors_and_wrap_in_both_axes() {
            let (registry, key, panes) =
                fixture(11, 11, &[(0, 0, 5, 5), (6, 0, 5, 5), (0, 6, 5, 5), (6, 6, 5, 5)]);
            let window = registry
                .window(key)
                .unwrap();
            let first = registry
                .pane(panes[0])
                .unwrap();
            for (direction, expected) in [
                (Direction::Up, panes[2]),
                (Direction::Down, panes[2]),
                (Direction::Left, panes[1]),
                (Direction::Right, panes[1]),
            ] {
                assert_eq!(
                    window.adjacent_pane(
                        &registry,
                        &crate::emulator::PaneScreenStore::default(),
                        first,
                        direction,
                        PaneStatus::Off,
                        false
                    ),
                    Some(expected)
                );
            }
            let last = registry
                .pane(panes[3])
                .unwrap();
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    &crate::emulator::PaneScreenStore::default(),
                    last,
                    Direction::Down,
                    PaneStatus::Off,
                    false
                ),
                Some(panes[1])
            );
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    &crate::emulator::PaneScreenStore::default(),
                    last,
                    Direction::Right,
                    PaneStatus::Off,
                    false
                ),
                Some(panes[2])
            );
        }

        #[test]
        fn activity_ties_keep_first_and_nonoverlapping_panes_are_excluded() {
            let (mut registry, key, panes) =
                fixture(21, 11, &[(0, 0, 10, 5), (0, 6, 5, 5), (6, 6, 4, 5), (15, 6, 5, 5)]);
            let window = registry
                .window(key)
                .unwrap();
            let first = registry
                .pane(panes[0])
                .unwrap();
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    &crate::emulator::PaneScreenStore::default(),
                    first,
                    Direction::Down,
                    PaneStatus::Off,
                    false
                ),
                Some(panes[1])
            );
            registry
                .pane_mut(panes[2])
                .unwrap()
                .set_active_point(2);
            registry
                .pane_mut(panes[3])
                .unwrap()
                .set_active_point(9);
            let window = registry
                .window(key)
                .unwrap();
            let first = registry
                .pane(panes[0])
                .unwrap();
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    &crate::emulator::PaneScreenStore::default(),
                    first,
                    Direction::Down,
                    PaneStatus::Off,
                    false
                ),
                Some(panes[2])
            );
            assert_eq!(
                window.adjacent_pane(
                    &registry,
                    &crate::emulator::PaneScreenStore::default(),
                    first,
                    Direction::Right,
                    PaneStatus::Off,
                    false
                ),
                None
            );
        }

        #[test]
        fn vertical_wrap_respects_top_and_bottom_status_rows() {
            for (status, top, bottom, height) in [(PaneStatus::Top, 1, 7, 5), (PaneStatus::Bottom, 0, 6, 5)] {
                let (registry, key, panes) = fixture(10, 12, &[(0, top, 10, 5), (0, bottom, 10, height)]);
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!(
                    window.adjacent_pane(
                        &registry,
                        &crate::emulator::PaneScreenStore::default(),
                        registry
                            .pane(panes[0])
                            .unwrap(),
                        Direction::Up,
                        status,
                        false
                    ),
                    Some(panes[1])
                );
                assert_eq!(
                    window.adjacent_pane(
                        &registry,
                        &crate::emulator::PaneScreenStore::default(),
                        registry
                            .pane(panes[1])
                            .unwrap(),
                        Direction::Down,
                        status,
                        false
                    ),
                    Some(panes[0])
                );
            }
        }
    }

    struct FormatQueryingMode {
        screen: Option<Box<Screen>>,
        formats_seen: bool,
    }

    impl ModeStateScreen for FormatQueryingMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn format_querying_mode_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        let pane = context
            .id()
            .pane();
        drop(context.install_state(
            FormatQueryingMode {
                screen: Some(Box::default()),
                formats_seen: false,
            },
            false,
        ));

        let _tree = crate::format::FormatTree::new_with_defaults(
            context
                .input()
                .formats(),
            None,
            None,
            None,
            None,
            Some(pane),
        );
        true
    }

    fn format_querying_mode_formats(context: &ModeFormatContext<'_>, _tree: &mut FormatTree) {
        let state = context.state::<FormatQueryingMode>();
        state
            .borrow_mut()
            .formats_seen = true;
    }

    static FORMAT_QUERYING_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode = ModeFixture::new(
            &FORMAT_QUERYING_MODE_DESCRIPTOR,
            c"format-querying-test-mode",
            WindowPanesFlags::empty(),
            test_mode_free,
        );
        mode.set_formats(Some(format_querying_mode_formats));
        mode
    };

    struct ReentrantMode {
        // VIEW callbacks have no root; this witness retains only its own test environment.
        core: std::sync::Weak<CoreState>,
        screen: Option<Box<Screen>>,
        events: Rc<RefCell<Vec<&'static str>>>,
        nested_updates: usize,
    }

    impl ReentrantMode {
        fn record(&self, event: &'static str) {
            self.events
                .borrow_mut()
                .push(event);
        }
    }

    impl ModeStateScreen for ReentrantMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    impl Drop for ReentrantMode {
        fn drop(&mut self) {
            self.record("removed-drop");
        }
    }

    fn reentrant_mode_free(context: &mut ModeCtx<'_>, _args: ()) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("free");
    }

    fn reentrant_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("nested-resize");
    }

    fn reentrant_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
        let state = context.state::<ReentrantMode>();
        let root = state
            .borrow()
            .core
            .clone();
        let core = root
            .upgrade()
            .unwrap();
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("update-start");
        }
        resize_pane(
            core.server_borrow(),
            context.pane_key(),
            Size {
                width: 81,
                height: 25,
            },
        );
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("update-end");
    }

    fn reentrant_mode_key(
        command: crate::command::CommandBorrow<'_>,
        context: &mut ModeCtx<'_>,
        _arguments: ModeKeyArgs<'_>,
    ) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("key-start");
        }
        crate::server::pane_mode::reset_pane(command.server(), context.pane_key());
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("key-end");
        assert_eq!(state.nested_updates, 6);
    }

    static REENTRANT_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode = ModeFixture::new(
            &REENTRANT_MODE_DESCRIPTOR,
            c"reentrant-test-mode",
            WindowPanesFlags::empty(),
            reentrant_mode_free,
        );
        mode.set_resize(Some(reentrant_mode_resize));
        mode.set_update(Some(reentrant_mode_update));
        mode.set_key(Some(reentrant_mode_key));
        mode
    };

    struct NextMode {
        screen: Option<Box<Screen>>,
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl ModeStateScreen for NextMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn next_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<NextMode>();
        let state = state.borrow();
        state
            .events
            .borrow_mut()
            .push("next-resize");
    }

    static NEXT_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode = ModeFixture::new(
            &NEXT_MODE_DESCRIPTOR,
            c"next-test-mode",
            WindowPanesFlags::empty(),
            test_mode_free,
        );
        mode.set_resize(Some(next_mode_resize));
        mode
    };

    /// Marks a hand-inserted mode as initialized, as `Modes::set_pane` does after init.
    fn mark_mode_initialized(core: &CoreState, id: ModeId) {
        core.ui_borrow()
            .with_pane_ui_mut(id.pane(), |pane| {
                let entry = pane
                    .mode_entry_mut(id)
                    .expect("test mode entry disappeared");
                entry.finish_initialization();
            })
            .unwrap();
    }

    pub(crate) fn mode_init_installs_state_before_reentrant_format_query() {
        let core = crate::app::core::test_support::test_core();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let window_owner = Box::new(test_support::window(&core, Size::default()));
        let window_key = mux.with_registry_mut(|registry| {
            let key = registry.insert_window(window_owner);
            registry
                .window_mut(key)
                .unwrap()
                .bind(WindowId::new(79), key);
            key
        });
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let (pane_owner, screens, _, _) = Pane::new(mux, window_key, 80, 24, settings);
        let pane_owner = Box::new(pane_owner);
        let pane_key = mux.with_registry_and_screens_mut(|registry, records| {
            let key = PaneRecordsMut::new(registry).create_pane(pane_owner);
            records
                .register(key, screens)
                .unwrap();
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.insert_pane_at(0, 0, key);
            window.set_active_key(Some(key));
            key
        });
        let instance = ui.new_mode_instance();
        let pane_uis = ui.panes();
        pane_uis.register(pane_key);
        let entry = mux.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .unwrap();
            WindowModeEntry::new(pane, None, FORMAT_QUERYING_MODE_DESCRIPTOR.descriptor(), instance)
        });
        let id = ui
            .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
            .unwrap();
        let initialized = Modes::new(ui)
            .with_mode(id, |context| {
                format_querying_mode_init(
                    context,
                    ModeInitArgs {
                        item: None,
                        target: None,
                        arguments: None,
                    },
                )
            })
            .expect("initializing mode disappeared");
        assert!(initialized);
        let formats_seen = Modes::new(ui)
            .with_mode(id, |context| {
                let state = context.state::<FormatQueryingMode>();
                state
                    .borrow()
                    .formats_seen
            })
            .expect("initialized mode disappeared");
        assert!(formats_seen);

        ui.with_pane_ui_mut(pane_key, |pane| {
            assert_eq!(pane.remove_mode_from_stack(0), id);
            drop(pane.take_mode_entry(id));
        });
    }

    pub(crate) fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        let core = crate::app::core::test_support::test_core();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let window_owner = Box::new(test_support::window(&core, Size::default()));
        let window_key = mux.with_registry_mut(|registry| {
            let key = registry.insert_window(window_owner);
            registry
                .window_mut(key)
                .expect("registered window disappeared")
                .bind(WindowId::new(80), key);
            assert_eq!(registry.pin_window(key), Ok(1));
            key
        });
        // Pane and mode screens are initialised, as in a real pane, because the
        // nested resize reaches them; initialising reads `extended-keys`.
        let extended_keys =
            crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        let globals = mux.globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(extended_keys, None);
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let (pane_owner, mut screens, resize_order, _) = Pane::new(mux, window_key, 80, 24, settings);
        let pane_owner = Box::new(pane_owner);
        screens
            .base_mut()
            .init(ui.screen_resources(), 80, 24, 0);
        let pane_key = mux.with_registry_and_pane_process_and_screens_mut(|registry, processes, records| {
            let key = PaneRecordsMut::new(registry).create_pane(pane_owner);
            records
                .register(key, screens)
                .unwrap();
            use crate::process::PaneProcessRecord;
            let mut record = PaneProcessRecord::default();
            record
                .io_mut()
                .set_resize_deadline_order(resize_order);
            processes
                .register(key, record)
                .unwrap();
            key
        });
        let pane_uis = ui.panes();
        pane_uis.register(pane_key);
        let events = Rc::new(RefCell::new(Vec::new()));

        {
            mux.with_registry_mut(|registry| {
                PaneRecordsMut::new(registry).insert_pane_order(window_key, pane_key, None, Default::default());
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .set_active_key(Some(pane_key));
            });
            // Real modes draw on an initialised screen; a pane resize reaches it.
            let mut next_screen = Screen::default();
            next_screen.init(ui.screen_resources(), 80, 24, 0);
            let next_instance = ui.new_mode_instance();
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                WindowModeEntry::new(pane, None, NEXT_MODE_DESCRIPTOR.descriptor(), next_instance)
            });
            let next_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            let next_state = NextMode {
                screen: Some(Box::new(next_screen)),
                events: Rc::clone(&events),
            };
            let next_state = Modes::new(ui)
                .with_mode(next_id, |context| context.install_state(next_state, false))
                .expect("next mode disappeared during state installation");
            drop(next_state);
            mark_mode_initialized(&core, next_id);
            let mut current_screen = Screen::default();
            current_screen.init(ui.screen_resources(), 80, 24, 0);
            let current_instance = ui.new_mode_instance();
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                WindowModeEntry::new(pane, None, REENTRANT_MODE_DESCRIPTOR.descriptor(), current_instance)
            });
            let current_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            let current_state = ReentrantMode {
                core: Arc::downgrade(&core.shared_state()),
                screen: Some(Box::new(current_screen)),
                events: Rc::clone(&events),
                nested_updates: 0,
            };
            let current_state = Modes::new(ui)
                .with_mode(current_id, |context| context.install_state(current_state, false))
                .expect("current mode disappeared during state installation");
            drop(current_state);
            mark_mode_initialized(&core, current_id);
            assert!(
                ui.with_pane_ui(current_id.pane(), |ui| ui
                    .find_mode_entry(current_id)
                    .is_some())
                    .unwrap()
            );
            Modes::new(ui).with_mode(current_id, |mode| mode.update());
            Modes::new(ui).with_mode(current_id, |mode| {
                crate::command::interaction::mode::dispatch::key(
                    core.command_borrow(),
                    mode,
                    ModeKeyArgs {
                        client: None,
                        key: Key::NONE,
                        mouse: None,
                    },
                )
            });

            assert_eq!(
                ui.with_pane_ui(pane_key, |ui| ui.current_mode_id())
                    .unwrap(),
                Some(next_id)
            );
            assert!(
                !ui.with_pane_ui(current_id.pane(), |ui| ui
                    .find_mode_entry(current_id)
                    .is_some())
                    .unwrap()
            );
            assert_eq!(
                events
                    .borrow()
                    .as_slice(),
                [
                    "update-start",
                    "nested-resize",
                    "update-end",
                    "key-start",
                    "free",
                    "next-resize",
                    "key-end",
                    "removed-drop",
                ],
            );

            crate::server::pane_mode::reset_pane(core.server_borrow(), pane_key);
        }

        assert_eq!(
            mux.with_registry(|registry| registry.window_usage(window_key)),
            Some(WindowUsage {
                links: 0,
                pins: 1,
            }),
        );
    }

    #[test]
    fn public_indexes_keep_id_order_and_detach_before_storage() {
        let core = crate::app::core::test_support::test_core();
        core.mux_borrow()
            .with_registry_mut(|registry| {
                let first = Box::new(test_support::window(&core, Size::default()));
                let first = registry.insert_window(first);
                registry
                    .window_mut(first)
                    .unwrap()
                    .bind(WindowId::new(4), first);
                let second = Box::new(test_support::window(&core, Size::default()));
                let second = registry.insert_window(second);
                registry
                    .window_mut(second)
                    .unwrap()
                    .bind(WindowId::new(9), second);

                assert_eq!(registry.index_window(first), None);
                assert_eq!(registry.index_window(second), None);
                assert_eq!(registry.first_window_key(), Some(first));
                assert_eq!(registry.next_window_key(WindowId::new(4)), Some(second));
                assert_eq!(registry.window_key_by_id(WindowId::new(4)), Some(first));
                registry.detach_window_index(first);
                assert_eq!(registry.window_key_by_id(WindowId::new(4)), None);
                assert!(
                    registry
                        .window_storage(first)
                        .is_some()
                );

                let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
                let pane = Box::new(Pane::new(core.mux_borrow(), first, 0, 0, settings).0);
                let pane = registry.insert_pane(pane);
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .bind(PaneId::new(7), pane);
                assert_eq!(registry.index_pane(pane), None);
                assert_eq!(registry.pane_key_by_id(PaneId::new(7)), Some(pane));
                registry.detach_pane_index(pane);
                assert_eq!(registry.pane_key_by_id(PaneId::new(7)), None);
                assert!(
                    registry
                        .pane(pane)
                        .is_some()
                );
            });
    }

    /// Given a mode stack, only initialized entries replace the base screen in stack order.
    pub(crate) fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        // Given
        let owner = crate::app::core::test_support::test_core();
        let ui = owner.ui_borrow();
        let server = owner.server_borrow();
        let mux = owner.mux_borrow();
        let pane_key = test_support::pane(&owner, Size::default());
        let insert_mode = || {
            let instance = ui.new_mode_instance();
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                WindowModeEntry::new(pane, None, TEST_MODE_DESCRIPTOR.descriptor(), instance)
            });
            ui.with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap()
        };
        mux.with_registry_and_screens(|_, screens| {
            let pane = screens
                .get(pane_key)
                .unwrap();
            assert!(
                ui.with_pane_ui(pane_key, |ui| match ui.visible_mode() {
                    Some(mode) => mode.with_screen(|screen| ptr::eq(screen, pane.base())),
                    None => ptr::eq(pane.base(), pane.base()),
                })
                .unwrap(),
                "an empty stack shows the base screen"
            );
        });

        // When: the previous mode finishes initialization.
        let previous_id = insert_mode();
        let previous_state = TestMode::new(Some(Box::default()));
        let previous_state = Modes::new(ui)
            .with_mode(previous_id, |context| context.install_state(previous_state, false))
            .expect("previous mode disappeared during state installation");
        let previous_screen = ptr::from_ref(
            previous_state
                .borrow()
                .screen()
                .as_deref()
                .unwrap(),
        );
        drop(previous_state);
        mark_mode_initialized(&owner, previous_id);
        {
            assert!(
                server
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "the initialized mode is visible"
            );
        }

        // When: a new top mode starts initialization, then finishes and is popped.
        let initializing_id = insert_mode();
        let initializing_state = TestMode::new(Some(Box::default()));
        let initializing_state = Modes::new(ui)
            .with_mode(initializing_id, |context| context.install_state(initializing_state, false))
            .expect("initializing mode disappeared during state installation");
        let initializing_screen = ptr::from_ref(
            initializing_state
                .borrow()
                .screen()
                .as_deref()
                .unwrap(),
        );
        drop(initializing_state);
        {
            assert!(
                server
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "initialization keeps the previous screen visible"
            );
            mark_mode_initialized(&owner, initializing_id);
            assert!(
                server
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, initializing_screen))
                    .unwrap(),
                "the top initialized mode is visible"
            );

            let removed_initializing_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.remove_mode_from_stack(0))
                .unwrap();
            assert_eq!(removed_initializing_id, initializing_id);
            assert!(
                server
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "popping the top mode restores the previous screen"
            );
            drop(
                ui.with_pane_ui_mut(pane_key, |ui| ui.take_mode_entry(removed_initializing_id))
                    .unwrap(),
            );

            let removed_previous_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.remove_mode_from_stack(0))
                .unwrap();
            assert_eq!(removed_previous_id, previous_id);
            assert!(
                mux.with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(pane_key)
                        .unwrap();
                    ui.with_pane_ui(pane_key, |ui| match ui.visible_mode() {
                        Some(mode) => mode.with_screen(|screen| ptr::eq(screen, pane.base())),
                        None => ptr::eq(pane.base(), pane.base()),
                    })
                    .unwrap()
                }),
                "popping the last mode restores the base screen"
            );
            drop(
                ui.with_pane_ui_mut(pane_key, |ui| ui.take_mode_entry(removed_previous_id))
                    .unwrap(),
            );
        }
        let pane = mux.with_registry_mut(|registry| {
            registry
                .unpin_pane(pane_key)
                .expect("failed to release test pane pin");
            registry
                .remove_pane(pane_key)
                .expect("pane removal failed")
        });
        let pane_uis = ui.panes();
        drop(pane_uis.take(pane_key));
        drop(pane);
    }

    pub(crate) fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        // Given: an unlinked window retained by one detached pane.
        let owner = Box::new(crate::app::core::CoreState::new());
        let mux = owner.mux_borrow();
        let mut root = Box::new(test_support::window(&owner, Size::default()));
        // The fixture tree has no parent to copy the definition from, so add it from the table.
        let definition = crate::config::options::OptionDef::find(b"pane-base-index")
            .expect("pane-base-index is a known option");
        root.options_mut()
            .set_default(definition, None);
        root.options_mut()
            .set_number(b"pane-base-index", 7);
        let window_pointer = ptr::from_ref(root.as_ref());
        let window_key = mux.with_registry_mut(|registry| {
            let key = registry.insert_window(root);
            registry
                .window_mut(key)
                .unwrap()
                .bind(WindowId::new(0), key);
            key
        });
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let pane = Box::new(Pane::new(mux, window_key, 0, 0, settings).0);
        let pane_key = mux.with_registry_mut(|registry| PaneRecordsMut::new(registry).create_pane(pane));
        let selection = |window: &Window| {
            [window.active_key(), window.modal_key(), window.modal_last_key(), window.was_zoomed_key()]
        };
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.set_active_key(Some(pane_key));
            window.begin_modal(pane_key);
            window.push_zoom_target(true, true, Some(pane_key));
            assert_eq!(selection(window), [Some(pane_key); 4]);
            window.mark_destroyed();
        });

        // When / Then: identity disappears, but storage and inherited options remain usable.
        let retained = mux.with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(window_key));
        assert!(matches!(retained, Ok(None)));
        mux.with_registry(|registry| {
            assert!(
                registry
                    .window(window_key)
                    .is_none()
            );
            let retained = registry
                .window_storage(window_key)
                .unwrap();
            assert_eq!(ptr::from_ref(retained), window_pointer);
            assert_eq!(
                registry
                    .pane(pane_key)
                    .unwrap()
                    .window_key(),
                Some(window_key)
            );
        });
        assert_eq!(
            owner
                .options(OptionOwner::Pane(pane_key))
                .number(b"pane-base-index"),
            7
        );
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_storage_mut(window_key)
                .unwrap();
            // Selection survives independently of pane-list membership during teardown.
            assert_eq!(selection(window), [Some(pane_key); 4]);
            window.set_active_key(None);
            window.forget_pane(pane_key);
            assert_eq!(selection(window), [None; 4]);
        });

        // When / Then: releasing the final pane makes the destroyed window reclaimable.
        let pane = mux.with_registry_mut(|registry| {
            registry
                .unpin_pane(pane_key)
                .expect("failed to release test pane pin");
            registry
                .remove_pane(pane_key)
                .unwrap()
        });
        let pane_uis = owner
            .ui_borrow()
            .panes();
        drop(pane_uis.take(pane_key));
        drop(pane);
        let removed = mux.with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(window_key));
        drop(
            removed
                .expect("window storage removal failed")
                .expect("window must be orphaned"),
        );
        assert!(mux.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .is_none()
        }));
    }

    mod links {
        mod reverse_links {
            use crate::kernel::model_key::WinLinkKey;
            use crate::kernel::slots::GenerationalKey;
            use crate::mux::window::test_support::window_empty;

            /// Given reverse links in insertion order, when the middle link is removed, then survivors keep order.
            #[test]
            fn removing_a_link_preserves_survivor_order() {
                // Given
                let keys = [1, 2, 3].map(|slot| WinLinkKey::from_parts(slot, 1).unwrap());
                let mut window = window_empty();
                for key in keys {
                    window.add_winlink_key(key);
                }

                // When
                window.remove_winlink_key(keys[1]);

                // Then
                assert_eq!(
                    window
                        .winlink_keys()
                        .collect::<Vec<_>>(),
                    [keys[0], keys[2]],
                    "{keys:?}"
                );
            }
        }
    }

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
            use crate::kernel::slots::GenerationalKey;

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
        use crate::kernel::slots::GenerationalKey;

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
        use crate::kernel::slots::GenerationalKey;

        #[test]
        fn coordinate_targets_respect_status_rows_and_the_one_row_bottom_sentinel() {
            let mut window = window_empty();
            window.set_size(Size {
                width: 80,
                height: 24,
            });
            assert_eq!(window.target_coordinates(CoordinateTarget::TopLeft, PaneStatus::Top), (0, 1));
            assert_eq!(window.target_coordinates(CoordinateTarget::BottomRight, PaneStatus::Bottom), (79, 22));
            assert_eq!(window.target_coordinates(CoordinateTarget::Left, PaneStatus::Off), (0, 12));
            window.set_size(Size {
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
            let mux = core.mux_borrow();
            for (xpixel, ypixel, expected) in
                [(0, 0, (16, 32)), (9, 0, (9, 32)), (0, 11, (16, 11)), (9, 11, (9, 11))]
            {
                let before = SessionTime::now();

                // When
                let orders = (
                    mux.deadlines()
                        .new_deadline_order(),
                    mux.deadlines()
                        .new_deadline_order(),
                    mux.deadlines()
                        .new_deadline_order(),
                );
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
        use crate::kernel::geometry::Size;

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
