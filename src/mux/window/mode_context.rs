use super::*;

/// Callback context for one mode instance, including reentrant dispatch.
pub struct ModeCtx<'a> {
    core: &'a CoreState,
    id: ModeId,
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

    pub(crate) fn id(&self) -> ModeId {
        self.id
    }

    pub(crate) fn pane_key(&self) -> PaneKey {
        self.id
            .pane
    }

    pub(crate) fn source_pane_key(&self) -> Option<PaneKey> {
        self.with_entry(WindowModeEntry::source_pane)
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

    pub(crate) fn deadline_owner(&self) -> (CoreHandle, DeadlineOwner) {
        (
            self.core
                .handle(),
            self.id
                .deadline_owner(),
        )
    }

    pub(crate) fn prefix(&self) -> u32 {
        self.with_entry(WindowModeEntry::prefix)
    }

    pub(crate) fn set_prefix(&self, prefix: u32) {
        self.with_entry_mut(|entry| entry.set_prefix(prefix));
    }

    pub(crate) fn supports_command(&self) -> bool {
        self.with_entry(|entry| {
            entry
                .state()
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
                read(pane.mode_entry(self.id))
            })
    }

    fn with_entry_mut<R>(&self, write: impl FnOnce(&mut WindowModeEntry) -> R) -> R {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(self.pane_key())
                    .expect("mode pane disappeared during dispatch");
                let entry = pane
                    .mode_entry_mut(self.id)
                    .expect("mode entry disappeared during dispatch");
                write(entry)
            })
    }

    pub(crate) fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
        self.with_entry(|entry| {
            entry
                .state()
                .state::<T>()
        })
    }

    pub(crate) fn install_state<T: ModeStateScreen + 'static>(
        &self,
        value: T,
        supports_command: bool,
    ) -> Rc<RefCell<T>> {
        let (mode_state, state) = ModeState::new(value, supports_command);
        self.with_entry_mut(|entry| entry.install_state(mode_state));
        state
    }

    pub(crate) fn descriptor(&self) -> &'static WindowModeDescriptor {
        self.with_entry(WindowModeEntry::descriptor)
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
            let core = crate::app::core::test_support::test_core();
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
