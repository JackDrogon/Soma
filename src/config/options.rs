use crate::app::log::fatal;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_set_key_table, server_client_update_theme_colours};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::platform::bytes::{build_c_string_or_fatal, try_build_c_string};
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::strtonum;

use crate::app::server::clients as server_clients;
use crate::app::server_fn::server_redraw_client;
pub use crate::command::arguments::args;
use crate::command::cmd::{cmd_list, cmd_list_free, cmd_list_print};
use crate::command::cmd_parse::{
    cmd_parse_from_string, cmd_parse_input, cmd_parse_result, cmd_parse_status,
};
use crate::config::options_table::{options_other_names, options_table};
use crate::events::hooks::hooks_monitor_free;
use crate::format::format_expand;
pub use crate::format::format_tree;
use crate::mux::layout::layout_fix_panes;
pub use crate::mux::session::session;
use crate::mux::session::{session_update_history, sessions_first, sessions_next};
pub use crate::mux::window::colour_palette;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_pane_default_cursor, window_pane_scrollbar_hide, window_pane_tree_first,
    window_pane_tree_next, windows_first, windows_next,
};
pub use crate::terminal::grid::{grid_cell, utf8_data};
use crate::terminal::style::style_set_scrollbar_style_from_option;
pub use crate::terminal::style::{
    style, style_align, style_default_type, style_list, style_range_type,
};
use crate::terminal::tty::tty_invalidate;
use crate::terminal::tty_keys::tty_keys_build;
use crate::ui::status::status_update_cache;
use crate::ui::window_border::window_set_fill_cells;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(_: *const ::core::ffi::c_char, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xvasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::VaList,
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
    unsafe fn checkshell(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn key_string_lookup_string(_: *const ::core::ffi::c_char) -> key_code;
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn alerts_reset_all();
    static mut current_time: time_t;
    unsafe fn status_timer_start_all();
    unsafe fn recalculate_sizes();
    unsafe fn input_set_buffer_size(_: size_t);
    unsafe fn colour_tostring(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn colour_fromstring(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn colour_palette_from_option(_: *mut colour_palette, _: *mut options);
    static grid_default_cell: grid_cell;
    unsafe fn redraw_invalidate_all_scenes();
    unsafe fn utf8_update_width_cache();
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn style_parse(
        _: *mut style,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn style_parse_colour(
        _: *mut style,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn style_set(_: *mut style, _: *const grid_cell);
}
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{
    __ctype_b_loc, fnmatch, free, strcasecmp, strchr, strcmp, strlen, strncmp, strsep, strstr,
};
pub use crate::platform::libc_bindings::{size_t, time_t, u_char, u_int};
use std::cmp::Ordering;
use std::collections::{BTreeMap, TryReserveError};
use std::ffi::{CStr, CString};
use std::ops::Bound;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options {
    pub tree: options_tree,
    pub parent: *mut options,
}
/// Identity-only head: entries live in `OPTIONS_TREES`, keyed by this head's
/// address, so the type must stay non-zero-sized.
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_tree {
    pub anchor: u8,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_entry {
    pub owner: *mut options,
    pub name: *const ::core::ffi::c_char,
    pub tableentry: *const options_table_entry,
    value: options_value,
    pub cached: ::core::ffi::c_int,
    pub style: style,
    pub monitor_data: *mut ::core::ffi::c_void,
    pub fire_count: u_int,
    pub fire_time: time_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
union options_value {
    pub string: *mut ::core::ffi::c_char,
    pub number: ::core::ffi::c_longlong,
    pub style: style,
    pub array: options_array,
    pub cmdlist: *mut cmd_list,
}
/// Identity-only head: entries live in `OPTIONS_ARRAY_TREES`, keyed by this head's
/// address, so the type must stay non-zero-sized.
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_array {
    pub anchor: u8,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_array_item {
    pub key: *mut ::core::ffi::c_char,
    value: options_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_table_entry {
    pub name: *const ::core::ffi::c_char,
    pub alternative_name: *const ::core::ffi::c_char,
    pub r#type: options_table_type,
    pub scope: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub minimum: u_int,
    pub maximum: u_int,
    pub choices: *mut *const ::core::ffi::c_char,
    pub default_str: *const ::core::ffi::c_char,
    pub default_num: ::core::ffi::c_longlong,
    pub default_arr: *mut *const ::core::ffi::c_char,
    pub separator: *const ::core::ffi::c_char,
    pub pattern: *const ::core::ffi::c_char,
    pub text: *const ::core::ffi::c_char,
    pub unit: *const ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct options_table_type(pub ::core::ffi::c_uint);
impl options_table_type {
    pub const OPTIONS_TABLE_STRING: Self = Self(0);
    pub const OPTIONS_TABLE_NUMBER: Self = Self(1);
    pub const OPTIONS_TABLE_KEY: Self = Self(2);
    pub const OPTIONS_TABLE_COLOUR: Self = Self(3);
    pub const OPTIONS_TABLE_FLAG: Self = Self(4);
    pub const OPTIONS_TABLE_CHOICE: Self = Self(5);
    pub const OPTIONS_TABLE_COMMAND: Self = Self(6);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_name_map {
    pub from: *const ::core::ffi::c_char,
    pub to: *const ::core::ffi::c_char,
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const PANE_CHANGED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const TTY_OPENED: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SESSION: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_PANE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_ARRAY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_STYLE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_COLOUR: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
unsafe extern "C" fn options_array_key_to_number(
    mut key: *const ::core::ffi::c_char,
    mut idx: *mut u_int,
) -> ::core::ffi::c_int {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut n: ::core::ffi::c_longlong = 0;
    if *key as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    let mut cp: *const ::core::ffi::c_char = key;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *(*__ctype_b_loc()).offset(*cp as u_char as ::core::ffi::c_int as isize)
            as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            == 0
        {
            return 0 as ::core::ffi::c_int;
        }
        cp = cp.offset(1);
    }
    n = strtonum(
        key,
        0 as ::core::ffi::c_longlong,
        UINT_MAX as ::core::ffi::c_longlong,
        &raw mut errstr,
    );
    if !errstr.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if !idx.is_null() {
        *idx = n as u_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn options_array_correct_key(
    mut key: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut idx: u_int = 0;
    let mut numeric: ::core::ffi::c_int = 0;
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    numeric = options_array_key_to_number(key, &raw mut idx);
    if numeric == -1 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if numeric == 1 as ::core::ffi::c_int {
        xasprintf(
            &raw mut out,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            idx,
        );
        return out;
    }
    return xstrdup(key);
}

#[derive(Clone, Copy)]
struct OptionsArrayKey(*const ::core::ffi::c_char);
impl PartialEq for OptionsArrayKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for OptionsArrayKey {}
impl Ord for OptionsArrayKey {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe {
            let mut i1: u_int = 0;
            let mut i2: u_int = 0;
            let n1 = options_array_key_to_number(self.0, &raw mut i1);
            let n2 = options_array_key_to_number(other.0, &raw mut i2);
            if n1 != 0 && n2 != 0 {
                return i1.cmp(&i2);
            }
            if n1 != 0 {
                return Ordering::Less;
            }
            if n2 != 0 {
                return Ordering::Greater;
            }
            strcmp(self.0, other.0).cmp(&0)
        }
    }
}
impl PartialOrd for OptionsArrayKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

static mut OPTIONS_ARRAY_TREES: BTreeMap<
    usize,
    BTreeMap<OptionsArrayKey, *mut options_array_item>,
> = BTreeMap::new();
static mut OPTIONS_ARRAY_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut OPTIONS_TREES: BTreeMap<usize, BTreeMap<CStrKey, *mut options_entry>> = BTreeMap::new();
static mut OPTIONS_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn options_array_tree_next(
    mut elm: *mut options_array_item,
) -> *mut options_array_item {
    let Some(head) = (*(&raw mut OPTIONS_ARRAY_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut OPTIONS_ARRAY_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((
            Bound::Excluded(OptionsArrayKey((*elm).key)),
            Bound::Unbounded,
        ))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_array_tree_first(
    mut head: *mut options_array,
) -> *mut options_array_item {
    let Some(tree) = (*(&raw mut OPTIONS_ARRAY_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = tree.values().next();
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_array_tree_insert(
    mut head: *mut options_array,
    mut elm: *mut options_array_item,
) -> *mut options_array_item {
    let tree = (*(&raw mut OPTIONS_ARRAY_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(OptionsArrayKey((*elm).key)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut OPTIONS_ARRAY_OWNER)).insert(elm as usize, head as usize);
    return ::core::ptr::null_mut::<options_array_item>();
}
unsafe extern "C" fn options_array_tree_find(
    mut head: *mut options_array,
    mut elm: *mut options_array_item,
) -> *mut options_array_item {
    return (*(&raw mut OPTIONS_ARRAY_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&OptionsArrayKey((*elm).key)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_array_tree_remove(
    mut head: *mut options_array,
    mut elm: *mut options_array_item,
) -> *mut options_array_item {
    (*(&raw mut OPTIONS_ARRAY_OWNER)).remove(&(elm as usize));
    let trees = &raw mut OPTIONS_ARRAY_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&OptionsArrayKey((*elm).key));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn options_tree_find(
    mut head: *mut options_tree,
    mut elm: *mut options_entry,
) -> *mut options_entry {
    return (*(&raw mut OPTIONS_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&CStrKey((*elm).name)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_tree_next(mut elm: *mut options_entry) -> *mut options_entry {
    let Some(head) = (*(&raw mut OPTIONS_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut OPTIONS_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_tree_first(mut head: *mut options_tree) -> *mut options_entry {
    let Some(tree) = (*(&raw mut OPTIONS_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = tree.values().next();
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn options_tree_insert(
    mut head: *mut options_tree,
    mut elm: *mut options_entry,
) -> *mut options_entry {
    let tree = (*(&raw mut OPTIONS_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut OPTIONS_OWNER)).insert(elm as usize, head as usize);
    return ::core::ptr::null_mut::<options_entry>();
}
unsafe extern "C" fn options_tree_remove(
    mut head: *mut options_tree,
    mut elm: *mut options_entry,
) -> *mut options_entry {
    (*(&raw mut OPTIONS_OWNER)).remove(&(elm as usize));
    let trees = &raw mut OPTIONS_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&CStrKey((*elm).name));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn options_map_name(
    mut name: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut map: *const options_name_map = ::core::ptr::null::<options_name_map>();
    map = &raw const options_other_names as *const options_name_map;
    while !(*map).from.is_null() {
        if strcmp((*map).from, name) == 0 as ::core::ffi::c_int {
            return (*map).to;
        }
        map = map.offset(1);
    }
    return name;
}
unsafe extern "C" fn options_parent_table_entry(
    mut oo: *mut options,
    mut s: *const ::core::ffi::c_char,
) -> *const options_table_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if (*oo).parent.is_null() {
        fatalx(
            b"no parent options for %s\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
    }
    o = options_get((*oo).parent, s) as *mut options_entry;
    if o.is_null() {
        fatalx(
            b"%s not in parent options\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
    }
    return (*o).tableentry;
}
unsafe extern "C" fn options_value_free(mut o: *mut options_entry, mut ov: *mut options_value) {
    if (*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0
    {
        free((*ov).string as *mut ::core::ffi::c_void);
    }
    if !(*o).tableentry.is_null()
        && (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COMMAND.0
        && !(*ov).cmdlist.is_null()
    {
        cmd_list_free((*ov).cmdlist);
    }
}
/// One finished option string, or the process end C reported for the allocation
/// it refused.
///
/// The diagnostic belongs to the branch that would have allocated: a copied
/// value failed under `xstrdup`, a formatted number under `xvasprintf`. There is
/// no partial option value worth showing, so neither is recoverable here.
fn options_owned_string(built: Result<Vec<u8>, TryReserveError>, diagnostic: &CStr) -> CString {
    let message = built.unwrap_or_else(|_| unsafe { fatal(diagnostic.as_ptr()) });
    CString::from_vec_with_nul(message)
        .expect("try_build_c_string ends the message at its first NUL")
}

/// Copies a NUL-terminated string into the owned representation option text
/// uses, the old `xstrdup`.
///
/// Consumers that have to join that representation from a source of their own,
/// such as an empty value C also spelled `xstrdup("")`, come through here too.
///
/// # Safety
/// `value` must point at a NUL-terminated string valid for this call.
pub(crate) unsafe fn options_copied_string(value: *const ::core::ffi::c_char) -> CString {
    options_owned_string(
        try_build_c_string(|message| message.c_str(value)),
        c"xstrdup",
    )
}

/// One option number, the old `xasprintf("%lld")`.
fn options_number_string(number: ::core::ffi::c_longlong) -> CString {
    options_owned_string(
        try_build_c_string(|message| write!(message, "{number}")),
        c"xvasprintf",
    )
}

/// One stored value rendered as text, owned by the caller.
unsafe fn options_value_to_string(
    mut o: *mut options_entry,
    mut ov: *mut options_value,
    mut numeric: ::core::ffi::c_int,
) -> CString {
    if !(*o).tableentry.is_null()
        && (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COMMAND.0
    {
        // `cmd_list_print` is still a C producer, so its allocation is copied
        // into the owned value and released at this boundary rather than
        // travelling any further.
        let printed = cmd_list_print((*ov).cmdlist, 0 as ::core::ffi::c_int);
        let value = options_copied_string(printed);
        free(printed as *mut ::core::ffi::c_void);
        return value;
    }
    if !(*o).tableentry.is_null()
        && ((*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_NUMBER.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_KEY.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COLOUR.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_FLAG.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0)
    {
        return match (*(*o).tableentry).r#type {
            options_table_type::OPTIONS_TABLE_NUMBER => options_number_string((*ov).number),
            options_table_type::OPTIONS_TABLE_KEY => options_copied_string(key_string_lookup_key(
                (*ov).number as key_code,
                0 as ::core::ffi::c_int,
            )),
            options_table_type::OPTIONS_TABLE_COLOUR => {
                options_copied_string(colour_tostring((*ov).number as ::core::ffi::c_int))
            }
            options_table_type::OPTIONS_TABLE_FLAG => {
                if numeric != 0 {
                    options_number_string((*ov).number)
                } else {
                    options_copied_string(if (*ov).number != 0 {
                        b"on\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        b"off\0".as_ptr() as *const ::core::ffi::c_char
                    })
                }
            }
            options_table_type::OPTIONS_TABLE_CHOICE => {
                options_copied_string(*(*(*o).tableentry).choices.offset((*ov).number as isize))
            }
            _ => {
                fatalx(b"not a number option type\0".as_ptr() as *const ::core::ffi::c_char);
            }
        };
    }
    if (*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0
    {
        return options_copied_string((*ov).string);
    }
    return options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_create(mut parent: *mut options) -> *mut options {
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    oo = xcalloc(1 as size_t, ::core::mem::size_of::<options>()) as *mut options;
    (*oo).tree.anchor = 0;
    (*oo).parent = parent;
    return oo;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_free(mut oo: *mut options) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut tmp: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_tree_first(&raw mut (*oo).tree);
    while !o.is_null() && {
        tmp = options_tree_next(o);
        1 as ::core::ffi::c_int != 0
    } {
        options_remove(o);
        o = tmp;
    }
    free(oo as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_parent(mut oo: *mut options) -> *mut options {
    return (*oo).parent;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_set_parent(mut oo: *mut options, mut parent: *mut options) {
    (*oo).parent = parent;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_first(mut oo: *mut options) -> *mut options_entry {
    return options_tree_first(&raw mut (*oo).tree);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_next(mut o: *mut options_entry) -> *mut options_entry {
    return options_tree_next(o);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_only(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> *mut options_entry {
    let mut o: options_entry = options_entry {
        owner: ::core::ptr::null_mut::<options>(),
        name: name,
        tableentry: ::core::ptr::null::<options_table_entry>(),
        value: options_value {
            string: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        },
        cached: 0,
        style: style {
            gc: grid_cell {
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
            },
            ignore: 0,
            dim: 0,
            fill: 0,
            align: style_align::STYLE_ALIGN_DEFAULT,
            list: style_list::STYLE_LIST_OFF,
            range_type: style_range_type::STYLE_RANGE_NONE,
            range_argument: 0,
            range_string: [0; 16],
            width: 0,
            width_percentage: 0,
            pad: 0,
            default_type: style_default_type::STYLE_DEFAULT_BASE,
            link: 0,
        },
        monitor_data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        fire_count: 0,
        fire_time: 0,
    };
    let mut found: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    found = options_tree_find(&raw mut (*oo).tree, &raw mut o);
    if found.is_null() {
        o.name = options_map_name(name);
        return options_tree_find(&raw mut (*oo).tree, &raw mut o);
    }
    return found;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_get_only(oo, name) as *mut options_entry;
    while o.is_null() {
        oo = (*oo).parent;
        if oo.is_null() {
            break;
        }
        o = options_get_only(oo, name) as *mut options_entry;
    }
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_empty(
    mut oo: *mut options,
    mut oe: *const options_table_entry,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_add(oo, (*oe).name);
    (*o).tableentry = oe;
    if (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        (*o).value.array.anchor = 0;
    }
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_default(
    mut oo: *mut options,
    mut oe: *const options_table_entry,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut key: [::core::ffi::c_char; 32] = [0; 32];
    let mut i: u_int = 0;
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    o = options_empty(oo, oe) as *mut options_entry;
    ov = &raw mut (*o).value;
    if (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        if (*oe).default_arr.is_null() {
            options_array_assign(
                o,
                (*oe).default_str,
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            );
            return o;
        }
        i = 0 as u_int;
        while !(*(*oe).default_arr.offset(i as isize)).is_null() {
            xsnprintf(
                &raw mut key as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                i,
            );
            options_array_set(
                o,
                &raw mut key as *mut ::core::ffi::c_char,
                *(*oe).default_arr.offset(i as isize),
                0 as ::core::ffi::c_int,
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            );
            i = i.wrapping_add(1);
        }
        return o;
    }
    match (*oe).r#type {
        options_table_type::OPTIONS_TABLE_STRING => {
            (*ov).string = xstrdup((*oe).default_str);
        }
        options_table_type::OPTIONS_TABLE_COMMAND => {
            pr = cmd_parse_from_string(
                (*oe).default_str,
                ::core::ptr::null_mut::<cmd_parse_input>(),
            );
            match (*pr).status {
                cmd_parse_status::CMD_PARSE_ERROR => {
                    free((*pr).error as *mut ::core::ffi::c_void);
                }
                cmd_parse_status::CMD_PARSE_SUCCESS => {
                    (*ov).cmdlist = (*pr).cmdlist;
                }
                _ => {}
            }
        }
        _ => {
            (*ov).number = (*oe).default_num;
        }
    }
    return o;
}
/// One table default rendered as text, owned by the caller.
///
/// A command default is its configured text, not a parsed command list, so it is
/// copied like any other string.
pub(crate) unsafe fn options_default_to_string(mut oe: *const options_table_entry) -> CString {
    match (*oe).r#type {
        options_table_type::OPTIONS_TABLE_STRING | options_table_type::OPTIONS_TABLE_COMMAND => {
            options_copied_string((*oe).default_str)
        }
        options_table_type::OPTIONS_TABLE_NUMBER => options_number_string((*oe).default_num),
        options_table_type::OPTIONS_TABLE_KEY => options_copied_string(key_string_lookup_key(
            (*oe).default_num as key_code,
            0 as ::core::ffi::c_int,
        )),
        options_table_type::OPTIONS_TABLE_COLOUR => {
            options_copied_string(colour_tostring((*oe).default_num as ::core::ffi::c_int))
        }
        options_table_type::OPTIONS_TABLE_FLAG => {
            options_copied_string(if (*oe).default_num != 0 {
                b"on\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"off\0".as_ptr() as *const ::core::ffi::c_char
            })
        }
        options_table_type::OPTIONS_TABLE_CHOICE => {
            options_copied_string(*(*oe).choices.offset((*oe).default_num as isize))
        }
        _ => {
            fatalx(b"unknown option type\0".as_ptr() as *const ::core::ffi::c_char);
        }
    }
}
unsafe extern "C" fn options_add(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_get_only(oo, name) as *mut options_entry;
    if !o.is_null() {
        options_remove(o);
    }
    o = xcalloc(1 as size_t, ::core::mem::size_of::<options_entry>()) as *mut options_entry;
    (*o).owner = oo as *mut options;
    (*o).name = xstrdup(name);
    options_tree_insert(&raw mut (*oo).tree, o);
    return o;
}
unsafe extern "C" fn options_remove(mut o: *mut options_entry) {
    let mut oo: *mut options = (*o).owner;
    if !(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        options_array_clear(o);
    } else {
        options_value_free(o, &raw mut (*o).value);
    }
    if !(*o).monitor_data.is_null() {
        hooks_monitor_free((*o).monitor_data);
    }
    options_tree_remove(&raw mut (*oo).tree, o);
    free((*o).name as *mut ::core::ffi::c_void);
    free(o as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_name(mut o: *mut options_entry) -> *const ::core::ffi::c_char {
    return (*o).name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_owner(mut o: *mut options_entry) -> *mut options {
    return (*o).owner;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_monitor_data(
    mut o: *mut options_entry,
) -> *mut ::core::ffi::c_void {
    return (*o).monitor_data;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_set_monitor_data(
    mut o: *mut options_entry,
    mut data: *mut ::core::ffi::c_void,
) {
    (*o).monitor_data = data;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_hook_fired(mut o: *mut options_entry) {
    (*o).fire_count = (*o).fire_count.wrapping_add(1);
    (*o).fire_time = current_time;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_fire_count(mut o: *mut options_entry) -> u_int {
    return (*o).fire_count;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_fire_time(mut o: *mut options_entry) -> time_t {
    return (*o).fire_time;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_table_entry(
    mut o: *mut options_entry,
) -> *const options_table_entry {
    return (*o).tableentry;
}
unsafe extern "C" fn options_array_item(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
) -> *mut options_array_item {
    let mut a: options_array_item = options_array_item {
        key: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        value: options_value {
            string: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        },
    };
    a.key = key as *mut ::core::ffi::c_char;
    return options_array_tree_find(&raw mut (*o).value.array, &raw mut a);
}
unsafe extern "C" fn options_array_new(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
) -> *mut options_array_item {
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    a = xcalloc(1 as size_t, ::core::mem::size_of::<options_array_item>())
        as *mut options_array_item;
    (*a).key = xstrdup(key);
    options_array_tree_insert(&raw mut (*o).value.array, a);
    return a;
}
unsafe extern "C" fn options_array_free(mut o: *mut options_entry, mut a: *mut options_array_item) {
    options_value_free(o, &raw mut (*a).value);
    options_array_tree_remove(&raw mut (*o).value.array, a);
    free((*a).key as *mut ::core::ffi::c_void);
    free(a as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_clear(mut o: *mut options_entry) {
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut a1: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    if !(!(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        return;
    }
    a = options_array_tree_first(&raw mut (*o).value.array);
    while !a.is_null() && {
        a1 = options_array_tree_next(a);
        1 as ::core::ffi::c_int != 0
    } {
        options_array_free(o, a);
        a = a1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_get(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
) -> *mut options_array_item {
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut new_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !(!(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        return ::core::ptr::null_mut::<options_array_item>();
    }
    new_key = options_array_correct_key(key);
    if new_key.is_null() {
        return ::core::ptr::null_mut::<options_array_item>();
    }
    a = options_array_item(o, new_key);
    free(new_key as *mut ::core::ffi::c_void);
    return a;
}
/// Looks up one array item by numeric index.
///
/// Every caller formatted `"%u"`. The decimal key is built first, then handed
/// to [`options_array_get`], so key correction, array validation and null
/// results stay on that path. The key is always digits: `u32` Display matches
/// C `%u`. A refused allocation is fatal the way `xvasprintf` was.
/// NULL means the index is missing. The pointer is the item handle.
pub(crate) unsafe fn options_array_get_index(
    o: *mut options_entry,
    index: u_int,
) -> *mut options_array_item {
    let key = build_c_string_or_fatal(|writer| write!(writer, "{index}"));
    options_array_get(o, key.as_ptr())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_set(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
    mut value: *const ::core::ffi::c_char,
    mut append: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut new: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut number: ::core::ffi::c_longlong = 0;
    if !(!(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        if !cause.is_null() {
            *cause = xstrdup(b"not an array\0".as_ptr() as *const ::core::ffi::c_char);
        }
        return -1 as ::core::ffi::c_int;
    }
    new_key = options_array_correct_key(key);
    if new_key.is_null() {
        if !cause.is_null() {
            xasprintf(
                cause,
                b"bad array key: %s\0".as_ptr() as *const ::core::ffi::c_char,
                key,
            );
        }
        return -1 as ::core::ffi::c_int;
    }
    if value.is_null() {
        a = options_array_item(o, new_key);
        if !a.is_null() {
            options_array_free(o, a);
        }
        free(new_key as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if !(*o).tableentry.is_null()
        && (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COMMAND.0
    {
        pr = cmd_parse_from_string(value, ::core::ptr::null_mut::<cmd_parse_input>());
        match (*pr).status {
            cmd_parse_status::CMD_PARSE_ERROR => {
                if !cause.is_null() {
                    *cause = (*pr).error;
                } else {
                    free((*pr).error as *mut ::core::ffi::c_void);
                }
                free(new_key as *mut ::core::ffi::c_void);
                return -1 as ::core::ffi::c_int;
            }
            cmd_parse_status::CMD_PARSE_SUCCESS | _ => {}
        }
        a = options_array_item(o, new_key);
        if a.is_null() {
            a = options_array_new(o, new_key);
        } else {
            options_value_free(o, &raw mut (*a).value);
        }
        (*a).value.cmdlist = (*pr).cmdlist;
        free(new_key as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if (*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0
    {
        a = options_array_item(o, new_key);
        if !a.is_null() && append != 0 {
            xasprintf(
                &raw mut new,
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                (*a).value.string,
                value,
            );
        } else {
            new = xstrdup(value);
        }
        if a.is_null() {
            a = options_array_new(o, new_key);
        } else {
            options_value_free(o, &raw mut (*a).value);
        }
        (*a).value.string = new;
        free(new_key as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COLOUR.0 {
        number = colour_fromstring(value) as ::core::ffi::c_longlong;
        if number == -1 as ::core::ffi::c_longlong {
            xasprintf(
                cause,
                b"bad colour: %s\0".as_ptr() as *const ::core::ffi::c_char,
                value,
            );
            free(new_key as *mut ::core::ffi::c_void);
            return -1 as ::core::ffi::c_int;
        }
        a = options_array_item(o, new_key);
        if a.is_null() {
            a = options_array_new(o, new_key);
        } else {
            options_value_free(o, &raw mut (*a).value);
        }
        (*a).value.number = number;
        free(new_key as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if !cause.is_null() {
        *cause = xstrdup(b"wrong array type\0".as_ptr() as *const ::core::ffi::c_char);
    }
    free(new_key as *mut ::core::ffi::c_void);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_assign(
    mut o: *mut options_entry,
    mut s: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut separator: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut string: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: [::core::ffi::c_char; 32] = [0; 32];
    let mut i: u_int = 0;
    separator = (*(*o).tableentry).separator;
    if separator.is_null() {
        separator = b" ,\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *separator as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            return 0 as ::core::ffi::c_int;
        }
        i = 0 as u_int;
        while i < UINT_MAX {
            if options_array_get_index(o, i).is_null() {
                break;
            }
            i = i.wrapping_add(1);
        }
        xsnprintf(
            &raw mut key as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            i,
        );
        return options_array_set(
            o,
            &raw mut key as *mut ::core::ffi::c_char,
            s,
            0 as ::core::ffi::c_int,
            cause,
        );
    }
    if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    string = xstrdup(s);
    copy = string;
    loop {
        next = strsep(&raw mut string, separator);
        if next.is_null() {
            break;
        }
        if *next as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            continue;
        }
        i = 0 as u_int;
        while i < UINT_MAX {
            if options_array_get_index(o, i).is_null() {
                break;
            }
            i = i.wrapping_add(1);
        }
        if i == UINT_MAX {
            break;
        }
        xsnprintf(
            &raw mut key as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            i,
        );
        if options_array_set(
            o,
            &raw mut key as *mut ::core::ffi::c_char,
            next,
            0 as ::core::ffi::c_int,
            cause,
        ) != 0 as ::core::ffi::c_int
        {
            free(copy as *mut ::core::ffi::c_void);
            return -1 as ::core::ffi::c_int;
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_first(mut o: *mut options_entry) -> *mut options_array_item {
    if !(!(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        return ::core::ptr::null_mut::<options_array_item>();
    }
    return options_array_tree_first(&raw mut (*o).value.array);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_next(
    mut a: *mut options_array_item,
) -> *mut options_array_item {
    return options_array_tree_next(a);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_array_item_key(
    mut a: *mut options_array_item,
) -> *const ::core::ffi::c_char {
    return (*a).key;
}
/// Stored string pointer. A null pointer is a stored null, not a missing item.
pub(crate) unsafe fn options_array_item_string(
    item: *mut options_array_item,
) -> *const ::core::ffi::c_char {
    (*item).value.string
}

/// Stored number. Zero is a stored number, not a missing item.
pub(crate) unsafe fn options_array_item_number(
    item: *mut options_array_item,
) -> ::core::ffi::c_longlong {
    (*item).value.number
}

/// Stored command list. The caller already knows the item is command-typed.
pub(crate) unsafe fn options_array_item_command(item: *mut options_array_item) -> *mut cmd_list {
    (*item).value.cmdlist
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_is_array(mut o: *mut options_entry) -> ::core::ffi::c_int {
    return (!(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_is_string(mut o: *mut options_entry) -> ::core::ffi::c_int {
    return ((*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0)
        as ::core::ffi::c_int;
}
/// One option rendered as text, owned by the caller.
///
/// A whole array joins its elements in stored key order with a single space,
/// including the elements that render as nothing; a missing or unusable key
/// renders as the empty value, the way C returned `xstrdup("")`.
pub(crate) unsafe fn options_to_string(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
    mut numeric: ::core::ffi::c_int,
) -> CString {
    if !(*o).tableentry.is_null() && (*(*o).tableentry).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
        if key.is_null() {
            return options_owned_string(
                try_build_c_string(|message| {
                    let mut a = options_array_tree_first(&raw mut (*o).value.array);
                    let mut separate = false;
                    while !a.is_null() {
                        if separate {
                            message.bytes(b" ");
                        }
                        separate = true;
                        message.bytes(
                            options_value_to_string(o, &raw mut (*a).value, numeric).as_bytes(),
                        );
                        a = options_array_tree_next(a);
                    }
                }),
                c"xvasprintf",
            );
        }
        // `options_array_correct_key` is still a C producer: it owns the
        // corrected key only until the lookup is done.
        let new_key = options_array_correct_key(key);
        if new_key.is_null() {
            return options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        let a = options_array_item(o, new_key);
        free(new_key as *mut ::core::ffi::c_void);
        if a.is_null() {
            return options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        return options_value_to_string(o, &raw mut (*a).value, numeric);
    }
    return options_value_to_string(o, &raw mut (*o).value, numeric);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_parse(
    mut name: *const ::core::ffi::c_char,
    mut key: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut end: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut raw: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    *key = ::core::ptr::null_mut::<::core::ffi::c_char>();
    copy = xstrdup(name);
    cp = strchr(copy, '[' as ::core::ffi::c_int);
    if cp.is_null() {
        return copy;
    }
    end = strchr(
        cp.offset(1 as ::core::ffi::c_int as isize),
        ']' as ::core::ffi::c_int,
    );
    if end.is_null()
        || *end.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        || end == cp.offset(1 as ::core::ffi::c_int as isize)
    {
        free(copy as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    raw = xstrndup(
        cp.offset(1 as ::core::ffi::c_int as isize),
        end.offset_from(cp.offset(1 as ::core::ffi::c_int as isize)) as size_t,
    );
    new_key = options_array_correct_key(raw);
    free(raw as *mut ::core::ffi::c_void);
    if new_key.is_null() {
        free(copy as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    *key = new_key;
    *cp = '\0' as ::core::ffi::c_char;
    return copy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_parse_get(
    mut oo: *mut options,
    mut s: *const ::core::ffi::c_char,
    mut key: *mut *mut ::core::ffi::c_char,
    mut only: ::core::ffi::c_int,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    name = options_parse(s, key);
    if name.is_null() {
        return ::core::ptr::null_mut::<options_entry>();
    }
    if only != 0 {
        o = options_get_only(oo, name) as *mut options_entry;
    } else {
        o = options_get(oo, name) as *mut options_entry;
    }
    free(name as *mut ::core::ffi::c_void);
    if o.is_null() {
        free(*key as *mut ::core::ffi::c_void);
        *key = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_search(
    mut name: *const ::core::ffi::c_char,
) -> *const options_table_entry {
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if strcmp((*oe).name, name) == 0 as ::core::ffi::c_int {
            return oe;
        }
        oe = oe.offset(1);
    }
    return ::core::ptr::null::<options_table_entry>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_match(
    mut s: *const ::core::ffi::c_char,
    mut key: *mut *mut ::core::ffi::c_char,
    mut ambiguous: *mut ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut found: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut parsed: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut namelen: size_t = 0;
    parsed = options_parse(s, key);
    if parsed.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if *parsed as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        *ambiguous = 0 as ::core::ffi::c_int;
        return parsed;
    }
    name = options_map_name(parsed);
    namelen = strlen(name);
    found = ::core::ptr::null::<options_table_entry>();
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if strcmp((*oe).name, name) == 0 as ::core::ffi::c_int {
            found = oe;
            break;
        } else {
            if strncmp((*oe).name, name, namelen) == 0 as ::core::ffi::c_int {
                if !found.is_null() {
                    *ambiguous = 1 as ::core::ffi::c_int;
                    free(parsed as *mut ::core::ffi::c_void);
                    free(*key as *mut ::core::ffi::c_void);
                    *key = ::core::ptr::null_mut::<::core::ffi::c_char>();
                    return ::core::ptr::null_mut::<::core::ffi::c_char>();
                }
                found = oe;
            }
            oe = oe.offset(1);
        }
    }
    free(parsed as *mut ::core::ffi::c_void);
    if found.is_null() {
        *ambiguous = 0 as ::core::ffi::c_int;
        free(*key as *mut ::core::ffi::c_void);
        *key = ::core::ptr::null_mut::<::core::ffi::c_char>();
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    return xstrdup((*found).name);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_match_get(
    mut oo: *mut options,
    mut s: *const ::core::ffi::c_char,
    mut key: *mut *mut ::core::ffi::c_char,
    mut only: ::core::ffi::c_int,
    mut ambiguous: *mut ::core::ffi::c_int,
) -> *mut options_entry {
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    name = options_match(s, key, ambiguous);
    if name.is_null() {
        return ::core::ptr::null_mut::<options_entry>();
    }
    *ambiguous = 0 as ::core::ffi::c_int;
    if only != 0 {
        o = options_get_only(oo, name) as *mut options_entry;
    } else {
        o = options_get(oo, name) as *mut options_entry;
    }
    free(name as *mut ::core::ffi::c_void);
    if o.is_null() {
        free(*key as *mut ::core::ffi::c_void);
        *key = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_string(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_get(oo, name) as *mut options_entry;
    if o.is_null() {
        fatalx(
            b"missing option %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    if !((*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0)
    {
        fatalx(
            b"option %s is not a string\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    return (*o).value.string;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_number(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_get(oo, name) as *mut options_entry;
    if o.is_null() {
        fatalx(
            b"missing option %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    if !(!(*o).tableentry.is_null()
        && ((*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_NUMBER.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_KEY.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COLOUR.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_FLAG.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0))
    {
        fatalx(
            b"option %s is not a number\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    return (*o).value.number;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_get_command(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) -> *mut cmd_list {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    o = options_get(oo, name) as *mut options_entry;
    if o.is_null() {
        fatalx(
            b"missing option %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    if !(!(*o).tableentry.is_null()
        && (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COMMAND.0)
    {
        fatalx(
            b"option %s is not a command\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    return (*o).value.cmdlist;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_set_string(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut append: ::core::ffi::c_int,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut ap: ::core::ffi::VaList;
    let mut separator: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ap = c2rust_args.clone();
    xvasprintf(&raw mut s, fmt, ap.clone());
    o = options_get_only(oo, name) as *mut options_entry;
    if !o.is_null()
        && append != 0
        && ((*o).tableentry.is_null()
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0)
    {
        if *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
            separator = (*(*o).tableentry).separator;
            if separator.is_null() {
                separator = b"\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        xasprintf(
            &raw mut value,
            b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*o).value.string,
            separator,
            s,
        );
        free(s as *mut ::core::ffi::c_void);
    } else {
        value = s;
    }
    if o.is_null() && *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        o = options_add(oo, name);
    } else if o.is_null() {
        o = options_default(oo, options_parent_table_entry(oo, name)) as *mut options_entry;
        if o.is_null() {
            return ::core::ptr::null_mut::<options_entry>();
        }
    }
    if !((*o).tableentry.is_null()
        || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0)
    {
        fatalx(
            b"option %s is not a string\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    free((*o).value.string as *mut ::core::ffi::c_void);
    (*o).value.string = value;
    (*o).cached = 0 as ::core::ffi::c_int;
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_set_number(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut value: ::core::ffi::c_longlong,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        fatalx(
            b"user option %s must be a string\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    o = options_get_only(oo, name) as *mut options_entry;
    if o.is_null() {
        o = options_default(oo, options_parent_table_entry(oo, name)) as *mut options_entry;
        if o.is_null() {
            return ::core::ptr::null_mut::<options_entry>();
        }
    }
    if !(!(*o).tableentry.is_null()
        && ((*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_NUMBER.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_KEY.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COLOUR.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_FLAG.0
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_CHOICE.0))
    {
        fatalx(
            b"option %s is not a number\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    (*o).value.number = value;
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_set_command(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut value: *mut cmd_list,
) -> *mut options_entry {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        fatalx(
            b"user option %s must be a string\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    o = options_get_only(oo, name) as *mut options_entry;
    if o.is_null() {
        o = options_default(oo, options_parent_table_entry(oo, name)) as *mut options_entry;
        if o.is_null() {
            return ::core::ptr::null_mut::<options_entry>();
        }
    }
    if !(!(*o).tableentry.is_null()
        && (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_COMMAND.0)
    {
        fatalx(
            b"option %s is not a command\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    if !(*o).value.cmdlist.is_null() {
        cmd_list_free((*o).value.cmdlist);
    }
    (*o).value.cmdlist = value;
    return o;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_scope_from_name(
    mut args: *mut args,
    mut window: ::core::ffi::c_int,
    mut name: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
    mut oo: *mut *mut options,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut s: *mut session = (*fs).s;
    let mut wl: *mut winlink = (*fs).wl;
    let mut wp: *mut window_pane = (*fs).wp;
    let mut target: *const ::core::ffi::c_char = args_get(args, 't' as u_char);
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut scope: ::core::ffi::c_int = OPTIONS_TABLE_NONE;
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        return options_scope_from_flags(args, window, fs, oo, cause);
    }
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if strcmp((*oe).name, name) == 0 as ::core::ffi::c_int {
            break;
        }
        oe = oe.offset(1);
    }
    if (*oe).name.is_null() {
        xasprintf(
            cause,
            b"unknown option: %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return OPTIONS_TABLE_NONE;
    }
    's_198: {
        match (*oe).scope {
            OPTIONS_TABLE_SERVER => {
                *oo = global_options as *mut options;
                scope = OPTIONS_TABLE_SERVER;
                break 's_198;
            }
            OPTIONS_TABLE_SESSION => {
                if args_has(args, 'g' as u_char) != 0 {
                    *oo = global_s_options as *mut options;
                    scope = OPTIONS_TABLE_SESSION;
                } else if s.is_null() && !target.is_null() {
                    xasprintf(
                        cause,
                        b"no such session: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        target,
                    );
                } else if s.is_null() {
                    xasprintf(
                        cause,
                        b"no current session\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else {
                    *oo = (*s).options as *mut options;
                    scope = OPTIONS_TABLE_SESSION;
                }
                break 's_198;
            }
            12 => {
                if args_has(args, 'p' as u_char) != 0 {
                    if wp.is_null() && !target.is_null() {
                        xasprintf(
                            cause,
                            b"no such pane: %s\0".as_ptr() as *const ::core::ffi::c_char,
                            target,
                        );
                    } else if wp.is_null() {
                        xasprintf(
                            cause,
                            b"no current pane\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    } else {
                        *oo = (*wp).options as *mut options;
                        scope = OPTIONS_TABLE_PANE;
                    }
                    break 's_198;
                }
            }
            OPTIONS_TABLE_WINDOW => {}
            _ => {
                break 's_198;
            }
        }
        if args_has(args, 'g' as u_char) != 0 {
            *oo = global_w_options as *mut options;
            scope = OPTIONS_TABLE_WINDOW;
        } else if wl.is_null() && !target.is_null() {
            xasprintf(
                cause,
                b"no such window: %s\0".as_ptr() as *const ::core::ffi::c_char,
                target,
            );
        } else if wl.is_null() {
            xasprintf(
                cause,
                b"no current window\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else {
            *oo = (*(*wl).window).options as *mut options;
            scope = OPTIONS_TABLE_WINDOW;
        }
    }
    return scope;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_scope_from_flags(
    mut args: *mut args,
    mut window: ::core::ffi::c_int,
    mut fs: *mut cmd_find_state,
    mut oo: *mut *mut options,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut s: *mut session = (*fs).s;
    let mut wl: *mut winlink = (*fs).wl;
    let mut wp: *mut window_pane = (*fs).wp;
    let mut target: *const ::core::ffi::c_char = args_get(args, 't' as u_char);
    if args_has(args, 's' as u_char) != 0 {
        *oo = global_options as *mut options;
        return OPTIONS_TABLE_SERVER;
    }
    if args_has(args, 'p' as u_char) != 0 {
        if wp.is_null() {
            if !target.is_null() {
                xasprintf(
                    cause,
                    b"no such pane: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    target,
                );
            } else {
                xasprintf(
                    cause,
                    b"no current pane\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            return OPTIONS_TABLE_NONE;
        }
        *oo = (*wp).options as *mut options;
        return OPTIONS_TABLE_PANE;
    } else if window != 0 || args_has(args, 'w' as u_char) != 0 {
        if args_has(args, 'g' as u_char) != 0 {
            *oo = global_w_options as *mut options;
            return OPTIONS_TABLE_WINDOW;
        }
        if wl.is_null() {
            if !target.is_null() {
                xasprintf(
                    cause,
                    b"no such window: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    target,
                );
            } else {
                xasprintf(
                    cause,
                    b"no current window\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            return OPTIONS_TABLE_NONE;
        }
        *oo = (*(*wl).window).options as *mut options;
        return OPTIONS_TABLE_WINDOW;
    } else {
        if args_has(args, 'g' as u_char) != 0 {
            *oo = global_s_options as *mut options;
            return OPTIONS_TABLE_SESSION;
        }
        if s.is_null() {
            if !target.is_null() {
                xasprintf(
                    cause,
                    b"no such session: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    target,
                );
            } else {
                xasprintf(
                    cause,
                    b"no current session\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            return OPTIONS_TABLE_NONE;
        }
        *oo = (*s).options as *mut options;
        return OPTIONS_TABLE_SESSION;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_string_to_style(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut ft: *mut format_tree,
) -> *mut style {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut dgc: *const grid_cell = &raw const grid_default_cell;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut failed: ::core::ffi::c_int = 0;
    o = options_get(oo, name) as *mut options_entry;
    if o.is_null()
        || !((*o).tableentry.is_null()
            || (*(*o).tableentry).r#type.0 == options_table_type::OPTIONS_TABLE_STRING.0)
    {
        return ::core::ptr::null_mut::<style>();
    }
    if (*o).cached != 0 {
        return &raw mut (*o).style;
    }
    s = (*o).value.string;
    oe = (*o).tableentry;
    log_debug(
        b"%s: %s is '%s'\0".as_ptr() as *const ::core::ffi::c_char,
        b"options_string_to_style\0".as_ptr() as *const ::core::ffi::c_char,
        name,
        s,
    );
    style_set(&raw mut (*o).style, dgc);
    (*o).cached = (strstr(s, b"#{\0".as_ptr() as *const ::core::ffi::c_char)
        as *const ::core::ffi::c_char)
        .is_null() as ::core::ffi::c_int;
    if !ft.is_null() && (*o).cached == 0 {
        expanded = format_expand(ft, s);
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_COLOUR != 0 {
            failed = style_parse_colour(&raw mut (*o).style, dgc, expanded);
        } else {
            failed = style_parse(&raw mut (*o).style, dgc, expanded);
        }
        free(expanded as *mut ::core::ffi::c_void);
        if failed != 0 as ::core::ffi::c_int {
            return ::core::ptr::null_mut::<style>();
        }
    } else {
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_COLOUR != 0 {
            failed = style_parse_colour(&raw mut (*o).style, dgc, s);
        } else {
            failed = style_parse(&raw mut (*o).style, dgc, s);
        }
        if failed != 0 as ::core::ffi::c_int {
            return ::core::ptr::null_mut::<style>();
        }
    }
    return &raw mut (*o).style;
}
unsafe extern "C" fn options_from_string_check(
    mut oe: *const options_table_entry,
    mut value: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut sy: style = style {
        gc: grid_cell {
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
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    if oe.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if strcmp(
        (*oe).name,
        b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
        && checkshell(value) == 0
    {
        xasprintf(
            cause,
            b"not a suitable shell: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    if !(*oe).pattern.is_null()
        && fnmatch((*oe).pattern, value, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        xasprintf(
            cause,
            b"value is invalid: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    if (*oe).flags & OPTIONS_TABLE_IS_STYLE != 0
        && (strstr(value, b"#{\0".as_ptr() as *const ::core::ffi::c_char)
            as *const ::core::ffi::c_char)
            .is_null()
        && style_parse(&raw mut sy, &raw const grid_default_cell, value) != 0 as ::core::ffi::c_int
    {
        xasprintf(
            cause,
            b"invalid style: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    if (*oe).flags & OPTIONS_TABLE_IS_COLOUR != 0
        && (strstr(value, b"#{\0".as_ptr() as *const ::core::ffi::c_char)
            as *const ::core::ffi::c_char)
            .is_null()
        && style_parse_colour(&raw mut sy, &raw const grid_default_cell, value)
            != 0 as ::core::ffi::c_int
    {
        xasprintf(
            cause,
            b"invalid colour: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn options_from_string_flag(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut value: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut flag: ::core::ffi::c_int = 0;
    if value.is_null() || *value as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        flag = (options_get_number(oo, name) == 0) as ::core::ffi::c_int;
    } else if strcmp(value, b"1\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcasecmp(value, b"on\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        || strcasecmp(value, b"yes\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        flag = 1 as ::core::ffi::c_int;
    } else if strcmp(value, b"0\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
        || strcasecmp(value, b"off\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        || strcasecmp(value, b"no\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        flag = 0 as ::core::ffi::c_int;
    } else {
        xasprintf(
            cause,
            b"bad value: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    options_set_number(oo, name, flag as ::core::ffi::c_longlong);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_find_choice(
    mut oe: *const options_table_entry,
    mut value: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut cp: *mut *const ::core::ffi::c_char =
        ::core::ptr::null_mut::<*const ::core::ffi::c_char>();
    let mut n: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut choice: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    cp = (*oe).choices;
    while !(*cp).is_null() {
        if strcmp(*cp, value) == 0 as ::core::ffi::c_int {
            choice = n;
        }
        n += 1;
        cp = cp.offset(1);
    }
    if choice == -1 as ::core::ffi::c_int {
        xasprintf(
            cause,
            b"unknown value: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return -1 as ::core::ffi::c_int;
    }
    return choice;
}
unsafe extern "C" fn options_from_string_choice(
    mut oe: *const options_table_entry,
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut value: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut choice: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    if value.is_null() {
        choice = options_get_number(oo, name) as ::core::ffi::c_int;
        if choice < 2 as ::core::ffi::c_int {
            choice = (choice == 0) as ::core::ffi::c_int;
        }
    } else {
        choice = options_find_choice(oe, value, cause);
        if choice < 0 as ::core::ffi::c_int {
            return -1 as ::core::ffi::c_int;
        }
    }
    options_set_number(oo, name, choice as ::core::ffi::c_longlong);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_from_string(
    mut oo: *mut options,
    mut oe: *const options_table_entry,
    mut name: *const ::core::ffi::c_char,
    mut value: *const ::core::ffi::c_char,
    mut append: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut r#type: options_table_type = options_table_type::OPTIONS_TABLE_STRING;
    let mut number: ::core::ffi::c_longlong = 0;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut new: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut old: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: key_code = 0;
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    if !oe.is_null() {
        if value.is_null()
            && (*oe).r#type.0 != options_table_type::OPTIONS_TABLE_FLAG.0
            && (*oe).r#type.0 != options_table_type::OPTIONS_TABLE_CHOICE.0
        {
            xasprintf(
                cause,
                b"empty value\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return -1 as ::core::ffi::c_int;
        }
        r#type = (*oe).r#type;
    } else {
        if *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
            xasprintf(
                cause,
                b"bad option name\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return -1 as ::core::ffi::c_int;
        }
        r#type = options_table_type::OPTIONS_TABLE_STRING;
    }
    match r#type {
        options_table_type::OPTIONS_TABLE_STRING => {
            old = xstrdup(options_get_string(oo, name));
            options_set_string(
                oo,
                name,
                append,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                value,
            );
            new = options_get_string(oo, name);
            if options_from_string_check(oe, new, cause) != 0 as ::core::ffi::c_int {
                options_set_string(
                    oo,
                    name,
                    0 as ::core::ffi::c_int,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    old,
                );
                free(old as *mut ::core::ffi::c_void);
                return -1 as ::core::ffi::c_int;
            }
            free(old as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        options_table_type::OPTIONS_TABLE_NUMBER => {
            number = strtonum(
                value,
                (*oe).minimum as ::core::ffi::c_longlong,
                (*oe).maximum as ::core::ffi::c_longlong,
                &raw mut errstr,
            );
            if !errstr.is_null() {
                xasprintf(
                    cause,
                    b"value is %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    errstr,
                    value,
                );
                return -1 as ::core::ffi::c_int;
            }
            options_set_number(oo, name, number);
            return 0 as ::core::ffi::c_int;
        }
        options_table_type::OPTIONS_TABLE_KEY => {
            key = key_string_lookup_string(value);
            if key == key_code_special::KEYC_UNKNOWN.0 as key_code {
                xasprintf(
                    cause,
                    b"bad key: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    value,
                );
                return -1 as ::core::ffi::c_int;
            }
            options_set_number(oo, name, key as ::core::ffi::c_longlong);
            return 0 as ::core::ffi::c_int;
        }
        options_table_type::OPTIONS_TABLE_COLOUR => {
            number = colour_fromstring(value) as ::core::ffi::c_longlong;
            if number == -1 as ::core::ffi::c_longlong {
                xasprintf(
                    cause,
                    b"bad colour: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    value,
                );
                return -1 as ::core::ffi::c_int;
            }
            options_set_number(oo, name, number);
            return 0 as ::core::ffi::c_int;
        }
        options_table_type::OPTIONS_TABLE_FLAG => {
            return options_from_string_flag(oo, name, value, cause);
        }
        options_table_type::OPTIONS_TABLE_CHOICE => {
            return options_from_string_choice(oe, oo, name, value, cause);
        }
        options_table_type::OPTIONS_TABLE_COMMAND => {
            pr = cmd_parse_from_string(value, ::core::ptr::null_mut::<cmd_parse_input>());
            match (*pr).status {
                cmd_parse_status::CMD_PARSE_ERROR => {
                    *cause = (*pr).error;
                    return -1 as ::core::ffi::c_int;
                }
                cmd_parse_status::CMD_PARSE_SUCCESS => {
                    options_set_command(oo, name, (*pr).cmdlist);
                    return 0 as ::core::ffi::c_int;
                }
                _ => {}
            }
        }
        _ => {}
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_push_changes(mut name: *const ::core::ffi::c_char) {
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"options_push_changes\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    if strcmp(name, b"theme\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strncmp(
            name,
            b"dark-theme-\0".as_ptr() as *const ::core::ffi::c_char,
            11 as size_t,
        ) == 0 as ::core::ffi::c_int
        || strncmp(
            name,
            b"light-theme-\0".as_ptr() as *const ::core::ffi::c_char,
            12 as size_t,
        ) == 0 as ::core::ffi::c_int
    {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            server_client_update_theme_colours(r#loop);
            if (*r#loop).tty.flags & TTY_OPENED != 0 {
                tty_invalidate(&raw mut (*r#loop).tty);
            }
            server_redraw_client(r#loop);
            r#loop = (*r#loop).entry.tqe_next;
        }
    }
    if strcmp(
        name,
        b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        w = windows_first();
        while !w.is_null() {
            if !(*w).active.is_null() {
                if options_get_number((*w).options, name) != 0 {
                    (*(*w).active).flags |= PANE_CHANGED;
                }
            }
            w = windows_next(w);
        }
    }
    if strcmp(
        name,
        b"cursor-colour\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            window_pane_default_cursor(wp);
            wp = window_pane_tree_next(wp);
        }
    }
    if strcmp(
        name,
        b"cursor-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            window_pane_default_cursor(wp);
            wp = window_pane_tree_next(wp);
        }
    }
    if strcmp(
        name,
        b"fill-character\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        w = windows_first();
        while !w.is_null() {
            window_set_fill_cells(w);
            w = windows_next(w);
        }
    }
    if strcmp(name, b"key-table\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            server_client_set_key_table(r#loop, ::core::ptr::null::<::core::ffi::c_char>());
            r#loop = (*r#loop).entry.tqe_next;
        }
    }
    if strcmp(name, b"user-keys\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).tty.flags & TTY_OPENED != 0 {
                tty_keys_build(&raw mut (*r#loop).tty);
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
    }
    if strcmp(name, b"status\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"status-interval\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
    {
        status_timer_start_all();
    }
    if strcmp(name, b"status\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"status-position\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-border-indicators\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars-timeout\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars-position\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars-style\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
    {
        redraw_invalidate_all_scenes();
    }
    if strcmp(
        name,
        b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        alerts_reset_all();
    }
    if strcmp(
        name,
        b"window-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"window-active-style\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
            wp = window_pane_tree_next(wp);
        }
    }
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED;
            wp = window_pane_tree_next(wp);
        }
    }
    if strcmp(
        name,
        b"pane-colours\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            colour_palette_from_option(&raw mut (*wp).palette, (*wp).options);
            wp = window_pane_tree_next(wp);
        }
    }
    if strcmp(
        name,
        b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        || strcmp(
            name,
            b"pane-scrollbars-position\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
    {
        w = windows_first();
        while !w.is_null() {
            (*w).sb = options_get_number(
                (*w).options,
                b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char,
            ) as ::core::ffi::c_int;
            (*w).sb_pos = options_get_number(
                (*w).options,
                b"pane-scrollbars-position\0".as_ptr() as *const ::core::ffi::c_char,
            ) as ::core::ffi::c_int;
            layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
            w = windows_next(w);
        }
    }
    if strcmp(
        name,
        b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            window_pane_scrollbar_hide(wp);
            wp = window_pane_tree_next(wp);
        }
    }
    if strcmp(
        name,
        b"pane-scrollbars-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        wp = window_pane_tree_first();
        while !wp.is_null() {
            style_set_scrollbar_style_from_option(
                (*wp)
                    .model
                    .expect("scrollbar style pane missing model handle"),
                &raw mut (*wp).scrollbar_style,
                (*wp).options,
            );
            wp = window_pane_tree_next(wp);
        }
        w = windows_first();
        while !w.is_null() {
            layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
            w = windows_next(w);
        }
    }
    if strcmp(
        name,
        b"codepoint-widths\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        utf8_update_width_cache();
    }
    if strcmp(
        name,
        b"input-buffer-size\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        input_set_buffer_size(options_get_number(global_options, name) as size_t);
    }
    if strcmp(
        name,
        b"history-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        s = sessions_first();
        while !s.is_null() {
            session_update_history(s);
            s = sessions_next(s);
        }
    }
    s = sessions_first();
    while !s.is_null() {
        status_update_cache(s);
        s = sessions_next(s);
    }
    recalculate_sizes();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if !(*r#loop).session.is_null() {
            server_redraw_client(r#loop);
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn options_remove_or_default(
    mut o: *mut options_entry,
    mut key: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut oo: *mut options = (*o).owner;
    if key.is_null() {
        if !(*o).tableentry.is_null()
            && (oo == global_options || oo == global_s_options || oo == global_w_options)
        {
            options_default(oo, (*o).tableentry);
        } else {
            options_remove(o);
        }
    } else if options_array_set(
        o,
        key,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
        cause,
    ) != 0 as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}

#[cfg(test)]
mod tests {
    mod options_array_get_index {
        //! Numeric-index lookup for array options, against real `options` objects.
        //!
        //! [`super::super::options_array_get_index`] builds a `"%u"` key and then uses
        //! [`super::super::options_array_get`], so these cases cover the index contract and
        //! the array behaviour that path must not change: canonical decimal keys,
        //! holes, missing items, and a non-array entry.

        use core::ffi::c_char;
        use std::ffi::{CStr, CString};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::{global_options_guard, try_global_options_guard};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };
        use crate::platform::bytes::try_build_c_string;
        use crate::platform::libc_bindings::snprintf;

        use super::super::*;

        const CHILD_ENV: &str = "SOMA_OPTIONS_ARRAY_GET_INDEX_ALLOC_CHILD";
        const CHILD_TEST: &str =
            "config::options::tests::options_array_get_index::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-options-array-get-index-";
        const PROCEEDED: &str = "proceeded";
        const MAX_INDEX: u_int = UINT_MAX;

        fn with_string_array(body: impl FnOnce(*mut options_entry)) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                assert!(!oo.is_null(), "options_create must yield an object");
                let mut table: options_table_entry = ::core::mem::zeroed();
                table.name = c"test-array".as_ptr();
                table.r#type = options_table_type::OPTIONS_TABLE_STRING;
                table.flags = OPTIONS_TABLE_IS_ARRAY;
                let o = options_empty(oo, &raw const table);
                assert!(!o.is_null(), "options_empty must yield an array entry");
                body(o);
                options_free(oo);
            }
        }

        #[test]
        fn array_fixtures_hold_the_canonical_global_options_guard() {
            with_string_array(|_| {
                assert!(
                    try_global_options_guard().is_none(),
                    "array fixture did not hold the shared global-options guard"
                );
            });
        }

        unsafe fn set_at(o: *mut options_entry, key: &CStr, value: &CStr) {
            let rc = options_array_set(
                o,
                key.as_ptr(),
                value.as_ptr(),
                0 as ::core::ffi::c_int,
                ::core::ptr::null_mut(),
            );
            assert_eq!(rc, 0, "options_array_set {} failed", key.to_string_lossy());
        }

        unsafe fn string_at(item: *mut options_array_item) -> &'static [u8] {
            assert!(!item.is_null(), "expected an array item");
            CStr::from_ptr(options_array_item_string(item)).to_bytes()
        }

        fn c_percent_u(index: u_int) -> Vec<u8> {
            let mut buf = [0 as c_char; 32];
            let written = unsafe { snprintf(buf.as_mut_ptr(), buf.len(), c"%u".as_ptr(), index) };
            assert!(
                written > 0 && (written as usize) < buf.len(),
                "C %u for {index} did not fit"
            );
            unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec()
        }

        /// `u32` Display is the canonical `"%u"` key: digits only, no leading zeros.
        #[test]
        fn decimal_key_matches_c_percent_u_and_is_only_digits() {
            for index in [0 as u_int, 1, 10, MAX_INDEX] {
                let key =
                    try_build_c_string(|writer| write!(writer, "{index}")).expect("key must fit");
                let expected = c_percent_u(index);
                assert_eq!(&key[..key.len() - 1], expected.as_slice(), "index {index}");
                assert_eq!(*key.last().expect("NUL terminator"), 0, "index {index}");
                assert!(
                    expected.iter().all(|byte| byte.is_ascii_digit()),
                    "index {index} key {expected:?} is not all digits"
                );
            }
        }

        #[test]
        fn index_zero_and_max_return_the_stored_values() {
            with_string_array(|o| unsafe {
                set_at(o, c"0", c"zero");
                set_at(o, c"4294967295", c"max");

                assert_eq!(string_at(options_array_get_index(o, 0)), b"zero");
                assert_eq!(string_at(options_array_get_index(o, MAX_INDEX)), b"max");
            });
        }

        #[test]
        fn missing_and_hole_return_null() {
            with_string_array(|o| unsafe {
                set_at(o, c"0", c"zero");
                set_at(o, c"2", c"two");

                assert!(
                    options_array_get_index(o, 1).is_null(),
                    "a hole must not invent an item"
                );
                assert!(
                    options_array_get_index(o, 3).is_null(),
                    "a missing index must not invent an item"
                );
                assert_eq!(string_at(options_array_get_index(o, 0)), b"zero");
                assert_eq!(string_at(options_array_get_index(o, 2)), b"two");
            });
        }

        #[test]
        fn non_array_entry_returns_null() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let mut table: options_table_entry = ::core::mem::zeroed();
                table.name = c"not-array".as_ptr();
                table.r#type = options_table_type::OPTIONS_TABLE_STRING;
                let o = options_empty(oo, &raw const table);
                assert!(
                    options_array_get_index(o, 0).is_null(),
                    "a non-array entry must not be read as an array"
                );
                options_free(oo);
            }
        }

        /// Numeric keys are stored under `"%u"`. An item set as `"00"` is the same
        /// item [`options_array_get_index`] finds at 0, and the same pointer
        /// [`options_array_get`] returns for the canonical key.
        #[test]
        fn numeric_keys_are_canonical_percent_u() {
            with_string_array(|o| unsafe {
                set_at(o, c"00", c"canonical-zero");
                set_at(o, c"0000000001", c"canonical-one");

                let zero = options_array_get_index(o, 0);
                let one = options_array_get_index(o, 1);
                assert_eq!(string_at(zero), b"canonical-zero");
                assert_eq!(string_at(one), b"canonical-one");

                let via_get_zero = options_array_get(o, c"0".as_ptr());
                let via_get_one = options_array_get(o, c"1".as_ptr());
                assert_eq!(zero, via_get_zero, "index 0 must be the canonical item");
                assert_eq!(one, via_get_one, "index 1 must be the canonical item");

                for index in [0 as u_int, 1, MAX_INDEX] {
                    let key = CString::new(c_percent_u(index)).expect("%u key is digits");
                    let via_get = options_array_get(o, key.as_ptr());
                    let via_index = options_array_get_index(o, index);
                    assert_eq!(via_get, via_index, "index {index} diverged from %u get");
                }
            });
        }

        #[test]
        fn parent_pointer_is_untouched() {
            let _guard = global_options_guard();
            unsafe {
                let parent = options_create(::core::ptr::null_mut());
                let oo = options_create(parent);
                let mut table: options_table_entry = ::core::mem::zeroed();
                table.name = c"test-array".as_ptr();
                table.r#type = options_table_type::OPTIONS_TABLE_STRING;
                table.flags = OPTIONS_TABLE_IS_ARRAY;
                let o = options_empty(oo, &raw const table);
                set_at(o, c"0", c"child");

                assert_eq!((*oo).parent, parent);
                assert_eq!(string_at(options_array_get_index(o, 0)), b"child");
                assert_eq!((*oo).parent, parent, "lookup must not rewrite parent");
                assert!((*o).owner == oo, "lookup must not rewrite array owner");

                options_free(oo);
                options_free(parent);
            }
        }

        /// Missing stays a null handle. A stored null string and a stored number 0
        /// are payloads on an existing item, not sentinels for absence.
        #[test]
        fn accessors_keep_missing_null_string_and_number_zero_distinct() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let mut table: options_table_entry = ::core::mem::zeroed();
                table.name = c"test-array".as_ptr();
                table.r#type = options_table_type::OPTIONS_TABLE_STRING;
                table.flags = OPTIONS_TABLE_IS_ARRAY;
                let o = options_empty(oo, &raw const table);

                assert!(
                    options_array_get(o, c"".as_ptr()).is_null(),
                    "a bad key must stay missing"
                );

                let fresh = options_array_new(o, c"fresh".as_ptr());
                assert_eq!(options_array_get(o, c"fresh".as_ptr()), fresh);
                assert!(
                    options_array_item_string(fresh).is_null(),
                    "a stored null string is not a missing item"
                );
                assert!(
                    options_array_item_command(fresh).is_null(),
                    "a stored null command list is not a missing item"
                );

                let raw =
                    CString::from_vec_with_nul(vec![0xff, b'k', 0]).expect("raw key has one NUL");
                set_at(o, raw.as_c_str(), c"raw");
                assert_eq!(string_at(options_array_get(o, raw.as_ptr())), b"raw");

                options_free(oo);

                let oo = options_create(::core::ptr::null_mut());
                table.name = c"colour-array".as_ptr();
                table.r#type = options_table_type::OPTIONS_TABLE_COLOUR;
                let o = options_empty(oo, &raw const table);
                set_at(o, c"0", c"0");
                let zero = options_array_get_index(o, 0);
                assert!(!zero.is_null());
                assert_eq!(options_array_item_number(zero), 0);
                assert!(
                    options_array_get_index(o, 1).is_null(),
                    "a missing index must stay a null handle, not number 0"
                );
                options_free(oo);
            }
        }

        fn writer_malloc_size(index: u_int) -> usize {
            let digits = index.to_string().len();
            let mut probe = Vec::<u8>::new();
            probe
                .try_reserve(digits)
                .expect("probe reserve for the decimal key");
            probe.capacity()
        }

        fn nul_malloc_size(index: u_int) -> usize {
            let n = index.to_string().len() + 1;
            let mut probe = Vec::<u8>::new();
            probe
                .try_reserve_exact(n)
                .expect("probe reserve for the terminated key");
            probe.capacity()
        }

        #[test]
        fn writer_allocation_failure_exits_like_fatal() {
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            prove_fatal(
                "options-index-writer",
                writer_malloc_size(MAX_INDEX),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            let writer = writer_malloc_size(MAX_INDEX);
            let nul = nul_malloc_size(MAX_INDEX);
            assert_ne!(
                writer, nul,
                "writer and NUL-buffer reservations must be distinct stages"
            );
            prove_fatal(
                "options-index-nul",
                nul,
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed. The item is then found, so the fatal exits above are
        /// attributable to the injected failure rather than to the fixture.
        #[test]
        fn lookup_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("options-index-control");

            let output = run_child(
                &run_root,
                CHILD_ENV,
                CHILD_TEST,
                writer_malloc_size(MAX_INDEX),
                None,
            );
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never returned the stored item",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean options_array_get_index allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "{case} proceeded after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean options_array_get_index allocation directory");
        }

        /// Same real array for the injected failures and the control. Arm after log
        /// and fixture setup so the one-shot refusal hits the key reservation, not
        /// setup. Tiny 10/11-byte stages can match later log allocations; the
        /// interposer refuses only the first armed match, so fatal can still write.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"options-array-get-index".as_ptr());
            }

            with_string_array(|o| unsafe {
                set_at(o, c"4294967295", c"present");
                arm_interposer();
                let ov = options_array_get_index(o, MAX_INDEX);
                assert_eq!(string_at(ov), b"present");
                std::fs::write(PROCEEDED, b"1")
                    .expect("failed to record get_index allocation progress");
            });
        }
    }

    mod options_string {
        //! Rendering options as text, against real `options` objects.
        //!
        //! [`super::super::options_to_string`] and [`super::super::options_default_to_string`] now
        //! hand out an owned value, so these cases cover what the text itself has to
        //! keep: every scalar type, the signed range C printed with `%lld`, the numeric
        //! and named spellings of a flag, array joining and the empty value a missing or
        //! unusable key renders as, raw non-UTF-8 bytes, and the command boundary where
        //! a C printer still produces the text.
        //!
        //! The allocation cases at the end prove the owned value keeps C's policy: a
        //! refused reservation ends the process under the diagnostic of the branch that
        //! asked for it, and nothing partial is returned.

        use std::ffi::{CStr, CString};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::global_options_guard;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };

        use super::super::*;

        const CHILD_ENV: &str = "SOMA_OPTIONS_STRING_ALLOC_CHILD";
        const CHILD_TEST: &str = "config::options::tests::options_string::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-options-string-";
        const PROCEEDED: &str = "proceeded";

        /// The value the copy path is armed against: long enough that its reservation
        /// is not a size the fixture or the log also asks for.
        const COPY_VALUE_LEN: usize = 4099;

        /// A table entry of one type, owned by the test rather than the options table.
        fn table_entry(name: &'static CStr, r#type: options_table_type) -> options_table_entry {
            let mut table: options_table_entry = unsafe { ::core::mem::zeroed() };
            table.name = name.as_ptr();
            table.r#type = r#type;
            table
        }

        /// One entry holding `number`, rendered both ways C could ask for it.
        fn number_entry_text(
            r#type: options_table_type,
            number: ::core::ffi::c_longlong,
        ) -> (CString, CString) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let table = table_entry(c"test-number", r#type);
                let o = options_empty(oo, &raw const table);
                (*o).value.number = number;
                let plain = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                let numeric = options_to_string(o, ::core::ptr::null(), 1 as ::core::ffi::c_int);
                options_free(oo);
                (plain, numeric)
            }
        }

        /// One string entry holding `value`, rendered as text.
        fn string_entry_text(value: &[u8]) -> CString {
            let _guard = global_options_guard();
            let stored = CString::new(value).expect("stored value has no interior NUL");
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let table = table_entry(c"test-string", options_table_type::OPTIONS_TABLE_STRING);
                let o = options_empty(oo, &raw const table);
                (*o).value.string = xstrdup(stored.as_ptr());
                let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                options_free(oo);
                text
            }
        }

        /// A string array holding `elements` in the given key order, plus whatever the
        /// body asks it for.
        fn with_string_array(elements: &[(&CStr, &CStr)], body: impl FnOnce(*mut options_entry)) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let mut table =
                    table_entry(c"test-array", options_table_type::OPTIONS_TABLE_STRING);
                table.flags = OPTIONS_TABLE_IS_ARRAY;
                let o = options_empty(oo, &raw const table);
                for (key, value) in elements {
                    let rc = options_array_set(
                        o,
                        key.as_ptr(),
                        value.as_ptr(),
                        0 as ::core::ffi::c_int,
                        ::core::ptr::null_mut(),
                    );
                    assert_eq!(rc, 0, "options_array_set {} failed", key.to_string_lossy());
                }
                body(o);
                options_free(oo);
            }
        }

        #[test]
        fn scalar_types_render_the_way_c_printed_them() {
            assert_eq!(string_entry_text(b"hello").as_bytes(), b"hello");
            assert_eq!(string_entry_text(b"").as_bytes(), b"");

            let (plain, numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_NUMBER, 42);
            assert_eq!(plain.as_bytes(), b"42");
            assert_eq!(
                numeric.as_bytes(),
                b"42",
                "a number ignores the numeric request"
            );

            let (colour, _) = number_entry_text(options_table_type::OPTIONS_TABLE_COLOUR, 1);
            assert_eq!(colour.as_bytes(), b"red");
        }

        #[test]
        fn numbers_keep_the_whole_signed_range() {
            for number in [
                ::core::ffi::c_longlong::MIN,
                -1,
                0,
                ::core::ffi::c_longlong::MAX,
            ] {
                let (plain, _) =
                    number_entry_text(options_table_type::OPTIONS_TABLE_NUMBER, number);
                assert_eq!(
                    plain.as_bytes(),
                    number.to_string().as_bytes(),
                    "number {number} did not survive"
                );
            }
        }

        /// A flag is `on`/`off` by name and the stored number when the caller asks for
        /// it numerically, which is what the format tree reads.
        #[test]
        fn flags_keep_both_spellings() {
            let (off, off_numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_FLAG, 0);
            assert_eq!(off.as_bytes(), b"off");
            assert_eq!(off_numeric.as_bytes(), b"0");

            let (on, on_numeric) = number_entry_text(options_table_type::OPTIONS_TABLE_FLAG, 1);
            assert_eq!(on.as_bytes(), b"on");
            assert_eq!(on_numeric.as_bytes(), b"1");
        }

        #[test]
        fn choices_and_keys_render_their_names() {
            let _guard = global_options_guard();
            unsafe {
                let mut choices: [*const ::core::ffi::c_char; 3] =
                    [c"first".as_ptr(), c"second".as_ptr(), ::core::ptr::null()];
                let oo = options_create(::core::ptr::null_mut());
                let mut table =
                    table_entry(c"test-choice", options_table_type::OPTIONS_TABLE_CHOICE);
                table.choices = choices.as_mut_ptr();
                let o = options_empty(oo, &raw const table);
                (*o).value.number = 1;
                let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                assert_eq!(text.as_bytes(), b"second");
                options_free(oo);

                let oo = options_create(::core::ptr::null_mut());
                let table = table_entry(c"test-key", options_table_type::OPTIONS_TABLE_KEY);
                let o = options_empty(oo, &raw const table);
                (*o).value.number = 'a' as ::core::ffi::c_longlong;
                let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                assert_eq!(
                    text.as_bytes(),
                    CStr::from_ptr(key_string_lookup_key('a' as key_code, 0)).to_bytes(),
                    "a key renders through the same lookup C used"
                );
                options_free(oo);
            }
        }

        /// Raw bytes survive: an option value is not required to be UTF-8, and the
        /// owned value ends where the stored C string ended.
        #[test]
        fn non_utf8_values_are_kept_byte_for_byte() {
            let raw: &[u8] = &[0xff, 0xfe, b'x', 0x80];
            assert_eq!(string_entry_text(raw).as_bytes(), raw);
        }

        #[test]
        fn defaults_render_every_type() {
            let _guard = global_options_guard();
            unsafe {
                let mut string = table_entry(c"d-string", options_table_type::OPTIONS_TABLE_STRING);
                string.default_str = c"a default".as_ptr();
                assert_eq!(
                    options_default_to_string(&raw const string).as_bytes(),
                    b"a default"
                );

                // A command default is its configured text, not a parsed list.
                let mut command =
                    table_entry(c"d-command", options_table_type::OPTIONS_TABLE_COMMAND);
                command.default_str = c"display-message hi".as_ptr();
                assert_eq!(
                    options_default_to_string(&raw const command).as_bytes(),
                    b"display-message hi"
                );

                let mut number = table_entry(c"d-number", options_table_type::OPTIONS_TABLE_NUMBER);
                number.default_num = ::core::ffi::c_longlong::MIN;
                assert_eq!(
                    options_default_to_string(&raw const number).as_bytes(),
                    ::core::ffi::c_longlong::MIN.to_string().as_bytes()
                );

                let mut flag = table_entry(c"d-flag", options_table_type::OPTIONS_TABLE_FLAG);
                flag.default_num = 1;
                assert_eq!(options_default_to_string(&raw const flag).as_bytes(), b"on");
                flag.default_num = 0;
                assert_eq!(
                    options_default_to_string(&raw const flag).as_bytes(),
                    b"off"
                );

                let mut colour = table_entry(c"d-colour", options_table_type::OPTIONS_TABLE_COLOUR);
                colour.default_num = 1;
                assert_eq!(
                    options_default_to_string(&raw const colour).as_bytes(),
                    b"red"
                );

                let mut choices: [*const ::core::ffi::c_char; 3] =
                    [c"first".as_ptr(), c"second".as_ptr(), ::core::ptr::null()];
                let mut choice = table_entry(c"d-choice", options_table_type::OPTIONS_TABLE_CHOICE);
                choice.choices = choices.as_mut_ptr();
                choice.default_num = 0;
                assert_eq!(
                    options_default_to_string(&raw const choice).as_bytes(),
                    b"first"
                );

                let mut key = table_entry(c"d-key", options_table_type::OPTIONS_TABLE_KEY);
                key.default_num = 'a' as ::core::ffi::c_longlong;
                assert_eq!(
                    options_default_to_string(&raw const key).as_bytes(),
                    CStr::from_ptr(key_string_lookup_key('a' as key_code, 0)).to_bytes()
                );
            }
        }

        /// A command option's text still comes from the C printer, which is copied at
        /// that boundary rather than handed on.
        #[test]
        fn command_options_print_through_the_c_printer() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(::core::ptr::null_mut());
                let mut table =
                    table_entry(c"test-command", options_table_type::OPTIONS_TABLE_COMMAND);
                table.default_str = c"display-message hi".as_ptr();
                let o = options_default(oo, &raw const table);
                assert!(!o.is_null(), "options_default must yield a command entry");

                let text = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                let printed = cmd_list_print((*o).value.cmdlist, 0 as ::core::ffi::c_int);
                assert_eq!(
                    text.as_bytes(),
                    CStr::from_ptr(printed).to_bytes(),
                    "the owned value must be the printer's text"
                );
                free(printed as *mut ::core::ffi::c_void);
                options_free(oo);
            }
        }

        #[test]
        fn arrays_join_elements_with_one_space_in_key_order() {
            with_string_array(
                &[(c"0", c"zero"), (c"2", c"two"), (c"1", c"one")],
                |o| unsafe {
                    let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                    assert_eq!(joined.as_bytes(), b"zero one two");
                },
            );
        }

        /// An element that renders as nothing still takes its place in the join, so the
        /// separators keep counting the elements.
        #[test]
        fn empty_elements_keep_their_place_in_the_join() {
            with_string_array(&[(c"0", c""), (c"1", c"one"), (c"2", c"")], |o| unsafe {
                let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                assert_eq!(joined.as_bytes(), b" one ");
            });
        }

        #[test]
        fn empty_array_and_unusable_keys_render_as_the_empty_value() {
            with_string_array(&[], |o| unsafe {
                assert_eq!(
                    options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int).as_bytes(),
                    b"",
                    "an array with no elements has no text"
                );
                assert_eq!(
                    options_to_string(o, c"0".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
                    b"",
                    "a missing key has no text"
                );
                assert_eq!(
                    options_to_string(o, c"".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
                    b"",
                    "an unusable key has no text"
                );
            });

            with_string_array(&[(c"0", c"zero")], |o| unsafe {
                assert_eq!(
                    options_to_string(o, c"0".as_ptr(), 0 as ::core::ffi::c_int).as_bytes(),
                    b"zero",
                    "a present key still renders its element"
                );
            });
        }

        /// The reservation the armed case refuses, taken from the same allocator the
        /// writer uses rather than from the requested length.
        fn reservation_size(bytes: usize) -> usize {
            let mut probe = Vec::<u8>::new();
            probe.try_reserve(bytes).expect("probe reserve");
            probe.capacity()
        }

        fn terminated_reservation_size(bytes: usize) -> usize {
            let mut probe = Vec::<u8>::new();
            probe.try_reserve_exact(bytes + 1).expect("probe reserve");
            probe.capacity()
        }

        #[test]
        fn copy_allocation_failure_exits_like_xstrdup() {
            // The copied branches are the ones C reached through `xstrdup`.
            prove_fatal(
                "options-string-copy",
                reservation_size(COPY_VALUE_LEN),
                "fatal: Cannot allocate memory: xstrdup",
            );
        }

        #[test]
        fn number_allocation_failure_exits_like_xvasprintf() {
            // The formatted branches are the ones C reached through `xasprintf`.
            prove_fatal(
                "options-string-number",
                reservation_size(::core::ffi::c_longlong::MIN.to_string().len()),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        #[test]
        fn array_join_allocation_failure_exits_like_xvasprintf() {
            prove_fatal(
                "options-string-array",
                terminated_reservation_size(ARRAY_JOIN_LEN),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// Negative control: the same child and the same payloads with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the fixture.
        #[test]
        fn rendering_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("options-string-control");

            let output = run_child(
                &run_root,
                CHILD_ENV,
                CHILD_TEST,
                reservation_size(COPY_VALUE_LEN),
                None,
            );
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never rendered the options",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean options-string allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "{case} proceeded after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean options-string allocation directory");
        }

        /// Elements chosen so the joined length is distinctive, and so the join's own
        /// buffer is the reservation the array case refuses.
        const ARRAY_ELEMENT: &CStr =
            c"0123456789012345678901234567890123456789012345678901234567890123";
        const ARRAY_JOIN_LEN: usize = 64 * 3 + 2;

        /// Same real options for the injected failures and the control. Arm after the
        /// log and the fixtures are in place so the one-shot refusal hits a rendering
        /// reservation rather than setup.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"options-string".as_ptr());
            }
            // The payload itself is as long as the refused reservation, so it is built
            // before arming: only a rendering allocation may meet the injected failure.
            let payload = vec![b'v'; COPY_VALUE_LEN];
            arm_interposer();

            let copied = string_entry_text(&payload);
            assert_eq!(copied.as_bytes().len(), COPY_VALUE_LEN);

            let (number, _) = number_entry_text(
                options_table_type::OPTIONS_TABLE_NUMBER,
                ::core::ffi::c_longlong::MIN,
            );
            assert_eq!(
                number.as_bytes(),
                ::core::ffi::c_longlong::MIN.to_string().as_bytes()
            );

            with_string_array(
                &[
                    (c"0", ARRAY_ELEMENT),
                    (c"1", ARRAY_ELEMENT),
                    (c"2", ARRAY_ELEMENT),
                ],
                |o| unsafe {
                    let joined = options_to_string(o, ::core::ptr::null(), 0 as ::core::ffi::c_int);
                    assert_eq!(joined.as_bytes().len(), ARRAY_JOIN_LEN);
                },
            );

            std::fs::write(PROCEEDED, b"1").expect("failed to record options-string progress");
        }
    }
}
