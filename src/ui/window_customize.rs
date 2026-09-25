pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_copy_state, cmd_find_from_pane, cmd_find_valid_state};
use crate::environment::{self as environment, EnvironmentValue, environ};
use crate::events::hooks::{
    hooks_add_event, hooks_is_event, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};
use crate::platform::bytes::ByteWriter;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_nputs,
    screen_write_start, screen_write_stop, screen_write_text,
};

pub use crate::command::arguments::args;
use crate::command::cmd::{cmd_list_free, cmd_list_print};
use crate::command::cmd_parse::cmd_parse_from_string;
pub use crate::command::cmd_parse::{cmd_parse_input, cmd_parse_result, cmd_parse_status};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create_from_state, format_expand, format_free, format_pretty_time,
    format_true,
};
use crate::mux::PaneId;
pub use crate::mux::session::session;
pub use crate::mux::spawn::spawn_editor_state;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
pub use crate::mux::window::{window, window_mode, window_mode_entry, window_pane, winlink};
use crate::mux::window::{window_pane_find_by_id, window_pane_index, window_pane_reset_mode};
pub use crate::terminal::colour::colour_theme;
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
use crate::terminal::style::style_apply;
pub use crate::ui::menu::{box_lines, menu_item};
use crate::ui::mode_tree::{
    mode_tree_add, mode_tree_build, mode_tree_count_tagged, mode_tree_draw, mode_tree_each_tagged,
    mode_tree_free, mode_tree_get_current, mode_tree_get_current_name, mode_tree_key,
    mode_tree_remove, mode_tree_resize, mode_tree_set_prompt, mode_tree_start, mode_tree_up,
    mode_tree_zoom,
};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
pub use crate::ui::sort::sort_criteria;
use crate::ui::status::status_message_set;

pub use crate::config::key_bindings::{key_binding, key_table};
use crate::config::key_bindings::{
    key_bindings_add, key_bindings_first, key_bindings_first_table, key_bindings_get,
    key_bindings_get_default, key_bindings_get_table, key_bindings_next, key_bindings_next_table,
    key_bindings_remove, key_bindings_reset,
};
pub use crate::config::options::options_entry;

use crate::config::options::{
    options_array_first, options_array_get, options_array_get_index, options_array_item_key,
    options_array_next, options_array_set, options_copied_string, options_create, options_default,
    options_default_to_string, options_first, options_free, options_from_string, options_get,
    options_get_fire_count, options_get_fire_time, options_get_monitor_data, options_get_number,
    options_get_only, options_get_parent, options_match, options_name, options_next, options_owner,
    options_push_changes, options_remove_or_default, options_set_number, options_set_string,
    options_to_string,
};
pub use crate::config::options::{options_array_item, options_table_entry, options_table_type};
use crate::config::options_table::options_table;
use std::ffi::CString;

pub use crate::terminal::screen_write::screen_write_citem;

pub use crate::ui::mode_tree::mode_tree_data;

pub use crate::ui::mode_tree::mode_tree_item;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(_: *const ::core::ffi::c_char, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut global_s_options: *mut options;
    static mut global_w_options: *mut options;
    static mut global_environ: *mut environ;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn key_string_lookup_string(_: *const ::core::ffi::c_char) -> key_code;
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    static grid_default_cell: grid_cell;
    unsafe fn mode_tree_draw_as_parent(_: *mut mode_tree_item);
    unsafe fn mode_tree_no_tag(_: *mut mode_tree_item);
}
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::platform::libc_bindings::{
    free, memcpy, strchr, strcmp, strcspn, strlcat, strlen, strncmp, tolower, toupper,
};
pub use crate::platform::libc_bindings::{
    pid_t, size_t, ssize_t, time_t, u_char, u_int, uint64_t, uintptr_t,
};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_customize_modedata {
    pub wp: *mut window_pane,
    pub dead: ::core::ffi::c_int,
    pub references: ::core::ffi::c_int,
    pub data: *mut mode_tree_data,
    pub editor: *mut spawn_editor_state,
    pub edit: *mut window_customize_editdata,
    pub format: *mut ::core::ffi::c_char,
    pub hide_global: ::core::ffi::c_int,
    pub hide_default: ::core::ffi::c_int,
    pub prompt_flags: ::core::ffi::c_int,
    pub item_list: *mut *mut window_customize_itemdata,
    pub item_size: u_int,
    pub fs: cmd_find_state,
    pub change: window_customize_change,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_change(pub ::core::ffi::c_uint);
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
    pub key: key_code,
    pub oo: *mut options,
    pub environ: *mut environ,
    pub environ_flags: ::core::ffi::c_int,
    pub name: *mut ::core::ffi::c_char,
    pub array_key: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_scope(pub ::core::ffi::c_uint);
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
pub struct window_customize_option_type(pub ::core::ffi::c_uint);
impl window_customize_option_type {
    pub const WINDOW_CUSTOMIZE_OPTIONS: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_HOOKS: Self = Self(1);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_item_type(pub ::core::ffi::c_uint);
impl window_customize_item_type {
    pub const WINDOW_CUSTOMIZE_ITEM_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_ITEM_KEY: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_customize_editdata {
    pub wp_id: u_int,
    pub edit_type: window_customize_edit_type,
    pub item: *mut window_customize_itemdata,
    pub editor: *mut spawn_editor_state,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_customize_edit_type(pub ::core::ffi::c_uint);
impl window_customize_edit_type {
    pub const WINDOW_CUSTOMIZE_EDIT_OPTION: Self = Self(0);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND: Self = Self(1);
    pub const WINDOW_CUSTOMIZE_EDIT_KEY_NOTE: Self = Self(2);
    pub const WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT: Self = Self(3);
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, size_t, *mut ::core::ffi::c_void) -> ()>;
pub use crate::platform::libc_bindings::INT_MAX;
pub use crate::platform::libc_bindings::NULL;
pub const COLOUR_FLAG_THEME: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_NOFORMAT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PROMPT_ACCEPT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const KEY_BINDING_REPEAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SESSION: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_PANE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_ARRAY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_HOOK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_STYLE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_COLOUR: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const WINDOW_CUSTOMIZE_DEFAULT_FORMAT: [::core::ffi::c_char; 227] = unsafe {
    ::core::mem::transmute::<
        [u8; 227],
        [::core::ffi::c_char; 227],
    >(
        *b"#{?is_option,#{?option_is_global,,#[reverse](#{option_scope})#[default] }#[fg=themelightgrey]#[ignore]#{option_value}#{?option_unit, #{option_unit},},#{?is_environment,#[fg=themelightgrey]#[ignore]#{environment_value},#{key}}}\0",
    )
};
static mut window_customize_menu_items: [menu_item; 12] = [
    menu_item {
        name: b"Select\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\r' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Edit\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'e' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Expand\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag\0".as_ptr() as *const ::core::ffi::c_char,
        key: 't' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag All\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\u{14}' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Tag None\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'T' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Changed Only\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'C' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: b"Cancel\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'q' as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
    menu_item {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        key: key_code_special::KEYC_NONE.0 as key_code,
        command: ::core::ptr::null::<::core::ffi::c_char>(),
    },
];
#[unsafe(no_mangle)]
pub static mut window_customize_mode: window_mode = window_mode {
    name: b"options-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr(),
    flags: 0,
    init: Some(
        window_customize_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_customize_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_customize_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: Some(window_customize_update as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    style_changed: None,
    key: Some(
        window_customize_key
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut client,
                *mut session,
                *mut winlink,
                key_code,
                *mut mouse_event,
            ) -> (),
    ),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};
unsafe extern "C" fn window_customize_get_tag(
    mut o: *mut options_entry,
    mut a: *mut options_array_item,
    mut oe: *const options_table_entry,
) -> uint64_t {
    let mut offset: uint64_t = 0;
    if !a.is_null() {
        return a.expose_provenance() as uintptr_t as uint64_t;
    }
    if oe.is_null() {
        return o.expose_provenance() as uint64_t;
    }
    offset = ((oe as *mut ::core::ffi::c_char).offset_from(
        &raw const options_table as *const options_table_entry as *mut ::core::ffi::c_char,
    ) as usize)
        .wrapping_div(::core::mem::size_of::<options_table_entry>()) as uint64_t;
    return ((2 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
        | (offset << 32 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
        | 1 as ::core::ffi::c_ulonglong) as uint64_t;
}
unsafe extern "C" fn window_customize_get_tree(
    mut scope: window_customize_scope,
    mut fs: *mut cmd_find_state,
) -> *mut options {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_NONE
        | window_customize_scope::WINDOW_CUSTOMIZE_KEY => {
            return ::core::ptr::null_mut::<options>();
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER => return global_options,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => {
            return global_s_options;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION => return (*(*fs).s).options,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => return global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => return (*(*fs).w).options,
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => return (*(*fs).wp).options,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            return ::core::ptr::null_mut::<options>();
        }
        _ => {}
    }
    return ::core::ptr::null_mut::<options>();
}
unsafe extern "C" fn window_customize_get_environment(
    mut scope: window_customize_scope,
    mut fs: *mut cmd_find_state,
) -> *mut environ {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT => {
            return global_environ;
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            return (*(*fs).s).environ;
        }
        _ => return ::core::ptr::null_mut::<environ>(),
    };
}
unsafe extern "C" fn window_customize_check_item(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut fsp: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    if fsp.is_null() {
        fsp = &raw mut fs;
    }
    if cmd_find_valid_state(&raw mut (*data).fs) != 0 {
        cmd_find_copy_state(fsp, &raw mut (*data).fs);
    } else {
        cmd_find_from_pane(fsp, (*data).wp, 0 as ::core::ffi::c_int);
    }
    if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
        return std::ptr::addr_eq(
            (*item).environ,
            window_customize_get_environment((*item).scope, fsp),
        ) as ::core::ffi::c_int;
    }
    return std::ptr::addr_eq((*item).oo, window_customize_get_tree((*item).scope, fsp))
        as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_get_key(
    mut item: *mut window_customize_itemdata,
    mut ktp: *mut *mut key_table,
    mut bdp: *mut *mut key_binding,
) -> ::core::ffi::c_int {
    let mut kt: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    kt = key_bindings_get_table((*item).table, 0 as ::core::ffi::c_int);
    if kt.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    bd = key_bindings_get(kt, (*item).key);
    if bd.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if !ktp.is_null() {
        *ktp = kt;
    }
    if !bdp.is_null() {
        *bdp = bd;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_scope_text(
    mut scope: window_customize_scope,
    mut fs: *mut cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: u_int = 0;
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
            window_pane_index((*fs).wp, &raw mut idx);
            xasprintf(
                &raw mut s,
                b"pane %u\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            xasprintf(
                &raw mut s,
                b"session %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*fs).s).name,
            );
        }
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => {
            xasprintf(
                &raw mut s,
                b"window %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*fs).wl).idx,
            );
        }
        _ => {
            s = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
    }
    return s;
}
unsafe extern "C" fn window_customize_write_hook_fire(
    mut ctx: *mut screen_write_ctx,
    mut cx: u_int,
    mut sx: u_int,
    mut sy: u_int,
    mut o: *mut options_entry,
) -> ::core::ffi::c_int {
    let mut fire_time_string: *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut fire_count: u_int = 0;
    let mut fire_time: time_t = 0;
    if !options_get_monitor_data(o).is_null() {
        fire_count = hooks_monitor_get_fire_count(o);
        fire_time = hooks_monitor_get_fire_time(o);
    } else {
        fire_count = options_get_fire_count(o);
        fire_time = options_get_fire_time(o);
    }
    if fire_time != 0 as time_t {
        fire_time_string = format_pretty_time(fire_time, 0 as ::core::ffi::c_int);
        if screen_write_text(
            ctx,
            cx,
            sx,
            sy,
            0 as ::core::ffi::c_int,
            &raw const grid_default_cell,
            |out| {
                write!(out, "This hook has been fired {fire_count} times, last ");
                out.c_str(fire_time_string);
                out.bytes(b".");
            },
        ) == 0
        {
            free(fire_time_string as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        free(fire_time_string as *mut ::core::ffi::c_void);
        return 1 as ::core::ffi::c_int;
    }
    return screen_write_text(
        ctx,
        cx,
        sx,
        sy,
        0 as ::core::ffi::c_int,
        &raw const grid_default_cell,
        |out| write!(out, "This hook has been fired {fire_count} times."),
    );
}
unsafe extern "C" fn window_customize_add_item(
    mut data: *mut window_customize_modedata,
) -> *mut window_customize_itemdata {
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    (*data).item_list = xreallocarray(
        (*data).item_list as *mut ::core::ffi::c_void,
        (*data).item_size.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut window_customize_itemdata>(),
    ) as *mut *mut window_customize_itemdata;
    let c2rust_fresh0 = (*data).item_size;
    (*data).item_size = (*data).item_size.wrapping_add(1);
    let c2rust_lvalue_ptr = &raw mut *(*data).item_list.offset(c2rust_fresh0 as isize);
    *c2rust_lvalue_ptr = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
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
    mut ctx: *mut screen_write_ctx,
    mut cx: u_int,
    mut sx: u_int,
    mut sy: u_int,
    mut more: ::core::ffi::c_int,
    mut label: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) -> ::core::ffi::c_int {
    let mut s: *mut screen = (*ctx).s;
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut cy: u_int = (*s).cy;
    if sy == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    if screen_write_text(
        ctx,
        cx,
        sx,
        sy,
        1 as ::core::ffi::c_int,
        &raw const grid_default_cell,
        |out| out.c_str(label),
    ) == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*s).cy.wrapping_sub(cy) >= sy {
        return 0 as ::core::ffi::c_int;
    }
    sy = sy.wrapping_sub((*s).cy.wrapping_sub(cy));
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.fg = colour_theme::COLOUR_THEME_LIGHT_GREY.0 as ::core::ffi::c_int | COLOUR_FLAG_THEME;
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
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
    (*new_item).data = (*item).data;
    (*new_item).r#type = (*item).r#type;
    (*new_item).option_type = (*item).option_type;
    (*new_item).scope = (*item).scope;
    (*new_item).key = (*item).key;
    (*new_item).oo = (*item).oo;
    (*new_item).environ = (*item).environ;
    (*new_item).environ_flags = (*item).environ_flags;
    if !(*item).table.is_null() {
        (*new_item).table = xstrdup((*item).table);
    }
    if !(*item).name.is_null() {
        (*new_item).name = xstrdup((*item).name);
    }
    if !(*item).array_key.is_null() {
        (*new_item).array_key = xstrdup((*item).array_key);
    }
    return new_item;
}
unsafe extern "C" fn window_customize_finish_edit(mut ed: *mut window_customize_editdata) {
    window_customize_free_item((*ed).item);
    free(ed as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_draw_waiting(mut data: *mut window_customize_modedata) {
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut s: *mut screen = (*(*data).wp).screen;
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut text: [::core::ffi::c_char; 128] = [0; 128];
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut box_w: u_int = 0;
    let mut box_h: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut text_x: u_int = 0;
    let mut textlen: size_t = 0;
    let mut pid: pid_t = 0;
    if (*data).editor.is_null() {
        return;
    }
    sx = (*(*s).grid).sx;
    sy = (*(*s).grid).sy;
    if sx == 0 as u_int || sy == 0 as u_int {
        return;
    }
    pid = spawn_get_editor_pid((*data).editor);
    if pid == -1 as ::core::ffi::c_int {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        xsnprintf(
            &raw mut text as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"WAITING FOR EDITOR (PID %ld)\0".as_ptr() as *const ::core::ffi::c_char,
            pid as ::core::ffi::c_long,
        );
    }
    textlen = strlen(&raw mut text as *mut ::core::ffi::c_char);
    box_w = textlen.wrapping_add(4 as size_t) as u_int;
    box_h = 3 as u_int;
    if sx < box_w || sy < box_h {
        return;
    }
    x = sx.wrapping_sub(box_w).wrapping_div(2 as u_int);
    y = sy.wrapping_sub(box_h).wrapping_div(2 as u_int);
    text_x = (x as size_t).wrapping_add(
        (box_w as size_t)
            .wrapping_sub(textlen)
            .wrapping_div(2 as size_t),
    ) as u_int;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    screen_write_start(&raw mut ctx, s);
    screen_write_cursormove(
        &raw mut ctx,
        x as ::core::ffi::c_int,
        y as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_box(
        &raw mut ctx,
        box_w,
        box_h,
        box_lines::BOX_LINES_DEFAULT,
        &raw mut gc,
        ::core::ptr::null::<::core::ffi::c_char>(),
    );
    screen_write_cursormove(
        &raw mut ctx,
        x.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        y.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_clearcharacter(&raw mut ctx, box_w.wrapping_sub(2 as u_int), gc.bg as u_int);
    screen_write_cursormove(
        &raw mut ctx,
        text_x as ::core::ffi::c_int,
        y.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    screen_write_nputs(
        &raw mut ctx,
        box_w.wrapping_sub(2 as u_int) as ssize_t,
        &raw mut gc,
        |out| out.c_str(&raw const text as *const ::core::ffi::c_char),
    );
    screen_write_stop(&raw mut ctx);
}
unsafe extern "C" fn window_customize_set_option_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut oo: *mut options = (*item).oo;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut idx: u_int = 0;
    let mut keybuf: [::core::ffi::c_char; 32] = [0; 32];
    o = options_get(oo, name);
    if o.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    oe = options_table_entry(o);
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        if array_key.is_null() {
            idx = 0 as u_int;
            while idx < INT_MAX as u_int {
                if options_array_get_index(o, idx).is_null() {
                    break;
                }
                idx = idx.wrapping_add(1);
            }
            xsnprintf(
                &raw mut keybuf as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            array_key = &raw mut keybuf as *mut ::core::ffi::c_char;
        }
        if options_array_set(o, array_key, s, 0 as ::core::ffi::c_int, cause)
            != 0 as ::core::ffi::c_int
        {
            return -1 as ::core::ffi::c_int;
        }
    } else if options_from_string(oo, oe, name, s, 0 as ::core::ffi::c_int, cause)
        != 0 as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if (*item).option_type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
        && *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int
    {
        hooks_add_event(name);
    }
    options_push_changes((*item).name);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_option_editable(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) -> ::core::ffi::c_int {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    if (*item).r#type.0 != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    o = options_get((*item).oo, (*item).name);
    if o.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    oe = options_table_entry(o);
    if oe.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_FLAG.0
        || (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_set_command_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    if window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd) == 0 {
        return -1 as ::core::ffi::c_int;
    }
    pr = cmd_parse_from_string(s, ::core::ptr::null_mut::<cmd_parse_input>());
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            *cause = (*pr).error;
            return -1 as ::core::ffi::c_int;
        }
        cmd_parse_status::CMD_PARSE_SUCCESS | _ => {}
    }
    cmd_list_free((*bd).cmdlist);
    (*bd).cmdlist = (*pr).cmdlist;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_set_note_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    if window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd) == 0 {
        return -1 as ::core::ffi::c_int;
    }
    free((*bd).note as *mut ::core::ffi::c_void);
    if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        (*bd).note = ::core::ptr::null::<::core::ffi::c_char>();
    } else {
        (*bd).note = xstrdup(s);
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_set_environment_value(
    mut item: *mut window_customize_itemdata,
    mut s: *const ::core::ffi::c_char,
) {
    // The live entry, when it still exists, owns the flags; the item only carries the
    // snapshot taken when the tree was built.
    let flags = environment::find_entry((*item).environ, (*item).name)
        .map(|entry| entry.flags())
        .unwrap_or((*item).environ_flags);
    environment::set_value((*item).environ, (*item).name, s, flags);
}
unsafe extern "C" fn window_customize_option_is_changed(
    mut o: *mut options_entry,
    mut array_key: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut oe: *const options_table_entry = options_table_entry(o);
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut defaults: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut item: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut default_item: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut changed: ::core::ffi::c_int = 0;
    if oe.is_null() || !options_get_monitor_data(o).is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if *options_name(o) as ::core::ffi::c_int == '@' as ::core::ffi::c_int
        && hooks_is_event(options_name(o)) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        oo = options_create(::core::ptr::null_mut::<options>());
        defaults = options_default(oo, oe);
        if !array_key.is_null() {
            item = options_array_get(o, array_key);
            default_item = options_array_get(defaults, array_key);
            if item.is_null() || default_item.is_null() {
                changed = (item != default_item) as ::core::ffi::c_int;
                options_free(oo);
                return changed;
            }
        }
        let value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
        let default_value = options_to_string(defaults, array_key, 0 as ::core::ffi::c_int);
        changed = (value != default_value) as ::core::ffi::c_int;
        options_free(oo);
        return changed;
    }
    let value = options_to_string(
        o,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
    );
    let default_value = options_default_to_string(oe);
    changed = (value != default_value) as ::core::ffi::c_int;
    return changed;
}
unsafe extern "C" fn window_customize_key_is_changed(
    mut kt: *mut key_table,
    mut bd: *mut key_binding,
) -> ::core::ffi::c_int {
    let mut default_bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut default_cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut changed: ::core::ffi::c_int = 0;
    default_bd = key_bindings_get_default(kt, (*bd).key);
    if default_bd.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if (*bd).flags != (*default_bd).flags {
        return 1 as ::core::ffi::c_int;
    }
    if (*bd).note.is_null() as ::core::ffi::c_int
        != (*default_bd).note.is_null() as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*bd).note.is_null() && strcmp((*bd).note, (*default_bd).note) != 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    cmd = cmd_list_print((*bd).cmdlist, 0 as ::core::ffi::c_int);
    default_cmd = cmd_list_print((*default_bd).cmdlist, 0 as ::core::ffi::c_int);
    changed = (strcmp(cmd, default_cmd) != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
    free(cmd as *mut ::core::ffi::c_void);
    free(default_cmd as *mut ::core::ffi::c_void);
    return changed;
}
unsafe extern "C" fn window_customize_build_array(
    mut data: *mut window_customize_modedata,
    mut top: *mut mode_tree_item,
    mut scope: window_customize_scope,
    mut o: *mut options_entry,
    mut ft: *mut format_tree,
) -> u_int {
    let mut oe: *const options_table_entry = options_table_entry(o);
    let mut oo: *mut options = options_owner(o);
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut ai: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tag: uint64_t = 0;
    let mut array_key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut count: u_int = 0 as u_int;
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
            format_add(
                ft,
                b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
                |message| message.c_str(name),
            );
            let value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
            format_add(
                ft,
                b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
                |message| message.bytes(value.as_bytes()),
            );
            item = window_customize_add_item(data);
            (*item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
            if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
                (*item).option_type = window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS;
            }
            (*item).scope = scope;
            (*item).oo = oo;
            (*item).name = xstrdup(options_name(o));
            (*item).array_key = xstrdup(array_key);
            text = format_expand(ft, (*data).format);
            tag = window_customize_get_tag(o, ai, oe);
            mode_tree_add(
                (*data).data,
                top,
                item as *mut ::core::ffi::c_void,
                tag,
                name,
                text,
                -1 as ::core::ffi::c_int,
            );
            free(text as *mut ::core::ffi::c_void);
            free(name as *mut ::core::ffi::c_void);
            count = count.wrapping_add(1);
            ai = options_array_next(ai);
        }
    }
    return count;
}
unsafe extern "C" fn window_customize_build_option(
    mut data: *mut window_customize_modedata,
    mut top: *mut mode_tree_item,
    mut scope: window_customize_scope,
    mut o: *mut options_entry,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
    mut r#type: window_customize_option_type,
) -> u_int {
    let mut oe: *const options_table_entry = options_table_entry(o);
    let mut oo: *mut options = options_owner(o);
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut global: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut array: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_hook: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_monitor: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_user_hook: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_any_hook: ::core::ffi::c_int = 0;
    let mut tag: uint64_t = 0;
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
        is_hook = 1 as ::core::ffi::c_int;
    }
    if !options_get_monitor_data(o).is_null() {
        is_monitor = 1 as ::core::ffi::c_int;
    }
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int && hooks_is_event(name) != 0 {
        is_user_hook = 1 as ::core::ffi::c_int;
    }
    is_any_hook = (is_hook != 0 || is_monitor != 0 || is_user_hook != 0) as ::core::ffi::c_int;
    match r#type {
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS => {
            if is_any_hook != 0 {
                return 0 as u_int;
            }
        }
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS => {
            if is_any_hook == 0 {
                return 0 as u_int;
            }
        }
        _ => {}
    }
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        array = 1 as ::core::ffi::c_int;
    }
    if scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_SERVER.0
        || scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION.0
        || scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW.0
    {
        global = 1 as ::core::ffi::c_int;
    }
    if (*data).hide_global != 0 && global != 0 {
        return 0 as u_int;
    }
    if (*data).hide_default != 0
        && window_customize_option_is_changed(o, ::core::ptr::null::<::core::ffi::c_char>()) == 0
    {
        return 0 as u_int;
    }
    format_add(
        ft,
        b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.c_str(name),
    );
    format_add(
        ft,
        b"option_is_global\0".as_ptr() as *const ::core::ffi::c_char,
        |message| write!(message, "{global}"),
    );
    format_add(
        ft,
        b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char,
        |message| write!(message, "{array}"),
    );
    format_add(
        ft,
        b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char,
        |message| write!(message, "{is_hook}"),
    );
    format_add(
        ft,
        b"option_is_monitor\0".as_ptr() as *const ::core::ffi::c_char,
        |message| write!(message, "{is_monitor}"),
    );
    text = window_customize_scope_text(scope, fs);
    format_add(
        ft,
        b"option_scope\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.c_str(text),
    );
    free(text as *mut ::core::ffi::c_void);
    if !oe.is_null() && !(*oe).unit.is_null() {
        format_add(
            ft,
            b"option_unit\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.c_str((*oe).unit),
        );
    } else {
        format_add(
            ft,
            b"option_unit\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.bytes(b""),
        );
    }
    if is_monitor != 0 {
        value = hooks_monitor_to_string(o);
        if !value.is_null() {
            format_add(
                ft,
                b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char,
                |message| message.c_str(value),
            );
            free(value as *mut ::core::ffi::c_void);
        } else {
            format_add(
                ft,
                b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char,
                |message| message.bytes(b""),
            );
        }
    } else {
        format_add(
            ft,
            b"option_monitor\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.bytes(b""),
        );
    }
    if array == 0 {
        let option_value = options_to_string(
            o,
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
        );
        format_add(
            ft,
            b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.bytes(option_value.as_bytes()),
        );
    }
    if !filter.is_null() {
        expanded = format_expand(ft, filter);
        if format_true(expanded) == 0 {
            free(expanded as *mut ::core::ffi::c_void);
            return 0 as u_int;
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
        text = ::core::ptr::null_mut::<::core::ffi::c_char>();
    } else {
        text = format_expand(ft, (*data).format);
    }
    tag = window_customize_get_tag(o, ::core::ptr::null_mut::<options_array_item>(), oe);
    top = mode_tree_add(
        (*data).data,
        top,
        item as *mut ::core::ffi::c_void,
        tag,
        name,
        text,
        0 as ::core::ffi::c_int,
    ) as *mut mode_tree_item;
    free(text as *mut ::core::ffi::c_void);
    if array == 0 {
        return 1 as u_int;
    }
    return (1 as u_int).wrapping_add(window_customize_build_array(data, top, scope, o, ft));
}
unsafe extern "C" fn window_customize_find_user_options(
    mut oo: *mut options,
    mut list: *mut *mut *const ::core::ffi::c_char,
    mut size: *mut u_int,
) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    o = options_first(oo);
    while !o.is_null() {
        name = options_name(o);
        if *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
            o = options_next(o);
        } else {
            i = 0 as u_int;
            while i < *size {
                if strcmp(*(*list).offset(i as isize), name) == 0 as ::core::ffi::c_int {
                    break;
                }
                i = i.wrapping_add(1);
            }
            if i != *size {
                o = options_next(o);
            } else {
                *list = xreallocarray(
                    *list as *mut ::core::ffi::c_void,
                    (*size).wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*const ::core::ffi::c_char>(),
                ) as *mut *const ::core::ffi::c_char;
                let c2rust_fresh1 = *size;
                *size = (*size).wrapping_add(1);
                *(*list).offset(c2rust_fresh1 as isize) = name;
                o = options_next(o);
            }
        }
    }
}
unsafe extern "C" fn window_customize_build_options(
    mut data: *mut window_customize_modedata,
    mut title: *const ::core::ffi::c_char,
    mut tag: uint64_t,
    mut scope0: window_customize_scope,
    mut oo0: *mut options,
    mut scope1: window_customize_scope,
    mut oo1: *mut options,
    mut scope2: window_customize_scope,
    mut oo2: *mut options,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
    mut r#type: window_customize_option_type,
) {
    let mut top: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut r#loop: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut list: *mut *const ::core::ffi::c_char =
        ::core::ptr::null_mut::<*const ::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut size: u_int = 0 as u_int;
    let mut i: u_int = 0;
    let mut count: u_int = 0 as u_int;
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    top = mode_tree_add(
        (*data).data,
        ::core::ptr::null_mut::<mode_tree_item>(),
        NULL,
        tag,
        title,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
    ) as *mut mode_tree_item;
    mode_tree_no_tag(top);
    window_customize_find_user_options(oo0, &raw mut list, &raw mut size);
    if !oo1.is_null() {
        window_customize_find_user_options(oo1, &raw mut list, &raw mut size);
    }
    if !oo2.is_null() {
        window_customize_find_user_options(oo2, &raw mut list, &raw mut size);
    }
    i = 0 as u_int;
    while i < size {
        o = ::core::ptr::null_mut::<options_entry>();
        if !oo2.is_null() {
            o = options_get(oo2, *list.offset(i as isize));
        }
        if o.is_null() && !oo1.is_null() {
            o = options_get(oo1, *list.offset(i as isize));
        }
        if o.is_null() {
            o = options_get(oo0, *list.offset(i as isize));
        }
        if std::ptr::addr_eq(options_owner(o), oo2) {
            scope = scope2;
        } else if std::ptr::addr_eq(options_owner(o), oo1) {
            scope = scope1;
        } else {
            scope = scope0;
        }
        count = count.wrapping_add(window_customize_build_option(
            data, top, scope, o, ft, filter, fs, r#type,
        ));
        i = i.wrapping_add(1);
    }
    free(list as *mut ::core::ffi::c_void);
    r#loop = options_first(oo0);
    while !r#loop.is_null() {
        name = options_name(r#loop);
        if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
            r#loop = options_next(r#loop);
        } else {
            if !oo2.is_null() {
                o = options_get(oo2, name);
            } else if !oo1.is_null() {
                o = options_get(oo1, name);
            } else {
                o = r#loop;
            }
            if std::ptr::addr_eq(options_owner(o), oo2) {
                scope = scope2;
            } else if std::ptr::addr_eq(options_owner(o), oo1) {
                scope = scope1;
            } else {
                scope = scope0;
            }
            count = count.wrapping_add(window_customize_build_option(
                data, top, scope, o, ft, filter, fs, r#type,
            ));
            r#loop = options_next(r#loop);
        }
    }
    if (*data).hide_default != 0 && count == 0 as u_int {
        mode_tree_remove((*data).data, top);
    }
}
unsafe extern "C" fn window_customize_key_tag(
    mut ptr: *const ::core::ffi::c_void,
    mut r#type: u_int,
) -> uint64_t {
    return ptr.expose_provenance() as uintptr_t as uint64_t | r#type as uint64_t;
}
unsafe extern "C" fn window_customize_build_keys(
    mut data: *mut window_customize_modedata,
    mut kt: *mut key_table,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
) {
    let mut top: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut child: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut mti: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut count: u_int = 0 as u_int;
    xasprintf(
        &raw mut title,
        b"Key Table - %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*kt).name,
    );
    top = mode_tree_add(
        (*data).data,
        ::core::ptr::null_mut::<mode_tree_item>(),
        NULL,
        window_customize_key_tag(kt as *const ::core::ffi::c_void, 0 as u_int),
        title,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
    ) as *mut mode_tree_item;
    mode_tree_no_tag(top);
    free(title as *mut ::core::ffi::c_void);
    ft = format_create_from_state(
        (*(*data).wp)
            .model
            .expect("customize mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        fs,
    );
    format_add(
        ft,
        b"is_option\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    format_add(
        ft,
        b"is_key\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"1"),
    );
    format_add(
        ft,
        b"is_environment\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    bd = key_bindings_first(kt);
    while !bd.is_null() {
        if (*data).hide_default != 0 && window_customize_key_is_changed(kt, bd) == 0 {
            bd = key_bindings_next(kt, bd);
        } else {
            format_add(
                ft,
                b"key\0".as_ptr() as *const ::core::ffi::c_char,
                |message| message.c_str(key_string_lookup_key((*bd).key, 0 as ::core::ffi::c_int)),
            );
            if !(*bd).note.is_null() {
                format_add(
                    ft,
                    b"key_note\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| message.c_str((*bd).note),
                );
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
            (*item).table = xstrdup((*kt).name);
            (*item).key = (*bd).key;
            (*item).name = xstrdup(key_string_lookup_key((*item).key, 0 as ::core::ffi::c_int));
            expanded = format_expand(ft, (*data).format);
            child = mode_tree_add(
                (*data).data,
                top,
                item as *mut ::core::ffi::c_void,
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 0 as u_int),
                expanded,
                ::core::ptr::null::<::core::ffi::c_char>(),
                0 as ::core::ffi::c_int,
            ) as *mut mode_tree_item;
            free(expanded as *mut ::core::ffi::c_void);
            tmp = cmd_list_print((*bd).cmdlist, 0 as ::core::ffi::c_int);
            xasprintf(
                &raw mut text,
                b"#[fg=themelightgrey]#[ignore]%s\0".as_ptr() as *const ::core::ffi::c_char,
                tmp,
            );
            free(tmp as *mut ::core::ffi::c_void);
            mti = mode_tree_add(
                (*data).data,
                child,
                item as *mut ::core::ffi::c_void,
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 1 as u_int),
                b"Command\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as ::core::ffi::c_int,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            if !(*bd).note.is_null() {
                xasprintf(
                    &raw mut text,
                    b"#[fg=themelightgrey]#[ignore]%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*bd).note,
                );
            } else {
                text = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            }
            mti = mode_tree_add(
                (*data).data,
                child,
                item as *mut ::core::ffi::c_void,
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 2 as u_int),
                b"Note\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as ::core::ffi::c_int,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            if (*bd).flags & KEY_BINDING_REPEAT != 0 {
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
                item as *mut ::core::ffi::c_void,
                window_customize_key_tag(bd as *const ::core::ffi::c_void, 3 as u_int),
                b"Repeat\0".as_ptr() as *const ::core::ffi::c_char,
                text,
                -1 as ::core::ffi::c_int,
            ) as *mut mode_tree_item;
            mode_tree_draw_as_parent(mti);
            mode_tree_no_tag(mti);
            free(text as *mut ::core::ffi::c_void);
            count = count.wrapping_add(1);
            bd = key_bindings_next(kt, bd);
        }
    }
    format_free(ft);
    if (*data).hide_default != 0 && count == 0 as u_int {
        mode_tree_remove((*data).data, top);
    }
}
unsafe extern "C" fn window_customize_build_environment(
    mut data: *mut window_customize_modedata,
    mut title: *const ::core::ffi::c_char,
    mut tag: uint64_t,
    mut scope: window_customize_scope,
    mut env: *mut environ,
    mut ft: *mut format_tree,
    mut filter: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
) {
    let mut top: *mut mode_tree_item = ::core::ptr::null_mut::<mode_tree_item>();
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut item_tag: uint64_t = 0;
    let mut global: ::core::ffi::c_int = 0;
    if (*data).hide_default != 0 {
        return;
    }
    top = mode_tree_add(
        (*data).data,
        ::core::ptr::null_mut::<mode_tree_item>(),
        NULL,
        tag,
        title,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
    ) as *mut mode_tree_item;
    mode_tree_no_tag(top);
    global = (scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0)
        as ::core::ffi::c_int;
    format_add(
        ft,
        b"is_option\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    format_add(
        ft,
        b"is_key\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    format_add(
        ft,
        b"is_environment\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"1"),
    );
    format_add(
        ft,
        b"environment_is_global\0".as_ptr() as *const ::core::ffi::c_char,
        |message| write!(message, "{global}"),
    );
    text = window_customize_scope_text(scope, fs);
    format_add(
        ft,
        b"environment_scope\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.c_str(text),
    );
    free(text as *mut ::core::ffi::c_void);
    for envent in environment::snapshot(env) {
        format_add(
            ft,
            b"environment_name\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.c_str(envent.name()),
        );
        format_add(
            ft,
            b"environment_hidden\0".as_ptr() as *const ::core::ffi::c_char,
            |message| write!(message, "{}", envent.is_hidden() as ::core::ffi::c_int),
        );
        format_add(
            ft,
            b"environment_removed\0".as_ptr() as *const ::core::ffi::c_char,
            |message| {
                write!(
                    message,
                    "{}",
                    matches!(envent.value(), EnvironmentValue::Cleared) as ::core::ffi::c_int
                )
            },
        );
        value = match envent.value() {
            EnvironmentValue::Cleared => xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
            EnvironmentValue::Value(value) => xstrdup(value),
        };
        format_add(
            ft,
            b"environment_value\0".as_ptr() as *const ::core::ffi::c_char,
            |message| message.c_str(value),
        );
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
        (*item).environ_flags = envent.flags();
        (*item).name = xstrdup(envent.name());
        if matches!(envent.value(), EnvironmentValue::Cleared) {
            xasprintf(
                &raw mut name,
                b"-%s\0".as_ptr() as *const ::core::ffi::c_char,
                envent.name(),
            );
            text = ::core::ptr::null_mut::<::core::ffi::c_char>();
        } else {
            name = xstrdup(envent.name());
            text = format_expand(ft, (*data).format);
        }
        item_tag = ((2 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | envent.name().expose_provenance() as uintptr_t as uint64_t
                as ::core::ffi::c_ulonglong) as uint64_t;
        mode_tree_add(
            (*data).data,
            top,
            item as *mut ::core::ffi::c_void,
            item_tag,
            name,
            text,
            0 as ::core::ffi::c_int,
        );
        free(name as *mut ::core::ffi::c_void);
        free(text as *mut ::core::ffi::c_void);
        free(value as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn window_customize_build(
    mut modedata: *mut ::core::ffi::c_void,
    _sort_crit: *mut sort_criteria,
    _tag: *mut uint64_t,
    mut filter: *const ::core::ffi::c_char,
) {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut i: u_int = 0;
    let mut kt: *mut key_table = ::core::ptr::null_mut::<key_table>();
    i = 0 as u_int;
    while i < (*data).item_size {
        window_customize_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    (*data).item_list = ::core::ptr::null_mut::<*mut window_customize_itemdata>();
    (*data).item_size = 0 as u_int;
    if cmd_find_valid_state(&raw mut (*data).fs) != 0 {
        cmd_find_copy_state(&raw mut fs, &raw mut (*data).fs);
    } else {
        cmd_find_from_pane(&raw mut fs, (*data).wp, 0 as ::core::ffi::c_int);
    }
    ft = format_create_from_state(
        (*(*data).wp)
            .model
            .expect("customize mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        &raw mut fs,
    );
    format_add(
        ft,
        b"is_option\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"1"),
    );
    format_add(
        ft,
        b"is_key\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    format_add(
        ft,
        b"is_environment\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    window_customize_build_options(
        data,
        b"Server Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (OPTIONS_TABLE_SERVER << 1 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER,
        global_options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ::core::ptr::null_mut::<options>(),
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ::core::ptr::null_mut::<options>(),
        ft,
        filter,
        &raw mut fs,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (OPTIONS_TABLE_SESSION << 1 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
        global_s_options,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
        (*fs.s).options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ::core::ptr::null_mut::<options>(),
        ft,
        filter,
        &raw mut fs,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Options\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (OPTIONS_TABLE_WINDOW << 1 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
        global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW,
        (*fs.w).options,
        window_customize_scope::WINDOW_CUSTOMIZE_PANE,
        (*fs.wp).options,
        ft,
        filter,
        &raw mut fs,
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
    );
    window_customize_build_options(
        data,
        b"Session Hooks\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (1 as ::core::ffi::c_ulonglong) << 8 as ::core::ffi::c_int
            | (OPTIONS_TABLE_SESSION << 1 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
        global_s_options,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
        (*fs.s).options,
        window_customize_scope::WINDOW_CUSTOMIZE_NONE,
        ::core::ptr::null_mut::<options>(),
        ft,
        filter,
        &raw mut fs,
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_options(
        data,
        b"Window & Pane Hooks\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (1 as ::core::ffi::c_ulonglong) << 8 as ::core::ffi::c_int
            | (OPTIONS_TABLE_WINDOW << 1 as ::core::ffi::c_int) as ::core::ffi::c_ulonglong
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
        global_w_options,
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW,
        (*fs.w).options,
        window_customize_scope::WINDOW_CUSTOMIZE_PANE,
        (*fs.wp).options,
        ft,
        filter,
        &raw mut fs,
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
    );
    window_customize_build_environment(
        data,
        b"Global Environment\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (2 as ::core::ffi::c_ulonglong) << 8 as ::core::ffi::c_int
            | 1 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
        global_environ,
        ft,
        filter,
        &raw mut fs,
    );
    window_customize_build_environment(
        data,
        b"Session Environment\0".as_ptr() as *const ::core::ffi::c_char,
        ((3 as ::core::ffi::c_ulonglong) << 62 as ::core::ffi::c_int
            | (2 as ::core::ffi::c_ulonglong) << 8 as ::core::ffi::c_int
            | 3 as ::core::ffi::c_ulonglong) as uint64_t,
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
        (*fs.s).environ,
        ft,
        filter,
        &raw mut fs,
    );
    format_free(ft);
    ft = format_create_from_state(
        (*(*data).wp)
            .model
            .expect("customize mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        &raw mut fs,
    );
    format_add(
        ft,
        b"is_environment\0".as_ptr() as *const ::core::ffi::c_char,
        |message| message.bytes(b"0"),
    );
    kt = key_bindings_first_table();
    while !kt.is_null() {
        if !key_bindings_first(kt).is_null() {
            window_customize_build_keys(data, kt, ft, filter, &raw mut fs);
        }
        kt = key_bindings_next_table(kt);
    }
    format_free(ft);
}
unsafe extern "C" fn window_customize_draw_key(
    _data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut kt: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut default_bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut note: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut period: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut default_cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    note = (*bd).note;
    if note.is_null() {
        note = b"There is no note for this key.\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *note as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && *note.offset(strlen(note).wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
            != '.' as ::core::ffi::c_int
    {
        period = b".\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if screen_write_text(
        ctx,
        cx,
        sx,
        sy,
        0 as ::core::ffi::c_int,
        &raw const grid_default_cell,
        |out| {
            out.c_str(note);
            out.c_str(period);
        },
    ) == 0
    {
        return;
    }
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if (*s).cy >= cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
        return;
    }
    if screen_write_text(
        ctx,
        cx,
        sx,
        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
        0 as ::core::ffi::c_int,
        &raw const grid_default_cell,
        |out| {
            out.bytes(b"This key is in the ");
            out.c_str((*kt).name);
            out.bytes(b" table.");
        },
    ) == 0
    {
        return;
    }
    if window_customize_write_value(
        ctx,
        cx,
        sx,
        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
        0 as ::core::ffi::c_int,
        b"Repeat: \0".as_ptr() as *const ::core::ffi::c_char,
        |out| {
            out.bytes(if (*bd).flags & KEY_BINDING_REPEAT != 0 {
                b"on".as_slice()
            } else {
                b"off".as_slice()
            });
        },
    ) == 0
    {
        return;
    }
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if (*s).cy >= cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
        return;
    }
    cmd = cmd_list_print((*bd).cmdlist, 0 as ::core::ffi::c_int);
    if window_customize_write_value(
        ctx,
        cx,
        sx,
        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
        0 as ::core::ffi::c_int,
        b"Command: \0".as_ptr() as *const ::core::ffi::c_char,
        |out| out.c_str(cmd),
    ) == 0
    {
        free(cmd as *mut ::core::ffi::c_void);
        return;
    }
    default_bd = key_bindings_get_default(kt, (*bd).key);
    if !default_bd.is_null() {
        default_cmd = cmd_list_print((*default_bd).cmdlist, 0 as ::core::ffi::c_int);
        if strcmp(cmd, default_cmd) != 0 as ::core::ffi::c_int
            && window_customize_write_value(
                ctx,
                cx,
                sx,
                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                0 as ::core::ffi::c_int,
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
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut parent: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut go: *mut options = ::core::ptr::null_mut::<options>();
    let mut wo: *mut options = ::core::ptr::null_mut::<options>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut choice: *mut *const ::core::ffi::c_char =
        ::core::ptr::null_mut::<*const ::core::ffi::c_char>();
    let mut text: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut array_key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut unit: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let value: CString;
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut monitor: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut label: [::core::ffi::c_char; 64] = [0; 64];
    // The default is dropped once it matches the value, which is how C spelled
    // "there is no separate default to show" with a NULL.
    let mut default_value: Option<CString> = None;
    let mut choices: [::core::ffi::c_char; 256] = ::core::mem::transmute::<
        [u8; 256],
        [::core::ffi::c_char; 256],
    >(
        *b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    );
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut is_hook: ::core::ffi::c_int = 0;
    let mut is_monitor: ::core::ffi::c_int = 0;
    let mut is_user_hook: ::core::ffi::c_int = 0;
    let mut is_any_hook: ::core::ffi::c_int = 0;
    if window_customize_check_item(data, item, &raw mut fs) == 0 {
        return;
    }
    name = (*item).name;
    array_key = (*item).array_key;
    o = options_get((*item).oo, name);
    if o.is_null() {
        return;
    }
    oe = options_table_entry(o);
    is_hook = (!oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0) as ::core::ffi::c_int;
    is_monitor = !options_get_monitor_data(o).is_null() as ::core::ffi::c_int;
    is_user_hook = (*name as ::core::ffi::c_int == '@' as ::core::ffi::c_int
        && hooks_is_event(name) != 0) as ::core::ffi::c_int;
    is_any_hook = (is_hook != 0 || is_monitor != 0 || is_user_hook != 0) as ::core::ffi::c_int;
    if !oe.is_null() && !(*oe).unit.is_null() {
        space = b" \0".as_ptr() as *const ::core::ffi::c_char;
        unit = (*oe).unit;
    }
    ft = format_create_from_state(
        (*(*data).wp)
            .model
            .expect("customize mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        &raw mut fs,
    );
    if oe.is_null() || (*oe).text.is_null() {
        if is_monitor != 0 {
            text =
                b"This hook runs when a monitor changes.\0".as_ptr() as *const ::core::ffi::c_char;
        } else if is_user_hook != 0 {
            text =
                b"This hook doesn't have a description.\0".as_ptr() as *const ::core::ffi::c_char;
        } else {
            text =
                b"This option doesn't have a description.\0".as_ptr() as *const ::core::ffi::c_char;
        }
    } else {
        text = (*oe).text;
    }
    '_out: {
        if screen_write_text(
            ctx,
            cx,
            sx,
            sy,
            0 as ::core::ffi::c_int,
            &raw const grid_default_cell,
            |out| out.c_str(text),
        ) != 0
        {
            screen_write_cursormove(
                ctx,
                cx as ::core::ffi::c_int,
                (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if (*s).cy < cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
                if is_monitor != 0 {
                    if screen_write_text(
                        ctx,
                        cx,
                        sx,
                        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                        0 as ::core::ffi::c_int,
                        &raw const grid_default_cell,
                        |out| out.bytes(b"This is a monitor hook."),
                    ) == 0
                    {
                        break '_out;
                    }
                } else {
                    if oe.is_null() {
                        text = b"user\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe).scope & (OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE)
                        == OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE
                    {
                        text = b"window and pane\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe).scope & OPTIONS_TABLE_WINDOW != 0 {
                        text = b"window\0".as_ptr() as *const ::core::ffi::c_char;
                    } else if (*oe).scope & OPTIONS_TABLE_SESSION != 0 {
                        text = b"session\0".as_ptr() as *const ::core::ffi::c_char;
                    } else {
                        text = b"server\0".as_ptr() as *const ::core::ffi::c_char;
                    }
                    if is_user_hook != 0 {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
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
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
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
                        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                        0 as ::core::ffi::c_int,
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
                        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                        0 as ::core::ffi::c_int,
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
                if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
                    if is_hook != 0 {
                        if array_key.is_null() {
                            if screen_write_text(
                                ctx,
                                cx,
                                sx,
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                0 as ::core::ffi::c_int,
                                &raw const grid_default_cell,
                                |out| out.bytes(b"This is an array hook."),
                            ) == 0
                            {
                                break '_out;
                            } else if window_customize_write_hook_fire(
                                ctx,
                                cx,
                                sx,
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                o,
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
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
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
                        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                        0 as ::core::ffi::c_int,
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
                screen_write_cursormove(
                    ctx,
                    cx as ::core::ffi::c_int,
                    (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                if (*s).cy < cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
                    value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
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
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
                            b"Hook command: \0".as_ptr() as *const ::core::ffi::c_char,
                            |out| {
                                window_customize_value_with_unit(out, value.as_ptr(), space, unit)
                            },
                        ) == 0
                        {
                            break '_out;
                        } else if window_customize_write_hook_fire(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            o,
                        ) == 0
                        {
                            break '_out;
                        }
                    } else if window_customize_write_value(
                        ctx,
                        cx,
                        sx,
                        sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                        0 as ::core::ffi::c_int,
                        b"Option value: \0".as_ptr() as *const ::core::ffi::c_char,
                        |out| window_customize_value_with_unit(out, value.as_ptr(), space, unit),
                    ) == 0
                    {
                        break '_out;
                    }
                    if oe.is_null() || (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0
                    {
                        expanded = format_expand(ft, value.as_ptr());
                        if strcmp(expanded, value.as_ptr()) != 0 as ::core::ffi::c_int {
                            if window_customize_write_value(
                                ctx,
                                cx,
                                sx,
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                0 as ::core::ffi::c_int,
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
                    if !oe.is_null() && (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0
                    {
                        choice = (*oe).choices;
                        while !(*choice).is_null() {
                            strlcat(
                                &raw mut choices as *mut ::core::ffi::c_char,
                                *choice,
                                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                            );
                            strlcat(
                                &raw mut choices as *mut ::core::ffi::c_char,
                                b", \0".as_ptr() as *const ::core::ffi::c_char,
                                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                            );
                            choice = choice.offset(1);
                        }
                        choices[strlen(&raw mut choices as *mut ::core::ffi::c_char)
                            .wrapping_sub(2 as size_t)] = '\0' as ::core::ffi::c_char;
                        if window_customize_write_value(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
                            b"Available values are: \0".as_ptr() as *const ::core::ffi::c_char,
                            |out| out.c_str(&raw const choices as *const ::core::ffi::c_char),
                        ) == 0
                        {
                            break '_out;
                        }
                    }
                    if !oe.is_null() && (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_COLOUR.0
                    {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            1 as ::core::ffi::c_int,
                            &raw const grid_default_cell,
                            |out| out.bytes(b"This is a colour option: "),
                        ) == 0
                        {
                            break '_out;
                        } else {
                            memcpy(
                                &raw mut gc as *mut ::core::ffi::c_void,
                                &raw const grid_default_cell as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            gc.fg = options_get_number((*item).oo, name) as ::core::ffi::c_int;
                            if screen_write_text(
                                ctx,
                                cx,
                                sx,
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                0 as ::core::ffi::c_int,
                                &raw mut gc,
                                |out| out.bytes(b"EXAMPLE"),
                            ) == 0
                            {
                                break '_out;
                            }
                        }
                    }
                    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_COLOUR != 0 {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            1 as ::core::ffi::c_int,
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
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                0 as ::core::ffi::c_int,
                                &raw mut gc,
                                |out| out.bytes(b"EXAMPLE"),
                            ) == 0
                            {
                                break '_out;
                            }
                        }
                    }
                    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_STYLE != 0 {
                        if screen_write_text(
                            ctx,
                            cx,
                            sx,
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            1 as ::core::ffi::c_int,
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
                                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                0 as ::core::ffi::c_int,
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
                            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                            0 as ::core::ffi::c_int,
                            b"The default is: \0".as_ptr() as *const ::core::ffi::c_char,
                            |out| {
                                window_customize_value_with_unit(
                                    out,
                                    default_value.as_ptr(),
                                    space,
                                    unit,
                                )
                            },
                        ) == 0
                        {
                            break '_out;
                        }
                    }
                    screen_write_cursormove(
                        ctx,
                        cx as ::core::ffi::c_int,
                        (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    if (*s).cy <= cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
                        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
                            wo = ::core::ptr::null_mut::<options>();
                            go = ::core::ptr::null_mut::<options>();
                        } else {
                            match (*item).scope {
                                window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                                    wo = options_get_parent((*item).oo);
                                    go = options_get_parent(wo);
                                }
                                window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
                                    wo = ::core::ptr::null_mut::<options>();
                                    go = options_get_parent((*item).oo);
                                }
                                _ => {
                                    wo = ::core::ptr::null_mut::<options>();
                                    go = ::core::ptr::null_mut::<options>();
                                }
                            }
                        }
                        if !wo.is_null() && !std::ptr::addr_eq(options_owner(o), wo) {
                            parent = options_get_only(wo, name);
                            if !parent.is_null() {
                                let window_value = options_to_string(
                                    parent,
                                    ::core::ptr::null::<::core::ffi::c_char>(),
                                    0 as ::core::ffi::c_int,
                                );
                                xsnprintf(
                                    &raw mut label as *mut ::core::ffi::c_char,
                                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                                    b"Window value (from window %u): \0".as_ptr()
                                        as *const ::core::ffi::c_char,
                                    (*fs.wl).idx,
                                );
                                if window_customize_write_value(
                                    ctx,
                                    (*s).cx,
                                    sx,
                                    sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                    0 as ::core::ffi::c_int,
                                    &raw const label as *const ::core::ffi::c_char,
                                    |out| {
                                        window_customize_value_with_unit(
                                            out,
                                            window_value.as_ptr(),
                                            space,
                                            unit,
                                        )
                                    },
                                ) == 0
                                {
                                    break '_out;
                                }
                            }
                        }
                        if !go.is_null() && !std::ptr::addr_eq(options_owner(o), go) {
                            parent = options_get_only(go, name);
                            if !parent.is_null() {
                                let global_value = options_to_string(
                                    parent,
                                    ::core::ptr::null::<::core::ffi::c_char>(),
                                    0 as ::core::ffi::c_int,
                                );
                                if window_customize_write_value(
                                    ctx,
                                    (*s).cx,
                                    sx,
                                    sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                                    0 as ::core::ffi::c_int,
                                    b"Global value: \0".as_ptr() as *const ::core::ffi::c_char,
                                    |out| {
                                        window_customize_value_with_unit(
                                            out,
                                            global_value.as_ptr(),
                                            space,
                                            unit,
                                        )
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
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut cx: u_int = (*s).cx;
    let mut cy: u_int = (*s).cy;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut text: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if window_customize_check_item(data, item, &raw mut fs) == 0 {
        return;
    }
    let Some(envent) = environment::find_entry((*item).environ, (*item).name) else {
        return;
    };
    if (*item).scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0 {
        text = b"global\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        text = b"session\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if screen_write_text(
        ctx,
        cx,
        sx,
        sy,
        0 as ::core::ffi::c_int,
        &raw const grid_default_cell,
        |out| {
            out.bytes(b"This is a ");
            out.c_str(text);
            out.bytes(b" environment variable.");
        },
    ) == 0
    {
        return;
    }
    if envent.is_hidden() {
        if screen_write_text(
            ctx,
            cx,
            sx,
            sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
            0 as ::core::ffi::c_int,
            &raw const grid_default_cell,
            |out| out.bytes(b"This variable is hidden."),
        ) == 0
        {
            return;
        }
    }
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        (*s).cy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if (*s).cy >= cy.wrapping_add(sy).wrapping_sub(1 as u_int) {
        return;
    }
    match envent.value() {
        EnvironmentValue::Cleared => {
            if screen_write_text(
                ctx,
                cx,
                sx,
                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                0 as ::core::ffi::c_int,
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
                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                0 as ::core::ffi::c_int,
                b"Variable value: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.c_str(value),
            ) == 0
            {
                return;
            }
        }
    }
    if (*item).scope.0 != window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT.0 {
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
                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                0 as ::core::ffi::c_int,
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
                sy.wrapping_sub((*s).cy.wrapping_sub(cy)),
                0 as ::core::ffi::c_int,
                b"Global value: \0".as_ptr() as *const ::core::ffi::c_char,
                |out| out.c_str(value),
            ) == 0
            {
                return;
            }
        }
    }
}
unsafe extern "C" fn window_customize_draw(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    mut ctx: *mut screen_write_ctx,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    if item.is_null() {
        return;
    }
    if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
        window_customize_draw_key(data, item, ctx, sx, sy);
    } else if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
        window_customize_draw_environment(data, item, ctx, sx, sy);
    } else {
        window_customize_draw_option(data, item, ctx, sx, sy);
    };
}
unsafe extern "C" fn window_customize_menu(
    mut modedata: *mut ::core::ffi::c_void,
    mut c: *mut client,
    mut key: key_code,
) {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    let mut wp: *mut window_pane = (*data).wp;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).data != modedata {
        return;
    }
    window_customize_key(
        wme,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        key,
        ::core::ptr::null_mut::<mouse_event>(),
    );
}
unsafe extern "C" fn window_customize_height(
    _modedata: *mut ::core::ffi::c_void,
    _height: u_int,
) -> u_int {
    return 12 as u_int;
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
    ::core::ptr::null::<::core::ffi::c_char>(),
];
unsafe extern "C" fn window_customize_help(
    mut width: *mut u_int,
    mut item: *mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 52 as u_int;
    *item = b"item\0".as_ptr() as *const ::core::ffi::c_char;
    return &raw mut window_customize_help_lines as *mut *const ::core::ffi::c_char;
}
unsafe extern "C" fn window_customize_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_customize_modedata =
        ::core::ptr::null_mut::<window_customize_modedata>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    data = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_modedata>(),
    ) as *mut window_customize_modedata;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).wp = wp;
    (*data).references = 1 as ::core::ffi::c_int;
    memcpy(
        &raw mut (*data).fs as *mut ::core::ffi::c_void,
        fs as *const ::core::ffi::c_void,
        ::core::mem::size_of::<cmd_find_state>(),
    );
    if args.is_null() || args_has(args, 'F' as u_char) == 0 {
        (*data).format = xstrdup(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.as_ptr());
    } else {
        (*data).format = xstrdup(args_get(args, 'F' as u_char));
    }
    if args_has(args, 'y' as u_char) != 0 {
        (*data).prompt_flags = PROMPT_ACCEPT;
    }
    (*data).data = mode_tree_start(
        wp,
        args,
        Some(
            window_customize_build
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut sort_criteria,
                    *mut uint64_t,
                    *const ::core::ffi::c_char,
                ) -> (),
        ),
        Some(
            window_customize_draw
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut screen_write_ctx,
                    u_int,
                    u_int,
                ) -> (),
        ),
        None,
        Some(
            window_customize_menu
                as unsafe extern "C" fn(*mut ::core::ffi::c_void, *mut client, key_code) -> (),
        ),
        Some(
            window_customize_height
                as unsafe extern "C" fn(*mut ::core::ffi::c_void, u_int) -> u_int,
        ),
        None,
        None,
        None,
        Some(
            window_customize_help
                as unsafe extern "C" fn(
                    *mut u_int,
                    *mut *const ::core::ffi::c_char,
                ) -> *mut *const ::core::ffi::c_char,
        ),
        data as *mut ::core::ffi::c_void,
        &raw const window_customize_menu_items as *const menu_item,
        &raw mut s,
    );
    mode_tree_zoom((*data).data, args);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    return s;
}
unsafe extern "C" fn window_customize_destroy(mut data: *mut window_customize_modedata) {
    let mut i: u_int = 0;
    (*data).references -= 1;
    if (*data).references != 0 as ::core::ffi::c_int {
        return;
    }
    i = 0 as u_int;
    while i < (*data).item_size {
        window_customize_free_item(*(*data).item_list.offset(i as isize));
        i = i.wrapping_add(1);
    }
    free((*data).item_list as *mut ::core::ffi::c_void);
    free((*data).format as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_customize_modedata = (*wme).data as *mut window_customize_modedata;
    if data.is_null() {
        return;
    }
    (*data).dead = 1 as ::core::ffi::c_int;
    if !(*data).editor.is_null() {
        spawn_cancel_editor((*data).editor);
        window_customize_finish_edit((*data).edit);
    }
    mode_tree_free((*data).data);
    window_customize_destroy(data);
}
unsafe extern "C" fn window_customize_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_customize_modedata = (*wme).data as *mut window_customize_modedata;
    mode_tree_resize((*data).data, sx, sy);
}
unsafe extern "C" fn window_customize_update(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_customize_modedata = (*wme).data as *mut window_customize_modedata;
    window_customize_draw_waiting(data);
}
unsafe extern "C" fn window_customize_free_callback(mut modedata: *mut ::core::ffi::c_void) {
    window_customize_destroy(modedata as *mut window_customize_modedata);
}
unsafe extern "C" fn window_customize_free_item_callback(mut itemdata: *mut ::core::ffi::c_void) {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    window_customize_free_item(item);
    window_customize_destroy(data);
}
unsafe extern "C" fn window_customize_set_option_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut oo: *mut options = (*item).oo;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: u_int = 0;
    let mut keybuf: [::core::ffi::c_char; 32] = [0; 32];
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    o = options_get(oo, name);
    if o.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    oe = options_table_entry(o);
    '_fail: {
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
            if array_key.is_null() {
                idx = 0 as u_int;
                while idx < INT_MAX as u_int {
                    if options_array_get_index(o, idx).is_null() {
                        break;
                    }
                    idx = idx.wrapping_add(1);
                }
                xsnprintf(
                    &raw mut keybuf as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    idx,
                );
                array_key = &raw mut keybuf as *mut ::core::ffi::c_char;
            }
            if options_array_set(o, array_key, s, 0 as ::core::ffi::c_int, &raw mut cause)
                != 0 as ::core::ffi::c_int
            {
                break '_fail;
            }
        } else if options_from_string(oo, oe, name, s, 0 as ::core::ffi::c_int, &raw mut cause)
            != 0 as ::core::ffi::c_int
        {
            break '_fail;
        }
        if (*item).option_type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0
            && *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int
        {
            hooks_add_event(name);
        }
        options_push_changes((*item).name);
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        (*(*data).wp).flags |= PANE_REDRAW;
        return prompt_result::PROMPT_CLOSE;
    }
    *cause = toupper(*cause as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
    status_message_set(
        c,
        -1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        |message| message.c_str(cause),
    );
    free(cause as *mut ::core::ffi::c_void);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_set_environment_callback(
    _c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    if s.is_null() || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    window_customize_set_environment_value(item, s);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_set_environment(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut global: ::core::ffi::c_int,
) {
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if item.is_null() || window_customize_check_item(data, item, &raw mut fs) == 0 {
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
    text = window_customize_scope_text(scope, &raw mut fs);
    if *text as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        space = b", for \0".as_ptr() as *const ::core::ffi::c_char;
    } else if scope.0 == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT.0 {
        space = b", global\0".as_ptr() as *const ::core::ffi::c_char;
    }
    xasprintf(
        &raw mut prompt,
        b"(%s%s%s) \0".as_ptr() as *const ::core::ffi::c_char,
        (*item).name,
        space,
        text,
    );
    free(text as *mut ::core::ffi::c_void);
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
    (*new_item).data = data as *mut window_customize_modedata;
    (*new_item).r#type = window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT;
    (*new_item).scope = scope;
    (*new_item).environ = env;
    (*new_item).environ_flags = envent.flags();
    (*new_item).name = xstrdup((*item).name);
    (*data).references += 1;
    mode_tree_set_prompt(
        (*data).data,
        c,
        prompt,
        match envent.value() {
            EnvironmentValue::Cleared => b"\0".as_ptr() as *const ::core::ffi::c_char,
            EnvironmentValue::Value(value) => value,
        },
        prompt_type::PROMPT_TYPE_COMMAND,
        PROMPT_NOFORMAT,
        Some(
            window_customize_set_environment_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(
            window_customize_free_item_callback
                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
        ),
        new_item as *mut ::core::ffi::c_void,
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_add_option_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut array_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut what: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut namelen: size_t = 0;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    namelen = strcspn(s, b" \t\0".as_ptr() as *const ::core::ffi::c_char) as size_t;
    if namelen == 0 as size_t
        || *s.offset(namelen as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| message.bytes(b"User option must be @name value"),
        );
        return prompt_result::PROMPT_CLOSE;
    }
    value = s.offset(namelen as isize);
    while *value as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
        || *value as ::core::ffi::c_int == '\t' as ::core::ffi::c_int
    {
        value = value.offset(1);
    }
    if *value as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| message.bytes(b"User option must be @name value"),
        );
        return prompt_result::PROMPT_CLOSE;
    }
    copy = xstrndup(s, namelen);
    name = options_match(copy, &raw mut array_key, &raw mut ambiguous);
    free(copy as *mut ::core::ffi::c_void);
    if name.is_null()
        || *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int
        || !array_key.is_null()
    {
        what = if (*item).option_type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0 {
            b"hook\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"option\0".as_ptr() as *const ::core::ffi::c_char
        };
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| {
                message.bytes(b"User ");
                message.c_str(what);
                message.bytes(b" name must start with @");
            },
        );
        free(name as *mut ::core::ffi::c_void);
        free(array_key as *mut ::core::ffi::c_void);
        return prompt_result::PROMPT_CLOSE;
    }
    options_set_string(
        (*item).oo,
        name,
        0 as ::core::ffi::c_int,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
    if (*item).option_type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0 {
        hooks_add_event(name);
    }
    options_push_changes(name);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
    free(name as *mut ::core::ffi::c_void);
    free(array_key as *mut ::core::ffi::c_void);
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_option(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut scope: window_customize_scope,
    mut oo: *mut options,
    mut r#type: window_customize_option_type,
) {
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut what: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    what = if r#type.0 == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS.0 {
        b"hook\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b"option\0".as_ptr() as *const ::core::ffi::c_char
    };
    xasprintf(
        &raw mut prompt,
        b"New user %s: \0".as_ptr() as *const ::core::ffi::c_char,
        what,
    );
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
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
        Some(
            window_customize_add_option_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(
            window_customize_free_item_callback
                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
        ),
        new_item as *mut ::core::ffi::c_void,
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_add_environment_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    if *s as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
        if *s.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
            || !(strchr(
                s.offset(1 as ::core::ffi::c_int as isize),
                '=' as ::core::ffi::c_int,
            ) as *const ::core::ffi::c_char)
                .is_null()
        {
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| {
                    message.bytes(b"Bad environment variable: ");
                    message.c_str(s);
                },
            );
            return prompt_result::PROMPT_CLOSE;
        }
        environment::clear_value((*item).environ, s.offset(1 as ::core::ffi::c_int as isize));
    } else {
        value = strchr(s, '=' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
        if value.is_null() || value == s {
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| message.bytes(b"Environment variable must be NAME=value"),
            );
            return prompt_result::PROMPT_CLOSE;
        }
        name = xstrdup(s);
        *name.offset(strcspn(name, b"=\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
            '\0' as ::core::ffi::c_char;
        environment::set_value(
            (*item).environ,
            name,
            value.offset(1 as ::core::ffi::c_int as isize),
            0 as ::core::ffi::c_int,
        );
        free(name as *mut ::core::ffi::c_void);
    }
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_environment(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut scope: window_customize_scope,
    mut env: *mut environ,
) {
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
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
        Some(
            window_customize_add_environment_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(
            window_customize_free_item_callback
                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
        ),
        new_item as *mut ::core::ffi::c_void,
    );
}
unsafe extern "C" fn window_customize_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ed: *mut window_customize_editdata = arg as *mut window_customize_editdata;
    let mut item: *mut window_customize_itemdata = (*ed).item;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut data: *mut window_customize_modedata =
        ::core::ptr::null_mut::<window_customize_modedata>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    wp = window_pane_find_by_id(PaneId::new((*ed).wp_id));
    if !wp.is_null() {
        wme = (*wp).modes.tqh_first;
        if !wme.is_null()
            && (*wme).mode
                == &raw const window_customize_mode as *const crate::mux::window::window_mode
        {
            data = (*wme).data as *mut window_customize_modedata;
            if std::ptr::addr_eq((*data).editor, (*ed).editor) {
                (*data).editor = ::core::ptr::null_mut::<spawn_editor_state>();
                (*data).edit = ::core::ptr::null_mut::<window_customize_editdata>();
            }
        }
    }
    if buf.is_null() || len == 0 as size_t || data.is_null() || (*data).dead != 0 {
        free(buf as *mut ::core::ffi::c_void);
        window_customize_finish_edit(ed);
        return;
    }
    if *buf.offset(len.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
        == '\n' as ::core::ffi::c_int
    {
        len = len.wrapping_sub(1);
    }
    value = xmalloc(len.wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
    memcpy(
        value as *mut ::core::ffi::c_void,
        buf as *const ::core::ffi::c_void,
        len,
    );
    *value.offset(len as isize) = '\0' as ::core::ffi::c_char;
    free(buf as *mut ::core::ffi::c_void);
    '_out: {
        match (*ed).edit_type {
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION => {
                if window_customize_option_editable(data, item) != 0
                    && window_customize_set_option_value(item, value, &raw mut cause)
                        != 0 as ::core::ffi::c_int
                {
                    free(cause as *mut ::core::ffi::c_void);
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND => {
                if window_customize_set_command_value(item, value, &raw mut cause)
                    != 0 as ::core::ffi::c_int
                {
                    free(cause as *mut ::core::ffi::c_void);
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE => {
                if window_customize_set_note_value(item, value) != 0 as ::core::ffi::c_int {
                    break '_out;
                }
            }
            window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT => {
                if window_customize_check_item(
                    data,
                    item,
                    ::core::ptr::null_mut::<cmd_find_state>(),
                ) == 0
                {
                    break '_out;
                } else {
                    window_customize_set_environment_value(item, value);
                }
            }
            _ => {}
        }
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        (*wp).flags |= PANE_REDRAW;
    }
    free(value as *mut ::core::ffi::c_void);
    window_customize_finish_edit(ed);
}
unsafe extern "C" fn window_customize_start_edit(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
    mut c: *mut client,
) {
    let mut ed: *mut window_customize_editdata =
        ::core::ptr::null_mut::<window_customize_editdata>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let value: CString;
    let mut len: size_t = 0;
    let mut edit_type: window_customize_edit_type =
        window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION;
    if !(*data).editor.is_null() || item.is_null() {
        return;
    }
    if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0 {
        if window_customize_option_editable(data, item) == 0 {
            return;
        }
        o = options_get((*item).oo, (*item).name);
        if o.is_null() {
            return;
        }
        value = options_to_string(o, (*item).array_key, 0 as ::core::ffi::c_int);
        edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION;
        // The branches below join the same owned value, so their C producers are
        // copied and released where they are read.
    } else if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
        name = mode_tree_get_current_name((*data).data);
        if window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd)
            == 0
        {
            return;
        }
        if strcmp(name, b"Command\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            let printed = cmd_list_print((*bd).cmdlist, 0 as ::core::ffi::c_int);
            value = options_copied_string(printed);
            free(printed as *mut ::core::ffi::c_void);
            edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND;
        } else if strcmp(name, b"Note\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            if (*bd).note.is_null() {
                value = options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                value = options_copied_string((*bd).note);
            }
            edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE;
        } else {
            return;
        }
    } else if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0 {
        if window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0 {
            return;
        }
        let Some(envent) = environment::find_entry((*item).environ, (*item).name) else {
            return;
        };
        let EnvironmentValue::Value(environ_value) = envent.value() else {
            return;
        };
        value = options_copied_string(environ_value);
        edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT;
    } else {
        return;
    }
    ed = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_editdata>(),
    ) as *mut window_customize_editdata;
    (*ed).wp_id = (*(*data).wp).id.get();
    (*ed).edit_type = edit_type;
    (*ed).item = window_customize_copy_item(item);
    buf = value.as_ptr();
    len = value.as_bytes().len() as size_t;
    if len == 0 as size_t {
        buf = b"\n\0".as_ptr() as *const ::core::ffi::c_char;
        len = 1 as size_t;
    }
    (*ed).editor = spawn_editor(
        c,
        buf,
        len,
        Some(
            window_customize_edit_close_cb
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_char,
                    size_t,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        ed as *mut ::core::ffi::c_void,
    );
    if (*ed).editor.is_null() {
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
    mut global: ::core::ffi::c_int,
    mut pane: ::core::ffi::c_int,
) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut flag: ::core::ffi::c_int = 0;
    let mut scope: window_customize_scope = window_customize_scope::WINDOW_CUSTOMIZE_NONE;
    let mut choice: u_int = 0;
    let mut name: *const ::core::ffi::c_char = (*item).name;
    let mut space: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut array_key: *const ::core::ffi::c_char = (*item).array_key;
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut text: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    if item.is_null() || window_customize_check_item(data, item, &raw mut fs) == 0 {
        return;
    }
    o = options_get((*item).oo, name);
    if o.is_null() {
        return;
    }
    oe = options_table_entry(o);
    if !oe.is_null() && !(*oe).scope & OPTIONS_TABLE_PANE != 0 {
        pane = 0 as ::core::ffi::c_int;
    }
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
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
        if scope.0 == (*item).scope.0 {
            oo = (*item).oo;
        } else {
            oo = window_customize_get_tree(scope, &raw mut fs);
        }
    }
    if !oe.is_null() && (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_FLAG.0 {
        flag = options_get_number(oo, name) as ::core::ffi::c_int;
        options_set_number(
            oo,
            name,
            (flag == 0) as ::core::ffi::c_int as ::core::ffi::c_longlong,
        );
    } else if !oe.is_null() && (*oe).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0 {
        choice = options_get_number(oo, name) as u_int;
        if (*(*oe)
            .choices
            .offset(choice.wrapping_add(1 as u_int) as isize))
        .is_null()
        {
            choice = 0 as u_int;
        } else {
            choice = choice.wrapping_add(1);
        }
        options_set_number(oo, name, choice as ::core::ffi::c_longlong);
    } else {
        text = window_customize_scope_text(scope, &raw mut fs);
        if *text as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            space = b", for \0".as_ptr() as *const ::core::ffi::c_char;
        } else if scope.0 != window_customize_scope::WINDOW_CUSTOMIZE_SERVER.0 {
            space = b", global\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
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
            xasprintf(
                &raw mut prompt,
                b"(%s%s%s) \0".as_ptr() as *const ::core::ffi::c_char,
                name,
                space,
                text,
            );
        }
        free(text as *mut ::core::ffi::c_void);
        let value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
        new_item = xcalloc(
            1 as size_t,
            ::core::mem::size_of::<window_customize_itemdata>(),
        ) as *mut window_customize_itemdata;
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
            Some(
                window_customize_set_option_callback
                    as unsafe extern "C" fn(
                        *mut client,
                        *mut ::core::ffi::c_void,
                        *const ::core::ffi::c_char,
                        prompt_key_result,
                    ) -> prompt_result,
            ),
            Some(
                window_customize_free_item_callback
                    as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
            ),
            new_item as *mut ::core::ffi::c_void,
        );
        free(prompt as *mut ::core::ffi::c_void);
    };
}
unsafe extern "C" fn window_customize_set_array_key_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata =
        ::core::ptr::null_mut::<window_customize_modedata>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut array_key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if item.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    data = (*item).data as *mut window_customize_modedata;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    name = (*item).name;
    array_key = (*item).array_key;
    if array_key.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    o = options_get((*item).oo, name);
    if o.is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    if !options_array_get(o, s).is_null() {
        return prompt_result::PROMPT_CLOSE;
    }
    let value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
    if options_array_set(
        o,
        s,
        value.as_ptr(),
        0 as ::core::ffi::c_int,
        &raw mut cause,
    ) != 0 as ::core::ffi::c_int
    {
        *cause = toupper(*cause as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| message.c_str(cause),
        );
        free(cause as *mut ::core::ffi::c_void);
        return prompt_result::PROMPT_CLOSE;
    } else {
        options_array_set(
            o,
            array_key,
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        );
        options_push_changes((*item).name);
        mode_tree_build((*data).data);
        mode_tree_draw((*data).data);
        (*(*data).wp).flags |= PANE_REDRAW;
        return prompt_result::PROMPT_CLOSE;
    };
}
unsafe extern "C" fn window_customize_set_array_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if item.is_null()
        || (*item).array_key.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return;
    }
    xasprintf(
        &raw mut prompt,
        b"(%s[%s]) \0".as_ptr() as *const ::core::ffi::c_char,
        (*item).name,
        (*item).array_key,
    );
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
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
        Some(
            window_customize_set_array_key_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(
            window_customize_free_item_callback
                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
        ),
        new_item as *mut ::core::ffi::c_void,
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_unset_environment(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return;
    }
    if environment::find_entry((*item).environ, (*item).name).is_none() {
        return;
    }
    if item == mode_tree_get_current((*data).data) as *mut window_customize_itemdata {
        mode_tree_up((*data).data, 0 as ::core::ffi::c_int);
    }
    environment::remove((*item).environ, (*item).name);
}
unsafe extern "C" fn window_customize_unset_option(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return;
    }
    o = options_get((*item).oo, (*item).name);
    if o.is_null() {
        return;
    }
    if !(*item).array_key.is_null()
        && item == mode_tree_get_current((*data).data) as *mut window_customize_itemdata
    {
        mode_tree_up((*data).data, 0 as ::core::ffi::c_int);
    }
    options_remove_or_default(
        o,
        (*item).array_key,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
    );
}
unsafe extern "C" fn window_customize_reset_option(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if item.is_null()
        || window_customize_check_item(data, item, ::core::ptr::null_mut::<cmd_find_state>()) == 0
    {
        return;
    }
    if !(*item).array_key.is_null() {
        return;
    }
    oo = (*item).oo;
    while !oo.is_null() {
        o = options_get_only(oo, (*item).name);
        if !o.is_null() {
            options_remove_or_default(
                o,
                ::core::ptr::null::<::core::ffi::c_char>(),
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            );
        }
        oo = options_get_parent(oo);
    }
}
unsafe extern "C" fn window_customize_set_command_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd)
            == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    pr = cmd_parse_from_string(s, ::core::ptr::null_mut::<cmd_parse_input>());
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            error = (*pr).error;
            *error = toupper(*error as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| message.c_str(error),
            );
            free(error as *mut ::core::ffi::c_void);
            return prompt_result::PROMPT_CLOSE;
        }
        cmd_parse_status::CMD_PARSE_SUCCESS | _ => {
            cmd_list_free((*bd).cmdlist);
            (*bd).cmdlist = (*pr).cmdlist;
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            (*(*data).wp).flags |= PANE_REDRAW;
            return prompt_result::PROMPT_CLOSE;
        }
    };
}
unsafe extern "C" fn window_customize_set_note_callback(
    _c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if item.is_null()
        || window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd)
            == 0
    {
        return prompt_result::PROMPT_CLOSE;
    }
    free((*bd).note as *mut ::core::ffi::c_void);
    (*bd).note = xstrdup(s);
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_set_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut key: key_code = (*item).key;
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    if item.is_null()
        || window_customize_get_key(item, ::core::ptr::null_mut::<*mut key_table>(), &raw mut bd)
            == 0
    {
        return;
    }
    s = mode_tree_get_current_name((*data).data);
    if strcmp(s, b"Repeat\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        (*bd).flags ^= KEY_BINDING_REPEAT;
    } else if strcmp(s, b"Command\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        xasprintf(
            &raw mut prompt,
            b"(%s) \0".as_ptr() as *const ::core::ffi::c_char,
            key_string_lookup_key(key, 0 as ::core::ffi::c_int),
        );
        value = cmd_list_print((*bd).cmdlist, 0 as ::core::ffi::c_int);
        new_item = xcalloc(
            1 as size_t,
            ::core::mem::size_of::<window_customize_itemdata>(),
        ) as *mut window_customize_itemdata;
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
            Some(
                window_customize_set_command_callback
                    as unsafe extern "C" fn(
                        *mut client,
                        *mut ::core::ffi::c_void,
                        *const ::core::ffi::c_char,
                        prompt_key_result,
                    ) -> prompt_result,
            ),
            Some(
                window_customize_free_item_callback
                    as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
            ),
            new_item as *mut ::core::ffi::c_void,
        );
        free(prompt as *mut ::core::ffi::c_void);
        free(value as *mut ::core::ffi::c_void);
    } else if strcmp(s, b"Note\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        xasprintf(
            &raw mut prompt,
            b"(%s) \0".as_ptr() as *const ::core::ffi::c_char,
            key_string_lookup_key(key, 0 as ::core::ffi::c_int),
        );
        new_item = xcalloc(
            1 as size_t,
            ::core::mem::size_of::<window_customize_itemdata>(),
        ) as *mut window_customize_itemdata;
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
            if (*bd).note.is_null() {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                (*bd).note
            },
            prompt_type::PROMPT_TYPE_COMMAND,
            PROMPT_NOFORMAT,
            Some(
                window_customize_set_note_callback
                    as unsafe extern "C" fn(
                        *mut client,
                        *mut ::core::ffi::c_void,
                        *const ::core::ffi::c_char,
                        prompt_key_result,
                    ) -> prompt_result,
            ),
            Some(
                window_customize_free_item_callback
                    as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
            ),
            new_item as *mut ::core::ffi::c_void,
        );
        free(prompt as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn window_customize_add_key_callback(
    mut c: *mut client,
    mut itemdata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key0: prompt_key_result,
) -> prompt_result {
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut data: *mut window_customize_modedata = (*item).data;
    let mut key: key_code = 0;
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut command: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut keystr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut keylen: size_t = 0;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    keylen = strcspn(s, b" \t\0".as_ptr() as *const ::core::ffi::c_char) as size_t;
    if keylen == 0 as size_t
        || *s.offset(keylen as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| message.bytes(b"Key binding must be key command"),
        );
        return prompt_result::PROMPT_CLOSE;
    }
    command = s.offset(keylen as isize);
    while *command as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
        || *command as ::core::ffi::c_int == '\t' as ::core::ffi::c_int
    {
        command = command.offset(1);
    }
    if *command as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| message.bytes(b"Key binding must be key command"),
        );
        return prompt_result::PROMPT_CLOSE;
    }
    keystr = xstrndup(s, keylen);
    key = key_string_lookup_string(keystr);
    if key == key_code_special::KEYC_NONE.0 as key_code
        || key == key_code_special::KEYC_UNKNOWN.0 as key_code
    {
        status_message_set(
            c,
            -1 as ::core::ffi::c_int,
            1 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
            |message| {
                message.bytes(b"Unknown key: ");
                message.c_str(keystr);
            },
        );
        free(keystr as *mut ::core::ffi::c_void);
        return prompt_result::PROMPT_CLOSE;
    }
    free(keystr as *mut ::core::ffi::c_void);
    pr = cmd_parse_from_string(command, ::core::ptr::null_mut::<cmd_parse_input>());
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            error = (*pr).error;
            *error = toupper(*error as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| message.c_str(error),
            );
            free(error as *mut ::core::ffi::c_void);
            return prompt_result::PROMPT_CLOSE;
        }
        cmd_parse_status::CMD_PARSE_SUCCESS | _ => {
            key_bindings_add(
                (*item).table,
                key,
                ::core::ptr::null::<::core::ffi::c_char>(),
                0 as ::core::ffi::c_int,
                (*pr).cmdlist,
            );
            mode_tree_build((*data).data);
            mode_tree_draw((*data).data);
            (*(*data).wp).flags |= PANE_REDRAW;
            return prompt_result::PROMPT_CLOSE;
        }
    };
}
unsafe extern "C" fn window_customize_add_key(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
    mut table: *const ::core::ffi::c_char,
) {
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    xasprintf(
        &raw mut prompt,
        b"New key in %s: \0".as_ptr() as *const ::core::ffi::c_char,
        table,
    );
    new_item = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<window_customize_itemdata>(),
    ) as *mut window_customize_itemdata;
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
        Some(
            window_customize_add_key_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(
            window_customize_free_item_callback
                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
        ),
        new_item as *mut ::core::ffi::c_void,
    );
    free(prompt as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_customize_unset_key(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut kt: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    if item == mode_tree_get_current((*data).data) as *mut window_customize_itemdata {
        mode_tree_up((*data).data, 0 as ::core::ffi::c_int);
    }
    key_bindings_remove((*kt).name, (*bd).key);
}
unsafe extern "C" fn window_customize_reset_key(
    mut data: *mut window_customize_modedata,
    mut item: *mut window_customize_itemdata,
) {
    let mut kt: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut dd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    if item.is_null() || window_customize_get_key(item, &raw mut kt, &raw mut bd) == 0 {
        return;
    }
    dd = key_bindings_get_default(kt, (*bd).key);
    if !dd.is_null() && (*bd).cmdlist == (*dd).cmdlist {
        return;
    }
    if dd.is_null() && item == mode_tree_get_current((*data).data) as *mut window_customize_itemdata
    {
        mode_tree_up((*data).data, 0 as ::core::ffi::c_int);
    }
    key_bindings_reset((*kt).name, (*bd).key);
}
unsafe extern "C" fn window_customize_change_each(
    mut modedata: *mut ::core::ffi::c_void,
    mut itemdata: *mut ::core::ffi::c_void,
    _c: *mut client,
    _key: key_code,
) {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    let mut item: *mut window_customize_itemdata = itemdata as *mut window_customize_itemdata;
    let mut r#type: window_customize_item_type = (*item).r#type;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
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
unsafe extern "C" fn window_customize_change_current_callback(
    _c: *mut client,
    mut modedata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut r#type: window_customize_item_type =
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u_char as ::core::ffi::c_int) != 'y' as ::core::ffi::c_int
        || *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        return prompt_result::PROMPT_CLOSE;
    }
    item = mode_tree_get_current((*data).data) as *mut window_customize_itemdata;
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
    (*(*data).wp).flags |= PANE_REDRAW;
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_change_tagged_callback(
    mut c: *mut client,
    mut modedata: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut data: *mut window_customize_modedata = modedata as *mut window_customize_modedata;
    if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int || (*data).dead != 0 {
        return prompt_result::PROMPT_CLOSE;
    }
    if tolower(*s.offset(0isize) as u_char as ::core::ffi::c_int) != 'y' as ::core::ffi::c_int
        || *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        return prompt_result::PROMPT_CLOSE;
    }
    mode_tree_each_tagged(
        (*data).data,
        Some(
            window_customize_change_each
                as unsafe extern "C" fn(
                    *mut ::core::ffi::c_void,
                    *mut ::core::ffi::c_void,
                    *mut client,
                    key_code,
                ) -> (),
        ),
        c,
        key_code_special::KEYC_NONE.0 as key_code,
        0 as ::core::ffi::c_int,
    );
    mode_tree_build((*data).data);
    mode_tree_draw((*data).data);
    (*(*data).wp).flags |= PANE_REDRAW;
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_customize_add_current(
    mut c: *mut client,
    mut data: *mut window_customize_modedata,
) -> ::core::ffi::c_int {
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut table: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    name = mode_tree_get_current_name((*data).data);
    if cmd_find_valid_state(&raw mut (*data).fs) != 0 {
        cmd_find_copy_state(&raw mut fs, &raw mut (*data).fs);
    } else {
        cmd_find_from_pane(&raw mut fs, (*data).wp, 0 as ::core::ffi::c_int);
    }
    if strcmp(
        name,
        b"Server Options\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SERVER,
            global_options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Session Options\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
            (*fs.s).options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Window & Pane Options\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_PANE,
            (*fs.wp).options,
            window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Session Hooks\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
            (*fs.s).options,
            window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Window & Pane Hooks\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_option(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_PANE,
            (*fs.wp).options,
            window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Global Environment\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_environment(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            global_environ,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strcmp(
        name,
        b"Session Environment\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        window_customize_add_environment(
            c,
            data,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            (*fs.s).environ,
        );
        return 1 as ::core::ffi::c_int;
    }
    if strncmp(
        name,
        b"Key Table - \0".as_ptr() as *const ::core::ffi::c_char,
        12 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        table = name.offset(12 as ::core::ffi::c_int as isize);
        window_customize_add_key(c, data, table);
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_customize_key(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_customize_modedata = (*wme).data as *mut window_customize_modedata;
    let mut item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut new_item: *mut window_customize_itemdata =
        ::core::ptr::null_mut::<window_customize_itemdata>();
    let mut finished: ::core::ffi::c_int = 0;
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tagged: u_int = 0;
    item = mode_tree_get_current((*data).data) as *mut window_customize_itemdata;
    if !(*data).editor.is_null() {
        if key == 'q' as key_code || key == '\u{1b}' as key_code || key == '\u{3}' as key_code {
            finished = 1 as ::core::ffi::c_int;
        } else {
            finished = 0 as ::core::ffi::c_int;
        }
    } else {
        finished = mode_tree_key(
            (*data).data,
            c,
            &raw mut key,
            m,
            ::core::ptr::null_mut::<u_int>(),
            ::core::ptr::null_mut::<u_int>(),
        );
        new_item = mode_tree_get_current((*data).data) as *mut window_customize_itemdata;
        if item != new_item {
            item = new_item;
        }
        match key {
            101 => {
                window_customize_start_edit(data, item, c);
            }
            97 => {
                if !(item.is_null()
                    || (*item).r#type.0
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
                    if (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0 {
                        window_customize_set_key(c, data, item);
                    } else if (*item).r#type.0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(c, data, item, 0 as ::core::ffi::c_int);
                    } else {
                        window_customize_set_option(
                            c,
                            data,
                            item,
                            0 as ::core::ffi::c_int,
                            1 as ::core::ffi::c_int,
                        );
                        options_push_changes((*item).name);
                    }
                    mode_tree_build((*data).data);
                }
            }
            119 => {
                if !(item.is_null()
                    || (*item).r#type.0
                        != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0)
                {
                    window_customize_set_option(
                        c,
                        data,
                        item,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    options_push_changes((*item).name);
                    mode_tree_build((*data).data);
                }
            }
            83 | 87 => {
                if !(item.is_null()
                    || (*item).r#type.0 == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY.0)
                {
                    if (*item).r#type.0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0
                    {
                        window_customize_set_environment(c, data, item, 1 as ::core::ffi::c_int);
                    } else {
                        window_customize_set_option(
                            c,
                            data,
                            item,
                            1 as ::core::ffi::c_int,
                            0 as ::core::ffi::c_int,
                        );
                        options_push_changes((*item).name);
                    }
                    mode_tree_build((*data).data);
                }
            }
            100 => {
                if !(item.is_null()
                    || (*item).r#type.0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION.0
                        && !(*item).array_key.is_null()
                    || (*item).r#type.0
                        == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT.0)
                {
                    xasprintf(
                        &raw mut prompt,
                        b"Reset %s to default? \0".as_ptr() as *const ::core::ffi::c_char,
                        (*item).name,
                    );
                    (*data).references += 1;
                    (*data).change = window_customize_change::WINDOW_CUSTOMIZE_RESET;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        prompt_type::PROMPT_TYPE_COMMAND,
                        PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                        Some(
                            window_customize_change_current_callback
                                as unsafe extern "C" fn(
                                    *mut client,
                                    *mut ::core::ffi::c_void,
                                    *const ::core::ffi::c_char,
                                    prompt_key_result,
                                )
                                    -> prompt_result,
                        ),
                        Some(
                            window_customize_free_callback
                                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                        ),
                        data as *mut ::core::ffi::c_void,
                    );
                    free(prompt as *mut ::core::ffi::c_void);
                }
            }
            68 => {
                tagged = mode_tree_count_tagged((*data).data);
                if tagged != 0 as u_int {
                    xasprintf(
                        &raw mut prompt,
                        b"Reset %u tagged to default? \0".as_ptr() as *const ::core::ffi::c_char,
                        tagged,
                    );
                    (*data).references += 1;
                    (*data).change = window_customize_change::WINDOW_CUSTOMIZE_RESET;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        prompt_type::PROMPT_TYPE_COMMAND,
                        PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                        Some(
                            window_customize_change_tagged_callback
                                as unsafe extern "C" fn(
                                    *mut client,
                                    *mut ::core::ffi::c_void,
                                    *const ::core::ffi::c_char,
                                    prompt_key_result,
                                )
                                    -> prompt_result,
                        ),
                        Some(
                            window_customize_free_callback
                                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                        ),
                        data as *mut ::core::ffi::c_void,
                    );
                    free(prompt as *mut ::core::ffi::c_void);
                }
            }
            117 => {
                if !item.is_null() {
                    if !(*item).array_key.is_null() {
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
                    (*data).references += 1;
                    (*data).change = window_customize_change::WINDOW_CUSTOMIZE_UNSET;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        prompt_type::PROMPT_TYPE_COMMAND,
                        PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                        Some(
                            window_customize_change_current_callback
                                as unsafe extern "C" fn(
                                    *mut client,
                                    *mut ::core::ffi::c_void,
                                    *const ::core::ffi::c_char,
                                    prompt_key_result,
                                )
                                    -> prompt_result,
                        ),
                        Some(
                            window_customize_free_callback
                                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                        ),
                        data as *mut ::core::ffi::c_void,
                    );
                    free(prompt as *mut ::core::ffi::c_void);
                }
            }
            85 => {
                tagged = mode_tree_count_tagged((*data).data);
                if tagged != 0 as u_int {
                    xasprintf(
                        &raw mut prompt,
                        b"Unset %u tagged? \0".as_ptr() as *const ::core::ffi::c_char,
                        tagged,
                    );
                    (*data).references += 1;
                    (*data).change = window_customize_change::WINDOW_CUSTOMIZE_UNSET;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        prompt_type::PROMPT_TYPE_COMMAND,
                        PROMPT_SINGLE | PROMPT_NOFORMAT | (*data).prompt_flags,
                        Some(
                            window_customize_change_tagged_callback
                                as unsafe extern "C" fn(
                                    *mut client,
                                    *mut ::core::ffi::c_void,
                                    *const ::core::ffi::c_char,
                                    prompt_key_result,
                                )
                                    -> prompt_result,
                        ),
                        Some(
                            window_customize_free_callback
                                as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                        ),
                        data as *mut ::core::ffi::c_void,
                    );
                    free(prompt as *mut ::core::ffi::c_void);
                }
            }
            72 => {
                (*data).hide_global = ((*data).hide_global == 0) as ::core::ffi::c_int;
                mode_tree_build((*data).data);
            }
            67 => {
                (*data).hide_default = ((*data).hide_default == 0) as ::core::ffi::c_int;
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
        (*wp).flags |= PANE_REDRAW;
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{
        ENVIRON_HIDDEN, environ_clear, environ_create, environ_free, environ_set, environ_unset,
        find_entry, snapshot,
    };
    use std::ffi::{CStr, CString};

    /// Environment items in customize mode carry the flags observed when the tree was
    /// built, so the tests drive the real helper with a real item instead of poking the
    /// environment map directly.
    unsafe fn environment_item(
        env: *mut environ,
        name: &CStr,
        saved_flags: ::core::ffi::c_int,
    ) -> window_customize_itemdata {
        window_customize_itemdata {
            data: ::core::ptr::null_mut(),
            r#type: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope: window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            table: ::core::ptr::null_mut(),
            key: 0 as key_code,
            oo: ::core::ptr::null_mut(),
            environ: env,
            environ_flags: saved_flags,
            name: name.as_ptr().cast_mut(),
            array_key: ::core::ptr::null_mut(),
        }
    }

    unsafe fn edited_entry(
        env: *mut environ,
        name: &CStr,
        saved_flags: ::core::ffi::c_int,
        typed: &[u8],
    ) -> (Option<Vec<u8>>, ::core::ffi::c_int) {
        let mut item = environment_item(env, name, saved_flags);
        let typed = CString::new(typed).expect("typed value carries no NUL");
        window_customize_set_environment_value(&raw mut item, typed.as_ptr());

        let entry = find_entry(env, name.as_ptr()).expect("the edit must leave an entry behind");
        let value = match entry.value() {
            EnvironmentValue::Cleared => None,
            EnvironmentValue::Value(value) => Some(CStr::from_ptr(value).to_bytes().to_vec()),
        };
        (value, entry.flags())
    }

    #[test]
    fn a_live_entry_keeps_every_flag_bit_across_an_edit() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
                formatted.bytes(b"old")
            });

            let (value, flags) = edited_entry(env, c"NAME", 0, b"new-\xfe");
            assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
            assert_eq!(flags, 0x1234);
            environ_free(env);
        }
    }

    #[test]
    fn a_live_entry_outranks_the_stale_flags_saved_on_the_item() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 0x1235, |formatted| {
                formatted.bytes(b"live")
            });

            let (value, flags) = edited_entry(env, c"NAME", 0x1234, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert_eq!(flags, 0x1235);
            environ_free(env);
        }
    }

    #[test]
    fn a_missing_entry_falls_back_to_the_flags_saved_on_the_item() {
        unsafe {
            let env = environ_create();

            let (value, flags) = edited_entry(env, c"NAME", 0x1235, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert_eq!(flags, 0x1235);
            environ_free(env);
        }
    }

    #[test]
    fn negative_saved_flags_are_not_collapsed_to_hidden() {
        unsafe {
            let env = environ_create();

            let (_, flags) = edited_entry(env, c"NAME", -7, b"typed");
            assert_eq!(flags, -7);
            environ_free(env);
        }
    }

    #[test]
    fn flags_snapshotted_for_the_tree_survive_a_later_edit() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
                formatted.bytes(b"old")
            });

            // The tree records the flags seen at build time; the entry can be gone by
            // the time the prompt callback runs, which is exactly the fallback path.
            let built = snapshot(env)
                .into_iter()
                .find(|entry| CStr::from_ptr(entry.name()) == c"NAME")
                .expect("the built tree saw the entry");
            let saved_flags = built.flags();
            environ_unset(env, c"NAME".as_ptr());

            let (value, flags) = edited_entry(env, c"NAME", saved_flags, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert_eq!(flags, 0x1234);
            environ_free(env);
        }
    }

    #[test]
    fn a_cleared_live_entry_keeps_its_flags_when_given_a_value() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
                formatted.bytes(b"old")
            });
            environ_clear(env, c"NAME".as_ptr());

            let (value, flags) = edited_entry(env, c"NAME", 0, b"typed");
            assert_eq!(value.as_deref(), Some(&b"typed"[..]));
            assert_eq!(flags, 0x1234);
            environ_free(env);
        }
    }

    #[test]
    fn hidden_entries_stay_hidden_across_an_edit() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), ENVIRON_HIDDEN, |formatted| {
                formatted.bytes(b"old")
            });

            let (_, flags) = edited_entry(env, c"NAME", 0, b"typed");
            assert_eq!(flags, ENVIRON_HIDDEN);
            environ_free(env);
        }
    }
}
