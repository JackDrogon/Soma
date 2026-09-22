pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create, format_defaults, format_expand, format_free};
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
use crate::ui::sort::{
    sort_criteria, sort_get_key_bindings, sort_get_key_bindings_table, sort_order,
    sort_order_from_string,
};
use crate::ui::status::status_message_set;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::app::tmux::global_s_options;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::{cmd_get_args, cmd_list_print};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_print_c_str};
use crate::config::key_bindings::{
    key_binding, key_bindings_get_table, key_bindings_has_repeat, key_table,
};
pub use crate::config::key_string::key_code;
use crate::config::key_string::{
    key_code_special, key_string_lookup_key, key_string_lookup_string,
};
use crate::config::options::options_get_number;
use crate::platform::libc_bindings::{free, memcpy};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
use crate::platform::xmalloc::{xreallocarray, xstrdup};
use crate::terminal::utf8::utf8_cstrwidth;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const KEY_BINDING_REPEAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CMD_LIST_PRINT_ESCAPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_LIST_PRINT_NO_GROUPS: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const LIST_KEYS_TEMPLATE: [::core::ffi::c_char; 250] = unsafe {
    ::core::mem::transmute::<
        [u8; 250],
        [::core::ffi::c_char; 250],
    >(
        *b"#{?notes_only,#{key_prefix} #{p|#{key_string_width}:key_string} #{?key_note,#{key_note},#{key_command}},bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} -T #{p|#{key_table_width}:key_table} #{p|#{key_string_width}:#{q|a:key_string}} #{key_command}}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_list_keys_entry: cmd_entry = cmd_entry {
    name: b"list-keys\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lsk\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"1aF:NO:P:rT:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_STARTSERVER | CMD_AFTERHOOK,
    exec: Some(
        cmd_list_keys_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_list_keys_get_prefix(mut args: *mut args) -> *mut ::core::ffi::c_char {
    let mut prefix: key_code = 0;
    if args_has(args, 'P' as u_char) != 0 {
        return xstrdup(args_get(args, 'P' as u_char));
    }
    prefix = options_get_number(
        global_s_options,
        b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
    ) as key_code;
    if prefix == key_code_special::KEYC_NONE.0 as key_code {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return xstrdup(key_string_lookup_key(prefix, 0 as ::core::ffi::c_int));
}
unsafe extern "C" fn cmd_list_keys_get_width(mut l: *mut *mut key_binding, mut n: u_int) -> u_int {
    let mut i: u_int = 0;
    let mut width: u_int = 0;
    let mut keywidth: u_int = 0 as u_int;
    i = 0 as u_int;
    while i < n {
        width = utf8_cstrwidth(key_string_lookup_key(
            (**l.offset(i as isize)).key,
            0 as ::core::ffi::c_int,
        ));
        if width > keywidth {
            keywidth = width;
        }
        i = i.wrapping_add(1);
    }
    return keywidth;
}
unsafe extern "C" fn cmd_list_keys_get_table_width(
    mut l: *mut *mut key_binding,
    mut n: u_int,
) -> u_int {
    let mut i: u_int = 0;
    let mut width: u_int = 0;
    let mut tablewidth: u_int = 0 as u_int;
    i = 0 as u_int;
    while i < n {
        width = utf8_cstrwidth((**l.offset(i as isize)).tablename);
        if width > tablewidth {
            tablewidth = width;
        }
        i = i.wrapping_add(1);
    }
    return tablewidth;
}
unsafe extern "C" fn cmd_list_keys_get_root_and_prefix(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut key_binding {
    let mut tables: [*const ::core::ffi::c_char; 2] = [
        b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
        b"root\0".as_ptr() as *const ::core::ffi::c_char,
    ];
    let mut t: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut lt: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    let mut i: u_int = 0;
    let mut ltsz: u_int = 0;
    let mut len: u_int = 0 as u_int;
    let mut offset: u_int = 0 as u_int;
    static mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*const ::core::ffi::c_char; 2]>()
            .wrapping_div(::core::mem::size_of::<*const ::core::ffi::c_char>())
    {
        t = key_bindings_get_table(tables[i as usize], 0 as ::core::ffi::c_int);
        lt = sort_get_key_bindings_table(t, &raw mut ltsz, sort_crit);
        len = len.wrapping_add(ltsz);
        if lsz <= len {
            lsz = len.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut key_binding>(),
            ) as *mut *mut key_binding;
        }
        memcpy(
            l.offset(offset as isize) as *mut ::core::ffi::c_void,
            lt as *const ::core::ffi::c_void,
            (ltsz as size_t).wrapping_mul(::core::mem::size_of::<*mut key_binding>()),
        );
        offset = offset.wrapping_add(ltsz);
        i = i.wrapping_add(1);
    }
    *n = len;
    return l;
}
unsafe extern "C" fn cmd_list_keys_filter_key_list(
    mut filter_notes: ::core::ffi::c_int,
    mut filter_key: ::core::ffi::c_int,
    mut only: key_code,
    mut l: *mut *mut key_binding,
    mut n: *mut u_int,
) {
    let mut key: key_code = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0 as u_int;
    i = 0 as u_int;
    while i < *n {
        key = ((**l.offset(i as isize)).key & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS)) as key_code;
        if !(filter_key != 0 && only != key) {
            if !(filter_notes != 0 && (**l.offset(i as isize)).note.is_null()) {
                let c2rust_fresh0 = j;
                j = j.wrapping_add(1);
                *l.offset(c2rust_fresh0 as isize) = *l.offset(i as isize);
            }
        }
        i = i.wrapping_add(1);
    }
    *n = j;
}
unsafe extern "C" fn cmd_list_keys_format_add_key_binding(
    mut ft: *mut format_tree,
    mut bd: *const key_binding,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*bd).flags & KEY_BINDING_REPEAT != 0 {
        format_add(
            ft,
            b"key_repeat\0".as_ptr() as *const ::core::ffi::c_char,
            b"1\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        format_add(
            ft,
            b"key_repeat\0".as_ptr() as *const ::core::ffi::c_char,
            b"0\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*bd).note.is_null() {
        format_add(
            ft,
            b"key_note\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*bd).note,
        );
    } else {
        format_add(
            ft,
            b"key_note\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    format_add(
        ft,
        b"key_prefix\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        prefix,
    );
    format_add(
        ft,
        b"key_table\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        (*bd).tablename,
    );
    format_add(
        ft,
        b"key_string\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        key_string_lookup_key((*bd).key, 0 as ::core::ffi::c_int),
    );
    s = cmd_list_print(
        (*bd).cmdlist,
        CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS,
    );
    format_add(
        ft,
        b"key_command\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_list_keys_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut table: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    let mut only: key_code = key_code_special::KEYC_UNKNOWN.0 as key_code;
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tablename: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut keystr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut single: ::core::ffi::c_int = 0;
    let mut notes_only: ::core::ffi::c_int = 0;
    let mut filter_notes: ::core::ffi::c_int = 0;
    let mut filter_key: ::core::ffi::c_int = 0;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    keystr = args_string(args, 0 as u_int);
    if !keystr.is_null() {
        only = key_string_lookup_string(keystr);
        if only == key_code_special::KEYC_UNKNOWN.0 as key_code {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid key: ");
                message.c_str(keystr);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        only &= KEYC_MASK_KEY | KEYC_MASK_MODIFIERS;
    }
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u_char));
    if sort_crit.order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u_char) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    sort_crit.reversed = args_has(args, 'r' as u_char);
    tablename = args_get(args, 'T' as u_char);
    if !tablename.is_null() {
        table = key_bindings_get_table(tablename, 0 as ::core::ffi::c_int);
        if table.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"table ");
                message.c_str(tablename);
                message.bytes(b" doesn't exist");
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    prefix = cmd_list_keys_get_prefix(args);
    single = args_has(args, '1' as u_char);
    notes_only = args_has(args, 'N' as u_char);
    template = args_get(args, 'F' as u_char);
    if template.is_null() {
        template = LIST_KEYS_TEMPLATE.as_ptr();
    }
    if !table.is_null() {
        l = sort_get_key_bindings_table(table, &raw mut n, &raw mut sort_crit);
    } else if notes_only != 0 {
        l = cmd_list_keys_get_root_and_prefix(&raw mut n, &raw mut sort_crit);
    } else {
        l = sort_get_key_bindings(&raw mut n, &raw mut sort_crit);
    }
    filter_notes = (notes_only != 0 && args_has(args, 'a' as u_char) == 0) as ::core::ffi::c_int;
    filter_key = (only != key_code_special::KEYC_UNKNOWN.0 as key_code) as ::core::ffi::c_int;
    if filter_notes != 0 || filter_key != 0 {
        cmd_list_keys_filter_key_list(filter_notes, filter_key, only, l, &raw mut n);
    }
    if filter_key != 0 && n == 0 as u_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown key: ");
            message.c_str(keystr);
        });
        free(prefix as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if single != 0 && n > 1 as u_int {
        n = 1 as u_int;
    }
    ft = format_create(
        io.core_handle(),
        cmdq_get_client(item),
        item,
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        tc,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    format_add(
        ft,
        b"notes_only\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        notes_only,
    );
    format_add(
        ft,
        b"key_has_repeat\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        key_bindings_has_repeat(l, n),
    );
    format_add(
        ft,
        b"key_string_width\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        cmd_list_keys_get_width(l, n),
    );
    format_add(
        ft,
        b"key_table_width\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        cmd_list_keys_get_table_width(l, n),
    );
    i = 0 as u_int;
    while i < n {
        cmd_list_keys_format_add_key_binding(ft, *l.offset(i as isize), prefix);
        line = format_expand(ft, template);
        if single != 0 && !tc.is_null() && !(*tc).flags & CLIENT_CONTROL as uint64_t != 0 {
            status_message_set(
                tc,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| message.c_str(line),
            );
        } else if *line as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            cmdq_print_c_str(item, line);
        }
        free(line as *mut ::core::ffi::c_void);
        if single != 0 {
            break;
        }
        i = i.wrapping_add(1);
    }
    format_free(ft);
    free(prefix as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
