pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free};
use crate::ui::sort::{
    sort_criteria, sort_get_key_bindings, sort_get_key_bindings_table, sort_order, sort_order_from_string,
};
use crate::ui::status::status_message_set;
use bstr::{BStr, BString};
use std::ffi::CStr;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::app::tmux::global_s_options;
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_list_print};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_print_data};
use crate::config::key_bindings::{KeyBinding, KeyTable, key_bindings_has_repeat};
pub use crate::config::key_string::Key;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use crate::terminal::utf8::utf8_cstrwidth;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const CMD_LIST_PRINT_ESCAPED: i32 = 0x1 as i32;
pub const CMD_LIST_PRINT_NO_GROUPS: i32 = 0x2 as i32;
pub const LIST_KEYS_TEMPLATE: &CStr = c"#{?notes_only,#{key_prefix} #{p|#{key_string_width}:key_string} #{?key_note,#{key_note},#{key_command}},bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} -T #{p|#{key_table_width}:key_table} #{p|#{key_string_width}:#{q|a:key_string}} #{key_command}}";
pub static cmd_list_keys_entry: cmd_entry = cmd_entry {
    name: c"list-keys",
    alias: Some(c"lsk"),
    args: args_parse {
        template: c"1aF:NO:P:rT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_keys_exec,
};
unsafe fn cmd_list_keys_get_prefix(arguments: &Args) -> BString {
    if let Some(prefix) = arguments.get(b'P') {
        return BString::from(prefix);
    }
    // SAFETY: the global session options live for the server role.
    let options = &mut *global_s_options;
    let prefix = Key::from(options.number(b"prefix") as u64);
    if prefix == Key::NONE {
        return BString::default();
    }
    prefix.name(false)
}
unsafe fn cmd_list_keys_get_width(mut l: *mut *mut KeyBinding, mut n: u32) -> u32 {
    let mut i: u32 = 0;
    let mut width: u32 = 0;
    let mut keywidth: u32 = 0 as u32;
    i = 0 as u32;
    while i < n {
        let binding = &**l.offset(i as isize);
        let key_name = binding
            .key()
            .name(false);
        width = utf8_cstrwidth(build_c_string_or_fatal(|value| value.bytes(&key_name)).as_ptr());
        if width > keywidth {
            keywidth = width;
        }
        i += 1;
    }
    return keywidth;
}
unsafe fn cmd_list_keys_get_table_width(mut l: *mut *mut KeyBinding, mut n: u32) -> u32 {
    let mut i: u32 = 0;
    let mut width: u32 = 0;
    let mut tablewidth: u32 = 0 as u32;
    i = 0 as u32;
    while i < n {
        let binding = &**l.offset(i as isize);
        width =
            utf8_cstrwidth(build_c_string_or_fatal(|value| value.bytes(binding.table_name_bytes())).as_ptr());
        if width > tablewidth {
            tablewidth = width;
        }
        i += 1;
    }
    return tablewidth;
}
fn cmd_list_keys_get_root_and_prefix(criteria: &mut sort_criteria) -> Vec<*mut KeyBinding> {
    let mut bindings = Vec::new();
    // SAFETY: both registries own these bindings for the duration of this synchronous listing operation.
    unsafe {
        for table_name in [b"prefix".as_slice(), b"root".as_slice()] {
            let table = KeyTable::lookup(table_name, false);
            bindings.extend(sort_get_key_bindings_table(table, criteria));
        }
    }
    bindings
}
unsafe fn cmd_list_keys_filter_key_list(
    mut filter_notes: i32,
    mut filter_key: i32,
    mut only: Key,
    mut l: *mut *mut KeyBinding,
    mut n: *mut u32,
) {
    let mut key = Key::default();
    let mut i: u32 = 0;
    let mut j: u32 = 0 as u32;
    i = 0 as u32;
    while i < *n {
        key = (**l.offset(i as isize))
            .key()
            .base_with_modifiers();
        if !(filter_key != 0 && only != key) {
            if !(filter_notes != 0
                && (**l.offset(i as isize))
                    .note_bytes()
                    .is_none())
            {
                let c2rust_fresh0 = j;
                j += 1;
                *l.offset(c2rust_fresh0 as isize) = *l.offset(i as isize);
            }
        }
        i += 1;
    }
    *n = j;
}
unsafe fn cmd_list_keys_format_add_key_binding(tree: &mut format_tree, binding: &KeyBinding, prefix: &[u8]) {
    if binding.repeat() {
        tree.add(b"key_repeat", |value| value.bytes(b"1"));
    } else {
        tree.add(b"key_repeat", |value| value.bytes(b"0"));
    }
    if let Some(note) = binding.note_bytes() {
        tree.add(b"key_note", |value| value.bytes(note));
    } else {
        tree.add(b"key_note", |_| {});
    }
    tree.add(b"key_prefix", |value| value.bytes(prefix));
    tree.add(b"key_table", |value| value.bytes(binding.table_name_bytes()));
    tree.add_owned(
        b"key_string",
        binding
            .key()
            .name(false),
    );
    let command = cmd_list_print(binding.command_list(), CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS);
    tree.add(b"key_command", |value| value.bytes(CStr::from_ptr(command).to_bytes()));
    free(command.cast());
}
unsafe fn cmd_list_keys_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut table: *mut KeyTable = ptr::null_mut();
    let mut l: *mut *mut KeyBinding = ptr::null_mut();
    let mut only: Key = Key::UNKNOWN;
    let mut i: u32 = 0;
    let mut n: u32 = 0;
    let mut single: i32 = 0;
    let mut notes_only: i32 = 0;
    let mut filter_notes: i32 = 0;
    let mut filter_key: i32 = 0;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let key_name = arguments.string(0);
    if let Some(key_name) = key_name {
        only = Key::from_name(key_name).unwrap_or(Key::UNKNOWN);
        if only == Key::UNKNOWN {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid key: ");
                message.bytes(key_name);
            });
            return Err(CmdError);
        }
        only = only.base_with_modifiers();
    }
    sort_crit.order = match arguments.get(b'O') {
        Some(order) => sort_order_from_string(build_c_string_or_fatal(|value| value.bytes(order)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let table_name = arguments.get(b'T');
    if let Some(table_name) = table_name {
        table = KeyTable::lookup(table_name, false);
        if table.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"table ");
                message.bytes(table_name);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        }
    }
    let prefix = cmd_list_keys_get_prefix(arguments);
    single = arguments.flag_count(b'1') as i32;
    notes_only = arguments.flag_count(b'N') as i32;
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| BStr::new(LIST_KEYS_TEMPLATE.to_bytes()));
    let mut sorted_bindings = if !table.is_null() {
        sort_get_key_bindings_table(table, &raw mut sort_crit)
    } else if notes_only != 0 {
        cmd_list_keys_get_root_and_prefix(&mut sort_crit)
    } else {
        sort_get_key_bindings(&raw mut sort_crit)
    };
    n = sorted_bindings.len() as u32;
    l = sorted_bindings.as_mut_ptr();
    filter_notes = (notes_only != 0 && arguments.flag_count(b'a') == 0) as i32;
    filter_key = (only != Key::UNKNOWN) as i32;
    if filter_notes != 0 || filter_key != 0 {
        cmd_list_keys_filter_key_list(filter_notes, filter_key, only, l, &raw mut n);
    }
    if filter_key != 0 && n == 0 as u32 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown key: ");
            message.bytes(key_name.expect("a key filter was requested"));
        });
        return Err(CmdError);
    }
    if single != 0 && n > 1 as u32 {
        n = 1 as u32;
    }
    ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0 as i32);
    format_defaults(ft, tc, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: `ft` is the live tree returned above and is freed after this borrow ends.
    let tree = &mut *ft;
    tree.add(b"notes_only", |value| write!(value, "{notes_only}"));
    tree.add(b"key_has_repeat", |value| write!(value, "{}", u8::from(key_bindings_has_repeat(l, n))));
    tree.add(b"key_string_width", |value| write!(value, "{}", cmd_list_keys_get_width(l, n)));
    tree.add(b"key_table_width", |value| write!(value, "{}", cmd_list_keys_get_table_width(l, n)));
    i = 0 as u32;
    while i < n {
        let binding = &**l.offset(i as isize);
        cmd_list_keys_format_add_key_binding(tree, binding, &prefix);
        let line = tree.expand(template);
        if single != 0 && !tc.is_null() && !(*tc).flags & CLIENT_CONTROL as u64 != 0 {
            status_message_set(tc, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&line));
        } else if !line.is_empty() {
            cmdq_print_data(item, &line);
        }
        if single != 0 {
            break;
        }
        i += 1;
    }
    format_free(ft);
    Ok(CmdFlow::Normal)
}
