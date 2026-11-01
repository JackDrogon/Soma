use std::ptr;

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_command::target::options::{SelectedOptionStore, scope_from_flags, scope_from_name};
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_name::OptionName;
use soma_config::options::schema::{OptionFlags, OptionScope};
use soma_config::options::table::OPTIONS_TABLE;
use soma_events::events::Events;
use soma_events::hooks::hook_monitor::HookMonitor;
use soma_events::monitor::monitor_ref::MonitorRef;
use soma_events::monitor::subscription::MonitorTargetKind;
use soma_format::expander::format_single_from_target;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::error::{Code, ConfigError, Error, OptionName as ErrorOptionName};
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::option::{CMD_SHOW_HOOKS_ENTRY, CMD_SHOW_WINDOW_OPTIONS_ENTRY};
use soma_language::command::Command;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::c_string::c_string_bytes;
pub(crate) const SHOW_OPTIONS_TEMPLATE: &str = "#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}";
pub(crate) const SHOW_HOOKS_MONITOR_TEMPLATE: &str =
    "#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}";
pub(crate) const CMD_SHOW_OPTIONS_EXEC: CmdExec = cmd_show_options_exec;

/// Owned option display snapshot, including array/inheritance markers and optional hook-monitor data.
/// Separates borrowed option storage from format expansion and client output that can re-enter state.
struct ShownOption {
    name: BString,
    value: BString,
    array_key: Option<BString>,
    parent: bool,
    is_array: bool,
    is_string: bool,
    is_hook: bool,
    is_user: bool,
    has_value: bool,
    fire_count: u32,
    fire_time: i64,
    monitor: Option<(BString, BString)>,
}

/// Captures entry metadata alongside an already serialized value and its display/inheritance markers.
fn shown_option(
    entry: &OptionEntry,
    value: BString,
    array_key: Option<BString>,
    parent: bool,
    is_hook: bool,
    is_user: bool,
    has_value: bool,
) -> ShownOption {
    ShownOption {
        name: BString::from(entry.name()),
        value,
        array_key,
        parent,
        is_array: entry.is_array(),
        is_string: entry.is_string(),
        is_hook,
        is_user,
        has_value,
        fire_count: entry.fire_count(),
        fire_time: entry.fire_time(),
        monitor: None,
    }
}

/// Snapshots a scalar, selected array key, or every array item without retaining storage borrows.
/// Empty arrays produce one valueless display record rather than disappearing from the listing.
fn cmd_show_options_snapshot(
    characters: &LoggedCharacterTable,
    entry: &OptionEntry,
    array_key: Option<&[u8]>,
    parent: bool,
) -> Vec<ShownOption> {
    let definition = entry.definition();
    let is_hook = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    });
    let is_user = definition.is_none();
    if let Some(array_key) = array_key {
        let value = entry.to_bytes(characters, Some(c_string_bytes(array_key)), false);
        return vec![shown_option(entry, value, Some(array_key.into()), parent, is_hook, is_user, true)];
    }
    if !entry.is_array() {
        let value = entry.to_bytes(characters, None, false);
        return vec![shown_option(entry, value, None, parent, is_hook, is_user, true)];
    }
    let mut snapshot = Vec::new();
    for item in entry.array_items() {
        let key = item.key();
        let value = entry.to_bytes(characters, Some(c_string_bytes(&key)), false);
        snapshot.push(shown_option(entry, value, Some(key), parent, is_hook, is_user, true));
    }
    if snapshot.is_empty() {
        snapshot.push(shown_option(entry, BString::default(), None, parent, is_hook, is_user, false));
    }
    snapshot
}

/// Captures a serialized monitor's target syntax, format, and firing statistics for `show-hooks -B`.
fn cmd_show_monitor_snapshot(
    entry: &OptionEntry,
    value: BString,
    (r#type, id, format): (MonitorTargetKind, i32, &[u8]),
    monitor: Option<MonitorRef<'_>>,
) -> ShownOption {
    let target = match r#type {
        MonitorTargetKind::MONITOR_SESSION => BString::default(),
        MonitorTargetKind::MONITOR_PANE => BString::from(format!("%{id}").into_bytes()),
        MonitorTargetKind::MONITOR_ALL_PANES => BString::from(b"%*"),
        MonitorTargetKind::MONITOR_WINDOW => BString::from(format!("@{id}").into_bytes()),
        MonitorTargetKind::MONITOR_ALL_WINDOWS => BString::from(b"@*"),
        _ => BString::default(),
    };
    ShownOption {
        name: BString::from(entry.name()),
        value,
        array_key: None,
        parent: false,
        is_array: false,
        is_string: true,
        is_hook: true,
        is_user: true,
        has_value: true,
        fire_count: monitor.map_or(0, |monitor| monitor.fire_count(entry.name())),
        fire_time: monitor.map_or(0, |monitor| monitor.fire_time(entry.name())),
        monitor: Some((target, BString::from(format))),
    }
}

/// Executes `show-options`, `show-window-options`, and `show-hooks`, port of `cmd_show_options_exec()`
/// in `cmd-show-options.c`. Resolves `-t` and `-g`/`-s`/`-w`/`-p` scope, optionally includes inherited
/// values (`-A`), hooks (`-H`) or monitors (`-B`), and formats via `-F`/`-v`. `-q` suppresses lookup
/// failures; otherwise invalid/ambiguous names and missing scope targets are reported.
/// # Panics
/// Panics if counted option text or the resolved scope owner is absent, or a hook monitor has the wrong erased type.
/// # Errors
/// Reports invalid/ambiguous names, missing scope targets and absent user options unless quiet mode suppresses them.
fn cmd_show_options_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let (target_client, _) = CommandQueues::new(command_pack)
        .item(ctx.item_id())
        .target_keys();
    let window = ptr::eq(command.entry(), &CMD_SHOW_WINDOW_OPTIONS_ENTRY);
    // Step 1: all-option requests resolve scope from flags without parsing a name.
    if arguments.count() == 0 {
        return show_requested_scope(command, ctx, target_client, window);
    }
    // Step 2: resolve the expanded name before selecting inherited values or monitor metadata.
    let argument = format_single_from_target(
        command_pack.formats(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("show-options argument exists"),
    );
    let matched = match OptionName::resolve(&argument) {
        Ok(matched) => matched,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(QueueFlow::Normal);
            }
            let error = Error::from(match error.code() {
                Code::Config(ConfigError::OptionAmbiguous {
                    ..
                }) => ConfigError::OptionAmbiguous {
                    name: ErrorOptionName::Supplied(argument),
                },
                _ => ConfigError::OptionInvalid {
                    name: argument,
                },
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 3: snapshot before printing so no option-store borrow crosses output.
    show_named_option(command, ctx, target_client, window, &matched, argument)
}

/// Snapshots hook-monitor metadata from `cmd_show_hooks_print_monitor()` while its option is borrowed.
/// The returned display record owns all text and may be printed after the store borrow ends.
fn snapshot_hook_monitor(ctx: &CmdCtx<'_, '_>, entry: &OptionEntry) -> Option<ShownOption> {
    let command = ctx.command_borrow();
    let hook = HookMonitor::new(
        command
            .ui()
            .hook_monitors(),
        entry.monitor()?,
    )?;
    let value = hook.to_bytes(entry.name())?;
    let target = hook.target();
    let monitor = hook
        .key()
        .map(|key| {
            MonitorRef::new(
                command
                    .ui()
                    .monitors(),
                key,
            )
        });
    Some(cmd_show_monitor_snapshot(entry, value, target, monitor))
}

/// Executes the no-name scope branch of `cmd_show_options_exec()`; monitor listings keep store order.
/// # Errors
/// Reports scope lookup failures unless `-q` makes the request a successful no-op.
fn show_requested_scope(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    target_client: Option<ClientKey>,
    window: bool,
) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let (scope, mut options) = match scope_from_flags(mux.globals(), mux.mux(), arguments, window, target) {
        Ok(found) => found,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(QueueFlow::Normal);
            }
            ctx.report(&error);
            return Err(error);
        }
    };
    if ptr::eq(command.entry(), &CMD_SHOW_HOOKS_ENTRY) && arguments.flag_count(b'B') != 0 {
        let names: Vec<_> = options.with(|options| {
            options
                .entries()
                .map(|entry| BString::from(entry.name()))
                .collect()
        });
        let monitors: Vec<_> = names
            .into_iter()
            .filter_map(|name| {
                options.with_mut(|options| {
                    options
                        .get_only(&name)
                        .and_then(|entry| snapshot_hook_monitor(ctx, entry))
                })
            })
            .collect();
        for monitor in &monitors {
            cmd_show_options_print(ctx, command, target_client, monitor);
        }
        return Ok(QueueFlow::Normal);
    }
    cmd_show_options_all(ctx, command, target_client, scope, options)
}

/// Shows the resolved-name branch of `cmd_show_options_exec()` after name expansion and matching.
/// Scope lookup precedes inheritance and monitor snapshots; all output follows the final store borrow.
/// # Errors
/// Reports scope or missing user-option errors unless quiet mode suppresses them.
fn show_named_option(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    target_client: Option<ClientKey>,
    window: bool,
    matched: &OptionName,
    argument: BString,
) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let name_bytes = matched.name();
    let array_key = matched.key();
    let (scope, options) = match scope_from_name(mux.globals(), mux.mux(), arguments, window, name_bytes, target)
    {
        Ok(found) => found,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(QueueFlow::Normal);
            }
            ctx.report(&error);
            return Err(error);
        }
    };
    let owner = options.owner(scope, target);
    let local = options.with(|options| {
        options
            .get_only(name_bytes)
            .is_some()
    });
    let parent = arguments.flag_count(b'A') != 0 && !local;
    let show_monitor = ptr::eq(command.entry(), &CMD_SHOW_HOOKS_ENTRY) && arguments.flag_count(b'B') != 0;
    let user_option = name_bytes.first() == Some(&b'@');
    let snapshot_entry = |option: Option<&OptionEntry>, parent: bool| {
        snapshot_named_option(ctx, option, array_key, parent, show_monitor, user_option)
    };
    let (monitor, shown, invalid_user_option) = if parent {
        let option_views = command_pack
            .clients()
            .options();
        option_views
            .at(owner)
            .with_entry(name_bytes, |option| snapshot_entry(option, true))
    } else {
        options.with(|options| snapshot_entry(options.get_only(name_bytes), false))
    };
    if let Some(monitor) = monitor.as_ref() {
        cmd_show_options_print(ctx, command, target_client, monitor);
    } else {
        for option in &shown {
            cmd_show_options_print(ctx, command, target_client, option);
        }
    }
    if invalid_user_option && arguments.flag_count(b'q') == 0 {
        let error = Error::from(ConfigError::OptionInvalid {
            name: argument,
        });
        ctx.report(&error);
        return Err(error);
    }
    Ok(QueueFlow::Normal)
}

/// Captures the selected scalar/array/monitor view from `cmd_show_options_exec()` under its store borrow.
/// Empty arrays suppress inherited markers; a missing user entry is returned separately for later reporting.
fn snapshot_named_option(
    ctx: &CmdCtx<'_, '_>,
    option: Option<&OptionEntry>,
    array_key: Option<&[u8]>,
    mut parent: bool,
    show_monitor: bool,
    user_option: bool,
) -> (Option<ShownOption>, Vec<ShownOption>, bool) {
    let command = ctx.command_borrow();
    let monitor = if show_monitor && option.is_some() {
        option.and_then(|entry| snapshot_hook_monitor(ctx, entry))
    } else {
        None
    };
    let shown = if let Some(option) = option.filter(|_| !show_monitor) {
        if array_key.is_none()
            && option.is_array()
            && option
                .array_items()
                .next()
                .is_none()
        {
            parent = false;
        }
        cmd_show_options_snapshot(
            command
                .formats()
                .characters(),
            option,
            array_key,
            parent,
        )
    } else {
        Vec::new()
    };
    (monitor, shown, option.is_none() && user_option)
}

/// Ports the option-print path of `cmd-show-options.c`, expanding a snapshot with `-F` or defaults.
/// Skips default value-only output for empty arrays and drops the format tree before client output.
fn cmd_show_options_print(
    ctx: &CmdCtx<'_, '_>,
    command: &Command,
    target_client: Option<ClientKey>,
    option: &ShownOption,
) {
    let arguments = command.args();
    let default_template = if option
        .monitor
        .is_some()
    {
        SHOW_HOOKS_MONITOR_TEMPLATE
    } else {
        SHOW_OPTIONS_TEMPLATE
    };
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| bstr::BStr::new(default_template.as_bytes()));
    if option.is_array
        && !option.has_value
        && arguments
            .get(b'F')
            .is_none()
        && arguments.flag_count(b'v') != 0
    {
        return;
    }
    let command_pack = ctx.command_borrow();
    let mut tree = FormatTree::new_for_keys(
        command_pack.formats(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
        FormatFlags::empty(),
    );
    let target = ctx.target();
    tree.defaults_by_key(target_client, target.session_key(), target.winlink_key(), target.pane_key());
    // Drop the tree before printing, which can dispatch client output.
    tree.add(b"option_name", |message| message.bytes(&option.name));
    tree.add(b"option_value", |message| message.bytes(&option.value));
    for (field, field_value) in [
        (b"option_value_only".as_slice(), arguments.flag_count(b'v') as i32),
        (b"option_is_parent".as_slice(), option.parent as i32),
        (b"option_is_array".as_slice(), option.is_array as i32),
        (b"option_is_string".as_slice(), option.is_string as i32),
        (b"option_is_hook".as_slice(), option.is_hook as i32),
        (b"option_is_user".as_slice(), option.is_user as i32),
        (b"option_has_value".as_slice(), option.has_value as i32),
    ] {
        tree.add(field, |message| write!(message, "{field_value}"));
    }
    if ptr::eq(command.entry(), &CMD_SHOW_HOOKS_ENTRY) {
        tree.add(b"hook_fire_count", |message| write!(message, "{}", option.fire_count));
        if option.fire_time != 0 {
            tree.add_time(b"hook_fire_time", option.fire_time);
        }
    }
    if let Some(array_key) = &option.array_key {
        tree.add(b"option_array_key", |message| message.bytes(array_key));
        tree.add(b"option_has_array_key", |message| message.bytes(b"1"));
    } else {
        tree.add(b"option_array_key", |_| {});
        tree.add(b"option_has_array_key", |message| message.bytes(b"0"));
    }
    if let Some((target, format)) = &option.monitor {
        tree.add(b"hook_monitor_target", |message| message.bytes(target));
        tree.add(b"hook_monitor_format", |message| message.bytes(format));
    }
    let line = tree.expand(template);
    drop(tree);
    ctx.print_data(&line);
}
/// Ports `cmd_show_options_all()` from `cmd-show-options.c`.
/// Snapshots user entries before built-in definitions, applying scope/hook and `-A` inheritance rules,
/// then prints after releasing option-storage borrows so output may safely re-enter the core.
/// # Panics
/// Panics if the selected local store owner is no longer live.
/// # Errors
/// This listing has no command-error path once its scope has been resolved.
fn cmd_show_options_all(
    ctx: &CmdCtx<'_, '_>,
    command: &Command,
    target_client: Option<ClientKey>,
    scope: OptionScope,
    mut options: SelectedOptionStore<'_>,
) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let option_views = command_pack
        .clients()
        .options();
    let owner = options.owner(scope, ctx.target());
    // Step 1: retain user options in store order before visiting schema definitions.
    let mut shown = shown_user_options(ctx, command, &mut options);
    // Step 2: append schema values in definition order, resolving inherited values only when requested.
    for definition in OPTIONS_TABLE {
        if !definition
            .scope
            .contains(scope)
        {
            continue;
        }
        let showing_hooks = ptr::eq(command.entry(), &CMD_SHOW_HOOKS_ENTRY);
        let is_hook = definition
            .flags
            .contains(OptionFlags::HOOK);
        if (showing_hooks && !is_hook) || (!showing_hooks && arguments.flag_count(b'H') == 0 && is_hook) {
            continue;
        }
        let name = definition
            .name
            .as_bytes();
        let mut snapshots = options.with(|options| {
            options
                .get_only(name)
                .map_or_else(Vec::new, |option| {
                    cmd_show_options_snapshot(
                        command_pack
                            .formats()
                            .characters(),
                        option,
                        None,
                        false,
                    )
                })
        });
        if snapshots.is_empty() && arguments.flag_count(b'A') != 0 {
            snapshots = option_views
                .at(owner)
                .with_entry(name, |option| {
                    option.map_or_else(Vec::new, |option| {
                        cmd_show_options_snapshot(
                            command_pack
                                .formats()
                                .characters(),
                            option,
                            None,
                            true,
                        )
                    })
                });
        }
        shown.append(&mut snapshots);
    }
    // Step 3: release every option borrow before formatted output can re-enter state.
    for option in &shown {
        cmd_show_options_print(ctx, command, target_client, option);
    }
    Ok(QueueFlow::Normal)
}

/// Captures the user-entry pass of `cmd_show_options_all()` without printing inside a store borrow.
/// Hook membership and `-H` filtering are evaluated for each still-live entry in original name order.
fn shown_user_options(
    ctx: &CmdCtx<'_, '_>,
    command: &Command,
    options: &mut SelectedOptionStore<'_>,
) -> Vec<ShownOption> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let user_names: Vec<_> = options.with(|options| {
        options
            .entries()
            .filter(|option| {
                option
                    .definition()
                    .is_none()
            })
            .map(|entry| BString::from(entry.name()))
            .collect()
    });
    let mut shown = Vec::new();
    for name in user_names {
        let mut snapshots = options.with_mut(|options| {
            let Some(option) = options.get_only(&name) else {
                return Vec::new();
            };
            let is_user_hook = name.first() == Some(&b'@')
                && (Events::new(
                    command_pack
                        .ui()
                        .events()
                        .dispatch(),
                )
                .is_hook_event(&name)
                    || option
                        .monitor()
                        .is_some());
            if !ptr::eq(command.entry(), &CMD_SHOW_HOOKS_ENTRY) {
                if !is_user_hook || arguments.flag_count(b'H') != 0 {
                    return cmd_show_options_snapshot(
                        command_pack
                            .formats()
                            .characters(),
                        option,
                        None,
                        false,
                    );
                }
            } else if is_user_hook {
                return cmd_show_options_snapshot(
                    command_pack
                        .formats()
                        .characters(),
                    option,
                    None,
                    false,
                );
            }
            Vec::new()
        });
        shown.append(&mut snapshots);
    }
    shown
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_command::parser::command_parse_input::CommandParseInput;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::option_owner::OptionOwner;
    use soma_language::cmd_list::{CmdList, CmdListPrint};
    use soma_queue::queue_item_batch::cmdq_get_command;

    use crate::table;
    use crate::test_fixtures::CommandFixture;

    #[test]
    fn show_hooks_preserves_monitor_spelling_and_fire_counts() {
        use soma_command::parser;
        use soma_kernel::client_flags;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root::control;
        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let client = control::queued_client(&core);
            core.client_borrow().with_clients_mut(|clients| clients.client_mut(client).unwrap().apply_flags(
                client_flags::ClientFlags::CONTROL,
                client_flags::ClientFlags::empty(),
            ));
            let commands = parser::entry::parse(core.command_borrow(),
                b"set-hook -g -B '@probe:%*:#{pane_title}' ; show-hooks -g -B -F '#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}:#{hook_fire_count}' @probe",
                None,
            ).unwrap();
            core.client_borrow().admission().append(Some(client), cmdq_get_command(commands, None));
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 2);
            let replies = control::replies(&core, client);
            let values: Vec<_> = replies.into_iter().filter(|line| !line.starts_with(b"%")).collect();
            assert_eq!(values, [b"@probe:%*:#{pane_title}:0".to_vec()]);
            driver.shutdown().await.unwrap();
        }).unwrap();
    }

    #[test]
    fn command_option_print_modes_and_show_output_keep_exact_bytes() {
        use soma_command::parser;
        use soma_config::options;
        use soma_kernel::client_flags;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root::control;
        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .entry_or_insert(options::option_def::OptionDef::find(b"default-client-command").unwrap());
            let list = parser::entry::parse_config(
                core.command_borrow(),
                b"display-message first ; display-message second\ndisplay-message third",
                &mut CommandParseInput::default(),
            )
            .unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_command(b"default-client-command", list);
            let stored: Rc<CmdList> = core
                .options(OptionOwner::Global)
                .command(b"default-client-command")
                .unwrap();
            let plain = b"display-message first ; display-message second ;; display-message third";
            for (escaped, no_groups, expected) in [
                (false, false, plain.as_slice()),
                (
                    true,
                    false,
                    b"display-message first \\; display-message second \\;\\; display-message third".as_slice(),
                ),
                (
                    false,
                    true,
                    b"display-message first ; display-message second ; display-message third".as_slice(),
                ),
                (
                    true,
                    true,
                    b"display-message first \\; display-message second \\; display-message third".as_slice(),
                ),
            ] {
                let mut flags = CmdListPrint::empty();
                flags.set(CmdListPrint::ESCAPED, escaped);
                flags.set(CmdListPrint::NO_GROUPS, no_groups);
                assert_eq!(stored.print(flags), expected);
            }
            let client = control::queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(client_flags::ClientFlags::CONTROL, client_flags::ClientFlags::empty())
                });
            let show = parser::entry::parse(
                core.command_borrow(),
                b"show-options -s default-client-command ; show-options -sv default-client-command",
                None,
            )
            .unwrap();
            core.client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(show, None));
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 2);
            let replies = control::replies(&core, client);
            let values: Vec<_> = replies
                .into_iter()
                .filter(|line| !line.starts_with(b"%"))
                .collect();
            assert_eq!(values, [[b"default-client-command ".as_slice(), plain].concat(), plain.to_vec()]);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
