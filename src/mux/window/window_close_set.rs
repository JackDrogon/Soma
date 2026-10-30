use super::pane_close_set::PaneCloseSet;
use crate::mux::mux_state::MuxState;
use crate::process::process_state::ProcessState;
use crate::runtime::{EndpointCloseError, IoResources};

/// Combined close barrier for a window's pane snapshots in pane-index order.
/// Contains keys and slot selections only; pane owners retain endpoints until every slot retires.
pub(super) struct WindowCloseSet {
    owners: Vec<PaneCloseSet>,
    started: bool,
}

impl WindowCloseSet {
    /// Reports whether endpoint retirement has begun for this barrier.
    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.started
    }

    /// Takes ordered pane snapshots without beginning endpoint retirement; an empty set is valid.
    pub(super) fn new(owners: Vec<PaneCloseSet>) -> Self {
        Self {
            owners,
            started: false,
        }
    }

    /// Starts or polls the combined barrier, preserving owner order and propagating close failures.
    /// Retain this set on error; successful completion precedes detaching any included endpoint fields.
    ///
    /// # Errors
    /// Returns endpoint retirement failures without releasing the captured owners' endpoint fields.
    ///
    /// # Panics
    /// Panics on conflicting model or process-store borrows; debug builds also reject nested reads.
    pub(super) fn step(
        &mut self,
        mux: &MuxState,
        process: &ProcessState,
        resources: &mut IoResources,
    ) -> std::result::Result<(), EndpointCloseError> {
        PaneCloseSet::advance_close_barrier(mux, process, resources, &self.owners, &mut self.started)
    }

    /// Transfers ordered pane snapshots after the combined barrier; does not detach their endpoints itself.
    pub(super) fn into_owners(self) -> Vec<PaneCloseSet> {
        self.owners
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::test_support::MuxFixture;
    use crate::mux::test_support::window_empty;
    use crate::mux::window::Windows;
    use crate::mux::window::pane_close_set::tests::barriers::open_pane;
    use crate::mux::window::pane_records::PaneRecords;
    use crate::runtime::ResourceOperationError;
    use std::cell::RefCell;
    use std::io::{ErrorKind, Read};
    use std::rc::Rc;

    /// Given reversed owner order and independently blocked slots, when barriers settle in order, then retirement
    /// follows owner order and PTY slot zero before pipe slot one, before any field release; the first pane's pipe
    /// (the pane a window respawn keeps) is never part of the barrier and stays open.
    #[test]
    fn window_barrier_retires_in_owner_then_slot_order_before_releasing_detached_fields() {
        crate::runtime::test_support::run_local(|| async {
            // Given
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let window = mux.with_registry_mut(|registry| {
                registry
                    .window_registry_mut()
                    .create_window(window_empty())
            });
            let mut driver = crate::runtime::test_support::EndpointHarness::start().unwrap();
            let (first, first_peers) = open_pane(mux, &mut driver.io_context(), window);
            let (second, second_peers) = open_pane(mux, &mut driver.io_context(), window);
            let mut peers = Vec::from(second_peers);
            peers.extend(first_peers);
            for peer in &peers {
                peer.set_nonblocking(true)
                    .unwrap();
            }
            let mut close = mux.with_registry_and_pane_process_mut(|registry, processes| {
                let window_owner = registry
                    .window_mut(window)
                    .unwrap();
                window_owner.remove_pane_order(first);
                window_owner.remove_pane_order(second);
                window_owner.insert_pane_at(0, 0, second);
                window_owner.insert_pane_at(1, 1, first);
                let close = PaneRecords::new(registry).window_close_set(window, processes);
                for key in [first, second] {
                    registry.detach_pane_index(key);
                }
                close
            });
            // The first pane in order (`second`) is the one a respawn keeps, so its pipe stays out of the barrier:
            // retirement covers its PTY, then the other pane's PTY and pipe. Peers are [PTY, pipe] per pane.
            let retiring = [(second, 0), (first, 0), (first, 1)];
            let retiring_peers = [0, 2, 3];
            let kept_pipe_peer = 1;
            let endpoint_source = |io: &crate::process::PaneIo, slot: usize| {
                [io.endpoint(), io.pipe_endpoint()][slot]
                    .expect("fields stay owned until all retire")
                    .source()
            };
            let sources = mux.with_registry_and_pane_process(|_, processes| {
                retiring
                    .iter()
                    .map(|&(key, slot)| {
                        endpoint_source(
                            processes
                                .get(key)
                                .unwrap()
                                .io(),
                            slot,
                        )
                        .unwrap()
                    })
                    .collect::<Vec<_>>()
            });
            let tasks = sources
                .iter()
                .map(|&source| {
                    crate::runtime::test_support::block_retirement(
                        driver
                            .io_context()
                            .io(),
                        source,
                    )
                })
                .collect::<Vec<_>>();
            let log = Rc::new(RefCell::new(Vec::new()));
            assert!(matches!(
                close.step(
                    mux.mux(),
                    mux.process(),
                    driver
                        .io_context()
                        .io()
                        .resources_mut()
                ),
                Err(EndpointCloseError::Resource(ResourceOperationError::TaskBarrierPending))
            ));
            assert!(close.started);

            // When / Then: each later task is a cut point proving the preceding retirement order.
            for (index, task) in tasks
                .into_iter()
                .enumerate()
            {
                crate::runtime::test_support::settle_barrier(
                    driver
                        .io_context()
                        .io(),
                    task,
                )
                .await;
                let outcome = close.step(
                    mux.mux(),
                    mux.process(),
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                );
                if index == retiring.len() - 1 {
                    outcome.unwrap();
                } else {
                    assert!(matches!(
                        outcome,
                        Err(EndpointCloseError::Resource(ResourceOperationError::TaskBarrierPending))
                    ));
                }
                mux.with_registry_and_pane_process(|registry, processes| {
                    for key in [second, first] {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(registry.pane_key_by_id(pane.id()), None);
                        assert_eq!(registry.pane_pins(key), Some(1));
                    }
                    for (order, &(key, slot)) in retiring
                        .iter()
                        .enumerate()
                    {
                        let io = processes
                            .get(key)
                            .unwrap()
                            .io();
                        assert_eq!(endpoint_source(io, slot).is_none(), order <= index);
                    }
                    let kept = processes
                        .get(second)
                        .unwrap()
                        .io();
                    assert!(endpoint_source(kept, 1).is_some(), "the respawned pane's pipe stays open");
                });
                for (order, &peer) in retiring_peers
                    .iter()
                    .enumerate()
                {
                    if order <= index {
                        assert_eq!(
                            peers[peer]
                                .read(&mut [0])
                                .unwrap(),
                            0
                        );
                    } else {
                        assert_eq!(
                            peers[peer]
                                .read(&mut [0])
                                .unwrap_err()
                                .kind(),
                            ErrorKind::WouldBlock
                        );
                    }
                }
                assert_eq!(
                    peers[kept_pipe_peer]
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
                log.borrow_mut()
                    .push(["second PTY retired", "first PTY retired", "first pipe retired"][index]);
            }
            Windows::new(mux).finish_window_close_set(close);
            mux.with_registry_and_pane_process(|registry, processes| {
                for key in [first, second] {
                    let pane = processes
                        .get(key)
                        .unwrap()
                        .io();
                    assert!(
                        pane.endpoint()
                            .is_none()
                    );
                    assert_eq!(
                        pane.pipe_endpoint()
                            .is_some(),
                        key == second,
                        "only the respawned pane keeps its pipe"
                    );
                    assert_eq!(registry.pane_pins(key), Some(1));
                }
            });
            log.borrow_mut()
                .push("retired endpoint fields released");
            assert_eq!(
                *log.borrow(),
                [
                    "second PTY retired",
                    "first PTY retired",
                    "first pipe retired",
                    "retired endpoint fields released"
                ]
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
