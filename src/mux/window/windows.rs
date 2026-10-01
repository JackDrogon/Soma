use super::*;
use crate::geometry::Size;

/// Window orchestration over the root; effects run outside registry borrows.
#[derive(Clone, Copy)]
pub(crate) struct Windows<'a> {
    core: &'a CoreState,
}

impl<'a> Windows<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Snapshot public window order before running effects that may change membership.
    pub(crate) fn keys(&self) -> smallvec::SmallVec<[WindowKey; 8]> {
        self.core
            .with_registry(|registry| {
                registry
                    .window_keys()
                    .collect()
            })
    }

    pub(crate) fn update_offset(&self, key: WindowKey) {
        TtyViewport::update_window(self.core, key);
    }

    pub(crate) fn resize(
        &self,
        key: WindowKey,
        size: Size,
        mut horizontal_pixels: i32,
        mut vertical_pixels: i32,
    ) {
        let core = self.core;
        if horizontal_pixels == 0 {
            horizontal_pixels = DEFAULT_XPIXEL;
        }
        if vertical_pixels == 0 {
            vertical_pixels = DEFAULT_YPIXEL;
        }
        let has_menu = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("resized window disappeared");
            crate::log_debug!(
                "window_resize: @{} resize {}x{} ({}x{})",
                window
                    .id
                    .get(),
                size.width,
                size.height,
                if horizontal_pixels == -1 {
                    window.xpixel
                } else {
                    horizontal_pixels as u32
                },
                if vertical_pixels == -1 {
                    window.ypixel
                } else {
                    vertical_pixels as u32
                }
            );
            window.resize_geometry(size.width, size.height);
            if let Some(menu) = window
                .menu
                .as_deref_mut()
            {
                menu.resize(size);
                true
            } else {
                false
            }
        });
        // Menu clipping and redraw precede the pixel-size commit, as in the upstream resize path.
        if has_menu {
            crate::app::server_actions::ServerActions::new(core).redraw_window(key);
        }
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("resized window disappeared");
            if horizontal_pixels != -1 {
                window.xpixel = horizontal_pixels as u32;
            }
            if vertical_pixels != -1 {
                window.ypixel = vertical_pixels as u32;
            }
            redraw_invalidate_scene(window);
        });
    }

    pub(super) fn retain_window(&self, key: WindowKey, source: &[u8]) {
        let (id, references) = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .pin_window(key)
                    .expect("failed to pin window");
                let window = registry
                    .window(key)
                    .expect("pinned window disappeared");
                (window.id, WindowRegistry::new(registry).window_references(key))
            });
        crate::log_debug!("window_add_ref: @{} {}, now {}", id.get(), LogBytes::new(source), references);
    }

    pub(crate) fn create_window(&self, width: u32, height: u32, xpixel: u32, ypixel: u32) -> WindowKey {
        let core = self.core;
        let model = core.handle();
        let mut window = Box::new(window_empty());
        window.model = Some(model);
        window
            .layout
            .model = Some(model);
        window.silence_deadline_order = Some(allocate_owner_deadline_order(core));
        window.name_deadline_order = Some(allocate_owner_deadline_order(core));
        window.offset_deadline_order = Some(allocate_owner_deadline_order(core));
        window.lastlayout = -1;
        window.sx = width;
        window.sy = height;
        window.manual_sx = width;
        window.manual_sy = height;
        window.xpixel = if xpixel == 0 { DEFAULT_XPIXEL as u32 } else { xpixel };
        window.ypixel = if ypixel == 0 { DEFAULT_YPIXEL as u32 } else { ypixel };
        let key = core.with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(window));

        let owner = OptionOwner::Window(key);
        let scrollbar = option_number(core, owner, b"pane-scrollbars") as i32;
        let scrollbar_position = option_number(core, owner, b"pane-scrollbars-position") as i32;
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("new window disappeared");
            window.sb = scrollbar;
            window.sb_pos = scrollbar_position;
            window.creation_time = crate::mux::session::SessionTime::now().into();
        });
        window_update_activity(core, key);
        core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("new window disappeared");
            crate::log_debug!(
                "window_create: @{} create {}x{} ({}x{})",
                window
                    .id
                    .get(),
                width,
                height,
                window.xpixel,
                window.ypixel
            );
        });
        key
    }

    pub(super) fn reclaim_window_storage(&self, key: WindowKey) {
        let removed = self
            .core
            .with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(key));
        match removed {
            Ok(owner) => drop(owner),
            Err(_) => crate::fatalx!("failed to remove window root"),
        }
    }

    pub(super) fn destroy_window(&self, key: WindowKey) {
        let core = self.core;
        let (id, references) = core.with_registry(|registry| {
            let references = WindowRegistry::new(registry).window_references(key);
            let window = registry
                .window(key)
                .expect("destroyed window disappeared");
            if window
                .pending_lifecycle
                .is_some()
            {
                crate::fatalx!("destroying window with pending lifecycle");
            }
            (window.id, references)
        });
        crate::log_debug!("window @{} destroyed ({} references)", id.get(), references);
        window_unzoom(core, key, false);
        core.with_registry_mut(|registry| registry.detach_window_index(key));
        // Layout teardown re-enters the registry; finish it before menu callbacks and pane destruction.
        let detached_panes = core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("destroyed window disappeared")
                .remove_layout(false)
        });
        LayoutTree::clear_pane_cells(core, &detached_panes);
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("destroyed window disappeared");
            if let Some(saved_root) = window.saved_layout_root() {
                let mut detached_panes = Vec::with_capacity(
                    window
                        .panes
                        .len(),
                );
                window
                    .layout
                    .remove_subtree(saved_root, false, &mut detached_panes);
                window.set_saved_layout_root(None);
            }
        });
        menu_destroy(core, key);
        window_destroy_panes(core, key);
        core.remove_deadline_owner(DeadlineOwner::Window(key));
        core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("destroyed window disappeared")
                .destroyed = true
        });
        self.reclaim_window_storage(key);
    }

    /// Inherited option reads run outside the registry; modal panes and z-order retain hit-test priority.
    pub(crate) fn pane_at(&self, window: WindowKey, x: u32, y: u32) -> Option<PaneKey> {
        let core = self.core;
        let status = core.window_pane_status(window);
        let (modal, panes) = core.with_registry(|registry| {
            let window = registry
                .window_storage(window)
                .expect("selected window disappeared");
            let panes: smallvec::SmallVec<[PaneKey; 8]> = window
                .z_order_keys()
                .collect();
            (window.modal_key(), panes)
        });
        if let Some(modal) = modal {
            return self
                .pane_contains(modal, x, y, false)
                .then_some(modal);
        }
        if status == PaneStatus::Top {
            // A top status line wins over the bottom border of the pane above it.
            for &pane_key in &panes {
                let on_status = core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane_key)
                        .expect("ordered pane disappeared");
                    let window = registry
                        .window_storage(window)
                        .expect("selected window disappeared");
                    let geometry = pane.full_geometry(window, registry);
                    let (origin, size) = (geometry.origin, geometry.size);
                    pane.is_visible(window)
                        && !pane.is_floating(&window.layout)
                        && x as i32 >= origin.x
                        && x <= (origin.x + size.width as i32) as u32
                        && y as i32 == origin.y - 1
                });
                if on_status {
                    return Some(pane_key);
                }
            }
        }
        panes
            .into_iter()
            .find(|&pane| self.pane_contains(pane, x, y, status == PaneStatus::Top))
    }

    pub(super) fn pane_contains(&self, key: PaneKey, x: u32, y: u32, top_status: bool) -> bool {
        let (geometry, floating, visible) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("selected pane disappeared");
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .expect("pane has no window"),
                    )
                    .expect("pane window disappeared");
                (pane.full_geometry(window, registry), pane.is_floating(&window.layout), pane.is_visible(window))
            });
        if !visible {
            return false;
        }
        let lines = if floating {
            self.core
                .panes()
                .pane_border_lines(key)
        } else {
            PaneBorderLines::PANE_LINES_NONE
        };
        geometry.contains(x, y, floating, lines, top_status)
    }

    pub(super) fn adjacent_pane(&self, key: PaneKey, direction: Direction) -> Option<PaneKey> {
        let window_key = self
            .core
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("direction source disappeared")
                    .window_key()
                    .expect("direction source has no window")
            });
        let status = self
            .core
            .window_pane_status(window_key);
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("direction source disappeared");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane parent disappeared");
                window.adjacent_pane(registry, pane, direction, status)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod resize {
        use super::*;

        /// A registered window with explicit pixel sizes and no menu or pane callbacks.
        fn window(core: &CoreState) -> WindowKey {
            core.with_registry_mut(|registry| {
                let mut window = Box::new(window_empty());
                window.model = Some(core.handle());
                window.xpixel = 9;
                window.ypixel = 11;
                WindowRegistryMut::new(registry).create_window(window)
            })
        }

        /// Given zero pixel sizes, when resized, then the upstream defaults replace them.
        #[test]
        fn zero_pixels_select_the_defaults() {
            // Given
            let core = crate::app::core::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 81,
                        height: 25,
                    },
                    0,
                    0,
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!((window.sx, window.sy), (81, 25), "requested cell dimensions");
                assert_eq!((window.xpixel, window.ypixel), (16, 32), "default pixel dimensions");
            });
        }

        /// Given existing pixel sizes, when -1 is supplied, then each pixel size stays unchanged.
        #[test]
        fn negative_one_preserves_the_pixels() {
            // Given
            let core = crate::app::core::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 40,
                        height: 12,
                    },
                    -1,
                    -1,
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!((window.sx, window.sy), (40, 12), "requested cell dimensions");
                assert_eq!((window.xpixel, window.ypixel), (9, 11), "retained pixel dimensions");
            });
        }

        /// Given independent pixel requests, when resized, then each axis follows its own request.
        #[test]
        fn pixel_axes_are_independent() {
            // Given
            let core = crate::app::core::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 40,
                        height: 12,
                    },
                    7,
                    -1,
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!((window.xpixel, window.ypixel), (7, 11), "only the requested axis changes");
            });
        }
    }
}
