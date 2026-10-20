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
    use crate::mux::window::Windows;
    use crate::mux::window::pane_close_set::tests::barriers::{
        open_pane,
        teardown_order::{block_retirement, settle_barrier},
    };
    use crate::mux::window::pane_records::PaneRecords;
    use crate::mux::window::test_support::window_empty;
    use crate::runtime::ResourceOperationError;
    use std::cell::RefCell;
    use std::io::{ErrorKind, Read};
    use std::rc::Rc;

    /// Given reversed owner order and four independently blocked slots, when barriers settle in order,
    /// then retirement follows owner order and PTY slot zero before pipe slot one, before any field release.
    #[test]
    fn window_barrier_retires_in_owner_then_slot_order_before_releasing_detached_fields() {
        crate::app::driver::run_role(|| async {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let window = owner
                .mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()))
                });
            let root = owner.shared_state();
            let mux = root.mux_borrow();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let (first, first_peers) = open_pane(&root, &mut driver.io_context(), window);
            let (second, second_peers) = open_pane(&root, &mut driver.io_context(), window);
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
            let sources = mux.with_registry_and_pane_process(|_, processes| {
                [second, first]
                    .into_iter()
                    .flat_map(|key| {
                        let pane = processes
                            .get(key)
                            .unwrap()
                            .io();
                        [
                            pane.endpoint()
                                .unwrap()
                                .source()
                                .unwrap(),
                            pane.pipe_endpoint()
                                .unwrap()
                                .source()
                                .unwrap(),
                        ]
                    })
                    .collect::<Vec<_>>()
            });
            let tasks = sources
                .iter()
                .map(|&source| block_retirement(&mut driver.io_context(), source))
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
                settle_barrier(&mut driver.io_context(), task).await;
                let outcome = close.step(
                    mux.mux(),
                    mux.process(),
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                );
                if index == 3 {
                    outcome.unwrap();
                } else {
                    assert!(matches!(
                        outcome,
                        Err(EndpointCloseError::Resource(ResourceOperationError::TaskBarrierPending))
                    ));
                }
                mux.with_registry_and_pane_process(|registry, processes| {
                    for (owner_order, key) in [second, first]
                        .into_iter()
                        .enumerate()
                    {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(registry.pane_key_by_id(pane.id()), None);
                        assert_eq!(registry.pane_pins(key), Some(1));
                        let io = processes
                            .get(key)
                            .unwrap()
                            .io();
                        for (slot, endpoint) in [io.endpoint(), io.pipe_endpoint()]
                            .into_iter()
                            .enumerate()
                        {
                            let endpoint = endpoint.expect("fields stay owned until all retire");
                            assert_eq!(
                                endpoint
                                    .source()
                                    .is_none(),
                                owner_order * 2 + slot <= index
                            );
                        }
                    }
                });
                for (slot, peer) in peers
                    .iter_mut()
                    .enumerate()
                {
                    if slot <= index {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap(),
                            0
                        );
                    } else {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap_err()
                                .kind(),
                            ErrorKind::WouldBlock
                        );
                    }
                }
                log.borrow_mut()
                    .push(
                        ["second PTY retired", "second pipe retired", "first PTY retired", "first pipe retired"]
                            [index],
                    );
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
                            && pane
                                .pipe_endpoint()
                                .is_none()
                    );
                    assert_eq!(registry.pane_pins(key), Some(1));
                }
            });
            log.borrow_mut()
                .push("all endpoint fields released");
            assert_eq!(
                *log.borrow(),
                [
                    "second PTY retired",
                    "second pipe retired",
                    "first PTY retired",
                    "first pipe retired",
                    "all endpoint fields released"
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
