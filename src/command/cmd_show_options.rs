use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::events::monitor::MonitorTargetKind;
use crate::format::{FormatTree, format_single_from_target};
use crate::platform::libc_bindings::free;
use bstr::BString;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::CmdCtx;
use crate::command::option_target::{SelectedOptionStore, scope_from_flags, scope_from_name};
use crate::config::options::{
    OPTIONS_TABLE, OptionEntry, OptionFlags, OptionMatchError, OptionName, OptionScope,
};
use crate::events::hooks::{
    hooks_is_event, hooks_monitor_get, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};

use crate::platform::bytes::build_c_string_or_fatal;
use std::ffi::CStr;
use std::ptr;
pub const SHOW_OPTIONS_TEMPLATE: &CStr = c"#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}";
pub const SHOW_HOOKS_MONITOR_TEMPLATE: &CStr = c"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}";
pub static cmd_show_options_entry: CommandEntry = CommandEntry {
    name: c"show-options",
    alias: Some(c"show"),
    args: ArgumentParseSpec {
        template: c"AgF:Hpqst:vw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-AgHpqsvw] [-F format] [-t target-pane] [option]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_window_options_entry: CommandEntry = CommandEntry {
    name: c"show-window-options",
    alias: Some(c"showw"),
    args: ArgumentParseSpec {
        template: c"F:gvt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-gv] [-F format] [-t target-window] [option]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_hooks_entry: CommandEntry = CommandEntry {
    name: c"show-hooks",
    alias: None,
    args: ArgumentParseSpec {
        template: c"BF:gpt:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Bgpw] [-F format] [-t target-pane] [hook]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};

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

fn cmd_show_options_snapshot(entry: &OptionEntry, array_key: Option<&[u8]>, parent: bool) -> Vec<ShownOption> {
    let definition = entry.definition();
    let is_hook = definition.is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    });
    let is_user = definition.is_none();
    if let Some(array_key) = array_key {
        let key = build_c_string_or_fatal(|value| value.bytes(array_key));
        let value = entry.to_bytes(Some(key.to_bytes()), false);
        return vec![shown_option(entry, value, Some(array_key.into()), parent, is_hook, is_user, true)];
    }
    if !entry.is_array() {
        let value = entry.to_bytes(None, false);
        return vec![shown_option(entry, value, None, parent, is_hook, is_user, true)];
    }
    let mut snapshot = Vec::new();
    for item in entry.array_items() {
        let key = item.key();
        let key_string = build_c_string_or_fatal(|value| value.bytes(&key));
        let value = entry.to_bytes(Some(key_string.to_bytes()), false);
        snapshot.push(shown_option(entry, value, Some(key), parent, is_hook, is_user, true));
    }
    if snapshot.is_empty() {
        snapshot.push(shown_option(entry, BString::default(), None, parent, is_hook, is_user, false));
    }
    snapshot
}

unsafe fn cmd_show_monitor_snapshot(entry: &OptionEntry) -> Option<ShownOption> {
    let value = hooks_monitor_to_string(ptr::from_ref(entry).cast_mut());
    if value.is_null() {
        return None;
    }
    let Some((r#type, id, format)) = hooks_monitor_get(entry) else {
        free(value.cast());
        return None;
    };
    let target = match r#type {
        MonitorTargetKind::MONITOR_SESSION => BString::default(),
        MonitorTargetKind::MONITOR_PANE => BString::from(format!("%{id}").into_bytes()),
        MonitorTargetKind::MONITOR_ALL_PANES => BString::from(b"%*"),
        MonitorTargetKind::MONITOR_WINDOW => BString::from(format!("@{id}").into_bytes()),
        MonitorTargetKind::MONITOR_ALL_WINDOWS => BString::from(b"@*"),
        _ => BString::default(),
    };
    let snapshot = ShownOption {
        name: BString::from(entry.name()),
        value: BString::from(CStr::from_ptr(value).to_bytes()),
        array_key: None,
        parent: false,
        is_array: false,
        is_string: true,
        is_hook: true,
        is_user: true,
        has_value: true,
        fire_count: hooks_monitor_get_fire_count(entry),
        fire_time: hooks_monitor_get_fire_time(entry),
        monitor: Some((target, BString::from(format))),
    };
    free(value.cast());
    Some(snapshot)
}

unsafe fn cmd_show_options_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let arguments_pointer = cmd_get_args(self_0);
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*arguments_pointer;
    let core = ctx.core();
    let target = ctx.target();
    let window = cmd_get_entry(self_0) == &raw const cmd_show_window_options_entry;
    if arguments.count() == 0 {
        let (scope, mut options) = match scope_from_flags(core, arguments_pointer, window, target) {
            Ok(found) => found,
            Err(error) => {
                if arguments.flag_count(b'q') != 0 {
                    return Ok(CmdFlow::Normal);
                }
                ctx.error_fmt(|message| {
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    )
                });
                return Err(CmdError);
            }
        };
        if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry && arguments.flag_count(b'B') != 0 {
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
                            .and_then(|entry| cmd_show_monitor_snapshot(entry))
                    })
                })
                .collect();
            for monitor in &monitors {
                cmd_show_options_print(ctx, self_0, monitor);
            }
            return Ok(CmdFlow::Normal);
        }
        return cmd_show_options_all(ctx, self_0, scope, options);
    }
    let argument = format_single_from_target(
        ctx.core_handle(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("show-options argument exists"),
    );
    let matched = match OptionName::resolve(&argument) {
        Ok(matched) => matched,
        Err(error) => {
            let quiet = arguments.flag_count(b'q') != 0;
            if !quiet {
                let what: &[u8] = if error == OptionMatchError::Ambiguous {
                    b"ambiguous option: "
                } else {
                    b"invalid option: "
                };
                ctx.error_fmt(|message| {
                    message.bytes(what);
                    message.bytes(&argument);
                });
            }
            return if quiet { Ok(CmdFlow::Normal) } else { Err(CmdError) };
        }
    };
    let option_name = matched.name;
    let array_key = matched.key;
    let option_name_c = build_c_string_or_fatal(|value| value.bytes(&option_name));
    let name = option_name_c.as_ptr();
    let name_bytes = option_name.as_slice();
    let array_key = array_key
        .as_ref()
        .map(|key| key.as_slice());
    let (scope, mut options) = match scope_from_name(core, arguments_pointer, window, name, target) {
        Ok(found) => found,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(CmdFlow::Normal);
            }
            ctx.error_fmt(|message| {
                message.bytes(
                    error
                        .message()
                        .as_ref(),
                )
            });
            return Err(CmdError);
        }
    };
    let owner = options.owner(scope, target);
    let local = options.with(|options| {
        options
            .get_only(name_bytes)
            .is_some()
    });
    let parent = arguments.flag_count(b'A') != 0 && !local;
    let show_monitor =
        cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry && arguments.flag_count(b'B') != 0;
    let user_option = name_bytes.first() == Some(&b'@');
    let snapshot_entry = |option: Option<&OptionEntry>, mut parent: bool| {
        let monitor = if show_monitor && option.is_some() {
            option.and_then(|entry| cmd_show_monitor_snapshot(entry))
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
            cmd_show_options_snapshot(option, array_key, parent)
        } else {
            Vec::new()
        };
        (monitor, shown, option.is_none() && user_option)
    };
    let (monitor, shown, invalid_user_option) = if parent {
        core.options(owner)
            .with_entry(name_bytes, |option| snapshot_entry(option, true))
    } else {
        options.with(|options| {
            let option = options.get_only(name_bytes);
            snapshot_entry(option, false)
        })
    };
    if let Some(monitor) = monitor.as_ref() {
        cmd_show_options_print(ctx, self_0, monitor);
    } else {
        for option in &shown {
            cmd_show_options_print(ctx, self_0, option);
        }
    }
    if invalid_user_option && arguments.flag_count(b'q') == 0 {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid option: ");
            message.bytes(&argument);
        });
        return Err(CmdError);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_show_options_print(ctx: &CmdCtx<'_, '_>, self_0: *mut Command, option: &ShownOption) {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args(self_0);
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
        .unwrap_or_else(|| bstr::BStr::new(default_template.to_bytes()));
    if option.is_array
        && !option.has_value
        && arguments
            .get(b'F')
            .is_none()
        && arguments.flag_count(b'v') != 0
    {
        return;
    }
    let mut ft = FormatTree::from_target(ctx.core_handle(), ctx.item_id());
    // Drop the tree before printing, which can dispatch client output.
    let tree = &mut *ft;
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
    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry {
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
    drop(ft);
    ctx.print_data(&line);
}
unsafe fn cmd_show_options_all(
    ctx: &CmdCtx<'_, '_>,
    self_0: *mut Command,
    scope: OptionScope,
    mut options: SelectedOptionStore<'_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args(self_0);
    let owner = options.owner(scope, ctx.target());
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
                && (hooks_is_event(build_c_string_or_fatal(|value| value.bytes(&name)).as_ptr()) != 0
                    || option
                        .monitor()
                        .is_some());
            if cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry {
                if !is_user_hook || arguments.flag_count(b'H') != 0 {
                    return cmd_show_options_snapshot(option, None, false);
                }
            } else if is_user_hook {
                return cmd_show_options_snapshot(option, None, false);
            }
            Vec::new()
        });
        shown.append(&mut snapshots);
    }
    for definition in OPTIONS_TABLE {
        if !definition
            .scope
            .contains(scope)
        {
            continue;
        }
        let showing_hooks = cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry;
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
                .map_or_else(Vec::new, |option| cmd_show_options_snapshot(option, None, false))
        });
        if snapshots.is_empty() && arguments.flag_count(b'A') != 0 {
            snapshots = ctx
                .core()
                .options(owner)
                .with_entry(name, |option| {
                    option.map_or_else(Vec::new, |option| cmd_show_options_snapshot(option, None, true))
                });
        }
        shown.append(&mut snapshots);
    }
    for option in &shown {
        cmd_show_options_print(ctx, self_0, option);
    }
    Ok(CmdFlow::Normal)
}
