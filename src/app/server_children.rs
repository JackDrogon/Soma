use crate::mux::model::{ModelRegistry, PaneKey};

/// Child-pid matching in indexed window order within one registry borrow.
#[derive(Clone, Copy)]
pub(crate) struct ServerChildren<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> ServerChildren<'a> {
    /// Borrows the registry for child-state selection.
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Snapshots matching panes, optionally stopping at the first match in each window.
    pub(crate) fn panes(&self, pid: i32, first_per_window: bool) -> Vec<PaneKey> {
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
                if self
                    .registry
                    .pane(pane_key)
                    .expect("ordered pane disappeared")
                    .pid()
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
    use crate::mux::WindowId;

    mod selection {
        use super::*;

        /// Given multiple panes with one child pid, when selected, then window and pane order are preserved.
        #[test]
        fn exited_children_take_first_match_per_window_but_stopped_children_take_all() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut panes = Vec::with_capacity(6);
            for id in [2, 1] {
                let (window, first, second) = crate::mux::layout::test_support::split_window(&core, 81, 24);
                let third = core
                    .panes()
                    .add(window, Some(second), 0, Default::default());
                core.with_registry_mut(|registry| {
                    registry.detach_window_index(window);
                    registry
                        .window_mut(window)
                        .unwrap()
                        .bind(WindowId::new(id), window);
                    assert_eq!(registry.index_window(window), None);
                    for (pane, pid) in [(first, 42), (second, 7), (third, 42)] {
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .set_pid(pid);
                        panes.push(pane);
                    }
                });
            }
            // When
            let (exited, stopped, missing) = core.with_registry(|registry| {
                let children = ServerChildren::new(registry);
                (children.panes(42, true), children.panes(42, false), children.panes(99, false))
            });
            // Then
            assert_eq!(exited, [panes[3], panes[0]], "exited {exited:?}");
            assert_eq!(stopped, [panes[3], panes[5], panes[0], panes[2]], "stopped {stopped:?}");
            assert!(missing.is_empty(), "unrelated panes {missing:?}");
        }
    }
}
