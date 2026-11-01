use bstr::{BStr, BString};
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_config::key_bindings::key_binding::KeyBinding;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_config::options::option_owner::OptionOwner;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{CommandError, ConfigError, Error, KernelError, Result};
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_language::cmd_list::CmdListPrint;
use soma_language::command::Command;
use soma_platform::text_diagnostics::{LoggedCharacterTable, WidthTableExt};
use soma_text::width::width_table::WidthTable;
use soma_ui::sort::{sort_get_key_bindings, sort_order_from_string};
use soma_ui::status::status_line::status_message_plain;

/// Default list-keys format: aligned notes in notes-only mode, otherwise reusable bind-key commands.
pub const LIST_KEYS_TEMPLATE: &str = "#{?notes_only,#{key_prefix} #{p|#{key_string_width}:key_string} #{?key_note,#{key_note},#{key_command}},bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} -T #{p|#{key_table_width}:key_table} #{p|#{key_string_width}:#{q|a:key_string}} #{key_command}}";
pub(crate) const CMD_LIST_KEYS_EXEC: CmdExec = cmd_list_keys_exec;
/// Ports `cmd_list_keys_get_prefix()` from `cmd-list-keys.c`.
/// Names the global session prefix; an unbound prefix produces empty text.
fn cmd_list_keys_get_prefix(prefix: Key, characters: &LoggedCharacterTable) -> BString {
    if prefix == Key::NONE {
        return BString::default();
    }
    prefix.name(characters, false)
}
/// Combines `cmd_list_keys_get_width()` and `cmd_list_keys_get_table_width()` from `cmd-list-keys.c`.
/// Measures maximum displayed key and table widths in terminal cells for aligned formatting.
fn cmd_list_keys_get_widths(
    widths: &WidthTable,
    characters: &LoggedCharacterTable,
    bindings: &[KeyBinding],
) -> (u32, u32) {
    let (mut key_width, mut table_width) = (0, 0);
    for binding in bindings {
        let key_name = binding
            .key()
            .name(characters, false);
        key_width = key_width.max(widths.width(&key_name));
        table_width = table_width.max(widths.width(binding.table_name()));
    }
    (key_width, table_width)
}
/// Ports `cmd_list_keys_get_root_and_prefix()` from `cmd-list-keys.c`.
/// Collects sorted prefix bindings before sorted root bindings, omitting absent tables.
fn cmd_list_keys_get_root_and_prefix(
    prefix: Option<KeyTableRef>,
    root: Option<KeyTableRef>,
    criteria: &mut SortCriteria,
) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table in [prefix, root]
        .into_iter()
        .flatten()
    {
        bindings.extend(
            table
                .table()
                .sorted_bindings(criteria),
        );
        table.release();
    }
    bindings
}
/// Ports `cmd_list_keys_filter_key_list()` from `cmd-list-keys.c`.
/// Retains bindings matching an optional base/modifier key and, when requested, a present note.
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
/// Ports `cmd_list_keys_format_add_key_binding()` from `cmd-list-keys.c`.
/// Replaces per-binding format values, serializing commands escaped and without group wrappers.
fn cmd_list_keys_format_add_key_binding(tree: &mut FormatTree<'_>, binding: &KeyBinding, prefix: &[u8]) {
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
                tree.borrow()
                    .characters(),
                false,
            ),
    );
    let command = binding
        .command_list()
        .print(CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS);
    tree.add(b"key_command", |value| value.bytes(&command));
}
/// Executes `list-keys`, port of `cmd_list_keys_exec()` in `cmd-list-keys.c`.
/// Selects `-T`/key bindings, `-N` notes (`-a` includes unnoted keys), `-O`/`-r` order, and `-F`/`-P`
/// formatting. `-1` shows one result in status for non-control clients; invalid keys/tables/orders
/// or a key filter with no matches are reported as errors.
/// # Panics
/// Panics if a validated key filter no longer has its argument.
/// # Errors
/// Reports invalid keys, sorting or tables and unmatched key filters before listing output.
fn cmd_list_keys_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let queue_item = CommandQueues::new(command_pack).item(ctx.item_id());
    let (target_client, _) = queue_item.target_keys();
    let mut table: Option<KeyTableRef> = None;
    let mut sort_crit: SortCriteria = SortCriteria::new(SortOrder::SORT_ACTIVITY, 0, &[]);
    // Step 1: validate key, sort order and table in the original error-priority order.
    let only = list_key_filter(command, ctx)?;
    sort_crit.set_order(match arguments.get(b'O') {
        Some(order) => sort_order_from_string(order),
        None => sort_order_from_string(b""),
    });
    if sort_crit.order() == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    sort_crit.set_reversed(arguments.flag_count(b'r') as i32);
    let table_name = arguments.get(b'T');
    if let Some(table_name) = table_name {
        table = KeyTableRef::lookup(clients.bindings(), table_name, false);
        if table.is_none() {
            let error = Error::from(ConfigError::KeyTableUnknown {
                name: BString::from(table_name),
            });
            ctx.report(&error);
            return Err(error);
        }
    }
    let prefix = if let Some(prefix) = arguments.get(b'P') {
        BString::from(prefix)
    } else {
        let prefix = Key::from(
            clients
                .options()
                .at(OptionOwner::GlobalSession)
                .number(b"prefix") as u64,
        );
        cmd_list_keys_get_prefix(prefix, clients.characters())
    };
    // Step 2: collect and filter before measuring widths, so alignment uses exactly the displayed rows.
    let sorted_bindings = listed_bindings(command, ctx, table.as_ref(), &mut sort_crit, only);
    // An explicit -T owner spans row formatting, including callbacks, but errors release it too.
    let result = match sorted_bindings {
        Ok(sorted_bindings) => {
            // Step 3: expand each retained row, preserving status-only output for a single non-control client.
            print_key_bindings(command, ctx, target_client, &sorted_bindings, &prefix);
            Ok(QueueFlow::Normal)
        }
        Err(error) => Err(error),
    };
    if let Some(table) = table {
        table.release();
    }
    result
}

/// Validates the optional key filter from `cmd_list_keys_exec()` before sort and table lookup.
/// `UNKNOWN` means no filter; valid keys are reduced to their base and modifier bits.
/// # Errors
/// Reports and returns an invalid supplied key name.
fn list_key_filter(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<Key> {
    let Some(name) = command
        .args()
        .string(0)
    else {
        return Ok(Key::UNKNOWN);
    };
    let command_pack = ctx.command_borrow();
    let key = Key::from_name(
        command_pack
            .mux()
            .widths(),
        command_pack
            .clients()
            .characters(),
        name,
    )
    .unwrap_or(Key::UNKNOWN);
    if key == Key::UNKNOWN {
        let error = Error::from(KernelError::KeyInvalid {
            name: BString::from(name),
        });
        ctx.report(&error);
        return Err(error);
    }
    Ok(key.base_with_modifiers())
}

/// Collects the sorted and filtered binding snapshot from `cmd_list_keys_exec()`.
/// Notes without an explicit table use prefix then root ordering; `-1` truncates after filtering.
/// # Panics
/// Panics if a non-UNKNOWN key filter lacks its validated argument.
/// # Errors
/// Reports an unknown key when the requested filter has no matching binding.
fn listed_bindings(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    table: Option<&KeyTableRef>,
    sort_crit: &mut SortCriteria,
    only: Key,
) -> Result<Vec<KeyBinding>> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let notes_only = arguments.flag_count(b'N') != 0;
    let single = arguments.flag_count(b'1') != 0;
    let key_name = arguments.string(0);
    let mut sorted_bindings = if let Some(table) = table {
        table
            .table()
            .sorted_bindings(sort_crit)
    } else if notes_only {
        let prefix = KeyTableRef::lookup(clients.bindings(), b"prefix", false);
        let root = KeyTableRef::lookup(clients.bindings(), b"root", false);
        cmd_list_keys_get_root_and_prefix(prefix, root, sort_crit)
    } else {
        sort_get_key_bindings(clients.bindings(), sort_crit)
    };
    let filter_notes = notes_only && arguments.flag_count(b'a') == 0;
    let filter_key = (only != Key::UNKNOWN).then_some(only);
    cmd_list_keys_filter_key_list(&mut sorted_bindings, filter_notes, filter_key);
    if filter_key.is_some() && sorted_bindings.is_empty() {
        let error = Error::from(KernelError::KeyUnknown {
            name: BString::from(key_name.expect("a key filter was requested")),
        });
        ctx.report(&error);
        return Err(error);
    }
    if single {
        sorted_bindings.truncate(1);
    }
    Ok(sorted_bindings)
}

/// Formats the retained rows from `cmd_list_keys_exec()` while their binding and prefix snapshots live.
/// Output can re-enter client state; control status eligibility is checked for each row at the original time.
fn print_key_bindings(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    target_client: Option<ClientKey>,
    sorted_bindings: &[KeyBinding],
    prefix: &[u8],
) {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let notes_only = arguments.flag_count(b'N') != 0;
    let single = arguments.flag_count(b'1') != 0;
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| BStr::new(LIST_KEYS_TEMPLATE.as_bytes()));
    let mut ft = FormatTree::new_for_keys(
        command_pack.formats(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
        FormatFlags::empty(),
    );
    ft.defaults(target_client, None, None, None);
    let tree = &mut *ft;
    let has_repeat = sorted_bindings
        .iter()
        .any(KeyBinding::repeat);
    tree.add(b"notes_only", |value| write!(value, "{}", u8::from(notes_only)));
    tree.add(b"key_has_repeat", |value| write!(value, "{}", u8::from(has_repeat)));
    let (key_width, table_width) = cmd_list_keys_get_widths(
        command_pack
            .mux()
            .widths(),
        clients.characters(),
        sorted_bindings,
    );
    tree.add(b"key_string_width", |value| write!(value, "{key_width}"));
    tree.add(b"key_table_width", |value| write!(value, "{table_width}"));
    for binding in sorted_bindings {
        cmd_list_keys_format_add_key_binding(tree, binding, prefix);
        let line = tree.expand(template);
        let show_status = single
            && clients.with_clients(|clients| {
                target_client
                    .and_then(|key| clients.client(key))
                    .is_some_and(|client| {
                        !client
                            .flags()
                            .contains(ClientFlags::CONTROL)
                    })
            });
        if show_status {
            status_message_plain(command_pack.ui(), target_client, |message| message.bytes(&line));
        } else if !line.is_empty() {
            ctx.print_data(&line);
        }
        if single {
            break;
        }
    }
}
