use super::*;

pub(crate) unsafe fn window_pane_handle_scrollbar_due(pane_pointer: *mut Pane, due: DueDeadline) {
    let Some(key) = (*pane_pointer).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
        return;
    }
    (*pane_pointer).sb_auto_hover = 0;
    window_pane_scrollbar_hide(pane_pointer);
}

impl Pane {
    fn scrollbar_auto_hide(&self) -> i32 {
        // SAFETY: a pane with a parent resolves to that live window for this flag read.
        let window = unsafe { &*self.window() };
        (window.sb == PANE_SCROLLBARS_MODAL || window.sb == PANE_SCROLLBARS_AUTOHIDE) as i32
    }
}

pub unsafe fn window_pane_scrollbar_overlay_visible(pane_pointer: *mut Pane) -> i32 {
    (window_pane_scrollbar_overlay(pane_pointer) != 0 && window_pane_scrollbar_visible(pane_pointer) != 0) as i32
}

pub unsafe fn window_pane_scrollbar_redraw(pane_pointer: *mut Pane) {
    if window_pane_scrollbar_visible(pane_pointer) == 0 {
        return;
    }
    if window_pane_scrollbar_overlay_visible(pane_pointer) != 0 {
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
        return;
    }
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAWSCROLLBAR);
}

unsafe fn window_pane_scrollbar_redraw_visibility(pane_pointer: *mut Pane) {
    let window_pointer = (&*pane_pointer).window();
    redraw_invalidate_scene(window_pointer);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    server_redraw_window(window_pointer);
}

pub unsafe fn window_pane_show_scrollbar(pane: *mut Pane) -> i32 {
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    if pane_ref
        .base
        .saved_grid
        .is_some()
    {
        return 0;
    }
    let active_pointer = window.active();
    if window.flags & WINDOW_ZOOMED != 0 && !active_pointer.is_null() {
        let active_pane = &*active_pointer;
        if let Some(descriptor) = active_pane.current_mode_descriptor()
            && descriptor.flags & WINDOW_MODE_HIDE_SCROLLBARS != 0
        {
            return 0;
        }
    }
    if window.sb == PANE_SCROLLBARS_ALWAYS
        || window.sb == PANE_SCROLLBARS_AUTOHIDE
        || window.sb == PANE_SCROLLBARS_MODAL && window_pane_mode(pane) != WINDOW_PANE_NO_MODE
    {
        return 1;
    }
    0
}

pub unsafe fn window_pane_scrollbar_reserve(pane: *mut Pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    let window = &*(&*pane).window();
    (window.sb == PANE_SCROLLBARS_ALWAYS) as i32
}

pub unsafe fn window_pane_scrollbar_overlay(pane: *mut Pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    (&*pane).scrollbar_auto_hide()
}

pub unsafe fn window_pane_scrollbar_visible(pane: *mut Pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    if (&*pane).scrollbar_auto_hide() == 0 {
        return 1;
    }
    (*pane).sb_auto_visible
}

pub unsafe fn window_pane_scrollbar_start_timer(pane: *mut Pane) {
    let auto_hide = (&*pane).scrollbar_auto_hide();
    if auto_hide == 0 || (*pane).sb_auto_visible == 0 {
        return;
    }
    let pane_ref = &*pane;
    let model = pane_ref.model();
    let window_owner = OptionOwner::Window(
        pane_ref
            .window_key()
            .expect("registered pane has no parent window"),
    );
    let delay_milliseconds = option_number(model.state(), window_owner, b"pane-scrollbars-timeout") as u32;
    let pane_key = pane_ref
        .key
        .expect("registered pane has no model key");
    let deadline_order = pane_ref
        .scrollbar_deadline_order
        .expect("registered pane has no scrollbar deadline order");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay_milliseconds));
    if model
        .try_arm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar, deadline_order, deadline)
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}

pub unsafe fn window_pane_scrollbar_show(pane: *mut Pane, start_timer: i32) {
    if (&*pane).scrollbar_auto_hide() == 0 || window_pane_show_scrollbar(pane) == 0 {
        return;
    }
    let changed = (*pane).sb_auto_visible == 0;
    if changed {
        (*pane).sb_auto_visible = 1;
    }
    let model = (*pane).model();
    let pane_key = (*pane)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar);
    if start_timer != 0 {
        window_pane_scrollbar_start_timer(pane);
    }
    if changed {
        window_pane_scrollbar_redraw_visibility(pane);
    }
}

pub unsafe fn window_pane_scrollbar_hide(pane: *mut Pane) {
    let model = (*pane).model();
    let pane_key = (*pane)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar);
    (*pane).sb_auto_hover = 0;
    if (*pane).sb_auto_visible == 0 {
        return;
    }
    (*pane).sb_auto_visible = 0;
    window_pane_scrollbar_redraw_visibility(pane);
}
