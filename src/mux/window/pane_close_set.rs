use super::Pane;
use super::pipe_command_request::PipeCommandRequest;
use crate::kernel::model_key::PaneKey;
use crate::mux::mux_state::MuxState;
use crate::mux::spawn::OwnedRespawnRequest;
use crate::process::PaneIo;
use crate::process::process_state::ProcessState;
use crate::runtime::{EndpointCloseError, IoResources, NativeEndpoint, begin_close_set, poll_close_set};
use smallvec::SmallVec;

/// Owned continuation to execute only after the selected pane endpoints retire.
/// Replaces synchronous teardown in `window_pane_destroy()` with serialized actions;
/// respawn/pipe requests keep their command completion and cleanup ownership while queued.
pub enum PaneCloseAction {
    ServerDestroy {
        notify: bool,
    },
    Reclaim,
    Respawn(OwnedRespawnRequest),
    PipeClose,
    PipeCommand(PipeCommandRequest),
}

impl PaneCloseAction {
    /// Chooses present endpoint slots for this action; pipe replacement/closure excludes the pane PTY.
    pub(super) fn close_set(&self, pane: &Pane, io: &PaneIo) -> PaneCloseSet {
        let mut close = PaneCloseSet::from_owner(pane, io);
        if matches!(self, Self::PipeClose | Self::PipeCommand(_)) {
            close.close_pty = false;
        }
        close
    }
}

/// Admission result for deferred pane teardown/respawn: the owner retains work for a later I/O turn.
/// `Pending` is not a close acknowledgement and does not imply resources have been released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneLifecycleResult {
    Pending,
}

/// Non-owning snapshot of a pane key and the endpoint slots included in one close barrier.
/// Endpoints remain pane-owned until successful retirement; a pipe-only action leaves the PTY intact.
/// `started` distinguishes initial retirement from polling, and failures are reported only once.
pub struct PaneCloseSet {
    pane: PaneKey,
    close_pty: bool,
    close_pipe: bool,
    started: bool,
    failure_reported: bool,
}

impl PaneCloseSet {
    /// Non-owning pane identity whose captured endpoint slots this barrier retires.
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

    /// Captures present PTY and pipe slots of a registered pane without starting closure or pinning it.
    pub(super) fn from_owner(pane: &Pane, io: &PaneIo) -> Self {
        Self {
            pane: pane.model_key(),
            close_pty: io
                .endpoint()
                .is_some(),
            close_pipe: io
                .pipe_endpoint()
                .is_some(),
            started: false,
            failure_reported: false,
        }
    }

    /// Starts or polls retirement in PTY-before-pipe order while retaining endpoint fields on the pane.
    /// Propagates close errors without releasing owners; the caller retains the barrier for another turn.
    ///
    /// # Errors
    /// Returns the endpoint retirement failure, keeping this barrier available for polling.
    ///
    /// # Panics
    /// Panics on conflicting model or process-store borrows; debug builds also reject nested reads.
    pub(super) fn step(
        &mut self,
        mux: &MuxState,
        process: &ProcessState,
        resources: &mut IoResources,
    ) -> std::result::Result<(), EndpointCloseError> {
        let mut started = self.started;
        let result =
            Self::advance_close_barrier(mux, process, resources, std::slice::from_ref(self), &mut started);
        self.started = started;
        result
    }

    /// Detaches the included endpoint slots after successful retirement, PTY first then pipe.
    /// The supplied pane must be this barrier's owner; drop the returned endpoints outside registry borrows.
    pub(super) fn take_closed_endpoints(&self, pane: &Pane, io: &mut PaneIo) -> [Option<NativeEndpoint>; 2] {
        let pane_endpoint = if self.close_pty { io.take_endpoint() } else { None };
        let pipe_endpoint = if self.close_pipe {
            crate::runtime::probe::observe_pipe_before_drop(
                pane.id()
                    .get(),
                || io.pipe_queue(),
            );
            io.take_pipe_endpoint()
        } else {
            None
        };
        [pane_endpoint, pipe_endpoint]
    }
    /// Retires selected endpoints in owner order and PTY-before-pipe slot order, not registry storage order.
    /// Endpoint retirement touches I/O resources only, so pane fields stay borrowed and owned in place.
    /// The start marker survives errors; later calls poll the same set and propagate retirement failures.
    ///
    /// # Errors
    /// Returns a start/poll retirement failure without detaching any owner endpoint.
    ///
    /// # Panics
    /// Panics on conflicting model or process-store borrows; debug builds also reject nested reads.
    pub(super) fn advance_close_barrier(
        mux: &MuxState,
        process: &ProcessState,
        resources: &mut IoResources,
        owners: &[PaneCloseSet],
        started: &mut bool,
    ) -> std::result::Result<(), EndpointCloseError> {
        // Check both stores before borrowing models then companions; scope exit releases companions first.
        mux.assert_registry_unborrowed();
        process.assert_pane_process_unborrowed();
        let registry = mux
            .registry()
            .borrow_mut();
        let mut processes = process
            .pane_process()
            .borrow_mut();

        let mut ordered = SmallVec::<[_; 8]>::with_capacity(owners.len() * 2);
        // Both stores iterate slots in ascending order. Distinct record borrows must coexist here.
        for (key, record) in processes.iter_mut() {
            if registry
                .pane(key)
                .is_none()
            {
                continue;
            }
            let Some((order, owner)) = owners
                .iter()
                .enumerate()
                .find(|(_, owner)| owner.pane == key)
            else {
                continue;
            };
            for (slot, (close, endpoint)) in [owner.close_pty, owner.close_pipe]
                .into_iter()
                .zip(
                    record
                        .io_mut()
                        .endpoints_mut(),
                )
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
            poll_close_set(resources, &mut endpoints)
        } else {
            *started = true;
            begin_close_set(resources, &mut endpoints)
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::kernel::model_key::WindowKey;
    use crate::mux::ModelRegistry;
    use crate::mux::window::pane_records::PaneRecords;
    use crate::mux::window::test_support::window_empty;
    use crate::mux::window::window_close_set::WindowCloseSet;
    use crate::mux::window::window_pending_lifecycle::{WindowPendingLifecycle, WindowQueuedAction};
    use crate::mux::window::{PaneRecordsMut, Panes, Windows, window_pane_request_server_destroy};
    use crate::process::{PaneProcessRecord, PaneProcessRegistry};
    use crate::runtime::ModelLink;
    use crate::runtime::flow::ResourceEpoch;
    use crate::server::ServerIo;
    use crate::ui::prompt::Prompt;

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
            let io = PaneIo::default();
            pane.enqueue_lifecycle(&io, PaneCloseAction::PipeClose);
            pane.enqueue_lifecycle(
                &io,
                PaneCloseAction::ServerDestroy {
                    notify: false,
                },
            );
            pane.enqueue_lifecycle(&io, PaneCloseAction::Reclaim);

            // When / Then
            pane.advance_lifecycle(&io);
            assert!(matches!(
                pane.pending_lifecycle_mut()
                    .unwrap()
                    .take_action(),
                PaneCloseAction::ServerDestroy {
                    notify: false
                }
            ));
            pane.advance_lifecycle(&io);
            assert!(matches!(
                pane.pending_lifecycle_mut()
                    .unwrap()
                    .take_action(),
                PaneCloseAction::Reclaim
            ));
            pane.advance_lifecycle(&io);
            assert!(
                pane.pending_lifecycle()
                    .is_none()
            );
        }
    }

    pub(in crate::mux::window) mod barriers {
        use super::*;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        pub(in crate::mux::window) mod teardown_order {
            use super::*;
            use crate::events::{Events, probe};
            use crate::runtime::{IoTaskKind, TaskFailure, TaskMetadata};
            use crate::ui::pane::prompt::PanePrompt;
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{
                PromptContinuation, PromptKind, PromptResult, continuation::probe::PromptProbe,
            };
            use std::cell::RefCell;
            use std::rc::Rc;

            /// Retains a real, independently joined task barrier without extending descriptor ownership.
            pub(in crate::mux::window) fn block_retirement(
                io: &mut ServerIo<'_>,
                source: ResourceEpoch,
            ) -> tokio::task::JoinHandle<()> {
                let io = io.io();
                let metadata = TaskMetadata::new(source, IoTaskKind::Pollable);
                assert!(
                    io.resources_mut()
                        .try_reserve_task(metadata)
                        .is_ok()
                );
                let task = tokio::task::spawn_local(std::future::pending::<()>());
                io.resources_mut()
                    .track_reserved_task(task.id(), metadata);
                task
            }

            pub(in crate::mux::window) async fn settle_barrier(
                io: &mut ServerIo<'_>,
                task: tokio::task::JoinHandle<()>,
            ) {
                let io = io.io();
                let id = task.id();
                task.abort();
                let error = tokio::time::timeout(Duration::from_secs(1), task)
                    .await
                    .unwrap()
                    .unwrap_err();
                assert!(error.is_cancelled());
                assert!(
                    io.resources_mut()
                        .observe_task_failure(id, TaskFailure::Cancelled)
                        .is_ok()
                );
            }

            /// Given a blocked server close and queued action, when it fails repeatedly then recovers,
            /// then the same started barrier/action survives, reports once and never releases, calls back or unpins on failure.
            #[test]
            fn failed_pane_close_retains_started_barrier_action_and_pins_until_same_action_recovers() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let mux = root.mux_borrow();
                    let (_, key, _) = crate::mux::layout::test_support::split_window(&root, 81, 24);
                    let (pty, mut pty_peer) = UnixStream::pair().unwrap();
                    pty_peer
                        .set_nonblocking(true)
                        .unwrap();
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        processes
                            .get_mut(key)
                            .unwrap()
                            .io_mut()
                            .install_endpoint(NativeEndpoint::create(
                                pty.into(),
                                ModelLink::Pane(pane.id()),
                                true,
                                true,
                            ));
                        pane.record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            1 << 8,
                        );
                        pane.options_mut()
                            .set_number(b"remain-on-exit", 0);
                    });
                    let log = Rc::new(RefCell::new(Vec::new()));
                    let callback_log = Rc::clone(&log);
                    let ui = root.ui_borrow();
                    let prompt = Prompt::new(
                        ui.prompt(),
                        PromptOptions {
                            continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                                Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                                Some(Box::new(move || {
                                    callback_log
                                        .borrow_mut()
                                        .push("prompt on_free")
                                })),
                            ))),
                            ..Default::default()
                        },
                    );
                    ui.with_pane_ui_mut(key, |ui| {
                        ui.install_prompt(
                            prompt,
                            Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID)),
                        )
                    });
                    let callback_log = Rc::clone(&log);
                    let sink = Events::new(
                        root.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"pane-exited",
                        probe::sink(move |event| {
                            let mux = event
                                .server()
                                .mux();
                            mux.with_pane_process(key, |record| {
                                assert!(
                                    record
                                        .io()
                                        .endpoint()
                                        .is_none()
                                )
                            });
                            callback_log
                                .borrow_mut()
                                .push("PaneExited");
                        }),
                    );
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let source = mux
                        .with_pane_process_mut(key, |record| {
                            let endpoint = record
                                .io_mut()
                                .endpoint_mut()
                                .unwrap();
                            let mut io = driver.io_context();
                            let (resources, ready) = io
                                .io()
                                .resources_and_endpoint_ready();
                            endpoint.open(resources, ready);
                            endpoint
                                .source()
                                .unwrap()
                        })
                        .unwrap();
                    let task = block_retirement(&mut driver.io_context(), source);
                    window_pane_request_server_destroy(mux, key, true);
                    Panes::enqueue_pane_lifecycle(mux, key, PaneCloseAction::PipeClose);
                    let pending_address = mux.with_registry(|registry| {
                        std::ptr::from_ref(
                            registry
                                .pane(key)
                                .unwrap()
                                .pending_lifecycle()
                                .unwrap(),
                        )
                    });

                    // When / Then
                    for label in ["first failure retains action", "repeat failure retains reported barrier"] {
                        assert!(
                            Panes::new(mux)
                                .step_pane_lifecycle(
                                    key,
                                    driver
                                        .io_context()
                                        .io()
                                        .resources_mut()
                                )
                                .is_none()
                        );
                        assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
                        mux.with_registry_and_pane_process_mut(|registry, processes| {
                            let pane = registry
                                .pane_mut(key)
                                .unwrap();
                            let pending = pane
                                .pending_lifecycle_mut()
                                .unwrap();
                            assert_eq!(std::ptr::from_ref(&*pending), pending_address);
                            let close = pending.take_close();
                            assert!(close.started && close.failure_reported);
                            assert_eq!(close.pane, key);
                            pending.restore_close(close);
                            assert!(matches!(
                                pending.action(),
                                Some(PaneCloseAction::ServerDestroy {
                                    notify: true
                                })
                            ));
                            let queued = pending.take_queued();
                            assert!(matches!(queued.front(), Some(PaneCloseAction::PipeClose)));
                            assert_eq!(queued.len(), 1);
                            let io = processes
                                .get(key)
                                .unwrap()
                                .io();
                            for action in queued {
                                pane.enqueue_lifecycle(io, action);
                            }
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .unwrap()
                                    .source(),
                                Some(source)
                            );
                            assert_eq!(registry.pane_pins(key), Some(1));
                        });
                        assert_eq!(
                            pty_peer
                                .read(&mut [0])
                                .unwrap_err()
                                .kind(),
                            ErrorKind::WouldBlock
                        );
                        assert!(!driver.has_deferred_frees());
                        log.borrow_mut()
                            .push(label);
                    }
                    assert_eq!(
                        *log.borrow(),
                        ["first failure retains action", "repeat failure retains reported barrier"]
                    );
                    settle_barrier(&mut driver.io_context(), task).await;
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        root.command_borrow(),
                        &mut driver.io_context(),
                    );
                    assert_eq!(
                        pty_peer
                            .read(&mut [0])
                            .unwrap(),
                        0
                    );
                    assert_eq!(mux.with_registry(|registry| registry.pane_pins(key)), Some(0));
                    assert!(driver.has_deferred_frees());
                    log.borrow_mut()
                        .push("same action completes then unpins");
                    assert_eq!(
                        *log.borrow(),
                        [
                            "first failure retains action",
                            "repeat failure retains reported barrier",
                            "PaneExited",
                            "prompt on_free",
                            "same action completes then unpins"
                        ]
                    );
                    driver.dispatch_deferred_frees();
                    Events::new(
                        root.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// A registered pane in a window with independently opened PTY and pipe endpoints.
        pub(in crate::mux::window) fn open_pane(
            core: &crate::app::core::CoreState,
            io: &mut ServerIo<'_>,
            window: WindowKey,
        ) -> (PaneKey, [UnixStream; 2]) {
            let (pty_socket, pty_peer) = UnixStream::pair().expect("PTY socket");
            let (pipe_socket, pipe_peer) = UnixStream::pair().expect("pipe socket");
            for peer in [&pty_peer, &pipe_peer] {
                peer.set_read_timeout(Some(Duration::from_secs(1)))
                    .expect("bounded peer read");
            }
            let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
            let mux = core.mux_borrow();
            let pane = Box::new(Pane::new(mux, window, 0, 0, settings).0);
            let mut record = PaneProcessRecord::default();
            let stream = record.io_mut();
            let id = mux.with_registry_mut(|registry| registry.allocate_pane_id());
            stream.install_endpoint(NativeEndpoint::create(pty_socket.into(), ModelLink::Pane(id), true, true));
            stream.start_pipe(NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true));
            let (resources, ready) = io
                .io()
                .resources_and_endpoint_ready();
            stream
                .endpoint_mut()
                .expect("PTY endpoint")
                .open(resources, ready);
            stream
                .pipe_endpoint_mut()
                .expect("pipe endpoint")
                .open(resources, ready);
            for endpoint in [stream.endpoint(), stream.pipe_endpoint()] {
                assert!(
                    endpoint
                        .expect("opened endpoint")
                        .source()
                        .is_some()
                );
            }
            let key = mux.with_registry_and_pane_process_mut(|registry, processes| {
                let key = registry.insert_pane(pane);
                processes
                    .register(key, record)
                    .unwrap();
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
                let window = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_registry_mut()
                            .create_window(Box::new(window_empty()))
                    });
                let root = core.shared_state();
                let mux = root.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (first, mut first_peers) = open_pane(&root, &mut driver.io_context(), window);
                let (second, mut second_peers) = open_pane(&root, &mut driver.io_context(), window);
                let mut close = mux.with_registry_and_pane_process(|registry, processes| {
                    WindowCloseSet::new(vec![
                        PaneCloseSet::from_owner(
                            registry
                                .pane(first)
                                .expect("first pane"),
                            processes
                                .get(first)
                                .unwrap()
                                .io(),
                        ),
                        PaneCloseSet::from_owner(
                            registry
                                .pane(second)
                                .expect("second pane"),
                            processes
                                .get(second)
                                .unwrap()
                                .io(),
                        ),
                    ])
                });

                // When
                close
                    .step(
                        mux.mux(),
                        mux.process(),
                        driver
                            .io_context()
                            .io()
                            .resources_mut(),
                    )
                    .expect("window close barrier");
                close
                    .step(
                        mux.mux(),
                        mux.process(),
                        driver
                            .io_context()
                            .io()
                            .resources_mut(),
                    )
                    .expect("completed window close barrier");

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
                mux.with_registry_and_pane_process(|_, processes| {
                    for key in [first, second] {
                        let pane = processes
                            .get(key)
                            .unwrap()
                            .io();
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
                Windows::new(mux).finish_window_close_set(close);
                mux.with_registry_and_pane_process(|_, processes| {
                    for key in [first, second] {
                        let pane = processes
                            .get(key)
                            .unwrap()
                            .io();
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
                let window = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_registry_mut()
                            .create_window(Box::new(window_empty()))
                    });
                let root = core.shared_state();
                let mux = root.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, [mut pty_peer, mut pipe_peer]) = open_pane(&root, &mut driver.io_context(), window);
                pty_peer
                    .set_nonblocking(true)
                    .expect("nonblocking PTY peer");
                let mut close = mux.with_registry_and_pane_process(|registry, processes| {
                    PaneCloseAction::PipeClose.close_set(
                        registry
                            .pane(key)
                            .expect("pipe pane"),
                        processes
                            .get(key)
                            .unwrap()
                            .io(),
                    )
                });

                // When
                close
                    .step(
                        mux.mux(),
                        mux.process(),
                        driver
                            .io_context()
                            .io()
                            .resources_mut(),
                    )
                    .expect("pipe close barrier");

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
                mux.with_pane_process(key, |record| {
                    let pane = record.io();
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
                Panes::finish_pane_close_set(mux, close);
                mux.with_pane_process(key, |record| {
                    let pane = record.io();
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
                let window = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_registry_mut()
                            .create_window(Box::new(window_empty()))
                    });
                let root = core.shared_state();
                let mux = root.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, _peers) = open_pane(&root, &mut driver.io_context(), window);
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let io = processes
                        .get(key)
                        .unwrap()
                        .io();
                    pane.enqueue_lifecycle(io, PaneCloseAction::PipeClose);
                    pane.enqueue_lifecycle(io, PaneCloseAction::Reclaim);
                });

                // When
                let completion = Panes::new(mux)
                    .step_pane_lifecycle(
                        key,
                        driver
                            .io_context()
                            .io()
                            .resources_mut(),
                    )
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
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        pane.pending_lifecycle()
                            .is_some(),
                        "completion must retain the owner state"
                    );
                    assert_eq!(
                        pane.enqueue_lifecycle(
                            processes
                                .get(key)
                                .unwrap()
                                .io(),
                            PaneCloseAction::ServerDestroy {
                                notify: true
                            }
                        ),
                        PaneLifecycleResult::Pending
                    );
                });

                // When
                Panes::finish_pane_close_set(mux, completion.close);
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let io = processes
                        .get(key)
                        .unwrap()
                        .io();
                    pane.advance_lifecycle(io);

                    // Then
                    let pending = pane
                        .pending_lifecycle_mut()
                        .unwrap();
                    assert!(matches!(pending.take_action(), PaneCloseAction::Reclaim));
                    let close = pending.take_close();
                    assert!(close.close_pty && !close.close_pipe, "the released pipe must not be closed twice");
                    assert!(!close.started, "the next action needs a fresh barrier");
                    pane.advance_lifecycle(io);
                    assert!(matches!(
                        pane.pending_lifecycle_mut()
                            .unwrap()
                            .take_action(),
                        PaneCloseAction::ServerDestroy {
                            notify: true
                        }
                    ));
                    pane.advance_lifecycle(io);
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
            let close = PaneRecords::new(&registry).window_close_set(window, &PaneProcessRegistry::default());

            // Then
            assert!(!close.started());
            assert!(
                close
                    .into_owners()
                    .is_empty()
            );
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
            let close = PaneRecords::new(&registry).window_close_set(window, &PaneProcessRegistry::default());
            // Then
            assert!(!close.started());
            let owners = close.into_owners();
            let keys: Vec<_> = owners
                .iter()
                .map(|owner| owner.pane)
                .collect();
            assert_eq!(keys, vec![second, first]);
            assert!(
                owners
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
                PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(
                    pane,
                    &PaneIo::default(),
                    PaneCloseAction::Reclaim
                ),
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
            assert!(matches!(pending.next_action(), Some(WindowQueuedAction::Pane {
                pane: queued, action: PaneCloseAction::Reclaim,
            }) if queued == pane));
            assert!(
                pending
                    .next_action()
                    .is_none(),
                "the pane action was queued exactly once"
            );
            *registry
                .window_mut(window)
                .unwrap()
                .pending_lifecycle_mut() = None;
            PaneRecordsMut::new(&mut registry).enqueue_pane_lifecycle(
                pane,
                &PaneIo::default(),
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
            assert_eq!(
                pane.enqueue_lifecycle(&PaneIo::default(), PaneCloseAction::PipeClose),
                PaneLifecycleResult::Pending
            );

            // When
            assert_eq!(
                pane.enqueue_lifecycle(&PaneIo::default(), PaneCloseAction::Reclaim),
                PaneLifecycleResult::Pending
            );
            let current = pane
                .pending_lifecycle_mut()
                .unwrap();

            // Then
            let close = current.take_close();
            assert_eq!(close.pane(), key);
            assert!(matches!(current.take_action(), PaneCloseAction::PipeClose));
            let queued = current.take_queued();
            assert_eq!(queued.len(), 1);
            assert!(matches!(queued.front(), Some(PaneCloseAction::Reclaim)));
            assert!(!close.started);
        }
    }
}
