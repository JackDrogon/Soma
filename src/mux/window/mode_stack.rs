use super::*;

pub struct WindowModeEntry {
    pub(super) model: ModelHandle,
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

    pub(crate) fn deadline_owner(&self) -> (ModelHandle, DeadlineOwner) {
        (
            self.model,
            self.id
                .deadline_owner(),
        )
    }

    pub(super) fn screen(&self) -> *mut Screen {
        self.state
            .as_ref()
            .expect("initialized mode state is absent")
            .screen()
    }

    #[inline]
    pub fn pane(&self) -> *mut Pane {
        resolve_mode_pane(
            self.model,
            Some(
                self.id
                    .pane,
            ),
        )
    }

    #[inline]
    pub fn source_pane(&self) -> *mut Pane {
        resolve_mode_pane(self.model, self.source_pane)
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
        model: pane.model(),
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

pub(super) unsafe fn release_mode_entry(core: &CoreState, id: ModeId) {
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

pub unsafe fn window_pane_set_mode(
    pane_pointer: *mut Pane,
    source_pane_pointer: *mut Pane,
    mode_pointer: *const WindowModeDescriptor,
    item: Option<QueueItemId>,
    target: *const FindState,
    args: *mut Args,
) -> i32 {
    let descriptor = &*mode_pointer;
    let window_pointer = (&*pane_pointer).window();
    let name = descriptor
        .name
        .as_ptr();
    if let Some(current_descriptor) = (*pane_pointer).current_mode_descriptor() {
        if ptr::eq(current_descriptor, descriptor) {
            return 1;
        }
        if current_descriptor.flags & WINDOW_MODE_NO_STACK != 0 {
            window_pane_reset_mode(pane_pointer);
        }
    }
    let previous_name = match (*pane_pointer).current_mode_descriptor() {
        Some(previous) => previous
            .name
            .as_ptr(),
        None => ptr::null(),
    };
    let pane = &*pane_pointer;
    let existing = pane
        .mode_order
        .iter()
        .position(|id| ptr::eq(pane.mode_entries[id].mode, descriptor));
    let mode_id = if let Some(index) = existing {
        (*pane_pointer).move_mode_to_front(index)
    } else {
        let instance = match (*pane_pointer)
            .model()
            .allocate_mode_instance()
        {
            Ok(instance) => instance,
            Err(_) => crate::fatalx!("mode identity exhausted"),
        };
        let entry = new_mode_entry(&*pane_pointer, source_pane_pointer.as_ref(), descriptor, instance);
        let id = (*pane_pointer).insert_mode_entry(0, entry);
        let core = (*pane_pointer)
            .model()
            .state();
        let init = core.with_registry(|registry| {
            registry
                .pane(id.pane)
                .expect("mode pane disappeared before initialization")
                .mode_entries[&id]
                .mode
                .init
        });
        let initialized = core
            .with_mode(id, |context| {
                init(
                    context,
                    ModeInitArgs {
                        item,
                        target: target.as_ref(),
                        arguments: args.as_mut(),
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
            let index = (*pane_pointer)
                .mode_order
                .iter()
                .position(|&candidate| candidate == id)
                .expect("initializing mode remains in the stack");
            (*pane_pointer).remove_mode_from_stack(index);
            drop((*pane_pointer).take_mode_entry(id));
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
    (*pane_pointer)
        .mode_entries
        .get_mut(&mode_id)
        .expect("active mode entry disappeared")
        .kill = kill;
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    layout_fix_panes(&mut *window_pointer, None);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    window_fire_pane_mode_changed(PaneModeNotification::Entered, pane_pointer, previous_name, name, 1);
    window_fire_pane_mode_changed(PaneModeNotification::Changed, pane_pointer, previous_name, name, 1);
    0
}

pub unsafe fn window_pane_reset_mode(pane_pointer: *mut Pane) {
    if (*pane_pointer)
        .mode_order
        .is_empty()
    {
        return;
    }
    let id = (*pane_pointer).remove_mode_from_stack(0);
    let entry = ptr::from_ref((*pane_pointer).mode_entry(id)).cast_mut();
    let exited_name = (*entry)
        .mode
        .name
        .as_ptr();
    let kill = (*entry).kill;
    let core = (*pane_pointer)
        .model()
        .state();
    release_mode_entry(core, id);
    if let Some(next_id) = (&*pane_pointer).current_mode_id() {
        let next_descriptor = (&*pane_pointer)
            .mode_entry(next_id)
            .mode;
        crate::log_debug!(
            "window_pane_reset_mode: next mode is {}",
            LogBytes(
                next_descriptor
                    .name
                    .to_bytes()
            ),
        );
        core.with_mode(next_id, |mode| mode.resize((*pane_pointer).sx, (*pane_pointer).sy));
    } else {
        (*pane_pointer)
            .flags
            .remove(PaneFlags::UNSEENCHANGES);
        crate::log_debug!("window_pane_reset_mode: no next mode");
    }
    let current_name = match (&*pane_pointer).current_mode_descriptor() {
        Some(descriptor) => descriptor
            .name
            .as_ptr(),
        None => ptr::null(),
    };
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    let window_pointer = (&*pane_pointer).window();
    layout_fix_panes(&mut *window_pointer, None);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    window_fire_pane_mode_changed(PaneModeNotification::Exited, pane_pointer, exited_name, current_name, 0);
    window_fire_pane_mode_changed(PaneModeNotification::Changed, pane_pointer, exited_name, current_name, 0);
    if kill != 0 {
        server_kill_pane(pane_pointer);
    }
}

pub unsafe fn window_pane_reset_mode_all(pane_pointer: *mut Pane) {
    while !(*pane_pointer)
        .mode_order
        .is_empty()
    {
        window_pane_reset_mode(pane_pointer);
    }
}

pub unsafe fn window_pane_mode(pane: *mut Pane) -> i32 {
    let pane = &*pane;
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
