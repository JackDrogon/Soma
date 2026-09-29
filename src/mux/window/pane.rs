use super::*;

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
    pub(crate) scrollbar_deadline_order: Option<DeadlineDispatchOrder>,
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
    pub endpoint: EndpointHandle,
    pub offset: PaneBufferOffset,
    pub base_offset: usize,
    pub(super) pending_resizes: VecDeque<PaneResize>,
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
    pub pipe_endpoint: EndpointHandle,
    pub pipe_offset: PaneBufferOffset,
    pub base: Screen,
    pub status_screen: Screen,
    pub(super) mode_order: Vec<ModeId>,
    pub(super) mode_entries: BTreeMap<ModeId, Box<WindowModeEntry>>,
    pub searchstr: Option<BString>,
    pub searchregex: i32,
    pub prompt: Option<Box<Prompt>>,
    pub prompt_data: Option<Box<PanePrompt>>,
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
    /// Borrows the pane-owned tree for APIs that still use raw option handles.
    pub fn options(&self) -> *mut OptionStore {
        ptr::from_ref(
            self.options
                .as_ref(),
        )
        .cast_mut()
    }

    /// Returns the screen selected by the top initialized mode, or the pane's base screen.
    pub fn screen(&self) -> *mut Screen {
        for id in &self.mode_order {
            let entry = self.mode_entry(*id);
            if entry.initialized {
                return entry.screen();
            }
        }
        ptr::from_ref(&self.base).cast_mut()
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
        // SAFETY: a registered pane's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            model.with_registry(|registry| match registry.window_storage(key) {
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

    pub(super) fn registry_identity(&self) -> (ModelHandle, PaneKey) {
        (self.model(), self.model_key())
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

    /// Borrows the pane-owned prompt for the existing drawing and key APIs.
    #[inline]
    pub fn prompt_ptr(&mut self) -> *mut Prompt {
        match self
            .prompt
            .as_deref_mut()
        {
            Some(prompt) => prompt,
            None => ptr::null_mut(),
        }
    }

    pub(super) fn queue_resize(&mut self, width: u32, height: u32) -> PaneResize {
        let resize = PaneResize::new(width, height, self.sx, self.sy);
        self.pending_resizes
            .push_back(resize);
        self.sx = width;
        self.sy = height;
        resize
    }

    /// Whether this pane has a size transition waiting for the PTY.
    #[inline]
    pub(crate) fn has_pending_resizes(&self) -> bool {
        !self
            .pending_resizes
            .is_empty()
    }

    /// Iterates over pending PTY size transitions in arrival order.
    #[inline]
    pub(crate) fn pending_resizes(&self) -> impl Iterator<Item = &PaneResize> {
        self.pending_resizes
            .iter()
    }

    /// Discards all pending PTY size transitions.
    #[inline]
    pub(crate) fn clear_pending_resizes(&mut self) {
        self.pending_resizes
            .clear();
    }

    /// Returns the next PTY size and whether the final resize needs a follow-up check after 10 ms.
    pub(crate) fn take_pending_resize(&mut self) -> Option<(PaneResize, bool)> {
        let first = self
            .pending_resizes
            .front()
            .copied()?;
        if self
            .pending_resizes
            .len()
            == 1
        {
            let resize = self
                .pending_resizes
                .pop_front()
                .expect("pending resize disappeared");
            return Some((resize, false));
        }

        let last = self
            .pending_resizes
            .back()
            .copied()
            .expect("pending resize disappeared");
        if last.size() != first.old_size() {
            self.pending_resizes
                .clear();
            return Some((last, false));
        }

        let previous = self.pending_resizes[self
            .pending_resizes
            .len()
            - 2];
        self.pending_resizes
            .clear();
        self.pending_resizes
            .push_back(last);
        Some((previous, true))
    }
}

#[cfg(test)]
mod tests {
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
