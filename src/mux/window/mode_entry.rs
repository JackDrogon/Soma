use super::*;

pub struct WindowModeEntry {
    pub(super) id: ModeId,
    pub(super) source_pane: Option<PaneKey>,
    pub mode: &'static WindowModeDescriptor,
    pub state: Option<ModeState>,
    pub(super) initialized: bool,
    pub(super) removed: bool,
    pub(super) dispatch_depth: usize,
    pub prefix: u32,
    pub kill: i32,
}

impl WindowModeEntry {
    #[inline]
    pub(crate) fn id(&self) -> ModeId {
        self.id
    }
}

pub(super) fn new_mode_entry(
    pane: &Pane,
    source_pane: Option<&Pane>,
    descriptor: &'static WindowModeDescriptor,
    instance: ModeInstance,
) -> Box<WindowModeEntry> {
    let source_pane = source_pane.map(Pane::model_key);
    let id = ModeId {
        pane: pane.model_key(),
        instance,
    };
    Box::new(WindowModeEntry {
        id,
        source_pane,
        mode: descriptor,
        state: None,
        initialized: false,
        removed: false,
        dispatch_depth: 0,
        prefix: 1,
        kill: 0,
    })
}

pub(super) fn release_mode_entry(core: &CoreState, id: ModeId) {
    let callback = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(id.pane)
            .expect("mode pane disappeared during teardown");
        let entry = pane
            .mode_entries
            .get_mut(&id)
            .expect("mode entry disappeared during teardown");
        entry.removed = true;
        entry
            .mode
            .free
    });
    let mut context = ModeCtx::new(core, id);
    callback(&mut context, ());
    let release = core.with_registry(|registry| {
        let Some(pane) = registry.pane(id.pane) else {
            return false;
        };
        let Some(entry) = pane
            .mode_entries
            .get(&id)
        else {
            return false;
        };
        entry.dispatch_depth == 0
    });
    if release {
        drop(take_mode_entry(core, id));
    }
}

pub(super) fn take_mode_entry(core: &CoreState, id: ModeId) -> Box<WindowModeEntry> {
    core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(id.pane)?;
        Some(pane.take_mode_entry(id))
    })
    .expect("registered mode entry disappeared")
}

pub fn window_pane_set_mode(
    core: &CoreState,
    pane_key: PaneKey,
    source_pane: Option<PaneKey>,
    descriptor: &'static WindowModeDescriptor,
    item: Option<QueueItemId>,
    target: Option<&FindState>,
    mut args: Option<&mut Args>,
) -> i32 {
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
            return 1;
        }
        if current_descriptor.flags & WINDOW_MODE_NO_STACK != 0 {
            window_pane_reset_mode(core, pane_key);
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
            .mode_order
            .iter()
            .position(|id| ptr::eq(pane.mode_entries[id].mode, descriptor));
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
        let instance = match core.allocate_mode_instance() {
            Ok(instance) => instance,
            Err(_) => crate::fatalx!("mode identity exhausted"),
        };
        let id = core.with_registry_mut(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mode pane disappeared");
            let source = source_pane.map(|key| {
                registry
                    .pane(key)
                    .expect("source mode pane disappeared")
            });
            let entry = new_mode_entry(pane, source, descriptor, instance);
            registry
                .pane_mut(pane_key)
                .expect("mode pane disappeared")
                .insert_mode_entry(0, entry)
        });
        let initialized = Modes::new(core)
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
                    pane.mode_entries
                        .contains_key(&id)
                })
        });
        if !entry_exists {
            return 1;
        }
        if !initialized {
            let entry = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared");
                let index = pane
                    .mode_order
                    .iter()
                    .position(|&candidate| candidate == id)
                    .expect("initializing mode remains in the stack");
                pane.remove_mode_from_stack(index);
                pane.take_mode_entry(id)
            });
            drop(entry);
            return 1;
        }
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(id.pane)
                .expect("mode pane disappeared after initialization")
                .mode_entries
                .get_mut(&id)
                .expect("mode entry disappeared after initialization")
                .initialized = true;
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
        pane.mode_entries
            .get_mut(&mode_id)
            .expect("active mode entry disappeared")
            .kill = kill;
        pane.flags
            .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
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
    0
}

pub fn window_pane_reset_mode(core: &CoreState, pane_key: PaneKey) {
    let removed = core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(pane_key)?;
        pane.current_mode_id()?;
        let id = pane.remove_mode_from_stack(0);
        let entry = pane.mode_entry(id);
        Some((
            id,
            entry
                .mode
                .name
                .to_bytes(),
            entry.kill,
        ))
    });
    let Some((id, exited_name, kill)) = removed else { return };
    // Keep the removed entry dispatchable during free, before resizing the next mode.
    release_mode_entry(core, id);
    let next = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("mode pane disappeared during teardown");
        match pane.current_mode_id() {
            Some(id) => Some((
                id,
                pane.mode_entry(id)
                    .mode,
                pane.sx,
                pane.sy,
            )),
            None => {
                pane.flags
                    .remove(PaneFlags::UNSEENCHANGES);
                None
            }
        }
    });
    if let Some((next_id, next_descriptor, width, height)) = next {
        crate::log_debug!(
            "window_pane_reset_mode: next mode is {}",
            LogBytes(
                next_descriptor
                    .name
                    .to_bytes()
            ),
        );
        Modes::new(core).with_mode(next_id, |mode| mode.resize(width, height));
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
        pane.flags
            .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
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
    if kill != 0 {
        crate::app::server_actions::ServerActions::new(core).kill_pane(pane_key);
    }
}

pub fn window_pane_reset_mode_all(core: &CoreState, pane: PaneKey) {
    while core.with_registry(|registry| {
        registry
            .pane(pane)
            .is_some_and(|pane| {
                pane.current_mode_id()
                    .is_some()
            })
    }) {
        window_pane_reset_mode(core, pane);
    }
}

pub(crate) fn window_pane_mode(pane: &Pane) -> i32 {
    if let Some(descriptor) = pane.current_mode_descriptor() {
        if ptr::eq(descriptor, &window_copy_mode) {
            return WINDOW_PANE_COPY_MODE;
        }
        if ptr::eq(descriptor, &window_view_mode) {
            return WINDOW_PANE_VIEW_MODE;
        }
    }
    WINDOW_PANE_NO_MODE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::test_support::install_mode_screen;
    use crate::terminal::screen::CursorStyle;

    /// A registered pane in a window, as required by format defaults.
    fn mode_pane(core: &CoreState) -> PaneKey {
        let model = core.handle();
        core.with_registry_mut(|registry| {
            let mut window = Box::new(window_empty());
            window.model = Some(model);
            window
                .layout
                .model = Some(model);
            let window_key = registry
                .try_insert_window(window)
                .unwrap_or_else(|_| panic!("test window registration"));
            registry
                .window_mut(window_key)
                .unwrap()
                .key = Some(window_key);
            let mut pane = Box::new(Pane::empty());
            pane.model = Some(model);
            pane.window = Some(window_key);
            pane.base_mut()
                .cursor_style = CursorStyle::Block;
            let pane_key = registry
                .try_insert_pane(pane)
                .unwrap_or_else(|_| panic!("test pane registration"));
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
            window.active = Some(pane_key);
            pane_key
        })
    }

    /// Given a mode screen, when its stack entry is popped, then formats return to the base screen.
    #[test]
    fn visible_screen_formats_follow_the_mode_stack() {
        // Given
        let core = crate::app::core::test_core();
        let pane = mode_pane(&core);
        let mut screen = Screen::default();
        screen.cursor_style = CursorStyle::Bar;
        screen.mode = ScreenMode::BRACKET_PASTE;
        let mode = install_mode_screen(&core, pane, screen);

        // When / Then
        let mut tree = crate::format::FormatTree::new_with_defaults(&core, None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("bar,1"));
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .unwrap();
            assert_eq!(pane.remove_mode_from_stack(0), mode);
            drop(pane.take_mode_entry(mode));
        });
        let mut tree = crate::format::FormatTree::new_with_defaults(&core, None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("block,0"));
    }

    /// Given a shared mode-state borrow, reading the visible screen takes another shared borrow.
    #[test]
    fn visible_screen_reads_beside_a_shared_mode_borrow() {
        // Given
        let core = crate::app::core::test_core();
        let pane = mode_pane(&core);
        let mut screen = Screen::default();
        screen.cursor_style = CursorStyle::Bar;
        let mode = install_mode_screen(&core, pane, screen);
        let state = core
            .modes()
            .with_mode(mode, |context| context.state::<crate::mux::window::tests::TestMode>())
            .unwrap();
        let state = state.borrow();

        // When / Then
        let style = core.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .with_screen(|screen| screen.cursor_style)
        });
        assert_eq!(style, CursorStyle::Bar);
        assert_eq!(
            state
                .screen
                .cursor_style,
            style,
            "the shared mode borrow remains live beside the read"
        );
    }

    #[test]
    fn mode_init_installs_state_before_reentrant_format_query() {
        crate::mux::window::tests::mode_init_installs_state_before_reentrant_format_query();
    }

    #[test]
    fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        crate::mux::window::tests::self_removing_mode_keeps_nested_dispatch_and_teardown_order();
    }

    #[test]
    fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        crate::mux::window::tests::pane_screen_uses_only_initialized_modes_in_stack_order();
    }
}
