use super::*;

impl CoreState {
    pub(super) fn advance_window_lifecycle(&self, key: WindowKey, io: &mut IoContext<'_>) {
        loop {
            let next = self.with_registry_mut(|registry| {
                registry
                    .window_mut(key)?
                    .pending_lifecycle
                    .as_mut()?
                    .queued
                    .pop_front()
            });
            match next {
                Some(WindowQueuedAction::Respawn(request)) => {
                    self.with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(key)
                            .expect("lifecycle window disappeared");
                        let pending = window
                            .pending_lifecycle
                            .as_mut()
                            .expect("window lifecycle disappeared while advancing");
                        pending.respawn = Some(request);
                        pending.close = None;
                    });
                    return;
                }
                Some(WindowQueuedAction::Pane {
                    pane,
                    action,
                }) => {
                    let unqueued = self.with_registry_mut(|registry| match registry.pane_mut(pane) {
                        Some(pane) => {
                            pane.enqueue_lifecycle(action);
                            None
                        }
                        None => Some(action),
                    });
                    if let Some(action) = unqueued {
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
                    self.clear_window_lifecycle(key);
                    return;
                }
            }
        }
    }
}

impl IoContext<'_> {
    /// Drives pane-owned endpoint close barriers without keeping registry borrows across effects.
    pub(crate) fn dispatch_pane_lifecycle(&mut self) {
        let core = self.core();
        let windows = core
            .windows()
            .keys();
        for window in windows {
            core.step_window_respawn(window, self);
        }
        let panes = core.with_registry(|registry| {
            registry
                .pane_storage_keys()
                .collect::<Vec<_>>()
        });
        let mut completed = Vec::with_capacity(panes.len());
        for pane_key in panes {
            core.with_registry_mut(|registry| {
                let Some(pane) = registry.pane(pane_key) else { return };
                let window_ready = match pane.window_key() {
                    Some(window) => registry
                        .window_storage(window)
                        .expect("pane parent disappeared")
                        .pending_lifecycle
                        .is_none(),
                    None => true,
                };
                let should_open = !pane
                    .flags
                    .contains(PaneFlags::DESTROYED)
                    && pane
                        .pending_lifecycle
                        .is_none()
                    && window_ready;
                if !should_open {
                    return;
                }
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("opening pane disappeared");
                for endpoint in [&mut pane.endpoint, &mut pane.pipe_endpoint]
                    .into_iter()
                    .flatten()
                {
                    endpoint.open(self);
                }
            });
            if let Some(completion) = Panes::new(core).step_pane_lifecycle(pane_key, self) {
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
            if !core.with_registry(|registry| {
                registry
                    .pane(pane)
                    .is_some()
            }) {
                continue;
            }
            if release_endpoints {
                Panes::new(core).finish_pane_close_set(close);
            }
            let mut destroyed = false;
            let mut check_destroyed = false;
            match action {
                PaneCloseAction::ServerDestroy {
                    notify,
                } => {
                    crate::app::server_actions::ServerActions::new(core).destroy_pane_after_close(pane, notify);
                    check_destroyed = true;
                }
                PaneCloseAction::Reclaim => destroyed = true,
                PaneCloseAction::Respawn(request) => {
                    let _ = commit_respawn_request(request, self);
                }
                PaneCloseAction::PipeClose => {
                    if close_succeeded
                        && core.with_registry(|registry| {
                            registry
                                .pane(pane)
                                .is_some_and(Pane::is_destroy_ready)
                        })
                    {
                        crate::app::server_actions::ServerActions::new(core)
                            .destroy_pane_after_close(pane, true);
                        check_destroyed = true;
                    }
                }
                PaneCloseAction::PipeCommand(request) => {
                    if !close_succeeded {
                        let _ = fail_pipe_pane_close(request, self);
                    } else if core.with_registry(|registry| {
                        registry
                            .pane(pane)
                            .is_some_and(Pane::is_destroy_ready)
                    }) {
                        crate::app::server_actions::ServerActions::new(core)
                            .destroy_pane_after_close(pane, true);
                        check_destroyed = true;
                        let _ = complete_pipe_pane_request(request, Ok(CmdFlow::Normal), self);
                    } else {
                        let _ = commit_pipe_pane_request(request, pane, self);
                    }
                }
            }
            let must_finish_destroy = core.with_registry_mut(|registry| {
                let pane = registry.pane_mut(pane)?;
                destroyed |= check_destroyed
                    && pane
                        .flags
                        .contains(PaneFlags::DESTROYED);
                if !destroyed {
                    pane.advance_lifecycle();
                }
                Some(destroyed)
            });
            if must_finish_destroy == Some(true) {
                Panes::new(core).finish_destroyed_pane_lifecycle(pane, self);
            }
        }
    }
}
