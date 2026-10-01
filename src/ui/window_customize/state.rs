use super::*;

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
    prompt_flags: i32,
    menu_items: [(&'static [u8], Key); 11],
    fs: FindState,
    change: CustomizeChange,
}

impl CustomizeModeState {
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
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        self.tree
            .with_screen(read);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        self.tree
            .with_screen_mut(write);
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
pub use crate::platform::libc_bindings::INT_MAX;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const OPTIONS_TABLE_SERVER: i32 = 0x1 as i32;
pub const OPTIONS_TABLE_SESSION: i32 = 0x2 as i32;
pub const OPTIONS_TABLE_WINDOW: i32 = 0x4 as i32;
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
            cmd_find_copy_state(target, &self.fs);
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
            cmd_find_copy_state(&mut target, &self.fs);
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
            b"Server Options",
            (3u64 << 62) | ((OPTIONS_TABLE_SERVER << 1) as u64) | 1,
            &server_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            b"Session Options",
            (3u64 << 62) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            b"Window & Pane Options",
            (3u64 << 62) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
            &window_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            b"Session Hooks",
            (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Hooks,
        );
        options.build_options(
            b"Window & Pane Hooks",
            (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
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
            CustomizeScope::GlobalEnvironment,
            CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment),
            &mut format,
            filter,
            &target,
        );
        environment.build_environment(
            b"Session Environment",
            (3u64 << 62) | (2u64 << 8) | 3,
            CustomizeScope::SessionEnvironment,
            window_customize_owner(CustomizeScope::SessionEnvironment, &target),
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

    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, screen_height: u32) -> Option<u32> {
        Some(window_customize_height(screen_height))
    }

    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<crate::ui::mode_tree::ModeTreeHelp> {
        Some(crate::ui::mode_tree::ModeTreeHelp {
            width: 52,
            item: b"item",
            lines: &WINDOW_CUSTOMIZE_HELP_LINES,
        })
    }
}
