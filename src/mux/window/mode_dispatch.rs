use super::*;

pub(crate) fn resolve_mode_pane(model: ModelHandle, key: Option<PaneKey>) -> *mut Pane {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    // SAFETY: mode state only resolves panes on the server role thread while the core is live.
    unsafe {
        model.with_registry(|registry| {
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

    pub(crate) fn session_pointer(&self, key: Option<SessionKey>) -> *mut Session {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        self.core
            .with_registry(|registry| {
                registry
                    .session(key)
                    .map_or(ptr::null_mut(), |session| ptr::from_ref(session).cast_mut())
            })
    }

    pub(crate) fn winlink_pointer(&self, key: Option<WinLinkKey>) -> *mut WinLink {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        self.core
            .with_registry(|registry| {
                registry
                    .winlink(key)
                    .map_or(ptr::null_mut(), |winlink| ptr::from_ref(winlink).cast_mut())
            })
    }

    pub(crate) fn id(&self) -> ModeId {
        self.id
    }

    pub(crate) fn pane_key(&self) -> PaneKey {
        self.id
            .pane
    }

    pub(crate) fn pane(&self) -> *mut Pane {
        resolve_mode_pane(
            self.core
                .handle(),
            Some(self.pane_key()),
        )
    }

    pub(crate) fn source_pane(&self) -> *mut Pane {
        let source = self.with_entry(|entry| entry.source_pane);
        resolve_mode_pane(
            self.core
                .handle(),
            source,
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

    pub unsafe fn resize(&mut self, width: u32, height: u32) {
        if let Some(callback) = self.callback(|descriptor| descriptor.resize) {
            callback(self, (width, height));
        }
    }

    pub unsafe fn update(&mut self) {
        if let Some(callback) = self.callback(|descriptor| descriptor.update) {
            callback(self, ());
        }
    }

    pub unsafe fn style_changed(&mut self) {
        if let Some(callback) = self.callback(|descriptor| descriptor.style_changed) {
            callback(self, ());
        }
    }

    pub unsafe fn key(&mut self, arguments: ModeKeyArgs<'_>) {
        if let Some(callback) = self
            .descriptor()
            .key
        {
            callback(self, arguments);
        }
    }

    pub unsafe fn key_table(&mut self) -> Option<&'static CStr> {
        match self.callback(|descriptor| descriptor.key_table) {
            Some(callback) => Some(callback(self, ())),
            None => None,
        }
    }

    pub unsafe fn command(&mut self, arguments: ModeCommandArgs<'_>) {
        if let Some(callback) = self
            .descriptor()
            .command
        {
            callback(self, arguments);
        }
    }

    pub unsafe fn formats(&mut self, tree: &mut FormatTree) {
        if let Some(callback) = self
            .descriptor()
            .formats
        {
            callback(self, tree);
        }
    }

    pub unsafe fn screen(&mut self) -> Option<*mut Screen> {
        match self.callback(|descriptor| descriptor.screen) {
            Some(callback) => Some(callback(self, ())),
            None => None,
        }
    }
}

impl CoreState {
    pub(crate) fn with_mode<T>(&self, id: ModeId, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> Option<T> {
        let found = self.with_registry_mut(|registry| {
            let Some(pane) = registry.pane_mut(id.pane) else {
                return false;
            };
            let Some(entry) = pane
                .mode_entries
                .get_mut(&id)
            else {
                return false;
            };
            entry.dispatch_depth += 1;
            true
        });
        if !found {
            return None;
        }
        let mut context = ModeCtx::new(self, id);
        let result = callback(&mut context);
        let release = self.with_registry_mut(|registry| {
            let Some(pane) = registry.pane_mut(id.pane) else {
                return false;
            };
            let Some(entry) = pane
                .mode_entries
                .get_mut(&id)
            else {
                return false;
            };
            entry.dispatch_depth -= 1;
            entry.removed && entry.dispatch_depth == 0
        });
        if release {
            drop(take_mode_entry(self, id));
        }
        Some(result)
    }
}
