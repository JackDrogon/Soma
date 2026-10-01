#![allow(unsafe_code)]

use super::*;

/// Callback context for one mode instance, including reentrant dispatch.
pub struct ModeCtx<'a> {
    core: &'a CoreState,
    id: ModeId,
}

pub(crate) fn resolve_mode_pane(model: ModelHandle, key: Option<PaneKey>) -> *mut Pane {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    // SAFETY: mode state only resolves panes on the server role thread while the core is live.
    unsafe {
        model
            .state()
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
            })
    }
}

impl<'a> ModeCtx<'a> {
    pub(super) fn new(core: &'a CoreState, id: ModeId) -> Self {
        Self {
            core,
            id,
        }
    }

    pub(crate) fn core(&self) -> &'a CoreState {
        self.core
    }

    pub(crate) fn client_pointer(&self, key: Option<ClientKey>) -> *mut Client {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        self.core
            .with_registry(|registry| {
                registry
                    .client(key)
                    .map_or(ptr::null_mut(), |client| ptr::from_ref(client).cast_mut())
            })
    }

    pub(crate) fn id(&self) -> ModeId {
        self.id
    }

    pub(crate) fn pane_key(&self) -> PaneKey {
        self.id
            .pane
    }

    pub(crate) fn source_pane_key(&self) -> Option<PaneKey> {
        self.with_entry(|entry| entry.source_pane)
    }

    /// Key of the window that holds this mode's pane.
    pub(crate) fn window_key(&self) -> WindowKey {
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(self.pane_key())
                    .expect("mode pane is registered");
                pane.window_key()
                    .expect("mode pane has a window")
            })
    }

    /// Names the mode pane's window as the start of an option lookup.
    pub(crate) fn window_owner(&self) -> OptionOwner {
        OptionOwner::Window(self.window_key())
    }

    pub(crate) fn pane(&self) -> *mut Pane {
        resolve_mode_pane(
            self.core
                .handle(),
            Some(self.pane_key()),
        )
    }

    pub(crate) fn deadline_owner(&self) -> (ModelHandle, DeadlineOwner) {
        (
            self.core
                .handle(),
            self.id
                .deadline_owner(),
        )
    }

    pub(crate) fn prefix(&self) -> u32 {
        self.with_entry(|entry| entry.prefix)
    }

    pub(crate) fn set_prefix(&self, prefix: u32) {
        let pane_key = self.pane_key();
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared during dispatch");
                let entry = pane
                    .mode_entries
                    .get_mut(&self.id)
                    .expect("mode entry disappeared during dispatch");
                entry.prefix = prefix;
            });
    }

    pub(crate) fn supports_command(&self) -> bool {
        self.with_entry(|entry| {
            entry
                .state
                .as_ref()
                .expect("mode state")
                .supports_command()
        })
    }

    fn with_entry<R>(&self, read: impl FnOnce(&WindowModeEntry) -> R) -> R {
        let pane_key = self.pane_key();
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("mode pane disappeared during dispatch");
                read(&pane.mode_entries[&self.id])
            })
    }

    pub(crate) fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
        let value = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        self.id
                            .pane,
                    )
                    .expect("mode pane disappeared during dispatch");
                let entry = pane
                    .mode_entries
                    .get(&self.id)
                    .expect("mode entry disappeared during dispatch");
                let state = entry
                    .state
                    .as_ref()
                    .expect("mode state is absent");
                Rc::clone(&state.value)
            });
        match Rc::downcast::<RefCell<T>>(value) {
            Ok(state) => state,
            Err(_) => panic!("wrong mode state"),
        }
    }

    pub(crate) fn install_state<T: ModeStateScreen + 'static>(
        &self,
        value: T,
        supports_command: bool,
    ) -> Rc<RefCell<T>> {
        let (mode_state, state) = ModeState::new(value, supports_command);
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(
                        self.id
                            .pane,
                    )
                    .expect("mode pane disappeared during initialization");
                let entry = pane
                    .mode_entries
                    .get_mut(&self.id)
                    .expect("mode entry disappeared during initialization");
                entry.state = Some(mode_state);
            });
        state
    }

    pub(crate) fn descriptor(&self) -> &'static WindowModeDescriptor {
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(
                        self.id
                            .pane,
                    )
                    .expect("mode pane disappeared during dispatch");
                pane.mode_entries[&self.id].mode
            })
    }

    fn callback<Args, Output>(
        &self,
        slot: impl FnOnce(&WindowModeDescriptor) -> Option<ModeCallback<Args, Output>>,
    ) -> Option<ModeCallback<Args, Output>> {
        slot(self.descriptor())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some(callback) = self.callback(|descriptor| descriptor.resize) {
            callback(self, (width, height));
        }
    }

    pub fn update(&mut self) {
        if let Some(callback) = self.callback(|descriptor| descriptor.update) {
            callback(self, ());
        }
    }

    pub fn style_changed(&mut self) {
        if let Some(callback) = self.callback(|descriptor| descriptor.style_changed) {
            callback(self, ());
        }
    }

    pub fn key(&mut self, arguments: ModeKeyArgs<'_>) {
        if let Some(callback) = self
            .descriptor()
            .key
        {
            callback(self, arguments);
        }
    }

    pub fn key_table(&mut self) -> Option<&'static CStr> {
        match self.callback(|descriptor| descriptor.key_table) {
            Some(callback) => Some(callback(self, ())),
            None => None,
        }
    }

    pub fn command(&mut self, arguments: ModeCommandArgs<'_>) {
        if let Some(callback) = self
            .descriptor()
            .command
        {
            callback(self, arguments);
        }
    }

    pub fn formats(&mut self, tree: &mut FormatTree) {
        if let Some(callback) = self
            .descriptor()
            .formats
        {
            callback(self, tree);
        }
    }

    pub(crate) fn screen(&mut self) -> Option<Rc<Screen>> {
        self.callback(|descriptor| descriptor.screen)
            .map(|callback| callback(self, ()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::slots::GenerationalKey;

    mod dispatch {
        use super::*;

        /// Given a missing pane, when dispatching its mode, then the callback is not entered.
        #[test]
        fn missing_modes_do_not_invoke_callbacks() {
            // Given
            let core = crate::app::core::test_core();
            let id = ModeId {
                pane: PaneKey::from_parts(1, 1).unwrap(),
                instance: ModeInstance::new(1).unwrap(),
            };
            let mut invoked = false;

            // When
            let result = Modes::new(&core).with_mode(id, |_| invoked = true);

            // Then
            assert_eq!(result, None, "missing mode {id:?}");
            assert!(!invoked, "a missing mode must not dispatch");
        }
    }
}
