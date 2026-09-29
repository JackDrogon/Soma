use crate::app::core::{CoreHandle, CoreState};
use crate::app::option_changes::push_option_changes;
pub use crate::app::server_client::Client;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_copy_state, cmd_find_from_pane, cmd_find_valid_state};
use crate::environment::Environment;
use crate::events::hooks::{
    hooks_add_event, hooks_is_event, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_nputs,
    screen_write_text,
};

use crate::command::cmd::CmdList;
pub use crate::format::FormatTree;
use crate::format::{format_pretty_time, format_true};
use crate::mux::model::{ModelRegistry, PaneKey, SessionKey, WindowKey};
pub use crate::mux::spawn::SpawnEditorState;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
pub use crate::mux::window::Pane;
use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_index,
    window_pane_reset_mode,
};
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::style::{Style, style_parse_colour};
pub use crate::ui::menu::{BoxLines, MenuItem};
use crate::ui::mode_tree::{ModePane, ModeTree, TreeItem, TreeMode, TreeNodeId};
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
pub use crate::ui::sort::SortCriteria;
use crate::ui::status::status_message_set;

pub use crate::config::key_bindings::{KeyBinding, KeyTable};
use crate::config::key_bindings::{KeyTableRef, key_bindings_add, key_bindings_remove, key_bindings_reset};

use crate::config::options::{
    OPTIONS_TABLE, OptionArrayItem, OptionDef, OptionEntry, OptionError, OptionFlags, OptionKind, OptionName,
    OptionScope, OptionStore,
};
use std::cell::RefCell;
use std::ffi::CStr;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::{Rc, Weak};
use std::{mem, ptr};

use crate::platform::xmalloc::{xmalloc, xstrdup, xstrndup};

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, memcpy, strcspn, tolower, toupper};
use bstr::{BStr, BString, ByteSlice};

#[repr(C)]
pub struct CustomizeModeState {
    pub(crate) pane: ModePane,
    pub tree: ModeTree,
    weak: Weak<RefCell<CustomizeModeState>>,
    pub editor: Option<Box<SpawnEditorState>>,
    pub format: BString,
    pub hide_global: i32,
    pub hide_default: i32,
    pub prompt_flags: i32,
    menu_items: [MenuItem; 12],
    pub fs: FindState,
    pub change: CustomizeChange,
}

impl CustomizeModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }

    fn callback_snapshot(&self) -> Self {
        Self {
            pane: self.pane,
            tree: self
                .tree
                .clone(),
            weak: self
                .weak
                .clone(),
            editor: None,
            format: self
                .format
                .clone(),
            hide_global: self.hide_global,
            hide_default: self.hide_default,
            prompt_flags: self.prompt_flags,
            menu_items: self.menu_items,
            fs: self.fs,
            change: self.change,
        }
    }
}

impl ModeStateScreen for CustomizeModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        self.tree
            .screen_pointer()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CustomizeChange(pub u32);
impl CustomizeChange {
    pub const WINDOW_CUSTOMIZE_UNSET: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_RESET: Self = Self(1);
}
pub struct CustomizeItem {
    mode: Weak<RefCell<CustomizeModeState>>,
    pub r#type: CustomizeItemKind,
    pub option_type: CustomizeOptionKind,
    pub scope: CustomizeScope,
    pub table: *mut ::core::ffi::c_char,
    pub key: Key,
    owner: CustomizeOwner,
    pub environ_hidden: bool,
    pub name: *mut ::core::ffi::c_char,
    pub array_key: *mut ::core::ffi::c_char,
}

impl CustomizeItem {
    fn new(mode: Weak<RefCell<CustomizeModeState>>) -> Self {
        Self {
            mode,
            r#type: CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION,
            option_type: CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
            scope: CustomizeScope::WINDOW_CUSTOMIZE_NONE,
            table: ptr::null_mut(),
            key: Key::NONE,
            owner: CustomizeOwner::default(),
            environ_hidden: false,
            name: ptr::null_mut(),
            array_key: ptr::null_mut(),
        }
    }
}

impl Drop for CustomizeItem {
    fn drop(&mut self) {
        unsafe {
            free(
                self.table
                    .cast(),
            );
            free(
                self.name
                    .cast(),
            );
            free(
                self.array_key
                    .cast(),
            );
        }
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
struct CustomizeOwner {
    model: Option<CoreHandle>,
    name: CustomizeOwnerName,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
#[repr(u8)]
enum CustomizeOwnerName {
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

fn customize_owner<T>(owner: Option<T>) -> T {
    match owner {
        Some(owner) => owner,
        None => panic!("customize owner is gone"),
    }
}

fn customize_global_options(core: &CoreState, owner: CustomizeOwnerName) -> &RefCell<Box<OptionStore>> {
    match owner {
        CustomizeOwnerName::Server => core.global_options(),
        CustomizeOwnerName::GlobalSession => core.global_session_options(),
        CustomizeOwnerName::GlobalWindow => core.global_window_options(),
        _ => unreachable!("local owner used as a global option owner"),
    }
}

fn customize_local_options(registry: &ModelRegistry, owner: CustomizeOwnerName) -> &OptionStore {
    match owner {
        CustomizeOwnerName::Session(key) => &customize_owner(registry.session(key)).options,
        CustomizeOwnerName::Window(key) => &customize_owner(registry.window_storage(key)).options,
        CustomizeOwnerName::Pane(key) => &customize_owner(registry.pane(key)).options,
        _ => unreachable!("global owner used as a local option owner"),
    }
}

fn customize_local_options_mut(registry: &mut ModelRegistry, owner: CustomizeOwnerName) -> &mut OptionStore {
    match owner {
        CustomizeOwnerName::Session(key) => &mut customize_owner(registry.session_mut(key)).options,
        CustomizeOwnerName::Window(key) => &mut customize_owner(registry.window_mut(key)).options,
        CustomizeOwnerName::Pane(key) => &mut customize_owner(registry.pane_mut(key)).options,
        _ => unreachable!("global owner used as a local option owner"),
    }
}

impl CustomizeOwner {
    fn new(model: CoreHandle, name: CustomizeOwnerName) -> Self {
        Self {
            model: Some(model),
            name,
        }
    }

    fn with_core<R>(self, use_core: impl FnOnce(&CoreState) -> R) -> R {
        let model = self
            .model
            .expect("customize owner has no core handle");
        // SAFETY: owners are created from this mode's live role root and retained
        // only by its role-local tree items and callbacks.
        unsafe { use_core(model.state()) }
    }

    fn with_options<R>(self, use_options: impl FnOnce(&OptionStore) -> R) -> R {
        self.with_core(|core| match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let options = customize_global_options(core, self.name).borrow();
                use_options(&options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => {
                core.with_registry(|registry| use_options(customize_local_options(registry, self.name)))
            }
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        })
    }

    fn with_options_mut<R>(self, use_options: impl FnOnce(&mut OptionStore) -> R) -> R {
        self.with_core(|core| match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let mut options = customize_global_options(core, self.name).borrow_mut();
                use_options(&mut options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => {
                core.with_registry_mut(|registry| use_options(customize_local_options_mut(registry, self.name)))
            }
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        })
    }

    fn with_environment<R>(self, use_environment: impl FnOnce(&Environment) -> R) -> R {
        self.with_core(|core| match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let environment = core
                    .global_environment()
                    .borrow();
                use_environment(&environment)
            }
            CustomizeOwnerName::Session(key) => core.with_registry(|registry| {
                let session = customize_owner(registry.session(key));
                use_environment(&session.environ)
            }),
            _ => unreachable!("option owner used as an environment owner"),
        })
    }

    fn with_environment_mut<R>(self, use_environment: impl FnOnce(&mut Environment) -> R) -> R {
        self.with_core(|core| match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let mut environment = core
                    .global_environment()
                    .borrow_mut();
                use_environment(&mut environment)
            }
            CustomizeOwnerName::Session(key) => core.with_registry_mut(|registry| {
                let session = customize_owner(registry.session_mut(key));
                use_environment(&mut session.environ)
            }),
            _ => unreachable!("option owner used as an environment owner"),
        })
    }

    fn is_global_options(self) -> bool {
        matches!(
            self.name,
            CustomizeOwnerName::Server | CustomizeOwnerName::GlobalSession | CustomizeOwnerName::GlobalWindow
        )
    }

    fn parent(self) -> Option<Self> {
        match self.name {
            CustomizeOwnerName::Session(_) => Some(Self {
                name: CustomizeOwnerName::GlobalSession,
                ..self
            }),
            CustomizeOwnerName::Window(_) => Some(Self {
                name: CustomizeOwnerName::GlobalWindow,
                ..self
            }),
            CustomizeOwnerName::Pane(key) => self.with_core(|core| {
                let window = core.with_registry(|registry| {
                    customize_owner(registry.pane(key))
                        .window
                        .expect("customize pane has no window")
                });
                Some(Self {
                    name: CustomizeOwnerName::Window(window),
                    ..self
                })
            }),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CustomizeScope(pub u32);
impl CustomizeScope {
    pub const WINDOW_CUSTOMIZE_NONE: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_KEY: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_SERVER: Self = Self(2);
    pub const WINDOW_CUSTOMIZE_GLOBAL_SESSION: Self = Self(3);
    pub const WINDOW_CUSTOMIZE_SESSION: Self = Self(4);
    pub const WINDOW_CUSTOMIZE_GLOBAL_WINDOW: Self = Self(5);
    pub const WINDOW_CUSTOMIZE_WINDOW: Self = Self(6);
    pub const WINDOW_CUSTOMIZE_PANE: Self = Self(7);
    pub const WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT: Self = Self(8);
    pub const WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT: Self = Self(9);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CustomizeOptionKind(pub u32);
impl CustomizeOptionKind {
    pub const WINDOW_CUSTOMIZE_OPTIONS: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_HOOKS: Self = Self(1);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CustomizeItemKind(pub u32);
impl CustomizeItemKind {
    pub const WINDOW_CUSTOMIZE_ITEM_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_ITEM_KEY: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT: Self = Self(2);
}
pub struct CustomizeEditState {
    pub wp_id: u32,
    pub edit_type: CustomizeEditKind,
    pub item: Rc<CustomizeItem>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CustomizeEditKind(pub u32);
impl CustomizeEditKind {
    pub const WINDOW_CUSTOMIZE_EDIT_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_NOTE: Self = Self(2);
    pub const WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT: Self = Self(3);
}
pub use crate::platform::libc_bindings::INT_MAX;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const OPTIONS_TABLE_SERVER: i32 = 0x1 as i32;
pub const OPTIONS_TABLE_SESSION: i32 = 0x2 as i32;
pub const OPTIONS_TABLE_WINDOW: i32 = 0x4 as i32;
pub const WINDOW_CUSTOMIZE_DEFAULT_FORMAT: [::core::ffi::c_char; 227] = unsafe {
    mem::transmute::<
        [u8; 227],
        [::core::ffi::c_char; 227],
    >(
        *b"#{?is_option,#{?option_is_global,,#[reverse](#{option_scope})#[default] }#[fg=themelightgrey]#[ignore]#{option_value}#{?option_unit, #{option_unit},},#{?is_environment,#[fg=themelightgrey]#[ignore]#{environment_value},#{key}}}\0",
    )
};
const WINDOW_CUSTOMIZE_MENU_ITEMS: [MenuItem; 12] = [
    MenuItem {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\r'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Edit\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('e'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::RIGHT,
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('t'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\u{14}'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('T'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Changed Only\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('C'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    MenuItem {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('q'),
        command: ptr::null(),
    },
    MenuItem {
        name: ptr::null(),
        key: Key::NONE,
        command: ptr::null(),
    },
];
pub static window_customize_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"options-mode",
        Some(unsafe { CStr::from_ptr(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr()) }),
        0,
        window_customize_init,
        window_customize_mode_teardown,
    );
    descriptor.resize = Some(window_customize_mode_resize);
    descriptor.update = Some(window_customize_mode_update);
    descriptor.key = Some(window_customize_mode_key);
    descriptor
};

macro_rules! c_bytes {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}

fn window_customize_get_tag(
    option: &OptionEntry,
    item: Option<&OptionArrayItem>,
    definition: Option<&OptionDef>,
) -> u64 {
    if let Some(item) = item {
        return ptr::from_ref(item).addr() as u64;
    }
    let Some(definition) = definition else {
        return ptr::from_ref(option).addr() as u64;
    };
    let Some(index) = OPTIONS_TABLE
        .iter()
        .position(|candidate| ptr::eq(candidate, definition))
    else {
        unreachable!("option definition is in the schema table");
    };
    (2u64 << 62) | ((index as u64) << 32) | 1
}
unsafe fn window_customize_owner(
    model: CoreHandle,
    scope: CustomizeScope,
    target: &FindState,
) -> CustomizeOwner {
    let name = match scope {
        CustomizeScope::WINDOW_CUSTOMIZE_NONE | CustomizeScope::WINDOW_CUSTOMIZE_KEY => CustomizeOwnerName::None,
        CustomizeScope::WINDOW_CUSTOMIZE_SERVER => CustomizeOwnerName::Server,
        CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => CustomizeOwnerName::GlobalSession,
        CustomizeScope::WINDOW_CUSTOMIZE_SESSION => {
            let session = &*target.session();
            CustomizeOwnerName::Session(
                session
                    .key
                    .expect("customize target session is not registered"),
            )
        }
        CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => CustomizeOwnerName::GlobalWindow,
        CustomizeScope::WINDOW_CUSTOMIZE_WINDOW => {
            let window = &*target.window();
            CustomizeOwnerName::Window(
                window
                    .key
                    .expect("customize target window is not registered"),
            )
        }
        CustomizeScope::WINDOW_CUSTOMIZE_PANE => {
            let pane = &*target.pane();
            CustomizeOwnerName::Pane(pane.model_key())
        }
        CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT => CustomizeOwnerName::GlobalEnvironment,
        CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            let session = &*target.session();
            CustomizeOwnerName::Session(
                session
                    .key
                    .expect("customize target session is not registered"),
            )
        }
        _ => CustomizeOwnerName::None,
    };
    if name == CustomizeOwnerName::None {
        CustomizeOwner::default()
    } else {
        CustomizeOwner::new(model, name)
    }
}
/// Whether `item` still names what the mode's target resolves to now; the
/// target used is left in `target` when one is given.
unsafe fn window_customize_check_item(
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    target: Option<&mut FindState>,
) -> i32 {
    let mut own_target = FindState::default();
    let target = match target {
        Some(target) => target,
        None => &mut own_target,
    };
    // SAFETY: the mode data owns its state and the caller's target is a
    // different one.
    let mode_target = &(*data).fs;
    if cmd_find_valid_state(mode_target) != 0 {
        cmd_find_copy_state(target, mode_target);
    } else {
        cmd_find_from_pane(target, (*data).pane(), FindFlags::empty());
    }
    let owner = (*item).owner;
    let model = owner
        .model
        .expect("customize item has no core owner");
    (owner == window_customize_owner(model, (*item).scope, target)) as i32
}
fn window_customize_binding(item: *const CustomizeItem) -> Option<KeyBinding> {
    // SAFETY: callers pass a live customize item whose table name is a C string it owns.
    let (table_name, key) = unsafe { (c_bytes!((*item).table), (*item).key) };
    KeyTableRef::lookup(table_name, false)?
        .table()
        .binding_cloned(key)
}
fn window_customize_replace_binding(
    binding: &KeyBinding,
    note: Option<&[u8]>,
    repeat: bool,
    commands: Rc<CmdList>,
) {
    key_bindings_add(binding.table_name(), binding.key(), note, repeat, Some(commands));
}
fn window_customize_set_commands(binding: &KeyBinding, commands: Rc<CmdList>) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    window_customize_replace_binding(binding, note, binding.repeat(), commands);
}
fn window_customize_set_note(binding: &KeyBinding, note: Option<&[u8]>) {
    let commands = binding
        .command_list()
        .clone();
    window_customize_replace_binding(binding, note, binding.repeat(), commands);
}
fn window_customize_set_repeat(binding: &KeyBinding, repeat: bool) {
    let note = binding
        .note()
        .map(AsRef::as_ref);
    let commands = binding
        .command_list()
        .clone();
    window_customize_replace_binding(binding, note, repeat, commands);
}
unsafe fn window_customize_scope_text(scope: CustomizeScope, target: &FindState) -> BString {
    match scope {
        CustomizeScope::WINDOW_CUSTOMIZE_PANE => {
            let mut idx = 0;
            window_pane_index(target.pane(), &raw mut idx);
            format!("pane {idx}").into()
        }
        CustomizeScope::WINDOW_CUSTOMIZE_SESSION | CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            // SAFETY: a scope is only named for a target that has its object.
            let session = &*target.session();
            let mut text = BString::from("session ");
            text.extend_from_slice(&session.name);
            text
        }
        CustomizeScope::WINDOW_CUSTOMIZE_WINDOW => {
            let winlink = &*target.winlink();
            format!("window {}", winlink.idx).into()
        }
        _ => BString::default(),
    }
}
unsafe fn window_customize_write_hook_fire(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    fire_count: u32,
    fire_time: i64,
) -> i32 {
    let mut fire_time_string: *mut ::core::ffi::c_char = ptr::null_mut();
    if fire_time != 0 as i64 {
        fire_time_string = format_pretty_time(fire_time, 0 as i32);
        if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
            write!(out, "This hook has been fired {fire_count} times, last ");
            out.c_str(fire_time_string);
            out.bytes(b".");
        }) == 0
        {
            free(fire_time_string as *mut ::core::ffi::c_void);
            return 0 as i32;
        }
        free(fire_time_string as *mut ::core::ffi::c_void);
        return 1 as i32;
    }
    return screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
        write!(out, "This hook has been fired {fire_count} times.")
    });
}
unsafe fn window_customize_add_item(data: *mut CustomizeModeState) -> Box<CustomizeItem> {
    Box::new(CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    ))
}
/// Writes a labelled value: the label in the default cell, then the value in
/// the dimmer one this mode uses for everything a user can change.
///
/// Reports whether both parts fitted in the `sy` lines left.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
unsafe fn window_customize_write_value(
    mut ctx: &mut ScreenWriter<'_>,
    mut cx: u32,
    mut sx: u32,
    mut sy: u32,
    mut more: i32,
    mut label: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) -> i32 {
    let mut s: *mut Screen = ctx.screen;
    let mut gc: Cell = Cell::default();
    let mut cy: u32 = (*s).cursor_y;
    if sy == 0 as u32 {
        return 0 as i32;
    }
    if screen_write_text(ctx, cx, sx, sy, 1 as i32, &raw const grid_default_cell, |out| out.c_str(label)) == 0 {
        return 0 as i32;
    }
    sy -= (*s).cursor_y - cy;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    gc.foreground = Colour::Theme(ThemeColour::LightGrey);
    return screen_write_text(ctx, cx, sx, sy, more, &raw mut gc, build);
}

/// Appends a value followed by its unit, the shape every value line in the
/// option view shares. An option with no unit carries empty strings for both
/// the separator and the unit, so the line reads the same either way.
fn window_customize_value_with_unit(out: &mut ByteWriter, value: &[u8], space: &[u8], unit: &[u8]) {
    out.bytes(value);
    out.bytes(space);
    out.bytes(unit);
}
unsafe fn window_customize_copy_item(item: *mut CustomizeItem) -> Rc<CustomizeItem> {
    let mut new_item = CustomizeItem::new(
        (*item)
            .mode
            .clone(),
    );
    new_item.r#type = (*item).r#type;
    new_item.option_type = (*item).option_type;
    new_item.scope = (*item).scope;
    new_item.key = (*item).key;
    new_item.owner = (*item).owner;
    new_item.environ_hidden = (*item).environ_hidden;
    if !(*item)
        .table
        .is_null()
    {
        new_item.table = xstrdup((*item).table);
    }
    if !(*item)
        .name
        .is_null()
    {
        new_item.name = xstrdup((*item).name);
    }
    if !(*item)
        .array_key
        .is_null()
    {
        new_item.array_key = xstrdup((*item).array_key);
    }
    Rc::new(new_item)
}
unsafe fn window_customize_draw_waiting(mut data: *mut CustomizeModeState) {
    let mut ctx;
    let pane = &*(*data).pane();
    let mut s: *mut Screen = pane.screen();
    let mut gc: Cell = Cell::default();
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut box_w: u32 = 0;
    let mut box_h: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut text_x: u32 = 0;
    let mut pid: i32 = 0;
    if (*data)
        .editor
        .is_none()
    {
        return;
    }
    let screen = &*s;
    let grid = screen.grid();
    sx = grid.width;
    sy = grid.height;
    if sx == 0 as u32 || sy == 0 as u32 {
        return;
    }
    pid = spawn_get_editor_pid(
        (*data)
            .editor
            .as_deref(),
    );
    let text = build_c_string_or_fatal(|text| {
        if pid == -1 {
            text.bytes(b"WAITING FOR EDITOR");
        } else {
            write!(text, "WAITING FOR EDITOR (PID {pid})");
        }
    });
    let textlen = text
        .as_bytes()
        .len();
    box_w = (textlen + 4) as u32;
    box_h = 3 as u32;
    if sx < box_w || sy < box_h {
        return;
    }
    x = (sx - box_w) / 2;
    y = (sy - box_h) / 2;
    text_x = x + ((box_w as usize - textlen) / 2) as u32;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    ctx = ScreenWriter::start(&mut *s);
    screen_write_cursormove(&mut ctx, Some(x), Some(y), false);
    screen_write_box(&mut ctx, box_w, box_h, BoxLines::BOX_LINES_DEFAULT, &raw mut gc, ptr::null());
    screen_write_cursormove(&mut ctx, Some(x + 1), Some(y + 1), false);
    screen_write_clearcharacter(&mut ctx, box_w - 2, gc.background);
    screen_write_cursormove(&mut ctx, Some(text_x), Some(y + 1), false);
    screen_write_nputs(&mut ctx, (box_w - 2) as isize, &raw mut gc, |out| out.bytes(text.as_bytes()));
    ctx.finish();
}
/// Stores the edited text `s` as the item's option value and reports whether it
/// was stored; the editor has nowhere to show why not.
unsafe fn window_customize_store_option(
    owner: CustomizeOwner,
    name: *const ::core::ffi::c_char,
    array_key: *const ::core::ffi::c_char,
    value: *const ::core::ffi::c_char,
) -> Option<Result<(), OptionError>> {
    let name_bytes = c_bytes!(name);
    let value_text = CStr::from_ptr(value);
    let array_key_ref = (!array_key.is_null()).then(|| CStr::from_ptr(array_key));
    let source = window_customize_resolve_owner_option(owner, name_bytes, array_key_ref)?;
    let definition = source.definition;
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    let kind = definition.map_or(OptionKind::String, |definition| definition.kind);
    let command = if !is_array && kind == OptionKind::Command {
        match CmdList::parse(value_text.to_bytes(), None).map_err(OptionError::from) {
            Ok(command) => Some(command),
            Err(error) => return Some(Err(error)),
        }
    } else {
        None
    };
    let prepared_default = definition.and_then(OptionDef::default_command);
    let mut parsed = Box::new(OptionStore::new(None));
    if !is_array && command.is_none() {
        // The scratch tree needs the entry the parse replaces: a schema default, or an empty user option.
        match definition {
            Some(definition) => {
                parsed.set_default(definition);
            }
            None => {
                parsed.set_string(name_bytes, b"", false);
            }
        }
        let result = owner.with_core(|core| {
            core.with_style_hyperlinks(|links| {
                parsed.set_from_text(links, definition, name_bytes, Some(value_text.to_bytes()), false, None)
            })
        });
        if let Err(error) = result {
            return Some(Err(error));
        }
    }
    owner.with_options_mut(|options| {
        let option_is_set = options
            .get_only(name_bytes)
            .is_some();
        if !is_array
            && !option_is_set
            && let Some(definition) = source.definition
        {
            options.set_default_prepared(definition, prepared_default);
        }
        if !is_array && command.is_none() {
            let parsed_entry = parsed
                .get_only(name_bytes)
                .expect("the scratch option was parsed");
            if kind == OptionKind::String {
                options.set_string(name_bytes, parsed_entry.to_bytes(None, false), false);
            } else {
                options.set_number(name_bytes, parsed_entry.required_number(name_bytes));
            }
            return Some(Ok(()));
        }
        if let Some(command) = command {
            options.set_command(name_bytes, command);
            return Some(Ok(()));
        }
        let option = options.get_only_mut(name_bytes)?;
        if let Some(key) = array_key_ref {
            return Some(option.array_set(key.to_bytes(), value_text.to_bytes(), false));
        }
        let mut index = 0;
        while index < INT_MAX as u32
            && option
                .array_item_at(index)
                .is_none()
        {
            index += 1;
        }
        let key = build_c_string_or_fatal(|out| write!(out, "{index}"));
        Some(option.array_set(key.as_bytes(), value_text.to_bytes(), false))
    })
}

unsafe fn window_customize_set_option_value(item: *mut CustomizeItem, s: *const ::core::ffi::c_char) -> bool {
    let owner = (*item).owner;
    let name = (*item).name;
    let result = window_customize_store_option(owner, name, (*item).array_key, s);
    if !matches!(result, Some(Ok(()))) {
        return false;
    }
    if (*item).option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS && *name as i32 == '@' as i32 {
        hooks_add_event(name);
    }
    owner.with_core(|core| push_option_changes(core, (*item).name));
    true
}
unsafe fn window_customize_option_editable(
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
) -> i32 {
    if (*item).r#type != CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION
        || window_customize_check_item(data, item, None) == 0
    {
        return 0 as i32;
    }
    (*item)
        .owner
        .with_options(|options| {
            let Some(option) = options.get_only(c_bytes!((*item).name)) else {
                return 0;
            };
            let definition = option.definition();
            match definition {
                Some(definition) if matches!(definition.kind, OptionKind::Flag | OptionKind::Choice) => 0,
                _ => 1,
            }
        })
}
unsafe fn window_customize_set_command_value(
    mut item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> i32 {
    let Some(binding) = window_customize_binding(item) else {
        return -1 as i32;
    };
    match CmdList::parse(c_bytes!(s), None) {
        Err(error) => {
            *cause = xstrdup(
                error
                    .message()
                    .as_ptr(),
            );
            return -1 as i32;
        }
        Ok(list) => window_customize_set_commands(&binding, list),
    }
    return 0 as i32;
}
unsafe fn window_customize_set_note_value(
    mut item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
) -> i32 {
    let Some(binding) = window_customize_binding(item) else {
        return -1 as i32;
    };
    let note = if *s as i32 == '\0' as i32 {
        None
    } else {
        Some(c_bytes!(s))
    };
    window_customize_set_note(&binding, note);
    return 0 as i32;
}
fn window_customize_set_environment_value(
    environment: &mut Environment,
    name: &[u8],
    saved_hidden: bool,
    value: &[u8],
) {
    // The live entry, when it still exists, owns the hidden flag; the item only carries
    // the snapshot taken when the tree was built.
    let hidden = environment
        .find(name)
        .map(|entry| entry.is_hidden())
        .unwrap_or(saved_hidden);
    environment.set(name, value, hidden);
}
unsafe fn window_customize_option_is_changed(
    option: *mut OptionEntry,
    array_key: *const ::core::ffi::c_char,
) -> bool {
    let Some(definition) = (&*option).definition() else {
        return true;
    };
    if (&*option)
        .monitor()
        .is_some()
    {
        return true;
    }
    let entry = &mut *option;
    let name = entry.name();
    if name.first() == Some(&b'@') {
        let name = build_c_string_or_fatal(|value| value.bytes(&name));
        if hooks_is_event(name.as_ptr()) != 0 {
            return true;
        }
    }
    if definition
        .flags
        .contains(OptionFlags::ARRAY)
    {
        let mut default_options = Box::new(OptionStore::new(None));
        let defaults = default_options.set_default(definition);
        if !array_key.is_null() {
            let item = entry.array_item(c_bytes!(array_key));
            let default_item = defaults.array_item(c_bytes!(array_key));
            if item.is_none() || default_item.is_none() {
                return item.is_some() != default_item.is_some();
            }
        }
        let key = if array_key.is_null() {
            None
        } else {
            Some(c_bytes!(array_key))
        };
        return (&*option).to_bytes(key, false) != defaults.to_bytes(key, false);
    }
    (&*option).to_bytes(None, false) != definition.default_to_string()
}

struct CustomizeArraySnapshot {
    key: BString,
    value: BString,
    tag: u64,
    changed: bool,
}

struct CustomizeOptionSnapshot {
    owner: CustomizeOwner,
    name: BString,
    definition: Option<&'static OptionDef>,
    tag: u64,
    value: BString,
    number: Option<i64>,
    changed: bool,
    is_monitor: bool,
    monitor: Option<BString>,
    fire_count: u32,
    fire_time: i64,
    array: Vec<CustomizeArraySnapshot>,
}

fn window_customize_snapshot_option(
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&CStr>,
    compare_defaults: bool,
) -> Option<CustomizeOptionSnapshot> {
    owner.with_options_mut(|options| {
        let entry = options.get_only(name)?;
        unsafe {
            let option = ptr::from_ref(entry).cast_mut();
            let definition = entry.definition();
            let is_array = definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            });
            let value = if is_array && array_key.is_none() {
                BString::default()
            } else {
                entry.to_bytes(array_key.map(CStr::to_bytes), false)
            };
            // Only a single colour has a number to preview; `pane-colours` is an array of them.
            let number = definition
                .filter(|definition| definition.kind == OptionKind::Colour && !is_array)
                .map(|_| entry.required_number(name));
            let is_monitor = entry
                .monitor()
                .is_some();
            let (fire_count, fire_time) = if is_monitor {
                (hooks_monitor_get_fire_count(entry), hooks_monitor_get_fire_time(entry))
            } else {
                (entry.fire_count(), entry.fire_time())
            };
            let monitor = if is_monitor {
                let text = hooks_monitor_to_string(option);
                if text.is_null() {
                    None
                } else {
                    let value = BString::from(c_bytes!(text));
                    free(text.cast());
                    Some(value)
                }
            } else {
                None
            };
            let array_keys: Vec<_> = entry
                .array_items()
                .map(OptionArrayItem::key)
                .collect();
            let mut array = Vec::with_capacity(array_keys.len());
            for key in array_keys {
                let item = entry.array_item(&key);
                let key_string = build_c_string_or_fatal(|output| output.bytes(&key));
                array.push(CustomizeArraySnapshot {
                    value: entry.to_bytes(Some(key_string.to_bytes()), false),
                    changed: !compare_defaults
                        || window_customize_option_is_changed(option, key_string.as_ptr()),
                    tag: window_customize_get_tag(entry, item, definition),
                    key,
                });
            }
            Some(CustomizeOptionSnapshot {
                owner,
                name: BString::from(entry.name()),
                definition,
                tag: window_customize_get_tag(entry, None, definition),
                value,
                number,
                changed: !compare_defaults
                    || window_customize_option_is_changed(option, array_key.map_or(ptr::null(), CStr::as_ptr)),
                is_monitor,
                monitor,
                fire_count,
                fire_time,
                array,
            })
        }
    })
}

fn window_customize_resolve_owner_option(
    mut owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&CStr>,
) -> Option<CustomizeOptionSnapshot> {
    loop {
        if let Some(option) = window_customize_snapshot_option(owner, name, array_key, false) {
            return Some(option);
        }
        owner = owner.parent()?;
    }
}
fn window_customize_key_is_changed(table: &KeyTable, binding: &KeyBinding) -> bool {
    let Some(default_binding) = table.default_binding_cloned(binding.key()) else {
        return true;
    };
    binding.repeat() != default_binding.repeat()
        || binding.note() != default_binding.note()
        || binding
            .command_list()
            .print(0)
            != default_binding
                .command_list()
                .print(0)
}
unsafe fn window_customize_build_array(
    data: *mut CustomizeModeState,
    top: TreeNodeId,
    scope: CustomizeScope,
    option: &CustomizeOptionSnapshot,
    tree: &mut FormatTree,
) -> u32 {
    let definition = option.definition;
    let mut count = 0;
    for array_item in &option.array {
        if (*data).hide_default != 0 && !array_item.changed {
            continue;
        }
        let mut display_name = Vec::with_capacity(
            option
                .name
                .len()
                + array_item
                    .key
                    .len()
                + 2,
        );
        display_name.extend_from_slice(&option.name);
        display_name.push(b'[');
        display_name.extend_from_slice(&array_item.key);
        display_name.push(b']');
        tree.add(b"option_name", |message| message.bytes(&display_name));
        tree.add(b"option_value", |message| message.bytes(&array_item.value));

        let mut item = window_customize_add_item(data);
        item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION;
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        }) {
            item.option_type = CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS;
        }
        item.scope = scope;
        item.owner = option.owner;
        let option_name = build_c_string_or_fatal(|value| value.bytes(&option.name));
        let array_key = build_c_string_or_fatal(|value| value.bytes(&array_item.key));
        item.name = xstrdup(option_name.as_ptr());
        item.array_key = xstrdup(array_key.as_ptr());
        let text = tree.expand(&(*data).format);
        (*data)
            .tree
            .add(Some(top), TreeItem::Customize(Rc::from(item)), array_item.tag, &display_name, Some(&text), -1);
        count += 1;
    }
    count
}
unsafe fn window_customize_build_option(
    data: *mut CustomizeModeState,
    mut top: TreeNodeId,
    scope: CustomizeScope,
    option: CustomizeOptionSnapshot,
    tree: &mut FormatTree,
    filter: Option<&BStr>,
    target: &FindState,
    option_type: CustomizeOptionKind,
) -> u32 {
    let definition = option.definition;
    let is_hook = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    });
    let is_user_hook = if option
        .name
        .first()
        == Some(&b'@')
    {
        let name = build_c_string_or_fatal(|value| value.bytes(&option.name));
        hooks_is_event(name.as_ptr()) != 0
    } else {
        false
    };
    let is_any_hook = is_hook || option.is_monitor || is_user_hook;
    if option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS && is_any_hook
        || option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS && !is_any_hook
    {
        return 0;
    }
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    let is_global = scope.0 == CustomizeScope::WINDOW_CUSTOMIZE_SERVER.0
        || scope.0 == CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_SESSION.0
        || scope.0 == CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW.0;
    if (*data).hide_global != 0 && is_global || (*data).hide_default != 0 && !option.changed {
        return 0;
    }

    tree.add(b"option_name", |message| message.bytes(&option.name));
    tree.add(b"option_is_global", |message| write!(message, "{}", is_global as i32));
    tree.add(b"option_is_array", |message| write!(message, "{}", is_array as i32));
    tree.add(b"option_is_hook", |message| write!(message, "{}", is_hook as i32));
    tree.add(b"option_is_monitor", |message| write!(message, "{}", option.is_monitor as i32));
    let scope_text = window_customize_scope_text(scope, target);
    tree.add(b"option_scope", |message| message.bytes(&scope_text));
    let unit = definition
        .and_then(|definition| definition.unit)
        .map_or(b"".as_slice(), str::as_bytes);
    tree.add(b"option_unit", |message| message.bytes(unit));
    let monitor: &[u8] = match option
        .monitor
        .as_ref()
    {
        Some(value) => value.as_ref(),
        None => b"",
    };
    tree.add(b"option_monitor", |message| message.bytes(monitor));
    if !is_array {
        tree.add(b"option_value", |message| message.bytes(&option.value));
    }
    if filter.is_some_and(|filter| !format_true(&tree.expand(filter))) {
        return 0;
    }
    let expanded_text = if is_array {
        None
    } else {
        Some(tree.expand(&(*data).format))
    };
    let mut item = window_customize_add_item(data);
    item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION;
    item.option_type = option_type;
    item.owner = option.owner;
    item.scope = scope;
    let name_string = build_c_string_or_fatal(|value| value.bytes(&option.name));
    item.name = xstrdup(name_string.as_ptr());
    top = (*data)
        .tree
        .add(
            Some(top),
            TreeItem::Customize(Rc::from(item)),
            option.tag,
            &option.name,
            expanded_text
                .as_ref()
                .map(|value| value.as_ref() as &[u8]),
            0,
        );
    if !is_array {
        return 1;
    }
    1 + window_customize_build_array(data, top, scope, &option, tree)
}

type CustomizeScopeOwner = (CustomizeScope, CustomizeOwner);

fn window_customize_collect_option_names(owner: CustomizeOwner, user_options: bool, names: &mut Vec<BString>) {
    owner.with_options_mut(|options| {
        for entry in options.entries() {
            let name = entry.name();
            if (name.first() == Some(&b'@')) == user_options
                && !names
                    .iter()
                    .any(|candidate| candidate == name)
            {
                names.push(BString::from(name));
            }
        }
    });
}

fn window_customize_resolve_option(
    owners: &[CustomizeScopeOwner],
    name: &[u8],
    compare_defaults: bool,
) -> Option<(CustomizeScope, CustomizeOptionSnapshot)> {
    owners
        .iter()
        .rev()
        .find_map(|&(scope, owner)| {
            window_customize_snapshot_option(owner, name, None, compare_defaults).map(|option| (scope, option))
        })
}

unsafe fn window_customize_build_options(
    data: *mut CustomizeModeState,
    title: &[u8],
    tag: u64,
    owners: &[CustomizeScopeOwner],
    tree: &mut FormatTree,
    filter: Option<&BStr>,
    target: &FindState,
    option_type: CustomizeOptionKind,
) {
    let top = (*data)
        .tree
        .add(None, TreeItem::None, tag, title, None, 0);
    (*data)
        .tree
        .disable_tag(top);
    let mut names = Vec::new();
    for &(_, owner) in owners {
        window_customize_collect_option_names(owner, true, &mut names);
    }
    window_customize_collect_option_names(owners[0].1, false, &mut names);
    let mut count = 0;
    for name in names {
        let (scope, option) = window_customize_resolve_option(owners, &name, (*data).hide_default != 0)
            .expect("customize option name has no owner");
        count += window_customize_build_option(data, top, scope, option, tree, filter, target, option_type);
    }
    if (*data).hide_default != 0 && count == 0 {
        (*data)
            .tree
            .remove(top);
    }
}
// Stable across rebind: table name and key, not the binding allocation. Bit 60
// stays clear of option tags (bits 62-63); the low two bits carry `kind`.
fn window_customize_key_tag(table: &[u8], key: Option<Key>, kind: u32) -> u64 {
    let mut hasher = DefaultHasher::new();
    (table, key.map(u64::from)).hash(&mut hasher);
    0x1000_0000_0000_0000 | (hasher.finish() & 0x0fff_ffff_ffff_fffc) | u64::from(kind)
}
unsafe fn window_customize_build_keys(
    mut data: *mut CustomizeModeState,
    kt: &KeyTable,
    filter: Option<&BStr>,
    target: &FindState,
) {
    let mut count: u32 = 0 as u32;
    let mut title = Vec::with_capacity(
        kt.name()
            .len()
            + 12,
    );
    title.extend_from_slice(b"Key Table - ");
    title.extend_from_slice(kt.name());
    let top = (*data)
        .tree
        .add(None, TreeItem::None, window_customize_key_tag(kt.name(), None, 0), &title, None, 0 as i32);
    (*data)
        .tree
        .disable_tag(top);
    let pane = &*(*data).pane();
    let mut tree = FormatTree::from_state(
        pane.model
            .expect("customize mode pane has no core owner"),
        None,
        ptr::null_mut(),
        target,
    );
    tree.add(b"is_option", |message| message.bytes(b"0"));
    tree.add(b"is_key", |message| message.bytes(b"1"));
    tree.add(b"is_environment", |message| message.bytes(b"0"));
    for binding in kt.bindings() {
        if (*data).hide_default != 0 && !window_customize_key_is_changed(kt, &binding) {
            continue;
        }
        let key_name = binding
            .key()
            .name(false);
        tree.add(b"key", |message| message.bytes(&key_name));
        if let Some(note) = binding.note() {
            tree.add(b"key_note", |message| message.bytes(note));
        }
        if let Some(filter) = filter {
            let expanded = tree.expand(filter);
            if !format_true(&expanded) {
                continue;
            }
        }
        let mut item = window_customize_add_item(data);
        item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY;
        item.scope = CustomizeScope::WINDOW_CUSTOMIZE_KEY;
        let table_name = build_c_string_or_fatal(|value| value.bytes(kt.name()));
        item.table = xstrdup(table_name.as_ptr());
        item.key = binding.key();
        let item_name = build_c_string_or_fatal(|value| value.bytes(&key_name));
        item.name = xstrdup(item_name.as_ptr());
        let item = Rc::from(item);
        let expanded = tree.expand(&(*data).format);
        let tag = window_customize_key_tag(kt.name(), Some(binding.key()), 0);
        let child = (*data)
            .tree
            .add(Some(top), TreeItem::Customize(Rc::clone(&item)), tag, &expanded, None, 0);
        let command = binding
            .command_list()
            .print(0);
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        text.extend_from_slice(&command);
        // kind 0 clears the low bits, so +1/+2/+3 are the child tags.
        let node = (*data)
            .tree
            .add(Some(child), TreeItem::Customize(Rc::clone(&item)), tag + 1, b"Command", Some(&text), -1);
        (*data)
            .tree
            .draw_as_parent(node);
        (*data)
            .tree
            .disable_tag(node);
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        if let Some(note) = binding.note() {
            text.extend_from_slice(note);
        }
        let node = (*data)
            .tree
            .add(Some(child), TreeItem::Customize(Rc::clone(&item)), tag + 2, b"Note", Some(&text), -1);
        (*data)
            .tree
            .draw_as_parent(node);
        (*data)
            .tree
            .disable_tag(node);
        let flag = if binding.repeat() {
            b"on".as_slice()
        } else {
            b"off".as_slice()
        };
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        text.extend_from_slice(flag);
        let node = (*data)
            .tree
            .add(Some(child), TreeItem::Customize(item), tag + 3, b"Repeat", Some(&text), -1);
        (*data)
            .tree
            .draw_as_parent(node);
        (*data)
            .tree
            .disable_tag(node);
        count = count + 1;
    }
    if (*data).hide_default != 0 && count == 0 as u32 {
        (*data)
            .tree
            .remove(top);
    }
}
unsafe fn window_customize_build_environment(
    data: *mut CustomizeModeState,
    title: &[u8],
    tag: u64,
    scope: CustomizeScope,
    owner: CustomizeOwner,
    tree: &mut FormatTree,
    filter: Option<&BStr>,
    target: &FindState,
) {
    if (*data).hide_default != 0 {
        return;
    }
    let entries = owner.with_environment(|environment| {
        environment
            .entries()
            .map(|entry| {
                (
                    entry
                        .name()
                        .to_owned(),
                    entry.value(),
                    entry.is_hidden(),
                    (2_u64 << 62)
                        | entry
                            .name()
                            .as_ptr()
                            .expose_provenance() as u64,
                )
            })
            .collect::<Vec<_>>()
    });
    let top = (*data)
        .tree
        .add(None, TreeItem::None, tag, title, None, 0);
    (*data)
        .tree
        .disable_tag(top);
    let global = (scope == CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT) as i32;
    tree.add(b"is_option", |message| message.bytes(b"0"));
    tree.add(b"is_key", |message| message.bytes(b"0"));
    tree.add(b"is_environment", |message| message.bytes(b"1"));
    tree.add(b"environment_is_global", |message| write!(message, "{global}"));
    let scope_text = window_customize_scope_text(scope, target);
    tree.add(b"environment_scope", |message| message.bytes(&scope_text));
    for (name, value, hidden, item_tag) in entries {
        tree.add(b"environment_name", |message| message.bytes(&name));
        tree.add(b"environment_hidden", |message| write!(message, "{}", hidden as i32));
        tree.add(b"environment_removed", |message| write!(message, "{}", value.is_none() as i32));
        let value_bytes: &[u8] = match &value {
            Some(value) => value,
            None => b"",
        };
        tree.add(b"environment_value", |message| message.bytes(value_bytes));
        if let Some(filter) = filter {
            let expanded = tree.expand(filter);
            if !format_true(&expanded) {
                continue;
            }
        }
        let mut item = window_customize_add_item(data);
        item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
        item.scope = scope;
        item.owner = owner;
        item.environ_hidden = hidden;
        let item_name = build_c_string_or_fatal(|output| output.bytes(&name));
        item.name = xstrdup(item_name.as_ptr());
        let display_name = if value.is_none() {
            let mut display_name = Vec::with_capacity(name.len() + 1);
            display_name.push(b'-');
            display_name.extend_from_slice(&name);
            BString::from(display_name)
        } else {
            BString::from(name)
        };
        let text = match value {
            Some(_) => Some(tree.expand(&(*data).format)),
            None => None,
        };
        (*data)
            .tree
            .add(
                Some(top),
                TreeItem::Customize(Rc::from(item)),
                item_tag,
                &display_name,
                text.as_ref()
                    .map(|value| value.as_ref() as &[u8]),
                0,
            );
    }
}
unsafe fn window_customize_build(
    data: *mut CustomizeModeState,
    _sort_crit: *mut SortCriteria,
    _tag: *mut u64,
    filter: Option<&BStr>,
) {
    let mut target = FindState::default();
    // SAFETY: the mode data owns its state; nothing else reaches it here.
    let mode_target = &(*data).fs;
    if cmd_find_valid_state(mode_target) != 0 {
        cmd_find_copy_state(&mut target, mode_target);
    } else {
        cmd_find_from_pane(&mut target, (*data).pane(), FindFlags::empty());
    }
    let mode_pane = &*(*data).pane();
    let core = mode_pane
        .model
        .expect("customize mode pane has no core owner");
    let server_owners =
        [(CustomizeScope::WINDOW_CUSTOMIZE_SERVER, CustomizeOwner::new(core, CustomizeOwnerName::Server))];
    let session_owners = [
        (
            CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
            CustomizeOwner::new(core, CustomizeOwnerName::GlobalSession),
        ),
        (
            CustomizeScope::WINDOW_CUSTOMIZE_SESSION,
            window_customize_owner(core, CustomizeScope::WINDOW_CUSTOMIZE_SESSION, &target),
        ),
    ];
    let window_owners = [
        (
            CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
            CustomizeOwner::new(core, CustomizeOwnerName::GlobalWindow),
        ),
        (
            CustomizeScope::WINDOW_CUSTOMIZE_WINDOW,
            window_customize_owner(core, CustomizeScope::WINDOW_CUSTOMIZE_WINDOW, &target),
        ),
        (
            CustomizeScope::WINDOW_CUSTOMIZE_PANE,
            window_customize_owner(core, CustomizeScope::WINDOW_CUSTOMIZE_PANE, &target),
        ),
    ];
    let mut ft = FormatTree::from_state(core, None, ptr::null_mut(), &target);
    ft.add(b"is_option", |message| message.bytes(b"1"));
    ft.add(b"is_key", |message| message.bytes(b"0"));
    ft.add(b"is_environment", |message| message.bytes(b"0"));
    window_customize_build_options(
        data,
        b"Server Options",
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_SERVER << 1 as i32) as u64 | 1 as u64) as u64,
        &server_owners,
        &mut ft,
        filter,
        &target,
        CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Options",
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_SESSION << 1 as i32) as u64 | 1 as u64) as u64,
        &session_owners,
        &mut ft,
        filter,
        &target,
        CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Options",
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_WINDOW << 1 as i32) as u64 | 1 as u64) as u64,
        &window_owners,
        &mut ft,
        filter,
        &target,
        CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Hooks",
        ((3 as u64) << 62 as i32
            | (1 as u64) << 8 as i32
            | (OPTIONS_TABLE_SESSION << 1 as i32) as u64
            | 1 as u64) as u64,
        &session_owners,
        &mut ft,
        filter,
        &target,
        CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Hooks",
        ((3 as u64) << 62 as i32 | (1 as u64) << 8 as i32 | (OPTIONS_TABLE_WINDOW << 1 as i32) as u64 | 1 as u64)
            as u64,
        &window_owners,
        &mut ft,
        filter,
        &target,
        CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_environment(
        data,
        b"Global Environment",
        ((3 as u64) << 62 as i32 | (2 as u64) << 8 as i32 | 1 as u64) as u64,
        CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
        CustomizeOwner::new(core, CustomizeOwnerName::GlobalEnvironment),
        &mut ft,
        filter,
        &target,
    );
    window_customize_build_environment(
        data,
        b"Session Environment",
        ((3 as u64) << 62 as i32 | (2 as u64) << 8 as i32 | 3 as u64) as u64,
        CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
        window_customize_owner(core, CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT, &target),
        &mut ft,
        filter,
        &target,
    );
    drop(ft);
    ft = FormatTree::from_state(core, None, ptr::null_mut(), &target);
    ft.add(b"is_environment", |message| message.bytes(b"0"));
    for key_table in KeyTableRef::all() {
        let key_table = key_table.table();
        if !key_table
            .bindings()
            .is_empty()
        {
            window_customize_build_keys(data, key_table, filter, &target);
        }
    }
}
unsafe fn window_customize_draw_key(
    _data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = ctx.screen;
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    if item.is_null() {
        return;
    }
    let Some(binding) = window_customize_binding(item) else {
        return;
    };
    let note: &[u8] = match binding.note() {
        Some(note) => note,
        None => b"There is no note for this key.",
    };
    let period: &[u8] = if !note.is_empty() && note.last() != Some(&b'.') {
        b"."
    } else {
        b""
    };
    if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
        out.bytes(note);
        out.bytes(period);
    }) == 0
    {
        return;
    }
    screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
    if (*s).cursor_y >= cy + sy - 1 {
        return;
    }
    if screen_write_text(ctx, cx, sx, sy - ((*s).cursor_y - cy), 0 as i32, &raw const grid_default_cell, |out| {
        out.bytes(b"This key is in the ");
        out.bytes(binding.table_name());
        out.bytes(b" table.");
    }) == 0
    {
        return;
    }
    if window_customize_write_value(
        ctx,
        cx,
        sx,
        sy - ((*s).cursor_y - cy),
        0 as i32,
        b"Repeat: \0".as_ptr() as *const ::core::ffi::c_char,
        |out| {
            out.bytes(if binding.repeat() {
                b"on".as_slice()
            } else {
                b"off".as_slice()
            });
        },
    ) == 0
    {
        return;
    }
    screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
    if (*s).cursor_y >= cy + sy - 1 {
        return;
    }
    let cmd = binding
        .command_list()
        .print(0);
    if window_customize_write_value(
        ctx,
        cx,
        sx,
        sy - ((*s).cursor_y - cy),
        0 as i32,
        b"Command: \0".as_ptr() as *const ::core::ffi::c_char,
        |out| out.bytes(&cmd),
    ) == 0
    {
        return;
    }
    let default_binding = KeyTableRef::lookup(binding.table_name(), false).and_then(|table| {
        table
            .table()
            .default_binding_cloned(binding.key())
    });
    if let Some(default_binding) = default_binding {
        let default_cmd = default_binding
            .command_list()
            .print(0);
        if cmd != default_cmd
            && window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"The default is: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.bytes(&default_cmd),
            ) == 0
        {
            return;
        }
    }
}

fn window_customize_option_value(
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&CStr>,
) -> Option<BString> {
    owner.with_options(|options| {
        options
            .get_only(name)
            .map(|option| option.to_bytes(array_key.map(CStr::to_bytes), false))
    })
}

fn window_customize_parent_value(
    owner: CustomizeOwner,
    parent: Option<CustomizeOwner>,
    name: &[u8],
) -> Option<BString> {
    let parent = parent?;
    if parent == owner {
        return None;
    }
    window_customize_option_value(parent, name, None)
}

unsafe fn window_customize_draw_example(
    ctx: &mut ScreenWriter<'_>,
    core: &CoreState,
    cx: u32,
    sx: u32,
    sy: u32,
    cy: u32,
    label: &[u8],
    style_value: Option<(&[u8], bool)>,
    foreground: Option<Colour>,
    tree: &mut FormatTree,
) -> bool {
    let mut cell = grid_default_cell;
    if let Some((value, colour_only)) = style_value {
        let expanded = tree.expand(value);
        let mut style = Style::from(grid_default_cell);
        let parsed = if colour_only {
            style_parse_colour(&mut style, grid_default_cell, &expanded).is_ok()
        } else {
            core.with_style_hyperlinks(|links| style.parse(links, grid_default_cell, &expanded))
                .is_ok()
        };
        if parsed {
            cell = style.cell;
        }
    } else if let Some(foreground) = foreground {
        cell.foreground = foreground;
    }
    let draw_y = sy
        - (ctx
            .screen
            .cursor_y
            - cy);
    if screen_write_text(ctx, cx, sx, draw_y, 1, &raw const grid_default_cell, |out| out.bytes(label)) == 0 {
        return false;
    }
    let draw_y = sy
        - (ctx
            .screen
            .cursor_y
            - cy);
    screen_write_text(ctx, cx, sx, draw_y, 0, &raw mut cell, |out| out.bytes(b"EXAMPLE")) != 0
}

unsafe fn window_customize_draw_option(
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let s = ptr::from_mut(&mut *ctx.screen);
    let cx = (*s).cursor_x;
    let cy = (*s).cursor_y;
    let mut space: &[u8] = b"";
    let mut unit: &[u8] = b"";
    let mut choices = Vec::new();
    let mut target = FindState::default();
    if window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let name = (*item).name;
    let array_key = (*item).array_key;
    let array_key_ref = (!array_key.is_null()).then(|| CStr::from_ptr(array_key));
    let Some(option) = window_customize_snapshot_option((*item).owner, c_bytes!(name), array_key_ref, false)
    else {
        return;
    };
    let definition = option.definition;
    let is_hook = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    });
    let is_user_hook = *name == b'@' as i8 && hooks_is_event(name) != 0;
    let is_any_hook = is_hook || option.is_monitor || is_user_hook;
    if let Some(option_unit) = definition.and_then(|definition| definition.unit) {
        space = b" ";
        unit = option_unit.as_bytes();
    }
    let default_value = definition
        .filter(|_| array_key.is_null())
        .map(OptionDef::default_to_string)
        .filter(|default| default != &option.value);
    let pane = &*(*data).pane();
    let mut ft = FormatTree::from_state(
        pane.model
            .expect("customize mode pane has no core owner"),
        None,
        ptr::null_mut(),
        &target,
    );
    let description = match definition {
        Some(definition) => definition
            .text
            .as_bytes(),
        None if option.is_monitor => b"This hook runs when a monitor changes.",
        None if is_user_hook => b"This hook doesn't have a description.",
        None => b"This option doesn't have a description.",
    };
    '_out: {
        if screen_write_text(ctx, cx, sx, sy, 0, &raw const grid_default_cell, |out| out.bytes(description)) == 0
        {
            break '_out;
        }
        screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
        if (*s).cursor_y >= cy + sy - 1 {
            break '_out;
        }
        let option_scope: &[u8] = match definition.map(|definition| definition.scope) {
            None => b"user",
            Some(scope) if scope.contains(OptionScope::WINDOW.union(OptionScope::PANE)) => b"window and pane",
            Some(scope) if scope.contains(OptionScope::WINDOW) => b"window",
            Some(scope) if scope.contains(OptionScope::SESSION) => b"session",
            Some(_) => b"server",
        };
        if screen_write_text(ctx, cx, sx, sy - ((*s).cursor_y - cy), 0, &raw const grid_default_cell, |out| {
            if option.is_monitor {
                out.bytes(b"This is a monitor hook.");
            } else if is_user_hook {
                out.bytes(b"This is a user hook.");
            } else {
                out.bytes(b"This is a ");
                out.bytes(option_scope);
                out.bytes(if is_hook { b" hook." } else { b" option." });
            }
        }) == 0
        {
            break '_out;
        }
        if let Some(monitor) = option
            .monitor
            .as_ref()
        {
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"Monitor: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.bytes(monitor),
            ) == 0
            {
                break '_out;
            }
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        }) {
            if is_hook {
                if array_key.is_null() {
                    if screen_write_text(
                        ctx,
                        cx,
                        sx,
                        sy - ((*s).cursor_y - cy),
                        0 as i32,
                        &raw const grid_default_cell,
                        |out| out.bytes(b"This is an array hook."),
                    ) == 0
                    {
                        break '_out;
                    } else if window_customize_write_hook_fire(
                        ctx,
                        cx,
                        sx,
                        sy - ((*s).cursor_y - cy),
                        option.fire_count,
                        option.fire_time,
                    ) == 0
                    {
                        break '_out;
                    } else {
                        break '_out;
                    }
                }
            } else if !array_key.is_null() {
                if screen_write_text(
                    ctx,
                    cx,
                    sx,
                    sy - ((*s).cursor_y - cy),
                    0 as i32,
                    &raw const grid_default_cell,
                    |out| {
                        out.bytes(b"This is an array option, key ");
                        out.c_str(array_key);
                        out.bytes(b".");
                    },
                ) == 0
                {
                    break '_out;
                }
            } else if screen_write_text(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                &raw const grid_default_cell,
                |out| out.bytes(b"This is an array option."),
            ) == 0
            {
                break '_out;
            }
            if array_key.is_null() {
                break '_out;
            }
        }
        screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
        if (*s).cursor_y >= cy + sy - 1 {
            break '_out;
        }
        if is_any_hook {
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"Hook command: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| window_customize_value_with_unit(out, &option.value, space, unit),
            ) == 0
            {
                break '_out;
            } else if window_customize_write_hook_fire(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                option.fire_count,
                option.fire_time,
            ) == 0
            {
                break '_out;
            }
        } else if window_customize_write_value(
            ctx,
            cx,
            sx,
            sy - ((*s).cursor_y - cy),
            0 as i32,
            b"Option value: \0".as_ptr() as *const ::core::ffi::c_char,
            |out| window_customize_value_with_unit(out, &option.value, space, unit),
        ) == 0
        {
            break '_out;
        }
        if definition.is_none_or(|definition| definition.kind == OptionKind::String) {
            let tree = &mut *ft;
            let expanded = tree.expand(&option.value);
            if expanded.as_slice()
                != option
                    .value
                    .as_slice()
            {
                if window_customize_write_value(
                    ctx,
                    cx,
                    sx,
                    sy - ((*s).cursor_y - cy),
                    0 as i32,
                    b"This expands to: \0".as_ptr() as *const ::core::ffi::c_char,
                    |out| out.bytes(&expanded),
                ) == 0
                {
                    break '_out;
                }
            }
        }
        if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Choice) {
            choices.clear();
            for (index, choice) in definition
                .choices
                .iter()
                .enumerate()
            {
                if index != 0 {
                    choices.extend_from_slice(b", ");
                }
                choices.extend_from_slice(choice.as_bytes());
            }
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"Available values are: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.bytes(&choices),
            ) == 0
            {
                break '_out;
            }
        }
        if definition.is_some_and(|definition| definition.kind == OptionKind::Colour) {
            let foreground = Colour::try_from(
                option
                    .number
                    .expect("colour option has no number") as i32,
            )
            .expect("colour options hold encoded colours");
            let drawn = (*item)
                .owner
                .with_core(|core| {
                    window_customize_draw_example(
                        ctx,
                        core,
                        cx,
                        sx,
                        sy,
                        cy,
                        b"This is a colour option: ",
                        None,
                        Some(foreground),
                        &mut ft,
                    )
                });
            if !drawn {
                break '_out;
            }
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::COLOUR)
        }) {
            let drawn = (*item)
                .owner
                .with_core(|core| {
                    window_customize_draw_example(
                        ctx,
                        core,
                        cx,
                        sx,
                        sy,
                        cy,
                        b"This is a colour option: ",
                        Some((&option.value, true)),
                        None,
                        &mut ft,
                    )
                });
            if !drawn {
                break '_out;
            }
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::STYLE)
        }) {
            let drawn = (*item)
                .owner
                .with_core(|core| {
                    window_customize_draw_example(
                        ctx,
                        core,
                        cx,
                        sx,
                        sy,
                        cy,
                        b"This is a style option: ",
                        Some((&option.value, false)),
                        None,
                        &mut ft,
                    )
                });
            if !drawn {
                break '_out;
            }
        }
        if let Some(default_value) = default_value.as_ref() {
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"The default is: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| window_customize_value_with_unit(out, &default_value, space, unit),
            ) == 0
            {
                break '_out;
            }
        }
        screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
        if (*s).cursor_y <= cy + sy - 1 {
            let is_array = definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            });
            let (window_owner, global_owner) = if is_array {
                (None, None)
            } else {
                match (*item).scope {
                    CustomizeScope::WINDOW_CUSTOMIZE_PANE => {
                        let window_owner = option
                            .owner
                            .parent();
                        let global_owner = window_owner.and_then(CustomizeOwner::parent);
                        (window_owner, global_owner)
                    }
                    CustomizeScope::WINDOW_CUSTOMIZE_WINDOW | CustomizeScope::WINDOW_CUSTOMIZE_SESSION => (
                        None,
                        option
                            .owner
                            .parent(),
                    ),
                    _ => (None, None),
                }
            };
            if let Some(window_value) = window_customize_parent_value(option.owner, window_owner, c_bytes!(name))
            {
                let winlink = &*target.winlink();
                let label = build_c_string_or_fatal(|label| {
                    write!(label, "Window value (from window {}): ", winlink.idx)
                });
                if window_customize_write_value(
                    ctx,
                    (*s).cursor_x,
                    sx,
                    sy - ((*s).cursor_y - cy),
                    0,
                    label.as_ptr(),
                    |out| window_customize_value_with_unit(out, &window_value, space, unit),
                ) == 0
                {
                    break '_out;
                }
            }
            if let Some(global_value) = window_customize_parent_value(option.owner, global_owner, c_bytes!(name))
            {
                if window_customize_write_value(
                    ctx,
                    (*s).cursor_x,
                    sx,
                    sy - ((*s).cursor_y - cy),
                    0,
                    b"Global value: \0"
                        .as_ptr()
                        .cast(),
                    |out| window_customize_value_with_unit(out, &global_value, space, unit),
                ) == 0
                {
                    break '_out;
                }
            }
        }
    }
}

unsafe fn window_customize_write_environment_value(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    value: Option<BString>,
    value_label: *const ::core::ffi::c_char,
    removed: &[u8],
) -> bool {
    match value {
        Some(value) => {
            window_customize_write_value(ctx, cx, sx, sy, 0, value_label, |out| out.bytes(&value)) != 0
        }
        None => {
            screen_write_text(ctx, cx, sx, sy, 0, &raw const grid_default_cell, |out| out.bytes(removed)) != 0
        }
    }
}

unsafe fn window_customize_draw_environment(
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = ctx.screen;
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut target = FindState::default();
    if window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let name = c_bytes!((*item).name);
    let entry = (*item)
        .owner
        .with_environment(|environment| {
            environment
                .find(name)
                .map(|entry| (entry.is_hidden(), entry.value()))
        });
    let Some((hidden, value)) = entry else {
        return;
    };
    let scope = if (*item).scope == CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT {
        b"global".as_slice()
    } else {
        b"session".as_slice()
    };
    if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
        out.bytes(b"This is a ");
        out.bytes(scope);
        out.bytes(b" environment variable.");
    }) == 0
    {
        return;
    }
    if hidden {
        if screen_write_text(
            ctx,
            cx,
            sx,
            sy - ((*s).cursor_y - cy),
            0 as i32,
            &raw const grid_default_cell,
            |out| out.bytes(b"This variable is hidden."),
        ) == 0
        {
            return;
        }
    }
    screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
    if (*s).cursor_y >= cy + sy - 1 {
        return;
    }
    if !window_customize_write_environment_value(
        ctx,
        cx,
        sx,
        sy - ((*s).cursor_y - cy),
        value,
        c"Variable value: ".as_ptr(),
        b"Variable is removed.",
    ) {
        return;
    }
    if (*item).scope != CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT {
        return;
    }
    let model = (*item)
        .owner
        .model
        .expect("customize environment has no core owner");
    let global_owner = CustomizeOwner::new(model, CustomizeOwnerName::GlobalEnvironment);
    let parent = global_owner.with_environment(|environment| {
        environment
            .find(name)
            .map(|entry| entry.value())
    });
    let Some(parent_value) = parent else {
        return;
    };
    window_customize_write_environment_value(
        ctx,
        cx,
        sx,
        sy - ((*s).cursor_y - cy),
        parent_value,
        c"Global value: ".as_ptr(),
        b"Global variable is removed.",
    );
}
unsafe fn window_customize_draw(
    data: *mut CustomizeModeState,
    item: *mut CustomizeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    if item.is_null() {
        return;
    }
    if (*item).r#type == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY {
        window_customize_draw_key(data, item, ctx, sx, sy);
    } else if (*item).r#type == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
        window_customize_draw_environment(data, item, ctx, sx, sy);
    } else {
        window_customize_draw_option(data, item, ctx, sx, sy);
    };
}
fn window_customize_height(_height: u32) -> u32 {
    return 12 as u32;
}
const window_customize_help_lines: [*const ::core::ffi::c_char; 13] = [
    b"#[fg=themelightgrey]   Enter, s #[#{E:tree-mode-border-style},acs]x#[default] Set %1 value\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          S #[#{E:tree-mode-border-style},acs]x#[default] Set global %1 value\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          w #[#{E:tree-mode-border-style},acs]x#[default] Set window %1 value\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Set to default value\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Set tagged %1s to default value\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          u #[#{E:tree-mode-border-style},acs]x#[default] Unset an %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          U #[#{E:tree-mode-border-style},acs]x#[default] Unset tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          a #[#{E:tree-mode-border-style},acs]x#[default] Change array key\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 value in editor\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          C #[#{E:tree-mode-border-style},acs]x#[default] Toggle only changed items\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle information\0"
        .as_ptr() as *const ::core::ffi::c_char,
    ptr::null(),
];
fn window_customize_help(
    width: &mut u32,
    item: &mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 52 as u32;
    *item = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    return &window_customize_help_lines as *const _ as *mut *const ::core::ffi::c_char;
}
unsafe fn window_customize_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let wp = context.pane();
    let target = init
        .target
        .expect("customize mode requires a command target");
    let arguments = init
        .arguments
        .expect("customize mode requires command arguments");
    let tree = ModeTree::new::<CustomizeModeState>(
        context.id(),
        wp,
        Some(arguments),
        WINDOW_CUSTOMIZE_MENU_ITEMS.as_ptr(),
    );
    let mut state = CustomizeModeState {
        pane: ModePane::new(&*wp),
        tree: tree.clone(),
        weak: Weak::new(),
        editor: None,
        format: BString::default(),
        hide_global: 0,
        hide_default: 0,
        prompt_flags: 0,
        menu_items: WINDOW_CUSTOMIZE_MENU_ITEMS,
        fs: *target,
        change: CustomizeChange::WINDOW_CUSTOMIZE_UNSET,
    };
    if let Some(format) = arguments.get(b'F') {
        state.format = BString::from(format);
    } else {
        state.format = BString::from(c_bytes!(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr()));
    }
    if arguments.flag_count(b'y') != 0 {
        state.prompt_flags = PROMPT_ACCEPT;
    }
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .weak = Rc::downgrade(&state);
    tree.zoom(Some(arguments));
    tree.rebuild();
    tree.draw();
    true
}

impl TreeMode for CustomizeModeState {
    fn has_preview() -> bool {
        true
    }

    unsafe fn build(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<CustomizeModeState>();
        let mut snapshot = state
            .borrow()
            .callback_snapshot();
        window_customize_build(&raw mut snapshot, ptr::from_mut(sort), ptr::from_mut(tag), filter);
    }

    unsafe fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<CustomizeModeState>();
        let mut snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.customize();
        let item = item
            .as_ref()
            .map_or(ptr::null_mut(), |item| Rc::as_ptr(item).cast_mut());
        window_customize_draw(&raw mut snapshot, item, writer, width, height);
    }

    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, screen_height: u32) -> Option<u32> {
        Some(window_customize_height(screen_height))
    }

    fn help(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        width: &mut u32,
        item: &mut *const i8,
    ) -> Option<*mut *const i8> {
        Some(window_customize_help(width, item))
    }
}
unsafe fn window_customize_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<CustomizeModeState>();
    let (tree, editor) = {
        let mut state = state.borrow_mut();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .take(),
        )
    };
    tree.close();
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
}

unsafe fn window_customize_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<CustomizeModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(sx, sy);
}

unsafe fn window_customize_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<CustomizeModeState>();
    let data = state.as_ptr();
    window_customize_draw_waiting(data);
}
fn window_customize_mark_redraw(pane: &mut Pane) {
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

unsafe fn window_customize_item_state(item: *mut CustomizeItem) -> Option<Rc<RefCell<CustomizeModeState>>> {
    let state = item
        .as_ref()?
        .mode
        .upgrade()?;
    if !state
        .borrow()
        .tree
        .is_live()
    {
        return None;
    }
    Some(state)
}

#[derive(Clone, Copy)]
enum CustomizePromptAction {
    SetEnvironment,
    AddOption,
    AddEnvironment,
    SetOption,
    SetArrayKey,
    SetCommand,
    SetNote,
    AddKey,
}

fn window_customize_prompt_callback(
    action: CustomizePromptAction,
    item: &Rc<CustomizeItem>,
    client: *mut Client,
    input: *const i8,
    key: PromptKeyResult,
) -> PromptResult {
    let item = Rc::as_ptr(item).cast_mut();
    unsafe {
        match action {
            CustomizePromptAction::SetEnvironment => {
                window_customize_set_environment_callback(client, item, input, key)
            }
            CustomizePromptAction::AddOption => window_customize_add_option_callback(client, item, input, key),
            CustomizePromptAction::AddEnvironment => {
                window_customize_add_environment_callback(client, item, input, key)
            }
            CustomizePromptAction::SetOption => window_customize_set_option_callback(client, item, input, key),
            CustomizePromptAction::SetArrayKey => {
                window_customize_set_array_key_callback(client, item, input, key)
            }
            CustomizePromptAction::SetCommand => window_customize_set_command_callback(client, item, input, key),
            CustomizePromptAction::SetNote => window_customize_set_note_callback(client, item, input, key),
            CustomizePromptAction::AddKey => window_customize_add_key_callback(client, item, input, key),
        }
    }
}

unsafe fn window_customize_set_option_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name = (*item).name;
    let Some(result) = window_customize_store_option((*item).owner, name, (*item).array_key, s) else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = window_customize_error_text(&error);
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    if (*item).option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS && *name as i32 == '@' as i32 {
        hooks_add_event(name);
    }
    (*item)
        .owner
        .with_core(|core| push_option_changes(core, (*item).name));
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
/// Why an edit was refused, as the status line shows it: first letter capitalised.
fn window_customize_error_text(error: &OptionError) -> Vec<u8> {
    let mut text = error
        .message()
        .to_vec();
    // tmux insists on a UTF-8 locale, where C toupper() changes only ASCII bytes.
    if let Some(first) = text.first_mut() {
        first.make_ascii_uppercase();
    }
    text
}
unsafe fn window_customize_set_environment_callback(
    _c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() {
        return PromptResult::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name = c_bytes!((*item).name);
    let hidden = (*item).environ_hidden;
    (*item)
        .owner
        .with_environment_mut(|environment| {
            window_customize_set_environment_value(environment, name, hidden, c_bytes!(s));
        });
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_set_environment(
    mut c: *mut Client,
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    mut global: i32,
) {
    let mut target = FindState::default();
    if item.is_null() || window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let item_name = c_bytes!((*item).name);
    let entry = (*item)
        .owner
        .with_environment(|environment| {
            environment
                .find(item_name)
                .map(|entry| (entry.is_hidden(), entry.value()))
        });
    let Some((hidden, input)) = entry else {
        return;
    };
    let (scope, owner) = if global != 0 {
        let model = (*item)
            .owner
            .model
            .expect("customize environment has no core owner");
        (
            CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            CustomizeOwner::new(model, CustomizeOwnerName::GlobalEnvironment),
        )
    } else {
        ((*item).scope, (*item).owner)
    };
    let text = window_customize_scope_text(scope, &target);
    let space: &[u8] = if !text.is_empty() {
        b", for "
    } else if scope == CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT {
        b", global"
    } else {
        b""
    };
    let prompt = build_c_string_or_fatal(|out| {
        out.bytes(b"(");
        out.c_str((*item).name);
        out.bytes(space);
        out.bytes(&text);
        out.bytes(b") ");
    });
    let mut new_item = CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
    new_item.scope = scope;
    new_item.owner = owner;
    new_item.environ_hidden = hidden;
    new_item.name = xstrdup((*item).name);
    let new_item = Rc::new(new_item);
    let input = match input {
        Some(input) => input,
        None => BString::default(),
    };
    (*data)
        .tree
        .set_prompt(
            c,
            prompt.to_bytes(),
            &input,
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |_context, _tree, c, s, key| {
                window_customize_prompt_callback(CustomizePromptAction::SetEnvironment, &new_item, c, s, key)
            }),
        );
}
unsafe fn window_customize_add_option_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut what: *const ::core::ffi::c_char = ptr::null();
    let mut namelen: usize = 0;
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    namelen = strcspn(s, b" \t\0".as_ptr() as *const ::core::ffi::c_char) as usize;
    if namelen == 0 as usize || *s.offset(namelen as isize) as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"User option must be @name value")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    value = s.offset(namelen as isize);
    while *value as i32 == ' ' as i32 || *value as i32 == '\t' as i32 {
        value = value.offset(1);
    }
    if *value as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"User option must be @name value")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    copy = xstrndup(s, namelen);
    let matched = OptionName::resolve(CStr::from_ptr(copy).to_bytes());
    free(copy as *mut ::core::ffi::c_void);
    // Only a user option without an array key can be added here.
    let name = match matched {
        Ok(OptionName {
            name,
            key: None,
        }) if OptionName::is_user(&name) => name,
        _ => {
            what = if (*item).option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS {
                b"hook\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"option\0".as_ptr() as *const ::core::ffi::c_char
            };
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                message.bytes(b"User ");
                message.c_str(what);
                message.bytes(b" name must start with @");
            });
            return PromptResult::PROMPT_CLOSE;
        }
    };
    (*item)
        .owner
        .with_options_mut(|options| {
            options.set_string(&name, c_bytes!(value), false);
        });
    let name_c = build_c_string_or_fatal(|output| output.bytes(&name));
    if (*item).option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS {
        hooks_add_event(name_c.as_ptr());
    }
    (*item)
        .owner
        .with_core(|core| push_option_changes(core, name_c.as_ptr()));
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_add_option(
    c: *mut Client,
    data: *mut CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
    option_type: CustomizeOptionKind,
) {
    let prompt: &[u8] = if option_type == CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS {
        b"New user hook: "
    } else {
        b"New user option: "
    };
    let mut new_item = CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION;
    new_item.option_type = option_type;
    new_item.scope = scope;
    new_item.owner = owner;
    let new_item = Rc::new(new_item);
    (*data)
        .tree
        .set_prompt(
            c,
            prompt,
            b"@",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |_context, _tree, c, s, key| {
                window_customize_prompt_callback(CustomizePromptAction::AddOption, &new_item, c, s, key)
            }),
        );
}
unsafe fn window_customize_add_environment_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let input = c_bytes!(s);
    if let Some(name) = input.strip_prefix(b"-") {
        if name.is_empty() || name.contains(&b'=') {
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                message.bytes(b"Bad environment variable: ");
                message.bytes(input);
            });
            return PromptResult::PROMPT_CLOSE;
        }
        (*item)
            .owner
            .with_environment_mut(|environment| environment.clear(name));
    } else {
        let separator = match input
            .iter()
            .position(|byte| *byte == b'=')
        {
            Some(separator) if separator != 0 => separator,
            _ => {
                status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                    message.bytes(b"Environment variable must be NAME=value")
                });
                return PromptResult::PROMPT_CLOSE;
            }
        };
        (*item)
            .owner
            .with_environment_mut(|environment| {
                environment.set(&input[..separator], &input[separator + 1..], false);
            });
    }
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_add_environment(
    c: *mut Client,
    data: *mut CustomizeModeState,
    scope: CustomizeScope,
    owner: CustomizeOwner,
) {
    let mut new_item = CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
    new_item.scope = scope;
    new_item.owner = owner;
    let new_item = Rc::new(new_item);
    (*data)
        .tree
        .set_prompt(
            c,
            b"New environment: ",
            b"",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |_context, _tree, c, s, key| {
                window_customize_prompt_callback(CustomizePromptAction::AddEnvironment, &new_item, c, s, key)
            }),
        );
}
fn window_customize_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
    edit: Box<CustomizeEditState>,
) {
    unsafe {
        let item = edit.item;
        let item_pointer = Rc::as_ptr(&item).cast_mut();
        let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
        let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
        let Some(state) = item
            .mode
            .upgrade()
        else {
            free(buf as *mut ::core::ffi::c_void);
            return;
        };
        state
            .borrow_mut()
            .editor = None;
        let data = state.as_ptr();
        let pane = (*data).pane();
        if buf.is_null() || len == 0 {
            free(buf.cast());
            return;
        }
        if *buf.offset((len - 1) as isize) as i32 == '\n' as i32 {
            len -= 1;
        }
        value = xmalloc(len + 1) as *mut ::core::ffi::c_char;
        ptr::copy_nonoverlapping(buf, value, len);
        *value.offset(len as isize) = '\0' as ::core::ffi::c_char;
        free(buf as *mut ::core::ffi::c_void);
        '_out: {
            match edit.edit_type {
                CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_OPTION => {
                    if window_customize_option_editable(data, item_pointer) != 0
                        && !window_customize_set_option_value(item_pointer, value)
                    {
                        break '_out;
                    }
                }
                CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND => {
                    if window_customize_set_command_value(item_pointer, value, &raw mut cause) != 0 as i32 {
                        free(cause as *mut ::core::ffi::c_void);
                        break '_out;
                    }
                }
                CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE => {
                    if window_customize_set_note_value(item_pointer, value) != 0 as i32 {
                        break '_out;
                    }
                }
                CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT => {
                    if window_customize_check_item(data, item_pointer, None) == 0 {
                        break '_out;
                    } else {
                        let name = c_bytes!((*item_pointer).name);
                        let hidden = (*item_pointer).environ_hidden;
                        (*item_pointer)
                            .owner
                            .with_environment_mut(|environment| {
                                window_customize_set_environment_value(
                                    environment,
                                    name,
                                    hidden,
                                    c_bytes!(value),
                                );
                            });
                    }
                }
                _ => {}
            }
            (*data)
                .tree
                .rebuild();
            (*data)
                .tree
                .draw();
            (*pane)
                .flags
                .insert(crate::mux::window::PaneFlags::REDRAW);
        }
        free(value as *mut ::core::ffi::c_void);
    }
}
unsafe fn window_customize_start_edit(
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
    mut c: *mut Client,
) {
    let value: BString;
    let mut edit_type: CustomizeEditKind = CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_OPTION;
    if (*data)
        .editor
        .is_some()
        || item.is_null()
    {
        return;
    }
    if (*item).r#type == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION {
        if window_customize_option_editable(data, item) == 0 {
            return;
        }
        let array_key = (!(*item)
            .array_key
            .is_null())
        .then(|| CStr::from_ptr((*item).array_key));
        let Some(option_value) = window_customize_option_value((*item).owner, c_bytes!((*item).name), array_key)
        else {
            return;
        };
        value = option_value;
        edit_type = CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_OPTION;
        // The branches below join the same owned value, so their C producers are
        // copied and released where they are read.
    } else if (*item).r#type == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY {
        let name = (*data)
            .tree
            .current_name();
        let Some(binding) = window_customize_binding(item) else {
            return;
        };
        if name == b"Command" {
            value = BString::from(
                binding
                    .command_list()
                    .print(0),
            );
            edit_type = CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND;
        } else if name == b"Note" {
            value = match binding.note() {
                Some(note) => BString::from(note),
                None => BString::default(),
            };
            edit_type = CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE;
        } else {
            return;
        }
    } else if (*item).r#type == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
        if window_customize_check_item(data, item, None) == 0 {
            return;
        }
        let name = c_bytes!((*item).name);
        let environment_value = (*item)
            .owner
            .with_environment(|environment| {
                environment
                    .find(name)
                    .and_then(|entry| entry.value())
            });
        let Some(environment_value) = environment_value else {
            return;
        };
        value = environment_value;
        edit_type = CustomizeEditKind::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT;
    } else {
        return;
    }
    let pane = &*(*data).pane();
    let edit = Box::new(CustomizeEditState {
        wp_id: pane
            .id
            .get(),
        edit_type,
        item: window_customize_copy_item(item),
    });
    let editor_input: &[u8] = if value.is_empty() { b"\n" } else { &value };
    (*data).editor = spawn_editor(
        c,
        editor_input,
        Box::new(move |buffer, length| window_customize_edit_close_cb(buffer, length, edit)),
    );
}
unsafe fn window_customize_set_option(
    c: *mut Client,
    data: *mut CustomizeModeState,
    item: *mut CustomizeItem,
    global: i32,
    mut pane: i32,
) {
    let name = (*item).name;
    let array_key = (*item).array_key;
    let mut target = FindState::default();
    if item.is_null() || window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let name_bytes = c_bytes!(name);
    let array_key_ref = (!array_key.is_null()).then(|| CStr::from_ptr(array_key));
    let Some(option) = window_customize_resolve_owner_option((*item).owner, name_bytes, array_key_ref) else {
        return;
    };
    let definition = option.definition;
    if definition.is_some_and(|definition| {
        !definition
            .scope
            .contains(OptionScope::PANE)
    }) {
        pane = 0;
    }
    let is_array = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::ARRAY)
    });
    let scope = if is_array {
        (*item).scope
    } else if global != 0 {
        match (*item).scope {
            CustomizeScope::WINDOW_CUSTOMIZE_SESSION => CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
            CustomizeScope::WINDOW_CUSTOMIZE_WINDOW | CustomizeScope::WINDOW_CUSTOMIZE_PANE => {
                CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW
            }
            scope => scope,
        }
    } else {
        match (*item).scope {
            CustomizeScope::WINDOW_CUSTOMIZE_WINDOW
            | CustomizeScope::WINDOW_CUSTOMIZE_PANE
            | CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => {
                if pane != 0 {
                    CustomizeScope::WINDOW_CUSTOMIZE_PANE
                } else {
                    CustomizeScope::WINDOW_CUSTOMIZE_WINDOW
                }
            }
            CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => CustomizeScope::WINDOW_CUSTOMIZE_SESSION,
            scope => scope,
        }
    };
    let owner = if scope == (*item).scope {
        (*item).owner
    } else {
        let model = (*item)
            .owner
            .model
            .expect("customize option has no core owner");
        window_customize_owner(model, scope, &target)
    };
    if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Flag) {
        let current = window_customize_resolve_owner_option(owner, name_bytes, None)
            .and_then(|option| option.number)
            .expect("flag option has no number");
        owner.with_options_mut(|options| {
            if options
                .get_only(name_bytes)
                .is_none()
            {
                options.set_default(definition);
            }
            options.set_number(name_bytes, (current == 0) as i64);
        });
    } else if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Choice) {
        let current = window_customize_resolve_owner_option(owner, name_bytes, None)
            .and_then(|option| option.number)
            .expect("choice option has no number") as usize;
        let choice = if definition
            .choices
            .get(current + 1)
            .is_some()
        {
            current + 1
        } else {
            0
        };
        owner.with_options_mut(|options| {
            if options
                .get_only(name_bytes)
                .is_none()
            {
                options.set_default(definition);
            }
            options.set_number(name_bytes, choice as i64);
        });
    } else {
        let text = window_customize_scope_text(scope, &target);
        let space: &[u8] = if !text.is_empty() {
            b", for "
        } else if scope != CustomizeScope::WINDOW_CUSTOMIZE_SERVER {
            b", global"
        } else {
            b""
        };
        let prompt = build_c_string_or_fatal(|out| {
            out.bytes(b"(");
            out.c_str(name);
            if is_array {
                out.bytes(b"[");
                if array_key.is_null() {
                    out.bytes(b"+");
                } else {
                    out.c_str(array_key);
                }
                out.bytes(b"]");
            }
            out.bytes(space);
            out.bytes(&text);
            out.bytes(b") ");
        });
        let mut new_item = CustomizeItem::new(
            (*data)
                .weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION;
        new_item.option_type = (*item).option_type;
        new_item.scope = scope;
        new_item.owner = owner;
        new_item.name = xstrdup(name);
        if !array_key.is_null() {
            new_item.array_key = xstrdup(array_key);
        }
        let new_item = Rc::new(new_item);
        (*data)
            .tree
            .set_prompt(
                c,
                prompt.to_bytes(),
                &option.value,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(move |_context, _tree, c, s, key| {
                    window_customize_prompt_callback(CustomizePromptAction::SetOption, &new_item, c, s, key)
                }),
            );
    }
}
unsafe fn window_customize_set_array_key_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    if item.is_null() {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name = (*item).name;
    let array_key = (*item).array_key;
    if array_key.is_null() || window_customize_check_item(data, item, None) == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let name_bytes = c_bytes!(name);
    let new_key = CStr::from_ptr(s);
    let old_key = CStr::from_ptr(array_key);
    let result = (*item)
        .owner
        .with_options_mut(|options| {
            let option = options.get_only_mut(name_bytes)?;
            if option
                .array_item(new_key.to_bytes())
                .is_some()
            {
                return None;
            }
            let value = option.to_bytes(Some(old_key.to_bytes()), false);
            if let Err(error) = option.array_set(new_key.to_bytes(), &value, false) {
                return Some(Err(error));
            }
            let _ = option.array_unset(old_key.to_bytes());
            Some(Ok(()))
        });
    let Some(result) = result else {
        return PromptResult::PROMPT_CLOSE;
    };
    if let Err(error) = result {
        let text = window_customize_error_text(&error);
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&text));
        return PromptResult::PROMPT_CLOSE;
    }
    (*item)
        .owner
        .with_core(|core| push_option_changes(core, (*item).name));
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    PromptResult::PROMPT_CLOSE
}
unsafe fn window_customize_set_array_key(
    mut c: *mut Client,
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
) {
    if item.is_null()
        || (*item)
            .array_key
            .is_null()
        || window_customize_check_item(data, item, None) == 0
    {
        return;
    }
    let prompt = build_c_string_or_fatal(|out| {
        out.bytes(b"(");
        out.c_str((*item).name);
        out.bytes(b"[");
        out.c_str((*item).array_key);
        out.bytes(b"]) ");
    });
    let mut new_item = CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION;
    new_item.option_type = (*item).option_type;
    new_item.scope = (*item).scope;
    new_item.owner = (*item).owner;
    new_item.name = xstrdup((*item).name);
    new_item.array_key = xstrdup((*item).array_key);
    let new_item = Rc::new(new_item);
    (*data)
        .tree
        .set_prompt(
            c,
            prompt.to_bytes(),
            c_bytes!((*item).array_key),
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |_context, _tree, c, s, key| {
                window_customize_prompt_callback(CustomizePromptAction::SetArrayKey, &new_item, c, s, key)
            }),
        );
}
unsafe fn window_customize_unset_environment(mut data: *mut CustomizeModeState, mut item: *mut CustomizeItem) {
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    let owner = (*item).owner;
    let name = c_bytes!((*item).name);
    if !owner.with_environment(|environment| {
        environment
            .find(name)
            .is_some()
    }) {
        return;
    }
    let current = (*data)
        .tree
        .current_item()
        .customize();
    if current
        .as_ref()
        .is_some_and(|current| Rc::as_ptr(current) == item.cast_const())
    {
        (*data)
            .tree
            .up(false);
    }
    owner.with_environment_mut(|environment| environment.unset(name));
}
unsafe fn window_customize_unset_option(mut data: *mut CustomizeModeState, mut item: *mut CustomizeItem) {
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    let owner = (*item).owner;
    let name = c_bytes!((*item).name);
    let array_key = (!(*item)
        .array_key
        .is_null())
    .then(|| CStr::from_ptr((*item).array_key));
    let Some(option) = window_customize_snapshot_option(owner, name, array_key, false) else {
        return;
    };
    if !(*item)
        .array_key
        .is_null()
        && (*data)
            .tree
            .current_item()
            .customize()
            .as_ref()
            .is_some_and(|current| Rc::as_ptr(current) == item.cast_const())
    {
        (*data)
            .tree
            .up(false);
    }
    let prepared = if owner.is_global_options() && array_key.is_none() {
        option
            .definition
            .map(OptionDef::default_command)
    } else {
        None
    };
    owner.with_options_mut(|options| {
        let _ = options.unset(name, array_key.map(CStr::to_bytes), prepared);
    });
}
unsafe fn window_customize_reset_option(mut data: *mut CustomizeModeState, mut item: *mut CustomizeItem) {
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    if !(*item)
        .array_key
        .is_null()
    {
        return;
    }
    let name = c_bytes!((*item).name);
    let mut owner = Some((*item).owner);
    while let Some(current) = owner {
        owner = current.parent();
        let Some(option) = window_customize_snapshot_option(current, name, None, false) else {
            continue;
        };
        let prepared = if current.is_global_options() {
            option
                .definition
                .map(OptionDef::default_command)
        } else {
            None
        };
        current.with_options_mut(|options| {
            let _ = options.unset(name, None, prepared);
        });
    }
}
unsafe fn window_customize_set_command_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = window_customize_binding(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    match CmdList::parse(c_bytes!(s), None) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&error));
            return PromptResult::PROMPT_CLOSE;
        }
        Ok(list) => {
            window_customize_set_commands(&binding, list);
            (*data)
                .tree
                .rebuild();
            (*data)
                .tree
                .draw();
            let pane = &mut *(*data).pane();
            window_customize_mark_redraw(pane);
            return PromptResult::PROMPT_CLOSE;
        }
    };
}
unsafe fn window_customize_set_note_callback(
    _c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(binding) = window_customize_binding(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    window_customize_set_note(&binding, Some(c_bytes!(s)));
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_set_key(
    mut c: *mut Client,
    mut data: *mut CustomizeModeState,
    mut item: *mut CustomizeItem,
) {
    if item.is_null() {
        return;
    }
    let Some(binding) = window_customize_binding(item) else {
        return;
    };
    let key = binding.key();
    let selected_name = (*data)
        .tree
        .current_name();
    if selected_name == b"Repeat" {
        window_customize_set_repeat(&binding, !binding.repeat());
    } else if selected_name == b"Command" {
        let key_name = key.name(false);
        let prompt = build_c_string_or_fatal(|out| {
            out.bytes(b"(");
            out.bytes(&key_name);
            out.bytes(b") ");
        });
        let value = binding
            .command_list()
            .print(0);
        let mut new_item = CustomizeItem::new(
            (*data)
                .weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY;
        new_item.scope = (*item).scope;
        new_item.table = xstrdup((*item).table);
        new_item.key = key;
        let new_item = Rc::new(new_item);
        (*data)
            .tree
            .set_prompt(
                c,
                prompt.to_bytes(),
                &value,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(move |_context, _tree, c, s, key| {
                    window_customize_prompt_callback(CustomizePromptAction::SetCommand, &new_item, c, s, key)
                }),
            );
    } else if selected_name == b"Note" {
        let key_name = key.name(false);
        let prompt = build_c_string_or_fatal(|out| {
            out.bytes(b"(");
            out.bytes(&key_name);
            out.bytes(b") ");
        });
        let mut new_item = CustomizeItem::new(
            (*data)
                .weak
                .clone(),
        );
        new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY;
        new_item.scope = (*item).scope;
        new_item.table = xstrdup((*item).table);
        new_item.key = key;
        let new_item = Rc::new(new_item);
        let note = match binding.note() {
            Some(note) => note,
            None => b"".as_bstr(),
        };
        (*data)
            .tree
            .set_prompt(
                c,
                prompt.to_bytes(),
                note,
                PromptKind::PROMPT_TYPE_COMMAND,
                PROMPT_NOFORMAT,
                Box::new(move |_context, _tree, c, s, key| {
                    window_customize_prompt_callback(CustomizePromptAction::SetNote, &new_item, c, s, key)
                }),
            );
    }
}
unsafe fn window_customize_add_key_callback(
    mut c: *mut Client,
    item: *mut CustomizeItem,
    mut s: *const ::core::ffi::c_char,
    _key0: PromptKeyResult,
) -> PromptResult {
    let Some(state) = window_customize_item_state(item) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let data = state.as_ptr();
    if s.is_null() || *s as i32 == '\0' as i32 {
        return PromptResult::PROMPT_CLOSE;
    }
    let input = c_bytes!(s);
    let keylen = match input
        .iter()
        .position(|byte| matches!(byte, b' ' | b'\t'))
    {
        Some(keylen) => keylen,
        None => input.len(),
    };
    if keylen == 0 || keylen == input.len() {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    let mut command = &input[keylen..];
    while matches!(command.first(), Some(b' ' | b'\t')) {
        command = &command[1..];
    }
    if command.is_empty() {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return PromptResult::PROMPT_CLOSE;
    }
    let key_name = &input[..keylen];
    let key = match Key::from_name(key_name) {
        Some(key) => key,
        None => Key::UNKNOWN,
    };
    if key == Key::NONE || key == Key::UNKNOWN {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Unknown key: ");
            message.bytes(key_name);
        });
        return PromptResult::PROMPT_CLOSE;
    }
    match CmdList::parse(command, None) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&error));
            return PromptResult::PROMPT_CLOSE;
        }
        Ok(list) => {
            key_bindings_add(c_bytes!((*item).table), key, None, false, Some(list));
            (*data)
                .tree
                .rebuild();
            (*data)
                .tree
                .draw();
            let pane = &mut *(*data).pane();
            window_customize_mark_redraw(pane);
            return PromptResult::PROMPT_CLOSE;
        }
    };
}
unsafe fn window_customize_add_key(mut c: *mut Client, mut data: *mut CustomizeModeState, table: &[u8]) {
    let mut prompt = Vec::with_capacity(table.len() + 13);
    prompt.extend_from_slice(b"New key in ");
    prompt.extend_from_slice(table);
    prompt.extend_from_slice(b": ");
    let mut new_item = CustomizeItem::new(
        (*data)
            .weak
            .clone(),
    );
    new_item.r#type = CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY;
    new_item.scope = CustomizeScope::WINDOW_CUSTOMIZE_KEY;
    let table = build_c_string_or_fatal(|value| value.bytes(table));
    new_item.table = xstrdup(table.as_ptr());
    let new_item = Rc::new(new_item);
    (*data)
        .tree
        .set_prompt(
            c,
            &prompt,
            b"",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |_context, _tree, c, s, key| {
                window_customize_prompt_callback(CustomizePromptAction::AddKey, &new_item, c, s, key)
            }),
        );
}
unsafe fn window_customize_unset_key(mut data: *mut CustomizeModeState, mut item: *mut CustomizeItem) {
    if item.is_null() {
        return;
    }
    let Some(binding) = window_customize_binding(item) else {
        return;
    };
    if (*data)
        .tree
        .current_item()
        .customize()
        .as_ref()
        .is_some_and(|current| Rc::as_ptr(current) == item.cast_const())
    {
        (*data)
            .tree
            .up(false);
    }
    key_bindings_remove(binding.table_name(), binding.key());
}
unsafe fn window_customize_reset_key(mut data: *mut CustomizeModeState, mut item: *mut CustomizeItem) {
    if item.is_null() {
        return;
    }
    let Some(binding) = window_customize_binding(item) else {
        return;
    };
    let default_binding = KeyTableRef::lookup(binding.table_name(), false).and_then(|table| {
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
    if default_binding.is_none()
        && (*data)
            .tree
            .current_item()
            .customize()
            .as_ref()
            .is_some_and(|current| Rc::as_ptr(current) == item.cast_const())
    {
        (*data)
            .tree
            .up(false);
    }
    key_bindings_reset(binding.table_name(), binding.key());
}
unsafe fn window_customize_change_each(
    core: &CoreState,
    data: *mut CustomizeModeState,
    item: *mut CustomizeItem,
    _c: *mut Client,
    _key: Key,
) {
    let mut r#type: CustomizeItemKind = (*item).r#type;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        name = xstrdup((*item).name);
    }
    match (*data).change {
        CustomizeChange::WINDOW_CUSTOMIZE_UNSET => {
            if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_unset_key(data, item);
            } else if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
                window_customize_unset_environment(data, item);
            } else {
                window_customize_unset_option(data, item);
            }
        }
        CustomizeChange::WINDOW_CUSTOMIZE_RESET => {
            if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_reset_key(data, item);
            } else if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
                window_customize_reset_option(data, item);
            }
        }
        _ => {}
    }
    if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        push_option_changes(core, name);
    }
    free(name as *mut ::core::ffi::c_void);
}
unsafe fn window_customize_change_current_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    _client: *mut Client,
    input: *const i8,
    _key: PromptKeyResult,
) -> PromptResult {
    let core = context.core();
    let state = context.state::<CustomizeModeState>();
    let data = state.as_ptr();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    if input.is_null() || *input == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    if tolower(*input as u8 as i32) != 'y' as i32 || *input.add(1) != 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    let Some(item) = tree
        .current_item()
        .customize()
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    let item = Rc::as_ptr(&item).cast_mut();
    let r#type = (*item).r#type;
    if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        name = xstrdup((*item).name);
    }
    match (*data).change {
        CustomizeChange::WINDOW_CUSTOMIZE_UNSET => {
            if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_unset_key(data, item);
            } else if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
                window_customize_unset_environment(data, item);
            } else {
                window_customize_unset_option(data, item);
            }
        }
        CustomizeChange::WINDOW_CUSTOMIZE_RESET => {
            if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_reset_key(data, item);
            } else if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
                window_customize_reset_option(data, item);
            }
        }
        _ => {}
    }
    if r#type.0 == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        push_option_changes(core, name);
    }
    free(name as *mut ::core::ffi::c_void);
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_change_tagged_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: *mut Client,
    input: *const i8,
    _key: PromptKeyResult,
) -> PromptResult {
    let core = context.core();
    let state = context.state::<CustomizeModeState>();
    let data = state.as_ptr();
    if input.is_null() || *input == 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    if tolower(*input as u8 as i32) != 'y' as i32 || *input.add(1) != 0 {
        return PromptResult::PROMPT_CLOSE;
    }
    tree.each_tagged(
        |item, client, key| {
            if let Some(item) = item.customize() {
                window_customize_change_each(core, data, Rc::as_ptr(&item).cast_mut(), client, key);
            }
        },
        client,
        Key::NONE,
        false,
    );
    (*data)
        .tree
        .rebuild();
    (*data)
        .tree
        .draw();
    let pane = &mut *(*data).pane();
    window_customize_mark_redraw(pane);
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn window_customize_add_current(mut c: *mut Client, mut data: *mut CustomizeModeState) -> i32 {
    let mut target = FindState::default();
    let name = (*data)
        .tree
        .current_name();
    // SAFETY: the mode data owns its state; nothing else reaches it here.
    let mode_target = &(*data).fs;
    if cmd_find_valid_state(mode_target) != 0 {
        cmd_find_copy_state(&mut target, mode_target);
    } else {
        cmd_find_from_pane(&mut target, (*data).pane(), FindFlags::empty());
    }
    let model = (&*(*data).pane())
        .model
        .expect("customize mode pane has no core owner");
    if name == b"Server Options" {
        window_customize_add_option(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_SERVER,
            CustomizeOwner::new(model, CustomizeOwnerName::Server),
            CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if name == b"Session Options" {
        window_customize_add_option(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_SESSION,
            window_customize_owner(model, CustomizeScope::WINDOW_CUSTOMIZE_SESSION, &target),
            CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if name == b"Window & Pane Options" {
        window_customize_add_option(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_PANE,
            window_customize_owner(model, CustomizeScope::WINDOW_CUSTOMIZE_PANE, &target),
            CustomizeOptionKind::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if name == b"Session Hooks" {
        window_customize_add_option(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_SESSION,
            window_customize_owner(model, CustomizeScope::WINDOW_CUSTOMIZE_SESSION, &target),
            CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as i32;
    }
    if name == b"Window & Pane Hooks" {
        window_customize_add_option(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_PANE,
            window_customize_owner(model, CustomizeScope::WINDOW_CUSTOMIZE_PANE, &target),
            CustomizeOptionKind::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as i32;
    }
    if name == b"Global Environment" {
        window_customize_add_environment(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            CustomizeOwner::new(model, CustomizeOwnerName::GlobalEnvironment),
        );
        return 1 as i32;
    }
    if name == b"Session Environment" {
        window_customize_add_environment(
            c,
            data,
            CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            window_customize_owner(model, CustomizeScope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT, &target),
        );
        return 1 as i32;
    }
    if let Some(table) = name.strip_prefix(b"Key Table - ") {
        window_customize_add_key(c, data, table);
        return 1 as i32;
    }
    return 0 as i32;
}
unsafe fn window_customize_confirm(
    client: *mut Client,
    data: *mut CustomizeModeState,
    prompt: &[u8],
    change: CustomizeChange,
    tagged: bool,
) {
    (*data).change = change;
    (*data)
        .tree
        .set_prompt(
            client,
            prompt,
            b"",
            PromptKind::PROMPT_TYPE_COMMAND,
            PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
            Box::new(move |context, tree, client, text, key| unsafe {
                if tagged {
                    window_customize_change_tagged_callback(context, tree, client, text, key)
                } else {
                    window_customize_change_current_callback(context, tree, client, text, key)
                }
            }),
        );
}
unsafe fn window_customize_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let client = context.client_pointer(arguments.client);
    let mut key = arguments.key;
    let state = context.state::<CustomizeModeState>();
    let (tree, editor_active) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .is_some(),
        )
    };
    let data = state.as_ptr();
    let pane = context.pane();
    let mut item = tree
        .current_item()
        .customize();
    let mut item_pointer = item
        .as_ref()
        .map_or(ptr::null_mut(), |item| Rc::as_ptr(item).cast_mut());
    let mut finished = false;
    if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        finished = tree.key(client, &mut key, arguments.mouse, None, None);
        item = tree
            .current_item()
            .customize();
        item_pointer = item
            .as_ref()
            .map_or(ptr::null_mut(), |item| Rc::as_ptr(item).cast_mut());
        match u64::from(key) {
            101 => {
                window_customize_start_edit(data, item_pointer, client);
            }
            97 => {
                if !(item_pointer.is_null()
                    || (*item_pointer)
                        .r#type
                        .0
                        != CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0)
                {
                    window_customize_set_array_key(client, data, item_pointer);
                }
            }
            13 | 115 => {
                if item_pointer.is_null() {
                    if window_customize_add_current(client, data) != 0 {
                        tree.rebuild();
                    }
                } else {
                    if (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0
                    {
                        window_customize_set_key(client, data, item_pointer);
                    } else if (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(client, data, item_pointer, 0 as i32);
                    } else {
                        window_customize_set_option(client, data, item_pointer, 0 as i32, 1 as i32);
                        push_option_changes(core, (*item_pointer).name);
                    }
                    tree.rebuild();
                }
            }
            119 => {
                if !(item_pointer.is_null()
                    || (*item_pointer)
                        .r#type
                        .0
                        != CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0)
                {
                    window_customize_set_option(client, data, item_pointer, 0 as i32, 0 as i32);
                    push_option_changes(core, (*item_pointer).name);
                    tree.rebuild();
                }
            }
            83 | 87 => {
                if !(item_pointer.is_null()
                    || (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_KEY.0)
                {
                    if (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(client, data, item_pointer, 1 as i32);
                    } else {
                        window_customize_set_option(client, data, item_pointer, 1 as i32, 0 as i32);
                        push_option_changes(core, (*item_pointer).name);
                    }
                    tree.rebuild();
                }
            }
            100 => {
                if !(item_pointer.is_null()
                    || (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_OPTION.0
                        && !(*item_pointer)
                            .array_key
                            .is_null()
                    || (*item_pointer)
                        .r#type
                        .0
                        == CustomizeItemKind::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0)
                {
                    let prompt = build_c_string_or_fatal(|out| {
                        out.bytes(b"Reset ");
                        out.c_str((*item_pointer).name);
                        out.bytes(b" to default? ");
                    });
                    window_customize_confirm(
                        client,
                        data,
                        prompt.to_bytes(),
                        CustomizeChange::WINDOW_CUSTOMIZE_RESET,
                        false,
                    );
                }
            }
            68 => {
                let tagged = tree.tagged_count();
                if tagged != 0 as u32 {
                    window_customize_confirm(
                        client,
                        data,
                        format!("Reset {tagged} tagged to default? ").as_bytes(),
                        CustomizeChange::WINDOW_CUSTOMIZE_RESET,
                        true,
                    );
                }
            }
            117 => {
                if !item_pointer.is_null() {
                    if !(*item_pointer)
                        .array_key
                        .is_null()
                    {
                        let prompt = build_c_string_or_fatal(|out| {
                            out.bytes(b"Unset ");
                            out.c_str((*item_pointer).name);
                            out.bytes(b"[");
                            out.c_str((*item_pointer).array_key);
                            out.bytes(b"]? ");
                        });
                        window_customize_confirm(
                            client,
                            data,
                            prompt.to_bytes(),
                            CustomizeChange::WINDOW_CUSTOMIZE_UNSET,
                            false,
                        );
                    } else {
                        let prompt = build_c_string_or_fatal(|out| {
                            out.bytes(b"Unset ");
                            out.c_str((*item_pointer).name);
                            out.bytes(b"? ");
                        });
                        window_customize_confirm(
                            client,
                            data,
                            prompt.to_bytes(),
                            CustomizeChange::WINDOW_CUSTOMIZE_UNSET,
                            false,
                        );
                    }
                }
            }
            85 => {
                let tagged = tree.tagged_count();
                if tagged != 0 as u32 {
                    window_customize_confirm(
                        client,
                        data,
                        format!("Unset {tagged} tagged? ").as_bytes(),
                        CustomizeChange::WINDOW_CUSTOMIZE_UNSET,
                        true,
                    );
                }
            }
            72 => {
                (*data).hide_global = ((*data).hide_global == 0) as i32;
                tree.rebuild();
            }
            67 => {
                (*data).hide_default = ((*data).hide_default == 0) as i32;
                tree.rebuild();
            }
            _ => {}
        }
    }
    if finished {
        window_pane_reset_mode(pane);
    } else {
        tree.draw();
        window_customize_draw_waiting(data);
        (*pane)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    fn edited_entry(
        environment: &mut Environment,
        name: &CStr,
        saved_hidden: bool,
        typed: &[u8],
    ) -> (Option<Vec<u8>>, bool) {
        window_customize_set_environment_value(environment, name.to_bytes(), saved_hidden, typed);

        let entry = environment
            .find(name.to_bytes())
            .expect("the edit must leave an entry behind");
        let value = match entry.value() {
            Some(value) => Some(value.to_vec()),
            None => None,
        };
        (value, entry.is_hidden())
    }

    #[test]
    fn a_live_hidden_entry_stays_hidden_across_an_edit() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);

        let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"new-\xfe");
        assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
        assert!(hidden);
    }

    #[test]
    fn a_live_entry_outranks_the_stale_flag_saved_on_the_item() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"live", false);

        let (value, hidden) = edited_entry(&mut environment, c"NAME", true, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(!hidden);
    }

    #[test]
    fn a_missing_entry_falls_back_to_the_flag_saved_on_the_item() {
        let mut environment = Environment::default();

        let (value, hidden) = edited_entry(&mut environment, c"NAME", true, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }

    #[test]
    fn the_flag_snapshotted_for_the_tree_survives_a_later_edit() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);

        // The tree records the flag seen at build time; the entry can be gone by
        // the time the prompt callback runs, which is exactly the fallback path.
        let saved_hidden = environment
            .entries()
            .find(|entry| entry.name() == b"NAME")
            .expect("the built tree saw the entry")
            .is_hidden();
        environment.unset(b"NAME");

        let (value, hidden) = edited_entry(&mut environment, c"NAME", saved_hidden, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }

    fn a_cleared_live_entry_keeps_its_flag_when_given_a_value() {
        let mut environment = Environment::default();
        environment.set(b"NAME", b"old", true);
        environment.clear(b"NAME");

        let (value, hidden) = edited_entry(&mut environment, c"NAME", false, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert!(hidden);
    }
}
