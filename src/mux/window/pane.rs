use super::theme::ColourComponent;
use super::*;
use crate::app::server_client::ClientFlags;
use crate::geometry::{Point, Size};
use crate::mux::model::ModelRegistry;
use crate::platform::bytes::c_string_bytes;
use crate::platform::posix_regex::PosixRegex;
use crate::terminal::input::InputParserHandle;
use bstr::BStr;
use std::os::fd::BorrowedFd;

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
    sync_dirty: Vec<bool>,
    sb_slider_y: u32,
    sb_slider_h: u32,
    sb_auto_visible: bool,
    sb_auto_hover: bool,
    scrollbar_deadline_order: Option<DeadlineDispatchOrder>,
    argv: Vec<BString>,
    shell: Option<BString>,
    cwd: Option<BString>,
    pid: i32,
    tty: BString,
    status: i32,
    dead_time: Option<i64>,
    wait_item: Option<QueueItemId>,
    editor: Option<Box<SpawnEditorState>>,
    output_generation: u64,
    last_output_time: i64,
    last_prompt_time: i64,
    cmd_start_time: i64,
    cmd_end_time: i64,
    command_status: Option<u8>,
    endpoint: Option<NativeEndpoint>,
    offset: PaneBufferOffset,
    base_offset: usize,
    resizes: PaneResizes,
    resize_deadline_order: Option<DeadlineDispatchOrder>,
    sync_deadline_order: Option<DeadlineDispatchOrder>,
    ictx: Option<InputParserHandle>,
    cached_gc: Cell,
    cached_active_gc: Cell,
    cached_dim: u32,
    cached_active_dim: u32,
    palette: ColourPalette,
    last_theme: ClientTheme,
    border_status_line: StyleLine,
    pipe_pid: Option<nix::unistd::Pid>,
    pipe_endpoint: Option<NativeEndpoint>,
    pipe_offset: PaneBufferOffset,
    base: Option<Box<Screen>>,
    status_screen: Screen,
    mode_order: Vec<ModeId>,
    mode_entries: BTreeMap<ModeId, Box<WindowModeEntry>>,
    searchstr: Option<BString>,
    searchregex: bool,
    prompt: Option<Box<Prompt>>,
    prompt_data: Option<Rc<PanePrompt>>,
    prompt_cx: u32,
    border_gc: Option<Cell>,
    active_border_gc: Option<Cell>,
    /// Colours a control client reported for this pane (`refresh-client -r`).
    control_bg: Option<Colour>,
    control_fg: Option<Colour>,
    scrollbar_style: Style,
}

impl Pane {
    pub(super) fn new(core: &CoreState, window: WindowKey, width: u32, height: u32) -> Self {
        let mut pane = Self::empty();
        pane.window = Some(window);
        pane.resize_deadline_order = Some(core.new_deadline_order());
        pane.sync_deadline_order = Some(core.new_deadline_order());
        pane.scrollbar_deadline_order = Some(core.new_deadline_order());
        pane.flags = PaneFlags::STYLECHANGED;
        pane.command_status = None;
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
            sb_auto_visible: false,
            sb_auto_hover: false,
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
            command_status: Some(0),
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
            base: Some(Box::default()),
            status_screen: Screen::default(),
            mode_order: Vec::new(),
            mode_entries: BTreeMap::new(),
            searchstr: None,
            searchregex: false,
            prompt: None,
            prompt_data: None,
            prompt_cx: 0,
            border_gc: None,
            active_border_gc: None,
            control_bg: None,
            control_fg: None,
            scrollbar_style: Style::default(),
        }
    }

    pub(crate) fn base(&self) -> &Screen {
        self.base
            .as_deref()
            .expect("pane screen is with its writer")
    }

    pub(crate) fn base_mut(&mut self) -> &mut Screen {
        self.base
            .as_deref_mut()
            .expect("pane screen is with its writer")
    }

    /// Transfers the screen to its writer until that writer restores it.
    pub(crate) fn take_base(&mut self) -> Box<Screen> {
        self.base
            .take()
            .expect("pane screen is with its writer")
    }

    pub(crate) fn restore_base(&mut self, screen: Box<Screen>) {
        debug_assert!(
            self.base
                .is_none(),
            "pane screen was not taken by its writer"
        );
        self.base = Some(screen);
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
            None => read(self.base()),
        }
    }

    /// Writes the visible screen under the same non-reentrant callback contract as `with_screen`.
    pub(crate) fn with_screen_mut<R>(&mut self, write: impl FnOnce(&mut Screen) -> R) -> R {
        match self.visible_mode() {
            Some(mode) => mode.with_screen_mut(write),
            None => write(self.base_mut()),
        }
    }

    /// Transfers the visible screen and retains the exact mode owner even if the stack changes.
    pub(crate) fn take_visible_screen(&mut self) -> (Box<Screen>, Option<ModeState>) {
        if let Some(mode) = self.visible_mode() {
            return (mode.take_screen(), Some(mode.clone()));
        }
        (self.take_base(), None)
    }

    fn visible_mode(&self) -> Option<&ModeState> {
        self.mode_order
            .iter()
            .find_map(|id| {
                self.mode_entry(*id)
                    .visible_state()
            })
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

    /// Internal identity of a registered pane, distinct from its public pane number.
    #[inline]
    pub(crate) fn model_key(&self) -> PaneKey {
        self.key
            .expect("registered pane must have a key")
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
        Some(self.mode_entries[&id].descriptor())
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
    /// Whether exit status, PTY data and pipe output allow this pane to be destroyed.
    pub(crate) fn is_destroy_ready(&self) -> bool {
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
        !window
            .flags()
            .contains(WindowFlags::ZOOMED)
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

    pub(crate) fn status_range(&self, column: u32, row: u32, status: PaneStatus) -> Option<StyleRange> {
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
        self.border_status_line
            .ranges()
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
                .menu()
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
            if session.attached() != 0
                && client
                    .flags()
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
                    .flags()
                    .intersects(ClientFlags::UNATTACHED)
                    || !registry
                        .session_records()
                        .has_window(
                            session
                                .key()
                                .expect("registered session has no key"),
                            window,
                        )
                {
                    return None;
                }
                Some(client)
            })
    }

    /// A floating overlay may retain its own layout above a zoomed pane.
    pub(super) fn floats_over_zoom(&self, layout: &LayoutTree) -> bool {
        self.flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && self.is_floating(layout)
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
                    .flags()
                    .contains(ClientFlags::CONTROL)
            });
        has_control_client.then_some(colour)
    }

    pub(super) fn client_colour(&self, registry: &ModelRegistry, component: ColourComponent) -> Option<Colour> {
        for client in self.attached_clients(registry) {
            let (foreground, background) = client
                .tty()
                .reported_colours();
            let colour = match component {
                ColourComponent::Foreground => foreground,
                ColourComponent::Background => background,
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
            match client.theme() {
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
            .base()
            .saved_grid()
            .is_some()
        {
            return false;
        }
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
            && let Some(active) = window
                .active_key()
                .and_then(|key| registry.pane(key))
            && let Some(mode) = active.current_mode_descriptor()
            && mode
                .flags
                .contains(crate::ui::window_panes::WindowPanesFlags::HIDE_SCROLLBARS)
        {
            return false;
        }
        let (policy, _) = window.scrollbar();
        policy == ScrollbarMode::On
            || policy == ScrollbarMode::AutoHide
            || policy == ScrollbarMode::Modal
                && self
                    .current_mode_descriptor()
                    .is_some_and(|mode| ptr::eq(mode, &WINDOW_COPY_MODE) || ptr::eq(mode, &WINDOW_VIEW_MODE))
    }

    pub(crate) fn reserves_scrollbar(&self, window: &Window, registry: &ModelRegistry) -> bool {
        window
            .scrollbar()
            .0
            == ScrollbarMode::On
            && self.shows_scrollbar(window, registry)
    }

    pub(crate) fn scrollbar_overlay(&self, window: &Window, registry: &ModelRegistry) -> bool {
        window.scrollbar_auto_hides() && self.shows_scrollbar(window, registry)
    }

    pub(crate) fn scrollbar_visible(&self, window: &Window, registry: &ModelRegistry) -> bool {
        self.shows_scrollbar(window, registry) && (!window.scrollbar_auto_hides() || self.sb_auto_visible)
    }

    pub(super) fn set_scrollbar_visible(&mut self, visible: bool) -> bool {
        let changed = self.sb_auto_visible != visible;
        self.sb_auto_visible = visible;
        if !visible {
            self.sb_auto_hover = false;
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
        self.pending_lifecycle = self
            .take_pending_lifecycle()
            .and_then(|pending| pending.advance(self));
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
        match self
            .pending_lifecycle
            .as_mut()
        {
            Some(pending) => pending.enqueue(action),
            None => self.pending_lifecycle = Some(Box::new(PanePendingLifecycle::new(self, action))),
        }
        PaneLifecycleResult::Pending
    }
}

impl Pane {
    pub(crate) fn id(&self) -> PaneId {
        self.id
    }

    pub(crate) fn key(&self) -> Option<PaneKey> {
        self.key
    }

    pub(crate) fn bind(&mut self, id: PaneId, key: PaneKey) {
        self.id = id;
        self.key = Some(key);
    }

    pub(crate) fn move_to_window(&mut self, key: WindowKey) {
        self.window = Some(key);
    }

    pub(crate) fn size(&self) -> Size {
        Size {
            width: self.sx,
            height: self.sy,
        }
    }

    pub(crate) fn position(&self) -> Point<i32> {
        Point {
            x: self.xoff,
            y: self.yoff,
        }
    }

    pub(crate) fn set_position(&mut self, position: Point<i32>) {
        self.xoff = position.x;
        self.yoff = position.y;
    }

    pub(crate) fn flags(&self) -> PaneFlags {
        self.flags
    }

    pub(crate) fn insert_flags(&mut self, flags: PaneFlags) {
        self.flags
            .insert(flags);
    }

    pub(crate) fn remove_flags(&mut self, flags: PaneFlags) {
        self.flags
            .remove(flags);
    }

    pub(crate) fn set_flags(&mut self, flags: PaneFlags, enabled: bool) {
        self.flags
            .set(flags, enabled);
    }

    pub(crate) fn input_parser_owner(&self) -> Option<crate::runtime::deadline::InputDeadlineOwner> {
        self.ictx
            .as_ref()
            .map(InputParserHandle::owner)
    }

    /// Detaches the parser so it can be dropped after the registry borrow ends (respawn, destroy).
    pub(crate) fn take_input_parser(&mut self) -> Option<InputParserHandle> {
        self.ictx
            .take()
    }

    pub(crate) fn options(&self) -> &OptionStore {
        &self.options
    }

    pub(crate) fn options_mut(&mut self) -> &mut OptionStore {
        &mut self.options
    }

    pub(crate) fn colour_palette(&self) -> &ColourPalette {
        &self.palette
    }

    pub(crate) fn colour_palette_mut(&mut self) -> &mut ColourPalette {
        &mut self.palette
    }

    pub(crate) fn status_screen(&self) -> &Screen {
        &self.status_screen
    }

    pub(crate) fn status_screen_mut(&mut self) -> &mut Screen {
        &mut self.status_screen
    }

    pub(crate) fn install_input_parser(&mut self, parser: InputParserHandle) {
        self.ictx = Some(parser);
    }

    pub(crate) fn install_endpoint(&mut self, endpoint: NativeEndpoint) {
        self.endpoint = Some(endpoint);
    }

    pub(crate) fn take_endpoint(&mut self) -> Option<NativeEndpoint> {
        self.endpoint
            .take()
    }

    pub(crate) fn editor_mut(&mut self) -> &mut Option<Box<SpawnEditorState>> {
        &mut self.editor
    }

    pub(crate) fn install_editor(&mut self, state: Box<SpawnEditorState>) {
        self.editor = Some(state);
    }

    pub(super) fn pending_lifecycle(&self) -> Option<&PanePendingLifecycle> {
        self.pending_lifecycle
            .as_deref()
    }

    pub(super) fn pending_lifecycle_mut(&mut self) -> Option<&mut PanePendingLifecycle> {
        self.pending_lifecycle
            .as_deref_mut()
    }

    /// Transfers lifecycle ownership for pure advancement or cancellation outside the registry borrow.
    pub(super) fn take_pending_lifecycle(&mut self) -> Option<Box<PanePendingLifecycle>> {
        self.pending_lifecycle
            .take()
    }

    pub(crate) fn argv(&self) -> &[BString] {
        &self.argv
    }

    pub(crate) fn shell(&self) -> Option<&BStr> {
        self.shell
            .as_ref()
            .map(|shell| BStr::new(shell.as_slice()))
    }

    pub(crate) fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(|cwd| BStr::new(cwd.as_slice()))
    }

    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    pub(crate) fn tty(&self) -> &BStr {
        BStr::new(
            self.tty
                .as_slice(),
        )
    }

    pub(crate) fn exit_status(&self) -> i32 {
        self.status
    }

    pub(crate) fn dead_time(&self) -> Option<i64> {
        self.dead_time
    }

    /// Stores the raw wait status before making it available to exit handlers.
    pub(crate) fn record_exit_status(&mut self, status: i32) {
        self.status = status;
        self.flags
            .insert(PaneFlags::STATUSREADY | PaneFlags::EXITED);
    }

    /// Remain-on-exit drawing is distinct from receiving the child's wait status.
    pub(crate) fn mark_dead(&mut self, now: i64) {
        self.flags
            .insert(PaneFlags::STATUSDRAWN);
        self.dead_time = Some(now);
    }

    pub(crate) fn take_wait_item(&mut self) -> Option<QueueItemId> {
        self.wait_item
            .take()
    }

    pub(crate) fn set_wait_item(&mut self, item: Option<QueueItemId>) {
        self.wait_item = item;
    }

    pub(crate) fn output_offset(&self) -> &PaneBufferOffset {
        &self.offset
    }

    pub(crate) fn output_offset_mut(&mut self) -> &mut PaneBufferOffset {
        &mut self.offset
    }

    pub(crate) fn base_offset(&self) -> usize {
        self.base_offset
    }

    pub(crate) fn set_base_offset(&mut self, offset: usize) {
        self.base_offset = offset;
    }

    pub(crate) fn output_generation(&self) -> u64 {
        self.output_generation
    }

    pub(crate) fn last_output_time(&self) -> i64 {
        self.last_output_time
    }

    pub(crate) fn save_layout_cell(&mut self) {
        self.saved_layout_cell = self.layout_cell;
        self.layout_cell = None;
    }

    pub(crate) fn restore_layout_cell(&mut self) {
        self.layout_cell = self
            .saved_layout_cell
            .take();
        self.flags
            .remove(PaneFlags::ZOOMED);
    }

    pub(crate) fn active_point(&self) -> u32 {
        self.active_point
    }

    pub(crate) fn set_active_point(&mut self, point: u32) {
        self.active_point = point;
    }

    pub(crate) fn search(&self) -> (Option<&BStr>, bool) {
        let text = self
            .searchstr
            .as_ref()
            .map(|text| BStr::new(text.as_slice()));
        (text, self.searchregex)
    }

    pub(crate) fn set_search(&mut self, text: Option<BString>, regex: bool) {
        self.searchstr = text;
        self.searchregex = regex;
    }

    pub(crate) fn set_last_theme(&mut self, theme: ClientTheme) {
        self.last_theme = theme;
    }

    pub(crate) fn control_colours(&self) -> (Option<Colour>, Option<Colour>) {
        (self.control_bg, self.control_fg)
    }

    pub(crate) fn set_control_colours(&mut self, background: Option<Colour>, foreground: Option<Colour>) {
        self.control_bg = background;
        self.control_fg = foreground;
    }

    pub(crate) fn resize_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.resize_deadline_order
    }

    pub(crate) fn sync_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.sync_deadline_order
    }

    pub(crate) fn scrollbar_style(&self) -> &Style {
        &self.scrollbar_style
    }

    pub(crate) fn set_scrollbar_style(&mut self, style: Style) {
        self.scrollbar_style = style;
    }

    /// The slider's top row and height from the last scrollbar draw.
    pub(crate) fn scrollbar_slider(&self) -> (u32, u32) {
        (self.sb_slider_y, self.sb_slider_h)
    }

    pub(crate) fn set_scrollbar_slider(&mut self, top: u32, height: u32) {
        self.sb_slider_y = top;
        self.sb_slider_h = height;
    }

    pub(crate) fn set_scrollbar_hover(&mut self, hovered: bool) {
        self.sb_auto_hover = hovered;
    }

    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        self.prompt
            .as_deref()
    }

    /// Whether input is currently routed through a pane prompt.
    pub(crate) fn has_prompt(&self) -> bool {
        self.prompt
            .is_some()
    }

    /// The cursor column of the pane prompt as last drawn.
    pub(crate) fn prompt_column(&self) -> u32 {
        self.prompt_cx
    }

    pub(crate) fn set_prompt_column(&mut self, column: u32) {
        self.prompt_cx = column;
    }

    pub(crate) fn last_prompt_time(&self) -> i64 {
        self.last_prompt_time
    }

    /// OSC 133 `A`: a shell prompt was shown.
    pub(crate) fn mark_prompt(&mut self, now: i64) {
        self.last_prompt_time = now;
    }

    pub(crate) fn command_start_time(&self) -> i64 {
        self.cmd_start_time
    }

    pub(crate) fn command_end_time(&self) -> i64 {
        self.cmd_end_time
    }

    pub(crate) fn command_status(&self) -> Option<u8> {
        self.command_status
    }

    /// OSC 133 `C`: a command started; the previous end time and status are forgotten.
    pub(crate) fn start_command(&mut self, now: i64) {
        self.cmd_start_time = now;
        self.cmd_end_time = 0;
        self.flags
            .insert(PaneFlags::CMDRUNNING);
        self.command_status = None;
    }

    /// OSC 133 `D`: the running command finished with `status`.
    pub(crate) fn finish_command(&mut self, now: i64, status: u8) {
        self.cmd_end_time = now;
        self.flags
            .remove(PaneFlags::CMDRUNNING);
        self.command_status = Some(status);
    }

    pub(crate) fn pipe_pid(&self) -> Option<nix::unistd::Pid> {
        self.pipe_pid
    }

    pub(crate) fn set_pipe_pid(&mut self, pid: Option<nix::unistd::Pid>) {
        self.pipe_pid = pid;
    }

    pub(crate) fn pipe_offset(&self) -> &PaneBufferOffset {
        &self.pipe_offset
    }

    /// Starts piping from the current output position (C `cmd_pipe_pane_exec`).
    pub(crate) fn start_pipe(&mut self, endpoint: NativeEndpoint) {
        self.pipe_offset = self.offset;
        self.pipe_endpoint = Some(endpoint);
    }

    /// Respawn starts the pane, buffer base and pipe at the beginning of the new output.
    pub(crate) fn reset_output_offsets(&mut self) {
        self.offset
            .used = 0;
        self.base_offset = 0;
        self.pipe_offset
            .used = 0;
    }

    pub(crate) fn border_status_line_mut(&mut self) -> &mut StyleLine {
        &mut self.border_status_line
    }

    /// The border cell cached for the active or inactive style, if computed since the last reset.
    pub(crate) fn cached_border_cell(&self, active: bool) -> Option<Cell> {
        if active { self.active_border_gc } else { self.border_gc }
    }

    pub(crate) fn cache_border_cell(&mut self, active: bool, cell: Cell) {
        if active {
            self.active_border_gc = Some(cell);
        } else {
            self.border_gc = Some(cell);
        }
    }

    /// Forgets both cached border cells so the next draw recomputes them.
    pub(crate) fn clear_border_cells(&mut self) {
        self.border_gc = None;
        self.active_border_gc = None;
    }

    /// The cached `window-active-style` or `window-style` cell and its dim level.
    pub(crate) fn cached_window_cell(&self, active: bool) -> (Cell, u32) {
        if active {
            (self.cached_active_gc, self.cached_active_dim)
        } else {
            (self.cached_gc, self.cached_dim)
        }
    }

    pub(crate) fn set_cached_window_cell(&mut self, active: bool, cell: Cell) {
        if active {
            self.cached_active_gc = cell;
        } else {
            self.cached_gc = cell;
        }
    }

    pub(crate) fn set_cached_window_dim(&mut self, active: bool, dim: u32) {
        if active {
            self.cached_active_dim = dim;
        } else {
            self.cached_dim = dim;
        }
    }

    pub(crate) fn sync_dirty_rows_mut(&mut self) -> &mut Vec<bool> {
        &mut self.sync_dirty
    }

    // Spawn commits process data in the order C's `spawn_pane` assigns it: command and cwd while
    // preparing, the shell once chosen, the pid right after fork (-1 on failure), the tty name last.
    pub(crate) fn set_argv(&mut self, argv: Vec<BString>) {
        self.argv = argv;
    }

    pub(crate) fn set_cwd(&mut self, cwd: BString) {
        self.cwd = Some(cwd);
    }

    pub(crate) fn set_shell(&mut self, shell: BString) {
        self.shell = Some(shell);
    }

    pub(crate) fn set_pid(&mut self, pid: i32) {
        self.pid = pid;
    }

    pub(crate) fn set_tty(&mut self, tty: BString) {
        self.tty = tty;
    }

    /// A PTY read produced bytes (C `window_pane_read_callback` stamps the time).
    pub(crate) fn record_output_time(&mut self, now: i64) {
        self.last_output_time = now;
    }

    /// One parse of new output (C `input_parse_buffer` bumps the generation).
    pub(crate) fn bump_output_generation(&mut self) {
        self.output_generation += 1;
    }

    pub(crate) fn scrollbar_auto_visible(&self) -> bool {
        self.sb_auto_visible
    }

    pub(crate) fn take_pipe_endpoint(&mut self) -> Option<NativeEndpoint> {
        self.pipe_endpoint
            .take()
    }

    /// Both endpoints at once, PTY first, for a close barrier that walks them together.
    pub(crate) fn endpoints_mut(&mut self) -> [Option<&mut NativeEndpoint>; 2] {
        [
            self.endpoint
                .as_mut(),
            self.pipe_endpoint
                .as_mut(),
        ]
    }

    pub(super) fn find_mode_entry(&self, id: ModeId) -> Option<&WindowModeEntry> {
        self.mode_entries
            .get(&id)
            .map(|entry| &**entry)
    }

    pub(super) fn mode_entry_mut(&mut self, id: ModeId) -> Option<&mut WindowModeEntry> {
        self.mode_entries
            .get_mut(&id)
            .map(|entry| &mut **entry)
    }

    /// Mode identities in stack order, current first.
    pub(super) fn mode_ids(&self) -> &[ModeId] {
        &self.mode_order
    }

    pub(crate) fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt
            .as_deref_mut()
    }

    pub(super) fn prompt_data(&self) -> Option<&Rc<PanePrompt>> {
        self.prompt_data
            .as_ref()
    }

    /// Installs a prompt with its shared identity, returning the prompt it replaces.
    pub(super) fn install_prompt(&mut self, prompt: Box<Prompt>, data: Rc<PanePrompt>) -> Option<Box<Prompt>> {
        let replaced = self
            .prompt
            .replace(prompt);
        self.prompt_data = Some(data);
        replaced
    }

    /// Takes the prompt and its identity together; the identity is absent only for a prompt without one.
    pub(super) fn take_prompt(&mut self) -> Option<(Box<Prompt>, Option<Rc<PanePrompt>>)> {
        let prompt = self
            .prompt
            .take()?;
        Some((
            prompt,
            self.prompt_data
                .take(),
        ))
    }

    /// Forgets the prompt identity only if it is still `data` (a newer prompt may have replaced it).
    pub(super) fn forget_prompt_data(&mut self, data: &Rc<PanePrompt>) {
        if self
            .prompt_data
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, data))
        {
            self.prompt_data = None;
        }
    }

    /// Borrow the PTY descriptor for no longer than the pane endpoint borrow.
    pub(crate) fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.endpoint()?
            .descriptor()
    }

    pub(crate) fn pipe_descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.pipe_endpoint()?
            .descriptor()
    }

    /// Native endpoint of the pane PTY, if the pane has one.
    pub(crate) fn endpoint(&self) -> Option<&NativeEndpoint> {
        self.endpoint
            .as_ref()
    }

    /// Mutable native endpoint of the pane PTY, if the pane has one.
    pub(crate) fn endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.endpoint
            .as_mut()
    }

    pub(crate) fn pipe_endpoint(&self) -> Option<&NativeEndpoint> {
        self.pipe_endpoint
            .as_ref()
    }

    pub(crate) fn pipe_endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.pipe_endpoint
            .as_mut()
    }

    /// Bytes read from the PTY and not yet drained by the minimum consumer.
    pub(crate) fn input_len(&self) -> usize {
        match self.endpoint() {
            Some(endpoint) => endpoint
                .ingress()
                .len(),
            None => 0,
        }
    }

    pub(crate) fn drain_input(&mut self, length: usize) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.consume_ingress(length);
        }
    }

    pub(crate) fn set_read_enabled(&mut self, enabled: bool) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.set_read_enabled(enabled);
        }
    }

    /// Queue bytes for the pane PTY.
    pub fn write(&mut self, bytes: &[u8]) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.write(bytes);
        }
    }

    /// Bytes queued for the pipe-pane child but not yet written.
    pub(crate) fn pipe_queue(&self) -> usize {
        match self.pipe_endpoint() {
            Some(endpoint) => endpoint.pending_write_bytes(),
            None => 0,
        }
    }

    pub fn new_data(&self, offset: PaneBufferOffset) -> &[u8] {
        let Some(endpoint) = self.endpoint() else {
            return &[];
        };
        let input_length = endpoint
            .ingress()
            .len();
        let consumed = Self::consumed_input(self.base_offset(), offset, input_length);
        &endpoint.ingress()[consumed..]
    }

    /// Reads the consumed prefix from a buffer snapshot without retaining the pane borrow.
    pub(crate) fn consumed_input(base_offset: usize, offset: PaneBufferOffset, input_length: usize) -> usize {
        // Absolute PTY byte counters can wrap while a consumer's relative offset remains valid.
        offset
            .used
            .wrapping_sub(base_offset)
            .min(input_length)
    }

    pub(crate) fn unread_len(&self, offset: PaneBufferOffset) -> usize {
        // Keep the same modulo byte accounting as the absolute consumer and base counters.
        let consumed = offset
            .used
            .wrapping_sub(self.base_offset());
        self.input_len()
            .wrapping_sub(consumed)
    }

    fn enqueue_new_pipe_data(&mut self) {
        let (Some(endpoint), Some(pipe)) = (&self.endpoint, &mut self.pipe_endpoint) else {
            return;
        };
        let consumed = Self::consumed_input(
            self.base_offset,
            self.pipe_offset,
            endpoint
                .ingress()
                .len(),
        );
        pipe.write(&endpoint.ingress()[consumed..]);
    }

    /// Forward pipe input while borrowing both endpoints in place, preserving the pipe's read allocation.
    pub(crate) fn forward_pipe_input(&mut self) {
        let Some(pipe) = &mut self.pipe_endpoint else {
            return;
        };
        // Endpoint writes only enqueue bytes and wake the role; they do not re-enter the pane.
        if let Some(endpoint) = &mut self.endpoint {
            endpoint.write(pipe.ingress());
        }
        pipe.consume_ingress(
            pipe.ingress()
                .len(),
        );
    }

    /// Copies unread PTY output to the pipe-pane child and logs what stays buffered.
    pub(super) fn forward_output_to_pipe(&mut self) {
        let has_pipe_descriptor = self
            .pipe_descriptor()
            .is_some();
        if has_pipe_descriptor {
            let new_size = self
                .new_data(*self.pipe_offset())
                .len();
            if new_size > 0 {
                let probe_pipe_before = crate::runtime::probe::measure(|| self.pipe_queue());
                self.enqueue_new_pipe_data();
                crate::runtime::probe::observe_pipe_enqueue(
                    self.id()
                        .get(),
                    new_size,
                    probe_pipe_before,
                    || self.pipe_queue(),
                );
                let unread = self.unread_len(*self.pipe_offset());
                self.pipe_offset
                    .advance(unread, new_size);
            }
        }
        crate::log_debug!(
            "%{} has {} bytes",
            self.id()
                .get(),
            self.input_len()
        );
    }

    /// Classifies the current descriptor as copy, view or another mode.
    pub(crate) fn mode(&self) -> i32 {
        if let Some(descriptor) = self.current_mode_descriptor() {
            if ptr::eq(descriptor, &WINDOW_COPY_MODE) {
                return WINDOW_PANE_COPY_MODE;
            }
            if ptr::eq(descriptor, &WINDOW_VIEW_MODE) {
                return WINDOW_PANE_VIEW_MODE;
            }
        }
        WINDOW_PANE_NO_MODE
    }

    /// Returns the first matching visible base-screen line, one-based, or zero when no line matches.
    pub(crate) fn search_visible_line(&self, term: &[u8], regex: bool, ignore_case: bool) -> u32 {
        let grid = self
            .base()
            .grid();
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

    /// Sends a size transition to the PTY, doing nothing when the pane has no descriptor.
    pub(crate) fn send_resize(&self, size: Size, pixels: Size) {
        let Some(descriptor) = self.descriptor() else {
            return;
        };
        crate::log_debug!(
            "window_pane_send_resize: %{} resize to {},{}",
            self.id
                .get(),
            size.width,
            size.height
        );
        if let Err(error) = crate::platform::osdep_linux::set_terminal_size(descriptor, size, pixels) {
            crate::fatal!(error, "ioctl failed");
        }
    }

    /// Installs the pane endpoint and binds its parser without looking the pane up again.
    pub(crate) fn set_event(&mut self, core: &CoreState, descriptor: Option<OwnedFd>) {
        if let Some(descriptor) = descriptor {
            self.install_endpoint(NativeEndpoint::create(descriptor, ModelLink::Pane(self.id()), true, true));
        }
        self.install_input_parser(InputParserHandle::new(
            core,
            crate::terminal::input::InputOwner::Pane(self.model_key()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::test_support::window_empty;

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

        /// Given visible text, when searched, then glob and regex matching keep line numbers and C-string bounds.
        #[test]
        fn matching_keeps_case_trimming_and_invalid_regex_behavior() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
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
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    for (term, regex, ignore_case, expected) in cases {
                        assert_eq!(pane.search_visible_line(term, regex, ignore_case), expected, "{term:?}");
                    }
                });
        }

        /// Given a mode above the base screen, when searched, then the base screen still supplies matches.
        #[test]
        fn mode_screens_do_not_replace_the_search_source() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            fixture.parse(b"base text");
            test_support::install_mode_screen(fixture.core(), fixture.pane(), Screen::default());

            // When / Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(pane.search_visible_line(b"base", false, false), 1);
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
                pane.flags = PaneFlags::ACTIVITY;

                // When
                pane.record_exit_status(status);

                // Then
                assert_eq!(pane.exit_status(), status, "wait status was decoded instead of stored");
                assert_eq!(pane.flags(), PaneFlags::ACTIVITY | PaneFlags::STATUSREADY | PaneFlags::EXITED);
                assert_eq!(pane.dead_time(), None, "exit status arrival marked remain-on-exit death");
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
            pane.status = 9;
            pane.dead_time = Some(10);

            // When
            pane.mark_dead(30);

            // Then
            assert_eq!(pane.flags(), retained | PaneFlags::STATUSDRAWN);
            assert_eq!(pane.dead_time(), Some(30));
            assert_eq!(pane.exit_status(), 9, "marking death rewrote the raw exit status");
        }
    }

    mod layout_snapshot {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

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
            pane.output_generation = 3;
            pane.last_output_time = 20;
            pane.flags = PaneFlags::CHANGED;

            for (now, generation) in [(25, 4), (25, 5), (10, 6)] {
                // When
                pane.record_output_time(now);
                pane.bump_output_generation();

                // Then
                assert_eq!(pane.last_output_time(), now);
                assert_eq!(pane.output_generation(), generation);
                assert_eq!(pane.flags(), PaneFlags::CHANGED, "output accounting changed flags");
            }
        }
    }

    mod appearance {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        /// Given separate active and inactive borders, when reset, then neither cached style survives.
        #[test]
        fn border_caches_are_independent_and_reset_together() {
            // Given
            let mut pane = Pane::empty();
            let inactive = Cell {
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            let active = Cell {
                foreground: Colour::Palette(3),
                ..Cell::default()
            };
            assert_eq!(pane.cached_border_cell(false), None);
            assert_eq!(pane.cached_border_cell(true), None);
            // When / Then
            pane.cache_border_cell(false, inactive);
            assert_eq!(pane.cached_border_cell(false), Some(inactive));
            assert_eq!(pane.cached_border_cell(true), None);
            pane.cache_border_cell(true, active);
            assert_eq!(pane.cached_border_cell(false), Some(inactive));
            assert_eq!(pane.cached_border_cell(true), Some(active));
            pane.clear_border_cells();
            assert_eq!(pane.cached_border_cell(false), None);
            assert_eq!(pane.cached_border_cell(true), None);
        }

        /// Given remembered raw search bytes, when regex mode changes or text clears, then both values round-trip.
        #[test]
        fn remembered_search_keeps_bytes_and_regex_policy() {
            // Given
            let mut pane = Pane::empty();
            assert_eq!(pane.search(), (None, false));
            for regex in [false, true] {
                // When
                pane.set_search(Some(BString::from(b"a\xff".as_slice())), regex);
                // Then
                assert_eq!(pane.search(), (Some(BStr::new(b"a\xff")), regex));
            }
            pane.set_search(None, false);
            assert_eq!(pane.search(), (None, false));
        }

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

        /// Given a cursor-dependent background, when theme updates are enabled, then the saved theme is live.
        #[test]
        fn theme_updates_follow_live_style() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let style = b"bg=#{?#{==:#{cursor_x},1},white,black}";

            for (input, expected) in
                [(b"".as_slice(), ClientTheme::THEME_DARK), (b"A".as_slice(), ClientTheme::THEME_LIGHT)]
            {
                // When
                fixture.parse(input);
                fixture
                    .core()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(fixture.pane())
                            .unwrap();
                        pane.options_mut()
                            .set_string(b"window-style", style, false);
                        pane.insert_flags(PaneFlags::STYLECHANGED);
                    });
                fixture.parse(b"\x1b[?2031h");

                // Then
                fixture
                    .core()
                    .with_registry(|registry| {
                        assert_eq!(
                            registry
                                .pane(fixture.pane())
                                .unwrap()
                                .last_theme,
                            expected
                        );
                    });
            }
        }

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

        mod visibility {
            use super::*;

            /// Given reserved and auto-hidden scrollbar policies, when queried through borrowed panes,
            /// then reservation, overlay eligibility and current visibility remain distinct.
            #[test]
            fn borrowed_queries_preserve_scrollbar_policies() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut window = window_empty();
                let mut pane = Pane::empty();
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
                    pane.set_scrollbar_visible(visible != 0);
                    // When
                    let actual = core.with_registry(|registry| {
                        let overlay = pane.scrollbar_overlay(&window, registry);
                        let visible = pane.scrollbar_visible(&window, registry);
                        (
                            pane.reserves_scrollbar(&window, registry) as i32,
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
            let key = test_support::pane(&core, Size::default());
            let order = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.set_scrollbar_visible(true);
                pane.set_scrollbar_hover(true);
                pane.scrollbar_deadline_order()
            });
            let now = tokio::time::Instant::now();
            core.arm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar, order, now);
            let due = core
                .pop_due(now, core.deadline_revision_cutoff())
                .unwrap();

            // When
            core.panes()
                .handle_scrollbar_due(key, due);

            // Then
            assert!(!core.is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar));
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(!pane.scrollbar_auto_visible(), "expired visibility");
                assert!(!pane.sb_auto_hover, "expired hover");
                assert!(
                    pane.flags()
                        .contains(PaneFlags::REDRAW),
                    "visibility invalidates pane"
                );
            });
        }

        /// Given scrollbar policies, when visibility changes, then reservation, overlay and hover stay distinct.
        #[test]
        fn scrollbar_policy_distinguishes_reserved_and_autohide_visibility() {
            // Given
            let registry = ModelRegistry::new();
            let mut window = window_empty();
            let mut pane = Pane::empty();
            // When / Then
            window.set_scrollbar(
                ScrollbarMode::On,
                window
                    .scrollbar()
                    .1,
            );
            assert!(pane.reserves_scrollbar(&window, &registry));
            assert!(pane.scrollbar_visible(&window, &registry));
            assert!(!pane.scrollbar_overlay(&window, &registry));
            window.set_scrollbar(
                ScrollbarMode::AutoHide,
                window
                    .scrollbar()
                    .1,
            );
            assert!(!pane.reserves_scrollbar(&window, &registry));
            assert!(pane.scrollbar_overlay(&window, &registry));
            assert!(!pane.scrollbar_visible(&window, &registry));
            assert!(pane.set_scrollbar_visible(true));
            assert!(!pane.set_scrollbar_visible(true));
            assert!(pane.scrollbar_visible(&window, &registry));
            pane.set_scrollbar_hover(true);
            assert!(pane.set_scrollbar_visible(false));
            assert!(!pane.sb_auto_hover);
            window.set_scrollbar(
                ScrollbarMode::Modal,
                window
                    .scrollbar()
                    .1,
            );
            assert!(!pane.shows_scrollbar(&window, &registry));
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
            pane.wait_item = Some(crate::command::cmd_queue::test_support::completed_item());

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
