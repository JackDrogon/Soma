use super::*;
use crate::ui::prompt::PromptFlags;

#[path = "commands.rs"]
mod commands;
#[path = "draw.rs"]
mod draw;
#[path = "editor.rs"]
mod editor;
#[path = "environment.rs"]
mod environment;
#[path = "keys.rs"]
mod keys;
#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "options.rs"]
mod options;
#[path = "owner.rs"]
mod owner;
#[path = "presentation.rs"]
mod presentation;

use commands::*;
use draw::*;
use editor::*;
use environment::*;
use keys::*;
pub use lifecycle::*;
use options::*;
use owner::*;
use presentation::CustomizePresentation;

pub struct CustomizeModeState {
    pane: ModePane,
    tree: ModeTree,
    weak: Weak<RefCell<CustomizeModeState>>,
    editor: Option<Box<SpawnEditorState>>,
    presentation: CustomizePresentation,
    prompt_flags: PromptFlags,
    menu_items: [(&'static [u8], Key); 11],
    fs: FindState,
    change: CustomizeChange,
}

struct CustomizeGroup<'a> {
    title: &'a [u8],
    tag: u64,
}

impl CustomizeModeState {
    /// Routes an add operation by the selected group, reporting whether it opened a prompt.
    fn add_current(&self, core: &CoreState, client: Option<ClientKey>) -> bool {
        let mut target = FindState::default();
        let name = self
            .tree
            .current_name();
        if self
            .fs
            .is_valid(core)
        {
            target.copy_from(&self.fs);
        } else {
            target.fill_from_pane(
                core,
                self.pane
                    .key()
                    .expect("customize mode pane"),
                FindFlags::empty(),
            );
        }

        let (scope, kind) = match name.as_slice() {
            b"Server Options" => (CustomizeScope::Server, CustomizeOptionKind::Options),
            b"Session Options" => (CustomizeScope::Session, CustomizeOptionKind::Options),
            b"Window & Pane Options" => (CustomizeScope::Pane, CustomizeOptionKind::Options),
            b"Session Hooks" => (CustomizeScope::Session, CustomizeOptionKind::Hooks),
            b"Window & Pane Hooks" => (CustomizeScope::Pane, CustomizeOptionKind::Hooks),
            b"Global Environment" | b"Session Environment" => {
                let scope = if name == b"Global Environment" {
                    CustomizeScope::GlobalEnvironment
                } else {
                    CustomizeScope::SessionEnvironment
                };
                window_customize_add_environment(
                    core,
                    client,
                    self,
                    scope,
                    window_customize_owner(scope, &target),
                );
                return true;
            }
            _ => {
                let Some(table) = name.strip_prefix(b"Key Table - ") else {
                    return false;
                };
                window_customize_add_key(core, client, self, table);
                return true;
            }
        };
        window_customize_add_option(core, client, self, scope, window_customize_owner(scope, &target), kind);
        true
    }

    /// Applies an unset/reset to one owned row snapshot before notifying option dependents.
    pub(super) fn change_item(&self, core: &CoreState, item: &CustomizeItem) {
        let kind = item.r#type;
        match self.change {
            CustomizeChange::Unset => match kind {
                CustomizeItemKind::Key => self.unset_key(core, item),
                CustomizeItemKind::Environment => window_customize_unset_environment(core, self, item),
                CustomizeItemKind::Option => CustomizeOptions::new(core, self).unset(item),
            },
            CustomizeChange::Reset => match kind {
                CustomizeItemKind::Key => self.reset_key(core, item),
                CustomizeItemKind::Option => CustomizeOptions::new(core, self).reset(item),
                CustomizeItemKind::Environment => {}
            },
        }
        if kind == CustomizeItemKind::Option {
            OptionChanges::new(core).push(&item.name);
        }
    }

    // Keep selection movement before deleting the binding represented by the current row.
    fn unset_key(&self, core: &CoreState, item: &CustomizeItem) {
        let Some(binding) = item.binding(core) else { return };
        if self.is_current_item(item) {
            self.tree
                .up(false);
        }
        core.key_bindings()
            .remove_binding(core.utf8(), binding.table_name(), binding.key());
    }

    // A reset that removes an added binding must move off its row just like an unset.
    fn reset_key(&self, core: &CoreState, item: &CustomizeItem) {
        let Some(binding) = item.binding(core) else { return };
        let default_binding = KeyTableRef::lookup(core, binding.table_name(), false).and_then(|table| {
            table
                .table()
                .default_binding_cloned(binding.key())
        });
        if default_binding
            .as_ref()
            .is_some_and(|default_binding| Rc::ptr_eq(binding.command_list(), default_binding.command_list()))
        {
            return;
        }
        if default_binding.is_none() && self.is_current_item(item) {
            self.tree
                .up(false);
        }
        core.key_bindings()
            .reset_binding(core.utf8(), binding.table_name(), binding.key());
    }

    fn is_current_item(&self, item: &CustomizeItem) -> bool {
        let current = self
            .tree
            .current_item()
            .customize();
        current
            .as_ref()
            .is_some_and(|current| ptr::eq(current.as_ref(), item))
    }

    pub(super) fn callback_snapshot(&self) -> Self {
        Self {
            pane: self.pane,
            tree: self
                .tree
                .clone(),
            weak: self
                .weak
                .clone(),
            editor: None,
            presentation: self
                .presentation
                .clone(),
            prompt_flags: self.prompt_flags,
            menu_items: self.menu_items,
            fs: self.fs,
            change: self.change,
        }
    }
}

impl ModeStateScreen for CustomizeModeState {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.tree
            .with_screen(read)
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        self.tree
            .with_screen_slot(access)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeChange {
    Unset,
    Reset,
}
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(in crate::ui::window_customize) struct CustomizeOwner {
    pub(super) name: CustomizeOwnerName,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
#[repr(u8)]
pub(in crate::ui::window_customize) enum CustomizeOwnerName {
    #[default]
    None,
    Server,
    GlobalSession,
    GlobalWindow,
    GlobalEnvironment,
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeScope {
    None,
    Key,
    Server,
    GlobalSession,
    Session,
    GlobalWindow,
    Window,
    Pane,
    GlobalEnvironment,
    SessionEnvironment,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeOptionKind {
    Options,
    Hooks,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeItemKind {
    Option,
    Key,
    Environment,
}
pub struct CustomizeEditState {
    edit_type: CustomizeEditKind,
    item: Rc<CustomizeItem>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeEditKind {
    Option,
    KeyCommand,
    KeyNote,
    Environment,
}
pub const OPTIONS_TABLE_SERVER: i32 = 0x1;
pub const OPTIONS_TABLE_SESSION: i32 = 0x2;
pub const OPTIONS_TABLE_WINDOW: i32 = 0x4;
pub const WINDOW_CUSTOMIZE_DEFAULT_FORMAT: &CStr =
    c"#{?is_option,#{?option_is_global,,#[reverse](#{option_scope})#[default] }#[fg=themelightgrey]#[ignore]#{option_value}#{?option_unit, #{option_unit},},#{?is_environment,#[fg=themelightgrey]#[ignore]#{environment_value},#{key}}}";
impl CustomizeModeState {
    pub(super) fn new_item(&self) -> Box<CustomizeItem> {
        Box::new(CustomizeItem::new(
            self.weak
                .clone(),
        ))
    }

    /// Resolve the mode target again before using an item whose owner may have disappeared.
    fn check_item(&self, core: &CoreState, item: &CustomizeItem, target: Option<&mut FindState>) -> i32 {
        let mut own_target = FindState::default();
        let target = match target {
            Some(target) => target,
            None => &mut own_target,
        };
        if self
            .fs
            .is_valid(core)
        {
            target.copy_from(&self.fs);
        } else {
            target.fill_from_pane(
                core,
                self.pane
                    .key()
                    .expect("customize pane"),
                FindFlags::empty(),
            );
        }
        let owner = item.owner;
        (owner == window_customize_owner(item.scope, target)) as i32
    }

    fn build(&self, core: &CoreState, filter: Option<&BStr>) {
        let mut target = FindState::default();
        if self
            .fs
            .is_valid(core)
        {
            target.copy_from(&self.fs);
        } else {
            target.fill_from_pane(
                core,
                self.pane
                    .key()
                    .expect("customize pane"),
                FindFlags::empty(),
            );
        }
        let server_owners = [(CustomizeScope::Server, CustomizeOwner::new(CustomizeOwnerName::Server))];
        let session_owners = [
            (CustomizeScope::GlobalSession, CustomizeOwner::new(CustomizeOwnerName::GlobalSession)),
            (CustomizeScope::Session, window_customize_owner(CustomizeScope::Session, &target)),
        ];
        let window_owners = [
            (CustomizeScope::GlobalWindow, CustomizeOwner::new(CustomizeOwnerName::GlobalWindow)),
            (CustomizeScope::Window, window_customize_owner(CustomizeScope::Window, &target)),
            (CustomizeScope::Pane, window_customize_owner(CustomizeScope::Pane, &target)),
        ];
        let mut format = FormatTree::from_state(core, None, None, &target);
        format.add(b"is_option", |message| message.bytes(b"1"));
        format.add(b"is_key", |message| message.bytes(b"0"));
        format.add(b"is_environment", |message| message.bytes(b"0"));
        let options = CustomizeOptions::new(core, self);
        options.build_options(
            CustomizeGroup {
                title: b"Server Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_SERVER << 1) as u64) | 1,
            },
            &server_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Session Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            },
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Window & Pane Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
            },
            &window_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Session Hooks",
                tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            },
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Hooks,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Window & Pane Hooks",
                tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
            },
            &window_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Hooks,
        );
        let environment = CustomizeEnvironment::new(core, self);
        environment.build_environment(
            b"Global Environment",
            (3u64 << 62) | (2u64 << 8) | 1,
            (CustomizeScope::GlobalEnvironment, CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment)),
            &mut format,
            filter,
            &target,
        );
        environment.build_environment(
            b"Session Environment",
            (3u64 << 62) | (2u64 << 8) | 3,
            (
                CustomizeScope::SessionEnvironment,
                window_customize_owner(CustomizeScope::SessionEnvironment, &target),
            ),
            &mut format,
            filter,
            &target,
        );
        drop(format);
        // Key tables have their own format context, as in the upstream build order.
        let mut format = FormatTree::from_state(core, None, None, &target);
        format.add(b"is_environment", |message| message.bytes(b"0"));
        let keys = CustomizeKeys::new(self);
        for table in KeyTableRef::all(core) {
            let table = table.table();
            if !table
                .bindings()
                .is_empty()
            {
                keys.build_keys(core, table, filter, &target);
            }
        }
    }
}

impl TreeMode for CustomizeModeState {
    fn has_preview() -> bool {
        true
    }

    fn build(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _sort: &mut SortCriteria,
        _tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<CustomizeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        snapshot.build(context.core(), filter);
    }

    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut crate::ui::mode_tree::TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<CustomizeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.customize();
        CustomizeDraw::new(&snapshot).draw(context.core(), item.as_deref(), draw, width, height);
    }

    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _screen_height: u32) -> Option<u32> {
        Some(12)
    }

    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<crate::ui::mode_tree::ModeTreeHelp> {
        Some(crate::ui::mode_tree::ModeTreeHelp {
            width: 52,
            item: b"item",
            lines: &WINDOW_CUSTOMIZE_HELP_LINES,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod missing_targets {
        use super::*;

        /// Given a new row without a live binding, when unset or reset, then no key table is created.
        #[test]
        fn changes_to_missing_targets_leave_key_tables_empty() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = crate::ui::mode_tree::test_support::tree();
            let state = CustomizeModeState {
                pane: tree.pane_handle(),
                tree,
                weak: Weak::new(),
                editor: None,
                presentation: CustomizePresentation::new(None),
                prompt_flags: PromptFlags::empty(),
                menu_items: [(b"", Key::NONE); 11],
                fs: FindState::default(),
                change: CustomizeChange::Unset,
            };
            let item = state.new_item();
            // When
            state.unset_key(&core, &item);
            state.reset_key(&core, &item);
            // Then
            assert!(KeyTableRef::all(&core).is_empty());
        }
    }
}
