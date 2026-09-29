use super::*;

pub(crate) unsafe fn window_pane_request_respawn(
    pane_pointer: *mut Pane,
    request: OwnedRespawnRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::Respawn(request);
    let (window, pane_key) = {
        let pane = &*pane_pointer;
        (
            pane.window(),
            pane.key
                .expect("registered pane must have a key"),
        )
    };
    if let Some(pending) = window_pending_lifecycle(window) {
        pending
            .queued
            .push_back(WindowQueuedAction::Pane {
                pane: pane_key,
                action,
            });
        return PaneLifecycleResult::Pending;
    }
    (&mut *pane_pointer).enqueue_lifecycle(action)
}

pub(crate) unsafe fn window_pane_respawn_needs_close(pane_pointer: *mut Pane) -> bool {
    let pane = &*pane_pointer;
    if pane
        .pending_lifecycle
        .is_some()
        || !pane
            .endpoint
            .get()
            .is_null()
        || !pane
            .pipe_endpoint
            .get()
            .is_null()
    {
        return true;
    }
    let window_pointer = pane.window();
    if window_pointer.is_null() {
        return false;
    }
    (&*window_pointer)
        .pending_lifecycle
        .is_some()
}

pub(crate) unsafe fn window_respawn_needs_close(window_pointer: *mut Window) -> bool {
    if (*window_pointer)
        .pending_lifecycle
        .is_some()
    {
        return true;
    }
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .pending_lifecycle
            .is_some()
            || !(*pane_pointer)
                .endpoint
                .get()
                .is_null()
            || !(*pane_pointer)
                .pipe_endpoint
                .get()
                .is_null()
        {
            return true;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    false
}

pub(crate) unsafe fn window_request_respawn(window_pointer: *mut Window, request: OwnedRespawnRequest) {
    if let Some(pending) = window_pending_lifecycle(window_pointer) {
        pending
            .queued
            .push_back(WindowQueuedAction::Respawn(request));
        return;
    }
    window_add_ref(window_pointer, c"window lifecycle".as_ptr());
    (*window_pointer).pending_lifecycle = Some(Box::new(WindowPendingLifecycle {
        window: (*window_pointer)
            .key
            .expect("registered window must have a key"),
        close: None,
        respawn: Some(request),
        queued: VecDeque::new(),
    }));
}

pub(super) unsafe fn window_respawn_lifecycle_step(window_pointer: *mut Window, io: &mut IoContext<'_>) {
    let Some(pending) = window_pending_lifecycle(window_pointer) else {
        return;
    };
    if (*window_pointer).key != Some(pending.window) {
        crate::fatalx!("window lifecycle key mismatch");
    }
    if pending
        .respawn
        .is_none()
        || window_has_pending_pane_lifecycle(window_pointer)
    {
        return;
    }
    if pending
        .close
        .is_none()
    {
        pending.close = Some(window_close_set(window_pointer));
    }
    let close = pending
        .close
        .as_mut()
        .expect("window respawn must retain its close set");
    let endpoints = close.pointers();
    let step = if close.started {
        poll_close_set(io, &endpoints)
    } else {
        close.started = true;
        begin_close_set(io, &endpoints)
    };
    let Ok(CoreStep::Complete) = step else {
        return;
    };
    let close = pending
        .close
        .take()
        .expect("completed window lifecycle lost its close set");
    let request = pending
        .respawn
        .take()
        .expect("completed window lifecycle lost its respawn request");
    window_finish_close_set(window_pointer, close);
    let _ = commit_respawn_request(request, io);
    window_advance_lifecycle(window_pointer, io);
}
