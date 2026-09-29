use super::*;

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
    pub saved_layout_root: Option<LayoutNodeKey>,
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

    #[inline]
    pub(crate) fn saved_layout_root(&self) -> Option<LayoutNodeKey> {
        self.saved_layout_root
    }

    #[inline]
    pub(crate) fn set_saved_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.saved_layout_root = root;
    }

    // Resolve through pane storage, not window membership: teardown may retain a detached pane.
    pub(super) fn selected_pane(&self, key: Option<PaneKey>) -> *mut Pane {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        let model = self.model();
        // SAFETY: a registered window's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            model.with_registry(|registry| match registry.pane(key) {
                Some(pane) => ptr::from_ref(pane).cast_mut(),
                None => ptr::null_mut(),
            })
        }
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
    pub fn set_active(&mut self, pane: Option<&Pane>) {
        self.active = pane.map(Pane::model_key);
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

    /// Updates the modal selection without changing focus or ordering.
    #[inline]
    pub fn set_modal(&mut self, pane: Option<&Pane>) {
        self.modal = pane.map(Pane::model_key);
    }

    /// Returns the stored previous-modal-pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn modal_last_key(&self) -> Option<PaneKey> {
        self.modal_last
    }

    /// Returns the previously selected pane of the modal window.
    #[inline]
    pub fn modal_last(&self) -> *mut Pane {
        self.selected_pane(self.modal_last_key())
    }

    /// Records the previously selected pane of the modal window.
    #[inline]
    pub fn set_modal_last(&mut self, pane: Option<&Pane>) {
        self.modal_last = pane.map(Pane::model_key);
    }

    /// Returns the stored zoom-target key without checking whether it still resolves.
    #[inline]
    pub(crate) fn was_zoomed_key(&self) -> Option<PaneKey> {
        self.was_zoomed
    }

    /// Returns the saved zoom target while its storage is retained.
    #[inline]
    pub fn was_zoomed(&self) -> *mut Pane {
        self.selected_pane(self.was_zoomed_key())
    }

    /// Records the pane to restore when zoom is popped.
    #[inline]
    pub fn set_was_zoomed(&mut self, pane: Option<&Pane>) {
        self.was_zoomed = pane.map(Pane::model_key);
    }

    pub(super) fn list_pane(&self, key: Option<PaneKey>) -> *mut Pane {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        if !self
            .panes
            .contains(&key)
        {
            return ptr::null_mut();
        }
        self.selected_pane(Some(key))
    }

    pub(super) fn list_neighbor(&self, order: &[PaneKey], pane: &Pane, forward: bool) -> *mut Pane {
        let key = pane
            .key
            .expect("ordered pane must have a key");
        let Some(index) = order
            .iter()
            .position(|candidate| *candidate == key)
        else {
            return ptr::null_mut();
        };
        let neighbor = if forward {
            order
                .get(index + 1)
                .copied()
        } else if index > 0 {
            Some(order[index - 1])
        } else {
            None
        };
        self.list_pane(neighbor)
    }
}
