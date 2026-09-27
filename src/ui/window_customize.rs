pub use crate::app::server_client::client;
use crate::app::tmux::{global_environ, global_options, global_s_options, global_w_options};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_copy_state, cmd_find_from_pane, cmd_find_valid_state};
use crate::environment::{self as environment, Environment, EnvironmentValue};
use crate::events::hooks::{
    hooks_add_event, hooks_is_event, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};
use crate::platform::bytes::ByteWriter;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_nputs,
    screen_write_text,
};
use crate::terminal::tty_keys::MouseEvent;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_list_print;
use crate::command::cmd_parse::cmd_parse_from_string;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_from_state, format_expand, format_free, format_pretty_time, format_true,
};
use crate::mux::PaneId;
pub use crate::mux::session::session;
pub use crate::mux::spawn::spawn_editor_state;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_call, window_mode_state, window_pane_find_by_id,
    window_pane_index, window_pane_reset_mode,
};
pub use crate::mux::window::{window_mode_entry, window_pane, winlink};
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::style::style_apply;
pub use crate::ui::menu::{box_lines, menu_item};
use crate::ui::mode_tree::{
    TreeItem, TreeMode, mode_tree_add, mode_tree_build, mode_tree_count_tagged, mode_tree_draw,
    mode_tree_draw_as_parent, mode_tree_each_tagged, mode_tree_free, mode_tree_get_current,
    mode_tree_get_current_name, mode_tree_key, mode_tree_no_tag, mode_tree_remove, mode_tree_resize,
    mode_tree_set_prompt, mode_tree_start, mode_tree_up, mode_tree_zoom, unsafe_tree_callbacks,
};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
pub use crate::ui::sort::sort_criteria;
use crate::ui::status::status_message_set;

pub use crate::config::key_bindings::{KeyBinding, KeyTable};
use crate::config::key_bindings::{
    key_bindings_add, key_bindings_first, key_bindings_first_table, key_bindings_get, key_bindings_get_default,
    key_bindings_get_table, key_bindings_next, key_bindings_next_table, key_bindings_remove, key_bindings_reset,
};

pub use crate::config::options::options_table_entry;
use crate::config::options::{
    OptionArrayItem, OptionEntry, OptionError, OptionStore, options_array_first, options_array_get,
    options_array_get_index, options_array_item_key, options_array_next, options_array_set, options_array_unset,
    options_copied_string, options_create, options_default, options_default_to_string, options_first,
    options_free, options_get, options_get_fire_count, options_get_fire_time, options_get_monitor_data,
    options_get_number, options_get_only, options_match_name, options_name, options_next, options_owner,
    options_push_changes, options_remove_or_default, options_set_from_string, options_set_number,
    options_set_string_value, options_to_string,
};
use crate::config::options_table::{OPTIONS_TABLE, OptionDef, OptionFlags, OptionKind, OptionScope};
use std::ffi::{CStr, CString};
use std::{mem, ptr};

pub use crate::ui::mode_tree::mode_tree_data;

use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray, xsnprintf, xstrdup, xstrndup};
pub use crate::ui::mode_tree::mode_tree_item;

pub use crate::config::key_string::Key;
use crate::config::key_string::{key_to_cstring, parse_key};
use crate::platform::libc_bindings::{
    free, memcpy, strchr, strcmp, strcspn, strlcat, strlen, strncmp, tolower, toupper,
};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_customize_modedata {
    pub wp: *mut window_pane,
    pub dead: i32,
    pub references: i32,
    pub data: *mut mode_tree_data,
    pub editor: *mut spawn_editor_state,
    pub edit: *mut window_customize_editdata,
    pub format: *mut ::core::ffi::c_char,
    pub hide_global: i32,
    pub hide_default: i32,
    pub prompt_flags: i32,
    pub item_list: *mut *mut window_customize_itemdata,
    pub item_size: u32,
    pub fs: cmd_find_state,
    pub change: window_customize_change,
}
// Prompt and confirmation callbacks retain the C-allocated data after the mode has exited.
// The Box owns only this handle; the data remains alive until its last callback releases it.
struct CustomizeMode {
    data: ptr::NonNull<window_customize_modedata>,
}
impl CustomizeMode {
    fn refcounted_data(&self) -> *mut window_customize_modedata {
        self.data
            .as_ptr()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_change(pub u32);
impl window_customize_change {
    pub const WINDOW_CUSTOMIZE_UNSET: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_RESET: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_customize_itemdata {
    pub data: *mut window_customize_modedata,
    pub r#type: window_customize_item_type,
    pub option_type: window_customize_option_type,
    pub scope: window_customize_scope,
    pub table: *mut ::core::ffi::c_char,
    pub key: Key,
    pub oo: *mut OptionStore,
    pub environ: *mut Environment,
    pub environ_hidden: bool,
    pub name: *mut ::core::ffi::c_char,
    pub array_key: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_scope(pub u32);
impl window_customize_scope {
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
pub struct window_customize_option_type(pub u32);
impl window_customize_option_type {
    pub const WINDOW_CUSTOMIZE_OPTIONS: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_HOOKS: Self = Self(1);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_item_type(pub u32);
impl window_customize_item_type {
    pub const WINDOW_CUSTOMIZE_ITEM_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_ITEM_KEY: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_customize_editdata {
    pub wp_id: u32,
    pub edit_type: window_customize_edit_type,
    pub item: *mut window_customize_itemdata,
    pub editor: *mut spawn_editor_state,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_edit_type(pub u32);
impl window_customize_edit_type {
    pub const WINDOW_CUSTOMIZE_EDIT_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_NOTE: Self = Self(2);
    pub const WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT: Self = Self(3);
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, usize, *mut ::core::ffi::c_void) -> ()>;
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
static mut window_customize_menu_items: [menu_item; 12] = [
    menu_item {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\r'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Edit\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('e'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::RIGHT,
        command: ptr::null(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('t'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('\u{14}'),
        command: ptr::null(),
    },
    menu_item {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('T'),
        command: ptr::null(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    menu_item {
        name: b"Changed Only\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('C'),
        command: ptr::null(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::NONE,
        command: ptr::null(),
    },
    menu_item {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('q'),
        command: ptr::null(),
    },
    menu_item {
        name: ptr::null(),
        key: Key::NONE,
        command: ptr::null(),
    },
];
pub static window_customize_mode: WindowModeDescriptor = WindowModeDescriptor::native(
    c"options-mode",
    Some(unsafe { CStr::from_ptr(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr()) }),
    0,
    window_customize_init,
);
unsafe extern "C" fn window_customize_get_tag(
    mut o: *mut OptionEntry,
    mut a: *mut OptionArrayItem,
    mut oe: *const OptionDef,
) -> u64 {
    let mut offset: u64 = 0;
    if !a.is_null() {
        return a.expose_provenance() as usize as u64;
    }
    if oe.is_null() {
        return o.expose_provenance() as u64;
    }
    offset = (((oe as *mut ::core::ffi::c_char).offset_from(OPTIONS_TABLE.as_ptr() as *mut ::core::ffi::c_char)
        as usize)
        / size_of::<OptionDef>()) as u64;
    return ((2 as u64) << 62 as i32 | (offset << 32 as i32) as u64 | 1 as u64) as u64;
}
unsafe fn window_customize_get_tree(
    mut scope: window_customize_scope,
    target: &cmd_find_state,
) -> *mut OptionStore {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_NONE | window_customize_scope::WINDOW_CUSTOMIZE_KEY => {
            return ptr::null_mut();
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER => return global_options,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => {
            return global_s_options;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
            // SAFETY: a scope is only asked of a target that has its object.
            let session = &*target.session();
            return session.options;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => return global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => {
            // SAFETY: as for the session.
            let window = &*target.window();
            return window.options;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
            // SAFETY: as for the session.
            let pane = &*target.pane();
            return pane.options;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            return ptr::null_mut();
        }
        _ => {}
    }
    return ptr::null_mut();
}
unsafe fn window_customize_get_environment(
    mut scope: window_customize_scope,
    target: &cmd_find_state,
) -> *mut Environment {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT => {
            return global_environ;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            return (*target.session())
                .environ
                .as_mut();
        }
        _ => return ptr::null_mut(),
    };
}
/// Whether `item` still names what the mode's target resolves to now; the
/// target used is left in `target` when one is given.
unsafe fn window_customize_check_item(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    target: Option<&mut cmd_find_state>,
) -> i32 {
    let mut own_target = cmd_find_state::default();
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
        cmd_find_from_pane(target, (*data).wp, FindFlags::empty());
    }
    if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
    {
        return ptr::addr_eq((*item).environ, window_customize_get_environment((*item).scope, target)) as i32;
    }
    return ptr::addr_eq((*item).oo, window_customize_get_tree((*item).scope, target)) as i32;
}
unsafe extern "C" fn window_customize_get_key(
    mut item: *mut window_customize_itemdata,
    mut ktp: *mut *mut KeyTable,
    mut bdp: *mut *mut KeyBinding,
) -> i32 {
    let mut kt: *mut KeyTable = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    kt = key_bindings_get_table((*item).table, false);
    if kt.is_null() {
        return 0 as i32;
    }
    bd = key_bindings_get(kt, (*item).key);
    if bd.is_null() {
        return 0 as i32;
    }
    if !ktp.is_null() {
        *ktp = kt;
    }
    if !bdp.is_null() {
        *bdp = bd;
    }
    return 1 as i32;
}
unsafe fn window_customize_scope_text(
    mut scope: window_customize_scope,
    target: &cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut idx: u32 = 0;
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
            window_pane_index(target.pane(), &raw mut idx);
            xasprintf(&raw mut s, b"pane %u\0".as_ptr() as *const ::core::ffi::c_char, idx);
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            // SAFETY: a scope is only named for a target that has its object.
            let session = &*target.session();
            xasprintf(
                &raw mut s,
                b"session %s\0".as_ptr() as *const ::core::ffi::c_char,
                session
                    .name
                    .as_ptr(),
            );
        }
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => {
            // SAFETY: as for the session.
            let winlink = &*target.winlink();
            xasprintf(&raw mut s, b"window %u\0".as_ptr() as *const ::core::ffi::c_char, winlink.idx);
        }
        _ => {
            s = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
    }
    return s;
}
unsafe extern "C" fn window_customize_write_hook_fire(
    mut ctx: *mut ScreenWriter,
    mut cx: u32,
    mut sx: u32,
    mut sy: u32,
    mut o: *mut OptionEntry,
) -> i32 {
    let mut fire_time_string: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut fire_count: u32 = 0;
    let mut fire_time: i64 = 0;
    if !options_get_monitor_data(o).is_null() {
        fire_count = hooks_monitor_get_fire_count(o);
        fire_time = hooks_monitor_get_fire_time(o);
    } else {
        fire_count = options_get_fire_count(o);
        fire_time = options_get_fire_time(o);
    }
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
unsafe extern "C" fn window_customize_add_item(
    mut data: *mut window_customize_modedata,
) -> *mut window_customize_itemdata {
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        ((*data).item_size + 1) as usize,
        size_of::<*mut window_customize_itemdata>(),
    ) as *mut *mut window_customize_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size = (*data).item_size + 1;
    let c2rust_lvalue_ptr = &raw mut *(*data)
        .item_list
        .offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr =
        xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    item = *c2rust_lvalue_ptr;
    return item;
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
    mut ctx: *mut ScreenWriter,
    mut cx: u32,
    mut sx: u32,
    mut sy: u32,
    mut more: i32,
    mut label: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) -> i32 {
    let mut s: *mut Screen = (*ctx).screen;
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
///
/// # Safety
/// All three must point at NUL-terminated strings that stay valid for the call.
unsafe fn window_customize_value_with_unit(
    out: &mut ByteWriter,
    value: *const ::core::ffi::c_char,
    space: *const ::core::ffi::c_char,
    unit: *const ::core::ffi::c_char,
) {
    out.c_str(value);
    out.c_str(space);
    out.c_str(unit);
}
unsafe extern "C" fn window_customize_free_item(mut item: *mut window_customize_itemdata) {
    free((*item).table as *mut ::core::ffi::c_void);
    free((*item).name as *mut ::core::ffi::c_void);
    free((*item).array_key as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_copy_item(
    mut item: *mut window_customize_itemdata,
) -> *mut window_customize_itemdata {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = (*item).data;
    (*new_item).r#type = (*item).r#type;
    (*new_item).option_type = (*item).option_type;
    (*new_item).scope = (*item).scope;
    (*new_item).key = (*item).key;
    (*new_item).oo = (*item).oo;
    (*new_item).environ = (*item).environ;
    (*new_item).environ_hidden = (*item).environ_hidden;
    if !(*item)
        .table
        .is_null()
    {
        (*new_item).table = xstrdup((*item).table);
    }
    if !(*item)
        .name
        .is_null()
    {
        (*new_item).name = xstrdup((*item).name);
    }
    if !(*item)
        .array_key
        .is_null()
    {
        (*new_item).array_key = xstrdup((*item).array_key);
    }
    return new_item;
}
unsafe extern "C" fn window_customize_finish_edit(mut ed: *mut window_customize_editdata) {
    window_customize_free_item((*ed).item);
    free(ed as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_draw_waiting(mut data: *mut window_customize_modedata) {
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let pane = &*(*data).wp;
    let mut s: *mut Screen = pane.screen;
    let mut gc: Cell = Cell::default();
    let mut text: [::core::ffi::c_char; 128] = [0; 128];
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut box_w: u32 = 0;
    let mut box_h: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut text_x: u32 = 0;
    let mut textlen: usize = 0;
    let mut pid: i32 = 0;
    if (*data)
        .editor
        .is_null()
    {
        return;
    }
    let screen = &*s;
    let grid = &*screen.grid;
    sx = grid.width;
    sy = grid.height;
    if sx == 0 as u32 || sy == 0 as u32 {
        return;
    }
    pid = spawn_get_editor_pid((*data).editor);
    if pid == -1 as i32 {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR (PID %ld)\0".as_ptr() as *const ::core::ffi::c_char,
            pid as i64,
        );
    }
    textlen = strlen(&raw mut text as *mut ::core::ffi::c_char);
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
    ctx = ScreenWriter::start(s);
    screen_write_cursormove(&raw mut ctx, Some(x), Some(y), false);
    screen_write_box(&raw mut ctx, box_w, box_h, box_lines::BOX_LINES_DEFAULT, &raw mut gc, ptr::null());
    screen_write_cursormove(&raw mut ctx, Some(x + 1), Some(y + 1), false);
    screen_write_clearcharacter(&raw mut ctx, box_w - 2, gc.background);
    screen_write_cursormove(&raw mut ctx, Some(text_x), Some(y + 1), false);
    screen_write_nputs(&raw mut ctx, (box_w - 2) as isize, &raw mut gc, |out| {
        out.c_str(&raw const text as *const ::core::ffi::c_char)
    });
    ctx.finish();
}
/// Stores the edited text `s` as the item's option value and reports whether it
/// was stored; the editor has nowhere to show why not.
unsafe fn window_customize_set_option_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
) -> bool {
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    let mut oo: *mut OptionStore = (*item).oo;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut idx: u32 = 0;
    let mut keybuf: [::core::ffi::c_char; 32] = [0; 32];
    o = options_get(oo, name);
    if o.is_null() {
        return false;
    }
    oe = options_table_entry(o);
    let result = if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::ARRAY)
    {
        if array_key.is_null() {
            idx = 0 as u32;
            while idx < INT_MAX as u32 {
                if options_array_get_index(o, idx).is_null() {
                    break;
                }
                idx = idx + 1;
            }
            xsnprintf(
                &raw mut keybuf as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            array_key = &raw mut keybuf as *mut ::core::ffi::c_char;
        }
        options_array_set(o, CStr::from_ptr(array_key), CStr::from_ptr(s), false)
    } else {
        options_set_from_string(oo, oe, name, Some(CStr::from_ptr(s)), false)
    };
    if result.is_err() {
        return false;
    }
    if (*item)
        .option_type
        .0
        == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
        && *name as i32 == '@' as i32
    {
        hooks_add_event(name);
    }
    options_push_changes((*item).name);
    return true;
}
unsafe extern "C" fn window_customize_option_editable(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) -> i32 {
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    if (*item)
        .r#type
        .0
        != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0
        || window_customize_check_item(data, item, None) == 0
    {
        return 0 as i32;
    }
    o = options_get((*item).oo, (*item).name);
    if o.is_null() {
        return 0 as i32;
    }
    oe = options_table_entry(o);
    if oe.is_null() {
        return 1 as i32;
    }
    if (*oe).kind == OptionKind::Flag || (*oe).kind == OptionKind::Choice {
        return 0 as i32;
    }
    return 1 as i32;
}
unsafe extern "C" fn window_customize_set_command_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> i32 {
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
        return -1 as i32;
    }
    match cmd_parse_from_string(s, ptr::null_mut()) {
        Err(error) => {
            *cause = xstrdup(
                error
                    .message()
                    .as_ptr(),
            );
            return -1 as i32;
        }
        Ok(list) => (*bd).set_command_list(std::rc::Rc::into_raw(list).cast_mut()),
    }
    return 0 as i32;
}
unsafe extern "C" fn window_customize_set_note_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
) -> i32 {
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
        return -1 as i32;
    }
    if *s as i32 == '\0' as i32 {
        (*bd).set_note(None);
    } else {
        (*bd).set_note(Some(::core::ffi::CStr::from_ptr(s)));
    }
    return 0 as i32;
}
unsafe extern "C" fn window_customize_set_environment_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
) {
    // The live entry, when it still exists, owns the hidden flag; the item only carries
    // the snapshot taken when the tree was built.
    let hidden = environment::find_entry((*item).environ, (*item).name)
        .map(|entry| entry.is_hidden())
        .unwrap_or((*item).environ_hidden);
    environment::set_value((*item).environ, (*item).name, s, hidden);
}
unsafe extern "C" fn window_customize_option_is_changed(
    mut o: *mut OptionEntry,
    mut array_key: *const ::core::ffi::c_char,
) -> i32 {
    let mut oe: *const OptionDef = options_table_entry(o);
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut defaults: *mut OptionEntry = ptr::null_mut();
    let mut item: *mut OptionArrayItem = ptr::null_mut();
    let mut default_item: *mut OptionArrayItem = ptr::null_mut();
    let mut changed: i32 = 0;
    if oe.is_null() || !options_get_monitor_data(o).is_null() {
        return 1 as i32;
    }
    if *options_name(o) as i32 == '@' as i32 && hooks_is_event(options_name(o)) != 0 {
        return 1 as i32;
    }
    if (*oe)
        .flags
        .contains(OptionFlags::ARRAY)
    {
        oo = options_create(None);
        defaults = options_default(oo, oe);
        if !array_key.is_null() {
            item = options_array_get(o, array_key);
            default_item = options_array_get(defaults, array_key);
            if item.is_null() || default_item.is_null() {
                changed = (item != default_item) as i32;
                options_free(oo);
                return changed;
            }
        }
        let value = options_to_string(o, array_key, 0 as i32);
        let default_value = options_to_string(defaults, array_key, 0 as i32);
        changed = (value != default_value) as i32;
        options_free(oo);
        return changed;
    }
    let value = options_to_string(o, ptr::null(), 0 as i32);
    let default_value = options_default_to_string(oe);
    changed = (value != default_value) as i32;
    return changed;
}
unsafe extern "C" fn window_customize_key_is_changed(mut kt: *mut KeyTable, mut bd: *mut KeyBinding) -> i32 {
    let mut default_bd: *mut KeyBinding = ptr::null_mut();
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut default_cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut changed: i32 = 0;
    default_bd = key_bindings_get_default(kt, (*bd).key());
    if default_bd.is_null() {
        return 1 as i32;
    }
    if (*bd).repeat() != (*default_bd).repeat() {
        return 1 as i32;
    }
    if (*bd).note() != (*default_bd).note() {
        return 1 as i32;
    }
    cmd = cmd_list_print((*bd).command_list(), 0 as i32);
    default_cmd = cmd_list_print((*default_bd).command_list(), 0 as i32);
    changed = (strcmp(cmd, default_cmd) != 0 as i32) as i32;
    free(cmd as *mut ::core::ffi::c_void);
    free(default_cmd as *mut ::core::ffi::c_void);
    return changed;
}
unsafe extern "C" fn window_customize_build_array(
    mut data: *mut window_customize_modedata,
    mut top: *mut mode_tree_item,
    mut scope: window_customize_scope,
    mut o: *mut OptionEntry,
    mut ft: *mut format_tree,
) -> u32 {
    let mut oe: *const OptionDef = options_table_entry(o);
    let mut oo: *mut OptionStore = options_owner(o);
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut ai: *mut OptionArrayItem = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tag: u64 = 0;
    let mut array_key: *const ::core::ffi::c_char = ptr::null();
    let mut count: u32 = 0 as u32;
    ai = options_array_first(o);
    while !ai.is_null() {
        array_key = options_array_item_key(ai);
        if (*data).hide_default != 0 && window_customize_option_is_changed(o, array_key) == 0 {
            ai = options_array_next(ai);
        } else {
            xasprintf(
                &raw mut name,
                b"%s[%s]\0".as_ptr() as *const ::core::ffi::c_char,
                options_name(o),
                array_key,
            );
            format_add(ft, b"option_name\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.c_str(name)
            });
            let value = options_to_string(o, array_key, 0 as i32);
            format_add(ft, b"option_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(value.as_bytes())
            });
            item = window_customize_add_item(data);
            (*item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
            if !oe.is_null()
                && (*oe)
                    .flags
                    .contains(OptionFlags::HOOK)
            {
                (*item).option_type = window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS;
            }
            (*item).scope = scope;
            (*item).oo = oo;
            (*item).name = xstrdup(options_name(o));
            (*item).array_key = xstrdup(array_key);
            text = format_expand(ft, (*data).format);
            tag = window_customize_get_tag(o, ai, oe);
            mode_tree_add((*data).data, top, TreeItem::Customize(item), tag, name, text, -1 as i32);
            free(text as *mut ::core::ffi::c_void);
            free(name as *mut ::core::ffi::c_void);
            count = count + 1;
            ai = options_array_next(ai);
        }
    }
    return count;
}
unsafe extern "C" fn window_customize_build_option(
    mut data: *mut window_customize_modedata,
    mut top: *mut mode_tree_item,
    mut scope: window_customize_scope,
    mut o: *mut OptionEntry,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    target: &cmd_find_state,
    mut r#type: window_customize_option_type,
) -> u32 {
    let mut oe: *const OptionDef = options_table_entry(o);
    let mut oo: *mut OptionStore = options_owner(o);
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut global: i32 = 0 as i32;
    let mut array: i32 = 0 as i32;
    let mut is_hook: i32 = 0 as i32;
    let mut is_monitor: i32 = 0 as i32;
    let mut is_user_hook: i32 = 0 as i32;
    let mut is_any_hook: i32 = 0;
    let mut tag: u64 = 0;
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)
    {
        is_hook = 1 as i32;
    }
    if !options_get_monitor_data(o).is_null() {
        is_monitor = 1 as i32;
    }
    if *name as i32 == '@' as i32 && hooks_is_event(name) != 0 {
        is_user_hook = 1 as i32;
    }
    is_any_hook = (is_hook != 0 || is_monitor != 0 || is_user_hook != 0) as i32;
    match r#type {
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS => {
            if is_any_hook != 0 {
                return 0 as u32;
            }
        }
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS => {
            if is_any_hook == 0 {
                return 0 as u32;
            }
        }
        _ => {}
    }
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::ARRAY)
    {
        array = 1 as i32;
    }
    if scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_SERVER.0
        || scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION.0
        || scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW.0
    {
        global = 1 as i32;
    }
    if (*data).hide_global != 0 && global != 0 {
        return 0 as u32;
    }
    if (*data).hide_default != 0 && window_customize_option_is_changed(o, ptr::null()) == 0 {
        return 0 as u32;
    }
    format_add(ft, b"option_name\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(name));
    format_add(ft, b"option_is_global\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{global}")
    });
    format_add(ft, b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{array}")
    });
    format_add(ft, b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{is_hook}")
    });
    format_add(ft, b"option_is_monitor\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{is_monitor}")
    });
    text = window_customize_scope_text(scope, target);
    format_add(ft, b"option_scope\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(text));
    free(text as *mut ::core::ffi::c_void);
    if !oe.is_null()
        && let Some(unit) = (*oe).unit
    {
        format_add(ft, b"option_unit\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.c_str(unit.as_ptr())
        });
    } else {
        format_add(ft, b"option_unit\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b""));
    }
    if is_monitor != 0 {
        value = hooks_monitor_to_string(o);
        if !value.is_null() {
            format_add(ft, b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.c_str(value)
            });
            free(value as *mut ::core::ffi::c_void);
        } else {
            format_add(ft, b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"")
            });
        }
    } else {
        format_add(ft, b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b""));
    }
    if array == 0 {
        let option_value = options_to_string(o, ptr::null(), 0 as i32);
        format_add(ft, b"option_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(option_value.as_bytes())
        });
    }
    if !filter.is_null() {
        expanded = format_expand(ft, filter);
        if format_true(expanded) == 0 {
            free(expanded as *mut ::core::ffi::c_void);
            return 0 as u32;
        }
        free(expanded as *mut ::core::ffi::c_void);
    }
    item = window_customize_add_item(data);
    (*item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
    (*item).option_type = r#type;
    (*item).oo = oo;
    (*item).scope = scope;
    (*item).name = xstrdup(name);
    if array != 0 {
        text = ptr::null_mut();
    } else {
        text = format_expand(ft, (*data).format);
    }
    tag = window_customize_get_tag(o, ptr::null_mut(), oe);
    top = mode_tree_add((*data).data, top, TreeItem::Customize(item), tag, name, text, 0 as i32)
        as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    if array == 0 {
        return 1 as u32;
    }
    return 1 + window_customize_build_array(data, top, scope, o, ft);
}
unsafe extern "C" fn window_customize_find_user_options(
    mut oo: *mut OptionStore,
    mut list: *mut *mut *const ::core::ffi::c_char,
    mut size: *mut u32,
) {
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut i: u32 = 0;
    o = options_first(oo);
    while !o.is_null() {
        name = options_name(o);
        if *name as i32 != '@' as i32 {
            o = options_next(o);
        } else {
            i = 0 as u32;
            let option_names = *list;
            while i < *size {
                if strcmp(*option_names.offset(i as isize), name) == 0 as i32 {
                    break;
                }
                i = i + 1;
            }
            if i != *size {
                o = options_next(o);
            } else {
                *list = xreallocarray(
                    *list as *mut ::core::ffi::c_void,
                    (*size + 1) as usize,
                    size_of::<*const ::core::ffi::c_char>(),
                ) as *mut *const ::core::ffi::c_char;
                let c2rust_fresh1 = *size;
                *size = (*size) + 1;
                *(*list).offset(c2rust_fresh1 as isize) = name;
                o = options_next(o);
            }
        }
    }
}
unsafe extern "C" fn window_customize_build_options(
    mut data: *mut window_customize_modedata,
    mut title: *const ::core::ffi::c_char,
    mut tag: u64,
    mut scope0: window_customize_scope,
    mut oo0: *mut OptionStore,
    mut scope1: window_customize_scope,
    mut oo1: *mut OptionStore,
    mut scope2: window_customize_scope,
    mut oo2: *mut OptionStore,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    target: &cmd_find_state,
    mut r#type: window_customize_option_type,
) {
    let mut top: *mut mode_tree_item = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut r#loop: *mut OptionEntry = ptr::null_mut();
    let mut list: *mut *const ::core::ffi::c_char = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut size: u32 = 0 as u32;
    let mut i: u32 = 0;
    let mut count: u32 = 0 as u32;
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    top = mode_tree_add((*data).data, ptr::null_mut(), TreeItem::None, tag, title, ptr::null(), 0 as i32)
        as *mut mode_tree_item;
    mode_tree_no_tag(top);
    window_customize_find_user_options(oo0, &raw mut list, &raw mut size);
    if !oo1.is_null() {
        window_customize_find_user_options(oo1, &raw mut list, &raw mut size);
    }
    if !oo2.is_null() {
        window_customize_find_user_options(oo2, &raw mut list, &raw mut size);
    }
    i = 0 as u32;
    while i < size {
        o = ptr::null_mut();
        if !oo2.is_null() {
            o = options_get(oo2, *list.offset(i as isize));
        }
        if o.is_null() && !oo1.is_null() {
            o = options_get(oo1, *list.offset(i as isize));
        }
        if o.is_null() {
            o = options_get(oo0, *list.offset(i as isize));
        }
        if ptr::addr_eq(options_owner(o), oo2) {
            scope = scope2;
        } else if ptr::addr_eq(options_owner(o), oo1) {
            scope = scope1;
        } else {
            scope = scope0;
        }
        count += window_customize_build_option(data, top, scope, o, ft, filter, target, r#type);
        i = i + 1;
    }
    free(list as *mut ::core::ffi::c_void);
    r#loop = options_first(oo0);
    while !r#loop.is_null() {
        name = options_name(r#loop);
        if *name as i32 == '@' as i32 {
            r#loop = options_next(r#loop);
        } else {
            if !oo2.is_null() {
                o = options_get(oo2, name);
            } else if !oo1.is_null() {
                o = options_get(oo1, name);
            } else {
                o = r#loop;
            }
            if ptr::addr_eq(options_owner(o), oo2) {
                scope = scope2;
            } else if ptr::addr_eq(options_owner(o), oo1) {
                scope = scope1;
            } else {
                scope = scope0;
            }
            count = count + window_customize_build_option(data, top, scope, o, ft, filter, target, r#type);
            r#loop = options_next(r#loop);
        }
    }
    if (*data).hide_default != 0 && count == 0 as u32 {
        mode_tree_remove((*data).data, top);
    }
}
unsafe extern "C" fn window_customize_key_tag(mut ptr: *const ::core::ffi::c_void, mut r#type: u32) -> u64 {
    return ptr.expose_provenance() as usize as u64 | r#type as u64;
}
unsafe extern "C" fn window_customize_build_keys(
    mut data: *mut window_customize_modedata,
    mut kt: *mut KeyTable,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    target: &cmd_find_state,
) {
    let mut top: *mut mode_tree_item = ptr::null_mut();
    let mut child: *mut mode_tree_item = ptr::null_mut();
    let mut mti: *mut mode_tree_item = ptr::null_mut();
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: *const ::core::ffi::c_char = ptr::null();
    let mut count: u32 = 0 as u32;
    xasprintf(
        &raw mut title,
        b"Key Table - %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*kt)
            .name()
            .as_ptr(),
    );
    top = mode_tree_add(
        (*data).data,
        ptr::null_mut(),
        TreeItem::None,
        window_customize_key_tag(kt as *const ::core::ffi::c_void, 0 as u32),
        title,
        ptr::null(),
        0 as i32,
    ) as *mut mode_tree_item;
    mode_tree_no_tag(top);
    free(title as *mut ::core::ffi::c_void);
    let pane = &*(*data).wp;
    ft = format_create_from_state(
        pane.model
            .expect("customize mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        target,
    );
    format_add(ft, b"is_option\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    format_add(ft, b"is_key\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"1"));
    format_add(ft, b"is_environment\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    bd = key_bindings_first(kt);
    while !bd.is_null() {
        if (*data).hide_default != 0 && window_customize_key_is_changed(kt, bd) == 0 {
            bd = key_bindings_next(kt, bd);
        } else {
            format_add(ft, b"key\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.c_str(key_to_cstring((*bd).key(), false).as_ptr())
            });
            if let Some(note) = (*bd).note() {
                format_add(ft, b"key_note\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(note.to_bytes())
                });
            }
            if !filter.is_null() {
                expanded = format_expand(ft, filter);
                if format_true(expanded) == 0 {
                    free(expanded as *mut ::core::ffi::c_void);
                    bd = key_bindings_next(kt, bd);
                    continue;
                } else {
                    free(expanded as *mut ::core::ffi::c_void);
                }
            }
            item = window_customize_add_item(data);
            (*item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY;
            (*item).scope = window_customize_scope::WINDOW_CUSTOMIZE_KEY;
            (*item).table = xstrdup(
                (*kt)
                    .name()
                    .as_ptr(),
            );
            (*item).key = (*bd).key();
            (*item).name = xstrdup(key_to_cstring((*item).key, false).as_ptr());
            expanded = format_expand(ft, (*data).format);
            child = mode_tree_add(
                (*data).data,
                top,
                TreeItem::Customize(item),
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 0 as u32),
                expanded,
                ptr::null(),
                0 as i32,
            ) as *mut mode_tree_item;
            free(expanded as *mut ::core::ffi::c_void);
            tmp = cmd_list_print((*bd).command_list(), 0 as i32);
            xasprintf(
                &raw mut text,
                b"#[fg=themelightgrey]#[ignore]%s\0".as_ptr() as *const ::core::ffi::c_char,
                tmp,
            );
            free(tmp as *mut ::core::ffi::c_void);
            mti = mode_tree_add(
                (*data).data,
                child,
                TreeItem::Customize(item),
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 1 as u32),
                b"Command\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as i32,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            if let Some(note) = (*bd).note() {
                xasprintf(
                    &raw mut text,
                    b"#[fg=themelightgrey]#[ignore]%s\0".as_ptr() as *const ::core::ffi::c_char,
                    note.as_ptr(),
                );
            } else {
                text = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            }
            mti = mode_tree_add(
                (*data).data,
                child,
                TreeItem::Customize(item),
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 2 as u32),
                b"Note\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as i32,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            if (*bd).repeat() {
                flag = b"on\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                flag = b"off\0".as_ptr() as *const ::core::ffi::c_char;
            }
            xasprintf(
                &raw mut text,
                b"#[fg=themelightgrey]#[ignore]%s\0".as_ptr() as *const ::core::ffi::c_char,
                flag,
            );
            mti = mode_tree_add(
                (*data).data,
                child,
                TreeItem::Customize(item),
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 3 as u32),
                b"Repeat\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as i32,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            count = count + 1;
            bd = key_bindings_next(kt, bd);
        }
    }
    format_free(ft);
    if (*data).hide_default != 0 && count == 0 as u32 {
        mode_tree_remove((*data).data, top);
    }
}
unsafe extern "C" fn window_customize_build_environment(
    mut data: *mut window_customize_modedata,
    mut title: *const ::core::ffi::c_char,
    mut tag: u64,
    mut scope: window_customize_scope,
    mut env: *mut Environment,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    target: &cmd_find_state,
) {
    let mut top: *mut mode_tree_item = ptr::null_mut();
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut item_tag: u64 = 0;
    let mut global: i32 = 0;
    if (*data).hide_default != 0 {
        return;
    }
    top = mode_tree_add((*data).data, ptr::null_mut(), TreeItem::None, tag, title, ptr::null(), 0 as i32)
        as *mut mode_tree_item;
    mode_tree_no_tag(top);
    global = (scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0) as i32;
    format_add(ft, b"is_option\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    format_add(ft, b"is_key\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    format_add(ft, b"is_environment\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"1"));
    format_add(ft, b"environment_is_global\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{global}")
    });
    text = window_customize_scope_text(scope, target);
    format_add(ft, b"environment_scope\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(text));
    free(text as *mut ::core::ffi::c_void);
    for envent in environment::entries(env) {
        format_add(ft, b"environment_name\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(
                envent
                    .name()
                    .to_bytes(),
            )
        });
        format_add(ft, b"environment_hidden\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", envent.is_hidden() as i32)
        });
        format_add(ft, b"environment_removed\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", matches!(envent.value(), EnvironmentValue::Cleared) as i32)
        });
        value = match envent.value() {
            EnvironmentValue::Cleared => xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
            EnvironmentValue::Value(value) => xstrdup(value.as_ptr()),
        };
        format_add(ft, b"environment_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.c_str(value)
        });
        if !filter.is_null() {
            expanded = format_expand(ft, filter);
            if format_true(expanded) == 0 {
                free(expanded as *mut ::core::ffi::c_void);
                free(value as *mut ::core::ffi::c_void);
                continue;
            } else {
                free(expanded as *mut ::core::ffi::c_void);
            }
        }
        item = window_customize_add_item(data);
        (*item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
        (*item).scope = scope;
        (*item).environ = env;
        (*item).environ_hidden = envent.is_hidden();
        (*item).name = xstrdup(
            envent
                .name()
                .as_ptr(),
        );
        if matches!(envent.value(), EnvironmentValue::Cleared) {
            xasprintf(
                &raw mut name,
                b"-%s\0".as_ptr() as *const ::core::ffi::c_char,
                envent
                    .name()
                    .as_ptr(),
            );
            text = ptr::null_mut();
        } else {
            name = xstrdup(
                envent
                    .name()
                    .as_ptr(),
            );
            text = format_expand(ft, (*data).format);
        }
        item_tag = ((2 as u64) << 62 as i32
            | envent
                .name()
                .as_ptr()
                .expose_provenance() as usize as u64 as u64) as u64;
        mode_tree_add((*data).data, top, TreeItem::Customize(item), item_tag, name, text, 0 as i32);
        free(name as *mut ::core::ffi::c_void);
        free(text as *mut ::core::ffi::c_void);
        free(value as *mut ::core::ffi::c_void);
    }
}
unsafe fn window_customize_build(
    data: *mut window_customize_modedata,
    _sort_crit: *mut sort_criteria,
    _tag: *mut u64,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut target = cmd_find_state::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut i: u32 = 0;
    let mut kt: *mut KeyTable = ptr::null_mut();
    i = 0 as u32;
    while i < (*data).item_size {
        window_customize_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i = i + 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ptr::null_mut();
    (*data).item_size = 0 as u32;
    // SAFETY: the mode data owns its state; nothing else reaches it here.
    let mode_target = &(*data).fs;
    if cmd_find_valid_state(mode_target) != 0 {
        cmd_find_copy_state(&mut target, mode_target);
    } else {
        cmd_find_from_pane(&mut target, (*data).wp, FindFlags::empty());
    }
    // SAFETY: the target was just resolved, so its objects are alive while
    // the tree is built from them.
    let (session, window, pane) = (&*target.session(), &*target.window(), &*target.pane());
    let mode_pane = &*(*data).wp;
    let core = mode_pane
        .model
        .expect("customize mode pane has no core owner");
    ft = format_create_from_state(core, ptr::null_mut(), ptr::null_mut(), &target);
    format_add(ft, b"is_option\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"1"));
    format_add(ft, b"is_key\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    format_add(ft, b"is_environment\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    window_customize_build_options(
        data,
        b"Server Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_SERVER << 1 as i32) as u64 | 1 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER,
        global_options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ptr::null_mut(),
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ptr::null_mut(),
        ft,
        filter,
        &target,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_SESSION << 1 as i32) as u64 | 1 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
        global_s_options,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
        session.options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ptr::null_mut(),
        ft,
        filter,
        &target,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (OPTIONS_TABLE_WINDOW << 1 as i32) as u64 | 1 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
        global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW,
        window.options,
        window_customize_scope::WINDOW_CUSTOMIZE_PANE,
        pane.options,
        ft,
        filter,
        &target,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Hooks\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32
            | (1 as u64) << 8 as i32
            | (OPTIONS_TABLE_SESSION << 1 as i32) as u64
            | 1 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
        global_s_options,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
        session.options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ptr::null_mut(),
        ft,
        filter,
        &target,
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Hooks\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (1 as u64) << 8 as i32 | (OPTIONS_TABLE_WINDOW << 1 as i32) as u64 | 1 as u64)
            as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
        global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW,
        window.options,
        window_customize_scope::WINDOW_CUSTOMIZE_PANE,
        pane.options,
        ft,
        filter,
        &target,
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_environment(
        data,
        b"Global Environment\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (2 as u64) << 8 as i32 | 1 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
        global_environ,
        ft,
        filter,
        &target,
    );
    window_customize_build_environment(
        data,
        b"Session Environment\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as u64) << 62 as i32 | (2 as u64) << 8 as i32 | 3 as u64) as u64,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
        {
            let session = &mut *target.session();
            session
                .environ
                .as_mut() as *mut Environment
        },
        ft,
        filter,
        &target,
    );
    format_free(ft);
    ft = format_create_from_state(core, ptr::null_mut(), ptr::null_mut(), &target);
    format_add(ft, b"is_environment\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"0"));
    kt = key_bindings_first_table();
    while !kt.is_null() {
        if !key_bindings_first(kt).is_null() {
            window_customize_build_keys(data, kt, ft, filter, &target);
        }
        kt = key_bindings_next_table(kt);
    }
    format_free(ft);
}
unsafe extern "C" fn window_customize_draw_key(
    _data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = (*ctx).screen;
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut kt: *mut KeyTable = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut default_bd: *mut KeyBinding = ptr::null_mut();
    let mut note: *const ::core::ffi::c_char = ptr::null();
    let mut period: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut default_cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    note = (*bd)
        .note()
        .map_or(ptr::null(), |note| note.as_ptr());
    if note.is_null() {
        note = b"There is no note for this key.\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *note as i32 != '\0' as i32 && *note.offset((strlen(note) - 1) as isize) as i32 != '.' as i32 {
        period = b".\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
        out.c_str(note);
        out.c_str(period);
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
        out.bytes(
            (*kt)
                .name()
                .to_bytes(),
        );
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
            out.bytes(if (*bd).repeat() {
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
    cmd = cmd_list_print((*bd).command_list(), 0 as i32);
    if window_customize_write_value(
        ctx,
        cx,
        sx,
        sy - ((*s).cursor_y - cy),
        0 as i32,
        b"Command: \0".as_ptr() as *const ::core::ffi::c_char,
        |out| out.c_str(cmd),
    ) == 0
    {
        free(cmd as *mut ::core::ffi::c_void);
        return;
    }
    default_bd = key_bindings_get_default(kt, (*bd).key());
    if !default_bd.is_null() {
        default_cmd = cmd_list_print((*default_bd).command_list(), 0 as i32);
        if strcmp(cmd, default_cmd) != 0 as i32
            && window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"The default is: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.c_str(default_cmd),
            ) == 0
        {
            free(default_cmd as *mut ::core::ffi::c_void);
            free(cmd as *mut ::core::ffi::c_void);
            return;
        }
        free(default_cmd as *mut ::core::ffi::c_void);
    }
    free(cmd as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_draw_option(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = (*ctx).screen;
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut parent: *mut OptionEntry = ptr::null_mut();
    let mut global_tree: *mut OptionStore = ptr::null_mut();
    let mut window_tree: *mut OptionStore = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    let mut gc: Cell = Cell::default();
    let mut text: *const ::core::ffi::c_char = ptr::null();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut array_key: *const ::core::ffi::c_char = ptr::null();
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut unit: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let value: CString;
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut monitor: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut label: [::core::ffi::c_char; 64] = [0; 64];
    // The default is dropped once it matches the value, which is how C spelled
    // "there is no separate default to show" with a NULL.
    let mut default_value: Option<CString> = None;
    let mut choices: [::core::ffi::c_char; 256] = mem::transmute::<
        [u8; 256],
        [::core::ffi::c_char; 256],
    >(
        *b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    );
    let mut target = cmd_find_state::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut is_hook: i32 = 0;
    let mut is_monitor: i32 = 0;
    let mut is_user_hook: i32 = 0;
    let mut is_any_hook: i32 = 0;
    if window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    name = (*item).name;
    array_key = (*item).array_key;
    o = options_get((*item).oo, name);
    if o.is_null() {
        return;
    }
    oe = options_table_entry(o);
    is_hook = (!oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)) as i32;
    is_monitor = !options_get_monitor_data(o).is_null() as i32;
    is_user_hook = (*name as i32 == '@' as i32 && hooks_is_event(name) != 0) as i32;
    is_any_hook = (is_hook != 0 || is_monitor != 0 || is_user_hook != 0) as i32;
    if !oe.is_null()
        && let Some(option_unit) = (*oe).unit
    {
        space = b" \0".as_ptr() as *const ::core::ffi::c_char;
        unit = option_unit.as_ptr();
    }
    let pane = &*(*data).wp;
    ft = format_create_from_state(
        pane.model
            .expect("customize mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        &target,
    );
    if oe.is_null() {
        if is_monitor != 0 {
            text = b"This hook runs when a monitor changes.\0".as_ptr() as *const ::core::ffi::c_char;
        } else if is_user_hook != 0 {
            text = b"This hook doesn't have a description.\0".as_ptr() as *const ::core::ffi::c_char;
        } else {
            text = b"This option doesn't have a description.\0".as_ptr() as *const ::core::ffi::c_char;
        }
    } else {
        text = (*oe)
            .text
            .as_ptr();
    }
    '_out: {
        if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| out.c_str(text)) != 0
        {
            screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
            if (*s).cursor_y < cy + sy - 1 {
                if is_monitor != 0 {
                    if screen_write_text(
                        ctx,
                        cx,
                        sx,
                        sy - ((*s).cursor_y - cy),
                        0 as i32,
                        &raw const grid_default_cell,
                        |out| out.bytes(b"This is a monitor hook."),
                    ) == 0
                    {
                        break '_out;
                    }
                } else {
                    if oe.is_null() {
                        text = b"user\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe)
                        .scope
                        .contains(OptionScope::WINDOW.union(OptionScope::PANE))
                    {
                        text = b"window and pane\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe)
                        .scope
                        .contains(OptionScope::WINDOW)
                    {
                        text = b"window\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe)
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        text = b"session\0".as_ptr() as *const ::core::ffi::c_char;
                    } else {
                        text = b"server\0".as_ptr() as *const ::core::ffi::c_char;
                    }
                    if is_user_hook != 0 {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            0 as i32,
                            &raw const grid_default_cell,
                            |out| out.bytes(b"This is a user hook."),
                        ) == 0
                        {
                            break '_out;
                        }
                    } else if is_hook != 0 {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            0 as i32,
                            &raw const grid_default_cell,
                            |out| {
                                out.bytes(b"This is a ");
                                out.c_str(text);
                                out.bytes(b" hook.");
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
                        |out| {
                            out.bytes(b"This is a ");
                            out.c_str(text);
                            out.bytes(b" option.");
                        },
                    ) == 0
                    {
                        break '_out;
                    }
                }
                monitor = hooks_monitor_to_string(o);
                if !monitor.is_null() {
                    if window_customize_write_value(
                        ctx,
                        cx,
                        sx,
                        sy - ((*s).cursor_y - cy),
                        0 as i32,
                        b"Monitor: \0".as_ptr() as *const ::core::ffi::c_char,
                        |out| out.c_str(monitor),
                    ) == 0
                    {
                        free(monitor as *mut ::core::ffi::c_void);
                        break '_out;
                    } else {
                        free(monitor as *mut ::core::ffi::c_void);
                    }
                }
                if !oe.is_null()
                    && (*oe)
                        .flags
                        .contains(OptionFlags::ARRAY)
                {
                    if is_hook != 0 {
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
                            } else if window_customize_write_hook_fire(ctx, cx, sx, sy - ((*s).cursor_y - cy), o)
                                == 0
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
                if (*s).cursor_y < cy + sy - 1 {
                    value = options_to_string(o, array_key, 0 as i32);
                    if !oe.is_null() && array_key.is_null() {
                        let default = options_default_to_string(oe);
                        if default != value {
                            default_value = Some(default);
                        }
                    }
                    if is_any_hook != 0 {
                        if window_customize_write_value(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            0 as i32,
                            b"Hook command: \0".as_ptr() as *const ::core::ffi::c_char,
                            |out| window_customize_value_with_unit(out, value.as_ptr(), space, unit),
                        ) == 0
                        {
                            break '_out;
                        } else if window_customize_write_hook_fire(ctx, cx, sx, sy - ((*s).cursor_y - cy), o)
                            == 0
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
                        |out| window_customize_value_with_unit(out, value.as_ptr(), space, unit),
                    ) == 0
                    {
                        break '_out;
                    }
                    if oe.is_null() || (*oe).kind == OptionKind::String {
                        expanded = format_expand(ft, value.as_ptr());
                        if strcmp(expanded, value.as_ptr()) != 0 as i32 {
                            if window_customize_write_value(
                                ctx,
                                cx,
                                sx,
                                sy - ((*s).cursor_y - cy),
                                0 as i32,
                                b"This expands to: \0".as_ptr() as *const ::core::ffi::c_char,
                                |out| out.c_str(expanded),
                            ) == 0
                            {
                                free(expanded as *mut ::core::ffi::c_void);
                                break '_out;
                            }
                        }
                        free(expanded as *mut ::core::ffi::c_void);
                    }
                    if !oe.is_null() && (*oe).kind == OptionKind::Choice {
                        for choice in (*oe).choices {
                            strlcat(
                                &raw mut choices as *mut ::core::ffi::c_char,
                                choice.as_ptr(),
                                size_of::<[::core::ffi::c_char; 256]>(),
                            );
                            strlcat(
                                &raw mut choices as *mut ::core::ffi::c_char,
                                b", \0".as_ptr() as *const ::core::ffi::c_char,
                                size_of::<[::core::ffi::c_char; 256]>(),
                            );
                        }
                        choices[strlen(&raw mut choices as *mut ::core::ffi::c_char) - 2] =
                            '\0' as ::core::ffi::c_char;
                        if window_customize_write_value(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            0 as i32,
                            b"Available values are: \0".as_ptr() as *const ::core::ffi::c_char,
                            |out| out.c_str(&raw const choices as *const ::core::ffi::c_char),
                        ) == 0
                        {
                            break '_out;
                        }
                    }
                    if !oe.is_null() && (*oe).kind == OptionKind::Colour {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            1 as i32,
                            &raw const grid_default_cell,
                            |out| out.bytes(b"This is a colour option: "),
                        ) == 0
                        {
                            break '_out;
                        } else {
                            memcpy(
                                &raw mut gc as *mut ::core::ffi::c_void,
                                &raw const grid_default_cell as *const ::core::ffi::c_void,
                                size_of::<Cell>(),
                            );
                            gc.foreground = Colour::try_from(options_get_number((*item).oo, name) as i32)
                                .expect("colour options hold encoded colours");
                            if screen_write_text(
                                ctx,
                                cx,
                                sx,
                                sy - ((*s).cursor_y - cy),
                                0 as i32,
                                &raw mut gc,
                                |out| out.bytes(b"EXAMPLE"),
                            ) == 0
                            {
                                break '_out;
                            }
                        }
                    }
                    if !oe.is_null()
                        && (*oe)
                            .flags
                            .contains(OptionFlags::COLOUR)
                    {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            1 as i32,
                            &raw const grid_default_cell,
                            |out| out.bytes(b"This is a colour option: "),
                        ) == 0
                        {
                            break '_out;
                        } else {
                            style_apply(&raw mut gc, (*item).oo, name, ft);
                            if screen_write_text(
                                ctx,
                                cx,
                                sx,
                                sy - ((*s).cursor_y - cy),
                                0 as i32,
                                &raw mut gc,
                                |out| out.bytes(b"EXAMPLE"),
                            ) == 0
                            {
                                break '_out;
                            }
                        }
                    }
                    if !oe.is_null()
                        && (*oe)
                            .flags
                            .contains(OptionFlags::STYLE)
                    {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy - ((*s).cursor_y - cy),
                            1 as i32,
                            &raw const grid_default_cell,
                            |out| out.bytes(b"This is a style option: "),
                        ) == 0
                        {
                            break '_out;
                        } else {
                            style_apply(&raw mut gc, (*item).oo, name, ft);
                            if screen_write_text(
                                ctx,
                                cx,
                                sx,
                                sy - ((*s).cursor_y - cy),
                                0 as i32,
                                &raw mut gc,
                                |out| out.bytes(b"EXAMPLE"),
                            ) == 0
                            {
                                break '_out;
                            }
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
                            |out| window_customize_value_with_unit(out, default_value.as_ptr(), space, unit),
                        ) == 0
                        {
                            break '_out;
                        }
                    }
                    screen_write_cursormove(ctx, Some(cx), Some((*s).cursor_y + 1), false);
                    if (*s).cursor_y <= cy + sy - 1 {
                        if !oe.is_null()
                            && (*oe)
                                .flags
                                .contains(OptionFlags::ARRAY)
                        {
                            window_tree = ptr::null_mut();
                            global_tree = ptr::null_mut();
                        } else {
                            match (*item).scope {
                                window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                                    // A pane tree always sits under its window's tree.
                                    let pane_options = &*(*item).oo;
                                    window_tree = pane_options.parent();
                                    let window_options = &*window_tree;
                                    global_tree = window_options.parent();
                                }
                                window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
                                    let item_options = &*(*item).oo;
                                    window_tree = ptr::null_mut();
                                    global_tree = item_options.parent();
                                }
                                _ => {
                                    window_tree = ptr::null_mut();
                                    global_tree = ptr::null_mut();
                                }
                            }
                        }
                        if !window_tree.is_null() && !ptr::addr_eq(options_owner(o), window_tree) {
                            parent = options_get_only(window_tree, name);
                            if !parent.is_null() {
                                let window_value = options_to_string(parent, ptr::null(), 0 as i32);
                                // SAFETY: the item was checked against the target, so its
                                // winlink is alive.
                                let winlink = &*target.winlink();
                                xsnprintf(
                                    &raw mut label as *mut ::core::ffi::c_char,
                                    size_of::<[::core::ffi::c_char; 64]>(),
                                    b"Window value (from window %u): \0".as_ptr() as *const ::core::ffi::c_char,
                                    winlink.idx,
                                );
                                if window_customize_write_value(
                                    ctx,
                                    (*s).cursor_x,
                                    sx,
                                    sy - ((*s).cursor_y - cy),
                                    0 as i32,
                                    &raw const label as *const ::core::ffi::c_char,
                                    |out| {
                                        window_customize_value_with_unit(out, window_value.as_ptr(), space, unit)
                                    },
                                ) == 0
                                {
                                    break '_out;
                                }
                            }
                        }
                        if !global_tree.is_null() && !ptr::addr_eq(options_owner(o), global_tree) {
                            parent = options_get_only(global_tree, name);
                            if !parent.is_null() {
                                let global_value = options_to_string(parent, ptr::null(), 0 as i32);
                                if window_customize_write_value(
                                    ctx,
                                    (*s).cursor_x,
                                    sx,
                                    sy - ((*s).cursor_y - cy),
                                    0 as i32,
                                    b"Global value: \0".as_ptr() as *const ::core::ffi::c_char,
                                    |out| {
                                        window_customize_value_with_unit(out, global_value.as_ptr(), space, unit)
                                    },
                                ) == 0
                                {
                                    break '_out;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    format_free(ft);
}
unsafe extern "C" fn window_customize_draw_environment(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    let mut s: *mut Screen = (*ctx).screen;
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut target = cmd_find_state::default();
    let mut text: *const ::core::ffi::c_char = ptr::null();
    if window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let Some(envent) = environment::find_entry((*item).environ, (*item).name) else {
        return;
    };
    if (*item)
        .scope
        .0
        == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0
    {
        text = b"global\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        text = b"session\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if screen_write_text(ctx, cx, sx, sy, 0 as i32, &raw const grid_default_cell, |out| {
        out.bytes(b"This is a ");
        out.c_str(text);
        out.bytes(b" environment variable.");
    }) == 0
    {
        return;
    }
    if envent.is_hidden() {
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
    match envent.value() {
        EnvironmentValue::Cleared => {
            if screen_write_text(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                &raw const grid_default_cell,
                |out| out.bytes(b"Variable is removed."),
            ) == 0
            {
                return;
            }
        }
        EnvironmentValue::Value(value) => {
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"Variable value: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.bytes(value.to_bytes()),
            ) == 0
            {
                return;
            }
        }
    }
    if (*item)
        .scope
        .0
        != window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT.0
    {
        return;
    }
    let Some(parent) = environment::find_entry(global_environ, (*item).name) else {
        return;
    };
    match parent.value() {
        EnvironmentValue::Cleared => {
            if screen_write_text(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                &raw const grid_default_cell,
                |out| out.bytes(b"Global variable is removed."),
            ) == 0
            {
                return;
            }
        }
        EnvironmentValue::Value(value) => {
            if window_customize_write_value(
                ctx,
                cx,
                sx,
                sy - ((*s).cursor_y - cy),
                0 as i32,
                b"Global value: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.bytes(value.to_bytes()),
            ) == 0
            {
                return;
            }
        }
    }
}
unsafe fn window_customize_draw(
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    mut ctx: *mut ScreenWriter,
    mut sx: u32,
    mut sy: u32,
) {
    if item.is_null() {
        return;
    }
    if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0
    {
        window_customize_draw_key(data, item, ctx, sx, sy);
    } else if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
    {
        window_customize_draw_environment(data, item, ctx, sx, sy);
    } else {
        window_customize_draw_option(data, item, ctx, sx, sy);
    };
}
unsafe fn window_customize_menu(mode: *mut CustomizeMode, mut c: *mut client, mut key: Key) {
    let data = (*mode).refcounted_data();
    let pane = &*(*data).wp;
    let wme = pane.current_mode();
    if wme.is_null() || !ptr::eq((*wme).mode, &window_customize_mode) {
        return;
    }
    if window_mode_state::<CustomizeMode>(wme) != mode {
        return;
    }
    window_mode_call(wme, |state| state.key(wme, c, ptr::null_mut(), ptr::null_mut(), key, ptr::null_mut()));
}
unsafe fn window_customize_height(_height: u32) -> u32 {
    return 12 as u32;
}
static mut window_customize_help_lines: [*const ::core::ffi::c_char; 13] = [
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
unsafe extern "C" fn window_customize_help(
    mut width: *mut u32,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 52 as u32;
    *item = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_customize_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe fn window_customize_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let wp = (*wme).wp;
    let data = xcalloc(1, size_of::<window_customize_modedata>()) as *mut window_customize_modedata;
    let mut s: *mut Screen = ptr::null_mut();
    let mut mode = Box::new(CustomizeMode {
        data: ptr::NonNull::new_unchecked(data),
    });
    let modedata = &raw mut *mode as *mut dyn TreeMode;
    (*wme).state = Some(mode);
    (*data).wp = wp;
    (*data).references = 1 as i32;
    memcpy(
        &raw mut (*data).fs as *mut ::core::ffi::c_void,
        fs as *const ::core::ffi::c_void,
        size_of::<cmd_find_state>(),
    );
    if args.is_null() || args_has(args, 'F' as u8) == 0 {
        (*data).format = xstrdup(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u8));
    }
    if args_has(args, 'y' as u8) != 0 {
        (*data).prompt_flags = PROMPT_ACCEPT;
    }
    (*data).data = mode_tree_start(
        wp,
        args,
        modedata,
        &raw const window_customize_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (
        (*wme)
            .state
            .take()
            .expect("initialized customize state"),
        s,
    )
}
unsafe extern "C" fn window_customize_destroy(mut data: *mut window_customize_modedata) {
    let mut i: u32 = 0;
    (*data).references -= 1;
    if (*data).references != 0 as i32 {
        return;
    }
    i = 0 as u32;
    while i < (*data).item_size {
        window_customize_free_item(
            *(*data)
                .item_list
                .offset(i as isize),
        );
        i = i + 1;
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe_tree_callbacks! { CustomizeMode {
    safe fn has_preview(&self) -> bool {
        true
    }

    fn build(&mut self, sort: *mut sort_criteria, tag: *mut u64, filter: *const i8) {
        window_customize_build(self.refcounted_data(), sort, tag, filter);
    }

    fn draw(&mut self, item: TreeItem, writer: *mut ScreenWriter, width: u32, height: u32) {
        window_customize_draw(self.refcounted_data(), item.customize(), writer, width, height);
    }

    fn menu(&mut self, client: *mut client, key: Key) {
        window_customize_menu(self, client, key);
    }

    fn height(&mut self, screen_height: u32) -> Option<u32> {
        Some(window_customize_height(screen_height))
    }

    fn help(&mut self, width: *mut u32, item: *mut *const i8) -> Option<*mut *const i8> {
        Some(window_customize_help(width, item))
    }
} }
impl WindowMode for CustomizeMode {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, _entry: *mut window_mode_entry) {
        let data = self.refcounted_data();
        (*data).dead = 1;
        if !(*data)
            .editor
            .is_null()
        {
            spawn_cancel_editor((*data).editor);
            window_customize_finish_edit((*data).edit);
        }
        mode_tree_free((*data).data);
        window_customize_destroy(data);
    }

    unsafe fn resize(&mut self, _entry: *mut window_mode_entry, sx: u32, sy: u32) {
        mode_tree_resize((*self.refcounted_data()).data, sx, sy);
    }

    unsafe fn update(&mut self, _entry: *mut window_mode_entry) {
        window_customize_draw_waiting(self.refcounted_data());
    }

    unsafe fn key(
        &mut self,
        entry: *mut window_mode_entry,
        client: *mut client,
        _session: *mut session,
        _winlink: *mut winlink,
        key: Key,
        mouse: *mut MouseEvent,
    ) {
        window_customize_key(entry, self.refcounted_data(), client, key, mouse);
    }
}
unsafe fn window_customize_free_callback(data: *mut window_customize_modedata) {
    window_customize_destroy(data);
}
unsafe fn window_customize_free_item_callback(item: *mut window_customize_itemdata) {
    let mut data: *mut window_customize_modedata = (*item).data;
    window_customize_free_item(item);
    window_customize_destroy(data);
}
fn window_customize_mark_redraw(pane: &mut window_pane) {
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
unsafe fn window_customize_set_option_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    let mut oo: *mut OptionStore = (*item).oo;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut idx: u32 = 0;
    let mut keybuf: [::core::ffi::c_char; 32] = [0; 32];
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    o = options_get(oo, name);
    if o.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    oe = options_table_entry(o);
    let result = if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::ARRAY)
    {
        if array_key.is_null() {
            idx = 0 as u32;
            while idx < INT_MAX as u32 {
                if options_array_get_index(o, idx).is_null() {
                    break;
                }
                idx = idx + 1;
            }
            xsnprintf(
                &raw mut keybuf as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            array_key = &raw mut keybuf as *mut ::core::ffi::c_char;
        }
        options_array_set(o, CStr::from_ptr(array_key), CStr::from_ptr(s), false)
    } else {
        options_set_from_string(oo, oe, name, Some(CStr::from_ptr(s)), false)
    };
    if let Err(error) = result {
        let text = window_customize_error_text(&error);
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&text));
        return prompt_result::PROMPT_CLOSE;
    }
    if (*item)
        .option_type
        .0
        == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
        && *name as i32 == '@' as i32
    {
        hooks_add_event(name);
    }
    options_push_changes((*item).name);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
/// Why an edit was refused, as the status line shows it: first letter capitalised.
fn window_customize_error_text(error: &OptionError) -> Vec<u8> {
    let mut text = error
        .message()
        .to_bytes()
        .to_vec();
    // tmux insists on a UTF-8 locale, where C toupper() changes only ASCII bytes.
    if let Some(first) = text.first_mut() {
        first.make_ascii_uppercase();
    }
    text
}
unsafe fn window_customize_set_environment_callback(
    _c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    if s.is_null() || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    window_customize_set_environment_value(item, s);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_set_environment(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut global: i32,
) {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut env: *mut Environment = ptr::null_mut();
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    let mut target = cmd_find_state::default();
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    if item.is_null() || window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    let Some(envent) = environment::find_entry((*item).environ, (*item).name) else {
        return;
    };
    if global != 0 {
        scope = window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT;
        env = global_environ;
    } else {
        scope = (*item).scope;
        env = (*item).environ;
    }
    text = window_customize_scope_text(scope, &target);
    if *text as i32 != '\0' as i32 {
        space = b", for \0".as_ptr() as *const ::core::ffi::c_char;
    } else if scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0 {
        space = b", global\0".as_ptr() as *const ::core::ffi::c_char;
    }
    xasprintf(&raw mut prompt, b"(%s%s%s) \0".as_ptr() as *const ::core::ffi::c_char, (*item).name, space, text);
    free(text as *mut ::core::ffi::c_void);
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
    (*new_item).scope = scope;
    (*new_item).environ = env;
    (*new_item).environ_hidden = envent.is_hidden();
    (*new_item).name = xstrdup((*item).name);
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        prompt,
        match envent.value() {
            EnvironmentValue::Cleared => b"\0".as_ptr() as *const ::core::ffi::c_char,
            EnvironmentValue::Value(value) => value.as_ptr(),
        },
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Box::new(move |c, s, key| window_customize_set_environment_callback(c, new_item, s, key)),
        Some(Box::new(move || window_customize_free_item_callback(new_item))),
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe fn window_customize_add_option_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut what: *const ::core::ffi::c_char = ptr::null();
    let mut namelen: usize = 0;
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    namelen = strcspn(s, b" \t\0".as_ptr() as *const ::core::ffi::c_char) as usize;
    if namelen == 0 as usize || *s.offset(namelen as isize) as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"User option must be @name value")
        });
        return prompt_result::PROMPT_CLOSE;
    }
    value = s.offset(namelen as isize);
    while *value as i32 == ' ' as i32 || *value as i32 == '\t' as i32 {
        value = value.offset(1);
    }
    if *value as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"User option must be @name value")
        });
        return prompt_result::PROMPT_CLOSE;
    }
    copy = xstrndup(s, namelen);
    let matched = options_match_name(CStr::from_ptr(copy));
    free(copy as *mut ::core::ffi::c_void);
    // Only a user option without an array key can be added here.
    let name = match matched {
        Ok((name, None))
            if name
                .to_bytes()
                .first()
                == Some(&b'@') =>
        {
            name
        }
        _ => {
            what = if (*item)
                .option_type
                .0
                == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
            {
                b"hook\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"option\0".as_ptr() as *const ::core::ffi::c_char
            };
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                message.bytes(b"User ");
                message.c_str(what);
                message.bytes(b" name must start with @");
            });
            return prompt_result::PROMPT_CLOSE;
        }
    };
    options_set_string_value((*item).oo, &name, false, CStr::from_ptr(value).to_bytes());
    if (*item)
        .option_type
        .0
        == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
    {
        hooks_add_event(name.as_ptr());
    }
    options_push_changes(name.as_ptr());
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_option(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut scope: window_customize_scope,
    mut oo: *mut OptionStore,
    mut r#type: window_customize_option_type,
) {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut what: *const ::core::ffi::c_char = ptr::null();
    what = if r#type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0 {
        b"hook\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b"option\0".as_ptr() as *const ::core::ffi::c_char
    };
    xasprintf(&raw mut prompt, b"New user %s: \0".as_ptr() as *const ::core::ffi::c_char, what);
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
    (*new_item).option_type = r#type;
    (*new_item).scope = scope;
    (*new_item).oo = oo;
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        prompt,
        b"@\0".as_ptr() as *const ::core::ffi::c_char,
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Box::new(move |c, s, key| window_customize_add_option_callback(c, new_item, s, key)),
        Some(Box::new(move || window_customize_free_item_callback(new_item))),
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe fn window_customize_add_environment_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if *s as i32 == '-' as i32 {
        if *s.offset(1isize) as i32 == '\0' as i32
            || !(strchr(s.offset(1 as i32 as isize), '=' as i32) as *const ::core::ffi::c_char).is_null()
        {
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                message.bytes(b"Bad environment variable: ");
                message.c_str(s);
            });
            return prompt_result::PROMPT_CLOSE;
        }
        environment::clear_value((*item).environ, s.offset(1 as i32 as isize));
    } else {
        value = strchr(s, '=' as i32) as *const ::core::ffi::c_char;
        if value.is_null() || value == s {
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                message.bytes(b"Environment variable must be NAME=value")
            });
            return prompt_result::PROMPT_CLOSE;
        }
        name = xstrdup(s);
        *name.offset(strcspn(name, b"=\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
            '\0' as ::core::ffi::c_char;
        environment::set_value((*item).environ, name, value.offset(1 as i32 as isize), false);
        free(name as *mut ::core::ffi::c_void);
    }
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_environment(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut scope: window_customize_scope,
    mut env: *mut Environment,
) {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
    (*new_item).scope = scope;
    (*new_item).environ = env;
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        b"New environment: \0".as_ptr() as *const ::core::ffi::c_char,
        b"\0".as_ptr() as *const ::core::ffi::c_char,
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Box::new(move |c, s, key| window_customize_add_environment_callback(c, new_item, s, key)),
        Some(Box::new(move || window_customize_free_item_callback(new_item))),
    );
}
unsafe extern "C" fn window_customize_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ed: *mut window_customize_editdata = arg as *mut window_customize_editdata;
    let mut item: *mut window_customize_itemdata = (*ed).item;
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut data: *mut window_customize_modedata = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).current_mode();
        if !wme.is_null() && ptr::eq((*wme).mode, &window_customize_mode) {
            data = (*window_mode_state::<CustomizeMode>(wme)).refcounted_data();
            if ptr::addr_eq((*data).editor, (*ed).editor) {
                (*data).editor = ptr::null_mut();
                (*data).edit = ptr::null_mut();
            }
        }
    }
    if buf.is_null() || len == 0 as usize || data.is_null() || (*data).dead != 0 {
        free(buf as *mut ::core::ffi::c_void);
        window_customize_finish_edit(ed);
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
        match (*ed).edit_type {
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION => {
                if window_customize_option_editable(data, item) != 0
                    && !window_customize_set_option_value(item, value)
                {
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND => {
                if window_customize_set_command_value(item, value, &raw mut cause) != 0 as i32 {
                    free(cause as *mut ::core::ffi::c_void);
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE => {
                if window_customize_set_note_value(item, value) != 0 as i32 {
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT => {
                if window_customize_check_item(data, item, None) == 0 {
                    break '_out;
                } else {
                    window_customize_set_environment_value(item, value);
                }
            }
            _ => {}
        }
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        let pane = &mut *wp;
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    free(value as *mut ::core::ffi::c_void);
    window_customize_finish_edit(ed);
}
unsafe extern "C" fn window_customize_start_edit(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut c: *mut client,
) {
    let mut ed: *mut window_customize_editdata = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut buf: *const ::core::ffi::c_char = ptr::null();
    let value: CString;
    let mut len: usize = 0;
    let mut edit_type: window_customize_edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION;
    if !(*data)
        .editor
        .is_null()
        || item.is_null()
    {
        return;
    }
    if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0
    {
        if window_customize_option_editable(data, item) == 0 {
            return;
        }
        o = options_get((*item).oo, (*item).name);
        if o.is_null() {
            return;
        }
        value = options_to_string(o, (*item).array_key, 0 as i32);
        edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION;
        // The branches below join the same owned value, so their C producers are
        // copied and released where they are read.
    } else if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0
    {
        name = mode_tree_get_current_name((*data).data);
        if window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
            return;
        }
        if strcmp(name, b"Command\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            let printed = cmd_list_print((*bd).command_list(), 0 as i32);
            value = options_copied_string(printed);
            free(printed as *mut ::core::ffi::c_void);
            edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND;
        } else if strcmp(name, b"Note\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            if let Some(note) = (*bd).note() {
                value = options_copied_string(note.as_ptr());
            } else {
                value = options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
            }
            edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE;
        } else {
            return;
        }
    } else if (*item)
        .r#type
        .0
        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
    {
        if window_customize_check_item(data, item, None) == 0 {
            return;
        }
        let Some(envent) = environment::find_entry((*item).environ, (*item).name) else {
            return;
        };
        let EnvironmentValue::Value(environ_value) = envent.value() else {
            return;
        };
        value = options_copied_string(environ_value.as_ptr());
        edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT;
    } else {
        return;
    }
    ed = xcalloc(1 as usize, size_of::<window_customize_editdata>()) as *mut window_customize_editdata;
    let pane = &*(*data).wp;
    (*ed).wp_id = pane
        .id
        .get();
    (*ed).edit_type = edit_type;
    (*ed).item = window_customize_copy_item(item);
    buf = value.as_ptr();
    len = value
        .as_bytes()
        .len() as usize;
    if len == 0 as usize {
        buf = b"\n\0".as_ptr() as *const ::core::ffi::c_char;
        len = 1 as usize;
    }
    (*ed).editor = spawn_editor(
        c,
        buf,
        len,
        Some(
            window_customize_edit_close_cb
                as unsafe extern "C" fn(*mut ::core::ffi::c_char, usize, *mut ::core::ffi::c_void) -> (),
        ),
        ed as *mut ::core::ffi::c_void,
    );
    if (*ed)
        .editor
        .is_null()
    {
        window_customize_finish_edit(ed);
    } else {
        (*data).editor = (*ed).editor;
        (*data).edit = ed as *mut window_customize_editdata;
    };
}
unsafe extern "C" fn window_customize_set_option(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut global: i32,
    mut pane: i32,
) {
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut flag: i32 = 0;
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    let mut choice: u32 = 0;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut text: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut target = cmd_find_state::default();
    if item.is_null() || window_customize_check_item(data, item, Some(&mut target)) == 0 {
        return;
    }
    o = options_get((*item).oo, name);
    if o.is_null() {
        return;
    }
    oe = options_table_entry(o);
    if !oe.is_null()
        && !(*oe)
            .scope
            .contains(OptionScope::PANE)
    {
        pane = 0 as i32;
    }
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::ARRAY)
    {
        scope = (*item).scope;
        oo = (*item).oo;
    } else {
        if global != 0 {
            match (*item).scope {
                window_customize_scope::WINDOW_CUSTOMIZE_NONE
                | window_customize_scope::WINDOW_CUSTOMIZE_KEY
                | window_customize_scope::WINDOW_CUSTOMIZE_SERVER
                | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION
                | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW
                | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
                    scope = (*item).scope;
                }
                window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
                    scope = window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION;
                }
                window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                | window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                    scope = window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW;
                }
                _ => {}
            }
        } else {
            match (*item).scope {
                window_customize_scope::WINDOW_CUSTOMIZE_NONE
                | window_customize_scope::WINDOW_CUSTOMIZE_KEY
                | window_customize_scope::WINDOW_CUSTOMIZE_SERVER
                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
                    scope = (*item).scope;
                }
                window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                | window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                    if pane != 0 {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_PANE;
                    } else {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_WINDOW;
                    }
                }
                window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => {
                    scope = window_customize_scope::WINDOW_CUSTOMIZE_SESSION;
                }
                window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => {
                    if pane != 0 {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_PANE;
                    } else {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_WINDOW;
                    }
                }
                window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
                    scope = (*item).scope;
                }
                _ => {}
            }
        }
        if scope.0
            == (*item)
                .scope
                .0
        {
            oo = (*item).oo;
        } else {
            oo = window_customize_get_tree(scope, &target);
        }
    }
    if !oe.is_null() && (*oe).kind == OptionKind::Flag {
        flag = options_get_number(oo, name) as i32;
        options_set_number(oo, name, (flag == 0) as i32 as i64);
    } else if !oe.is_null() && (*oe).kind == OptionKind::Choice {
        choice = options_get_number(oo, name) as u32;
        let choices = (*oe).choices;
        if choices
            .get((choice + 1) as usize)
            .is_none()
        {
            choice = 0 as u32;
        } else {
            choice = choice + 1;
        }
        options_set_number(oo, name, choice as i64);
    } else {
        text = window_customize_scope_text(scope, &target);
        if *text as i32 != '\0' as i32 {
            space = b", for \0".as_ptr() as *const ::core::ffi::c_char;
        } else if scope.0 != window_customize_scope::WINDOW_CUSTOMIZE_SERVER.0 {
            space = b", global\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if !oe.is_null()
            && (*oe)
                .flags
                .contains(OptionFlags::ARRAY)
        {
            if array_key.is_null() {
                xasprintf(
                    &raw mut prompt,
                    b"(%s[+]%s%s) \0".as_ptr() as *const ::core::ffi::c_char,
                    name,
                    space,
                    text,
                );
            } else {
                xasprintf(
                    &raw mut prompt,
                    b"(%s[%s]%s%s) \0".as_ptr() as *const ::core::ffi::c_char,
                    name,
                    array_key,
                    space,
                    text,
                );
            }
        } else {
            xasprintf(&raw mut prompt, b"(%s%s%s) \0".as_ptr() as *const ::core::ffi::c_char, name, space, text);
        }
        free(text as *mut ::core::ffi::c_void);
        let value = options_to_string(o, array_key, 0 as i32);
        new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
        (*new_item).data = data as *mut window_customize_modedata;
        (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
        (*new_item).option_type = (*item).option_type;
        (*new_item).scope = scope;
        (*new_item).oo = oo;
        (*new_item).name = xstrdup(name);
        if !array_key.is_null() {
            (*new_item).array_key = xstrdup(array_key);
        }
        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            value.as_ptr(),
            prompt_type::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |c, s, key| window_customize_set_option_callback(c, new_item, s, key)),
            Some(Box::new(move || window_customize_free_item_callback(new_item))),
        );
        free(prompt as *mut ::core::ffi::c_void);
    };
}
unsafe fn window_customize_set_array_key_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut array_key: *const ::core::ffi::c_char = ptr::null();
    if item.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    data = (*item).data as *mut window_customize_modedata;
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    name = (*item).name;
    array_key = (*item).array_key;
    if array_key.is_null() || window_customize_check_item(data, item, None) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    o = options_get((*item).oo, name);
    if o.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    if !options_array_get(o, s).is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    let value = options_to_string(o, array_key, 0 as i32);
    if let Err(error) = options_array_set(o, CStr::from_ptr(s), &value, false) {
        let text = window_customize_error_text(&error);
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&text));
        return prompt_result::PROMPT_CLOSE;
    } else {
        // The old key named an item of this array, so removing it cannot fail.
        let _ = options_array_unset(o, CStr::from_ptr(array_key));
        options_push_changes((*item).name);
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        let pane = &mut *(*data).wp;
        window_customize_mark_redraw(pane);
        return prompt_result::PROMPT_CLOSE;
    };
}
unsafe extern "C" fn window_customize_set_array_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    if item.is_null()
        || (*item)
            .array_key
            .is_null()
        || window_customize_check_item(data, item, None) == 0
    {
        return;
    }
    xasprintf(
        &raw mut prompt,
        b"(%s[%s]) \0".as_ptr() as *const ::core::ffi::c_char,
        (*item).name,
        (*item).array_key,
    );
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
    (*new_item).option_type = (*item).option_type;
    (*new_item).scope = (*item).scope;
    (*new_item).oo = (*item).oo;
    (*new_item).name = xstrdup((*item).name);
    (*new_item).array_key = xstrdup((*item).array_key);
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        prompt,
        (*item).array_key,
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Box::new(move |c, s, key| window_customize_set_array_key_callback(c, new_item, s, key)),
        Some(Box::new(move || window_customize_free_item_callback(new_item))),
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_unset_environment(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    if environment::find_entry((*item).environ, (*item).name).is_none() {
        return;
    }
    if item == mode_tree_get_current((*data).data).customize() {
        mode_tree_up((*data).data, 0 as i32);
    }
    environment::remove((*item).environ, (*item).name);
}
unsafe extern "C" fn window_customize_unset_option(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut o: *mut OptionEntry = ptr::null_mut();
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    o = options_get((*item).oo, (*item).name);
    if o.is_null() {
        return;
    }
    if !(*item)
        .array_key
        .is_null()
        && item == mode_tree_get_current((*data).data).customize()
    {
        mode_tree_up((*data).data, 0 as i32);
    }
    // The item was listed from this option, so its key is valid and removal cannot fail.
    let array_key = (!(*item)
        .array_key
        .is_null())
    .then(|| CStr::from_ptr((*item).array_key));
    let _ = options_remove_or_default(o, array_key);
}
unsafe extern "C" fn window_customize_reset_option(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    if item.is_null() || window_customize_check_item(data, item, None) == 0 {
        return;
    }
    if !(*item)
        .array_key
        .is_null()
    {
        return;
    }
    let mut options = (*item).oo;
    while let Some(store) = options.as_ref() {
        // Taken before the removal below writes this tree; removal never changes it.
        let parent = store.parent();
        let entry = options_get_only(options, (*item).name);
        if !entry.is_null() {
            // Removing a whole option cannot fail.
            let _ = options_remove_or_default(entry, None);
        }
        options = parent;
    }
}
unsafe fn window_customize_set_command_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    match cmd_parse_from_string(s, ptr::null_mut()) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&error));
            return prompt_result::PROMPT_CLOSE;
        }
        Ok(list) => {
            (*bd).set_command_list(std::rc::Rc::into_raw(list).cast_mut());
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            let pane = &mut *(*data).wp;
            window_customize_mark_redraw(pane);
            return prompt_result::PROMPT_CLOSE;
        }
    };
}
unsafe fn window_customize_set_note_callback(
    _c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null() || window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    (*bd).set_note(Some(::core::ffi::CStr::from_ptr(s)));
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_set_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut key: Key = (*item).key;
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    if item.is_null() || window_customize_get_key(item, ptr::null_mut(), &raw mut bd) == 0 {
        return;
    }
    s = mode_tree_get_current_name((*data).data);
    if strcmp(s, b"Repeat\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        (*bd).set_repeat(!(*bd).repeat());
    } else if strcmp(s, b"Command\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xasprintf(
            &raw mut prompt,
            b"(%s) \0".as_ptr() as *const ::core::ffi::c_char,
            key_to_cstring(key, false).as_ptr(),
        );
        value = cmd_list_print((*bd).command_list(), 0 as i32);
        new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
        (*new_item).data = data as *mut window_customize_modedata;
        (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY;
        (*new_item).scope = (*item).scope;
        (*new_item).table = xstrdup((*item).table);
        (*new_item).key = key;
        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            value,
            prompt_type::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |c, s, key| window_customize_set_command_callback(c, new_item, s, key)),
            Some(Box::new(move || window_customize_free_item_callback(new_item))),
        );
        free(prompt as *mut ::core::ffi::c_void);
        free(value as *mut ::core::ffi::c_void);
    } else if strcmp(s, b"Note\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        xasprintf(
            &raw mut prompt,
            b"(%s) \0".as_ptr() as *const ::core::ffi::c_char,
            key_to_cstring(key, false).as_ptr(),
        );
        new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
        (*new_item).data = data as *mut window_customize_modedata;
        (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY;
        (*new_item).scope = (*item).scope;
        (*new_item).table = xstrdup((*item).table);
        (*new_item).key = key;
        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            (*bd)
                .note()
                .map_or(b"\0".as_ptr() as *const ::core::ffi::c_char, |note| note.as_ptr()),
            prompt_type::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Box::new(move |c, s, key| window_customize_set_note_callback(c, new_item, s, key)),
            Some(Box::new(move || window_customize_free_item_callback(new_item))),
        );
        free(prompt as *mut ::core::ffi::c_void);
    }
}
unsafe fn window_customize_add_key_callback(
    mut c: *mut client,
    item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    _key0: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut key = Key::default();
    let mut command: *const ::core::ffi::c_char = ptr::null();
    let mut keystr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut keylen: usize = 0;
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    keylen = strcspn(s, b" \t\0".as_ptr() as *const ::core::ffi::c_char) as usize;
    if keylen == 0 as usize || *s.offset(keylen as isize) as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return prompt_result::PROMPT_CLOSE;
    }
    command = s.offset(keylen as isize);
    while *command as i32 == ' ' as i32 || *command as i32 == '\t' as i32 {
        command = command.offset(1);
    }
    if *command as i32 == '\0' as i32 {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Key binding must be key command")
        });
        return prompt_result::PROMPT_CLOSE;
    }
    keystr = xstrndup(s, keylen);
    key = parse_key(::core::ffi::CStr::from_ptr(keystr).to_bytes()).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
            message.bytes(b"Unknown key: ");
            message.c_str(keystr);
        });
        free(keystr as *mut ::core::ffi::c_void);
        return prompt_result::PROMPT_CLOSE;
    }
    free(keystr as *mut ::core::ffi::c_void);
    match cmd_parse_from_string(command, ptr::null_mut()) {
        Err(error) => {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&error));
            return prompt_result::PROMPT_CLOSE;
        }
        Ok(list) => {
            key_bindings_add((*item).table, key, ptr::null(), false, std::rc::Rc::into_raw(list).cast_mut());
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            let pane = &mut *(*data).wp;
            window_customize_mark_redraw(pane);
            return prompt_result::PROMPT_CLOSE;
        }
    };
}
unsafe extern "C" fn window_customize_add_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut table: *const ::core::ffi::c_char,
) {
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    xasprintf(&raw mut prompt, b"New key in %s: \0".as_ptr() as *const ::core::ffi::c_char, table);
    new_item = xcalloc(1 as usize, size_of::<window_customize_itemdata>()) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY;
    (*new_item).scope = window_customize_scope::WINDOW_CUSTOMIZE_KEY;
    (*new_item).table = xstrdup(table);
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        prompt,
        b"\0".as_ptr() as *const ::core::ffi::c_char,
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Box::new(move |c, s, key| window_customize_add_key_callback(c, new_item, s, key)),
        Some(Box::new(move || window_customize_free_item_callback(new_item))),
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_unset_key(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut kt: *mut KeyTable = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    if item == mode_tree_get_current((*data).data).customize() {
        mode_tree_up((*data).data, 0 as i32);
    }
    key_bindings_remove(
        (*kt)
            .name()
            .as_ptr(),
        (*bd).key(),
    );
}
unsafe extern "C" fn window_customize_reset_key(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut kt: *mut KeyTable = ptr::null_mut();
    let mut dd: *mut KeyBinding = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    dd = key_bindings_get_default(kt, (*bd).key());
    if !dd.is_null() && (*bd).command_list() == (*dd).command_list() {
        return;
    }
    if dd.is_null() && item == mode_tree_get_current((*data).data).customize() {
        mode_tree_up((*data).data, 0 as i32);
    }
    key_bindings_reset(
        (*kt)
            .name()
            .as_ptr(),
        (*bd).key(),
    );
}
unsafe fn window_customize_change_each(
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    _c: *mut client,
    _key: Key,
) {
    let mut r#type: window_customize_item_type = (*item).r#type;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        name = xstrdup((*item).name);
    }
    match (*data).change {
        window_customize_change::WINDOW_CUSTOMIZE_UNSET => {
            if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_unset_key(data, item);
            } else if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
                window_customize_unset_environment(data, item);
            } else {
                window_customize_unset_option(data, item);
            }
        }
        window_customize_change::WINDOW_CUSTOMIZE_RESET => {
            if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_reset_key(data, item);
            } else if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
                window_customize_reset_option(data, item);
            }
        }
        _ => {}
    }
    if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        options_push_changes(name);
    }
    free(name as *mut ::core::ffi::c_void);
}
unsafe fn window_customize_change_current_callback(
    _c: *mut client,
    data: *mut window_customize_modedata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut r#type: window_customize_item_type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u8 as i32) != 'y' as i32 || *s.offset(1isize) as i32 != '\0' as i32 {
        return prompt_result::PROMPT_CLOSE;
    }
    item = mode_tree_get_current((*data).data).customize();
    if item.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    r#type = (*item).r#type;
    if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        name = xstrdup((*item).name);
    }
    match (*data).change {
        window_customize_change::WINDOW_CUSTOMIZE_UNSET => {
            if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_unset_key(data, item);
            } else if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
                window_customize_unset_environment(data, item);
            } else {
                window_customize_unset_option(data, item);
            }
        }
        window_customize_change::WINDOW_CUSTOMIZE_RESET => {
            if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                window_customize_reset_key(data, item);
            } else if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
                window_customize_reset_option(data, item);
            }
        }
        _ => {}
    }
    if r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        options_push_changes(name);
    }
    free(name as *mut ::core::ffi::c_void);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn window_customize_change_tagged_callback(
    mut c: *mut client,
    data: *mut window_customize_modedata,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    if s.is_null() || *s as i32 == '\0' as i32 || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u8 as i32) != 'y' as i32 || *s.offset(1isize) as i32 != '\0' as i32 {
        return prompt_result::PROMPT_CLOSE;
    }
    mode_tree_each_tagged(
        (*data).data,
        |item, client, key| window_customize_change_each(data, item.customize(), client, key),
        c,
        Key::NONE,
        0,
    );
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    let pane = &mut *(*data).wp;
    window_customize_mark_redraw(pane);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_current(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
) -> i32 {
    let mut target = cmd_find_state::default();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut table: *const ::core::ffi::c_char = ptr::null();
    name = mode_tree_get_current_name((*data).data);
    // SAFETY: the mode data owns its state; nothing else reaches it here.
    let mode_target = &(*data).fs;
    if cmd_find_valid_state(mode_target) != 0 {
        cmd_find_copy_state(&mut target, mode_target);
    } else {
        cmd_find_from_pane(&mut target, (*data).wp, FindFlags::empty());
    }
    // SAFETY (for each object below): a group is only offered while the
    // target has the object it edits.
    if strcmp(name, b"Server Options\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SERVER,
            global_options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Session Options\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        let session = &*target.session();
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
            session.options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Window & Pane Options\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        let pane = &*target.pane();
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_PANE,
            pane.options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Session Hooks\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        let session = &*target.session();
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
            session.options,
            window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Window & Pane Hooks\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        let pane = &*target.pane();
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_PANE,
            pane.options,
            window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Global Environment\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        window_customize_add_environment(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            global_environ,
        );
        return 1 as i32;
    }
    if strcmp(name, b"Session Environment\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        window_customize_add_environment(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            (*target.session())
                .environ
                .as_mut(),
        );
        return 1 as i32;
    }
    if strncmp(name, b"Key Table - \0".as_ptr() as *const ::core::ffi::c_char, 12 as usize) == 0 as i32 {
        table = name.offset(12 as i32 as isize);
        window_customize_add_key(c, data, table);
        return 1 as i32;
    }
    return 0 as i32;
}
unsafe fn window_customize_confirm(
    client: *mut client,
    data: *mut window_customize_modedata,
    prompt: *mut ::core::ffi::c_char,
    change: window_customize_change,
    tagged: bool,
) {
    (*data).references += 1;
    (*data).change = change;
    mode_tree_set_prompt(
        (*data).data,
        client,
        prompt,
        c"".as_ptr(),
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
        Box::new(move |client, text, key| {
            if tagged {
                window_customize_change_tagged_callback(client, data, text, key)
            } else {
                window_customize_change_current_callback(client, data, text, key)
            }
        }),
        Some(Box::new(move || window_customize_free_callback(data))),
    );
    free(prompt.cast());
}
unsafe fn window_customize_key(
    mut wme: *mut window_mode_entry,
    data: *mut window_customize_modedata,
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut item: *mut window_customize_itemdata = ptr::null_mut();
    let mut new_item: *mut window_customize_itemdata = ptr::null_mut();
    let mut finished: i32 = 0;
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tagged: u32 = 0;
    item = mode_tree_get_current((*data).data).customize();
    if !(*data)
        .editor
        .is_null()
    {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = 1 as i32;
        } else {
            finished = 0 as i32;
        }
    } else {
        finished = mode_tree_key((*data).data, c, &raw mut key, m, ptr::null_mut(), ptr::null_mut());
        new_item = mode_tree_get_current((*data).data).customize();
        if item != new_item {
            item = new_item;
        }
        match u64::from(key) {
            101 => {
                window_customize_start_edit(data, item, c);
            }
            97 => {
                if !(item.is_null()
                    || (*item)
                        .r#type
                        .0
                        != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0)
                {
                    window_customize_set_array_key(c, data, item);
                }
            }
            13 | 115 => {
                if item.is_null() {
                    if window_customize_add_current(c, data) != 0 {
                        mode_tree_build((*data).data);
                    }
                } else {
                    if (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0
                    {
                        window_customize_set_key(c, data, item);
                    } else if (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(c, data, item, 0 as i32);
                    } else {
                        window_customize_set_option(c, data, item, 0 as i32, 1 as i32);
                        options_push_changes((*item).name);
                    }
                    mode_tree_build((*data).data);
                }
            }
            119 => {
                if !(item.is_null()
                    || (*item)
                        .r#type
                        .0
                        != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0)
                {
                    window_customize_set_option(c, data, item, 0 as i32, 0 as i32);
                    options_push_changes((*item).name);
                    mode_tree_build((*data).data);
                }
            }
            83 | 87 => {
                if !(item.is_null()
                    || (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0)
                {
                    if (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(c, data, item, 1 as i32);
                    } else {
                        window_customize_set_option(c, data, item, 1 as i32, 0 as i32);
                        options_push_changes((*item).name);
                    }
                    mode_tree_build((*data).data);
                }
            }
            100 => {
                if !(item.is_null()
                    || (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0
                        && !(*item)
                            .array_key
                            .is_null()
                    || (*item)
                        .r#type
                        .0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0)
                {
                    xasprintf(
                        &raw mut prompt,
                        b"Reset %s to default? \0".as_ptr() as *const ::core::ffi::c_char,
                        (*item).name,
                    );
                    window_customize_confirm(
                        c,
                        data,
                        prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_RESET,
                        false,
                    );
                }
            }
            68 => {
                tagged = mode_tree_count_tagged((*data).data);
                if tagged != 0 as u32 {
                    xasprintf(
                        &raw mut prompt,
                        b"Reset %u tagged to default? \0".as_ptr() as *const ::core::ffi::c_char,
                        tagged,
                    );
                    window_customize_confirm(
                        c,
                        data,
                        prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_RESET,
                        true,
                    );
                }
            }
            117 => {
                if !item.is_null() {
                    if !(*item)
                        .array_key
                        .is_null()
                    {
                        xasprintf(
                            &raw mut prompt,
                            b"Unset %s[%s]? \0".as_ptr() as *const ::core::ffi::c_char,
                            (*item).name,
                            (*item).array_key,
                        );
                    } else {
                        xasprintf(
                            &raw mut prompt,
                            b"Unset %s? \0".as_ptr() as *const ::core::ffi::c_char,
                            (*item).name,
                        );
                    }
                    window_customize_confirm(
                        c,
                        data,
                        prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_UNSET,
                        false,
                    );
                }
            }
            85 => {
                tagged = mode_tree_count_tagged((*data).data);
                if tagged != 0 as u32 {
                    xasprintf(
                        &raw mut prompt,
                        b"Unset %u tagged? \0".as_ptr() as *const ::core::ffi::c_char,
                        tagged,
                    );
                    window_customize_confirm(
                        c,
                        data,
                        prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_UNSET,
                        true,
                    );
                }
            }
            72 => {
                (*data).hide_global = ((*data).hide_global == 0) as i32;
                mode_tree_build((*data).data);
            }
            67 => {
                (*data).hide_default = ((*data).hide_default == 0) as i32;
                mode_tree_build((*data).data);
            }
            _ => {}
        }
    }
    if finished != 0 {
        window_pane_reset_mode(wp);
    } else {
        mode_tree_draw((*data).data);
        window_customize_draw_waiting(data);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{environ_create, environ_free, find_entry};
    use std::ffi::{CStr, CString};

    /// Environment items in customize mode carry the hidden flag observed when the tree
    /// was built, so the tests drive the real helper with a real item instead of poking
    /// the environment map directly.
    unsafe fn environment_item(
        env: *mut Environment,
        name: &CStr,
        saved_hidden: bool,
    ) -> window_customize_itemdata {
        window_customize_itemdata {
            data: ptr::null_mut(),
            r#type: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope: window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            table: ptr::null_mut(),
            key: Key::default(),
            oo: ptr::null_mut(),
            environ: env,
            environ_hidden: saved_hidden,
            name: name
                .as_ptr()
                .cast_mut(),
            array_key: ptr::null_mut(),
        }
    }

    unsafe fn edited_entry(
        env: *mut Environment,
        name: &CStr,
        saved_hidden: bool,
        typed: &[u8],
    ) -> (Option<Vec<u8>>, bool) {
        let mut item = environment_item(env, name, saved_hidden);
        let typed = CString::new(typed).expect("typed value carries no NUL");
        window_customize_set_environment_value(&raw mut item, typed.as_ptr());

        let entry = find_entry(env, name.as_ptr()).expect("the edit must leave an entry behind");
        let value = match entry.value() {
            EnvironmentValue::Cleared => None,
            EnvironmentValue::Value(value) => Some(
                value
                    .to_bytes()
                    .to_vec(),
            ),
        };
        (value, entry.is_hidden())
    }

    #[test]
    fn a_live_hidden_entry_stays_hidden_across_an_edit() {
        unsafe {
            let env = environ_create();
            (*env).set(c"NAME", c"old".to_owned(), true);

            let (value, hidden) = edited_entry(env, c"NAME", false, b"new-\xfe");
            assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
            assert!(hidden);
            environ_free(env);
        }
    }

    #[test]
    fn a_live_entry_outranks_the_stale_flag_saved_on_the_item() {
        unsafe {
            let env = environ_create();
            (*env).set(c"NAME", c"live".to_owned(), false);

            let (value, hidden) = edited_entry(env, c"NAME", true, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert!(!hidden);
            environ_free(env);
        }
    }

    #[test]
    fn a_missing_entry_falls_back_to_the_flag_saved_on_the_item() {
        unsafe {
            let env = environ_create();

            let (value, hidden) = edited_entry(env, c"NAME", true, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert!(hidden);
            environ_free(env);
        }
    }

    #[test]
    fn the_flag_snapshotted_for_the_tree_survives_a_later_edit() {
        unsafe {
            let env = environ_create();
            (*env).set(c"NAME", c"old".to_owned(), true);

            // The tree records the flag seen at build time; the entry can be gone by
            // the time the prompt callback runs, which is exactly the fallback path.
            let saved_hidden = (*env)
                .entries()
                .find(|entry| entry.name() == c"NAME")
                .expect("the built tree saw the entry")
                .is_hidden();
            (*env).unset(c"NAME");

            let (value, hidden) = edited_entry(env, c"NAME", saved_hidden, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert!(hidden);
            environ_free(env);
        }
    }

    fn a_cleared_live_entry_keeps_its_flag_when_given_a_value() {
        unsafe {
            let env = environ_create();
            (*env).set(c"NAME", c"old".to_owned(), true);
            (*env).clear(c"NAME");

            let (value, hidden) = edited_entry(env, c"NAME", false, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert!(hidden);
            environ_free(env);
        }
    }
}
