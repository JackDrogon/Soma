use super::*;
use smallvec::SmallVec;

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
    pub(super) pane: PaneKey,
    close_pty: bool,
    close_pipe: bool,
    pub(super) started: bool,
    pub(super) failure_reported: bool,
}

impl PaneCloseSet {
    pub(super) fn from_owner(pane: &Pane) -> Self {
        Self {
            pane: pane.model_key(),
            close_pty: pane
                .endpoint
                .is_some(),
            close_pipe: pane
                .pipe_endpoint
                .is_some(),
            started: false,
            failure_reported: false,
        }
    }

    fn pipe_from_owner(pane: &Pane) -> Self {
        Self {
            pane: pane.model_key(),
            close_pty: false,
            close_pipe: pane
                .pipe_endpoint
                .is_some(),
            started: false,
            failure_reported: false,
        }
    }

    pub(super) fn step(&mut self, io: &mut IoContext<'_>) -> Result<CoreStep, EndpointCloseError> {
        let mut started = self.started;
        let result = advance_close_barrier(io, std::slice::from_ref(self), &mut started);
        self.started = started;
        result
    }

    pub(super) fn take_closed_endpoints(&self, pane: &mut Pane) -> [Option<NativeEndpoint>; 2] {
        let pane_endpoint = if self.close_pty {
            pane.endpoint
                .take()
        } else {
            None
        };
        let pipe_endpoint = if self.close_pipe {
            crate::runtime::probe::observe_pipe_before_drop(
                pane.id
                    .get(),
                || pane.pipe_queue(),
            );
            pane.pipe_endpoint
                .take()
        } else {
            None
        };
        [pane_endpoint, pipe_endpoint]
    }
}

fn advance_close_barrier(
    io: &mut IoContext<'_>,
    owners: &[PaneCloseSet],
    started: &mut bool,
) -> Result<CoreStep, EndpointCloseError> {
    // Endpoint retirement only touches IoResources, so owners can retain their fields throughout the barrier.
    io.core()
        .with_registry_mut(|registry| {
            let mut ordered = SmallVec::<[_; 8]>::with_capacity(owners.len() * 2);
            for pane in registry.panes_mut() {
                let Some((order, owner)) = owners
                    .iter()
                    .enumerate()
                    .find(|(_, owner)| owner.pane == pane.model_key())
                else {
                    continue;
                };
                for (slot, (close, endpoint)) in [
                    (
                        owner.close_pty,
                        pane.endpoint
                            .as_mut(),
                    ),
                    (
                        owner.close_pipe,
                        pane.pipe_endpoint
                            .as_mut(),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    if close && let Some(endpoint) = endpoint {
                        ordered.push((order, slot, endpoint));
                    }
                }
            }
            // Registry storage order differs from window pane order; each owner closes its PTY before its pipe.
            ordered.sort_unstable_by_key(|(order, slot, _)| (*order, *slot));
            let mut endpoints: SmallVec<[&mut NativeEndpoint; 8]> = ordered
                .into_iter()
                .map(|(_, _, endpoint)| endpoint)
                .collect();
            if *started {
                poll_close_set(io, &mut endpoints)
            } else {
                *started = true;
                begin_close_set(io, &mut endpoints)
            }
        })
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

pub(super) struct WindowCloseSet {
    owners: Vec<PaneCloseSet>,
    pub(super) started: bool,
}

impl WindowCloseSet {
    pub(super) fn new(owners: Vec<PaneCloseSet>) -> Self {
        Self {
            owners,
            started: false,
        }
    }

    pub(super) fn step(&mut self, io: &mut IoContext<'_>) -> Result<CoreStep, EndpointCloseError> {
        advance_close_barrier(io, &self.owners, &mut self.started)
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

pub(crate) fn window_pane_request_server_destroy(
    core: &CoreState,
    key: PaneKey,
    notify: bool,
) -> PaneLifecycleResult {
    Panes::new(core).enqueue_pane_lifecycle(
        key,
        PaneCloseAction::ServerDestroy {
            notify,
        },
    )
}

pub(crate) fn window_pane_request_pipe_close(core: &CoreState, key: PaneKey) -> PaneLifecycleResult {
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("pipe pane disappeared");
        if pane
            .pending_lifecycle
            .is_some()
        {
            return PaneLifecycleResult::Pending;
        }
        pane.enqueue_lifecycle(PaneCloseAction::PipeClose)
    })
}

pub(crate) fn window_pane_request_pipe_command(
    core: &CoreState,
    key: PaneKey,
    request: OwnedPipePaneRequest,
) -> PaneLifecycleResult {
    Panes::new(core).enqueue_pane_lifecycle(key, PaneCloseAction::PipeCommand(request))
}

impl CoreState {
    pub(super) fn release_window(&self, key: WindowKey, source: &[u8]) {
        let (id, references) = self.with_registry(|registry| {
            let references = registry
                .window_registry()
                .window_references(key);
            let window = registry
                .window(key)
                .expect("released window disappeared");
            (window.id, references)
        });
        // The existing pin keeps storage alive. Notifications run before unpinning,
        // with no registry borrow held; teardown happens only once both links and pins are zero.
        if references == 1 {
            self.events()
                .fire(Notification::WindowClosed(NotificationData::for_window(self, key)));
        }
        let remaining = self.with_registry_mut(|registry| {
            registry
                .unpin_window(key)
                .expect("failed to unpin window");
            registry
                .window_registry()
                .window_references(key)
        });
        crate::log_debug!("window_remove_ref: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
        if remaining == 0 {
            self.windows()
                .destroy_window(key);
        }
    }

    pub(super) fn clear_window_lifecycle(&self, key: WindowKey) {
        let pending = self.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("lifecycle window disappeared")
                .pending_lifecycle
                .take()
        });
        if pending.is_some() {
            drop(pending);
            self.release_window(key, b"window lifecycle");
        }
    }
}

impl CoreState {
    pub(super) fn finish_window_close_set(&self, close: WindowCloseSet) {
        for owner in close.owners {
            if self.with_registry(|registry| {
                registry
                    .pane(owner.pane)
                    .is_some()
            }) {
                Panes::new(self).finish_pane_close_set(owner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::model::ModelRegistry;

    mod barriers {
        use super::*;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        /// A registered pane in a window with independently opened PTY and pipe endpoints.
        fn open_pane(io: &mut IoContext<'_>, window: WindowKey) -> (PaneKey, [UnixStream; 2]) {
            let (pty_socket, pty_peer) = UnixStream::pair().expect("PTY socket");
            let (pipe_socket, pipe_peer) = UnixStream::pair().expect("pipe socket");
            for peer in [&pty_peer, &pipe_peer] {
                peer.set_read_timeout(Some(Duration::from_secs(1)))
                    .expect("bounded peer read");
            }
            let mut pane = Box::new(Pane::empty());
            pane.id = io
                .core()
                .with_registry_mut(|registry| registry.allocate_pane_id());
            pane.window = Some(window);
            pane.model = Some(
                io.core()
                    .handle(),
            );
            pane.endpoint =
                Some(NativeEndpoint::create(pty_socket.into(), ModelLink::Pane(pane.id), true, true));
            pane.pipe_endpoint =
                Some(NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(pane.id), true, true));
            pane.endpoint_mut()
                .expect("PTY endpoint")
                .open(io);
            pane.pipe_endpoint_mut()
                .expect("pipe endpoint")
                .open(io);
            for endpoint in [pane.endpoint(), pane.pipe_endpoint()] {
                assert!(
                    endpoint
                        .expect("opened endpoint")
                        .source()
                        .is_some()
                );
            }
            let key = io
                .core()
                .with_registry_mut(|registry| {
                    let key = registry
                        .try_insert_pane(pane)
                        .unwrap_or_else(|_| panic!("pane registry"));
                    registry
                        .pane_mut(key)
                        .expect("registered pane")
                        .key = Some(key);
                    registry
                        .window_mut(window)
                        .expect("parent window")
                        .panes
                        .push(key);
                    key
                });
            (key, [pty_peer, pipe_peer])
        }

        /// Given two panes with PTY and pipe endpoints, when closing their window, then all retire before release.
        #[test]
        fn window_close_set_retires_every_endpoint_before_release() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_core();
                let window = core.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()))
                });
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (first, mut first_peers) = open_pane(&mut driver.io_context(), window);
                let (second, mut second_peers) = open_pane(&mut driver.io_context(), window);
                let mut close = root.with_registry(|registry| {
                    WindowCloseSet::new(vec![
                        PaneCloseSet::from_owner(
                            registry
                                .pane(first)
                                .expect("first pane"),
                        ),
                        PaneCloseSet::from_owner(
                            registry
                                .pane(second)
                                .expect("second pane"),
                        ),
                    ])
                });

                // When
                assert_eq!(
                    close
                        .step(&mut driver.io_context())
                        .expect("window close barrier"),
                    CoreStep::Complete
                );
                assert_eq!(
                    close
                        .step(&mut driver.io_context())
                        .expect("completed window close barrier"),
                    CoreStep::Complete
                );

                // Then
                for peer in first_peers
                    .iter_mut()
                    .chain(second_peers.iter_mut())
                {
                    assert_eq!(
                        peer.read(&mut [0; 1])
                            .expect("closed peer read"),
                        0
                    );
                }
                root.with_registry(|registry| {
                    for key in [first, second] {
                        let pane = registry
                            .pane(key)
                            .expect("retained pane");
                        for endpoint in [pane.endpoint(), pane.pipe_endpoint()] {
                            let endpoint = endpoint.expect("endpoint retained until release");
                            assert!(
                                endpoint
                                    .descriptor()
                                    .is_none(),
                                "descriptor survived close barrier"
                            );
                        }
                    }
                });
                root.finish_window_close_set(close);
                root.with_registry(|registry| {
                    for key in [first, second] {
                        let pane = registry
                            .pane(key)
                            .expect("retained pane");
                        assert!(
                            pane.endpoint()
                                .is_none(),
                            "PTY endpoint survived release"
                        );
                        assert!(
                            pane.pipe_endpoint()
                                .is_none(),
                            "pipe endpoint survived release"
                        );
                    }
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given an open PTY and pipe, when closing only the pipe, then the pipe reaches EOF and the PTY stays open.
        #[test]
        fn pipe_close_set_keeps_the_pty_open() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_core();
                let window = core.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()))
                });
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, [mut pty_peer, mut pipe_peer]) = open_pane(&mut driver.io_context(), window);
                pty_peer
                    .set_nonblocking(true)
                    .expect("nonblocking PTY peer");
                let mut close = root.with_registry(|registry| {
                    PaneCloseAction::PipeClose.close_set(
                        registry
                            .pane(key)
                            .expect("pipe pane"),
                    )
                });

                // When
                assert_eq!(
                    close
                        .step(&mut driver.io_context())
                        .expect("pipe close barrier"),
                    CoreStep::Complete
                );

                // Then
                assert_eq!(
                    pipe_peer
                        .read(&mut [0; 1])
                        .expect("closed pipe read"),
                    0
                );
                assert_eq!(
                    pty_peer
                        .read(&mut [0; 1])
                        .expect_err("PTY must stay open")
                        .kind(),
                    ErrorKind::WouldBlock
                );
                root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane");
                    let pty = pane
                        .endpoint()
                        .expect("PTY endpoint");
                    assert!(
                        pty.source()
                            .is_some()
                    );
                    assert!(
                        pty.descriptor()
                            .is_some()
                    );
                    assert!(
                        pane.pipe_endpoint()
                            .expect("pipe retained until release")
                            .descriptor()
                            .is_none()
                    );
                });
                Panes::new(&root).finish_pane_close_set(close);
                root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane after release");
                    assert!(
                        pane.pipe_endpoint()
                            .is_none()
                    );
                    assert!(
                        pane.endpoint()
                            .expect("PTY retained after release")
                            .source()
                            .is_some()
                    );
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given an empty window, when preparing its close set, then it has no owners and has not started.
        #[test]
        fn empty_windows_have_an_unstarted_empty_close_set() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));

            // When
            let close = PaneRecords::new(&registry).window_close_set(window);

            // Then
            assert!(
                close
                    .owners
                    .is_empty()
            );
            assert!(!close.started);
        }

        /// A registered pane without endpoints, attached to the given parent storage.
        fn pane(registry: &mut ModelRegistry, window: WindowKey) -> PaneKey {
            let mut pane = Box::new(Pane::empty());
            pane.window = Some(window);
            PaneRecordsMut::new(registry).create_pane(pane)
        }

        /// Given reordered panes, when a window close set is built, then key order and unopened state match.
        #[test]
        fn window_close_set_preserves_pane_order_and_uses_keys() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            let first = pane(&mut registry, window);
            let second = pane(&mut registry, window);
            registry
                .window_mut(window)
                .unwrap()
                .panes
                .extend([second, first]);
            // When
            let close = PaneRecords::new(&registry).window_close_set(window);
            // Then
            assert!(!close.started);
            let keys: Vec<_> = close
                .owners
                .iter()
                .map(|owner| owner.pane)
                .collect();
            assert_eq!(keys, vec![second, first]);
            assert!(
                close
                    .owners
                    .iter()
                    .all(|owner| !owner.close_pty && !owner.close_pipe)
            );
        }

        /// Given a window barrier, when pane actions arrive, then they queue before independent pane barriers.
        #[test]
        fn window_barrier_queues_pane_actions_before_pane_barriers() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            let pane = pane(&mut registry, window);
            registry
                .window_mut(window)
                .unwrap()
                .panes
                .push(pane);
            registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle = Some(Box::new(WindowPendingLifecycle {
                window,
                close: None,
                respawn: None,
                queued: VecDeque::new(),
            }));
            // When / Then
            assert_eq!(
                PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(pane, PaneCloseAction::Reclaim),
                PaneLifecycleResult::Pending
            );
            assert!(
                registry
                    .pane(pane)
                    .unwrap()
                    .pending_lifecycle
                    .is_none()
            );
            assert!(!PaneRecords::new(&registry).window_has_pending_pane_lifecycle(window));
            let pending = registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle
                .as_mut()
                .unwrap();
            assert!(matches!(pending.queued.pop_front(), Some(WindowQueuedAction::Pane {
                pane: queued, action: PaneCloseAction::Reclaim,
            }) if queued == pane));
            registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle = None;
            PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(
                pane,
                PaneCloseAction::ServerDestroy {
                    notify: true,
                },
            );
            assert!(PaneRecords::new(&registry).window_has_pending_pane_lifecycle(window));
        }
    }
}
