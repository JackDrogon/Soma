use soma_id::model_key::PaneKey;
use soma_pane_io::pane_io::PaneIo;
use soma_pane_io::pane_stream::PaneStream;
use soma_resource::kind::{Fd, Pty};
use soma_resource_probe::recorder::imp;
use soma_turn::condition::Conditions;

use super::pane::Pane;
use super::pipe_command_request::PipeCommandRequest;
use crate::spawn::owned_respawn_request::OwnedRespawnRequest;
use crate::window::pane_stream_facts::PaneStreamFacts;

/// Owned continuation to execute only after the selected pane streams close.
/// Replaces synchronous teardown in `window_pane_destroy()` with serialized actions;
/// respawn/pipe requests keep their command completion and cleanup ownership while queued.
pub enum PaneCloseAction {
    /// Runs server-side semantic destruction after both PTY and pipe streams close.
    ServerDestroy {
        /// Whether to emit pane-died for a retained pane or pane-exited for a removed pane.
        notify: bool,
    },
    /// Reclaims retained pane storage after both stream slots close.
    Reclaim,
    /// Restarts the pane from frozen inputs after retiring its PTY, leaving its pipe intact.
    Respawn(OwnedRespawnRequest),
    /// Closes only the pipe stream, leaving the pane's PTY intact.
    PipeClose,
    /// Starts a captured pipe command after the previous pipe stream closes.
    PipeCommand(PipeCommandRequest),
}

impl PaneCloseAction {
    /// Chooses present stream slots for this action: pipe replacement/closure excludes the pane PTY, and a
    /// respawn excludes the pipe (C `spawn_pane()` closes only the pane's PTY; `pipe-pane` keeps running).
    pub(super) fn close_slots(&self, pane: &Pane, facts: PaneStreamFacts) -> PaneCloseSlots {
        let mut close = PaneCloseSlots::from_owner(pane, facts);
        match self {
            Self::PipeClose | Self::PipeCommand(_) => close.close_pty = false,
            Self::Respawn(_) => close.keep_pipe(),
            Self::ServerDestroy {
                ..
            }
            | Self::Reclaim => {}
        }
        close
    }
}

/// Admission result for deferred pane teardown/respawn: the owner retains work for a later I/O turn.
/// `Pending` is not a close acknowledgement and does not imply resources have been released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneLifecycleResult {
    /// The owner accepted the action for later dispatch; closure has not been acknowledged.
    Pending,
}

/// Non-owning snapshot of a pane key and stream slots selected when an action becomes current.
/// Streams remain pane-owned until the lifecycle pass; a pipe-only action leaves the PTY intact.
pub struct PaneCloseSlots {
    pane: PaneKey,
    close_pty: bool,
    close_pipe: bool,
}

impl PaneCloseSlots {
    /// Non-owning pane identity whose captured stream slots will close.
    pub(super) fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Leaves the pane's pipe open: a respawned pane keeps its `pipe-pane` (C `spawn_pane()`).
    pub(super) fn keep_pipe(&mut self) {
        self.close_pipe = false;
    }

    /// Captures present PTY and pipe slots of a registered pane without starting closure or pinning it.
    pub(super) fn from_owner(pane: &Pane, facts: PaneStreamFacts) -> Self {
        Self {
            pane: pane.model_key(),
            close_pty: facts.contains(PaneStreamFacts::PTY_OPEN),
            close_pipe: facts.contains(PaneStreamFacts::PIPE_OPEN),
        }
    }

    /// Detaches selected streams, PTY first then pipe, without closing them under registry borrows.
    /// The supplied pane must be this snapshot's owner; drop the returned streams outside those borrows.
    pub(super) fn take_closed_streams(
        &self,
        pane: &Pane,
        io: &mut PaneIo,
        gates: &Conditions,
    ) -> (Option<PaneStream<Pty>>, Option<PaneStream<Fd>>) {
        let pty = if self.close_pty { io.take_pty(gates) } else { None };
        let pipe = if self.close_pipe {
            imp::observe_pipe_before_drop(
                pane.id()
                    .get(),
                || io.pipe_queue(),
            );
            io.take_pipe()
        } else {
            None
        };
        (pty, pipe)
    }
}

#[cfg(test)]
mod tests {
    use soma_id::model_key::WindowKey;

    use super::*;
    use crate::model_registry::ModelRegistry;
    use crate::test_fixtures::{MuxFixture, open_stream_pane, window_empty};
    use crate::window::pane_records::PaneRecords;
    use crate::window::pane_records_mut::PaneRecordsMut;
    use crate::window::panes::Panes;
    use crate::window::window_close_set::WindowCloseSet;
    use crate::window::window_pending_lifecycle::{WindowPendingLifecycle, WindowQueuedAction};
    use crate::window::windows::Windows;

    mod lifecycle {
        use super::*;

        /// Given queued pane actions, when each advances, then FIFO order is kept and exhausted state clears.
        #[test]
        fn advancing_pane_lifecycle_keeps_fifo_order_and_clears_exhausted_state() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
            let pane = registry
                .pane_mut(key)
                .unwrap();
            let facts = PaneStreamFacts::default();
            pane.enqueue_lifecycle(facts, PaneCloseAction::PipeClose);
            pane.enqueue_lifecycle(
                facts,
                PaneCloseAction::ServerDestroy {
                    notify: false,
                },
            );
            pane.enqueue_lifecycle(facts, PaneCloseAction::Reclaim);

            // When / Then
            pane.advance_lifecycle(facts);
            assert!(matches!(
                pane.pending_lifecycle_mut()
                    .unwrap()
                    .take_action(),
                PaneCloseAction::ServerDestroy {
                    notify: false
                }
            ));
            pane.advance_lifecycle(facts);
            assert!(matches!(
                pane.pending_lifecycle_mut()
                    .unwrap()
                    .take_action(),
                PaneCloseAction::Reclaim
            ));
            pane.advance_lifecycle(facts);
            assert!(
                pane.pending_lifecycle()
                    .is_none()
            );
        }
    }

    mod streams {
        use std::io::{ErrorKind, Read};

        use soma_test_harness::local_runtime;

        use super::*;

        /// Given two panes with PTY and pipe streams, closing every selected slot releases all descriptors.
        #[test]
        fn window_close_set_closes_every_selected_stream() {
            // Given
            local_runtime::run_local(|| async {
                let fixture = MuxFixture::bare();
                let mux = fixture.mux();
                let window = mux.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(window_empty())
                });
                let (first, mut first_peers) = open_stream_pane(mux, window, |stream| Box::new(stream));
                let (second, mut second_peers) = open_stream_pane(mux, window, |stream| Box::new(stream));
                let close = mux.with_registry_and_pane_process(|registry, processes| {
                    WindowCloseSet::new(vec![
                        PaneCloseSlots::from_owner(
                            registry
                                .pane(first)
                                .expect("first pane"),
                            PaneStreamFacts::of(
                                processes
                                    .get(first)
                                    .unwrap()
                                    .io(),
                            ),
                        ),
                        PaneCloseSlots::from_owner(
                            registry
                                .pane(second)
                                .expect("second pane"),
                            PaneStreamFacts::of(
                                processes
                                    .get(second)
                                    .unwrap()
                                    .io(),
                            ),
                        ),
                    ])
                });

                // When
                Windows::new(mux).finish_window_close_set(close);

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
                            .streams()
                            .get(key)
                            .unwrap();
                        assert!(
                            pane.pty()
                                .is_none(),
                            "PTY stream survived release"
                        );
                        assert!(
                            pane.pipe()
                                .is_none(),
                            "pipe stream survived release"
                        );
                    }
                });
            })
            .expect("test runtime");
        }

        /// Given an open PTY and pipe, when closing only the pipe, then the pipe reaches EOF and the PTY stays open.
        #[test]
        fn pipe_close_set_keeps_the_pty_open() {
            // Given
            local_runtime::run_local(|| async {
                let fixture = MuxFixture::bare();
                let mux = fixture.mux();
                let window = mux.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(window_empty())
                });
                let (key, [mut pty_peer, mut pipe_peer]) =
                    open_stream_pane(mux, window, |stream| Box::new(stream));
                let close = mux.with_registry_and_pane_process(|registry, processes| {
                    PaneCloseAction::PipeClose.close_slots(
                        registry
                            .pane(key)
                            .expect("pipe pane"),
                        PaneStreamFacts::of(
                            processes
                                .streams()
                                .get(key)
                                .unwrap(),
                        ),
                    )
                });

                // When
                Panes::finish_pane_close_set(mux, close);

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
                    assert!(pane.has_live_pty());
                    assert!(
                        pane.pipe()
                            .is_none()
                    );
                    assert!(
                        pane.pty()
                            .is_some()
                    );
                });
            })
            .expect("test runtime");
        }

        /// Given a pipe close followed by pane actions, completing closure retains the queue until advance;
        /// the next action captures only the streams that remain.
        #[test]
        fn completion_retains_the_queue_and_next_action_captures_remaining_streams() {
            // Given
            local_runtime::run_local(|| async {
                let fixture = MuxFixture::bare();
                let mux = fixture.mux();
                let window = mux.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(window_empty())
                });
                let (key, [mut pty_peer, mut pipe_peer]) =
                    open_stream_pane(mux, window, |stream| Box::new(stream));
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let io = processes
                        .streams()
                        .get(key)
                        .unwrap();
                    pane.enqueue_lifecycle(PaneStreamFacts::of(io), PaneCloseAction::PipeClose);
                    pane.enqueue_lifecycle(PaneStreamFacts::of(io), PaneCloseAction::Reclaim);
                });

                // When
                let completion = Panes::new(mux)
                    .step_pane_lifecycle(key)
                    .expect("pipe close completed");

                // Then
                assert_eq!(completion.pane, key);
                assert!(matches!(completion.action, PaneCloseAction::PipeClose));
                assert_eq!(
                    pipe_peer
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
                assert_eq!(
                    pty_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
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
                            PaneStreamFacts::of(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                            ),
                            PaneCloseAction::ServerDestroy {
                                notify: true
                            }
                        ),
                        PaneLifecycleResult::Pending
                    );
                });

                // When
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let io = processes
                        .streams()
                        .get(key)
                        .unwrap();
                    pane.advance_lifecycle(PaneStreamFacts::of(io));

                    // Then
                    let pending = pane
                        .pending_lifecycle_mut()
                        .unwrap();
                    assert!(matches!(pending.take_action(), PaneCloseAction::Reclaim));
                    let close = pending.take_close();
                    assert!(close.close_pty && !close.close_pipe, "the released pipe must not be closed twice");
                    pane.advance_lifecycle(PaneStreamFacts::of(io));
                    assert!(matches!(
                        pane.pending_lifecycle_mut()
                            .unwrap()
                            .take_action(),
                        PaneCloseAction::ServerDestroy {
                            notify: true
                        }
                    ));
                    pane.advance_lifecycle(PaneStreamFacts::of(io));
                    assert!(
                        pane.pending_lifecycle()
                            .is_none(),
                        "the exhausted queue must release its state"
                    );
                });
            })
            .expect("test runtime");
        }

        /// Given an empty window, preparing its close set yields no owners.
        #[test]
        fn empty_windows_have_an_empty_close_set() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(window_empty());

            // When
            let close = PaneRecords::new(&registry).window_close_set(window, |_| PaneStreamFacts::default());

            // Then
            assert!(
                close
                    .into_owners()
                    .is_empty()
            );
        }

        /// A registered pane without streams, attached to the given parent storage.
        fn pane(registry: &mut ModelRegistry, window: WindowKey) -> PaneKey {
            let mut pane = Pane::empty();
            pane.move_to_window(window);
            PaneRecordsMut::new(registry).create_pane(pane)
        }

        /// Given reordered panes, a window close set preserves key order and selects no absent streams.
        #[test]
        fn window_close_set_preserves_pane_order_and_uses_keys() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(window_empty());
            let first = pane(&mut registry, window);
            let second = pane(&mut registry, window);
            let owner = registry
                .window_mut(window)
                .unwrap();
            owner.insert_pane_at(0, 0, second);
            owner.insert_pane_at(1, 1, first);
            // When
            let close = PaneRecords::new(&registry).window_close_set(window, |_| PaneStreamFacts::default());
            // Then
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

        /// Given a window lifecycle, pane actions queue behind it instead of starting independent lifecycles.
        #[test]
        fn window_lifecycle_queues_pane_actions_before_pane_lifecycles() {
            // Given
            let mut registry = ModelRegistry::new();
            let window = registry
                .window_registry_mut()
                .create_window(window_empty());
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
                    PaneStreamFacts::default(),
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
                PaneStreamFacts::default(),
                PaneCloseAction::ServerDestroy {
                    notify: true,
                },
            );
            assert!(PaneRecords::new(&registry).window_has_pending_pane_lifecycle(window));
        }

        /// Given a pane lifecycle, another close request keeps the current action first.
        #[test]
        fn pane_lifecycle_retains_current_action_until_advance() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
            let pane = registry
                .pane_mut(key)
                .unwrap();
            assert_eq!(
                pane.enqueue_lifecycle(PaneStreamFacts::default(), PaneCloseAction::PipeClose),
                PaneLifecycleResult::Pending
            );

            // When
            assert_eq!(
                pane.enqueue_lifecycle(PaneStreamFacts::default(), PaneCloseAction::Reclaim),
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
        }
    }
}
