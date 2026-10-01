use crate::app::server_client::ClientFlags;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::FormatContext;
pub use crate::format::FormatTree;
use crate::ui::sort::{
    SortCriteria, SortOrder, sort_get_key_bindings, sort_get_key_bindings_table, sort_order_from_string,
};
use crate::ui::status::status_message_set;
use bstr::{BStr, BString};
use std::ffi::CStr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
use crate::config::key_bindings::{KeyBinding, KeyTableRef};
pub use crate::config::key_string::Key;
use crate::config::options::{OptionOwner, number as option_number};
use crate::terminal::utf8::Utf8State;

pub const FORMAT_NONE: i32 = 0;
pub const CMD_LIST_PRINT_ESCAPED: i32 = 0x1;
pub const CMD_LIST_PRINT_NO_GROUPS: i32 = 0x2;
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
fn cmd_list_keys_get_prefix(core: &crate::app::core::CoreState, arguments: &Args) -> BString {
    if let Some(prefix) = arguments.get(b'P') {
        return BString::from(prefix);
    }
    let prefix = Key::from(option_number(core, OptionOwner::GlobalSession, b"prefix") as u64);
    if prefix == Key::NONE {
        return BString::default();
    }
    prefix.name(core.utf8(), false)
}
fn cmd_list_keys_get_widths(utf8: &Utf8State, bindings: &[KeyBinding]) -> (u32, u32) {
    let (mut key_width, mut table_width) = (0, 0);
    for binding in bindings {
        let key_name = binding
            .key()
            .name(utf8, false);
        key_width = key_width.max(utf8.width(&key_name));
        table_width = table_width.max(utf8.width(binding.table_name()));
    }
    (key_width, table_width)
}
fn cmd_list_keys_get_root_and_prefix(
    core: &crate::app::core::CoreState,
    criteria: &mut SortCriteria,
) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table_name in [b"prefix".as_slice(), b"root".as_slice()] {
        if let Some(table) = KeyTableRef::lookup(core, table_name, false) {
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
fn cmd_list_keys_format_add_key_binding(tree: &mut FormatTree, binding: &KeyBinding, prefix: &[u8]) {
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
            .name(
                tree.core()
                    .utf8(),
                false,
            ),
    );
    let command = binding
        .command_list()
        .print(CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS);
    tree.add(b"key_command", |value| value.bytes(&command));
}
fn cmd_list_keys_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let queue_item = ctx
        .core()
        .command_queues()
        .item(ctx.item_id());
    let (target_client, _) = queue_item.target_keys();
    let mut table: Option<KeyTableRef> = None;
    let mut only: Key = Key::UNKNOWN;
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: &[],
    };
    let key_name = arguments.string(0);
    if let Some(key_name) = key_name {
        only = Key::from_name(
            ctx.core()
                .utf8(),
            key_name,
        )
        .unwrap_or(Key::UNKNOWN);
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
        Some(order) => sort_order_from_string(order),
        None => sort_order_from_string(b""),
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
        table = KeyTableRef::lookup(ctx.core(), table_name, false);
        if table.is_none() {
            ctx.error_fmt(|message| {
                message.bytes(b"table ");
                message.bytes(table_name);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        }
    }
    let prefix = cmd_list_keys_get_prefix(ctx.core(), arguments);
    let single = arguments.flag_count(b'1') != 0;
    let notes_only = arguments.flag_count(b'N') != 0;
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| BStr::new(LIST_KEYS_TEMPLATE.to_bytes()));
    let mut sorted_bindings = if let Some(table) = &table {
        sort_get_key_bindings_table(table.table(), &sort_crit)
    } else if notes_only {
        cmd_list_keys_get_root_and_prefix(ctx.core(), &mut sort_crit)
    } else {
        sort_get_key_bindings(ctx.core(), &sort_crit)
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
    let mut ft = FormatTree::new_for_keys(
        ctx.core(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FORMAT_NONE,
        0,
    );
    ft.defaults(target_client, None, None, None);
    let tree = &mut *ft;
    let has_repeat = sorted_bindings
        .iter()
        .any(KeyBinding::repeat);
    tree.add(b"notes_only", |value| write!(value, "{}", u8::from(notes_only)));
    tree.add(b"key_has_repeat", |value| write!(value, "{}", u8::from(has_repeat)));
    let utf8 = ctx
        .core()
        .utf8();
    let (key_width, table_width) = cmd_list_keys_get_widths(utf8, &sorted_bindings);
    tree.add(b"key_string_width", |value| write!(value, "{key_width}"));
    tree.add(b"key_table_width", |value| write!(value, "{table_width}"));
    for binding in &sorted_bindings {
        cmd_list_keys_format_add_key_binding(tree, binding, &prefix);
        let line = tree.expand(template);
        let show_status = single
            && ctx
                .core()
                .with_registry(|registry| {
                    target_client
                        .and_then(|key| registry.client(key))
                        .is_some_and(|client| {
                            !client
                                .flags
                                .contains(ClientFlags::CONTROL)
                        })
                });
        if show_status {
            status_message_set(ctx.core(), target_client, -1, 1, 0, 0, |message| message.bytes(&line));
        } else if !line.is_empty() {
            ctx.print_data(&line);
        }
        if single {
            break;
        }
    }
    Ok(CmdFlow::Normal)
}
