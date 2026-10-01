#![allow(unsafe_code)]

use super::theme::ColourComponent;
use super::*;
use crate::app::server_client::ClientFlags;
use crate::mux::model::ModelRegistry;

#[repr(C)]
pub struct Pane {
    pub id: PaneId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<PaneKey>,
    pub(super) pending_lifecycle: Option<crate::platform::opaque::OpaqueBox<PanePendingLifecycle>>,
    pub active_point: u32,
    pub(crate) window: Option<WindowKey>,
    pub options: Box<OptionStore>,
    pub layout_cell: Option<LayoutNodeKey>,
    pub saved_layout_cell: Option<LayoutNodeKey>,
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
    pub flags: PaneFlags,
    pub sync_dirty: Vec<bool>,
    pub sb_slider_y: u32,
    pub sb_slider_h: u32,
    pub sb_auto_visible: i32,
    pub sb_auto_hover: i32,
    scrollbar_deadline_order: Option<DeadlineDispatchOrder>,
    pub argv: Vec<BString>,
    pub shell: Option<BString>,
    pub cwd: Option<BString>,
    pub pid: i32,
    pub tty: BString,
    pub status: i32,
    pub dead_time: Option<i64>,
    pub(crate) wait_item: Option<QueueItemId>,
    pub editor: Option<Box<SpawnEditorState>>,
    pub output_generation: u64,
    pub last_output_time: i64,
    pub last_prompt_time: i64,
    pub cmd_start_time: i64,
    pub cmd_end_time: i64,
    pub cmd_status: i32,
    pub(crate) endpoint: Option<NativeEndpoint>,
    pub offset: PaneBufferOffset,
    pub base_offset: usize,
    resizes: PaneResizes,
    pub(crate) resize_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) sync_deadline_order: Option<DeadlineDispatchOrder>,
    pub ictx: Option<Box<InputParser>>,
    pub cached_gc: Cell,
    pub cached_active_gc: Cell,
    pub cached_dim: u32,
    pub cached_active_dim: u32,
    pub palette: ColourPalette,
    pub last_theme: ClientTheme,
    pub border_status_line: StyleLine,
    pub pipe_pid: Option<nix::unistd::Pid>,
    pub(crate) pipe_endpoint: Option<NativeEndpoint>,
    pub pipe_offset: PaneBufferOffset,
    pub base: Screen,
    pub status_screen: Screen,
    pub(super) mode_order: Vec<ModeId>,
    pub(super) mode_entries: BTreeMap<ModeId, Box<WindowModeEntry>>,
    pub searchstr: Option<BString>,
    pub searchregex: i32,
    pub prompt: Option<Box<Prompt>>,
    pub(super) prompt_data: Option<Rc<PanePrompt>>,
    pub prompt_cx: u32,
    pub border_gc_set: i32,
    pub border_gc: Cell,
    pub active_border_gc_set: i32,
    pub active_border_gc: Cell,
    /// Colours a control client reported for this pane (`refresh-client -r`).
    pub control_bg: Option<Colour>,
    pub control_fg: Option<Colour>,
    pub scrollbar_style: Style,
}

impl Pane {
    pub(super) fn new(core: &CoreState, window: WindowKey, width: u32, height: u32) -> Self {
        let mut pane = Self::empty();
        pane.model = Some(core.handle());
        pane.window = Some(window);
        pane.resize_deadline_order = Some(allocate_owner_deadline_order(core));
        pane.sync_deadline_order = Some(allocate_owner_deadline_order(core));
        pane.scrollbar_deadline_order = Some(allocate_owner_deadline_order(core));
        pane.flags = PaneFlags::STYLECHANGED;
        pane.cmd_status = -1;
        pane.sx = width;
        pane.sy = height;
        pane
    }

    pub(super) fn scrollbar_deadline_order(&self) -> DeadlineDispatchOrder {
        self.scrollbar_deadline_order
            .expect("registered pane has no scrollbar deadline order")
    }

    pub(crate) fn empty() -> Self {
        Self {
            id: PaneId::new(0),
            model: None,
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
            sync_dirty: Vec::new(),
            sb_slider_y: 0,
            sb_slider_h: 0,
            sb_auto_visible: 0,
            sb_auto_hover: 0,
            scrollbar_deadline_order: None,
            argv: Vec::new(),
            shell: None,
            cwd: None,
            pid: 0,
            tty: BString::default(),
            status: 0,
            dead_time: None,
            wait_item: None,
            editor: None,
            output_generation: 0,
            last_output_time: 0,
            last_prompt_time: 0,
            cmd_start_time: 0,
            cmd_end_time: 0,
            cmd_status: 0,
            endpoint: None,
            offset: PaneBufferOffset {
                used: 0,
            },
            base_offset: 0,
            resizes: PaneResizes::default(),
            resize_deadline_order: None,
            sync_deadline_order: None,
            ictx: None,
            cached_gc: Cell::ZEROED,
            cached_active_gc: Cell::ZEROED,
            cached_dim: 0,
            cached_active_dim: 0,
            palette: ColourPalette::default(),
            last_theme: ClientTheme::THEME_UNKNOWN,
            border_status_line: StyleLine::default(),
            pipe_pid: None,
            pipe_endpoint: None,
            pipe_offset: PaneBufferOffset {
                used: 0,
            },
            base: Screen::default(),
            status_screen: Screen::default(),
            mode_order: Vec::new(),
            mode_entries: BTreeMap::new(),
            searchstr: None,
            searchregex: 0,
            prompt: None,
            prompt_data: None,
            prompt_cx: 0,
            border_gc_set: 0,
            border_gc: Cell::ZEROED,
            active_border_gc_set: 0,
            active_border_gc: Cell::ZEROED,
            control_bg: None,
            control_fg: None,
            scrollbar_style: Style::default(),
        }
    }

    pub(crate) fn base(&self) -> &Screen {
        &self.base
    }

    pub(crate) fn base_mut(&mut self) -> &mut Screen {
        &mut self.base
    }

    pub(crate) fn has_mode_screen(&self) -> bool {
        self.visible_mode()
            .is_some()
    }

    /// Reads the visible screen while retaining its pane or mode-state borrow.
    /// The callback must not re-enter the registry, options, modes, formatting or I/O.
    pub(crate) fn with_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        match self.visible_mode() {
            Some(mode) => mode.with_screen(read),
            None => read(&self.base),
        }
    }

    /// Writes the visible screen under the same non-reentrant callback contract as `with_screen`.
    pub(crate) fn with_screen_mut<R>(&mut self, write: impl FnOnce(&mut Screen) -> R) -> R {
        match self.visible_mode() {
            Some(mode) => mode.with_screen_mut(write),
            None => write(&mut self.base),
        }
    }

    /// Pointer bridge for callers not yet using the lending screen accessors.
    pub fn screen(&self) -> *mut Screen {
        match self.visible_mode() {
            Some(mode) => mode.with_screen_mut(ptr::from_mut),
            None => ptr::from_ref(&self.base).cast_mut(),
        }
    }

    fn visible_mode(&self) -> Option<&ModeState> {
        for id in &self.mode_order {
            let entry = self.mode_entry(*id);
            if entry.initialized {
                return Some(
                    entry
                        .state
                        .as_ref()
                        .expect("initialized mode state is absent"),
                );
            }
        }
        None
    }

    #[inline]
    pub(crate) fn layout_cell(&self) -> Option<LayoutNodeKey> {
        self.layout_cell
    }

    #[inline]
    pub(crate) fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    #[inline]
    pub(crate) fn saved_layout_cell(&self) -> Option<LayoutNodeKey> {
        self.saved_layout_cell
    }

    #[inline]
    pub(crate) fn set_saved_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.saved_layout_cell = cell;
    }

    /// Returns the stored parent-window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window
    }

    /// Resolve the pane's parent through its retained window storage.
    #[inline]
    pub fn window(&self) -> *mut Window {
        let Some(key) = self.window_key() else {
            return ptr::null_mut();
        };
        let model = self.model();
        // SAFETY: a registered pane's handle names the live core for this lookup.
        unsafe {
            model
                .state()
                .with_registry(|registry| match registry.window_storage(key) {
                    Some(window) => ptr::from_ref(window).cast_mut(),
                    None => ptr::null_mut(),
                })
        }
    }

    /// Updates the pane's parent window during creation or movement.
    #[inline]
    pub fn set_window(&mut self, window: &Window) {
        self.window = Some(
            window
                .key
                .expect("parent window must be registered"),
        );
    }

    /// Internal identity of a registered pane, distinct from its public pane number.
    #[inline]
    pub(crate) fn model_key(&self) -> PaneKey {
        self.key
            .expect("registered pane must have a key")
    }

    /// The role handle of this registered pane.
    pub(crate) fn model(&self) -> ModelHandle {
        self.model
            .expect("registered pane has no model owner")
    }

    #[inline]
    pub(crate) fn current_mode_id(&self) -> Option<ModeId> {
        self.mode_order
            .first()
            .copied()
    }

    /// How many modes are stacked on this pane.
    pub(crate) fn mode_count(&self) -> usize {
        self.mode_order
            .len()
    }

    /// The descriptor of the active mode, which identifies its kind.
    pub(crate) fn current_mode_descriptor(&self) -> Option<&'static WindowModeDescriptor> {
        let id = self.current_mode_id()?;
        Some(self.mode_entries[&id].mode)
    }

    pub(crate) fn mode_id(&self, instance: ModeInstance) -> Option<ModeId> {
        self.mode_order
            .iter()
            .copied()
            .find(|id| id.instance == instance)
    }

    pub(super) fn mode_entry(&self, id: ModeId) -> &WindowModeEntry {
        &self.mode_entries[&id]
    }

    pub(super) fn insert_mode_entry(&mut self, index: usize, entry: Box<WindowModeEntry>) -> ModeId {
        let id = entry.id();
        let _ = self
            .mode_entries
            .insert(id, entry);
        self.mode_order
            .insert(index, id);
        id
    }

    pub(super) fn move_mode_to_front(&mut self, index: usize) -> ModeId {
        self.mode_order[..=index].rotate_right(1);
        self.mode_order[0]
    }

    pub(super) fn remove_mode_from_stack(&mut self, index: usize) -> ModeId {
        self.mode_order
            .remove(index)
    }

    pub(super) fn take_mode_entry(&mut self, id: ModeId) -> Box<WindowModeEntry> {
        self.mode_entries
            .remove(&id)
            .expect("registered mode entry disappeared")
    }

    /// Borrows the parser owned by this pane without resolving the pane again.
    pub(crate) fn parser_mut(&mut self) -> Option<&mut InputParser> {
        self.ictx
            .as_deref_mut()
    }

    pub(super) fn queue_resize(&mut self, width: u32, height: u32) -> PaneResize {
        let resize = PaneResize::new(width, height, self.sx, self.sy);
        self.resizes
            .push(resize);
        self.sx = width;
        self.sy = height;
        resize
    }

    /// Whether this pane has a size transition waiting for the PTY.
    #[inline]
    pub(crate) fn has_pending_resizes(&self) -> bool {
        !self
            .resizes
            .is_empty()
    }

    /// Iterates over pending PTY size transitions in arrival order.
    #[inline]
    pub(crate) fn pending_resizes(&self) -> impl Iterator<Item = &PaneResize> {
        self.resizes
            .iter()
    }

    /// Discards all pending PTY size transitions.
    #[inline]
    pub(crate) fn clear_pending_resizes(&mut self) {
        self.resizes
            .clear();
    }

    /// Returns the next PTY size and whether the final resize needs a follow-up check after 10 ms.
    pub(crate) fn take_pending_resize(&mut self) -> Option<(PaneResize, bool)> {
        self.resizes
            .take_next()
    }
}

impl Pane {
    pub(super) fn is_destroy_ready(&self) -> bool {
        crate::runtime::probe::observe_pipe_queue(
            self.id
                .get(),
            "destroy_ready",
            || {
                self.pipe_descriptor()?;
                Some(self.pipe_queue())
            },
        );
        if self
            .pipe_descriptor()
            .is_some()
            && self.pipe_queue() != 0
        {
            return false;
        }
        if self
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
        if self
            .wait_item
            .is_some()
            && !self
                .flags
                .contains(PaneFlags::STATUSREADY)
        {
            return false;
        }
        if self
            .editor
            .is_some()
            && !self
                .flags
                .contains(PaneFlags::STATUSREADY)
        {
            return false;
        }
        true
    }

    pub(crate) fn has_exited(&self) -> bool {
        self.flags
            .contains(PaneFlags::EXITED)
            || self
                .endpoint()
                .is_none_or(|endpoint| {
                    endpoint
                        .descriptor()
                        .is_none()
                })
    }

    pub(crate) fn is_floating(&self, layout: &LayoutTree) -> bool {
        match self.layout_cell() {
            Some(cell) => layout.is_floating(cell),
            None => false,
        }
    }

    pub(crate) fn is_visible(&self, window: &Window) -> bool {
        window.flags & WINDOW_ZOOMED == 0
            || self
                .layout_cell()
                .is_some()
    }

    pub(super) fn palette(&self, colour: Colour) -> Option<Colour> {
        self.palette
            .get(colour)
    }

    pub(crate) fn printable_flags(&self, window: &Window) -> BString {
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
        if self.is_floating(&window.layout) {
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

    pub(crate) fn status_range(&self, column: u32, row: u32, status: PaneStatus) -> Option<StyleRange> {
        let status_row = match status {
            PaneStatus::Off => return None,
            PaneStatus::Top => (self.yoff - 1) as u32,
            PaneStatus::Bottom => (self.yoff + self.sy as i32) as u32,
        };
        if status_row != row {
            return None;
        }
        let column = column
            .wrapping_sub(self.xoff as u32)
            .wrapping_sub(2);
        self.border_status_line
            .ranges
            .get_range(column)
            .copied()
    }

    pub(super) fn should_focus(&self, registry: &ModelRegistry) -> bool {
        let window_key = self
            .window_key()
            .expect("pane has no window");
        let window = registry
            .window_storage(window_key)
            .expect("pane window disappeared");
        if window.active_key() != Some(self.model_key())
            || window
                .menu
                .is_some()
        {
            return false;
        }
        for key in registry.client_keys() {
            let client = registry
                .client(key)
                .expect("active client disappeared");
            let Some(session) = registry.client_session(key) else {
                continue;
            };
            let current = session
                .current_key()
                .and_then(|key| registry.winlink(key));
            if session.attached != 0
                && client
                    .flags
                    .contains(ClientFlags::FOCUSED)
                && current.is_some_and(|link| link.window_key() == Some(window_key))
                && !client.has_overlay()
            {
                return true;
            }
        }
        false
    }

    pub(super) fn redraw_active_style(&mut self) {
        if !self
            .cached_gc
            .looks_like(&self.cached_active_gc)
            || self.cached_dim != self.cached_active_dim
            || self.palette(
                self.cached_gc
                    .foreground,
            ) != self.palette(
                self.cached_active_gc
                    .foreground,
            )
            || self.palette(
                self.cached_gc
                    .background,
            ) != self.palette(
                self.cached_active_gc
                    .background,
            )
        {
            self.flags
                .insert(PaneFlags::REDRAW);
        }
    }

    fn attached_clients<'a>(&self, registry: &'a ModelRegistry) -> impl Iterator<Item = &'a Client> {
        let window = self
            .window_key()
            .expect("pane has no window");
        registry
            .client_keys()
            .into_iter()
            .filter_map(move |key| {
                let client = registry
                    .client(key)
                    .expect("active client disappeared");
                let session = registry.client_session(key)?;
                if client
                    .flags
                    .intersects(ClientFlags::UNATTACHED)
                    || !registry
                        .session_records()
                        .has_window(
                            session
                                .key
                                .expect("registered session has no key"),
                            window,
                        )
                {
                    return None;
                }
                Some(client)
            })
    }

    pub(super) fn control_colour(&self, registry: &ModelRegistry, component: ColourComponent) -> Option<Colour> {
        let colour = match component {
            ColourComponent::Foreground => self.control_fg?,
            ColourComponent::Background => self.control_bg?,
        };
        let has_control_client = registry
            .client_keys()
            .into_iter()
            .any(|key| {
                registry
                    .client(key)
                    .expect("active client disappeared")
                    .flags
                    .contains(ClientFlags::CONTROL)
            });
        has_control_client.then_some(colour)
    }

    pub(super) fn client_colour(&self, registry: &ModelRegistry, component: ColourComponent) -> Option<Colour> {
        for client in self.attached_clients(registry) {
            let colour = match component {
                ColourComponent::Foreground => {
                    client
                        .tty
                        .fg
                }
                ColourComponent::Background => {
                    client
                        .tty
                        .bg
                }
            };
            if colour.is_some() {
                return colour;
            }
        }
        None
    }

    pub(super) fn client_theme(&self, registry: &ModelRegistry) -> Option<ClientTheme> {
        let mut light = false;
        let mut dark = false;
        for client in self.attached_clients(registry) {
            match client.theme {
                ClientTheme::THEME_LIGHT => light = true,
                ClientTheme::THEME_DARK => dark = true,
                _ => {}
            }
        }
        match (light, dark) {
            (true, false) => Some(ClientTheme::THEME_LIGHT),
            (false, true) => Some(ClientTheme::THEME_DARK),
            _ => None,
        }
    }

    pub(super) fn send_theme_update(&mut self, theme: ClientTheme) {
        if theme == self.last_theme {
            return;
        }
        self.last_theme = theme;
        self.flags
            .remove(PaneFlags::THEMECHANGED);
        match theme {
            ClientTheme::THEME_LIGHT => {
                crate::log_debug!(
                    "window_pane_send_theme_update: %{} light theme",
                    self.id
                        .get()
                );
                self.write(b"\x1B[?997;2n");
            }
            ClientTheme::THEME_DARK => {
                crate::log_debug!(
                    "window_pane_send_theme_update: %{} dark theme",
                    self.id
                        .get()
                );
                self.write(b"\x1B[?997;1n");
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

    pub(crate) fn shows_scrollbar(&self, window: &Window, registry: &ModelRegistry) -> bool {
        if self
            .base
            .saved_grid
            .is_some()
        {
            return false;
        }
        if window.flags & WINDOW_ZOOMED != 0
            && let Some(active) = window
                .active_key()
                .and_then(|key| registry.pane(key))
            && let Some(mode) = active.current_mode_descriptor()
            && mode.flags & WINDOW_MODE_HIDE_SCROLLBARS != 0
        {
            return false;
        }
        window.sb == PANE_SCROLLBARS_ALWAYS
            || window.sb == PANE_SCROLLBARS_AUTOHIDE
            || window.sb == PANE_SCROLLBARS_MODAL
                && self
                    .current_mode_descriptor()
                    .is_some_and(|mode| ptr::eq(mode, &window_copy_mode) || ptr::eq(mode, &window_view_mode))
    }

    pub(crate) fn reserves_scrollbar(&self, window: &Window, registry: &ModelRegistry) -> bool {
        window.sb == PANE_SCROLLBARS_ALWAYS && self.shows_scrollbar(window, registry)
    }

    pub(crate) fn scrollbar_overlay(&self, window: &Window, registry: &ModelRegistry) -> bool {
        window.scrollbar_auto_hides() && self.shows_scrollbar(window, registry)
    }

    pub(crate) fn scrollbar_visible(&self, window: &Window, registry: &ModelRegistry) -> bool {
        self.shows_scrollbar(window, registry) && (!window.scrollbar_auto_hides() || self.sb_auto_visible != 0)
    }

    pub(super) fn set_scrollbar_visible(&mut self, visible: bool) -> bool {
        let changed = (self.sb_auto_visible != 0) != visible;
        self.sb_auto_visible = i32::from(visible);
        if !visible {
            self.sb_auto_hover = 0;
        }
        changed
    }

    pub(super) fn mark_scrollbar_redraw(&mut self, overlay: bool) {
        self.flags
            .insert(if overlay {
                PaneFlags::REDRAW
            } else {
                PaneFlags::REDRAWSCROLLBAR
            });
    }

    pub(super) fn advance_lifecycle(&mut self) {
        let next = match self
            .pending_lifecycle
            .as_mut()
        {
            Some(pending) => pending
                .queued
                .pop_front(),
            None => None,
        };
        if let Some(action) = next {
            let close = action.close_set(self);
            let pending = self
                .pending_lifecycle
                .as_mut()
                .expect("pane lifecycle disappeared while advancing");
            pending.close = Some(close);
            pending.action = Some(action);
        } else {
            self.pending_lifecycle = None;
        }
    }

    pub(super) fn respawn_needs_close(&self) -> bool {
        self.pending_lifecycle
            .is_some()
            || self
                .endpoint
                .is_some()
            || self
                .pipe_endpoint
                .is_some()
    }

    pub(super) fn enqueue_lifecycle(&mut self, action: PaneCloseAction) -> PaneLifecycleResult {
        if let Some(pending) = self
            .pending_lifecycle
            .as_mut()
        {
            pending
                .queued
                .push_back(action);
            return PaneLifecycleResult::Pending;
        }
        let close = action.close_set(self);
        self.pending_lifecycle = Some(crate::platform::opaque::OpaqueBox::new(PanePendingLifecycle {
            pane: self
                .key
                .expect("registered pane must have a key"),
            close: Some(close),
            action: Some(action),
            queued: VecDeque::new(),
        }));
        PaneLifecycleResult::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod appearance {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        /// Given identical style caches, when only active dimming changes, then the pane needs redraw.
        #[test]
        fn active_style_redraw_is_required_only_when_cached_appearance_differs() {
            // Given
            let mut pane = Pane::empty();
            // When / Then
            pane.redraw_active_style();
            assert!(
                !pane
                    .flags
                    .contains(PaneFlags::REDRAW)
            );
            pane.cached_active_dim = 1;
            pane.redraw_active_style();
            assert!(
                pane.flags
                    .contains(PaneFlags::REDRAW)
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
            window.active = Some(key);
            window.modal = Some(key);
            window
                .last_panes
                .push(key);
            let cell = window
                .layout
                .create(None);
            window
                .layout
                .set_floating(cell, true);
            pane.layout_cell = Some(cell);
            // When / Then
            assert_eq!(
                pane.printable_flags(&window)
                    .as_slice(),
                b"*-ZFAO"
            );
            window.flags |= WINDOW_ZOOMED;
            assert!(pane.is_visible(&window));
            pane.layout_cell = None;
            assert!(!pane.is_visible(&window));
        }
    }

    mod theme {
        use super::*;

        /// Given a pending theme change, when the theme is unchanged, then only a later change commits it.
        #[test]
        fn unchanged_theme_preserves_pending_change_and_changed_theme_commits_it() {
            // Given
            let mut pane = Pane::empty();
            pane.last_theme = ClientTheme::THEME_LIGHT;
            pane.flags
                .insert(PaneFlags::THEMECHANGED);
            // When / Then
            pane.send_theme_update(ClientTheme::THEME_LIGHT);
            assert!(
                pane.flags
                    .contains(PaneFlags::THEMECHANGED)
            );
            pane.send_theme_update(ClientTheme::THEME_DARK);
            assert_eq!(pane.last_theme, ClientTheme::THEME_DARK);
            assert!(
                !pane
                    .flags
                    .contains(PaneFlags::THEMECHANGED)
            );
        }

        /// Given stored control colours and no client, when queried, then both colours are unavailable.
        #[test]
        fn control_colour_requires_an_active_control_client() {
            // Given
            let mut pane = Pane::empty();
            pane.control_fg = Some(Colour::Default);
            pane.control_bg = Some(Colour::Terminal);
            let registry = ModelRegistry::new();
            // When / Then
            assert_eq!(pane.control_colour(&registry, ColourComponent::Foreground), None);
            assert_eq!(pane.control_colour(&registry, ColourComponent::Background), None);
        }
    }

    mod scrollbar {
        use super::*;

        /// Given scrollbar policies, when visibility changes, then reservation, overlay and hover stay distinct.
        #[test]
        fn scrollbar_policy_distinguishes_reserved_and_autohide_visibility() {
            // Given
            let registry = ModelRegistry::new();
            let mut window = window_empty();
            let mut pane = Pane::empty();
            // When / Then
            window.sb = PANE_SCROLLBARS_ALWAYS;
            assert!(pane.reserves_scrollbar(&window, &registry));
            assert!(pane.scrollbar_visible(&window, &registry));
            assert!(!pane.scrollbar_overlay(&window, &registry));
            window.sb = PANE_SCROLLBARS_AUTOHIDE;
            assert!(!pane.reserves_scrollbar(&window, &registry));
            assert!(pane.scrollbar_overlay(&window, &registry));
            assert!(!pane.scrollbar_visible(&window, &registry));
            assert!(pane.set_scrollbar_visible(true));
            assert!(!pane.set_scrollbar_visible(true));
            assert!(pane.scrollbar_visible(&window, &registry));
            pane.sb_auto_hover = 1;
            assert!(pane.set_scrollbar_visible(false));
            assert_eq!(pane.sb_auto_hover, 0);
            window.sb = PANE_SCROLLBARS_MODAL;
            assert!(!pane.shows_scrollbar(&window, &registry));
        }
    }

    mod lifecycle {
        use super::*;

        /// Given queued pane actions, when each advances, then FIFO order is kept and exhausted state clears.
        #[test]
        fn advancing_pane_lifecycle_keeps_fifo_order_and_clears_exhausted_state() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            let pane = registry
                .pane_mut(key)
                .unwrap();
            pane.enqueue_lifecycle(PaneCloseAction::PipeClose);
            pane.enqueue_lifecycle(PaneCloseAction::ServerDestroy {
                notify: false,
            });
            pane.enqueue_lifecycle(PaneCloseAction::Reclaim);
            // When / Then
            pane.advance_lifecycle();
            assert!(matches!(
                pane.pending_lifecycle
                    .as_ref()
                    .unwrap()
                    .action,
                Some(PaneCloseAction::ServerDestroy {
                    notify: false
                })
            ));
            pane.advance_lifecycle();
            assert!(matches!(
                pane.pending_lifecycle
                    .as_ref()
                    .unwrap()
                    .action,
                Some(PaneCloseAction::Reclaim)
            ));
            pane.advance_lifecycle();
            assert!(
                pane.pending_lifecycle
                    .is_none()
            );
        }
    }

    mod lifetime {
        use super::*;

        /// Given an exited pane, when a waiter or editor lacks its status, then destruction waits.
        #[test]
        fn status_waiters_block_destruction_until_status_is_ready() {
            // Given
            let mut pane = Pane::empty();
            pane.flags
                .insert(PaneFlags::EXITED);
            pane.wait_item = Some(QueueItemId::from_raw(1));

            // When / Then
            assert!(!pane.is_destroy_ready(), "waiter must retain the pane until status arrives");
            pane.flags
                .insert(PaneFlags::STATUSREADY);
            assert!(pane.is_destroy_ready(), "status-ready waiter must not block destruction");
        }
    }

    mod buffers {
        use super::*;

        /// Given a pane without endpoints, when its consumers read or write, then queues stay empty.
        #[test]
        fn absent_endpoints_have_empty_queues() {
            // Given
            let mut pane = Pane::empty();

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
                pane.new_data(PaneBufferOffset {
                    used: 0
                })
                .is_empty()
            );
        }
    }

    #[test]
    fn pending_resizes_keep_fifo_order_and_handle_empty_and_single_queues() {
        crate::mux::window::tests::pending_resizes_keep_fifo_order_and_handle_empty_and_single_queues();
    }

    #[test]
    fn pending_resizes_coalesce_to_the_latest_different_size() {
        crate::mux::window::tests::pending_resizes_coalesce_to_the_latest_different_size();
    }

    #[test]
    fn pending_resizes_keep_the_final_resize_after_returning_to_the_start() {
        crate::mux::window::tests::pending_resizes_keep_the_final_resize_after_returning_to_the_start();
    }
}
