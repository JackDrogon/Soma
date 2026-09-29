use super::*;

pub unsafe fn window_find_by_id_str(core: &CoreState, value: *const c_char) -> *mut Window {
    if *value != b'@' as c_char {
        return ptr::null_mut();
    }
    let Ok(id) = strtonum(c_string_slice!(value.add(1)), 0, u32::MAX.into()) else {
        return ptr::null_mut();
    };
    window_find_by_id(core, WindowId::new(id as u32))
}

pub(crate) fn window_empty() -> Window {
    Window {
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
        saved_layout_root: None,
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

pub unsafe fn window_find_by_id(core: &CoreState, id: WindowId) -> *mut Window {
    core.with_registry(|registry| {
        let Some(key) = registry.window_key_by_id(id) else {
            return ptr::null_mut();
        };
        registry
            .window(key)
            .map_or(ptr::null_mut(), |window| ptr::from_ref(window).cast_mut())
    })
}

pub unsafe fn window_update_activity(window: *mut Window) {
    gettimeofday(&raw mut (*window).activity_time, NULL);
    alerts_queue(window, WINDOW_ACTIVITY);
}

pub unsafe fn window_create(
    model: ModelHandle,
    sx: u32,
    sy: u32,
    mut xpixel: u32,
    mut ypixel: u32,
) -> *mut Window {
    if xpixel == 0 {
        xpixel = DEFAULT_XPIXEL as u32;
    }
    if ypixel == 0 {
        ypixel = DEFAULT_YPIXEL as u32;
    }
    let mut root = Box::new(window_empty());
    root.model = Some(model);
    root.layout
        .model = Some(model);
    root.id = model.with_registry(|registry| registry.allocate_window_id());
    let window = Box::as_mut(&mut root) as *mut Window;
    let key = match model.with_registry(|registry| registry.try_insert_window(root)) {
        Ok(key) => key,
        Err(_) => crate::fatalx!("failed to register window"),
    };
    {
        let window = &mut *window;
        window.key = Some(key);
        window.silence_deadline_order = Some(allocate_owner_deadline_order(model));
        window.name_deadline_order = Some(allocate_owner_deadline_order(model));
        window.offset_deadline_order = Some(allocate_owner_deadline_order(model));
        window.set_active(None);
        window.lastlayout = -1;
        window.set_layout_root(None);
        window.sx = sx;
        window.sy = sy;
        window.manual_sx = sx;
        window.manual_sy = sy;
        window.xpixel = xpixel;
        window.ypixel = ypixel;
        window.options = Box::new(OptionStore::new(Some(OptionScope::WINDOW)));
    }
    // The lookup reborrows the window, so it cannot run under the mutable borrow above.
    let owner = (*window).option_owner();
    (*window).sb = option_number(model.state(), owner, b"pane-scrollbars") as i32;
    (*window).sb_pos = option_number(model.state(), owner, b"pane-scrollbars-position") as i32;
    windows_insert(window);
    if gettimeofday(&raw mut (*window).creation_time, NULL) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
    }
    window_update_activity(window);
    crate::log_debug!(
        "window_create: @{} create {}x{} ({}x{})",
        (*window)
            .id
            .get(),
        sx,
        sy,
        (*window).xpixel,
        (*window).ypixel,
    );
    window
}

pub(super) unsafe fn window_destroy(window: *mut Window) {
    let (model, key) = {
        let window = &*window;
        let model = window.model();
        let key = window
            .key
            .expect("registered window must have a key");
        (model, key)
    };
    if (*window)
        .pending_lifecycle
        .is_some()
    {
        crate::fatalx!("destroying window with pending lifecycle");
    }
    crate::log_debug!(
        "window @{} destroyed ({} references)",
        (*window)
            .id
            .get(),
        window_reference_count(window),
    );
    window_unzoom(window, 0);
    windows_remove(window);
    (&mut *window).clear_layout(false);
    if let Some(saved_root) = (*window).saved_layout_root() {
        let mut detached_panes = Vec::new();
        (*window)
            .layout
            .remove_subtree(saved_root, false, &mut detached_panes);
        (*window).set_saved_layout_root(None);
    }
    menu_destroy(window);
    window_destroy_panes(window);
    model.remove_deadline_owner(DeadlineOwner::Window(key));
    (*window).destroyed = true;
    let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(key));
    match removed {
        Ok(Some(root)) => drop(root),
        Ok(None) => {}
        Err(_) => crate::fatalx!("failed to remove window root"),
    }
}

pub unsafe fn window_add_ref(window_pointer: *mut Window, source: *const i8) {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = (&*window_pointer).model_for_key(key);
    let pinned = model.with_registry(|registry| {
        registry
            .pin_window(key)
            .is_ok()
    });
    if !pinned {
        crate::fatalx!("failed to pin window");
    }
    let references = window_reference_count(window_pointer);
    crate::log_debug!(
        "window_add_ref: @{} {}, now {}",
        (*window_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        references
    );
}

pub(crate) unsafe fn window_reference_count(window_pointer: *mut Window) -> usize {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = (&*window_pointer).model_for_key(key);
    let Some(references) = model.with_registry(|registry| registry.window_usage(key)) else {
        crate::fatalx!("invalid window reference count");
    };
    references.links + references.pins
}

pub unsafe fn window_remove_ref(window_pointer: *mut Window, source: *const i8) {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = (&*window_pointer).model_for_key(key);
    if window_reference_count(window_pointer) == 1 {
        events_fire(Notification::WindowClosed(NotificationData::for_window(&mut *window_pointer)));
    }
    let remaining = model.with_registry(|registry| {
        if registry
            .unpin_window(key)
            .is_err()
        {
            return None;
        }
        registry
            .window_usage(key)
            .map(|usage| usage.links + usage.pins)
    });
    let Some(remaining) = remaining else {
        crate::fatalx!("failed to unpin window");
    };
    crate::log_debug!(
        "window_remove_ref: @{} {}, now {}",
        (*window_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        remaining
    );
    if remaining == 0 {
        window_destroy(window_pointer);
    }
}

pub unsafe fn window_set_name(window_pointer: *mut Window, new_name: *const i8, untrusted: i32) {
    let Some(name) = clean_name(c_string_slice!(new_name), untrusted != 0) else {
        return;
    };
    let window = &mut *window_pointer;
    let previous_name = mem::replace(&mut window.name, name);
    window_fire_renamed(window_pointer, &previous_name);
}
