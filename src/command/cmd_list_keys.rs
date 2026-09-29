pub use crate::app::server_client::Client;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::format::FormatTree;
use crate::ui::sort::{
    SortCriteria, SortOrder, sort_get_key_bindings, sort_get_key_bindings_table, sort_order_from_string,
};
use crate::ui::status::status_message_set;
use bstr::{BStr, BString};
use std::ffi::CStr;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::config::key_bindings::{KeyBinding, KeyTableRef};
pub use crate::config::key_string::Key;
use crate::config::options::{OptionOwner, number as option_number};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::terminal::utf8::utf8_width;

pub const FORMAT_NONE: i32 = 0 as i32;
pub const CMD_LIST_PRINT_ESCAPED: i32 = 0x1 as i32;
pub const CMD_LIST_PRINT_NO_GROUPS: i32 = 0x2 as i32;
pub const LIST_KEYS_TEMPLATE: &CStr = c"#{?notes_only,#{key_prefix} #{p|#{key_string_width}:key_string} #{?key_note,#{key_note},#{key_command}},bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} -T #{p|#{key_table_width}:key_table} #{p|#{key_string_width}:#{q|a:key_string}} #{key_command}}";
pub static cmd_list_keys_entry: CommandEntry = CommandEntry {
    name: c"list-keys",
    alias: Some(c"lsk"),
    args: ArgumentParseSpec {
        template: c"1aF:NO:P:rT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_keys_exec,
};
unsafe fn cmd_list_keys_get_prefix(core: crate::app::core::CoreHandle, arguments: &Args) -> BString {
    if let Some(prefix) = arguments.get(b'P') {
        return BString::from(prefix);
    }
    let prefix = Key::from(option_number(core.state(), OptionOwner::GlobalSession, b"prefix") as u64);
    if prefix == Key::NONE {
        return BString::default();
    }
    prefix.name(false)
}
fn cmd_list_keys_get_width(bindings: &[KeyBinding]) -> u32 {
    let mut keywidth = 0;
    for binding in bindings {
        let key_name = binding
            .key()
            .name(false);
        let width = utf8_width(&key_name);
        if width > keywidth {
            keywidth = width;
        }
    }
    keywidth
}
fn cmd_list_keys_get_table_width(bindings: &[KeyBinding]) -> u32 {
    let mut tablewidth = 0;
    for binding in bindings {
        let width = utf8_width(binding.table_name());
        if width > tablewidth {
            tablewidth = width;
        }
    }
    tablewidth
}
fn cmd_list_keys_get_root_and_prefix(criteria: &mut SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table_name in [b"prefix".as_slice(), b"root".as_slice()] {
        if let Some(table) = KeyTableRef::lookup(table_name, false) {
            bindings.extend(sort_get_key_bindings_table(table.table(), criteria));
        }
    }
    bindings
}
fn cmd_list_keys_filter_key_list(bindings: &mut Vec<KeyBinding>, filter_notes: bool, only: Option<Key>) {
    bindings.retain(|binding| {
        let key = binding
            .key()
            .base_with_modifiers();
        only.is_none_or(|only| only == key)
            && !(filter_notes
                && binding
                    .note()
                    .is_none())
    });
}
unsafe fn cmd_list_keys_format_add_key_binding(tree: &mut FormatTree, binding: &KeyBinding, prefix: &[u8]) {
    if binding.repeat() {
        tree.add(b"key_repeat", |value| value.bytes(b"1"));
    } else {
        tree.add(b"key_repeat", |value| value.bytes(b"0"));
    }
    if let Some(note) = binding.note() {
        tree.add(b"key_note", |value| value.bytes(note));
    } else {
        tree.add(b"key_note", |_| {});
    }
    tree.add(b"key_prefix", |value| value.bytes(prefix));
    tree.add(b"key_table", |value| value.bytes(binding.table_name()));
    tree.add_owned(
        b"key_string",
        binding
            .key()
            .name(false),
    );
    let command = binding
        .command_list()
        .print(CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS);
    tree.add(b"key_command", |value| value.bytes(&command));
}
unsafe fn cmd_list_keys_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let tc: *mut Client = ctx.target_client();
    let mut table: Option<KeyTableRef> = None;
    let mut only: Key = Key::UNKNOWN;
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let key_name = arguments.string(0);
    if let Some(key_name) = key_name {
        only = Key::from_name(key_name).unwrap_or(Key::UNKNOWN);
        if only == Key::UNKNOWN {
            ctx.error_fmt(|message| {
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
        == SortOrder::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let table_name = arguments.get(b'T');
    if let Some(table_name) = table_name {
        table = KeyTableRef::lookup(table_name, false);
        if table.is_none() {
            ctx.error_fmt(|message| {
                message.bytes(b"table ");
                message.bytes(table_name);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        }
    }
    let prefix = cmd_list_keys_get_prefix(ctx.core_handle(), arguments);
    let single = arguments.flag_count(b'1') != 0;
    let notes_only = arguments.flag_count(b'N') != 0;
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| BStr::new(LIST_KEYS_TEMPLATE.to_bytes()));
    let mut sorted_bindings = if let Some(table) = &table {
        sort_get_key_bindings_table(table.table(), &raw mut sort_crit)
    } else if notes_only {
        cmd_list_keys_get_root_and_prefix(&mut sort_crit)
    } else {
        sort_get_key_bindings(&raw mut sort_crit)
    };
    let filter_notes = notes_only && arguments.flag_count(b'a') == 0;
    let filter_key = (only != Key::UNKNOWN).then_some(only);
    cmd_list_keys_filter_key_list(&mut sorted_bindings, filter_notes, filter_key);
    if filter_key.is_some() && sorted_bindings.is_empty() {
        ctx.error_fmt(|message| {
            message.bytes(b"unknown key: ");
            message.bytes(key_name.expect("a key filter was requested"));
        });
        return Err(CmdError);
    }
    if single {
        sorted_bindings.truncate(1);
    }
    let mut ft = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
    ft.defaults(tc, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: `ft` is the live tree returned above and is freed after this borrow ends.
    let tree = &mut *ft;
    let has_repeat = sorted_bindings
        .iter()
        .any(KeyBinding::repeat);
    tree.add(b"notes_only", |value| write!(value, "{}", u8::from(notes_only)));
    tree.add(b"key_has_repeat", |value| write!(value, "{}", u8::from(has_repeat)));
    tree.add(b"key_string_width", |value| write!(value, "{}", cmd_list_keys_get_width(&sorted_bindings)));
    tree.add(b"key_table_width", |value| write!(value, "{}", cmd_list_keys_get_table_width(&sorted_bindings)));
    for binding in &sorted_bindings {
        cmd_list_keys_format_add_key_binding(tree, binding, &prefix);
        let line = tree.expand(template);
        if single
            && !tc.is_null()
            && !(*tc)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            status_message_set(tc, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.bytes(&line));
        } else if !line.is_empty() {
            ctx.print_data(&line);
        }
        if single {
            break;
        }
    }
    Ok(CmdFlow::Normal)
}
