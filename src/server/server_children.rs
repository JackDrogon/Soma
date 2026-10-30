use crate::kernel::model_key::PaneKey;
use crate::mux::ModelRegistry;
use crate::process::PaneProcessRegistry;

/// Child-pid matching in indexed window order within one registry borrow.
#[derive(Clone, Copy)]
pub struct ServerChildren<'a> {
    registry: &'a ModelRegistry,
    processes: &'a PaneProcessRegistry,
}

impl<'a> ServerChildren<'a> {
    /// Borrows the registry for child-state selection.
    pub fn new(registry: &'a ModelRegistry, processes: &'a PaneProcessRegistry) -> Self {
        Self {
            registry,
            processes,
        }
    }

    /// Snapshots matching panes, optionally stopping at the first match in each window.
    pub fn panes(&self, pid: i32, first_per_window: bool) -> Vec<PaneKey> {
        let mut panes = Vec::new();
        let mut next = self
            .registry
            .first_window_key();
        while let Some(window_key) = next {
            let window = self
                .registry
                .window(window_key)
                .expect("indexed window disappeared");
            next = self
                .registry
                .next_window_key(window.id());
            for pane_key in window.pane_keys() {
                self.registry
                    .pane(pane_key)
                    .expect("ordered pane disappeared");
                if self
                    .processes
                    .get(pane_key)
                    .map(|record| {
                        record
                            .process()
                            .pid()
                    })
                    .unwrap_or(0)
                    == pid
                {
                    panes.push(pane_key);
                    if first_per_window {
                        break;
                    }
                }
            }
        }
        panes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::mux_id::WindowId;
    use crate::mux::test_support::{model_registry, window};
    use crate::server::test_support as S;

    mod teardown_order {
        use super::*;
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Given reversed storage/index order and repeated PIDs, when exit matching snapshots panes,
        /// then only the first pane in each indexed window participates and detached windows are skipped.
        #[test]
        fn reap_selection_traces_indexed_windows_and_first_pane_not_storage_order() {
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let mut windows = Vec::new();
            let mut selected = Vec::new();
            for id in [2, 1] {
                let (window, first, second) = S::split_window(fixture.borrow(), 81, 24);
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    model_registry::detach_window_index(registry, window);
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    window::bind(owner, WindowId::new(id), window);
                    owner.remove_pane_order(first);
                    owner.remove_pane_order(second);
                    owner.insert_pane_at(0, 0, second);
                    owner.insert_pane_at(1, 1, first);
                    assert_eq!(model_registry::index_window(registry, window), None);
                    for key in [first, second] {
                        processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut()
                            .set_pid(42);
                    }
                });
                windows.push(window);
                selected.push(second);
            }
            let log = Rc::new(RefCell::new(Vec::new()));

            // When / Then: the log records the actual selection vector, not subsequent status-write callbacks.
            mux.with_registry_and_pane_process(|registry, processes| {
                let panes = ServerChildren::new(registry, processes).panes(42, true);
                assert_eq!(panes, [selected[1], selected[0]]);
                for key in panes {
                    log.borrow_mut()
                        .push(if key == selected[1] {
                            "window 1 first matching pane"
                        } else {
                            "window 2 first matching pane"
                        });
                }
            });
            mux.with_registry_mut(|registry| model_registry::detach_window_index(registry, windows[1]));
            let remaining = mux.with_registry_and_pane_process(|registry, processes| {
                ServerChildren::new(registry, processes).panes(42, true)
            });
            assert_eq!(remaining, [selected[0]]);
            log.borrow_mut()
                .push("detached window skipped");
            assert!(
                mux.with_registry_and_pane_process(|registry, processes| ServerChildren::new(
                    registry, processes
                )
                .panes(99, true))
                    .is_empty()
            );
            log.borrow_mut()
                .push("unknown PID has no pane match");
            assert_eq!(
                *log.borrow(),
                [
                    "window 1 first matching pane",
                    "window 2 first matching pane",
                    "detached window skipped",
                    "unknown PID has no pane match"
                ]
            );
        }
    }

    mod selection {
        use super::*;

        /// Given multiple panes with one child pid, when selected, then window and pane order are preserved.
        #[test]
        fn exited_children_take_first_match_per_window_but_stopped_children_take_all() {
            // Given
            let fixture = S::ServerFixture::new();
            let mut panes = Vec::with_capacity(6);
            for id in [2, 1] {
                let (window, first, second) = S::split_window(fixture.borrow(), 81, 24);
                let third = crate::server::pane_create::add_pane(
                    fixture.borrow(),
                    window,
                    Some(second),
                    0,
                    Default::default(),
                );
                fixture
                    .borrow()
                    .mux()
                    .with_registry_and_pane_process_mut(|registry, processes| {
                        model_registry::detach_window_index(registry, window);
                        window::bind(
                            registry
                                .window_mut(window)
                                .unwrap(),
                            WindowId::new(id),
                            window,
                        );
                        assert_eq!(model_registry::index_window(registry, window), None);
                        for (pane, pid) in [(first, 42), (second, 7), (third, 42)] {
                            processes
                                .get_mut(pane)
                                .unwrap()
                                .process_mut()
                                .set_pid(pid);
                            panes.push(pane);
                        }
                    });
            }
            // When
            let (exited, stopped, missing) = fixture
                .borrow()
                .mux()
                .with_registry_and_pane_process(|registry, processes| {
                    let children = ServerChildren::new(registry, processes);
                    (children.panes(42, true), children.panes(42, false), children.panes(99, false))
                });
            // Then
            assert_eq!(exited, [panes[3], panes[0]], "exited {exited:?}");
            assert_eq!(stopped, [panes[3], panes[5], panes[0], panes[2]], "stopped {stopped:?}");
            assert!(missing.is_empty(), "unrelated panes {missing:?}");
        }
    }
}
