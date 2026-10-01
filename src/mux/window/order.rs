#[cfg(test)]
mod tests {
    use crate::runtime::slots::GenerationalKey;

    use super::super::*;

    mod cycling {
        use super::*;

        /// Given distinct pane and z orders, when traversing and cycling, then each order and wrap is preserved.
        #[test]
        fn traversal_keeps_both_orders_and_wraps_at_each_end() {
            // Given
            let [first, middle, last] = [1, 2, 3].map(|slot| PaneKey::from_parts(slot, 1).unwrap());
            let mut window = window_empty();
            window.panes = vec![first, middle, last];
            window.z_order = vec![last, first, middle];

            // When / Then
            assert_eq!(
                window
                    .pane_keys()
                    .collect::<Vec<_>>(),
                [first, middle, last]
            );
            assert_eq!(
                window
                    .z_order_keys()
                    .rev()
                    .collect::<Vec<_>>(),
                [middle, first, last]
            );
            assert_eq!(window.ordered_pane_neighbor(&window.panes, first, false), None);
            assert_eq!(window.ordered_pane_neighbor(&window.panes, last, true), None);
            assert_eq!(window.advance_pane(last, 1, true), first);
            assert_eq!(window.advance_pane(first, 1, false), last);
            assert_eq!(window.advance_pane(middle, 3, true), middle);
        }

        /// Given one pane, when cycling in either direction, then its identity never changes.
        #[test]
        fn a_single_pane_wraps_to_itself() {
            // Given
            let key = PaneKey::from_parts(1, 1).unwrap();
            let mut window = window_empty();
            window
                .panes
                .push(key);

            // When / Then
            for forward in [false, true] {
                assert_eq!(window.advance_pane(key, 7, forward), key, "forward={forward}");
            }
        }

        /// Given an empty window, when resolving an index or history entry, then neither is present.
        #[test]
        fn empty_orders_have_no_index_or_history() {
            // Given
            let window = window_empty();
            let key = PaneKey::from_parts(1, 1).unwrap();

            // When / Then
            assert_eq!(window.pane_at_index(0, 0), None, "empty pane order");
            assert_eq!(window.pane_index(key, 0), None, "missing pane {key:?}");
            assert_eq!(
                window
                    .history_keys()
                    .position(|candidate| candidate == key),
                None,
                "empty pane history"
            );
        }
    }

    #[test]
    fn pane_orders_indexes_and_cycles_use_keys_without_registry_reentry() {
        let first = PaneKey::from_parts(1, 1).unwrap();
        let second = PaneKey::from_parts(2, 1).unwrap();
        let third = PaneKey::from_parts(3, 1).unwrap();
        let missing = PaneKey::from_parts(4, 1).unwrap();
        let mut window = window_empty();
        assert_eq!(window.pane_at_index(7, 7), None);
        window.panes = vec![first, second, third];
        window.z_order = vec![third, first, second];
        window.last_panes = vec![second, first];
        assert_eq!(
            window
                .pane_keys()
                .collect::<Vec<_>>(),
            [first, second, third]
        );
        assert_eq!(
            window
                .z_order_keys()
                .collect::<Vec<_>>(),
            [third, first, second]
        );
        assert_eq!(
            window
                .history_keys()
                .collect::<Vec<_>>(),
            [second, first]
        );
        assert_eq!(window.pane_at_index(6, 7), None);
        assert_eq!(window.pane_at_index(8, 7), Some(second));
        assert_eq!(window.pane_at_index(10, 7), None);
        assert_eq!(window.pane_index(third, 7), Some(9));
        assert_eq!(window.pane_index(missing, 7), None);
        assert_eq!(
            window
                .history_keys()
                .position(|candidate| candidate == first),
            Some(1)
        );
        assert_eq!(
            window
                .history_keys()
                .position(|candidate| candidate == third),
            None
        );
        assert_eq!(window.ordered_pane_neighbor(&window.panes, first, false), None);
        assert_eq!(window.ordered_pane_neighbor(&window.z_order, third, true), Some(first));
        assert_eq!(window.advance_pane(third, 1, true), first);
        assert_eq!(window.advance_pane(first, 4, false), third);
        assert_eq!(window.advance_pane(second, 0, false), second);
    }

    #[test]
    fn zindex_and_count_read_retained_window_storage() {
        let core = crate::app::core::test_core();
        core.with_registry_mut(|registry| {
            let mut window = Box::new(window_empty());
            window.model = Some(core.handle());
            let window_key = registry
                .try_insert_window(window)
                .unwrap_or_else(|_| panic!("window fixture"));
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.key = Some(window_key);
            let mut pane = Box::new(Pane::empty());
            pane.model = Some(core.handle());
            pane.set_window(window);
            let key = registry
                .try_insert_pane(pane)
                .unwrap_or_else(|_| panic!("pane fixture"));
            registry
                .pane_mut(key)
                .unwrap()
                .key = Some(key);
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window
                .panes
                .push(key);
            window
                .z_order
                .push(key);
            assert_eq!(WindowRegistry::new(registry).pane_zindex(key), Some(1));
            let window = registry
                .window_storage(window_key)
                .unwrap();
            assert_eq!(window.count_panes(registry, false), 1);
            assert_eq!(window.count_panes(registry, true), 1);
            let mut floating = Vec::new();
            for _ in 0..2 {
                let window = registry
                    .window_mut(window_key)
                    .unwrap();
                let cell = window
                    .layout
                    .create(None);
                window
                    .layout
                    .set_floating(cell, true);
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                pane.set_window(window);
                pane.set_layout_cell(Some(cell));
                let pane_key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("floating pane fixture"));
                registry
                    .pane_mut(pane_key)
                    .unwrap()
                    .key = Some(pane_key);
                let window = registry
                    .window_mut(window_key)
                    .unwrap();
                window
                    .panes
                    .push(pane_key);
                window
                    .z_order
                    .insert(0, pane_key);
                floating.push(pane_key);
            }
            assert_eq!(WindowRegistry::new(registry).pane_zindex(floating[1]), Some(0));
            assert_eq!(WindowRegistry::new(registry).pane_zindex(floating[0]), Some(1));
            assert_eq!(WindowRegistry::new(registry).pane_zindex(key), Some(3));
            let window = registry
                .window_storage(window_key)
                .unwrap();
            assert_eq!(window.count_panes(registry, false), 1);
            assert_eq!(window.count_panes(registry, true), 3);
            WindowRegistryMut::new(registry).move_floating_pane_back(window_key, floating[1]);
            assert_eq!(
                registry
                    .window(window_key)
                    .unwrap()
                    .z_order,
                [floating[0], floating[1], key]
            );
            registry
                .window_mut(window_key)
                .unwrap()
                .destroyed = true;
            assert!(
                registry
                    .window(window_key)
                    .is_none()
            );
            assert_eq!(WindowRegistry::new(registry).pane_zindex(key), Some(3));
        });
    }

    #[test]
    fn public_indexes_keep_id_order_and_detach_before_storage() {
        crate::mux::window::tests::public_indexes_keep_id_order_and_detach_before_storage();
    }
}
