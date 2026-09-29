use super::*;

pub(super) unsafe fn window_advance_lifecycle(window_pointer: *mut Window, io: &mut IoContext<'_>) {
    loop {
        let next = match window_pending_lifecycle(window_pointer) {
            Some(pending) => pending
                .queued
                .pop_front(),
            None => None,
        };
        match next {
            Some(WindowQueuedAction::Respawn(request)) => {
                let pending = window_pending_lifecycle(window_pointer)
                    .expect("window lifecycle disappeared while advancing");
                pending.respawn = Some(request);
                pending.close = None;
                return;
            }
            Some(WindowQueuedAction::Pane {
                pane,
                action,
            }) => {
                let model = (*window_pointer).model();
                let pane_pointer = model.with_registry(|registry| {
                    let pane = registry.pane_mut(pane)?;
                    Some(pane as *mut Pane)
                });
                if let Some(pane_pointer) = pane_pointer {
                    let _ = (&mut *pane_pointer).enqueue_lifecycle(action);
                } else {
                    match action {
                        PaneCloseAction::Respawn(request) => {
                            let _ = commit_respawn_request(request, io);
                        }
                        PaneCloseAction::PipeCommand(request) => {
                            let _ = cancel_pipe_pane_request(request, io);
                        }
                        PaneCloseAction::ServerDestroy {
                            ..
                        }
                        | PaneCloseAction::Reclaim
                        | PaneCloseAction::PipeClose => {}
                    }
                }
            }
            None => {
                window_clear_pending_lifecycle(window_pointer);
                return;
            }
        }
    }
}

impl Pane {
    fn advance_lifecycle(&mut self) {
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
}

unsafe fn window_pane_finish_destroyed_lifecycle(pane_pointer: *mut Pane, io: &mut IoContext<'_>) {
    let pending = (*pane_pointer)
        .pending_lifecycle
        .take()
        .expect("destroyed pane lifecycle must remain owner-visible")
        .into_inner();
    for action in pending.queued {
        match action {
            PaneCloseAction::Respawn(request) => {
                let _ = cancel_respawn_request(request, io);
            }
            PaneCloseAction::PipeCommand(request) => {
                let _ = cancel_pipe_pane_request(request, io);
            }
            PaneCloseAction::ServerDestroy {
                ..
            }
            | PaneCloseAction::Reclaim
            | PaneCloseAction::PipeClose => {}
        }
    }
    window_pane_finish_destroy(pane_pointer);
}

fn window_pane_lifecycle_still_owned(model: ModelHandle, key: PaneKey, pane: &Pane) -> bool {
    // SAFETY: the handle names the live core; the closure only compares the registered pane.
    unsafe {
        model.with_registry(|registry| match registry.pane(key) {
            Some(registered) => ptr::eq(registered, pane),
            None => false,
        })
    }
}

/// Drive pane-owned endpoint close barriers outside the registry borrow.
pub(crate) unsafe fn window_pane_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let model = io.model_handle();
    let window_roots = model.with_registry(|registry| registry.indexed_window_pointers());
    for window in window_roots {
        window_respawn_lifecycle_step(window, io);
    }
    let panes = model.with_registry(|registry| registry.pane_pointers());
    let mut completed = Vec::new();
    for pane_pointer in panes {
        let pane = &*pane_pointer;
        let window_pointer = pane.window();
        let window_ready = window_pointer.is_null()
            || (*window_pointer)
                .pending_lifecycle
                .is_none();
        let should_open = !pane
            .flags
            .contains(PaneFlags::DESTROYED)
            && pane
                .pending_lifecycle
                .is_none()
            && window_ready;
        if should_open {
            if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
                endpoint.open(io);
            }
            if let Some(endpoint) = window_pane_pipe_endpoint(pane_pointer) {
                endpoint.open(io);
            }
        }
        if let Some(completion) = window_pane_lifecycle_step(pane_pointer, io) {
            completed.push(completion);
        }
    }
    for completion in completed {
        let PaneLifecycleCompletion {
            pane,
            close,
            release_endpoints,
            close_succeeded,
            action,
        } = completion;
        let pane_pointer = model.with_registry(|registry| {
            let pane = registry.pane_mut(pane)?;
            Some(pane as *mut Pane)
        });
        let Some(pane_pointer) = pane_pointer else {
            continue;
        };
        if release_endpoints {
            window_pane_finish_close_set(pane_pointer, close);
        }
        let mut destroyed = false;
        match action {
            PaneCloseAction::ServerDestroy {
                notify,
            } => {
                crate::app::server_fn::server_destroy_pane_after_close(pane_pointer, notify);
                destroyed = (*pane_pointer)
                    .flags
                    .contains(PaneFlags::DESTROYED);
            }
            PaneCloseAction::Reclaim => destroyed = true,
            PaneCloseAction::Respawn(request) => {
                let _ = commit_respawn_request(request, io);
            }
            PaneCloseAction::PipeClose => {
                if close_succeeded && window_pane_destroy_ready(pane_pointer) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(pane_pointer, true);
                    destroyed = (*pane_pointer)
                        .flags
                        .contains(PaneFlags::DESTROYED);
                }
            }
            PaneCloseAction::PipeCommand(request) => {
                if !close_succeeded {
                    let _ = fail_pipe_pane_close(request, io);
                } else if window_pane_destroy_ready(pane_pointer) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(pane_pointer, true);
                    destroyed = (*pane_pointer)
                        .flags
                        .contains(PaneFlags::DESTROYED);
                    let _ = complete_pipe_pane_request(request, Ok(CmdFlow::Normal), io);
                } else {
                    let _ = commit_pipe_pane_request(request, pane_pointer, io);
                }
            }
        }
        let still_owned = window_pane_lifecycle_still_owned(model, pane, &*pane_pointer);
        if still_owned && destroyed {
            window_pane_finish_destroyed_lifecycle(pane_pointer, io);
        } else if still_owned {
            (&mut *pane_pointer).advance_lifecycle();
        }
    }
}
