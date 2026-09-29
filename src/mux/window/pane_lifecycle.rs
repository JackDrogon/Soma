use super::*;

pub unsafe fn window_pane_destroy_ready(pane: *mut Pane) -> i32 {
    let mut bytes_available = 0;
    crate::runtime::probe::observe_pipe_queue(
        (*pane)
            .id
            .get(),
        "destroy_ready",
        || {
            window_pane_pipe_fd(pane)?;
            Some(window_pane_pipe_queue(pane))
        },
    );
    if window_pane_pipe_fd(pane).is_some() && window_pane_pipe_queue(pane) != 0 {
        return 0;
    }
    let pane_fd = match window_pane_fd(pane) {
        Some(fd) => fd,
        None => -1,
    };
    if ioctl(pane_fd, FIONREAD as u64, &raw mut bytes_available) != -1 && bytes_available > 0 {
        return 0;
    }
    let pane = &*pane;
    if !pane
        .flags
        .contains(PaneFlags::EXITED)
    {
        return 0;
    }
    if pane
        .wait_item
        .is_some()
        && !pane
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0;
    }
    if pane
        .editor
        .is_some()
        && !pane
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0;
    }
    1
}

pub unsafe fn window_pane_add_ref(pane_pointer: *mut Pane, source: *const i8) {
    let (model, key) = (&*pane_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.pin_pane(key))
        .unwrap_or_else(|_| crate::fatalx!("failed to pin pane"));
    let pane = &*pane_pointer;
    crate::log_debug!(
        "window_pane_add_ref: %{} {}, now {}",
        pane.id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        references
    );
}

pub unsafe fn window_pane_remove_ref(pane_pointer: *mut Pane, source: *const i8) {
    let (model, key) = (&*pane_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.unpin_pane(key))
        .unwrap_or_else(|_| crate::fatalx!("failed to unpin pane"));
    let pane = &*pane_pointer;
    crate::log_debug!(
        "window_pane_remove_ref: %{} {}, now {}",
        pane.id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        references
    );
    if references == 0 {
        model
            .try_defer_free(DeferredFree::Pane(key))
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

pub unsafe fn window_add_pane(
    window_pointer: *mut Window,
    mut other_pane: *mut Pane,
    history_limit: u32,
    flags: i32,
) -> *mut Pane {
    if other_pane.is_null() {
        other_pane = (&*window_pointer).active();
    }
    let pane_pointer =
        window_pane_create(window_pointer, (*window_pointer).sx, (*window_pointer).sy, history_limit);
    let pane_key = (*pane_pointer).model_key();
    if (*window_pointer)
        .panes
        .is_empty()
    {
        crate::log_debug!(
            "window_add_pane: @{} at start",
            (*window_pointer)
                .id
                .get()
        );
        (*window_pointer)
            .panes
            .push(pane_key);
    } else if flags & SPAWN_BEFORE != 0 {
        crate::log_debug!(
            "window_add_pane: @{} before %{}",
            (*window_pointer)
                .id
                .get(),
            (*pane_pointer)
                .id
                .get()
        );
        if flags & SPAWN_FULLSIZE != 0 {
            (*window_pointer)
                .panes
                .insert(0, pane_key);
        } else {
            let other_key = (*other_pane).model_key();
            let index = (*window_pointer)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*window_pointer)
                .panes
                .insert(index, pane_key);
        }
    } else {
        crate::log_debug!(
            "window_add_pane: @{} after %{}",
            (*window_pointer)
                .id
                .get(),
            (*pane_pointer)
                .id
                .get()
        );
        if flags & (SPAWN_FULLSIZE | SPAWN_FLOATING) != 0 {
            (*window_pointer)
                .panes
                .push(pane_key);
        } else {
            let other_key = (*other_pane).model_key();
            let index = (*window_pointer)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*window_pointer)
                .panes
                .insert(index + 1, pane_key);
        }
    }
    if !flags & SPAWN_FLOATING != 0 {
        (*window_pointer)
            .z_order
            .push(pane_key);
    } else {
        let window = &mut *window_pointer;
        let modal_pointer = window.modal();
        if !modal_pointer.is_null() {
            let modal_key = (&*modal_pointer).model_key();
            let index = window
                .z_order
                .iter()
                .position(|key| *key == modal_key)
                .expect("modal pane not in z order");
            window
                .z_order
                .insert(index + 1, pane_key);
        } else {
            window
                .z_order
                .insert(0, pane_key);
        }
    }
    redraw_invalidate_scene(window_pointer);
    pane_pointer
}

pub unsafe fn window_lost_pane(
    window_pointer: *mut Window,
    pane_pointer: *mut Pane,
    previous_pane: *mut Pane,
    next_pane: *mut Pane,
) {
    crate::log_debug!(
        "window_lost_pane: @{} pane %{}",
        (*window_pointer)
            .id
            .get(),
        (*pane_pointer)
            .id
            .get()
    );
    if pane_pointer == marked_pane_state().pane() {
        server_clear_marked();
    }
    let (was_active, was_modal) = {
        let window = &mut *window_pointer;
        if pane_pointer == window.modal_last() {
            window.set_modal_last(None);
        }
        if pane_pointer == window.was_zoomed() {
            window.set_was_zoomed(None);
        }
        window_pane_stack_remove(&raw mut window.last_panes, pane_pointer);
        (pane_pointer == window.active(), pane_pointer == window.modal())
    };
    if was_active {
        let mut last_pane = ptr::null_mut();
        if was_modal {
            let window = &mut *window_pointer;
            last_pane = window.modal_last();
            window.set_modal(None);
            window.set_modal_last(None);
        }
        if !last_pane.is_null() && window_has_pane(window_pointer, last_pane) != 0 {
            (&mut *window_pointer).set_active(last_pane.as_ref());
        } else {
            let previous_active = window_pane_last_first(window_pointer);
            (&mut *window_pointer).set_active(previous_active.as_ref());
        }
        let window = &mut *window_pointer;
        if window
            .active()
            .is_null()
        {
            window.set_active(previous_pane.as_ref());
            if window
                .active()
                .is_null()
            {
                window.set_active(next_pane.as_ref());
            }
        }
        let active_pointer = window.active();
        if !active_pointer.is_null() {
            window_pane_stack_remove(&raw mut window.last_panes, active_pointer);
            (&mut *active_pointer)
                .flags
                .insert(PaneFlags::CHANGED);
            window_fire_pane_changed(window_pointer, active_pointer, pane_pointer);
            window_update_focus(window_pointer);
        }
    } else if was_modal {
        let window = &mut *window_pointer;
        window.set_modal(None);
        window.set_modal_last(None);
    }
    redraw_invalidate_scene(window_pointer);
}

pub unsafe fn window_remove_pane(window_pointer: *mut Window, pane_pointer: *mut Pane) {
    let previous_pane = window_pane_previous(window_pointer, pane_pointer);
    let next_pane = window_pane_next(window_pointer, pane_pointer);
    window_lost_pane(window_pointer, pane_pointer, previous_pane, next_pane);
    let key = (*pane_pointer).model_key();
    (*window_pointer)
        .panes
        .retain(|pane| *pane != key);
    (*window_pointer)
        .z_order
        .retain(|pane| *pane != key);
    redraw_invalidate_scene(window_pointer);
    window_pane_destroy(pane_pointer);
}

pub unsafe fn window_destroy_panes(window_pointer: *mut Window) {
    while let Some(key) = (*window_pointer)
        .last_panes
        .first()
        .copied()
    {
        let pane_pointer = (*window_pointer).selected_pane(Some(key));
        window_pane_stack_remove(&raw mut (*window_pointer).last_panes, pane_pointer);
    }
    while let Some(key) = (*window_pointer)
        .panes
        .first()
        .copied()
    {
        (*window_pointer)
            .panes
            .remove(0);
        (*window_pointer)
            .z_order
            .retain(|pane| *pane != key);
        let pane_pointer = (*window_pointer).selected_pane(Some(key));
        window_pane_destroy(pane_pointer);
    }
}

pub unsafe fn window_pane_find_by_id_str(core: &CoreState, value: *const i8) -> *mut Pane {
    if *value != b'%' as i8 {
        return ptr::null_mut();
    }
    let Ok(id) = strtonum(c_string_slice!(value.add(1)), 0, UINT_MAX as i64) else {
        return ptr::null_mut();
    };
    window_pane_find_by_id(core, PaneId::new(id as u32))
}

impl Pane {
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
            endpoint: EndpointHandle::NULL,
            offset: PaneBufferOffset {
                used: 0,
            },
            base_offset: 0,
            pending_resizes: VecDeque::new(),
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
            pipe_endpoint: EndpointHandle::NULL,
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
}

pub fn window_pane_find_by_id(core: &CoreState, id: PaneId) -> *mut Pane {
    core.with_registry(|registry| {
        let Some(key) = registry.pane_key_by_id(id) else {
            return ptr::null_mut();
        };
        registry
            .pane(key)
            .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
    })
}

unsafe fn window_pane_create(window_pointer: *mut Window, sx: u32, sy: u32, history_limit: u32) -> *mut Pane {
    let mut host = [0 as c_char; 65];
    let model = (*window_pointer).model();
    let mut root = Box::new(Pane::empty());
    let pane_pointer = Box::as_mut(&mut root) as *mut Pane;
    (*pane_pointer).model = Some(model);
    (&mut *pane_pointer).set_window(&*window_pointer);
    (*pane_pointer).id = model.with_registry(|registry| registry.allocate_pane_id());
    let key = match model.with_registry(|registry| registry.try_insert_pane(root)) {
        Ok(key) => key,
        Err(_) => crate::fatalx!("failed to register pane"),
    };
    (*pane_pointer).key = Some(key);
    (*pane_pointer).resize_deadline_order = Some(allocate_owner_deadline_order(model));
    (*pane_pointer).sync_deadline_order = Some(allocate_owner_deadline_order(model));
    (*pane_pointer).scrollbar_deadline_order = Some(allocate_owner_deadline_order(model));
    window_pane_tree_insert(pane_pointer);
    (*pane_pointer).options = Box::new(OptionStore::new(Some(OptionScope::WINDOW)));
    (*pane_pointer).flags = PaneFlags::STYLECHANGED;
    (*pane_pointer).cmd_status = -1;
    (*pane_pointer).sx = sx;
    (*pane_pointer).sy = sy;
    (*pane_pointer).control_bg = None;
    (*pane_pointer).control_fg = None;
    (*pane_pointer).scrollbar_style = pane_scrollbar_style(model, OptionOwner::Pane(key));
    (*pane_pointer)
        .palette
        .update_from_options(model.state(), OptionOwner::Pane(key));
    (*pane_pointer)
        .base
        .init(sx, sy, history_limit);
    window_pane_default_cursor(pane_pointer);
    (*pane_pointer)
        .status_screen
        .init(1, 1, 0);
    if gethostname(host.as_mut_ptr(), size_of::<[c_char; 65]>()) == 0 {
        let host = host.map(|byte| byte as u8);
        (*pane_pointer)
            .base
            .set_title(crate::platform::bytes::c_string_bytes(&host), false);
    }
    pane_pointer
}

pub unsafe fn window_pane_wait_finish(pane_pointer: *mut Pane) {
    let Some(item_id) = (*pane_pointer)
        .wait_item
        .take()
    else {
        return;
    };
    let mut retval = 0;
    if (*pane_pointer)
        .flags
        .contains(PaneFlags::STATUSREADY)
    {
        if (*pane_pointer).status & 0x7f == 0 {
            retval = ((*pane_pointer).status & 0xff00) >> 8;
        } else if (((*pane_pointer).status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            retval = ((*pane_pointer).status & 0x7f) + 128;
        }
    }
    let core = (*pane_pointer)
        .model()
        .state();
    if !core
        .queue_item(item_id)
        .is_current()
    {
        return;
    }
    let client_pointer = core
        .queue_item(item_id)
        .client();
    if !client_pointer.is_null()
        && (*client_pointer)
            .session()
            .is_null()
    {
        (*client_pointer).retval = retval;
    }
    core.continue_item(item_id);
}

unsafe fn window_pane_free_modes(model: ModelHandle, pane_key: PaneKey) {
    loop {
        let id = model.with_registry(|registry| {
            let pane = registry.pane_mut(pane_key)?;
            let id = pane.current_mode_id()?;
            pane.remove_mode_from_stack(0);
            Some(id)
        });
        let Some(id) = id else { return };
        release_mode_entry(model.state(), id);
    }
}

unsafe fn window_pane_destroy(pane_pointer: *mut Pane) {
    window_pane_wait_finish(pane_pointer);
    spawn_editor_finish(&mut *pane_pointer);
    window_pane_tree_remove(pane_pointer);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::DESTROYED);
    // Parent-facing callbacks and timers must finish while the window is alive.
    window_pane_prepare_destroy(pane_pointer);
    match window_pane_request_reclaim(pane_pointer) {
        PaneLifecycleResult::Ready => window_pane_finish_destroy(pane_pointer),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

unsafe fn window_pane_prepare_destroy(pane_pointer: *mut Pane) {
    window_pane_clear_prompt(pane_pointer);
    let (model, key) = (&*pane_pointer).registry_identity();
    window_pane_free_modes(model, key);
    screen_write_clear_dirty(pane_pointer);
    drop(
        (*pane_pointer)
            .ictx
            .take(),
    );
    model.remove_deadline_owner(DeadlineOwner::Pane(key));
    (&mut *pane_pointer).clear_pending_resizes();
}

pub(super) unsafe fn window_pane_finish_destroy(pane_pointer: *mut Pane) {
    window_pane_remove_ref(pane_pointer, c"window_pane_destroy".as_ptr());
}

pub(crate) unsafe fn window_pane_reclaim_deferred(pane_pointer: *mut Pane) {
    let (model, key) = (&*pane_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.pane_pins(key))
        .expect("pane registry entry disappeared before reclaim");
    let pane_id = (*pane_pointer).id;
    crate::log_debug!("pane %{} freed ({} references)", pane_id.get(), references);
    if references != 0 {
        return;
    }
    let Some(mut owner) = model.with_registry(|registry| registry.remove_pane(key)) else {
        crate::fatalx!("failed to remove pane root");
    };
    if !ptr::eq(Box::as_ref(&owner) as *const Pane, pane_pointer.cast_const()) {
        crate::fatalx!("pane root pointer mismatch");
    }
    let parent = owner.window;
    owner
        .status_screen
        .free();
    owner
        .base
        .free();
    owner
        .border_status_line
        .expanded = None;
    drop(owner);
    if let Some(window_key) = parent {
        let destroyed = model.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .expect("pane parent storage must outlive pane")
                .destroyed
        });
        if destroyed {
            let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            match removed {
                Ok(Some(root)) => drop(root),
                Ok(None) => {}
                Err(_) => crate::fatalx!("failed to remove window root"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        crate::mux::window::tests::pending_pane_keeps_destroyed_window_storage_but_not_identity();
    }
}
