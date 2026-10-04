use super::*;
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneLifecycleResult {
    Pending,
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
    pane: PaneKey,
    close_pty: bool,
    close_pipe: bool,
    started: bool,
    failure_reported: bool,
}

impl PaneCloseSet {
    pub(super) fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Report a close failure once while the owner retains the barrier for another turn.
    pub(super) fn report_failure(&mut self, error: &EndpointCloseError) {
        if !self.failure_reported {
            eprintln!("pane endpoint close failed: {error:?}");
            self.failure_reported = true;
        }
    }

    pub(super) fn from_owner(pane: &Pane) -> Self {
        Self {
            pane: pane.model_key(),
            close_pty: pane
                .endpoint()
                .is_some(),
            close_pipe: pane
                .pipe_endpoint()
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
        let pane_endpoint = if self.close_pty { pane.take_endpoint() } else { None };
        let pipe_endpoint = if self.close_pipe {
            crate::runtime::probe::observe_pipe_before_drop(
                pane.id()
                    .get(),
                || pane.pipe_queue(),
            );
            pane.take_pipe_endpoint()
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
                for (slot, (close, endpoint)) in [owner.close_pty, owner.close_pipe]
                    .into_iter()
                    .zip(pane.endpoints_mut())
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
        let mut close = PaneCloseSet::from_owner(pane);
        if matches!(self, Self::PipeClose | Self::PipeCommand(_)) {
            close.close_pty = false;
        }
        close
    }
}

pub(super) struct PanePendingLifecycle {
    close: Option<PaneCloseSet>,
    action: Option<PaneCloseAction>,
    queued: VecDeque<PaneCloseAction>,
}

impl PanePendingLifecycle {
    pub(super) fn new(pane: &Pane, action: PaneCloseAction) -> Self {
        Self {
            close: Some(action.close_set(pane)),
            action: Some(action),
            queued: VecDeque::new(),
        }
    }

    pub(super) fn enqueue(&mut self, action: PaneCloseAction) {
        self.queued
            .push_back(action);
    }

    pub(super) fn next_action(&mut self) -> Option<PaneCloseAction> {
        self.queued
            .pop_front()
    }

    /// Only owner-field reads occur during advancement; the same allocation keeps the remaining queue.
    pub(super) fn advance(mut self: Box<Self>, pane: &Pane) -> Option<Box<Self>> {
        let action = self.next_action()?;
        self.close = Some(action.close_set(pane));
        self.action = Some(action);
        Some(self)
    }

    pub(super) fn take_close(&mut self) -> PaneCloseSet {
        self.close
            .take()
            .expect("active pane lifecycle must retain its close set")
    }

    pub(super) fn restore_close(&mut self, close: PaneCloseSet) {
        self.close = Some(close);
    }

    pub(super) fn take_action(&mut self) -> PaneCloseAction {
        self.action
            .take()
            .expect("completed pane lifecycle lost its action")
    }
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
    started: bool,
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
    window: WindowKey,
    close: Option<WindowCloseSet>,
    respawn: Option<OwnedRespawnRequest>,
    queued: VecDeque<WindowQueuedAction>,
}

impl WindowPendingLifecycle {
    pub(super) fn new(window: WindowKey, respawn: Option<OwnedRespawnRequest>) -> Self {
        Self {
            window,
            close: None,
            respawn,
            queued: VecDeque::new(),
        }
    }

    pub(super) fn window(&self) -> WindowKey {
        self.window
    }

    pub(super) fn enqueue(&mut self, action: WindowQueuedAction) {
        self.queued
            .push_back(action);
    }

    pub(super) fn next_action(&mut self) -> Option<WindowQueuedAction> {
        self.queued
            .pop_front()
    }

    /// A queued respawn starts a fresh barrier; its request stays owner-visible while the barrier runs.
    pub(super) fn begin_respawn(&mut self, request: OwnedRespawnRequest) {
        self.respawn = Some(request);
        self.close = None;
    }

    pub(super) fn has_respawn(&self) -> bool {
        self.respawn
            .is_some()
    }

    pub(super) fn take_close(&mut self) -> Option<WindowCloseSet> {
        self.close
            .take()
    }

    pub(super) fn restore_close(&mut self, close: WindowCloseSet) {
        self.close = Some(close);
    }

    pub(super) fn take_respawn(&mut self) -> OwnedRespawnRequest {
        self.respawn
            .take()
            .expect("completed window lifecycle lost its respawn request")
    }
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

impl CoreState {
    pub(super) fn clear_window_lifecycle(&self, key: WindowKey) {
        let pending = self.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("lifecycle window disappeared")
                .pending_lifecycle_mut()
                .take()
        });
        if pending.is_some() {
            drop(pending);
            self.windows()
                .release_window(key, b"window lifecycle");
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
    use crate::mux::window::test_support::window_empty;

    mod lifecycle {
        use super::*;

        /// Given queued pane actions, when each advances, then FIFO order is kept and exhausted state clears.
        #[test]
        fn advancing_pane_lifecycle_keeps_fifo_order_and_clears_exhausted_state() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            let pane = registry
                .pane_mut(key)
                .unwrap();
            pane.enqueue_lifecycle(PaneCloseAction::PipeClose);
            pane.enqueue_lifecycle(PaneCloseAction::ServerDestroy {
                notify: false,
            });
            pane.enqueue_lifecycle(PaneCloseAction::Reclaim);

            // When / Then
            pane.advance_lifecycle();
            assert!(matches!(
                pane.pending_lifecycle()
                    .unwrap()
                    .action,
                Some(PaneCloseAction::ServerDestroy {
                    notify: false
                })
            ));
            pane.advance_lifecycle();
            assert!(matches!(
                pane.pending_lifecycle()
                    .unwrap()
                    .action,
                Some(PaneCloseAction::Reclaim)
            ));
            pane.advance_lifecycle();
            assert!(
                pane.pending_lifecycle()
                    .is_none()
            );
        }
    }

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
            let mut pane = Box::new(Pane::new(io.core(), window, 0, 0));
            let id = io
                .core()
                .with_registry_mut(|registry| registry.allocate_pane_id());
            pane.install_endpoint(NativeEndpoint::create(pty_socket.into(), ModelLink::Pane(id), true, true));
            pane.start_pipe(NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true));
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
                    let key = registry.insert_pane(pane);
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .bind(id, key);
                    let window = registry
                        .window_mut(window)
                        .expect("parent window");
                    let index = window
                        .panes()
                        .len();
                    window.insert_pane_at(index, index, key);
                    key
                });
            (key, [pty_peer, pipe_peer])
        }

        /// Given two panes with PTY and pipe endpoints, when closing their window, then all retire before release.
        #[test]
        fn window_close_set_retires_every_endpoint_before_release() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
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
                let core = crate::app::core::test_support::test_core();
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

        /// Given a pipe close followed by pane actions, when completing the barrier, then the owner retains
        /// its queue until advance and the next action captures only the endpoints that remain.
        #[test]
        fn completion_retains_the_queue_and_next_action_captures_remaining_endpoints() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let window = core.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()))
                });
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, _peers) = open_pane(&mut driver.io_context(), window);
                root.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.enqueue_lifecycle(PaneCloseAction::PipeClose);
                    pane.enqueue_lifecycle(PaneCloseAction::Reclaim);
                });

                // When
                let completion = Panes::new(&root)
                    .step_pane_lifecycle(key, &mut driver.io_context())
                    .expect("pipe close completed");

                // Then
                assert_eq!(completion.pane, key);
                assert!(completion.release_endpoints && completion.close_succeeded);
                assert!(matches!(completion.action, PaneCloseAction::PipeClose));
                assert!(
                    !completion
                        .close
                        .close_pty
                        && completion
                            .close
                            .close_pipe
                );
                root.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        pane.pending_lifecycle()
                            .is_some(),
                        "completion must retain the owner state"
                    );
                    assert_eq!(
                        pane.enqueue_lifecycle(PaneCloseAction::ServerDestroy {
                            notify: true
                        }),
                        PaneLifecycleResult::Pending
                    );
                });

                // When
                Panes::new(&root).finish_pane_close_set(completion.close);
                root.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.advance_lifecycle();

                    // Then
                    let pending = pane
                        .pending_lifecycle()
                        .unwrap();
                    assert!(matches!(pending.action, Some(PaneCloseAction::Reclaim)));
                    let close = pending
                        .close
                        .as_ref()
                        .unwrap();
                    assert!(close.close_pty && !close.close_pipe, "the released pipe must not be closed twice");
                    assert!(!close.started, "the next action needs a fresh barrier");
                    pane.advance_lifecycle();
                    assert!(matches!(
                        pane.pending_lifecycle()
                            .unwrap()
                            .action,
                        Some(PaneCloseAction::ServerDestroy {
                            notify: true
                        })
                    ));
                    pane.advance_lifecycle();
                    assert!(
                        pane.pending_lifecycle()
                            .is_none(),
                        "the exhausted queue must release its state"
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
            pane.move_to_window(window);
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
            let owner = registry
                .window_mut(window)
                .unwrap();
            owner.insert_pane_at(0, 0, second);
            owner.insert_pane_at(1, 1, first);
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
                .insert_pane_at(0, 0, pane);
            registry
                .window_mut(window)
                .unwrap()
                .start_pending_lifecycle(WindowPendingLifecycle::new(window, None));
            // When / Then
            assert_eq!(
                PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(pane, PaneCloseAction::Reclaim),
                PaneLifecycleResult::Pending
            );
            assert!(
                registry
                    .pane(pane)
                    .unwrap()
                    .pending_lifecycle()
                    .is_none()
            );
            assert!(!PaneRecords::new(&registry).window_has_pending_pane_lifecycle(window));
            let pending = registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle_mut()
                .as_mut()
                .unwrap();
            assert!(matches!(pending.queued.pop_front(), Some(WindowQueuedAction::Pane {
                pane: queued, action: PaneCloseAction::Reclaim,
            }) if queued == pane));
            assert!(
                pending
                    .queued
                    .is_empty(),
                "the pane action was queued exactly once"
            );
            *registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle_mut() = None;
            PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(
                pane,
                PaneCloseAction::ServerDestroy {
                    notify: true,
                },
            );
            assert!(PaneRecords::new(&registry).window_has_pending_pane_lifecycle(window));
        }

        /// Given a pane barrier, when another close request arrives, then the current action remains first.
        #[test]
        fn pane_barrier_retains_current_action_until_advance() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            let pane = registry
                .pane_mut(key)
                .unwrap();
            assert_eq!(pane.enqueue_lifecycle(PaneCloseAction::PipeClose), PaneLifecycleResult::Pending);

            // When
            assert_eq!(pane.enqueue_lifecycle(PaneCloseAction::Reclaim), PaneLifecycleResult::Pending);
            let current = pane
                .pending_lifecycle()
                .unwrap();

            // Then
            assert_eq!(
                current
                    .close
                    .as_ref()
                    .unwrap()
                    .pane(),
                key
            );
            assert!(matches!(current.action, Some(PaneCloseAction::PipeClose)));
            assert_eq!(
                current
                    .queued
                    .len(),
                1
            );
            assert!(matches!(
                current
                    .queued
                    .front(),
                Some(PaneCloseAction::Reclaim)
            ));
            assert!(
                !current
                    .close
                    .as_ref()
                    .unwrap()
                    .started
            );
        }
    }
}
