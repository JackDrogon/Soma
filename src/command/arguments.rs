use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd::{cmd, cmd_entry, cmd_list};
use crate::command::cmd::{cmd_list_copy, cmd_list_first, cmd_list_free, cmd_list_print};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::{
    cmd_parse_from_string, cmd_parse_input, cmd_parse_result, cmd_parse_status,
};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::format::format_single_from_target;

use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__ctype_b_loc, free, strchr, strcspn, strlen, strtonum};
use std::collections::BTreeMap;
use std::ops::Bound;

unsafe extern "C" {
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xmemdup(_: *const ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn xrecallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_copy_state(_: *mut cmd_find_state, _: *mut cmd_find_state);
    unsafe fn cmd_log_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmd_append_argv(
        _: *mut ::core::ffi::c_int,
        _: *mut *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmd_get_source(_: *mut cmd, _: *mut *const ::core::ffi::c_char, _: *mut u_int);
    unsafe fn cmd_template_replace(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn utf8_stravis(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> size_t;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{CTypeMask as C2Rust_Unnamed, size_t, u_char, u_int};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args {
    pub tree: args_tree,
    pub count: u_int,
    pub values: *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_value {
    pub r#type: args_type,
    pub c2rust_unnamed: C2Rust_Unnamed_12,
    pub cached: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_11,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
    pub tqe_next: *mut args_value,
    pub tqe_prev: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_12 {
    pub string: *mut ::core::ffi::c_char,
    pub cmdlist: *mut cmd_list,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_type(pub ::core::ffi::c_uint);
impl args_type {
    pub const ARGS_NONE: Self = Self(0);
    pub const ARGS_STRING: Self = Self(1);
    pub const ARGS_COMMANDS: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_tree {
    pub rbh_root: *mut args_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_entry {
    pub flag: u_char,
    pub values: args_values,
    pub count: u_int,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_13,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_13 {
    pub rbe_left: *mut args_entry,
    pub rbe_right: *mut args_entry,
    pub rbe_parent: *mut args_entry,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_values {
    pub tqh_first: *mut args_value,
    pub tqh_last: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_command_state {
    pub cmdlist: *mut cmd_list,
    pub cmd: *mut ::core::ffi::c_char,
    pub pi: cmd_parse_input,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_parse_type(pub ::core::ffi::c_uint);
impl args_parse_type {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
pub type args_parse_cb = Option<
    unsafe extern "C" fn(*mut args, u_int, *mut *mut ::core::ffi::c_char) -> args_parse_type,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_parse {
    pub template: *const ::core::ffi::c_char,
    pub lower: ::core::ffi::c_int,
    pub upper: ::core::ffi::c_int,
    pub cb: args_parse_cb,
}
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_DQ, VIS_NL, VIS_OCTAL, VIS_TAB};
pub const ARGS_ENTRY_OPTIONAL_VALUE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

static mut ARGS_TREES: BTreeMap<usize, BTreeMap<u_char, *mut args_entry>> = BTreeMap::new();
static mut ARGS_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn args_tree_RB_MINMAX(
    mut head: *mut args_tree,
    mut val: ::core::ffi::c_int,
) -> *mut args_entry {
    let Some(tree) = (*(&raw mut ARGS_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn args_tree_RB_NEXT(mut elm: *mut args_entry) -> *mut args_entry {
    let Some(head) = (*(&raw mut ARGS_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut ARGS_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).flag), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn args_tree_RB_INSERT(
    mut head: *mut args_tree,
    mut elm: *mut args_entry,
) -> *mut args_entry {
    let tree = (*(&raw mut ARGS_TREES)).entry(head as usize).or_default();
    match tree.entry((*elm).flag) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut ARGS_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<args_entry>();
}
unsafe extern "C" fn args_tree_RB_FIND(
    mut head: *mut args_tree,
    mut elm: *mut args_entry,
) -> *mut args_entry {
    return (*(&raw mut ARGS_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).flag))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn args_tree_RB_REMOVE(
    mut head: *mut args_tree,
    mut elm: *mut args_entry,
) -> *mut args_entry {
    (*(&raw mut ARGS_OWNER)).remove(&(elm as usize));
    let trees = &raw mut ARGS_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).flag);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn args_find(mut args: *mut args, mut flag: u_char) -> *mut args_entry {
    let mut entry: args_entry = args_entry {
        flag: 0,
        values: args_values {
            tqh_first: ::core::ptr::null_mut::<args_value>(),
            tqh_last: ::core::ptr::null_mut::<*mut args_value>(),
        },
        count: 0,
        flags: 0,
        entry: C2Rust_Unnamed_13 {
            rbe_left: ::core::ptr::null_mut::<args_entry>(),
            rbe_right: ::core::ptr::null_mut::<args_entry>(),
            rbe_parent: ::core::ptr::null_mut::<args_entry>(),
            rbe_color: 0,
        },
    };
    entry.flag = flag;
    return args_tree_RB_FIND(&raw mut (*args).tree, &raw mut entry);
}
unsafe extern "C" fn args_copy_value(mut to: *mut args_value, mut from: *mut args_value) {
    (*to).r#type = (*from).r#type;
    match (*from).r#type {
        args_type::ARGS_COMMANDS => {
            (*to).c2rust_unnamed.cmdlist = (*from).c2rust_unnamed.cmdlist;
            (*(*to).c2rust_unnamed.cmdlist).references += 1;
        }
        args_type::ARGS_STRING => {
            (*to).c2rust_unnamed.string = xstrdup((*from).c2rust_unnamed.string);
        }
        args_type::ARGS_NONE | _ => {}
    };
}
unsafe extern "C" fn args_type_to_string(mut r#type: args_type) -> *const ::core::ffi::c_char {
    match r#type {
        args_type::ARGS_NONE => return b"NONE\0".as_ptr() as *const ::core::ffi::c_char,
        args_type::ARGS_STRING => {
            return b"STRING\0".as_ptr() as *const ::core::ffi::c_char;
        }
        args_type::ARGS_COMMANDS => {
            return b"COMMANDS\0".as_ptr() as *const ::core::ffi::c_char;
        }
        _ => {}
    }
    return b"INVALID\0".as_ptr() as *const ::core::ffi::c_char;
}
unsafe extern "C" fn args_value_as_string(
    mut value: *mut args_value,
) -> *const ::core::ffi::c_char {
    match (*value).r#type {
        args_type::ARGS_NONE => return b"\0".as_ptr() as *const ::core::ffi::c_char,
        args_type::ARGS_COMMANDS => {
            if (*value).cached.is_null() {
                (*value).cached =
                    cmd_list_print((*value).c2rust_unnamed.cmdlist, 0 as ::core::ffi::c_int);
            }
            return (*value).cached;
        }
        args_type::ARGS_STRING => return (*value).c2rust_unnamed.string,
        _ => {}
    }
    fatalx(b"unexpected argument type\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_create() -> *mut args {
    let mut args: *mut args = ::core::ptr::null_mut::<args>();
    args = xcalloc(1 as size_t, ::core::mem::size_of::<args>()) as *mut args;
    (*args).tree.rbh_root = ::core::ptr::null_mut::<args_entry>();
    return args;
}
unsafe extern "C" fn args_parse_flag_argument(
    mut values: *mut args_value,
    mut count: u_int,
    mut cause: *mut *mut ::core::ffi::c_char,
    mut args: *mut args,
    mut i: *mut u_int,
    mut string: *const ::core::ffi::c_char,
    mut flag: ::core::ffi::c_int,
    mut optional_argument: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut argument: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut new: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut r#as: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    new = xcalloc(1 as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
    if *string as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        (*new).r#type = args_type::ARGS_STRING;
        (*new).c2rust_unnamed.string = xstrdup(string);
    } else {
        if *i == count {
            argument = ::core::ptr::null_mut::<args_value>();
        } else {
            argument = values.offset(*i as isize);
            if (*argument).r#type.0 != args_type::ARGS_STRING.0 {
                xasprintf(
                    cause,
                    b"-%c argument must be a string\0".as_ptr() as *const ::core::ffi::c_char,
                    flag,
                );
                args_free_value(new);
                free(new as *mut ::core::ffi::c_void);
                return -1 as ::core::ffi::c_int;
            }
        }
        if argument.is_null() {
            args_free_value(new);
            free(new as *mut ::core::ffi::c_void);
            if optional_argument != 0 {
                log_debug(
                    b"%s: -%c (optional)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"args_parse_flag_argument\0".as_ptr() as *const ::core::ffi::c_char,
                    flag,
                );
                args_set(
                    args,
                    flag as u_char,
                    ::core::ptr::null_mut::<args_value>(),
                    ARGS_ENTRY_OPTIONAL_VALUE,
                );
                return 0 as ::core::ffi::c_int;
            }
            xasprintf(
                cause,
                b"-%c expects an argument\0".as_ptr() as *const ::core::ffi::c_char,
                flag,
            );
            return -1 as ::core::ffi::c_int;
        }
        if optional_argument != 0 && (*argument).r#type.0 == args_type::ARGS_STRING.0 {
            r#as = (*argument).c2rust_unnamed.string;
            if *r#as.offset(0isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
                && (*r#as.offset(1isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
                    || *(*__ctype_b_loc())
                        .offset(*r#as.offset(1isize) as u_char as ::core::ffi::c_int as isize)
                        as ::core::ffi::c_int
                        & C2Rust_Unnamed::_ISalpha.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                            as ::core::ffi::c_int
                        != 0)
            {
                args_free_value(new);
                free(new as *mut ::core::ffi::c_void);
                log_debug(
                    b"%s: -%c (optional)\0".as_ptr() as *const ::core::ffi::c_char,
                    b"args_parse_flag_argument\0".as_ptr() as *const ::core::ffi::c_char,
                    flag,
                );
                args_set(
                    args,
                    flag as u_char,
                    ::core::ptr::null_mut::<args_value>(),
                    ARGS_ENTRY_OPTIONAL_VALUE,
                );
                return 0 as ::core::ffi::c_int;
            }
        }
        args_copy_value(new, argument);
        *i = (*i).wrapping_add(1);
    }
    s = args_value_as_string(new);
    log_debug(
        b"%s: -%c = %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_parse_flag_argument\0".as_ptr() as *const ::core::ffi::c_char,
        flag,
        s,
    );
    args_set(args, flag as u_char, new, 0 as ::core::ffi::c_int);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn args_parse_flags(
    mut parse: *const args_parse,
    mut values: *mut args_value,
    mut count: u_int,
    mut cause: *mut *mut ::core::ffi::c_char,
    mut args: *mut args,
    mut i: *mut u_int,
) -> ::core::ffi::c_int {
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut flag: u_char = 0;
    let mut found: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut string: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut optional_argument: ::core::ffi::c_int = 0;
    value = values.offset(*i as isize);
    if (*value).r#type.0 != args_type::ARGS_STRING.0 {
        return 1 as ::core::ffi::c_int;
    }
    string = (*value).c2rust_unnamed.string;
    log_debug(
        b"%s: next %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_parse_flags\0".as_ptr() as *const ::core::ffi::c_char,
        string,
    );
    let c2rust_fresh1 = string;
    string = string.offset(1);
    if *c2rust_fresh1 as ::core::ffi::c_int != '-' as ::core::ffi::c_int
        || *string as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    *i = (*i).wrapping_add(1);
    if *string.offset(0isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
        && *string.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    loop {
        let c2rust_fresh2 = string;
        string = string.offset(1);
        flag = *c2rust_fresh2 as u_char;
        if flag as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            return 0 as ::core::ffi::c_int;
        }
        if flag as ::core::ffi::c_int == '?' as ::core::ffi::c_int {
            return -1 as ::core::ffi::c_int;
        }
        if *(*__ctype_b_loc()).offset(flag as ::core::ffi::c_int as isize) as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISalnum.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            == 0
        {
            xasprintf(
                cause,
                b"invalid flag -%c\0".as_ptr() as *const ::core::ffi::c_char,
                flag as ::core::ffi::c_int,
            );
            return -1 as ::core::ffi::c_int;
        }
        found = strchr((*parse).template, flag as ::core::ffi::c_int) as *const ::core::ffi::c_char;
        if found.is_null() {
            xasprintf(
                cause,
                b"unknown flag -%c\0".as_ptr() as *const ::core::ffi::c_char,
                flag as ::core::ffi::c_int,
            );
            return -1 as ::core::ffi::c_int;
        }
        if *found.offset(1isize) as ::core::ffi::c_int != ':' as ::core::ffi::c_int {
            log_debug(
                b"%s: -%c\0".as_ptr() as *const ::core::ffi::c_char,
                b"args_parse_flags\0".as_ptr() as *const ::core::ffi::c_char,
                flag as ::core::ffi::c_int,
            );
            args_set(
                args,
                flag,
                ::core::ptr::null_mut::<args_value>(),
                0 as ::core::ffi::c_int,
            );
        } else {
            optional_argument = (*found.offset(2isize) as ::core::ffi::c_int
                == ':' as ::core::ffi::c_int) as ::core::ffi::c_int;
            return args_parse_flag_argument(
                values,
                count,
                cause,
                args,
                i,
                string,
                flag as ::core::ffi::c_int,
                optional_argument,
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_parse(
    mut parse: *const args_parse,
    mut values: *mut args_value,
    mut count: u_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut args {
    let mut args: *mut args = ::core::ptr::null_mut::<args>();
    let mut i: u_int = 0;
    let mut r#type: args_parse_type = args_parse_type::ARGS_PARSE_INVALID;
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut new: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut stop: ::core::ffi::c_int = 0;
    if count == 0 as u_int {
        return args_create();
    }
    args = args_create() as *mut args;
    i = 1 as u_int;
    while i < count {
        stop = args_parse_flags(parse, values, count, cause, args, &raw mut i);
        if stop == -1 as ::core::ffi::c_int {
            args_free(args);
            return ::core::ptr::null_mut::<args>();
        }
        if stop == 1 as ::core::ffi::c_int {
            break;
        }
    }
    log_debug(
        b"%s: flags end at %u of %u\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_parse\0".as_ptr() as *const ::core::ffi::c_char,
        i,
        count,
    );
    if i != count {
        while i < count {
            value = values.offset(i as isize);
            s = args_value_as_string(value);
            log_debug(
                b"%s: %u = %s (type %s)\0".as_ptr() as *const ::core::ffi::c_char,
                b"args_parse\0".as_ptr() as *const ::core::ffi::c_char,
                i,
                s,
                args_type_to_string((*value).r#type),
            );
            if (*parse).cb.is_some() {
                r#type =
                    (*parse).cb.expect("non-null function pointer")(args, (*args).count, cause);
                if r#type.0 == args_parse_type::ARGS_PARSE_INVALID.0 {
                    args_free(args);
                    return ::core::ptr::null_mut::<args>();
                }
            } else {
                r#type = args_parse_type::ARGS_PARSE_STRING;
            }
            (*args).values = xrecallocarray(
                (*args).values as *mut ::core::ffi::c_void,
                (*args).count as size_t,
                (*args).count.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<args_value>(),
            ) as *mut args_value;
            let c2rust_fresh0 = (*args).count;
            (*args).count = (*args).count.wrapping_add(1);
            new = (*args).values.offset(c2rust_fresh0 as isize);
            match r#type {
                args_parse_type::ARGS_PARSE_INVALID => {
                    fatalx(b"unexpected argument type\0".as_ptr() as *const ::core::ffi::c_char);
                }
                args_parse_type::ARGS_PARSE_STRING => {
                    if (*value).r#type.0 != args_type::ARGS_STRING.0 {
                        xasprintf(
                            cause,
                            b"argument %u must be \"string\"\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            (*args).count,
                        );
                        args_free(args);
                        return ::core::ptr::null_mut::<args>();
                    }
                    args_copy_value(new, value);
                }
                args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING => {
                    args_copy_value(new, value);
                }
                args_parse_type::ARGS_PARSE_COMMANDS => {
                    if (*value).r#type.0 != args_type::ARGS_COMMANDS.0 {
                        xasprintf(
                            cause,
                            b"argument %u must be { commands }\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            (*args).count,
                        );
                        args_free(args);
                        return ::core::ptr::null_mut::<args>();
                    }
                    args_copy_value(new, value);
                }
                _ => {}
            }
            i = i.wrapping_add(1);
        }
    }
    if (*parse).lower != -1 as ::core::ffi::c_int && (*args).count < (*parse).lower as u_int {
        xasprintf(
            cause,
            b"too few arguments (need at least %u)\0".as_ptr() as *const ::core::ffi::c_char,
            (*parse).lower,
        );
        args_free(args);
        return ::core::ptr::null_mut::<args>();
    }
    if (*parse).upper != -1 as ::core::ffi::c_int && (*args).count > (*parse).upper as u_int {
        xasprintf(
            cause,
            b"too many arguments (need at most %u)\0".as_ptr() as *const ::core::ffi::c_char,
            (*parse).upper,
        );
        args_free(args);
        return ::core::ptr::null_mut::<args>();
    }
    return args;
}
unsafe extern "C" fn args_copy_copy_value(
    mut to: *mut args_value,
    mut from: *mut args_value,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: ::core::ffi::c_int = 0;
    (*to).r#type = (*from).r#type;
    match (*from).r#type {
        args_type::ARGS_STRING => {
            expanded = xstrdup((*from).c2rust_unnamed.string);
            i = 0 as ::core::ffi::c_int;
            while i < argc {
                s = cmd_template_replace(
                    expanded,
                    *argv.offset(i as isize),
                    i + 1 as ::core::ffi::c_int,
                );
                free(expanded as *mut ::core::ffi::c_void);
                expanded = s;
                i += 1;
            }
            (*to).c2rust_unnamed.string = expanded;
        }
        args_type::ARGS_COMMANDS => {
            (*to).c2rust_unnamed.cmdlist =
                cmd_list_copy((*from).c2rust_unnamed.cmdlist, argc, argv);
        }
        args_type::ARGS_NONE | _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_copy(
    mut args: *mut args,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut args {
    let mut new_args: *mut args = ::core::ptr::null_mut::<args>();
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut new_value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut i: u_int = 0;
    cmd_log_argv(
        argc,
        argv,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_copy\0".as_ptr() as *const ::core::ffi::c_char,
    );
    new_args = args_create() as *mut args;
    entry = args_tree_RB_MINMAX(&raw mut (*args).tree, RB_NEGINF);
    while !entry.is_null() {
        if (*entry).values.tqh_first.is_null() {
            i = 0 as u_int;
            while i < (*entry).count {
                args_set(
                    new_args,
                    (*entry).flag,
                    ::core::ptr::null_mut::<args_value>(),
                    0 as ::core::ffi::c_int,
                );
                i = i.wrapping_add(1);
            }
        } else {
            value = (*entry).values.tqh_first;
            while !value.is_null() {
                new_value =
                    xcalloc(1 as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
                args_copy_copy_value(new_value, value, argc, argv);
                args_set(new_args, (*entry).flag, new_value, 0 as ::core::ffi::c_int);
                value = (*value).entry.tqe_next;
            }
        }
        entry = args_tree_RB_NEXT(entry);
    }
    if (*args).count == 0 as u_int {
        return new_args;
    }
    (*new_args).count = (*args).count;
    (*new_args).values = xcalloc(
        (*args).count as size_t,
        ::core::mem::size_of::<args_value>(),
    ) as *mut args_value;
    i = 0 as u_int;
    while i < (*args).count {
        new_value = (*new_args).values.offset(i as isize);
        args_copy_copy_value(new_value, (*args).values.offset(i as isize), argc, argv);
        i = i.wrapping_add(1);
    }
    return new_args;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_free_value(mut value: *mut args_value) {
    match (*value).r#type {
        args_type::ARGS_STRING => {
            free((*value).c2rust_unnamed.string as *mut ::core::ffi::c_void);
        }
        args_type::ARGS_COMMANDS => {
            cmd_list_free((*value).c2rust_unnamed.cmdlist);
        }
        args_type::ARGS_NONE | _ => {}
    }
    free((*value).cached as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_free_values(mut values: *mut args_value, mut count: u_int) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < count {
        args_free_value(values.offset(i as isize));
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_free(mut args: *mut args) {
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut entry1: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut value1: *mut args_value = ::core::ptr::null_mut::<args_value>();
    args_free_values((*args).values, (*args).count);
    free((*args).values as *mut ::core::ffi::c_void);
    entry = args_tree_RB_MINMAX(&raw mut (*args).tree, RB_NEGINF);
    while !entry.is_null() && {
        entry1 = args_tree_RB_NEXT(entry);
        1 as ::core::ffi::c_int != 0
    } {
        args_tree_RB_REMOVE(&raw mut (*args).tree, entry);
        value = (*entry).values.tqh_first;
        while !value.is_null() && {
            value1 = (*value).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*value).entry.tqe_next.is_null() {
                (*(*value).entry.tqe_next).entry.tqe_prev = (*value).entry.tqe_prev;
            } else {
                (*entry).values.tqh_last = (*value).entry.tqe_prev;
            }
            *(*value).entry.tqe_prev = (*value).entry.tqe_next;
            args_free_value(value);
            free(value as *mut ::core::ffi::c_void);
            value = value1;
        }
        free(entry as *mut ::core::ffi::c_void);
        entry = entry1;
    }
    free(args as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_to_vector(
    mut args: *mut args,
    mut argc: *mut ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    *argc = 0 as ::core::ffi::c_int;
    *argv = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    i = 0 as u_int;
    while i < (*args).count {
        match (*(*args).values.offset(i as isize)).r#type {
            args_type::ARGS_STRING => {
                cmd_append_argv(
                    argc,
                    argv,
                    (*(*args).values.offset(i as isize)).c2rust_unnamed.string,
                );
            }
            args_type::ARGS_COMMANDS => {
                s = cmd_list_print(
                    (*(*args).values.offset(i as isize)).c2rust_unnamed.cmdlist,
                    0 as ::core::ffi::c_int,
                );
                cmd_append_argv(argc, argv, s);
                free(s as *mut ::core::ffi::c_void);
            }
            args_type::ARGS_NONE | _ => {}
        }
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_from_vector(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut args_value {
    let mut values: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut i: ::core::ffi::c_int = 0;
    values = xcalloc(argc as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        (*values.offset(i as isize)).r#type = args_type::ARGS_STRING;
        (*values.offset(i as isize)).c2rust_unnamed.string = xstrdup(*argv.offset(i as isize));
        i += 1;
    }
    return values;
}
/// Appends `-x`, separated from whatever the message already holds.
///
/// C spelled the separator into the format string and picked between two
/// `args_print_add` calls; the choice is the same one every appended piece
/// makes, so it is written once here.
fn args_print_flag(out: &mut ByteWriter, flag: u_char) {
    if !out.is_c_string_empty() {
        out.bytes(b" ");
    }
    out.bytes(b"-");
    out.narrow_char(flag as ::core::ffi::c_int);
}

/// Appends one argument value: a nested command list in braces, or an escaped
/// word.
unsafe fn args_print_value(out: &mut ByteWriter, value: *mut args_value) {
    // C separated before it looked at the type, so a value with nothing to
    // print still spaces the next one away.
    if !out.is_c_string_empty() {
        out.bytes(b" ");
    }

    // Both expansions come back from the C allocator and are released here.
    match (*value).r#type {
        args_type::ARGS_COMMANDS => {
            let expanded = cmd_list_print((*value).c2rust_unnamed.cmdlist, 0 as ::core::ffi::c_int);
            out.bytes(b"{ ");
            out.c_str(expanded);
            out.bytes(b" }");
            free(expanded as *mut ::core::ffi::c_void);
        }
        args_type::ARGS_STRING => {
            let expanded = args_escape((*value).c2rust_unnamed.string);
            out.c_str(expanded);
            free(expanded as *mut ::core::ffi::c_void);
        }
        _ => {}
    }
}

/// Appends the flags that carry no value at all, as one `-abc` group.
///
/// The leading `-` is written by whichever flag comes first, so an entry that
/// was set zero times still opens the group. A flag repeated `count` times is
/// printed that many times, which is how `-vvv` survives a round trip.
unsafe fn args_print_bare_flags(args: *mut args, out: &mut ByteWriter) {
    let mut entry = args_tree_RB_MINMAX(&raw mut (*args).tree, RB_NEGINF);
    while !entry.is_null() {
        let bare =
            (*entry).flags & ARGS_ENTRY_OPTIONAL_VALUE == 0 && (*entry).values.tqh_first.is_null();
        if bare {
            if out.is_c_string_empty() {
                out.bytes(b"-");
            }
            for _ in 0..(*entry).count {
                out.narrow_char((*entry).flag as ::core::ffi::c_int);
            }
        }
        entry = args_tree_RB_NEXT(entry);
    }
}

/// Appends the flags that take a value, and reports the last entry printed.
///
/// A flag with an optional value prints bare here rather than in the group
/// above, because it has to stay separate from it; `args_print` needs the last
/// entry to decide whether that leaves a trailing optional value to close.
unsafe fn args_print_valued_flags(args: *mut args, out: &mut ByteWriter) -> *mut args_entry {
    let mut last: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut entry = args_tree_RB_MINMAX(&raw mut (*args).tree, RB_NEGINF);
    while !entry.is_null() {
        if (*entry).flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
            args_print_flag(out, (*entry).flag);
            last = entry;
        } else if !(*entry).values.tqh_first.is_null() {
            // The flag is repeated before each of its values, so `-t a -t b`
            // comes back as it was given.
            let mut value = (*entry).values.tqh_first;
            while !value.is_null() {
                args_print_flag(out, (*entry).flag);
                args_print_value(out, value);
                value = (*value).entry.tqe_next;
            }
            last = entry;
        }
        entry = args_tree_RB_NEXT(entry);
    }
    last
}

/// Serializes a set of arguments the way the parser would accept them back.
///
/// The returned pointer keeps the old contract: it comes from the C allocator
/// and the caller releases it with `free`.
///
/// A refused allocation is fatal, as it was when this grew the string through
/// `xrealloc`/`xvasprintf`: there is no half-printed argument list worth
/// returning. The failure is reported under the same name so the line stays
/// comparable with the fixed C tmux.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_print(args: *mut args) -> *mut ::core::ffi::c_char {
    let printed = try_build_bytes(|out| {
        // Step 1: the valueless flags, then the ones that take a value.
        args_print_bare_flags(args, out);
        let last = args_print_valued_flags(args, out);

        // Step 2: an optional value left open at the end would swallow the
        // first argument, so `--` closes it.
        if !last.is_null() && (*last).flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
            out.bytes(b" --");
        }

        // Step 3: the argument vector.
        for i in 0..(*args).count {
            args_print_value(out, (*args).values.offset(i as isize));
        }
    });

    let printed = match printed {
        Ok(printed) => printed,
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    };
    // Every caller reads the result as a C string, as `strlcat` made it.
    let printed = c_string_bytes(&printed);
    xmemdup(printed.as_ptr().cast(), printed.len())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_escape(
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    static mut dquoted: [::core::ffi::c_char; 9] =
        unsafe { ::core::mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b" #';${}%\0") };
    static mut squoted: [::core::ffi::c_char; 3] =
        unsafe { ::core::mem::transmute::<[u8; 3], [::core::ffi::c_char; 3]>(*b" \"\0") };
    let mut escaped: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut result: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flags: ::core::ffi::c_int = 0;
    let mut quotes: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        xasprintf(
            &raw mut result,
            b"''\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return result;
    }
    if *s.offset(strcspn(s, &raw const dquoted as *const ::core::ffi::c_char) as isize)
        as ::core::ffi::c_int
        != '\0' as ::core::ffi::c_int
    {
        quotes = '"' as ::core::ffi::c_int;
    } else if *s.offset(strcspn(s, &raw const squoted as *const ::core::ffi::c_char) as isize)
        as ::core::ffi::c_int
        != '\0' as ::core::ffi::c_int
    {
        quotes = '\'' as ::core::ffi::c_int;
    }
    if *s.offset(0isize) as ::core::ffi::c_int != ' ' as ::core::ffi::c_int
        && *s.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        && (quotes != 0 as ::core::ffi::c_int
            || *s.offset(0isize) as ::core::ffi::c_int == '~' as ::core::ffi::c_int)
    {
        xasprintf(
            &raw mut escaped,
            b"\\%c\0".as_ptr() as *const ::core::ffi::c_char,
            *s.offset(0isize) as ::core::ffi::c_int,
        );
        return escaped;
    }
    flags = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;
    if quotes == '"' as ::core::ffi::c_int {
        flags |= VIS_DQ;
    }
    utf8_stravis(&raw mut escaped, s, flags);
    if quotes == '\'' as ::core::ffi::c_int {
        xasprintf(
            &raw mut result,
            b"'%s'\0".as_ptr() as *const ::core::ffi::c_char,
            escaped,
        );
    } else if quotes == '"' as ::core::ffi::c_int {
        if *escaped as ::core::ffi::c_int == '~' as ::core::ffi::c_int {
            xasprintf(
                &raw mut result,
                b"\"\\%s\"\0".as_ptr() as *const ::core::ffi::c_char,
                escaped,
            );
        } else {
            xasprintf(
                &raw mut result,
                b"\"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
                escaped,
            );
        }
    } else if *escaped as ::core::ffi::c_int == '~' as ::core::ffi::c_int {
        xasprintf(
            &raw mut result,
            b"\\%s\0".as_ptr() as *const ::core::ffi::c_char,
            escaped,
        );
    } else {
        result = xstrdup(escaped);
    }
    free(escaped as *mut ::core::ffi::c_void);
    return result;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_has(mut args: *mut args, mut flag: u_char) -> ::core::ffi::c_int {
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    return (*entry).count as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_set(
    mut args: *mut args,
    mut flag: u_char,
    mut value: *mut args_value,
    mut flags: ::core::ffi::c_int,
) {
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        entry = xcalloc(1 as size_t, ::core::mem::size_of::<args_entry>()) as *mut args_entry;
        (*entry).flag = flag;
        (*entry).count = 1 as u_int;
        (*entry).flags = flags;
        (*entry).values.tqh_first = ::core::ptr::null_mut::<args_value>();
        (*entry).values.tqh_last = &raw mut (*entry).values.tqh_first;
        args_tree_RB_INSERT(&raw mut (*args).tree, entry);
    } else {
        (*entry).count = (*entry).count.wrapping_add(1);
    }
    if !value.is_null() && (*value).r#type.0 != args_type::ARGS_NONE.0 {
        (*value).entry.tqe_next = ::core::ptr::null_mut::<args_value>();
        (*value).entry.tqe_prev = (*entry).values.tqh_last;
        *(*entry).values.tqh_last = value;
        (*entry).values.tqh_last = &raw mut (*value).entry.tqe_next;
    } else {
        free(value as *mut ::core::ffi::c_void);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_get(
    mut args: *mut args,
    mut flag: u_char,
) -> *const ::core::ffi::c_char {
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    if (*entry).values.tqh_first.is_null() {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return (**(*((*entry).values.tqh_last as *mut args_values)).tqh_last)
        .c2rust_unnamed
        .string;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_first(
    mut args: *mut args,
    mut entry: *mut *mut args_entry,
) -> u_char {
    *entry = args_tree_RB_MINMAX(&raw mut (*args).tree, RB_NEGINF);
    if (*entry).is_null() {
        return 0 as u_char;
    }
    return (**entry).flag;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_next(mut entry: *mut *mut args_entry) -> u_char {
    *entry = args_tree_RB_NEXT(*entry);
    if (*entry).is_null() {
        return 0 as u_char;
    }
    return (**entry).flag;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_count(mut args: *mut args) -> u_int {
    return (*args).count;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_values(mut args: *mut args) -> *mut args_value {
    return (*args).values;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_value(mut args: *mut args, mut idx: u_int) -> *mut args_value {
    if idx >= (*args).count {
        return ::core::ptr::null_mut::<args_value>();
    }
    return (*args).values.offset(idx as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_string(
    mut args: *mut args,
    mut idx: u_int,
) -> *const ::core::ffi::c_char {
    if idx >= (*args).count {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return args_value_as_string((*args).values.offset(idx as isize));
}
pub(crate) unsafe fn args_make_commands_now(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut idx: u_int,
    mut expand: ::core::ffi::c_int,
) -> *mut cmd_list {
    let mut state: *mut args_command_state = ::core::ptr::null_mut::<args_command_state>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    state = args_make_commands_prepare(
        core,
        self_0,
        item,
        idx,
        ::core::ptr::null::<::core::ffi::c_char>(),
        0 as ::core::ffi::c_int,
        expand,
    ) as *mut args_command_state;
    cmdlist = args_make_commands(
        state,
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        &raw mut error,
    );
    if cmdlist.is_null() {
        cmdq_error_fmt(item, |message| message.c_str(error));
        free(error as *mut ::core::ffi::c_void);
    }
    args_make_commands_free(state);
    return cmdlist;
}
pub(crate) unsafe fn args_make_commands_prepare(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut idx: u_int,
    mut default_command: *const ::core::ffi::c_char,
    mut wait: ::core::ffi::c_int,
    mut expand: ::core::ffi::c_int,
) -> *mut args_command_state {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut state: *mut args_command_state = ::core::ptr::null_mut::<args_command_state>();
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut file: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    state = xcalloc(1 as size_t, ::core::mem::size_of::<args_command_state>())
        as *mut args_command_state;
    if idx < (*args).count {
        value = (*args).values.offset(idx as isize);
        if (*value).r#type.0 == args_type::ARGS_COMMANDS.0 {
            (*state).cmdlist = (*value).c2rust_unnamed.cmdlist;
            (*(*state).cmdlist).references += 1;
            return state;
        }
        cmd = (*value).c2rust_unnamed.string;
    } else {
        if default_command.is_null() {
            fatalx(b"argument out of range\0".as_ptr() as *const ::core::ffi::c_char);
        }
        cmd = default_command;
    }
    if expand != 0 {
        (*state).cmd = format_single_from_target(core, item, cmd);
    } else {
        (*state).cmd = xstrdup(cmd);
    }
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_make_commands_prepare\0".as_ptr() as *const ::core::ffi::c_char,
        (*state).cmd,
    );
    if wait != 0 {
        (*state).pi.item = item;
    }
    cmd_get_source(self_0, &raw mut file, &raw mut (*state).pi.line);
    if !file.is_null() {
        (*state).pi.file = xstrdup(file);
    }
    (*state).pi.c = tc as *mut client;
    if !(*state).pi.c.is_null() {
        (*(*state).pi.c).references += 1;
    }
    cmd_find_copy_state(&raw mut (*state).pi.fs, target);
    return state;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_make_commands(
    mut state: *mut args_command_state,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut error: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_list {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: ::core::ffi::c_int = 0;
    if !(*state).cmdlist.is_null() {
        if argc == 0 as ::core::ffi::c_int {
            (*(*state).cmdlist).references += 1;
            return (*state).cmdlist;
        }
        return cmd_list_copy((*state).cmdlist, argc, argv);
    }
    cmd = xstrdup((*state).cmd);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_make_commands\0".as_ptr() as *const ::core::ffi::c_char,
        cmd,
    );
    cmd_log_argv(
        argc,
        argv,
        b"args_make_commands\0".as_ptr() as *const ::core::ffi::c_char,
    );
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        new_cmd = cmd_template_replace(cmd, *argv.offset(i as isize), i + 1 as ::core::ffi::c_int);
        log_debug(
            b"%s: %%%u %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"args_make_commands\0".as_ptr() as *const ::core::ffi::c_char,
            i + 1 as ::core::ffi::c_int,
            *argv.offset(i as isize),
            new_cmd,
        );
        free(cmd as *mut ::core::ffi::c_void);
        cmd = new_cmd;
        i += 1;
    }
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"args_make_commands\0".as_ptr() as *const ::core::ffi::c_char,
        cmd,
    );
    pr = cmd_parse_from_string(cmd, &raw mut (*state).pi);
    free(cmd as *mut ::core::ffi::c_void);
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            *error = (*pr).error;
            return ::core::ptr::null_mut::<cmd_list>();
        }
        cmd_parse_status::CMD_PARSE_SUCCESS => return (*pr).cmdlist,
        _ => {}
    }
    fatalx(b"invalid parse return state\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_make_commands_free(mut state: *mut args_command_state) {
    if !(*state).cmdlist.is_null() {
        cmd_list_free((*state).cmdlist);
    }
    if !(*state).pi.c.is_null() {
        server_client_unref((*state).pi.c);
    }
    free((*state).pi.file as *mut ::core::ffi::c_void);
    free((*state).cmd as *mut ::core::ffi::c_void);
    free(state as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_make_commands_get_command(
    mut state: *mut args_command_state,
) -> *mut ::core::ffi::c_char {
    let mut first: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut n: ::core::ffi::c_int = 0;
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !(*state).cmdlist.is_null() {
        first = cmd_list_first((*state).cmdlist);
        if first.is_null() {
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        return xstrdup((*cmd_get_entry(first)).name);
    }
    n = strcspn((*state).cmd, b" ,\0".as_ptr() as *const ::core::ffi::c_char) as ::core::ffi::c_int;
    xasprintf(
        &raw mut s,
        b"%.*s\0".as_ptr() as *const ::core::ffi::c_char,
        n,
        (*state).cmd,
    );
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_first_value(
    mut args: *mut args,
    mut flag: u_char,
) -> *mut args_value {
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        return ::core::ptr::null_mut::<args_value>();
    }
    return (*entry).values.tqh_first;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_next_value(mut value: *mut args_value) -> *mut args_value {
    return (*value).entry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_strtonum(
    mut args: *mut args,
    mut flag: u_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ll: ::core::ffi::c_longlong = 0;
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    entry = args_find(args, flag);
    if entry.is_null() {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    value = *(*((*entry).values.tqh_last as *mut args_values)).tqh_last;
    if value.is_null()
        || (*value).r#type.0 != args_type::ARGS_STRING.0
        || (*value).c2rust_unnamed.string.is_null()
    {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    ll = strtonum(
        (*value).c2rust_unnamed.string,
        minval,
        maxval,
        &raw mut errstr,
    );
    if !errstr.is_null() {
        *cause = xstrdup(errstr);
        return 0 as ::core::ffi::c_longlong;
    }
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    return ll;
}
pub(crate) unsafe fn args_strtonum_and_expand(
    core: CoreHandle,
    mut args: *mut args,
    mut flag: u_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut item: *mut cmdq_item,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut formatted: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ll: ::core::ffi::c_longlong = 0;
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut value: *mut args_value = ::core::ptr::null_mut::<args_value>();
    entry = args_find(args, flag);
    if entry.is_null() {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    value = *(*((*entry).values.tqh_last as *mut args_values)).tqh_last;
    if value.is_null()
        || (*value).r#type.0 != args_type::ARGS_STRING.0
        || (*value).c2rust_unnamed.string.is_null()
    {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    formatted = format_single_from_target(core, item, (*value).c2rust_unnamed.string);
    ll = strtonum(formatted, minval, maxval, &raw mut errstr);
    free(formatted as *mut ::core::ffi::c_void);
    if !errstr.is_null() {
        *cause = xstrdup(errstr);
        return 0 as ::core::ffi::c_longlong;
    }
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    return ll;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_percentage(
    mut args: *mut args,
    mut flag: u_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut curval: ::core::ffi::c_longlong,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    if (*entry).values.tqh_first.is_null() {
        *cause = xstrdup(b"empty\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    value = (**(*((*entry).values.tqh_last as *mut args_values)).tqh_last)
        .c2rust_unnamed
        .string;
    return args_string_percentage(value, minval, maxval, curval, cause);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn args_string_percentage(
    mut value: *const ::core::ffi::c_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut curval: ::core::ffi::c_longlong,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ll: ::core::ffi::c_longlong = 0;
    let mut valuelen: size_t = strlen(value);
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if valuelen == 0 as size_t {
        *cause = xstrdup(b"empty\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    if *value.offset(valuelen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
        == '%' as ::core::ffi::c_int
    {
        copy = xstrdup(value);
        *copy.offset(valuelen.wrapping_sub(1 as size_t) as isize) = '\0' as ::core::ffi::c_char;
        ll = strtonum(
            copy,
            0 as ::core::ffi::c_longlong,
            1000 as ::core::ffi::c_longlong,
            &raw mut errstr,
        );
        free(copy as *mut ::core::ffi::c_void);
        if !errstr.is_null() {
            *cause = xstrdup(errstr);
            return 0 as ::core::ffi::c_longlong;
        }
        ll = curval * ll / 100 as ::core::ffi::c_longlong;
        if ll < minval {
            *cause = xstrdup(b"too small\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_longlong;
        }
        if ll > maxval {
            *cause = xstrdup(b"too large\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_longlong;
        }
    } else {
        ll = strtonum(value, minval, maxval, &raw mut errstr);
        if !errstr.is_null() {
            *cause = xstrdup(errstr);
            return 0 as ::core::ffi::c_longlong;
        }
    }
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    return ll;
}
pub(crate) unsafe fn args_percentage_and_expand(
    core: CoreHandle,
    mut args: *mut args,
    mut flag: u_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut curval: ::core::ffi::c_longlong,
    mut item: *mut cmdq_item,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut entry: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    entry = args_find(args, flag);
    if entry.is_null() {
        *cause = xstrdup(b"missing\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    if (*entry).values.tqh_first.is_null() {
        *cause = xstrdup(b"empty\0".as_ptr() as *const ::core::ffi::c_char);
        return 0 as ::core::ffi::c_longlong;
    }
    value = (**(*((*entry).values.tqh_last as *mut args_values)).tqh_last)
        .c2rust_unnamed
        .string;
    return args_string_percentage_and_expand(core, value, minval, maxval, curval, item, cause);
}
pub(crate) unsafe fn args_string_percentage_and_expand(
    core: CoreHandle,
    mut value: *const ::core::ffi::c_char,
    mut minval: ::core::ffi::c_longlong,
    mut maxval: ::core::ffi::c_longlong,
    mut curval: ::core::ffi::c_longlong,
    mut item: *mut cmdq_item,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_longlong {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ll: ::core::ffi::c_longlong = 0;
    let mut valuelen: size_t = strlen(value);
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut f: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if *value.offset(valuelen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
        == '%' as ::core::ffi::c_int
    {
        copy = xstrdup(value);
        *copy.offset(valuelen.wrapping_sub(1 as size_t) as isize) = '\0' as ::core::ffi::c_char;
        f = format_single_from_target(core, item, copy);
        ll = strtonum(
            f,
            0 as ::core::ffi::c_longlong,
            1000 as ::core::ffi::c_longlong,
            &raw mut errstr,
        );
        free(f as *mut ::core::ffi::c_void);
        free(copy as *mut ::core::ffi::c_void);
        if !errstr.is_null() {
            *cause = xstrdup(errstr);
            return 0 as ::core::ffi::c_longlong;
        }
        ll = curval * ll / 100 as ::core::ffi::c_longlong;
        if ll < minval {
            *cause = xstrdup(b"too small\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_longlong;
        }
        if ll > maxval {
            *cause = xstrdup(b"too large\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_longlong;
        }
    } else {
        f = format_single_from_target(core, item, value);
        ll = strtonum(f, minval, maxval, &raw mut errstr);
        free(f as *mut ::core::ffi::c_void);
        if !errstr.is_null() {
            *cause = xstrdup(errstr);
            return 0 as ::core::ffi::c_longlong;
        }
    }
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    return ll;
}

#[cfg(test)]
#[path = "arguments_print_tests.rs"]
mod arguments_print_tests;
