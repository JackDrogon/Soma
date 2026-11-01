use std::ptr;

use bstr::{BStr, BString};
use soma_command::parser;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::options::{SelectedOptionStore, scope_from_name};
use soma_config::option_monitor::OptionMonitor;
use soma_config::options;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_name::OptionName;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionTextUpdate;
use soma_config::options::schema::{OptionKind, OptionScope};
use soma_events::events::Events;
use soma_events::hooks;
use soma_events::hooks::hooks::{HookMonitorSpec, Hooks};
use soma_events::monitor::subscription::{
    MonitorNotifyFlags, MonitorSubscription, MonitorTargetKind, monitor_parse,
};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::expander::format_single_from_target;
use soma_kernel::error::{
    Code, CommandError, ConfigError, ControlError, Error, EventsError, OptionName as ErrorOptionName, Result,
};
use soma_kernel::queue_item::QueueFlow;
use soma_language::args::Args;
use soma_language::catalogue::option::{CMD_SET_HOOK_ENTRY, CMD_SET_WINDOW_OPTION_ENTRY};
use soma_language::command::Command;
use soma_mux::window::panes::Panes;
use soma_server::option_changes::OptionChanges;
use soma_server::{event_dispatch, hook_invocations};
use soma_text::c_string::c_string_bytes;
pub(crate) const CMD_SET_OPTION_EXEC: CmdExec = cmd_set_option_exec;
/// Port of `cmd_set_hook_event_exec()`: fires an expanded custom event with the command target payload.
/// Reports and returns argument-count or name-prefix errors before dispatch; valid events pin their
/// target objects while synchronous event callbacks run.
fn cmd_set_hook_event_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    if arguments.count() == 0 {
        let error = Error::from(CommandError::ArgumentsMissing);
        ctx.report(&error);
        return Err(error);
    }
    if arguments.count() != 1 {
        let error = Error::from(CommandError::ArgumentsTooMany);
        ctx.report(&error);
        return Err(error);
    }
    let event_name = arguments
        .string(0)
        .expect("set-hook event name exists");
    let argument = format_single_from_target(command_pack.formats(), ctx.item_id(), event_name);
    if argument.first() != Some(&b'@') {
        let error = Error::from(EventsError::EventNamePrefix);
        ctx.report(&error);
        return Err(error);
    }
    let mut event = NotificationData::new();
    event.set_target_keys(command_pack.mux(), target.snapshot());
    if let Some(client) = ctx.client_key() {
        event.set_client_key(
            command_pack
                .clients()
                .clients(),
            b"client",
            client,
        );
    }
    if let Some(session) = target.session_key() {
        event.set_session_key(command_pack.mux(), b"session", session);
    }
    if let Some(window) = target.window_key() {
        event.set_window_key(command_pack.mux(), b"window", window);
    }
    let window_index = command_pack
        .mux()
        .with_registry(|registry| {
            let winlink = registry.winlink(target.winlink_key()?);
            winlink.map(|winlink| winlink.index())
        });
    if let Some(index) = window_index.or(target.index()) {
        event.set_int(b"window_index", index);
    }
    if let Some(pane) = target.pane_key() {
        event.set_pane_key(command_pack.mux(), b"pane", pane);
    }
    event_dispatch::fire(command_pack.server(), Notification::custom(&argument, event));
    Ok(QueueFlow::Normal)
}
/// Port of `cmd_set_hook_monitor_exec()`, entered only for `set-hook -B` with a subscription argument.
/// Reports argument, subscription, name-prefix and scope errors in that order. Unsetting accepts a bare
/// name and releases its monitor outside the store borrow. Only a changed value is propagated, before
/// monitor replacement; registration still proceeds when `-o` leaves the existing value unchanged.
/// # Panics
/// Panics if the parsed subscription/value or resolved scope owner is absent.
/// # Errors
/// Reports argument, subscription, prefix and scope refusals before installing a replacement monitor.
fn cmd_set_hook_monitor_exec(ctx: &CmdCtx<'_, '_>, command: &Command, window: bool) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    // Step 1: validate subscription and expand its optional value before resolving the option scope.
    let (
        MonitorSubscription {
            name,
            r#type,
            id,
            format,
        },
        monitor_value,
    ) = hook_monitor_input(ctx, command)?;
    let unset = arguments.flag_count(b'u') != 0;
    let mux = command_pack.mux();
    let (scope, mut options) = match scope_from_name(mux.globals(), mux.mux(), arguments, window, &name, target)
    {
        Ok(found) => found,
        Err(error) => {
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 2: remove outside the store borrow, or update the value before replacing the monitor.
    let events = command_pack
        .server()
        .control()
        .events();
    if unset {
        let monitor = options.with_mut(|options| {
            options
                .get_only_mut(&name)
                .and_then(OptionEntry::take_monitor)
        });
        if let Some(monitor) = monitor {
            hooks::hook_monitor_state::release_hook_monitor(events, monitor);
        }
        return Ok(QueueFlow::Normal);
    }
    let changed = if let Some(value) = monitor_value {
        options.with_mut(|options| {
            let option_is_set = options
                .get_only(&name)
                .is_some();
            if arguments.flag_count(b'o') == 0 || !option_is_set {
                options.set_string(&name, value, arguments.flag_count(b'a') != 0);
                return true;
            }
            false
        })
    } else {
        false
    };
    let global = options.is_global();
    let session = if global { None } else { target.session_key() };
    let flags = if arguments.flag_count(b'T') != 0 {
        MonitorNotifyFlags::TRUE_ONLY
    } else {
        MonitorNotifyFlags::empty()
    };
    // Step 3: propagate a changed value before installing the replacement monitor.
    if changed {
        OptionChanges::new(command_pack.server()).push(&name);
    }
    Hooks::new(events).add_monitor(
        HookMonitorSpec {
            name: &name,
            kind: r#type,
            id,
            format: &format,
            flags,
        },
        target.snapshot(),
        session,
        scope,
        global,
    );
    Ok(QueueFlow::Normal)
}

/// Parses the input section of `cmd_set_hook_monitor_exec()` without borrowing an option store.
/// Unset requests accept a bare name; valid set values are expanded before scope resolution, as in this port.
/// # Panics
/// Panics if the parser did not supply a subscription string or counted monitor command.
/// # Errors
/// Reports argument count, subscription syntax and name-prefix refusals in that order.
fn hook_monitor_input(
    ctx: &CmdCtx<'_, '_>,
    command: &Command,
) -> Result<(MonitorSubscription, Option<BString>)> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    if arguments.count() > 1 {
        let error = Error::from(CommandError::ArgumentsTooMany);
        ctx.report(&error);
        return Err(error);
    }
    let subscription = arguments
        .get(b'B')
        .expect("-B carries a subscription");
    let unset = arguments.flag_count(b'u') != 0;
    let parsed = monitor_parse(subscription);
    if parsed.is_none() && !unset {
        let error = Error::from(ControlError::SubscriptionInvalid {
            subscription: subscription.into(),
        });
        ctx.report(&error);
        return Err(error);
    }
    let parsed = match parsed {
        Some(parsed) => parsed,
        None => MonitorSubscription {
            name: BString::from(subscription),
            r#type: MonitorTargetKind::MONITOR_SESSION,
            id: -1,
            format: BString::default(),
        },
    };
    if parsed
        .name
        .first()
        != Some(&b'@')
    {
        let error = Error::from(EventsError::MonitorNamePrefix);
        ctx.report(&error);
        return Err(error);
    }
    let monitor_value = if !unset && arguments.count() != 0 {
        let original = arguments
            .string(0)
            .expect("monitor command exists");
        Some(if arguments.flag_count(b'F') != 0 {
            format_single_from_target(command_pack.formats(), ctx.item_id(), original)
        } else {
            BString::from(original)
        })
    } else {
        None
    };
    Ok((parsed, monitor_value))
}

/// Port of `cmd_set_option_exec()`, shared by option, window-option and hook command entries.
/// Resolves names and scope before checking arrays and `-o`; `-q` suppresses only name, scope and
/// already-set refusals without propagating changes. `-U` commits pane removals in order without rollback.
/// Mutation errors are reported after removed monitors are released; successful changes release them
/// before user-hook registration and option propagation. An absent local unset skips propagation.
/// # Panics
/// Panics if resolved option owners/panes disappear or schema entries lack their definition.
/// # Errors
/// Reports unsuppressed name/scope/replacement and mutation failures; special hook actions propagate their results.
fn cmd_set_option_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let window = ptr::eq(command.entry(), &CMD_SET_WINDOW_OPTION_ENTRY) as i32;
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'E') != 0 {
        return cmd_set_hook_event_exec(command, ctx);
    }
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'B') != 0 {
        return cmd_set_hook_monitor_exec(ctx, command, window != 0);
    }
    let command_pack = ctx.command_borrow();
    // Step 1: special hook actions and name expansion precede scope lookup and mutation.
    if arguments.count() == 0 {
        let error = Error::from(CommandError::ArgumentsMissing);
        ctx.report(&error);
        return Err(error);
    }
    let argument = format_single_from_target(
        command_pack.formats(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("set-option argument exists"),
    );
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'R') != 0 {
        if let Some(invocation) = Hooks::new(
            command_pack
                .server()
                .control()
                .events(),
        )
        .run(ctx.item_id(), &argument)
        {
            hook_invocations::execute(command_pack.server(), invocation);
        }
        return Ok(QueueFlow::Normal);
    }
    let Some((matched, argument)) = resolved_set_option_name(ctx, arguments, argument)? else {
        return Ok(QueueFlow::Normal);
    };
    let name_bytes = matched.name();
    let original_value = arguments.string(1);
    let expanded = if arguments.flag_count(b'F') != 0 {
        original_value.map(|value| format_single_from_target(command_pack.formats(), ctx.item_id(), value))
    } else {
        None
    };
    let value = match &expanded {
        Some(expanded) => Some(BStr::new(expanded.as_slice())),
        None => original_value,
    };
    // Step 2: resolve scope only after value expansion, preserving quiet lookup behavior.
    let (scope, oo) = match scope_from_name(
        command_pack
            .mux()
            .globals(),
        command_pack
            .mux()
            .mux(),
        arguments,
        window != 0,
        name_bytes,
        target,
    ) {
        Ok(found) => found,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(QueueFlow::Normal);
            }
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 3: validate replacement, mutate in order, release removed monitors, then propagate.
    update_selected_option(command, ctx, &matched, argument, value, scope, oo)
}

/// Matches the expanded name in `cmd_set_option_exec()` while preserving the supplied diagnostic bytes.
/// Quiet lookup failures return no match rather than a command error.
/// # Errors
/// Reports and returns invalid or ambiguous names unless quiet mode suppresses them.
fn resolved_set_option_name(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    argument: BString,
) -> Result<Option<(OptionName, BString)>> {
    let matched = match OptionName::resolve(&argument) {
        Ok(matched) => matched,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(None);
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
    Ok(Some((matched, argument)))
}

/// Borrowed option identity and pre-mutation facts used by `cmd_set_option_exec()`'s validation and write phases.
/// Values are captured before pane-wide unsets, which must not change the later local-presence decision.
struct OptionUpdateFacts<'a> {
    name: &'a [u8],
    /// Optional array key, bounded at its first NUL.
    array_key: Option<&'a [u8]>,
    owner: OptionOwner,
    /// Local entry presence before pane-wide unsets, not inherited presence.
    is_set: bool,
    /// Local array-item presence used by `-o`; inherited items do not count as set.
    array_item_is_set: bool,
    /// Shape and definition may come from the inherited schema entry.
    is_array: bool,
    definition: Option<&'static OptionDef>,
}

/// Runs validation, ordered mutations and publication from `cmd_set_option_exec()` for a selected store.
/// Removed monitors stay owned here until all store borrows end, including failure and no-change paths.
/// # Panics
/// Panics if the queue-resolved scope owner or its registered panes disappear.
/// # Errors
/// Reports replacement/mutation failures after releasing removed monitors; quiet `-o` is a no-op.
fn update_selected_option(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    matched: &OptionName,
    argument: BString,
    value: Option<&BStr>,
    scope: OptionScope,
    mut oo: SelectedOptionStore<'_>,
) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let name_bytes = matched.name();
    let array_key = matched
        .key()
        .map(c_string_bytes);
    let owner = oo.owner(scope, target);
    let (is_set, array_item_is_set) = oo.with(|options| {
        let option = options.get_only(name_bytes);
        let array_item_is_set = match array_key {
            Some(key) => option.is_some_and(|option| {
                option
                    .array_item(key)
                    .is_some()
            }),
            _ => false,
        };
        (option.is_some(), array_item_is_set)
    });
    let clients = command_pack.clients();
    let (is_array, definition) = clients
        .options()
        .at(owner)
        .with_entry(name_bytes, |option| {
            let is_array = option.is_some_and(OptionEntry::is_array);
            let definition = option.and_then(OptionEntry::definition);
            (is_array, definition)
        });
    let facts = OptionUpdateFacts {
        name: name_bytes,
        array_key,
        owner,
        is_set,
        array_item_is_set,
        is_array,
        definition,
    };
    // Step 1: validate against pre-mutation facts before any pane option can be removed.
    if !validate_option_replacement(ctx, arguments, &facts, argument)? {
        return Ok(QueueFlow::Normal);
    }
    let mut removed_monitors = Vec::new();
    // Step 2: pane-wide unsets commit in order, without rollback if a later pane or local write fails.
    if arguments.flag_count(b'U') != 0
        && scope == OptionScope::WINDOW
        && let Err(error) = unset_window_pane_options(ctx, &facts, &mut removed_monitors)
    {
        release_option_monitors(ctx, &mut removed_monitors);
        ctx.report(&error);
        return Err(error);
    }
    let result = mutate_selected_option(command, ctx, &mut oo, &facts, value, &mut removed_monitors);
    // Step 3: release monitors before reporting or propagating, even when an absent local unset is a no-op.
    release_option_monitors(ctx, &mut removed_monitors);
    match result {
        Err(error) => {
            ctx.report(&error);
            return Err(error);
        }
        Ok(false) => return Ok(QueueFlow::Normal),
        Ok(true) => {}
    }
    if name_bytes.first() == Some(&b'@') && ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) {
        let dispatch = command_pack
            .ui()
            .events()
            .dispatch();
        Events::new(dispatch).add_hook(name_bytes);
    }
    OptionChanges::new(command_pack.server()).push(name_bytes);
    Ok(QueueFlow::Normal)
}

/// Checks array/key compatibility and `-o` from `cmd_set_option_exec()` before changing any store.
/// Returns false for quiet already-set refusal; `-q` never suppresses a non-array error.
/// # Errors
/// Reports and returns non-array or nonquiet already-set refusals using the supplied name spelling.
fn validate_option_replacement(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    facts: &OptionUpdateFacts<'_>,
    argument: BString,
) -> Result<bool> {
    let OptionUpdateFacts {
        name: name_bytes,
        array_key,
        is_array,
        is_set,
        array_item_is_set,
        ..
    } = *facts;
    if array_key.is_some() && (name_bytes.first() == Some(&b'@') || !is_array) {
        let error = Error::from(ConfigError::OptionNotArray {
            name: ErrorOptionName::Supplied(argument),
        });
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'u') == 0 && arguments.flag_count(b'o') != 0 {
        let already = if array_key.is_some() { array_item_is_set } else { is_set };
        if already {
            if arguments.flag_count(b'q') != 0 {
                return Ok(false);
            }
            let error = Error::from(ConfigError::OptionAlreadySet {
                name: argument,
            });
            ctx.report(&error);
            return Err(error);
        }
    }
    Ok(true)
}

/// Removes window-wide pane overrides from `cmd_set_option_exec()` in registered pane order.
/// Transfers removed monitors to the caller so their cleanup never runs inside a registry borrow.
/// # Panics
/// Panics if the resolved window or one of its registered panes is absent.
/// # Errors
/// Returns the first unset failure, leaving earlier pane mutations committed.
fn unset_window_pane_options(
    ctx: &CmdCtx<'_, '_>,
    facts: &OptionUpdateFacts<'_>,
    removed_monitors: &mut Vec<OptionMonitor>,
) -> Result<()> {
    let command = ctx.command_borrow();
    let target = ctx.target();
    let name_bytes = facts.name;
    let array_key = facts.array_key;
    let pane_keys = command
        .mux()
        .with_registry(|registry| {
            registry
                .window_pane_keys(
                    target
                        .window_key()
                        .expect("window scope has a window"),
                )
                .expect("target window is registered")
        });
    // Earlier pane removals remain committed if a later unset fails or the window entry is absent.
    for pane_key in pane_keys {
        let result = command
            .mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("window pane is registered");
                let pane_options = pane.options_mut();
                if pane_options
                    .get_only(name_bytes)
                    .is_none()
                {
                    return Ok(None);
                }
                pane_options.unset(name_bytes, array_key, None)
            });
        if let Some(monitor) = result? {
            removed_monitors.push(monitor);
        }
        // C reads inheritance live even if the later window unset is an absent-local no-op.
        if facts
            .definition
            .is_some_and(|definition| {
                definition
                    .effects
                    .contains(options::option_effects::OptionEffects::EMULATOR_SETTINGS)
            })
        {
            Panes::new(command.mux()).refresh_emulator_settings(pane_key);
        }
    }
    Ok(())
}

/// Writes the selected entry in `cmd_set_option_exec()` after all replacement checks and pane unsets.
/// Returns false only for an absent local unset; monitor ownership stays with the caller until publication.
/// # Panics
/// Panics if a schema scalar/array lacks its previously captured definition.
/// # Errors
/// Propagates unset, value parsing and array-assignment failures without reporting or monitor cleanup.
fn mutate_selected_option(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    oo: &mut SelectedOptionStore<'_>,
    facts: &OptionUpdateFacts<'_>,
    value: Option<&BStr>,
    removed_monitors: &mut Vec<OptionMonitor>,
) -> Result<bool> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let append = arguments.flag_count(b'a') != 0;
    let OptionUpdateFacts {
        name: name_bytes,
        array_key,
        is_set,
        is_array,
        definition,
        ..
    } = *facts;
    let result = if arguments.flag_count(b'u') != 0 || arguments.flag_count(b'U') != 0 {
        if !is_set {
            return Ok(false);
        }
        // A global schema option is reset to its default, parsed before the store is borrowed;
        // a user option is simply removed.
        let prepared = match definition {
            Some(definition) if oo.is_global() && array_key.is_none() => {
                parser::entry::parse_default(command_pack, definition)
            }
            _ => None,
        };
        let monitor = oo.with_mut(|options| options.unset(name_bytes, array_key, prepared))?;
        if let Some(monitor) = monitor {
            removed_monitors.push(monitor);
        }
        Ok(())
    } else if name_bytes.first() == Some(&b'@') {
        let Some(value) = value else {
            let error = Error::from(ConfigError::OptionValueEmpty);
            return Err(error);
        };
        oo.with_mut(|options| {
            options.set_string(name_bytes, value, append);
        });
        Ok(())
    } else if array_key.is_none() && !is_array {
        set_scalar_option(ctx, oo, facts, value, append)
    } else {
        let Some(value) = value else {
            return Err(ConfigError::OptionValueEmpty.into());
        };
        let value = c_string_bytes(value);
        let definition = definition.expect("an array option has a definition");
        oo.set_array(
            |bytes| parser::entry::parse(command_pack, bytes, None),
            definition,
            array_key,
            value,
            append,
        )
    };
    result?;
    Ok(true)
}

/// Applies scalar parsing from `cmd_set_option_exec()` without holding a store borrow across command parsing.
/// Missing flag/choice values read the inherited number before mutably borrowing the selected store.
/// # Panics
/// Panics if the validated schema scalar has no definition.
/// # Errors
/// Propagates empty command values, command parsing failures and scalar text refusals unchanged.
fn set_scalar_option(
    ctx: &CmdCtx<'_, '_>,
    oo: &mut SelectedOptionStore<'_>,
    facts: &OptionUpdateFacts<'_>,
    value: Option<&BStr>,
    append: bool,
) -> Result<()> {
    let command = ctx.command_borrow();
    let clients = command.clients();
    let name_bytes = facts.name;
    let owner = facts.owner;
    let definition = facts
        .definition
        .expect("a schema option has a definition");
    if definition
        .kind
        .is_command()
    {
        let value = value.ok_or_else(|| Error::from(ConfigError::OptionValueEmpty))?;
        let command = parser::entry::parse(command, value, None)?;
        oo.with_mut(|options| {
            options.set_command(name_bytes, command);
        });
        return Ok(());
    }
    let inherited_number = (value.is_none() && matches!(definition.kind, OptionKind::Flag | OptionKind::Choice))
        .then(|| {
            clients
                .options()
                .at(owner)
                .number(name_bytes)
        });
    let formats = command.formats();
    oo.with_mut(|options| {
        options.set_from_text(
            formats.style_links(),
            (formats.widths(), formats.characters()),
            Some(definition),
            definition
                .name
                .as_bytes(),
            OptionTextUpdate {
                value: value.map(|text| text.as_ref()),
                append,
                inherited_number,
            },
        )
    })
}

/// Releases removed option monitors in removal order, after store borrows and before reports/propagation.
/// Monitor teardown may re-enter core state, so callers must not hold an option or registry borrow.
fn release_option_monitors(ctx: &CmdCtx<'_, '_>, monitors: &mut Vec<OptionMonitor>) {
    let command = ctx.command_borrow();
    for monitor in monitors.drain(..) {
        hooks::hook_monitor_state::release_hook_monitor(
            command
                .server()
                .control()
                .events(),
            monitor,
        );
    }
}
#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_kernel::error::Message;

    use super::*;
    use crate::table;
    use crate::test_fixtures::CommandFixture;

    /// Command-path tests execute the real handlers rather than the queue fixture's inert defaults.
    fn real_core() -> Rc<CommandFixture> {
        Rc::new(CommandFixture::with_executor(&table::EXECUTOR))
    }

    mod command_values {
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_def::OptionDef;
        use soma_config::options::option_entry::OptionEntry;
        use soma_config::options::option_owner::OptionOwner;
        use soma_config::options::option_store::OptionStore;
        use soma_language::cmd_list::CmdList;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::IoFixture;

        /// Array tests start from the real default entry without retaining its default items.
        fn empty_option<'a>(
            options: &'a mut OptionStore,
            definition: &'static OptionDef,
        ) -> &'a mut OptionEntry {
            let entry = options.set_default(definition, None);
            entry.array_clear();
            entry
        }

        /// C creates arrays before parsing and preserves refused items; this port parses before rejecting keys.
        #[test]
        fn command_array_creation_and_parse_errors_precede_key_errors() {
            use soma_command::parser;

            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            let definition = OptionDef::find(b"alert-bell").unwrap();
            let store = globals.global_session_options();
            let mut selected = SelectedOptionStore::Global(store);
            assert!(
                store
                    .borrow()
                    .get_only(b"alert-bell")
                    .is_none()
            );
            let error = selected
                .set_array(
                    |bytes| {
                        assert!(
                            store
                                .borrow()
                                .get_only(b"alert-bell")
                                .is_some()
                        );
                        parser::entry::parse(core.command_borrow(), bytes, None)
                    },
                    definition,
                    None,
                    b"if -x {",
                    false,
                )
                .unwrap_err();
            assert_eq!(error.message(), b"syntax error");
            let original = {
                let mut options = store.borrow_mut();
                let option = options
                    .get_only_mut(b"alert-bell")
                    .unwrap();
                assert_eq!(
                    option
                        .array_items()
                        .count(),
                    0
                );
                option
                    .array_set_command(
                        b"0",
                        parser::entry::parse(core.command_borrow(), b"display-message original", None).unwrap(),
                    )
                    .unwrap();
                let item = option
                    .array_item_at(0)
                    .unwrap();
                item.command()
                    .unwrap()
            };

            for (value, expected) in [
                (b"if -x {".as_slice(), b"syntax error".as_slice()),
                (b"ARRAY_PARSE_SEEN=yes\ndisplay-message replacement", b"bad array key: 4294967296"),
            ] {
                let error = selected
                    .set_array(
                        |bytes| parser::entry::parse(core.command_borrow(), bytes, None),
                        definition,
                        Some(b"4294967296"),
                        value,
                        false,
                    )
                    .unwrap_err();
                assert_eq!(error.message(), expected);
                let options = store.borrow();
                let option = options
                    .get_only(b"alert-bell")
                    .unwrap();
                assert_eq!(
                    option
                        .array_items()
                        .count(),
                    1
                );
                let item = option
                    .array_item_at(0)
                    .unwrap();
                let retained = item
                    .command()
                    .unwrap();
                assert!(Rc::ptr_eq(&original, &retained));
            }
            let environment = globals
                .global_environment()
                .borrow();
            let assignment = environment
                .find(b"ARRAY_PARSE_SEEN")
                .unwrap();
            assert_eq!(
                assignment.value(),
                Some(BString::from(b"yes")),
                "the rejected key must not roll back parsing's environment assignment"
            );
        }

        #[test]
        fn command_array_parse_runs_after_clear_and_before_key_validation() {
            use soma_command::parser;

            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let definition = OptionDef::find(b"alert-bell").unwrap();
            let store = core
                .mux_borrow()
                .globals()
                .global_session_options();
            store
                .borrow_mut()
                .entry_or_insert(definition)
                .array_set_command(
                    b"0",
                    parser::entry::parse(core.command_borrow(), b"display-message original", None).unwrap(),
                )
                .unwrap();
            let mut selected = SelectedOptionStore::Global(store);
            let error = selected
                .set_array(
                    |bytes| {
                        assert_eq!(
                            store
                                .borrow()
                                .get_only(b"alert-bell")
                                .unwrap()
                                .array_items()
                                .count(),
                            0
                        );
                        parser::entry::parse(core.command_borrow(), bytes, None)
                    },
                    definition,
                    None,
                    b"if -x {",
                    false,
                )
                .unwrap_err();
            assert_eq!(error.message(), b"syntax error");
            assert_eq!(
                store
                    .borrow()
                    .get_only(b"alert-bell")
                    .unwrap()
                    .array_items()
                    .count(),
                0
            );

            let mut parsed = false;
            let result = selected.set_array(
                |bytes| {
                    parsed = true;
                    assert!(
                        store
                            .try_borrow_mut()
                            .is_ok()
                    );
                    parser::entry::parse(core.command_borrow(), bytes, None)
                },
                definition,
                Some(b"4294967296"),
                b"display-message replacement",
                false,
            );
            assert!(parsed, "command parsing precedes array key validation");
            assert!(result.is_err());
        }

        #[test]
        fn array_replacement_and_clear_keep_queued_commands_alive() {
            use soma_command::parser;
            use soma_queue::queue_item_batch;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let definition = OptionDef::find(b"alert-bell").unwrap();
                let mux = core.mux_borrow();
                let store = mux
                    .globals()
                    .global_session_options();
                let original: Rc<CmdList> = {
                    let mut options = store.borrow_mut();
                    let option = options.entry_or_insert(definition);
                    option
                        .array_set_command(
                            b"0",
                            parser::entry::parse(
                                core.command_borrow(),
                                b"set-option -sg @queued-option original",
                                None,
                            )
                            .unwrap(),
                        )
                        .unwrap();
                    option
                        .array_item_at(0)
                        .unwrap()
                        .command()
                        .unwrap()
                };
                let old = Rc::downgrade(&original);
                core.client_borrow()
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(original, None));
                store
                    .borrow_mut()
                    .get_only_mut(b"alert-bell")
                    .unwrap()
                    .array_set_command(
                        b"0",
                        parser::entry::parse(
                            core.command_borrow(),
                            b"set-option -sg @queued-option replacement",
                            None,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                assert_eq!(old.strong_count(), 1, "only the queued item retains the replaced list");
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@queued-option"),
                    b"original"
                );
                assert!(
                    old.upgrade()
                        .is_none(),
                    "completion must release the replaced list"
                );

                let replacement: Rc<CmdList> = store
                    .borrow()
                    .get_only(b"alert-bell")
                    .unwrap()
                    .array_item_at(0)
                    .unwrap()
                    .command()
                    .unwrap();
                let cleared = Rc::downgrade(&replacement);
                core.client_borrow()
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(replacement, None));
                store
                    .borrow_mut()
                    .get_only_mut(b"alert-bell")
                    .unwrap()
                    .array_clear();
                assert_eq!(cleared.strong_count(), 1, "clear must leave the queued allocation alive");
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@queued-option"),
                    b"replacement"
                );
                assert!(
                    cleared
                        .upgrade()
                        .is_none(),
                    "completion must release the cleared list"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn failed_command_parsing_preserves_scalar_and_array_values() {
            use soma_command::parser;

            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let original = parser::entry::parse(core.command_borrow(), b"new-window", None).unwrap();
            let mut options = OptionStore::new(Some(OptionScope::SERVER));
            options.set_command(b"default-client-command", original.clone());
            let error = parser::entry::parse(core.command_borrow(), b"if -x {", None)
                .map(|command| {
                    options.set_command(b"default-client-command", command);
                })
                .unwrap_err();
            assert_eq!(error.message(), b"syntax error");
            assert_eq!(Rc::strong_count(&original), 2, "parse failure released the scalar allocation");
            assert_eq!(
                options
                    .get_only(b"default-client-command")
                    .unwrap()
                    .to_bytes(
                        core.format_borrow()
                            .characters(),
                        None,
                        false
                    ),
                b"new-window"
            );

            let option = options.entry_or_insert(OptionDef::find(b"alert-bell").unwrap());
            option
                .array_set_command(
                    b"0",
                    parser::entry::parse(core.command_borrow(), b"display-message original", None).unwrap(),
                )
                .unwrap();
            let original: Rc<CmdList> = option
                .array_item_at(0)
                .unwrap()
                .command()
                .unwrap();
            let error = parser::entry::parse(core.command_borrow(), b"if -x {", None)
                .and_then(|command| option.array_set_command(b"0", command))
                .unwrap_err();
            assert_eq!(error.message(), b"syntax error");
            let stored: Rc<CmdList> = option
                .array_item_at(0)
                .unwrap()
                .command()
                .unwrap();
            assert!(Rc::ptr_eq(&stored, &original), "parse failure replaced the array allocation");
        }

        /// Given a command option, when command text is stored, then it is parsed and
        /// prints back as the same command bytes.
        #[test]
        fn command_text_is_parsed_into_a_command_option() {
            use soma_command::parser;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"command-alias").unwrap(), None);
            let definition = OptionDef::find(b"default-client-command").unwrap();
            let mut options = OptionStore::new(None);
            empty_option(&mut options, definition);

            // When
            let result = parser::entry::parse(core.command_borrow(), b"new-session", None).map(|command| {
                options.set_command(b"default-client-command", command);
            });

            // Then
            assert!(result.is_ok(), "{result:?}");
            let command = options
                .get_only(b"default-client-command")
                .unwrap()
                .to_bytes(
                    core.format_borrow()
                        .characters(),
                    None,
                    false,
                );
            assert_eq!(command, b"new-session", "{command:?}");
        }

        #[test]
        fn compiled_command_admission_rejects_before_replacing_array_items() {
            use soma_command::parser;

            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let mut options = OptionStore::new(None);
            let definition = OptionDef::find(b"after-bind-key").unwrap();
            let entry = options.set_default(definition, None);
            let command =
                parser::entry::parse(core.command_borrow(), b"display-message original", None).unwrap();
            entry
                .array_set_command(b"0", command)
                .unwrap();
            let before = entry.to_bytes(
                core.format_borrow()
                    .characters(),
                Some(b"0"),
                false,
            );

            assert!(
                parser::entry::parse(core.command_borrow(), b"if -x {", None)
                    .and_then(|command| entry.array_set_command(b"0", command))
                    .is_err()
            );
            assert_eq!(
                entry.to_bytes(
                    core.format_borrow()
                        .characters(),
                    Some(b"0"),
                    false
                ),
                before
            );
        }
    }

    mod reports {
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_def::OptionDef;
        use soma_kernel::model_key;
        use soma_language::cmd_list::CmdListPrint;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_server::session_links;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::{IoFixture, finish_loading, root};

        /// Runs a real queue item and checks its sole diagnostic, separately from the command log.
        fn execute(core: &CommandFixture, driver: &mut IoFixture, text: &[u8], error: Option<&[u8]>) {
            let ui = core.ui_borrow();
            let before = ui
                .message_log()
                .newest_first()
                .len();
            let list = parser::entry::parse(core.command_borrow(), text, None).unwrap();
            core.client_borrow()
                .admission()
                .append(None, cmdq_get_command(list, None));
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1, "{text:?}");
            let messages = ui
                .message_log()
                .newest_first();
            assert_eq!(messages.len(), before + 1 + usize::from(error.is_some()), "{text:?}");
            if let Some(error) = error {
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    [b"message: ".as_slice(), error].concat(),
                    "{text:?}"
                );
            }
        }

        /// Supplies the complete target chain required by the real pane-targeted set-option command.
        fn option_session(core: &CommandFixture, name: &[u8]) -> model_key::SessionKey {
            let (window, pane, _) = root::split_window(core, 81, 24);
            let session = clients::session(core, name);
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
            session
        }

        /// C cmd-set-option.c:265,285,298,304 rejects names, scope, array shape and local presence before values.
        #[test]
        fn name_scope_shape_and_local_presence_precede_value_errors() {
            use crate::test_fixtures;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for (text, error) in [
                    (
                        b"set-option no-such-option[0]".as_slice(),
                        b"invalid option: no-such-option[0]".as_slice(),
                    ),
                    (b"set-option status-l", b"ambiguous option: status-l"),
                    (b"set-option status-left[0]", b"no current session"),
                    (b"set-option -g status-left[0]", b"not an array: status-left[0]"),
                    (b"set-option -og status-left[0]", b"not an array: status-left[0]"),
                    (b"set-option -og status-left", b"already set: status-left"),
                    (b"set-option -og history-l nope", b"already set: history-l"),
                    (b"set-option -qg history-limit nope", b"value is invalid: nope"),
                    (b"set-option -qg @probe", b"empty value"),
                ] {
                    execute(&core, &mut driver, text, Some(error));
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-set-option.c:267,288,316,338 leaves quiet refusals and absent-local unsets without propagation.
        #[test]
        fn quiet_refusals_and_absent_unsets_leave_values_and_caches_untouched() {
            use soma_kernel::client_flags;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                test_fixtures::initialize_options(core.mux_borrow());
                let session = option_session(&core, b"quiet-options");
                let client = clients::register_test_client_with_session(&core, b"observer", session);
                let store = mux
                    .globals()
                    .global_session_options();
                store
                    .borrow_mut()
                    .set_string(b"@kept", b"old", false);
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_status_geometry(4, 0)
                });
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for text in [
                    b"set-option -qg no-such-option ignored".as_slice(),
                    b"set-option -qg status-l ignored",
                    b"set-option -q -t no-such-session status-left ignored",
                    b"set-option -qog @kept ignored",
                    b"set-option -u -t quiet-options status-left",
                    b"set-option -ug @missing",
                ] {
                    execute(&core, &mut driver, text, None);
                    assert_eq!(
                        core.options(OptionOwner::GlobalSession)
                            .string(b"@kept"),
                        b"old"
                    );
                    assert_eq!(
                        mux.with_registry(|registry| registry
                            .session(session)
                            .unwrap()
                            .status_lines()),
                        4
                    );
                    assert!(
                        !core
                            .client_borrow()
                            .with_clients(|clients| clients
                                .client(client)
                                .unwrap()
                                .flags())
                            .intersects(client_flags::ClientFlags::ALL_REDRAW)
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C options.c:1305,1317,1325,1333,1340 rejects invalid scalars without replacing their prior value.
        #[test]
        fn scalar_failures_keep_old_values_through_the_command_path() {
            use crate::test_fixtures;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"status-style", b"fg=red", false);
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for (name, text, error) in [
                    (
                        b"history-limit".as_slice(),
                        b"set-option -g history-limit -1".as_slice(),
                        b"value is too small: -1".as_slice(),
                    ),
                    (b"prefix", b"set-option -g prefix not-a-key", b"bad key: not-a-key"),
                    (b"status-fg", b"set-option -g status-fg nope", b"bad colour: nope"),
                    (b"mouse", b"set-option -g mouse nope", b"bad value: nope"),
                    (b"status-keys", b"set-option -g status-keys nope", b"unknown value: nope"),
                    (b"status-style", b"set-option -ag status-style fg=nope", b"invalid style: fg=red,fg=nope"),
                    (
                        b"default-shell",
                        b"set-option -g default-shell /no-such-shell",
                        b"not a suitable shell: /no-such-shell",
                    ),
                ] {
                    let before = core
                        .options(OptionOwner::GlobalSession)
                        .with_entry(name, |entry| {
                            entry
                                .unwrap()
                                .to_bytes(
                                    core.format_borrow()
                                        .characters(),
                                    None,
                                    false,
                                )
                        });
                    execute(&core, &mut driver, text, Some(error));
                    let after = core
                        .options(OptionOwner::GlobalSession)
                        .with_entry(name, |entry| {
                            entry
                                .unwrap()
                                .to_bytes(
                                    core.format_borrow()
                                        .characters(),
                                    None,
                                    false,
                                )
                        });
                    assert_eq!(after, before, "{name:?}");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-set-option.c:294,304 uses local presence for -o, including individual inherited array keys.
        #[test]
        fn only_if_unset_ignores_inherited_entries_and_other_array_keys() {
            use crate::test_fixtures;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let session = option_session(&core, b"local-options");
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for text in [
                    b"set-option -o -t local-options status-left local".as_slice(),
                    b"set-option -o -t local-options update-environment[0] first",
                    b"set-option -o -t local-options update-environment[1] second",
                ] {
                    execute(&core, &mut driver, text, None);
                }
                execute(
                    &core,
                    &mut driver,
                    b"set-option -o -t local-options update-environment[0] ignored",
                    Some(b"already set: update-environment[0]"),
                );
                let options = core.options(OptionOwner::Session(session));
                assert_eq!(options.string(b"status-left"), b"local");
                options.with_entry(b"update-environment", |entry| {
                    let entry = entry.unwrap();
                    assert_eq!(
                        entry
                            .array_item_at(0)
                            .unwrap()
                            .string(),
                        b"first"
                    );
                    assert_eq!(
                        entry
                            .array_item_at(1)
                            .unwrap()
                            .string(),
                        b"second"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-set-option.c:304,324 checks -o before -U removes pane overrides and then the window entry.
        #[test]
        fn window_wide_unset_validates_before_committing_pane_removals() {
            use soma_server::session_links;

            use crate::test_fixtures;
            use crate::test_fixtures::root;
            use crate::test_fixtures::root::clients;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let (window, first, second) = root::split_window(&core, 81, 24);
                let session = clients::session(&core, b"unset-prefix");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(first));
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                        registry
                            .window_mut(window)
                            .unwrap()
                            .options_mut()
                            .set_string(b"@kept", b"window", false);
                        registry
                            .pane_mut(first)
                            .unwrap()
                            .options_mut()
                            .set_string(b"@kept", b"first", false);
                        registry
                            .pane_mut(second)
                            .unwrap()
                            .options_mut()
                            .set_string(b"@kept", b"second", false);
                    });
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for (text, error) in [
                    (
                        b"set-option -oUw -t unset-prefix:0 @kept".as_slice(),
                        Some(b"already set: @kept".as_slice()),
                    ),
                    (b"set-option -qoUw -t unset-prefix:0 @kept", None),
                ] {
                    execute(&core, &mut driver, text, error);
                    assert_eq!(
                        core.options(OptionOwner::Window(window))
                            .string(b"@kept"),
                        b"window"
                    );
                    assert_eq!(
                        core.options(OptionOwner::Pane(first))
                            .string(b"@kept"),
                        b"first"
                    );
                    assert_eq!(
                        core.options(OptionOwner::Pane(second))
                            .string(b"@kept"),
                        b"second"
                    );
                }
                execute(&core, &mut driver, b"set-option -Uw -t unset-prefix:0 @kept", None);
                core.mux_borrow()
                    .with_registry(|registry| {
                        assert!(
                            registry
                                .window(window)
                                .unwrap()
                                .options()
                                .get_only(b"@kept")
                                .is_none()
                        );
                        for pane in [first, second] {
                            assert!(
                                registry
                                    .pane(pane)
                                    .unwrap()
                                    .options()
                                    .get_only(b"@kept")
                                    .is_none()
                            );
                        }
                    });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid options and hooks, when queued, then each reports once unless quiet suppresses it.
        #[test]
        fn messages_and_quiet() {
            use soma_command::parser;

            use crate::test_fixtures;
            // Given
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let cases: &[(&[u8], Option<&[u8]>)] = &[
                    (b"set-option -g no-such-option x", Some(b"invalid option: no-such-option")),
                    (b"show-options -g no-such-option", Some(b"invalid option: no-such-option")),
                    (b"set-option -g status-l x", Some(b"ambiguous option: status-l")),
                    (b"show-options -g status-l", Some(b"ambiguous option: status-l")),
                    (b"set-option -g @probe[0] x", Some(b"not an array: @probe[0]")),
                    (b"set-option -og status-interval 1", Some(b"already set: status-interval")),
                    (b"set-option -g @probe", Some(b"empty value")),
                    (b"set-option -g history-limit nope", Some(b"value is invalid: nope")),
                    (b"set-option -g history-limit -1", Some(b"value is too small: -1")),
                    (
                        b"set-option -g history-limit 999999999999999999999",
                        Some(b"value is too large: 999999999999999999999"),
                    ),
                    (b"set-option -g prefix not-a-key", Some(b"bad key: not-a-key")),
                    (b"set-option -g status-keys nope", Some(b"unknown value: nope")),
                    (b"set-option -g status nope", Some(b"unknown value: nope")),
                    (b"set-option -g mouse nope", Some(b"bad value: nope")),
                    (b"set-option -g status-style fg=nope", Some(b"invalid style: fg=nope")),
                    (
                        b"set-option -g default-shell /no-such-shell",
                        Some(b"not a suitable shell: /no-such-shell"),
                    ),
                    (b"show-options -g @missing", Some(b"invalid option: @missing")),
                    (b"set-hook -E", Some(b"missing argument")),
                    (b"set-hook -E one two", Some(b"too many arguments")),
                    (b"set-hook -E bad", Some(b"event name must start with @")),
                    (b"set-hook -B bad", Some(b"invalid subscription: bad")),
                    (b"set-hook -g -B probe::1", Some(b"monitor hook name must start with @")),
                    (b"set-hook -u -B bad", Some(b"monitor hook name must start with @")),
                    (b"set-hook -B @probe::1", Some(b"no current session")),
                    (b"set-hook -ug -B @missing", None),
                    (b"set-option status-interval 1", Some(b"no current session")),
                    (b"set-option -q status-interval 1", None),
                    (b"set-option -qg no-such-option x", None),
                    (b"show-options -qg no-such-option", None),
                    (b"set-option -qog status-interval 1", None),
                    (b"set-option -qg @probe[0] x", Some(b"not an array: @probe[0]")),
                    (b"set-option -ug @missing", None),
                ];
                let ui = core.ui_borrow();
                for &(command, expected) in cases {
                    let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
                    let printed = list.print(CmdListPrint::empty());
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();

                    // When
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "{command:?}"
                    );

                    // Then
                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), before + 1 + usize::from(expected.is_some()), "{command:?}");
                    if let Some(expected) = expected {
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"message: ".as_slice(), expected].concat(),
                            "{command:?}"
                        );
                    }
                    let command_index = usize::from(expected.is_some());
                    assert_eq!(
                        messages[command_index]
                            .text
                            .as_slice(),
                        [b"command: ".as_slice(), &printed].concat(),
                        "{command:?}"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod user_options {
        use soma_command::queue::queues::cmdq_next;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::IoFixture;

        #[test]
        fn command_unsets_release_monitored_hook_sink_and_set() {
            use soma_command::parser;
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_events::monitor::monitor_ref::MonitorRef;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                for unset in
                    [b"set-option -ug @probe".as_slice(), b"set-hook -ug @probe", b"set-hook -ug -B @probe"]
                {
                    let list =
                        parser::entry::parse(core.command_borrow(), b"set-hook -g -B @probe::1", None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let key = globals
                        .global_session_options()
                        .borrow()
                        .get_only(b"@probe")
                        .and_then(|entry| {
                            hooks::hook_monitor::HookMonitor::new(
                                core.events_borrow()
                                    .hook_monitors(),
                                entry.monitor()?,
                            )?
                            .key()
                        })
                        .unwrap();
                    let deadlines = core
                        .mux_borrow()
                        .deadlines();
                    assert!(deadlines.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions));
                    let list = parser::entry::parse(core.command_borrow(), unset, None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    assert!(
                        !deadlines.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
                    );
                    // A released set cannot acquire new subscriptions or rearm its timer.
                    MonitorRef::new(
                        core.events_borrow()
                            .monitors(),
                        key,
                    )
                    .subscribe(
                        b"@probe",
                        MonitorTargetKind::MONITOR_SESSION,
                        0,
                        b"1",
                        MonitorNotifyFlags::empty(),
                    );
                    assert!(
                        !deadlines.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a user option, when appending and then setting only if unset, then the original byte value survives.
        #[test]
        fn append_and_only_if_unset_preserve_existing_values() {
            use soma_command::parser;
            // Given
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).expect("test driver");
                let commands = parser::entry::parse(
                    core.command_borrow(),
                    b"set-option -g @probe first; set-option -ag @probe second; set-option -oqg @probe ignored",
                    None,
                )
                .unwrap_or_else(|error| panic!("test commands: {:?}", error.message()));
                core.client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(commands, None));
                // When
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 3);
                // Then
                let globals = core
                    .mux_borrow()
                    .globals();
                let value = globals
                    .global_session_options()
                    .borrow()
                    .get_only(b"@probe")
                    .expect("user option")
                    .to_bytes(
                        core.format_borrow()
                            .characters(),
                        None,
                        false,
                    );
                assert_eq!(value.as_slice(), b"firstsecond", "user value {value:?}");
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given a global user option, when unset, then the entry is removed instead of receiving a schema default.
        #[test]
        fn unset_removes_user_entries() {
            use soma_command::parser;
            // Given
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).expect("test driver");
                let commands = parser::entry::parse(
                    core.command_borrow(),
                    b"set-option -g @probe value; set-option -ug @probe",
                    None,
                )
                .unwrap_or_else(|error| panic!("test commands: {:?}", error.message()));
                core.client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(commands, None));
                // When
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                // Then
                let globals = core
                    .mux_borrow()
                    .globals();
                assert!(
                    globals
                        .global_session_options()
                        .borrow()
                        .get_only(b"@probe")
                        .is_none(),
                    "unset user option remains"
                );
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }

    mod emulator_settings {
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_kernel::model_key::PaneKey;
        use soma_queue::queue_item_batch;
        use soma_server::option_changes::OptionChanges;
        use soma_server::pane_input;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::real_core;
        use crate::test_fixtures::{CommandFixture, IoFixture};

        /// Real swap, join/move and break commands must update every inherited rule before returning.
        #[test]
        fn reparent_commands_and_absent_window_unset_preserve_consistency() {
            const PANE: &[(&[u8], &[i64])] = &[
                (b"allow-set-title", &[0, 1]),
                (b"cursor-style", &[0, 1, 2, 3, 4, 5, 6]),
                (b"allow-passthrough", &[0, 1, 2]),
                (b"allow-rename", &[0, 1]),
                (b"scroll-on-clear", &[0, 1]),
                (b"alternate-screen", &[0, 1]),
            ];

            /// Input must obey the maintained title, rename and alternate-screen policies after reparenting.
            fn assert_pane(core: &CommandFixture, pane: PaneKey) {
                let mux = core.mux_borrow();
                let options = core.options(OptionOwner::Pane(pane));
                mux.screens()
                    .with_pane_mut(pane, |screens| {
                        screens
                            .base_mut()
                            .set_title(b"before", false);
                    });
                pane_input::parse_buffer(core.server_borrow(), pane, b"\x1b]2;after\x07");
                mux.screens()
                    .with_pane(pane, |screens| {
                        assert_eq!(
                            screens
                                .base()
                                .title(),
                            if options.number(b"allow-set-title") != 0 {
                                b"after".as_slice()
                            } else {
                                b"before"
                            }
                        );
                    });
                let (window, before) = mux.with_registry(|models| {
                    let window = models
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    (
                        window,
                        models
                            .window(window)
                            .unwrap()
                            .name()
                            .to_vec(),
                    )
                });
                let next = if before == b"rename-a" {
                    b"rename-b"
                } else {
                    b"rename-a"
                };
                let input = [b"\x1bk".as_slice(), next, b"\x1b\\"].concat();
                pane_input::parse_buffer(core.server_borrow(), pane, &input);
                // Option lookup borrows the registry, so sample it before reading the window name.
                let renamed = options.number(b"allow-rename") != 0;
                mux.with_registry(|models| {
                    assert_eq!(
                        models
                            .window(window)
                            .unwrap()
                            .name(),
                        if renamed { next.as_slice() } else { before.as_slice() }
                    );
                });
                pane_input::parse_buffer(core.server_borrow(), pane, b"\x1b[?1049h");
                mux.screens()
                    .with_pane(pane, |screens| {
                        assert_eq!(screens.is_alternate(), options.number(b"alternate-screen") != 0);
                    });
                pane_input::parse_buffer(core.server_borrow(), pane, b"\x1b[?1049l");
            }

            /// Executes the real command/queue path, including option set/unset propagation and pane lifecycle hooks.
            fn command(core: &CommandFixture, driver: &mut IoFixture, text: &str) {
                let list = parser::entry::parse(core.command_borrow(), text.as_bytes(), None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(list, None));
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1, "{text}");
            }

            /// Commits a numeric fixture edit in the selected store; publication is explicit at each call site.
            fn set_number(core: &CommandFixture, owner: OptionOwner, name: &[u8], value: i64) {
                let mux = core.mux_borrow();
                let globals = mux.globals();
                match owner {
                    OptionOwner::Global => {
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_number(name, value);
                    }
                    OptionOwner::GlobalWindow => {
                        globals
                            .global_window_options()
                            .borrow_mut()
                            .set_number(name, value);
                    }
                    OptionOwner::Window(window) => mux.with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        window
                            .options_mut()
                            .set_number(name, value);
                    }),
                    OptionOwner::Pane(pane) => mux.with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(pane)
                            .unwrap();
                        pane.options_mut()
                            .set_number(name, value);
                    }),
                    _ => unreachable!("emulator settings have no session scope"),
                }
            }

            use soma_server::session_links;

            use crate::test_fixtures;
            use crate::test_fixtures::root;
            use crate::test_fixtures::root::clients;
            run_role(|| async {
                let owner = real_core();
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let (first, moving, anchor) = root::split_window(&core, 81, 24);
                let (second, other, _) = root::split_window(&core, 81, 24);
                let session = clients::session(&core, b"em-settings");
                let server = core.server_borrow();
                let first_link = session_links::attach(server, session, first, 0).unwrap();
                session_links::attach(server, session, second, 1).unwrap();
                let mux = core.mux_borrow();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(first_link))
                });
                mux.with_pane_process_mut(moving, |record| {
                    record
                        .process_mut()
                        .set_shell(b"/bin/sh".into())
                })
                .unwrap();
                // Spawned panes own an input parser; the checked panes need one to parse their output.
                use soma_emulator::input::parser::input_parser::InputOwner;
                use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
                for pane in [moving, other, anchor] {
                    let parser =
                        server.with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(pane)));
                    mux.with_registry_and_screens_mut(|_, screens| {
                        assert!(
                            screens
                                .get_mut(pane)
                                .unwrap()
                                .install_input_parser(parser)
                                .is_none()
                        );
                    });
                }
                let mut driver = IoFixture::start(owner).unwrap();
                test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
                for &(name, values) in PANE {
                    set_number(&core, OptionOwner::Window(first), name, values[0]);
                    set_number(
                        &core,
                        OptionOwner::Window(second),
                        name,
                        *values
                            .last()
                            .unwrap(),
                    );
                    OptionChanges::new(server).push(name);
                }
                let target = |pane| {
                    mux.with_registry(|registry| {
                        format!(
                            "{}",
                            registry
                                .pane(pane)
                                .unwrap()
                                .id()
                        )
                    })
                };
                command(&core, &mut driver, &format!("swap-pane -d -s {} -t {}", target(moving), target(other)));
                assert_pane(&core, moving);
                assert_pane(&core, other);
                assert_eq!(
                    mux.with_registry(|registry| registry
                        .pane(moving)
                        .unwrap()
                        .window_key()),
                    Some(second)
                );
                command(
                    &core,
                    &mut driver,
                    &format!("join-pane -d -h -s {} -t {}", target(moving), target(anchor)),
                );
                assert_pane(&core, moving);
                assert_eq!(
                    mux.with_registry(|registry| registry
                        .pane(moving)
                        .unwrap()
                        .window_key()),
                    Some(first)
                );
                command(&core, &mut driver, &format!("break-pane -d -s {} -t em-settings:2", target(moving)));
                assert_pane(&core, moving);
                let third = mux.with_registry(|registry| {
                    registry
                        .pane(moving)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
                assert_ne!(third, first);
                assert_ne!(third, second);
                command(
                    &core,
                    &mut driver,
                    &format!("move-pane -d -h -s {} -t {}", target(moving), target(anchor)),
                );
                assert_pane(&core, moving);
                // The window has no local entry: -U still commits the pane unset before its no-op return.
                command(&core, &mut driver, "set-option -w -u -t em-settings:0 allow-rename");
                command(&core, &mut driver, &format!("set-option -p -t {} allow-rename on", target(moving)));
                command(&core, &mut driver, "set-option -w -U -t em-settings:0 allow-rename");
                assert_pane(&core, moving);
                assert_pane(&core, anchor);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
