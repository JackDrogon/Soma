use super::*;
use crate::mux::model::ModelRegistry;

/// Window ownership and pane-order queries within one registry borrow.
#[derive(Clone, Copy)]
pub(crate) struct WindowRegistry<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> WindowRegistry<'a> {
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(super) fn window_references(&self, key: WindowKey) -> usize {
        let usage = self
            .registry
            .window_usage(key)
            .expect("invalid window reference count");
        usage.links + usage.pins
    }

    pub(crate) fn pane_zindex(&self, key: PaneKey) -> Option<u32> {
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
