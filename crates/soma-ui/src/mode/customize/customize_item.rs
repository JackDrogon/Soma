use std::cell::RefCell;
use std::rc::Weak;

use bstr::BString;
use soma_config::key_bindings::key_binding::KeyBinding;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_kernel::key::key::Key;

use super::customize_mode_state::CustomizeModeState;
use super::customize_owner::CustomizeOwner;

/// An owned row snapshot; its weak mode link does not extend the mode lifetime.
/// Mirrors `struct window_customize_itemdata`, replacing live option/environment
/// pointers with owner identities. Delayed edits must revalidate those owners or resolve the binding again.
#[derive(Clone)]
pub struct CustomizeItem {
    /// Weak link to the installed mode; deferred edits upgrade it and must not revive an exited mode.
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
    /// Creates a blank option-row snapshot whose caller fills the scope, owner and value identity.
    /// Corresponds to `window_customize_add_item()` without retaining the mode strongly.
    pub fn new(mode: Weak<RefCell<CustomizeModeState>>) -> Self {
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

    /// Borrows the weak mode identity without extending the installed mode's lifetime.
    pub fn mode(&self) -> &Weak<RefCell<CustomizeModeState>> {
        &self.mode
    }

    /// Returns the resource kind represented by this row.
    pub fn r#type(&self) -> CustomizeItemKind {
        self.r#type
    }

    /// Sets the resource kind represented by this row.
    pub fn set_type(&mut self, kind: CustomizeItemKind) {
        self.r#type = kind;
    }

    /// Returns whether this row belongs to options or hooks.
    pub fn option_type(&self) -> CustomizeOptionKind {
        self.option_type
    }

    /// Sets whether this row belongs to options or hooks.
    pub fn set_option_type(&mut self, option_type: CustomizeOptionKind) {
        self.option_type = option_type;
    }

    /// Returns the scope used to resolve this row's owner.
    pub fn scope(&self) -> CustomizeScope {
        self.scope
    }

    /// Sets the scope used to resolve this row's owner.
    pub fn set_scope(&mut self, scope: CustomizeScope) {
        self.scope = scope;
    }

    /// Borrows the key-table name retained by this row.
    pub fn table(&self) -> &BString {
        &self.table
    }

    /// Replaces the key-table name retained by this row.
    pub fn set_table(&mut self, table: BString) {
        self.table = table;
    }

    /// Sets the binding key retained by this row.
    pub fn set_key(&mut self, key: Key) {
        self.key = key;
    }

    /// Returns the non-owning store identity used for row revalidation.
    pub fn owner(&self) -> CustomizeOwner {
        self.owner
    }

    /// Sets the non-owning store identity used for row revalidation.
    pub fn set_owner(&mut self, owner: CustomizeOwner) {
        self.owner = owner;
    }

    /// Returns the environment visibility retained by this row.
    pub fn environ_hidden(&self) -> bool {
        self.environ_hidden
    }

    /// Sets the environment visibility retained by this row.
    pub fn set_environ_hidden(&mut self, environ_hidden: bool) {
        self.environ_hidden = environ_hidden;
    }

    /// Borrows the raw resource name retained by this row.
    pub fn name(&self) -> &BString {
        &self.name
    }

    /// Replaces the raw resource name retained by this row.
    pub fn set_name(&mut self, name: BString) {
        self.name = name;
    }

    /// Replaces the array-element key, using `None` for a scalar or whole-array row.
    pub fn set_array_key(&mut self, array_key: Option<BString>) {
        self.array_key = array_key;
    }

    /// Resolves the current binding of this row without retaining a key-table borrow.
    /// Port of `window_customize_get_key()`; returns `None` if the table or binding has disappeared.
    pub fn binding(&self, bindings: &KeyBindings) -> Option<KeyBinding> {
        let table = KeyTableRef::lookup(bindings, &self.table, false)?;
        let binding = table
            .table()
            .binding_cloned(self.key);
        table.release();
        binding
    }

    /// Borrows the array-element key, or `None` for a scalar or whole-array row.
    pub fn array_key(&self) -> Option<&[u8]> {
        self.array_key
            .as_ref()
            .map(|key| key.as_slice())
    }
}

/// Display and edit scope of a customize row, mirroring `enum window_customize_scope`.
/// Distinguishes local overrides, global defaults and environment stores when resolving the target owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeScope {
    /// A grouping row with no editable store.
    None,
    /// A binding resolved by its key-table name and key.
    Key,
    /// Server-wide options with no parent option store.
    Server,
    /// Default session options inherited by individual sessions.
    GlobalSession,
    /// Options stored on the target session rather than its global parent.
    Session,
    /// Default window options inherited by windows and their panes.
    GlobalWindow,
    /// Options stored on the target window rather than its global parent.
    Window,
    /// Options stored on the target pane, inheriting through its window.
    Pane,
    /// Variables in the server's global environment store.
    GlobalEnvironment,
    /// Variables in the target session's environment store.
    SessionEnvironment,
}
/// Option-group classification, mirroring `enum window_customize_option_type`.
/// Hooks include event monitors and registered user hooks as well as schema hook options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeOptionKind {
    /// Ordinary configuration entries, excluding hook and monitor rows.
    Options,
    /// Hook commands, including monitor hooks and registered user hooks.
    Hooks,
}
/// Resource represented by a row, mirroring `enum window_customize_item_type`.
/// Determines whether edits resolve an option owner, a key binding or an environment entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeItemKind {
    /// A scalar option, whole array or array element resolved through an option owner.
    Option,
    /// A binding or its detail row resolved through a key table.
    Key,
    /// A variable resolved through a global or session environment owner.
    Environment,
}
