use soma_kernel::model_key::{PaneKey, WindowKey};

use crate::model_registry::ModelRegistry;

/// Window ownership and pane-order queries within one registry borrow.
/// Borrows rather than pins owners; returned keys alone do not prolong window or pane lifetime.
#[derive(Clone, Copy)]
pub struct WindowRegistry<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> WindowRegistry<'a> {
    /// Lends window queries for this registry borrow; neither the view nor copied keys retain owners.
    pub fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Sums link ownership and temporary pins, matching `struct window.references`.
    /// The key must resolve to retained window storage, including semantically destroyed storage.
    pub(super) fn window_references(&self, key: WindowKey) -> usize {
        let usage = self
            .registry
            .window_usage(key)
            .expect("invalid window reference count");
        usage.links + usage.pins
    }

    /// Port of `window_pane_zindex()`: counts preceding floats, adding one for a tiled target.
    /// Returns `None` for a missing pane/parent or absent stacking entry; retained parent storage is valid.
    pub fn pane_zindex(&self, key: PaneKey) -> Option<u32> {
        let pane = self
            .registry
            .pane(key)?;
        let window = self
            .registry
            .window_storage(pane.window_key()?)?;
        let mut index = 0;
        for candidate in window.z_order_keys() {
            let floating = window.pane_is_floating(
                self.registry
                    .pane(candidate)
                    .expect("ordered pane disappeared"),
            );
            if candidate == key {
                return Some(index + u32::from(!floating));
            }
            index += u32::from(floating);
        }
        None
    }
}

/// Test hooks other crates' tests use as well, so they sit outside `mod tests`; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use soma_kernel::model_key::WindowKey;

    use super::WindowRegistry;

    /// Link ownership plus temporary pins of a retained window.
    pub fn window_references(registry: &WindowRegistry<'_>, key: WindowKey) -> usize {
        registry.window_references(key)
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::geometry::Size;
    use soma_kernel::mux_id::WindowId;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::MuxFixture;
    use crate::window::pane::Pane;
    use crate::window::pane_records_mut::PaneRecordsMut;
    use crate::window::window_registry_mut::WindowRegistryMut;

    /// Given tiled and floating panes, when ranked, then floating panes come first and a dead window keeps its storage.
    #[test]
    fn zindex_and_count_read_retained_window_storage() {
        use crate::emulator_settings;
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        mux.with_registry_mut(|registry| {
            let window = test_fixtures::window(mux, Size::default());
            let window_key = registry.insert_window(window);
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.bind(WindowId::new(0), window_key);
            let settings = emulator_settings::default_emulator_settings().window_defaults;
            let pane = Pane::new(mux, window_key, 0, 0, settings).0;
            let key = PaneRecordsMut::new(registry).create_pane(pane);
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.insert_pane_at(0, 0, key);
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
                    .layout_mut()
                    .create(None);
                window
                    .layout_mut()
                    .set_floating(cell, true);
                let settings = emulator_settings::default_emulator_settings().window_defaults;
                let mut pane = Pane::new(mux, window_key, 0, 0, settings).0;
                pane.set_layout_cell(Some(cell));
                let pane_key = PaneRecordsMut::new(registry).create_pane(pane);
                let window = registry
                    .window_mut(window_key)
                    .unwrap();
                window.insert_pane_at(
                    window
                        .panes()
                        .len(),
                    0,
                    pane_key,
                );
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
                    .z_order(),
                [floating[0], floating[1], key]
            );
            registry
                .window_mut(window_key)
                .unwrap()
                .mark_destroyed();
            assert!(
                registry
                    .window(window_key)
                    .is_none()
            );
            assert_eq!(WindowRegistry::new(registry).pane_zindex(key), Some(3));
        });
    }
}
