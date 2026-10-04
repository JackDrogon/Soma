use super::*;

/// Mode dispatch over the root, with no registry borrow held across callbacks.
#[derive(Clone, Copy)]
pub(crate) struct Modes<'a> {
    core: &'a CoreState,
}

impl<'a> Modes<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Selects or initializes a stack entry, ending registry borrows before callbacks and notifications.
    /// Returns whether the mode was entered: false when it is already current, initialization rejects it,
    /// or initialization removed its entry.
    pub(crate) fn set_pane(
        &self,
        pane_key: PaneKey,
        source_pane: Option<PaneKey>,
        descriptor: &'static WindowModeDescriptor,
        item: Option<QueueItemId>,
        target: Option<&FindState>,
        mut args: Option<&mut Args>,
    ) -> bool {
        let core = self.core;
        let name = descriptor
            .name
            .to_bytes();
        let (current, original_window) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mode pane disappeared");
            (
                pane.current_mode_descriptor(),
                pane.window_key()
                    .expect("mode pane window key"),
            )
        });
        if let Some(current_descriptor) = current {
            if ptr::eq(current_descriptor, descriptor) {
                return false;
            }
            if current_descriptor
                .flags
                .contains(crate::ui::window_panes::WindowPanesFlags::NO_STACK)
            {
                self.reset_pane(pane_key);
            }
        }
        let (previous_name, existing) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mode pane disappeared");
            let previous = pane
                .current_mode_descriptor()
                .map(|mode| {
                    mode.name
                        .to_bytes()
                });
            let existing = pane
                .mode_ids()
                .iter()
                .position(|&id| {
                    ptr::eq(
                        pane.mode_entry(id)
                            .descriptor(),
                        descriptor,
                    )
                });
            (previous, existing)
        });
        let mode_id = if let Some(index) = existing {
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared")
                    .move_mode_to_front(index)
            })
        } else {
            let instance = core.new_mode_instance();
            let id = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("mode pane disappeared");
                let source = source_pane.map(|key| {
                    registry
                        .pane(key)
                        .expect("source mode pane disappeared")
                });
                let entry = WindowModeEntry::new(pane, source, descriptor, instance);
                registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared")
                    .insert_mode_entry(0, entry)
            });
            let initialized = self
                .with_mode(id, |context| {
                    (descriptor.init)(
                        context,
                        ModeInitArgs {
                            item,
                            target,
                            arguments: args.as_deref_mut(),
                        },
                    )
                })
                .expect("new mode entry disappeared before initialization");
            let entry_exists = core.with_registry(|registry| {
                registry
                    .pane(id.pane)
                    .is_some_and(|pane| {
                        pane.find_mode_entry(id)
                            .is_some()
                    })
            });
            if !entry_exists {
                return false;
            }
            if !initialized {
                let entry = core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane_key)
                        .expect("mode pane disappeared");
                    let modes = pane.mode_ids();
                    let index = modes
                        .iter()
                        .position(|&candidate| candidate == id)
                        .expect("initializing mode remains in the stack");
                    pane.remove_mode_from_stack(index);
                    pane.take_mode_entry(id)
                });
                drop(entry);
                return false;
            }
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(id.pane)
                    .expect("mode pane disappeared after initialization");
                pane.mode_entry_mut(id)
                    .expect("mode entry disappeared after initialization")
                    .finish_initialization();
            });
            id
        };
        let kill = args
            .as_ref()
            .map_or(0, |arguments| arguments.flag_count(b'k') as i32);
        let window_key = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("mode pane disappeared");
            pane.mode_entry_mut(mode_id)
                .expect("active mode entry disappeared")
                .set_kill_count(kill);
            pane.insert_flags(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
            pane.window_key()
                .expect("mode pane window key")
        });
        layout_fix_panes(core, original_window, None);
        crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window_key);
        crate::app::server_actions::ServerActions::new(core).status_window(window_key);
        window_fire_pane_mode_changed(
            core,
            PaneModeNotification::Entered,
            pane_key,
            previous_name,
            Some(name),
            true,
        );
        window_fire_pane_mode_changed(
            core,
            PaneModeNotification::Changed,
            pane_key,
            previous_name,
            Some(name),
            true,
        );
        true
    }

    pub(crate) fn with_mode<T>(&self, id: ModeId, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> Option<T> {
        let found = self
            .core
            .with_registry_mut(|registry| {
                let Some(pane) = registry.pane_mut(id.pane) else {
                    return false;
                };
                let Some(entry) = pane.mode_entry_mut(id) else {
                    return false;
                };
                entry.enter_dispatch();
                true
            });
        if !found {
            return None;
        }
        let mut context = ModeCtx::new(self.core, id);
        let result = callback(&mut context);
        let release = self
            .core
            .with_registry_mut(|registry| {
                let Some(pane) = registry.pane_mut(id.pane) else {
                    return false;
                };
                let Some(entry) = pane.mode_entry_mut(id) else {
                    return false;
                };
                entry.leave_dispatch()
            });
        if release {
            drop(self.take_entry(id));
        }
        Some(result)
    }

    /// Keeps a removed entry available during teardown and any enclosing mode dispatch.
    pub(super) fn release_entry(&self, id: ModeId) {
        let core = self.core;
        let callback = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(id.pane)
                .expect("mode pane disappeared during teardown");
            let entry = pane
                .mode_entry_mut(id)
                .expect("mode entry disappeared during teardown");
            entry.mark_removed();
            entry
                .descriptor()
                .free
        });
        let mut context = ModeCtx::new(core, id);
        callback(&mut context, ());
        let release = core.with_registry(|registry| {
            let Some(pane) = registry.pane(id.pane) else {
                return false;
            };
            let Some(entry) = pane.find_mode_entry(id) else {
                return false;
            };
            !entry.is_dispatching()
        });
        if release {
            drop(self.take_entry(id));
        }
    }

    /// Takes entry storage after its final dispatch; callers drop it outside the registry borrow.
    pub(super) fn take_entry(&self, id: ModeId) -> Box<WindowModeEntry> {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry.pane_mut(id.pane)?;
                Some(pane.take_mode_entry(id))
            })
            .expect("registered mode entry disappeared")
    }

    /// Exits the current mode, restores the next mode, then publishes notifications before optional pane kill.
    pub(crate) fn reset_pane(&self, pane_key: PaneKey) {
        let core = self.core;
        let removed = core.with_registry_mut(|registry| {
            let pane = registry.pane_mut(pane_key)?;
            pane.current_mode_id()?;
            let id = pane.remove_mode_from_stack(0);
            let entry = pane.mode_entry(id);
            Some((
                id,
                entry
                    .descriptor()
                    .name
                    .to_bytes(),
                entry.kill_on_exit(),
            ))
        });
        let Some((id, exited_name, kill)) = removed else { return };
        // Teardown may re-enter this entry before the next mode is resized.
        self.release_entry(id);
        let next = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("mode pane disappeared during teardown");
            match pane.current_mode_id() {
                Some(id) => Some((
                    id,
                    pane.mode_entry(id)
                        .descriptor(),
                    pane.size(),
                )),
                None => {
                    pane.remove_flags(PaneFlags::UNSEENCHANGES);
                    None
                }
            }
        });
        if let Some((next_id, next_descriptor, size)) = next {
            crate::log_debug!(
                "window_pane_reset_mode: next mode is {}",
                LogBytes(
                    next_descriptor
                        .name
                        .to_bytes()
                )
            );
            self.with_mode(next_id, |mode| mode.resize(size.width, size.height));
        } else {
            crate::log_debug!("window_pane_reset_mode: no next mode");
        }
        let (current_name, window_key) = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("mode pane disappeared during teardown");
            let name = pane
                .current_mode_descriptor()
                .map(|mode| {
                    mode.name
                        .to_bytes()
                });
            pane.insert_flags(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
            (
                name,
                pane.window_key()
                    .expect("mode pane window key"),
            )
        });
        layout_fix_panes(core, window_key, None);
        crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window_key);
        crate::app::server_actions::ServerActions::new(core).status_window(window_key);
        window_fire_pane_mode_changed(
            core,
            PaneModeNotification::Exited,
            id.pane,
            Some(exited_name),
            current_name,
            false,
        );
        window_fire_pane_mode_changed(
            core,
            PaneModeNotification::Changed,
            id.pane,
            Some(exited_name),
            current_name,
            false,
        );
        if kill {
            crate::app::server_actions::ServerActions::new(core).kill_pane(pane_key);
        }
    }

    /// Rechecks membership after each teardown because callbacks may remove the pane or its modes.
    pub(crate) fn reset_all(&self, pane: PaneKey) {
        while self
            .core
            .with_registry(|registry| {
                registry
                    .pane(pane)
                    .is_some_and(|pane| {
                        pane.current_mode_id()
                            .is_some()
                    })
            })
        {
            self.reset_pane(pane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod activation {
        use super::*;
        use crate::mux::window::test_support::install_mode_screen;
        use crate::terminal::screen::CursorStyle;

        fn init(context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            drop(context.install_state(
                crate::mux::window::tests::TestMode {
                    screen: Some(Box::default()),
                },
                false,
            ));
            let _tree = crate::format::FormatTree::new_with_defaults(
                context.core(),
                None,
                None,
                None,
                None,
                Some(context.pane_key()),
            );
            true
        }

        fn reject(_context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            false
        }

        fn free(_context: &mut ModeCtx<'_>, _args: ()) {}

        static MODE: WindowModeDescriptor = WindowModeDescriptor::native(
            c"activation",
            None,
            crate::ui::window_panes::WindowPanesFlags::empty(),
            init,
            free,
        );
        static REJECTED_MODE: WindowModeDescriptor = WindowModeDescriptor::native(
            c"rejected",
            None,
            crate::ui::window_panes::WindowPanesFlags::empty(),
            reject,
            free,
        );

        /// Given a pane, when a mode initializes with a reentrant format read and is selected again, then its ID stays.
        #[test]
        fn selecting_the_current_mode_preserves_its_identity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, crate::geometry::Size::default());
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                let window = pane
                    .window_key()
                    .unwrap();
                registry
                    .pin_window(window)
                    .unwrap();
            });

            // When
            assert!(
                core.modes()
                    .set_pane(pane, None, &MODE, None, None, None)
            );
            let id = core.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .current_mode_id()
            });
            assert!(id.is_some());
            assert!(
                !core
                    .modes()
                    .set_pane(pane, None, &MODE, None, None, None)
            );

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.current_mode_id(), id);
                assert_eq!(
                    pane.mode_ids()
                        .len(),
                    1
                );
                assert!(
                    pane.flags()
                        .contains(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED)
                );
            });
        }

        /// Given a visible mode, when a new mode rejects initialization, then its entry disappears and the old screen stays.
        #[test]
        fn rejected_initialization_restores_the_previous_mode() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, crate::geometry::Size::default());
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let previous = install_mode_screen(&core, pane, screen);

            // When
            assert!(
                !core
                    .modes()
                    .set_pane(pane, None, &REJECTED_MODE, None, None, None)
            );

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.current_mode_id(), Some(previous));
                assert_eq!(pane.mode_ids(), &[previous]);
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Bar);
            });
        }
    }
}
