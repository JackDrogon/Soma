use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneLifecycleResult {
    Ready,
    Pending,
    Busy,
}

pub(super) enum PaneCloseAction {
    ServerDestroy {
        notify: bool,
    },
    Reclaim,
    Respawn(OwnedRespawnRequest),
    PipeClose,
    PipeCommand(OwnedPipePaneRequest),
}

pub(super) struct PaneCloseSet {
    pub(super) pane: EndpointHandle,
    pub(super) pipe: EndpointHandle,
    pub(super) started: bool,
    pub(super) failure_reported: bool,
}

impl PaneCloseSet {
    fn from_owner(pane: &Pane) -> Self {
        Self {
            pane: pane.endpoint,
            pipe: pane.pipe_endpoint,
            started: false,
            failure_reported: false,
        }
    }

    fn pipe_from_owner(pane: &Pane) -> Self {
        Self {
            pane: EndpointHandle::NULL,
            pipe: pane.pipe_endpoint,
            started: false,
            failure_reported: false,
        }
    }

    fn pointers(&self) -> Vec<*mut NativeEndpoint> {
        [
            self.pane
                .get(),
            self.pipe
                .get(),
        ]
        .into_iter()
        .filter(|endpoint| !endpoint.is_null())
        .collect()
    }
}

impl PaneCloseAction {
    pub(super) fn close_set(&self, pane: &Pane) -> PaneCloseSet {
        match self {
            Self::PipeClose | Self::PipeCommand(_) => PaneCloseSet::pipe_from_owner(pane),
            Self::ServerDestroy {
                ..
            }
            | Self::Reclaim
            | Self::Respawn(_) => PaneCloseSet::from_owner(pane),
        }
    }
}

pub(super) struct PanePendingLifecycle {
    pub(super) pane: PaneKey,
    pub(super) close: Option<PaneCloseSet>,
    pub(super) action: Option<PaneCloseAction>,
    pub(super) queued: VecDeque<PaneCloseAction>,
}

pub(super) struct PaneLifecycleCompletion {
    pub(super) pane: PaneKey,
    pub(super) close: PaneCloseSet,
    pub(super) release_endpoints: bool,
    pub(super) close_succeeded: bool,
    pub(super) action: PaneCloseAction,
}

struct WindowCloseOwner {
    pane: PaneKey,
    close: PaneCloseSet,
}

pub(super) struct WindowCloseSet {
    owners: Vec<WindowCloseOwner>,
    pub(super) started: bool,
}

impl WindowCloseSet {
    pub(super) fn pointers(&self) -> Vec<*mut NativeEndpoint> {
        self.owners
            .iter()
            .flat_map(|owner| {
                owner
                    .close
                    .pointers()
            })
            .collect()
    }
}

pub(super) enum WindowQueuedAction {
    Pane {
        pane: PaneKey,
        action: PaneCloseAction,
    },
    Respawn(OwnedRespawnRequest),
}

pub(super) struct WindowPendingLifecycle {
    pub(super) window: WindowKey,
    pub(super) close: Option<WindowCloseSet>,
    pub(super) respawn: Option<OwnedRespawnRequest>,
    pub(super) queued: VecDeque<WindowQueuedAction>,
}

pub(super) unsafe fn window_pending_lifecycle<'a>(
    window: *mut Window,
) -> Option<&'a mut WindowPendingLifecycle> {
    (*window)
        .pending_lifecycle
        .as_deref_mut()
}

pub(super) unsafe fn window_clear_pending_lifecycle(window: *mut Window) {
    let pending = (*window)
        .pending_lifecycle
        .take();
    if pending.is_some() {
        drop(pending);
        window_remove_ref(window, c"window lifecycle".as_ptr());
    }
}

pub(super) unsafe fn window_pane_request_reclaim(pane_pointer: *mut Pane) -> PaneLifecycleResult {
    let action = PaneCloseAction::Reclaim;
    let (window, pane_key) = {
        let pane = &*pane_pointer;
        (
            pane.window(),
            pane.key
                .expect("registered pane must have a key"),
        )
    };
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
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

pub(crate) unsafe fn window_pane_request_server_destroy(
    pane_pointer: *mut Pane,
    notify: bool,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::ServerDestroy {
        notify,
    };
    let (window, pane_key) = {
        let pane = &*pane_pointer;
        (
            pane.window(),
            pane.key
                .expect("registered pane must have a key"),
        )
    };
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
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

pub(crate) unsafe fn window_pane_request_pipe_close(pane_pointer: *mut Pane) -> PaneLifecycleResult {
    if (*pane_pointer)
        .pending_lifecycle
        .is_some()
    {
        return PaneLifecycleResult::Pending;
    }
    (&mut *pane_pointer).enqueue_lifecycle(PaneCloseAction::PipeClose)
}

pub(crate) unsafe fn window_pane_request_pipe_command(
    pane_pointer: *mut Pane,
    request: OwnedPipePaneRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::PipeCommand(request);
    let (window, pane_key) = {
        let pane = &*pane_pointer;
        (
            pane.window(),
            pane.key
                .expect("registered pane must have a key"),
        )
    };
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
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

impl Pane {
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

pub(super) unsafe fn window_pane_finish_close_set(pane_pointer: *mut Pane, close: PaneCloseSet) {
    let pane_endpoint = close
        .pane
        .get();
    let pipe_endpoint = close
        .pipe
        .get();
    if !pane_endpoint.is_null() {
        if (*pane_pointer)
            .endpoint
            .get()
            == pane_endpoint
        {
            (*pane_pointer).endpoint = EndpointHandle::NULL;
        }
        drop(Box::from_raw(pane_endpoint));
    }
    if !pipe_endpoint.is_null() && pipe_endpoint != pane_endpoint {
        crate::runtime::probe::observe_pipe_before_drop(
            (*pane_pointer)
                .id
                .get(),
            || window_pane_pipe_queue(pane_pointer),
        );
        if (*pane_pointer)
            .pipe_endpoint
            .get()
            == pipe_endpoint
        {
            (*pane_pointer).pipe_endpoint = EndpointHandle::NULL;
        }
        drop(Box::from_raw(pipe_endpoint));
    }
}

pub(super) unsafe fn window_pane_lifecycle_step(
    pane_pointer: *mut Pane,
    io: &mut IoContext<'_>,
) -> Option<PaneLifecycleCompletion> {
    let Some(pending) = (*pane_pointer)
        .pending_lifecycle
        .as_mut()
    else {
        return None;
    };
    if (*pane_pointer).key != Some(pending.pane) {
        crate::fatalx!("pane lifecycle key mismatch");
    }
    let close = pending
        .close
        .as_mut()
        .expect("active pane lifecycle must retain its close set");
    let endpoints = close.pointers();
    let step = if close.started {
        poll_close_set(io, &endpoints)
    } else {
        close.started = true;
        begin_close_set(io, &endpoints)
    };
    let (release_endpoints, close_succeeded) = match step {
        Ok(CoreStep::Complete) => (true, true),
        Ok(CoreStep::Pending(_)) => return None,
        Err(error) => {
            if !close.failure_reported {
                eprintln!("pane endpoint close failed: {error:?}");
                close.failure_reported = true;
            }
            if !matches!(
                pending
                    .action
                    .as_ref(),
                Some(PaneCloseAction::PipeClose | PaneCloseAction::PipeCommand(_))
            ) {
                return None;
            }
            match error {
                EndpointCloseError::ContinuationRegistration(_) => (false, false),
                EndpointCloseError::NullEndpoint
                | EndpointCloseError::InvalidState
                | EndpointCloseError::Resource(_) => return None,
            }
        }
    };
    let close = pending
        .close
        .take()
        .expect("completed pane lifecycle lost its close set");
    let action = pending
        .action
        .take()
        .expect("completed pane lifecycle lost its action");
    Some(PaneLifecycleCompletion {
        pane: pending.pane,
        close,
        release_endpoints,
        close_succeeded,
        action,
    })
}

pub(super) unsafe fn window_close_set(window_pointer: *mut Window) -> WindowCloseSet {
    let mut owners = Vec::new();
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        owners.push(WindowCloseOwner {
            pane: (*pane_pointer)
                .key
                .expect("registered pane must have a key"),
            close: PaneCloseSet::from_owner(&*pane_pointer),
        });
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    WindowCloseSet {
        owners,
        started: false,
    }
}

pub(super) unsafe fn window_finish_close_set(window_pointer: *mut Window, close: WindowCloseSet) {
    let model = (*window_pointer).model();
    for owner in close.owners {
        let pane_pointer = model.with_registry(|registry| {
            let pane = registry.pane_mut(owner.pane)?;
            Some(pane as *mut Pane)
        });
        if let Some(pane_pointer) = pane_pointer {
            window_pane_finish_close_set(pane_pointer, owner.close);
        }
    }
}

pub(super) unsafe fn window_has_pending_pane_lifecycle(window_pointer: *mut Window) -> bool {
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .pending_lifecycle
            .is_some()
        {
            return true;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    false
}
