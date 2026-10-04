use super::*;

#[path = "state.rs"]
mod state;
pub use state::*;

/// An owned row snapshot; its weak mode link does not extend the mode lifetime.
#[derive(Clone)]
pub struct CustomizeItem {
    mode: Weak<RefCell<CustomizeModeState>>,
    r#type: CustomizeItemKind,
    option_type: CustomizeOptionKind,
    scope: CustomizeScope,
    table: BString,
    key: Key,
    owner: CustomizeOwner,
    environ_hidden: bool,
    name: BString,
    array_key: Option<BString>,
}

impl CustomizeItem {
    /// Resolves the current binding of this row without retaining a key-table borrow.
    pub(crate) fn binding(&self, core: &CoreState) -> Option<KeyBinding> {
        KeyTableRef::lookup(core, &self.table, false)?
            .table()
            .binding_cloned(self.key)
    }

    fn array_key(&self) -> Option<&[u8]> {
        self.array_key
            .as_ref()
            .map(|key| key.as_slice())
    }

    fn new(mode: Weak<RefCell<CustomizeModeState>>) -> Self {
        Self {
            mode,
            r#type: CustomizeItemKind::Option,
            option_type: CustomizeOptionKind::Options,
            scope: CustomizeScope::None,
            table: BString::default(),
            key: Key::NONE,
            owner: CustomizeOwner::default(),
            environ_hidden: false,
            name: BString::default(),
            array_key: None,
        }
    }
}
