use super::Screen;
use super::pane_close_set::{PaneCloseAction, PaneCloseSet};
use super::{
    LayoutTree, PaneFlags, PaneLifecycleResult, PaneStatus, ScrollbarMode, ScrollbarPosition, Window,
    WindowFlags,
};
use crate::config::options::{OptionScope, OptionStore};
use crate::emulator::PaneScreens;
use crate::emulator::input::{InputOwner, InputParserHandle};
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::pane_screens::ScreenFlags;
use crate::emulator::pane_settings::PaneSettings;
use crate::kernel::border::PaneBorderLines;
use crate::kernel::cell::Cell;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::model_key::{LayoutNodeKey, PaneKey, SessionKey, WindowKey};
use crate::kernel::mouse::MouseEvent;
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::style::Style;
use crate::kernel::theme::ClientTheme;
use crate::mux::ModelRegistry;
use crate::platform::bytes::c_string_bytes;
use crate::platform::fnmatch;
use crate::platform::log::LogBytes;
use crate::platform::posix_regex::PosixRegex;
use crate::process::PaneIo;
use crate::process::PaneProcess;
use crate::process::PaneResize;
use crate::runtime::{DeadlineDispatchOrder, ModelLink, NativeEndpoint};
use bstr::BString;
use std::collections::VecDeque;
use std::os::fd::OwnedFd;

/// Only the client-owned values read by the pane focus rule, in accept order.
#[derive(Clone, Copy)]
pub struct PaneClientFacts {
    pub session: Option<SessionKey>,
    pub flags: ClientFlags,
}

/// Terminal-pane aggregate mirroring tmux's `struct window_pane` in `window.c`.
/// Registry-owned and initially pinned, with options and model geometry.
/// Screen, process and presentation state belong to companions; parent/layout keys are non-owning.
/// Public identity can detach before endpoint closure and final pin release reclaim storage.
/// The base screen may temporarily belong to a writer and must be restored to its exact owner.
/// Zoom visibility depends on a current layout cell, not on whether the pane storage still exists.
pub struct Pane {
    id: PaneId,
    key: Option<PaneKey>,
    pending_lifecycle: Option<Box<PanePendingLifecycle>>,
    active_point: u32,
    window: Option<WindowKey>,
    options: Box<OptionStore>,
    layout_cell: Option<LayoutNodeKey>,
    saved_layout_cell: Option<LayoutNodeKey>,
    sx: u32,
    sy: u32,
    xoff: i32,
    yoff: i32,
    flags: PaneFlags,
    scrollbar_style: Style,
    scrollbar_order: Option<DeadlineDispatchOrder>,
    scrollbar_facts: ScrollbarFacts,
    scrollbar_mode: PaneScrollbarMode,
}

/// Scrollbar state shared by geometry, redraw and mouse policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollbarFacts {
    pub visible: bool,
    pub hovered: bool,
}

/// Geometry-relevant admission supplied when the UI changes the current mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneScrollbarMode {
    pub hides: bool,
    pub copy_or_view: bool,
}

/// Current pane admission combined with the active pane's scrollbar suppression.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneScrollbarModes {
    pub active_hides: bool,
    pub copy_or_view: bool,
}

/// Pane-owned current close barrier/continuation plus later actions in arrival order.
/// The current action and barrier may be temporarily taken for dispatch; queued requests retain
/// ownership until completion or explicit cancellation, and advancement snapshots remaining endpoints.
pub(super) struct PanePendingLifecycle {
    close: Option<PaneCloseSet>,
    action: Option<PaneCloseAction>,
    queued: VecDeque<PaneCloseAction>,
}

impl PanePendingLifecycle {
    /// Borrows the action retained behind the current barrier.
    #[cfg(test)]
    pub(crate) fn action(&self) -> &Option<PaneCloseAction> {
        &self.action
    }

    /// Transfers later lifecycle actions, leaving an empty FIFO.
    pub(crate) fn take_queued(&mut self) -> VecDeque<PaneCloseAction> {
        std::mem::take(&mut self.queued)
    }

    /// Installs the first owned action with an unstarted endpoint snapshot and an empty FIFO.
    fn new(pane: &Pane, io: &PaneIo, action: PaneCloseAction) -> Self {
        Self {
            close: Some(action.close_set(pane, io)),
            action: Some(action),
            queued: VecDeque::new(),
        }
    }

    /// Retains a later action until the current close barrier completes.
    fn enqueue(&mut self, action: PaneCloseAction) {
        self.queued
            .push_back(action);
    }

    /// Transfers the next queued lifecycle action without starting its barrier.
    pub(super) fn next_action(&mut self) -> Option<PaneCloseAction> {
        self.queued
            .pop_front()
    }

    /// Only owner-field reads occur during advancement; the same allocation keeps the remaining queue.
    fn advance(mut self: Box<Self>, pane: &Pane, io: &PaneIo) -> Option<Box<Self>> {
        let action = self.next_action()?;
        self.close = Some(action.close_set(pane, io));
        self.action = Some(action);
        Some(self)
    }

    /// Transfers the current barrier for dispatch; an active lifecycle must have one to take.
    /// Restore it on failure before returning control to the owner.
    pub(super) fn take_close(&mut self) -> PaneCloseSet {
        self.close
            .take()
            .expect("active pane lifecycle must retain its close set")
    }

    /// Returns an unfinished barrier to the current action before dispatch resumes.
    pub(super) fn restore_close(&mut self, close: PaneCloseSet) {
        self.close = Some(close);
    }

    /// Transfers the current continuation after the barrier completes, leaving later actions queued.
    pub(super) fn take_action(&mut self) -> PaneCloseAction {
        self.action
            .take()
            .expect("completed pane lifecycle lost its action")
    }
}

impl Pane {
    /// Ports owner initialization in `window_pane_create()` without registry insertion or PTY spawning.
    /// Records the parent and cell size, allocating resize/sync/scrollbar deadline orders in that order.
    /// Returns screen ownership and resize/scrollbar ranks for same-generation companion registration.
    pub(crate) fn new(
        input: crate::mux::MuxBorrow<'_>,
        window: WindowKey,
        width: u32,
        height: u32,
        settings: PaneSettings,
    ) -> (Self, PaneScreens, DeadlineDispatchOrder, DeadlineDispatchOrder) {
        let mut pane = Self::empty();
        pane.window = Some(window);
        let resize_order = input
            .deadlines()
            .new_deadline_order();
        let mut screens = PaneScreens::new(settings);
        screens.set_sync_deadline_order(
            input
                .deadlines()
                .new_deadline_order(),
        );
        let scrollbar_order = input
            .deadlines()
            .new_deadline_order();
        pane.scrollbar_order = Some(scrollbar_order);
        screens.insert_flags(ScreenFlags::STYLECHANGED);
        pane.sx = width;
        pane.sy = height;
        (pane, screens, resize_order, scrollbar_order)
    }

    /// Builds an unregistered, parentless model owner without companion allocation.
    /// Construction/registration must supply identity, dimensions and deadline orders before normal dispatch.
    pub(crate) fn empty() -> Self {
        Self {
            id: PaneId::new(0),
            key: None,
            pending_lifecycle: None,
            active_point: 0,
            window: None,
            options: Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
            layout_cell: None,
            saved_layout_cell: None,
            sx: 0,
            sy: 0,
            xoff: 0,
            yoff: 0,
            flags: PaneFlags::empty(),
            scrollbar_style: Style::default(),
            scrollbar_order: None,
            scrollbar_facts: ScrollbarFacts::default(),
            scrollbar_mode: PaneScrollbarMode::default(),
        }
    }

    /// Current cell in the owning window's layout, absent while hidden by zoom.
    #[inline]
    pub fn layout_cell(&self) -> Option<LayoutNodeKey> {
        self.layout_cell
    }

    /// Commits a cell issued by this pane's owning window layout.
    #[inline]
    pub fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    /// Layout cell retained while zoom hides the current cell.
    #[inline]
    pub fn saved_layout_cell(&self) -> Option<LayoutNodeKey> {
        self.saved_layout_cell
    }

    /// Replaces the non-owning zoom snapshot without changing current visibility.
    #[inline]
    pub fn set_saved_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.saved_layout_cell = cell;
    }

    /// Returns the stored parent-window key without checking whether it still resolves.
    #[inline]
    pub fn window_key(&self) -> Option<WindowKey> {
        self.window
    }

    /// Internal identity of a registered pane, distinct from its public pane number.
    #[inline]
    pub fn model_key(&self) -> PaneKey {
        self.key
            .expect("registered pane must have a key")
    }

    /// Ports the size commit in `window_pane_resize()`; queues old/new dimensions before updating cell size.
    /// Returns the same transition for notification payloads; screen reflow and PTY ioctl happen elsewhere.
    pub(super) fn queue_resize(&mut self, io: &mut PaneIo, width: u32, height: u32) -> PaneResize {
        let resize = PaneResize::new(width, height, self.sx, self.sy);
        io.queue_resize(resize);
        self.sx = width;
        self.sy = height;
        resize
    }
    /// Whether exit status, PTY data and pipe output allow this pane to be destroyed.
    /// Port of `window_pane_destroy_ready()`; queries pending kernel PTY bytes and requires wait/editor
    /// exit status when needed. The caller supplies the process companion's pending wait/editor facts.
    /// Unsupported pending-data queries do not prevent destruction.
    pub fn is_destroy_ready(&self, io: &PaneIo, wait_item: Option<QueueItemId>, editor_pending: bool) -> bool {
        crate::runtime::probe::observe_pipe_queue(
            self.id
                .get(),
            "destroy_ready",
            || {
                io.pipe_descriptor()?;
                Some(io.pipe_queue())
            },
        );
        if io
            .pipe_descriptor()
            .is_some()
            && io.pipe_queue() != 0
        {
            return false;
        }
        if io
            .descriptor()
            .is_some_and(crate::platform::osdep_linux::has_pending_data)
        {
            return false;
        }
        if !self
            .flags
            .contains(PaneFlags::EXITED)
        {
            return false;
        }
        if wait_item.is_some()
            && !self
                .flags
                .contains(PaneFlags::STATUSREADY)
        {
            return false;
        }
        if editor_pending
            && !self
                .flags
                .contains(PaneFlags::STATUSREADY)
        {
            return false;
        }
        true
    }

    /// Port of `window_pane_exited()`; true for the exit flag or an absent/retired PTY descriptor.
    /// Does not imply buffered output is drained or child wait status is available.
    pub fn has_exited(&self, io: &PaneIo) -> bool {
        self.flags
            .contains(PaneFlags::EXITED)
            || io
                .endpoint()
                .is_none_or(|endpoint| {
                    endpoint
                        .descriptor()
                        .is_none()
                })
    }

    /// Port of `window_pane_is_floating()`; an absent current layout cell is not floating.
    /// The supplied tree must be the parent window's tree that issued the cell key.
    pub fn is_floating(&self, layout: &LayoutTree) -> bool {
        match self.layout_cell() {
            Some(cell) => layout.is_floating(cell),
            None => false,
        }
    }

    /// Port of `window_pane_is_visible()`; all panes are visible when unzoomed, otherwise only current cells.
    /// The window must be this pane's parent; visibility does not test geometry, overlap or destruction.
    pub fn is_visible(&self, window: &Window) -> bool {
        !window
            .flags()
            .contains(WindowFlags::ZOOMED)
            || self
                .layout_cell()
                .is_some()
    }

    /// Port of `window_pane_printable_flags()`; emits active, MRU, zoomed, floating, overlay and modal markers.
    /// Requires a registered pane and its owning window/layout; returns owned bytes without a NUL terminator.
    pub fn printable_flags(&self, window: &Window) -> BString {
        let key = self.model_key();
        let mut flags = Vec::with_capacity(6);
        if window.active_key() == Some(key) {
            flags.push(b'*');
        }
        if window
            .history_keys()
            .next()
            == Some(key)
        {
            flags.push(b'-');
        }
        if self
            .flags
            .contains(PaneFlags::ZOOMED)
        {
            flags.push(b'Z');
        }
        if self.is_floating(window.layout()) {
            flags.push(b'F');
        }
        if self
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
        {
            flags.push(b'A');
        }
        if window.modal_key() == Some(key) {
            flags.push(b'O');
        }
        flags.into()
    }

    /// Translates the current or previous mouse report into coordinates inside the pane.
    /// Port of `cmd_mouse_at()`: returns `None` outside its bounds and only logs the lookup.
    pub fn mouse_position(&self, mouse: &MouseEvent, last: bool) -> Option<(u32, u32)> {
        let (x, y) = if last {
            (mouse.last_x, mouse.last_y)
        } else {
            (mouse.x, mouse.y)
        };
        // Terminal reports can use any unsigned position, including one whose viewport offset wraps.
        let x = x.wrapping_add(mouse.offset_x);
        let mut y = y.wrapping_add(mouse.offset_y);
        crate::log_debug!("cmd_mouse_at: x={}, y={}{}", x, y, if last { " (last)" } else { "" });
        if mouse.status_at == Some(0) && y >= mouse.status_lines {
            y -= mouse.status_lines;
        }

        // C compared the positions as `int`; inside the pane they are at least
        // its offset, so the differences below are the positions in the pane.
        let (x, y) = (x as i32, y as i32);
        let position = self.position();
        let size = self.size();
        if x < position.x || x >= position.x + size.width as i32 {
            return None;
        }
        if y < position.y || y >= position.y + size.height as i32 {
            return None;
        }
        Some(((x - position.x) as u32, (y - position.y) as u32))
    }

    /// Ports `window_pane_status_get_range()` with a pre-resolved border-status policy.
    /// Resolves the text column only on the status row, subtracting the two-cell text inset.
    /// The caller queries presentation ranges after ending its model borrow.
    pub fn status_text_column(&self, column: u32, row: u32, status: PaneStatus) -> Option<u32> {
        let status_row = match status {
            PaneStatus::Off => return None,
            PaneStatus::Top => (self.yoff - 1) as u32,
            PaneStatus::Bottom => (self.yoff + self.sy as i32) as u32,
        };
        if status_row != row {
            return None;
        }
        // Mouse hits before the status text, or on a negatively positioned pane, use unsigned column offsets.
        let column = column
            .wrapping_sub(self.xoff as u32)
            .wrapping_sub(2);
        Some(column)
    }

    /// Ports eligibility in `window_pane_update_focus()` without writing focus bytes or changing flags.
    /// Requires this registered pane's retained parent: it must be active and the caller must report no window menu.
    /// A focused attached client must currently show the window without an overlay.
    pub fn should_focus<I>(&self, models: &ModelRegistry, has_menu: bool, clients: impl FnOnce() -> I) -> bool
    where
        I: Iterator<Item = PaneClientFacts>,
    {
        let window_key = self
            .window_key()
            .expect("pane has no window");
        let window = models
            .window_storage(window_key)
            .expect("pane window disappeared");
        if window.active_key() != Some(self.model_key()) || has_menu {
            return false;
        }
        for client in clients() {
            let Some(session) = client
                .session
                .and_then(|key| models.session(key))
            else {
                continue;
            };
            let current = session
                .current_key()
                .and_then(|key| models.winlink(key));
            if session.attached() != 0
                && client
                    .flags
                    .contains(ClientFlags::FOCUSED)
                && current.is_some_and(|link| link.window_key() == Some(window_key))
            {
                return true;
            }
        }
        false
    }

    /// Ports the style comparison in `window_redraw_active_switch()`; marks redraw on any visual difference.
    /// Compares cached active/inactive cells, dim levels and palette mappings without changing selection.
    pub(super) fn redraw_active_style(&self, screens: &mut PaneScreens, styles: [(Cell, u32); 2]) {
        let [(cell, dim), (active_cell, active_dim)] = styles;
        if !cell.looks_like(&active_cell)
            || dim != active_dim
            || screens.palette(cell.foreground) != screens.palette(active_cell.foreground)
            || screens.palette(cell.background) != screens.palette(active_cell.background)
        {
            screens.insert_flags(ScreenFlags::REDRAW);
        }
    }

    /// A floating overlay may retain its own layout above a zoomed pane.
    pub(super) fn floats_over_zoom(&self, layout: &LayoutTree) -> bool {
        self.flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && self.is_floating(layout)
    }

    /// Ports the flag/write phase after the caller records a changed theme through the presentation port.
    /// Queues the light/dark reply after the caller clears the screen's theme invalidation.
    pub(super) fn send_theme_update(&mut self, io: &mut PaneIo, theme: ClientTheme) {
        match theme {
            ClientTheme::THEME_LIGHT => {
                crate::log_debug!(
                    "window_pane_send_theme_update: %{} light theme",
                    self.id
                        .get()
                );
                io.write(b"\x1B[?997;2n");
            }
            ClientTheme::THEME_DARK => {
                crate::log_debug!(
                    "window_pane_send_theme_update: %{} dark theme",
                    self.id
                        .get()
                );
                io.write(b"\x1B[?997;1n");
            }
            ClientTheme::THEME_UNKNOWN => {
                crate::log_debug!(
                    "window_pane_send_theme_update: %{} unknown theme",
                    self.id
                        .get()
                );
            }
            _ => {}
        }
    }

    /// Registration order used to break ties between scrollbar deadlines; empty fixtures have no order.
    pub(crate) fn scrollbar_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.scrollbar_order
    }

    /// Reads the model's auto-hide latch and hover state without borrowing presentation storage.
    pub fn scrollbar_facts(&self) -> ScrollbarFacts {
        self.scrollbar_facts
    }

    /// Commits visibility without effects; hiding also clears hover, even if already hidden.
    pub(crate) fn set_scrollbar_visible(&mut self, visible: bool) -> bool {
        let changed = self
            .scrollbar_facts
            .visible
            != visible;
        self.scrollbar_facts
            .visible = visible;
        if !visible {
            self.scrollbar_facts
                .hovered = false;
        }
        changed
    }

    /// Records mouse hover independently of the visibility latch and deadline.
    pub(crate) fn set_scrollbar_hover(&mut self, hovered: bool) {
        self.scrollbar_facts
            .hovered = hovered;
    }

    /// Updates geometry admission before mode initialization, teardown or layout can query it.
    pub fn set_scrollbar_mode(&mut self, mode: PaneScrollbarMode) {
        self.scrollbar_mode = mode;
    }

    /// Current mode's geometry admission, independent of UI identity and dispatch storage.
    pub fn scrollbar_mode(&self) -> PaneScrollbarMode {
        self.scrollbar_mode
    }

    /// Combines model facts at the geometry read point; no active pane means no suppression.
    pub fn scrollbar_modes(&self, registry: &ModelRegistry, window: &Window) -> PaneScrollbarModes {
        let active = window
            .active_key()
            .and_then(|key| registry.pane(key));
        PaneScrollbarModes {
            active_hides: active.is_some_and(|pane| {
                pane.scrollbar_mode
                    .hides
            }),
            copy_or_view: self
                .scrollbar_mode
                .copy_or_view,
        }
    }

    /// Port of `window_pane_show_scrollbar()`; tests policy eligibility, not current auto-hide visibility.
    /// Alternate base screens suppress scrollbars, as does the active mode's hide flag while zoomed.
    /// Modal policy allows only copy/view modes; the supplied parent and active pane must resolve.
    pub(crate) fn shows_scrollbar(&self, window: &Window, modes: PaneScrollbarModes, alternate: bool) -> bool {
        if alternate {
            return false;
        }
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
            && modes.active_hides
        {
            return false;
        }
        let (policy, _) = window.scrollbar();
        policy == ScrollbarMode::On
            || policy == ScrollbarMode::AutoHide
            || policy == ScrollbarMode::Modal && modes.copy_or_view
    }

    /// Port of `window_pane_scrollbar_reserve()`; only an eligible always-on scrollbar consumes layout width.
    pub fn reserves_scrollbar(&self, window: &Window, active_hides: bool, alternate: bool) -> bool {
        window
            .scrollbar()
            .0
            == ScrollbarMode::On
            && self.shows_scrollbar(
                window,
                PaneScrollbarModes {
                    active_hides,
                    copy_or_view: false,
                },
                alternate,
            )
    }

    /// Reserved scrollbar columns, including padding; alternate screens reserve none.
    /// Port of the scrollbar-width phase of `window_pane_full_size_offset()`.
    pub fn reserved_scrollbar_width(&self, window: &Window, active_hides: bool, alternate: bool) -> i32 {
        if !self.reserves_scrollbar(window, active_hides, alternate) {
            return 0;
        }
        self.scrollbar_style
            .scrollbar_width()
            + self
                .scrollbar_style
                .scrollbar_pad()
    }

    /// Port of `window_pane_scrollbar_overlay()`; eligible modal/auto-hide scrollbars overlay pane cells.
    pub fn scrollbar_overlay(&self, window: &Window, modes: PaneScrollbarModes, alternate: bool) -> bool {
        window.scrollbar_auto_hides() && self.shows_scrollbar(window, modes, alternate)
    }

    /// Port of `window_pane_scrollbar_visible()`; combines eligibility with the auto-hide visibility latch.
    pub fn scrollbar_visible(
        &self,
        window: &Window,
        modes: PaneScrollbarModes,
        auto_visible: bool,
        alternate: bool,
    ) -> bool {
        self.shows_scrollbar(window, modes, alternate) && (!window.scrollbar_auto_hides() || auto_visible)
    }

    /// Replaces a completed lifecycle with its next FIFO action, or clears exhausted state.
    /// Captures remaining endpoint slots only; does not close resources or execute continuations.
    pub(super) fn advance_lifecycle(&mut self, io: &PaneIo) {
        self.pending_lifecycle = self
            .take_pending_lifecycle()
            .and_then(|pending| pending.advance(self, io));
    }

    /// Tests owner-local pending work and endpoint presence, even if a descriptor already retired.
    /// Parent-window lifecycle checks are added by the registry query view.
    pub(super) fn respawn_needs_close(&self, io: &PaneIo) -> bool {
        self.pending_lifecycle
            .is_some()
            || io
                .endpoint()
                .is_some()
            || io
                .pipe_endpoint()
                .is_some()
    }

    /// Owns an action in the existing FIFO or creates the first unstarted endpoint close barrier.
    /// Always returns `Pending`; root orchestration dispatches the barrier and continuation later.
    pub(super) fn enqueue_lifecycle(&mut self, io: &PaneIo, action: PaneCloseAction) -> PaneLifecycleResult {
        match self
            .pending_lifecycle
            .as_mut()
        {
            Some(pending) => pending.enqueue(action),
            None => self.pending_lifecycle = Some(Box::new(PanePendingLifecycle::new(self, io, action))),
        }
        PaneLifecycleResult::Pending
    }
    /// Public pane number, distinct from the generation-checked storage key.
    pub fn id(&self) -> PaneId {
        self.id
    }

    /// Storage identity, absent until registration binds this owner.
    pub fn key(&self) -> Option<PaneKey> {
        self.key
    }

    /// Binds public identity and a non-owning storage key before the pane ID index is published.
    pub(crate) fn bind(&mut self, id: PaneId, key: PaneKey) {
        self.id = id;
        self.key = Some(key);
    }

    /// Changes only the parent key; the caller repairs pane orders, options and layout relationships.
    pub fn move_to_window(&mut self, key: WindowKey) {
        self.window = Some(key);
    }

    /// Snapshots committed cell dimensions, which may precede application of queued PTY resizes.
    pub fn size(&self) -> Size {
        Size {
            width: self.sx,
            height: self.sy,
        }
    }

    /// Snapshots window-relative cell offsets; floating panes may have negative coordinates.
    pub fn position(&self) -> Point<i32> {
        Point {
            x: self.xoff,
            y: self.yoff,
        }
    }

    /// Commits signed cell offsets within the owning window.
    pub fn set_position(&mut self, position: Point<i32>) {
        self.xoff = position.x;
        self.yoff = position.y;
    }

    /// Current lifecycle, input and pending redraw flags.
    pub fn flags(&self) -> PaneFlags {
        self.flags
    }

    /// Marks model effects without clearing other pending work.
    pub fn insert_flags(&mut self, flags: PaneFlags) {
        self.flags
            .insert(flags);
    }

    /// Acknowledges only the supplied lifecycle or effect bits.
    pub fn remove_flags(&mut self, flags: PaneFlags) {
        self.flags
            .remove(flags);
    }

    /// Changes the supplied bits together without altering other model flags.
    pub fn set_flags(&mut self, flags: PaneFlags, enabled: bool) {
        self.flags
            .set(flags, enabled);
    }

    /// Local window-scope option overrides; inherited reads use the option access boundary.
    pub fn options(&self) -> &OptionStore {
        &self.options
    }

    /// Mutates local overrides without resolving inherited options or dispatching changes.
    pub fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    /// Current close barrier, continuation and queued later actions.
    pub(super) fn pending_lifecycle(&self) -> Option<&PanePendingLifecycle> {
        self.pending_lifecycle
            .as_deref()
    }

    /// Mutates the retained lifecycle without dispatching its continuation.
    pub(super) fn pending_lifecycle_mut(&mut self) -> Option<&mut PanePendingLifecycle> {
        self.pending_lifecycle
            .as_deref_mut()
    }

    /// Transfers lifecycle ownership for pure advancement or cancellation outside the registry borrow.
    pub(super) fn take_pending_lifecycle(&mut self) -> Option<Box<PanePendingLifecycle>> {
        self.pending_lifecycle
            .take()
    }

    /// Stores the raw wait status before making it available to exit handlers.
    /// Registered callers commit both stores in one joint borrow, before running handlers.
    pub fn record_exit_status(&mut self, process: &mut PaneProcess, status: i32) {
        process.record_exit_status(status);
        self.flags
            .insert(PaneFlags::STATUSREADY | PaneFlags::EXITED);
    }

    /// Remain-on-exit drawing is distinct from receiving the child's wait status.
    /// Registered callers mark both stores in one joint borrow before the first draw.
    pub fn mark_dead(&mut self, process: &mut PaneProcess, now: i64) {
        self.flags
            .insert(PaneFlags::STATUSDRAWN);
        process.mark_dead(now);
    }

    /// Ports pane snapshotting in `window_zoom()`; saves the current cell and clears zoom visibility.
    pub(crate) fn save_layout_cell(&mut self) {
        self.saved_layout_cell = self.layout_cell;
        self.layout_cell = None;
    }

    /// Ports pane restoration in `window_unzoom()`; consumes the saved cell and clears only `ZOOMED`.
    pub(crate) fn restore_layout_cell(&mut self) {
        self.layout_cell = self
            .saved_layout_cell
            .take();
        self.flags
            .remove(PaneFlags::ZOOMED);
    }

    /// Pane's most recent window-local activity rank.
    pub(crate) fn active_point(&self) -> u32 {
        self.active_point
    }

    /// Commits an activity rank allocated by the owning window.
    pub(crate) fn set_active_point(&mut self, point: u32) {
        self.active_point = point;
    }

    /// Cached scrollbar width, padding and appearance used by model geometry.
    pub fn scrollbar_style(&self) -> &Style {
        &self.scrollbar_style
    }

    /// Replaces the cached scrollbar style after inherited style expansion has finished.
    pub fn set_scrollbar_style(&mut self, style: Style) {
        self.scrollbar_style = style;
    }

    /// Returns the first matching visible base-screen line, one-based, or zero when no line matches.
    /// Port of `window_pane_search()`; searches NUL-terminated term bytes with glob containment or POSIX regex,
    /// trimming trailing C whitespace from each line. Invalid regex also returns zero; history/mode screens are excluded.
    pub fn search_visible_line(screen: &Screen, term: &[u8], regex: bool, ignore_case: bool) -> u32 {
        let grid = screen.grid();
        let term = c_string_bytes(term);
        let mut glob_pattern = Vec::new();
        let mut expression = if regex {
            let Some(expression) = PosixRegex::new(term, ignore_case) else {
                return 0;
            };
            Some(expression)
        } else {
            glob_pattern.reserve(term.len() + 2);
            glob_pattern.push(b'*');
            glob_pattern.extend_from_slice(term);
            glob_pattern.push(b'*');
            None
        };
        for row in 0..grid.height() {
            let mut line = grid.view_string_cells(0, row, grid.width());
            while line
                .last()
                .is_some_and(|byte| matches!(*byte, b' ' | b'\t'..=b'\r'))
            {
                line.pop();
            }
            crate::log_debug!("window_pane_search: {}", LogBytes::new(&line));
            let found = if let Some(expression) = &mut expression {
                expression.exec_at(&line, 0, &mut [], false)
            } else {
                fnmatch::matches(&glob_pattern, &line, ignore_case)
            };
            if found {
                return row + 1;
            }
        }
        0
    }

    /// Measures the pane interior plus reserved scrollbar width/padding, excluding borders.
    /// Port of `window_pane_full_size_offset()`; `window` must own this pane and its layout.
    /// A left reserved scrollbar shifts the signed origin; auto-hidden overlays reserve no space.
    pub(crate) fn full_geometry(&self, window: &Window, active_hides: bool, alternate: bool) -> Rect<i32> {
        let scrollbar_width = self.reserved_scrollbar_width(window, active_hides, alternate) as u32;
        Rect {
            origin: Point {
                x: self
                    .position()
                    .x
                    - if window
                        .scrollbar()
                        .1
                        == ScrollbarPosition::Left
                    {
                        scrollbar_width as i32
                    } else {
                        0
                    },
                y: self
                    .position()
                    .y,
            },
            size: Size {
                width: self
                    .size()
                    .width
                    + scrollbar_width,
                height: self
                    .size()
                    .height,
            },
        }
    }

    /// Whether this floating pane, including borders and reserved scrollbar, overlaps another pane.
    /// Both panes must belong to `window`; the other pane's scrollbar counts but its borders do not.
    /// Port of `window_pane_floating_overlaps()` with half-open cell bounds.
    pub fn floating_overlaps(
        &self,
        pane: &Pane,
        window: &Window,
        active_hides: bool,
        lines: PaneBorderLines,
        alternate: (bool, bool),
    ) -> bool {
        if !self.is_floating(window.layout()) {
            return false;
        }
        let Rect {
            origin: floating_origin,
            size: floating_size,
        } = self.full_geometry(window, active_hides, alternate.0);
        let Rect {
            origin,
            size,
        } = pane.full_geometry(window, active_hides, alternate.1);
        let border = i32::from(lines != PaneBorderLines::PANE_LINES_NONE);
        floating_origin.x - border < origin.x + size.width as i32
            && floating_origin.x + floating_size.width as i32 + border > origin.x
            && floating_origin.y - border < origin.y + size.height as i32
            && floating_origin.y + floating_size.height as i32 + border > origin.y
    }

    /// Installs the pane endpoint and binds its parser without looking the pane up again.
    /// Port of `window_pane_set_event()`; requires bound pane identity. Takes descriptor ownership when supplied,
    /// always creates a pane-bound parser, and leaves endpoint opening to the lifecycle dispatcher.
    /// Returns any replaced parser lease for explicit release after the model and screen borrows end.
    ///
    /// # Panics
    /// Panics if parser registration identity or deadline ordering is exhausted.
    pub fn set_event(
        &mut self,
        input: InputBorrow<'_>,
        io: &mut PaneIo,
        screens: &mut PaneScreens,
        descriptor: Option<OwnedFd>,
    ) -> Option<InputParserHandle> {
        if let Some(descriptor) = descriptor {
            io.install_endpoint(NativeEndpoint::create(descriptor, ModelLink::Pane(self.id()), true, true));
        }
        screens.install_input_parser(InputParserHandle::new(input, InputOwner::Pane(self.model_key())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::ScreenMode;
    use crate::kernel::PaneBufferOffset;
    use crate::mux::window::Panes;
    use crate::mux::window::test_support;
    use crate::mux::window::test_support::window_empty;
    use crate::runtime::{DeadlineKind, DeadlineOwner};

    mod mouse_positions {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::geometry::{Point, Size};
        use crate::kernel::mouse::MouseEvent;

        /// A pane offset from the viewport origin, with distinct right and bottom edges.
        fn pane() -> PaneFixture {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            crate::server::layout_fix::resize_pane(
                core.server_borrow(),
                fixture.pane(),
                Size {
                    width: 20,
                    height: 10,
                },
            );
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .set_position(Point {
                            x: 10,
                            y: 5,
                        });
                });
            fixture
        }

        /// Given viewport and status offsets, when translating either report, then pane coordinates keep both.
        #[test]
        fn status_viewport_offsets_previous_reports_and_pane_edges_are_preserved() {
            // Given
            let fixture = pane();
            let mut mouse = MouseEvent {
                x: 10,
                y: 6,
                last_x: 12,
                last_y: 8,
                status_at: Some(0),
                status_lines: 1,
                ..Default::default()
            };
            // When / Then
            fixture
                .core()
                .mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(pane.mouse_position(&mouse, false), Some((0, 0)));
                    assert_eq!(pane.mouse_position(&mouse, true), Some((2, 2)));
                    mouse.offset_x = 1;
                    mouse.offset_y = 2;
                    assert_eq!(pane.mouse_position(&mouse, false), Some((1, 2)));
                    mouse.x = 29;
                    assert_eq!(pane.mouse_position(&mouse, false), None);
                    mouse.x = 9;
                    assert_eq!(pane.mouse_position(&mouse, false), Some((0, 2)));
                    mouse.x = 8;
                    assert_eq!(pane.mouse_position(&mouse, false), None);
                });
        }

        /// Given each pane edge and an unsigned wrapped report, when translated, then only interior cells match.
        #[test]
        fn right_bottom_and_wrapped_coordinates_stay_outside() {
            // Given
            let fixture = pane();
            for (x, y, expected) in [
                (10, 5, Some((0, 0))),
                (29, 14, Some((19, 9))),
                (30, 5, None),
                (10, 15, None),
                (9, 5, None),
                (10, 4, None),
                (u32::MAX, 5, None),
            ] {
                let mouse = MouseEvent {
                    x,
                    y,
                    ..Default::default()
                };
                // When / Then
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(fixture.pane())
                            .unwrap();
                        assert_eq!(pane.mouse_position(&mouse, false), expected, "report ({x}, {y})");
                    });
            }
        }
    }

    #[test]
    fn floating_overlap_includes_enclosing_panes_but_not_tiled_panes() {
        let mut window = window_empty();
        let cell = window
            .layout_mut()
            .create(None);
        window
            .layout_mut()
            .set_floating(cell, true);
        let mut floating = Pane::empty();
        floating.layout_cell = Some(cell);
        floating.sx = 20;
        floating.sy = 10;
        let mut pane = Pane::empty();
        pane.xoff = 5;
        pane.yoff = 3;
        pane.sx = 8;
        pane.sy = 4;

        assert!(floating.floating_overlaps(
            &pane,
            &window,
            false,
            PaneBorderLines::PANE_LINES_NONE,
            (false, false)
        ));
        window
            .layout_mut()
            .set_floating(cell, false);
        assert!(!floating.floating_overlaps(
            &pane,
            &window,
            false,
            PaneBorderLines::PANE_LINES_SINGLE,
            (false, false)
        ));
    }

    #[test]
    fn floating_overlap_counts_border_cells_with_half_open_edges() {
        let mut window = window_empty();
        let cell = window
            .layout_mut()
            .create(None);
        window
            .layout_mut()
            .set_floating(cell, true);
        let mut floating = Pane::empty();
        floating.layout_cell = Some(cell);
        floating.sx = 2;
        floating.sy = 2;
        let mut pane = Pane::empty();
        pane.xoff = 10;
        pane.yoff = 10;
        pane.sx = 10;
        pane.sy = 10;

        for (x, y) in [(8, 11), (20, 11), (11, 8), (11, 20)] {
            floating.set_position(Point {
                x,
                y,
            });
            assert!(!floating.floating_overlaps(
                &pane,
                &window,
                false,
                PaneBorderLines::PANE_LINES_NONE,
                (false, false)
            ));
            assert!(floating.floating_overlaps(
                &pane,
                &window,
                false,
                PaneBorderLines::PANE_LINES_SINGLE,
                (false, false)
            ));
        }
        for (x, y) in [(7, 11), (21, 11), (11, 7), (11, 21), (21, 21)] {
            floating.set_position(Point {
                x,
                y,
            });
            assert!(!floating.floating_overlaps(
                &pane,
                &window,
                false,
                PaneBorderLines::PANE_LINES_SINGLE,
                (false, false)
            ));
        }
    }

    #[test]
    fn floating_overlap_counts_reserved_scrollbars_on_both_panes_and_sides() {
        let mut window = window_empty();
        let cell = window
            .layout_mut()
            .create(None);
        window
            .layout_mut()
            .set_floating(cell, true);
        let mut floating = Pane::empty();
        floating.layout_cell = Some(cell);
        floating.sx = 4;
        floating.sy = 3;
        floating
            .scrollbar_style
            .width = Some(1);
        floating
            .scrollbar_style
            .pad = Some(1);
        let mut pane = Pane::empty();
        pane.sx = 4;
        pane.sy = 3;
        pane.scrollbar_style
            .width = Some(1);
        pane.scrollbar_style
            .pad = Some(1);

        for side in [ScrollbarPosition::Left, ScrollbarPosition::Right] {
            for (floating_x, pane_x) in [(0, 5), (5, 0)] {
                floating.xoff = floating_x;
                pane.xoff = pane_x;
                window.set_scrollbar(ScrollbarMode::Off, side);
                assert!(!floating.floating_overlaps(
                    &pane,
                    &window,
                    false,
                    PaneBorderLines::PANE_LINES_NONE,
                    (false, false)
                ));
                window.set_scrollbar(ScrollbarMode::On, side);
                assert!(floating.floating_overlaps(
                    &pane,
                    &window,
                    false,
                    PaneBorderLines::PANE_LINES_NONE,
                    (false, false)
                ));
            }
        }
    }

    mod full_geometry {
        use super::{Pane, Point, Rect, Size, test_support};
        use crate::process::PaneIo;

        /// Given a pane at a negative offset without a reserved scrollbar, when measured, then its rect is exact.
        #[test]
        fn an_unreserved_scrollbar_leaves_position_and_size_unchanged() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let window = test_support::window(&core, Size::default());
            let mut pane = Pane::empty();
            let position = Point {
                x: -3,
                y: 7,
            };
            let size = Size {
                width: 12,
                height: 4,
            };
            pane.set_position(position);
            pane.queue_resize(&mut PaneIo::default(), size.width, size.height);

            // When
            let geometry = core
                .mux_borrow()
                .with_registry(|_| pane.full_geometry(&window, false, false));

            // Then
            assert_eq!(
                geometry,
                Rect {
                    origin: position,
                    size
                }
            );
        }
    }

    mod terminal_resize {
        use super::Size;
        use crate::process::PaneIo;
        use crate::runtime::test_support::pending_endpoint;

        /// Given a PTY pane, when resized, then the kernel observes the same low-16-bit dimensions.
        #[test]
        fn pty_resize_keeps_dimension_truncation() {
            // Given
            let pty = crate::platform::pty::open_pty(None, None).unwrap();
            let (master, slave) = pty.into_parts();
            let mut io = PaneIo::default();
            io.install_endpoint(*pending_endpoint(master, true, true));
            // When
            io.send_resize(
                0,
                Size {
                    width: 65536 + 83,
                    height: 65536 + 27,
                },
                Size {
                    width: 8,
                    height: 16,
                },
            );
            // Then
            let mut command = std::process::Command::new("/usr/bin/timeout");
            command
                .args(["2", "/bin/stty", "size"])
                .stdin(std::process::Stdio::from(slave));
            let output = command
                .output()
                .unwrap();
            assert!(
                output
                    .status
                    .success(),
                "stty failed: {output:?}"
            );
            assert_eq!(output.stdout, b"27 83\n");
        }
    }

    mod zoom {
        use super::*;

        mod saved_layout {
            use super::*;

            /// Given a pane without a layout cell, when zoom state is restored, then only the zoom flag is cleared.
            #[test]
            fn an_empty_snapshot_preserves_unrelated_flags() {
                // Given
                let mut pane = Pane::empty();
                pane.insert_flags(PaneFlags::ZOOMED | PaneFlags::INPUTOFF | PaneFlags::CHANGED);

                // When
                pane.save_layout_cell();
                pane.restore_layout_cell();

                // Then
                assert_eq!(pane.layout_cell(), None, "an empty pane has no live cell");
                assert_eq!(pane.saved_layout_cell(), None, "the snapshot is consumed");
                assert_eq!(pane.flags(), PaneFlags::INPUTOFF | PaneFlags::CHANGED);
            }

            /// Given a pane with a layout cell, when zoomed then unzoomed, then its cell and other flags survive.
            #[test]
            fn a_zoom_round_trip_restores_the_cell_and_preserves_other_flags() {
                // Given
                let mut layout = LayoutTree::default();
                let cell = layout.create(None);
                let mut pane = Pane::empty();
                pane.set_layout_cell(Some(cell));
                pane.insert_flags(PaneFlags::ZOOMED | PaneFlags::INPUTOFF);

                // When
                pane.save_layout_cell();
                assert_eq!(pane.layout_cell(), None);
                assert_eq!(pane.saved_layout_cell(), Some(cell));
                pane.restore_layout_cell();

                // Then
                assert_eq!(pane.layout_cell(), Some(cell));
                assert_eq!(pane.saved_layout_cell(), None);
                assert_eq!(pane.flags(), PaneFlags::INPUTOFF);
            }
        }

        #[test]
        fn pane_zoom_layout_is_saved_and_restored_without_losing_other_flags() {
            let mut layout = LayoutTree::default();
            let cell = layout.create(None);
            let mut pane = Pane::empty();
            pane.set_layout_cell(Some(cell));
            pane.insert_flags(PaneFlags::ZOOMED | PaneFlags::FLOATOVERZOOM);
            pane.save_layout_cell();
            assert_eq!(pane.layout_cell(), None);
            assert_eq!(pane.saved_layout_cell(), Some(cell));
            pane.restore_layout_cell();
            assert_eq!(pane.layout_cell(), Some(cell));
            assert_eq!(pane.saved_layout_cell(), None);
            assert!(
                !pane
                    .flags()
                    .contains(PaneFlags::ZOOMED)
            );
            assert!(
                pane.flags()
                    .contains(PaneFlags::FLOATOVERZOOM)
            );
        }
    }

    mod search {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;

        /// Given visible text, when searched, then glob and regex matching keep line numbers and C-string bounds.
        #[test]
        fn matching_keeps_case_trimming_and_invalid_regex_behavior() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"alpha \r\nBeta42\t\r\nomega");
            let cases: [(&[u8], bool, bool, u32); 7] = [
                (b"alpha", false, false, 1),
                (b"alpha\0missing", false, false, 1),
                (b"beta*", false, false, 0),
                (b"beta*", false, true, 2),
                (b"^Beta[0-9]+$", true, false, 2),
                (b"^beta[0-9]+$", true, true, 2),
                (b"[", true, false, 0),
            ];

            // When / Then
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    for (term, regex, ignore_case, expected) in cases {
                        assert_eq!(
                            Pane::search_visible_line(pane.base(), term, regex, ignore_case),
                            expected,
                            "{term:?}"
                        );
                    }
                });
        }

        /// Given a mode above the base screen, when searched, then the base screen still supplies matches.
        #[test]
        fn mode_screens_do_not_replace_the_search_source() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"base text");
            test_support::install_mode_screen(fixture.core(), fixture.pane(), Screen::default());

            // When / Then
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert_eq!(Pane::search_visible_line(pane.base(), b"base", false, false), 1);
                });
        }
    }

    mod exit_record {
        use super::*;

        /// Given a live pane, when wait status arrives, then its raw status and both exit bits commit together.
        #[test]
        fn raw_wait_status_sets_exit_bits_without_drawing_or_marking_death() {
            for status in [0, 7 << 8, 15] {
                // Given
                let mut pane = Pane::empty();
                let mut process = PaneProcess::default();
                pane.flags = PaneFlags::ACTIVITY;

                // When
                pane.record_exit_status(&mut process, status);

                // Then
                assert_eq!(process.exit_status(), status, "wait status was decoded instead of stored");
                assert_eq!(pane.flags(), PaneFlags::ACTIVITY | PaneFlags::STATUSREADY | PaneFlags::EXITED);
                assert_eq!(process.dead_time(), None, "exit status arrival marked remain-on-exit death");
            }
        }
    }

    mod death_record {
        use super::*;

        /// Given an exited pane, when remain-on-exit keeps it, then only STATUSDRAWN and death time change.
        #[test]
        fn marking_death_preserves_the_raw_exit_status_and_other_flags() {
            // Given
            let mut pane = Pane::empty();
            let retained = PaneFlags::STATUSREADY | PaneFlags::EXITED | PaneFlags::ACTIVITY;
            pane.flags = retained;
            let mut process = PaneProcess::default();
            process.record_exit_status(9);
            process.mark_dead(10);

            // When
            pane.mark_dead(&mut process, 30);

            // Then
            assert_eq!(pane.flags(), retained | PaneFlags::STATUSDRAWN);
            assert_eq!(process.dead_time(), Some(30));
            assert_eq!(process.exit_status(), 9, "marking death rewrote the raw exit status");
        }
    }

    mod layout_snapshot {
        use super::*;
        use crate::kernel::slots::GenerationalKey;

        /// Given a pane layout, when zoom saves and restores it, then the original cell returns and zoom clears.
        #[test]
        fn restoring_consumes_the_saved_cell_and_preserves_unrelated_flags() {
            // Given
            let original = LayoutNodeKey::from_parts(1, 1).unwrap();
            let zoomed = LayoutNodeKey::from_parts(2, 1).unwrap();
            let mut pane = Pane::empty();
            pane.layout_cell = Some(original);
            pane.flags = PaneFlags::ZOOMED | PaneFlags::FLOATOVERZOOM;

            // When
            pane.save_layout_cell();

            // Then
            assert_eq!(pane.layout_cell(), None);
            assert_eq!(pane.saved_layout_cell(), Some(original));
            assert_eq!(pane.flags(), PaneFlags::ZOOMED | PaneFlags::FLOATOVERZOOM);

            // When
            pane.set_layout_cell(Some(zoomed));
            pane.restore_layout_cell();

            // Then
            assert_eq!(pane.layout_cell(), Some(original));
            assert_eq!(pane.saved_layout_cell(), None);
            assert_eq!(pane.flags(), PaneFlags::FLOATOVERZOOM);
        }

        /// Given no current cell and an old snapshot, when saved and restored, then absence replaces the snapshot.
        #[test]
        fn absent_current_layout_replaces_a_previous_snapshot() {
            // Given
            let mut pane = Pane::empty();
            pane.saved_layout_cell = LayoutNodeKey::from_parts(1, 1);

            // When
            pane.save_layout_cell();
            pane.restore_layout_cell();

            // Then
            assert_eq!(pane.layout_cell(), None);
            assert_eq!(pane.saved_layout_cell(), None);
        }
    }

    mod output_record {
        use super::*;

        /// Given previous output, when a read and its parse are recorded, then each parse increments generation once.
        #[test]
        fn each_batch_records_its_time_even_when_the_clock_moves_backwards() {
            // Given
            let mut pane = Pane::empty();
            let mut io = PaneIo::default();
            for _ in 0..3 {
                io.bump_output_generation();
            }
            io.record_output_time(20);
            pane.flags = PaneFlags::CHANGED;

            for (now, generation) in [(25, 4), (25, 5), (10, 6)] {
                // When
                io.record_output_time(now);
                io.bump_output_generation();

                // Then
                assert_eq!(io.last_output_time(), now);
                assert_eq!(io.output_generation(), generation);
                assert_eq!(pane.flags(), PaneFlags::CHANGED, "output accounting changed flags");
            }
        }
    }

    mod appearance {
        use super::*;
        use crate::kernel::slots::GenerationalKey;

        /// Given identical style caches, when only active dimming changes, then the pane needs redraw.
        #[test]
        fn active_style_redraw_is_required_only_when_cached_appearance_differs() {
            // Given
            let pane = Pane::empty();
            // When / Then
            let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
            let mut screens = PaneScreens::new(settings);
            pane.redraw_active_style(&mut screens, [(Cell::ZEROED, 0); 2]);
            assert!(
                !screens
                    .flags()
                    .contains(ScreenFlags::REDRAW)
            );
            pane.redraw_active_style(&mut screens, [(Cell::ZEROED, 0), (Cell::ZEROED, 1)]);
            assert!(
                screens
                    .flags()
                    .contains(ScreenFlags::REDRAW)
            );
        }

        /// Given all pane flags, when rendered or zoomed, then order and current-layout visibility stay fixed.
        #[test]
        fn printable_pane_flags_keep_order_and_zoom_visibility_uses_current_layout() {
            // Given
            let key = PaneKey::from_parts(1, 1).unwrap();
            let mut pane = Pane::empty();
            pane.key = Some(key);
            pane.flags
                .insert(PaneFlags::ZOOMED | PaneFlags::FLOATOVERZOOM);
            let mut window = window_empty();
            window.set_active_key(Some(key));
            window.begin_modal(key);
            window
                .last_panes_mut()
                .push(key);
            let cell = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .set_floating(cell, true);
            pane.layout_cell = Some(cell);
            // When / Then
            assert_eq!(
                pane.printable_flags(&window)
                    .as_slice(),
                b"*-ZFAO"
            );
            window.set_zoomed(true);
            assert!(pane.is_visible(&window));
            pane.layout_cell = None;
            assert!(!pane.is_visible(&window));
        }
    }

    mod theme {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::server::pane_presentation::PanePresentation;

        /// Given a cursor-dependent background, when theme updates are enabled, then the saved theme is live.
        #[test]
        fn theme_updates_follow_live_style() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let style = b"bg=#{?#{==:#{cursor_x},1},white,black}";

            for (input, expected) in
                [(b"".as_slice(), ClientTheme::THEME_DARK), (b"A".as_slice(), ClientTheme::THEME_LIGHT)]
            {
                // When
                fixture.parse(input);
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(fixture.pane())
                            .unwrap();
                        pane.options_mut()
                            .set_string(b"window-style", style, false);
                        core.mux_borrow()
                            .screens()
                            .mark_style_changed(pane.model_key(), false);
                    });
                fixture.parse(b"\x1b[?2031h");

                // Then
                assert_eq!(
                    fixture
                        .core()
                        .ui_borrow()
                        .with_pane_ui(fixture.pane(), |ui| ui.last_theme()),
                    Some(expected)
                );
            }
        }

        /// Theme queries commit presentation before clearing the pending flag and emitting the exact reply.
        #[test]
        fn theme_query_records_state_clears_pending_and_preserves_reply_bytes() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            for (style, theme, reply) in [
                (b"bg=white".as_slice(), ClientTheme::THEME_LIGHT, b"\x1b[?997;2n".as_slice()),
                (b"bg=black".as_slice(), ClientTheme::THEME_DARK, b"\x1b[?997;1n".as_slice()),
            ] {
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", style, false);
                    mux.screens()
                        .mark_style_changed(pane.model_key(), true);
                });
                fixture.parse(b"\x1b[?996n");
                assert_eq!(fixture.replies(), reply);
                assert_eq!(
                    core.ui_borrow()
                        .with_pane_ui(fixture.pane(), |ui| ui.last_theme()),
                    Some(theme)
                );
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        !mux.screens()
                            .flags(pane.model_key())
                            .contains(ScreenFlags::THEMECHANGED)
                    );
                });
            }
        }

        /// Given a pending theme change, when the theme is unchanged, then only a later change commits it.
        #[test]
        fn unchanged_theme_preserves_pending_change_and_changed_theme_commits_it() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let key = fixture.pane();
            let (endpoint, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            core.ui_borrow()
                .with_pane_ui_mut(key, |ui| ui.set_last_theme(ClientTheme::THEME_LIGHT));
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                processes
                    .get_mut(key)
                    .unwrap()
                    .io_mut()
                    .install_endpoint(NativeEndpoint::create(
                        endpoint.into(),
                        ModelLink::Pane(pane.id()),
                        true,
                        true,
                    ));
                mux.screens()
                    .with_pane_mut(key, |screens| {
                        screens
                            .base_mut()
                            .set_mode(ScreenMode::THEME_UPDATES)
                    })
                    .unwrap();
                pane.options_mut()
                    .set_string(b"window-style", b"bg=white", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), true);
            });
            // When / Then
            PanePresentation::new(core.server_borrow()).send_theme_update(key);
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(ScreenFlags::THEMECHANGED)
                );
                assert_eq!(
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .pending_write_bytes(),
                    0
                );
                pane.options_mut()
                    .set_string(b"window-style", b"bg=black", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), false);
            });
            PanePresentation::new(core.server_borrow()).send_theme_update(key);
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(key, |ui| ui.last_theme()),
                Some(ClientTheme::THEME_DARK)
            );
            mux.with_registry_and_pane_process(|registry, processes| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    !mux.screens()
                        .flags(pane.model_key())
                        .contains(ScreenFlags::THEMECHANGED)
                );
                assert_eq!(
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .pending_write_bytes(),
                    b"\x1b[?997;1n".len()
                );
            });
        }
    }

    mod scrollbar {
        use super::*;

        mod visibility {
            use super::*;

            /// Given reserved and auto-hidden scrollbar policies, when queried through borrowed panes,
            /// then reservation, overlay eligibility and current visibility remain distinct.
            #[test]
            fn borrowed_queries_preserve_scrollbar_policies() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut window = window_empty();
                let pane = Pane::empty();
                let cases = [
                    (ScrollbarMode::On, 0, (1, 0, 1, 0)),
                    (ScrollbarMode::AutoHide, 0, (0, 1, 0, 0)),
                    (ScrollbarMode::AutoHide, 1, (0, 1, 1, 1)),
                    (ScrollbarMode::Modal, 1, (0, 0, 0, 0)),
                ];

                for (policy, visible, expected) in cases {
                    window.set_scrollbar(
                        policy,
                        window
                            .scrollbar()
                            .1,
                    );
                    // When
                    let actual = core
                        .mux_borrow()
                        .with_registry(|_| {
                            let modes = PaneScrollbarModes::default();
                            let overlay = pane.scrollbar_overlay(&window, modes, false);
                            let visible = pane.scrollbar_visible(&window, modes, visible != 0, false);
                            (
                                pane.reserves_scrollbar(&window, modes.active_hides, false) as i32,
                                overlay as i32,
                                visible as i32,
                                (overlay && visible) as i32,
                            )
                        });
                    // Then
                    assert_eq!(actual, expected, "policy={policy:?}, visible={visible}");
                }
            }
        }

        /// Given a visible hovered scrollbar with a timer, when it expires, then visibility and hover are cleared.
        #[test]
        fn expiry_clears_visibility_hover_and_timer() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let key = test_support::pane(&core, Size::default());
            Panes::new(mux).set_scrollbar_visible(key, true);
            Panes::new(mux).set_scrollbar_hover(key, true);
            let order = mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .scrollbar_deadline_order()
                    .unwrap()
            });
            let now = tokio::time::Instant::now();
            mux.deadlines()
                .arm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar, order, now);
            let due = core
                .pop_due(now, core.deadline_revision_cutoff())
                .unwrap();

            // When
            let mut fx = crate::mux::MuxEffects::new();
            Panes::new(mux).handle_scrollbar_due(key, due, &mut fx);
            crate::server::mux_effects::flush(core.server_borrow(), &mut fx);

            // Then
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar)
            );
            let facts = mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .scrollbar_facts()
            });
            assert!(!facts.visible, "expired visibility");
            assert!(!facts.hovered, "expired hover");
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(ScreenFlags::REDRAW),
                    "visibility invalidates pane"
                );
            });
        }

        /// Visibility transitions clear hover only on hide, including a repeated hide.
        #[test]
        fn scrollbar_visibility_and_hover_round_trip() {
            let mut pane = Pane::empty();
            assert_eq!(pane.scrollbar_facts(), ScrollbarFacts::default());
            assert_eq!(pane.scrollbar_deadline_order(), None);
            pane.set_scrollbar_hover(true);
            assert!(pane.set_scrollbar_visible(true));
            assert!(!pane.set_scrollbar_visible(true));
            assert_eq!(
                pane.scrollbar_facts(),
                ScrollbarFacts {
                    visible: true,
                    hovered: true
                }
            );
            assert!(pane.set_scrollbar_visible(false));
            assert_eq!(pane.scrollbar_facts(), ScrollbarFacts::default());
            pane.set_scrollbar_hover(true);
            assert!(!pane.set_scrollbar_visible(false));
            assert!(
                !pane
                    .scrollbar_facts()
                    .hovered
            );
        }

        /// Given scrollbar policies, when visibility changes, then reservation, overlay and hover stay distinct.
        #[test]
        fn scrollbar_policy_distinguishes_reserved_and_autohide_visibility() {
            // Given
            let modes = PaneScrollbarModes::default();
            let mut window = window_empty();
            let pane = Pane::empty();
            // When / Then
            window.set_scrollbar(
                ScrollbarMode::On,
                window
                    .scrollbar()
                    .1,
            );
            assert!(pane.reserves_scrollbar(&window, modes.active_hides, false));
            assert!(pane.scrollbar_visible(&window, modes, false, false));
            assert!(!pane.scrollbar_overlay(&window, modes, false));
            window.set_scrollbar(
                ScrollbarMode::AutoHide,
                window
                    .scrollbar()
                    .1,
            );
            assert!(!pane.reserves_scrollbar(&window, modes.active_hides, false));
            assert!(pane.scrollbar_overlay(&window, modes, false));
            assert!(!pane.scrollbar_visible(&window, modes, false, false));
            assert!(pane.scrollbar_visible(&window, modes, true, false));
            window.set_scrollbar(
                ScrollbarMode::Modal,
                window
                    .scrollbar()
                    .1,
            );
            assert!(!pane.shows_scrollbar(&window, modes, false));
        }
    }

    mod lifetime {
        use super::*;
        use crate::command::test_support::completed_item;

        /// Given an exited pane, when a waiter or editor lacks its status, then destruction waits.
        #[test]
        fn status_waiters_block_destruction_until_status_is_ready() {
            // Given
            let mut pane = Pane::empty();
            pane.flags
                .insert(PaneFlags::EXITED);
            let mut process = PaneProcess::default();
            process.set_wait_item(Some(completed_item()));

            // When / Then
            assert!(
                !pane.is_destroy_ready(&PaneIo::default(), process.wait_item(), process.editor_pending()),
                "waiter must retain the pane until status arrives"
            );
            pane.flags
                .insert(PaneFlags::STATUSREADY);
            assert!(
                pane.is_destroy_ready(&PaneIo::default(), process.wait_item(), process.editor_pending()),
                "status-ready waiter must not block destruction"
            );
        }

        /// A pending editor blocks an exited pane even without a wait item, until raw status is ready.
        #[test]
        fn pending_editor_blocks_destruction_until_status_is_ready() {
            let mut pane = Pane::empty();
            pane.flags
                .insert(PaneFlags::EXITED);
            assert!(pane.is_destroy_ready(&PaneIo::default(), None, false));
            assert!(!pane.is_destroy_ready(&PaneIo::default(), None, true));
            pane.flags
                .insert(PaneFlags::STATUSREADY);
            assert!(pane.is_destroy_ready(&PaneIo::default(), None, true));
        }
    }

    mod buffers {
        use super::*;

        /// Given a pane without endpoints, when its consumers read or write, then queues stay empty.
        #[test]
        fn absent_endpoints_have_empty_queues() {
            // Given
            let mut pane = PaneIo::default();

            // When
            pane.write(b"\xff\0output");
            pane.drain_input(usize::MAX);
            pane.set_read_enabled(false);

            // Then
            assert_eq!(pane.input_len(), 0, "absent PTY must not buffer input");
            assert_eq!(pane.pipe_queue(), 0, "absent pipe must not buffer output");
            assert!(
                pane.endpoint()
                    .is_none()
            );
            assert!(
                pane.pipe_endpoint()
                    .is_none()
            );
            assert!(
                pane.descriptor()
                    .is_none()
            );
            assert!(
                pane.pipe_descriptor()
                    .is_none()
            );
            assert!(
                pane.new_data(PaneBufferOffset::new(0))
                    .is_empty()
            );
        }
    }

    /// The notification transition is exactly the queued transition, and the model commits its new size.
    #[test]
    fn queue_resize_commits_dimensions_and_returns_the_io_transition() {
        let mut pane = Pane::empty();
        let mut io = PaneIo::default();
        pane.queue_resize(&mut io, 80, 24);
        io.clear_pending_resizes();
        let resize = pane.queue_resize(&mut io, 90, 30);
        assert_eq!(resize.old_size(), (80, 24));
        assert_eq!(resize.size(), (90, 30));
        assert_eq!(
            pane.size(),
            Size {
                width: 90,
                height: 30
            }
        );
        assert_eq!(
            io.pending_resizes()
                .copied()
                .collect::<Vec<_>>(),
            [resize]
        );
    }
}
