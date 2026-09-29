use crate::events::hooks::{hooks_monitor_add, hooks_run};
use std::ffi::CStr;
use std::ptr;

use crate::app::option_changes::push_option_changes;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdList, CmdResult, Command};
pub use crate::events::monitor::MonitorTargetKind;
use crate::format::format_single_from_target;

use crate::events::{Notification, NotificationData, events_fire};

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::CmdCtx;
use crate::command::option_target::scope_from_name;
use crate::config::options::{OptionEntry, OptionError, OptionMatchError, OptionName, OptionScope};
use crate::events::hooks::hooks_add_event;
use crate::events::monitor::monitor_parse;
use crate::platform::bytes::build_c_string_or_fatal;
use bstr::{BStr, BString};
pub const MONITOR_NOTIFY_TRUE: i32 = 0x2 as i32;
pub static cmd_set_option_entry: CommandEntry = CommandEntry {
    name: c"set-option",
    alias: Some(c"set"),
    args: ArgumentParseSpec {
        template: c"aFgopqst:uUw",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgopqsuUw] [-t target-pane] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_option_exec,
};
pub static cmd_set_window_option_entry: CommandEntry = CommandEntry {
    name: c"set-window-option",
    alias: Some(c"setw"),
    args: ArgumentParseSpec {
        template: c"aFgoqt:u",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgoqu] [-t target-window] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_option_exec,
};
pub static cmd_set_hook_entry: CommandEntry = CommandEntry {
    name: c"set-hook",
    alias: None,
    args: ArgumentParseSpec {
        template: c"agpERTt:uB:w",
        lower: 0,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_option_exec,
};
unsafe fn cmd_set_option_args_parse(
    args: *mut Args,
    idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> ArgumentParseKind {
    // SAFETY: argument parsing keeps this argument set live during the callback.
    let arguments = &*args;
    if arguments.flag_count(b'B') != 0 || idx == 1 {
        ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING
    } else {
        ArgumentParseKind::ARGS_PARSE_STRING
    }
}
unsafe fn cmd_set_hook_event_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    if arguments.count() == 0 {
        ctx.error_fmt(|message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    if arguments.count() != 1 {
        ctx.error_fmt(|message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    let event_name = arguments
        .string(0)
        .expect("set-hook event name exists");
    let argument = format_single_from_target(ctx.core_handle(), ctx.item_id(), event_name);
    if argument.first() != Some(&b'@') {
        ctx.error_fmt(|message| message.bytes(b"event name must start with @"));
        return Err(CmdError);
    }
    let mut event = NotificationData::new();
    event.set_target(target);
    // SAFETY: `ep` is the live payload created above and is handed off to `events_fire` below.
    let payload = &mut *event;
    let client = ctx.client();
    if let Some(client) = client.as_mut() {
        payload.set_client(b"client", client);
    }
    let session = target.session();
    if let Some(session) = session.as_ref() {
        payload.set_session(b"session", session);
    }
    let window = target.window();
    if let Some(window) = window.as_ref() {
        payload.set_window(b"window", window);
    }
    let winlink = target.winlink();
    if let Some(winlink) = winlink.as_ref() {
        payload.set_int(b"window_index", winlink.idx);
    } else if target.index != -1 {
        payload.set_int(b"window_index", target.index);
    }
    let pane = target.pane();
    if let Some(pane) = pane.as_mut() {
        payload.set_pane(b"pane", pane);
    }
    events_fire(Notification::custom(&argument, event));
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_set_hook_monitor_exec(ctx: &CmdCtx<'_, '_>, args: *mut Args, window: i32) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*args;
    let core_state = ctx.core();
    let core = core_state.handle();
    let target = ctx.target();
    if arguments.count() > 1 {
        ctx.error_fmt(|message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    let subscription = arguments
        .get(b'B')
        .expect("-B carries a subscription");
    let unset = arguments.flag_count(b'u') != 0;
    let parsed = monitor_parse(subscription);
    if parsed.is_none() && !unset {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid subscription: ");
            message.bytes(subscription);
        });
        return Err(CmdError);
    }
    let (name, r#type, id, format) = match parsed {
        Some(parsed) => (parsed.name, parsed.r#type, parsed.id, parsed.format),
        None => (BString::from(subscription), MonitorTargetKind::MONITOR_SESSION, -1, BString::default()),
    };
    if name.first() != Some(&b'@') {
        ctx.error_fmt(|message| message.bytes(b"monitor hook name must start with @"));
    } else {
        let name_string = build_c_string_or_fatal(|value| value.bytes(&name));
        let monitor_value = if !unset && arguments.count() != 0 {
            let original = arguments
                .string(0)
                .expect("monitor command exists");
            Some(if arguments.flag_count(b'F') != 0 {
                format_single_from_target(core, ctx.item_id(), original)
            } else {
                BString::from(original)
            })
        } else {
            None
        };
        match scope_from_name(core_state, args, window != 0, name_string.as_ptr(), target) {
            Err(error) => {
                let error_message = error.message();
                ctx.error_fmt(|message| message.bytes(error_message.as_ref()));
            }
            Ok((scope, mut options)) => {
                if unset {
                    let monitor = options.with_mut(|options| {
                        options
                            .get_only_mut(&name)
                            .and_then(OptionEntry::take_monitor)
                    });
                    drop(monitor);
                } else {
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
                    let session = if global { ptr::null_mut() } else { target.session() };
                    let flags = if arguments.flag_count(b'T') != 0 {
                        MONITOR_NOTIFY_TRUE
                    } else {
                        0
                    };
                    if changed {
                        push_option_changes(core_state, name_string.as_ptr());
                    }
                    hooks_monitor_add(core, &name, r#type, id, &format, flags, target, session, scope, global);
                }
                return Ok(CmdFlow::Normal);
            }
        }
    }
    Err(CmdError)
}
unsafe fn cmd_set_option_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let arguments_pointer = cmd_get_args(self_0);
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*arguments_pointer;
    let append = arguments.flag_count(b'a') != 0;
    let target = ctx.target();
    let window = (cmd_get_entry(self_0) == &raw const cmd_set_window_option_entry) as i32;
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'E') != 0 {
        return cmd_set_hook_event_exec(command, ctx);
    }
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'B') != 0 {
        return cmd_set_hook_monitor_exec(ctx, arguments_pointer, window);
    }
    let core = ctx.core();
    if arguments.count() == 0 {
        ctx.error_fmt(|message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    let argument = format_single_from_target(
        ctx.core_handle(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("set-option argument exists"),
    );
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'R') != 0 {
        hooks_run(ctx.core_handle(), ctx.item_id(), &argument);
        return Ok(CmdFlow::Normal);
    }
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
    let array_key_c = array_key
        .as_ref()
        .map(|key| build_c_string_or_fatal(|value| value.bytes(key)));
    let array_key = array_key_c.as_deref();
    '_fail: {
        '_out: {
            let original_value = arguments.string(1);
            let expanded = if arguments.flag_count(b'F') != 0 {
                original_value.map(|value| format_single_from_target(ctx.core_handle(), ctx.item_id(), value))
            } else {
                None
            };
            let value = match &expanded {
                Some(expanded) => Some(BStr::new(expanded.as_slice())),
                None => original_value,
            };
            let (scope, mut oo) = match scope_from_name(core, arguments_pointer, window != 0, name, target) {
                Ok(found) => found,
                Err(error) => {
                    if arguments.flag_count(b'q') != 0 {
                        break '_out;
                    }
                    ctx.error_fmt(|message| {
                        message.bytes(
                            error
                                .message()
                                .as_ref(),
                        )
                    });
                    break '_fail;
                }
            };
            let owner = oo.owner(scope, target);
            let (is_set, array_item_is_set) = oo.with(|options| {
                let option = options.get_only(name_bytes);
                let array_item_is_set = match array_key {
                    Some(key) => option.is_some_and(|option| {
                        option
                            .array_item(key.to_bytes())
                            .is_some()
                    }),
                    _ => false,
                };
                (option.is_some(), array_item_is_set)
            });
            let (is_array, definition) = core
                .options(owner)
                .with_entry(name_bytes, |option| {
                    let is_array = option.is_some_and(OptionEntry::is_array);
                    let definition = option.and_then(OptionEntry::definition);
                    (is_array, definition)
                });
            let mut removed_monitors = Vec::new();
            let release_monitors = |monitors: &mut Vec<_>| {
                for monitor in monitors.drain(..) {
                    drop(monitor);
                }
            };
            if array_key.is_some() && (name_bytes.first() == Some(&b'@') || !is_array) {
                ctx.error_fmt(|message| {
                    message.bytes(b"not an array: ");
                    message.bytes(&argument);
                });
                break '_fail;
            }
            if arguments.flag_count(b'u') == 0 && arguments.flag_count(b'o') != 0 {
                let already = if array_key.is_some() { array_item_is_set } else { is_set };
                if already {
                    if arguments.flag_count(b'q') != 0 {
                        break '_out;
                    }
                    ctx.error_fmt(|message| {
                        message.bytes(b"already set: ");
                        message.bytes(&argument);
                    });
                    break '_fail;
                }
            }
            let mut pane_error = None;
            if arguments.flag_count(b'U') != 0 && scope == OptionScope::WINDOW {
                let mut pane_pointer = crate::mux::window::window_pane_first(target.window());
                while !pane_pointer.is_null() {
                    // SAFETY: pane iteration keeps this pane and its option store live.
                    let pane = &mut *pane_pointer;
                    let pane_options = &mut *pane.options();
                    if pane_options
                        .get_only(name_bytes)
                        .is_some()
                    {
                        if array_key.is_none() {
                            if let Some(monitor) = pane_options
                                .get_only_mut(name_bytes)
                                .and_then(OptionEntry::take_monitor)
                            {
                                removed_monitors.push(monitor);
                            }
                        }
                        if let Err(error) = pane_options.unset(name_bytes, array_key.map(CStr::to_bytes), None) {
                            pane_error = Some(error);
                            break;
                        }
                    }
                    pane_pointer = crate::mux::window::window_pane_next(target.window(), pane_pointer);
                }
            }
            if let Some(error) = pane_error {
                release_monitors(&mut removed_monitors);
                ctx.error_fmt(|message| {
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    )
                });
                break '_fail;
            }
            let result = if arguments.flag_count(b'u') != 0 || arguments.flag_count(b'U') != 0 {
                if !is_set {
                    release_monitors(&mut removed_monitors);
                    break '_out;
                }
                // A global schema option is reset to its default, parsed before the store is borrowed;
                // a user option is simply removed.
                let prepared = match definition {
                    Some(definition) if oo.is_global() && array_key.is_none() => {
                        Some(definition.default_command())
                    }
                    _ => None,
                };
                if array_key.is_none() {
                    let monitor = oo.with_mut(|options| {
                        options
                            .get_only_mut(name_bytes)
                            .and_then(OptionEntry::take_monitor)
                    });
                    if let Some(monitor) = monitor {
                        removed_monitors.push(monitor);
                    }
                }
                oo.with_mut(|options| options.unset(name_bytes, array_key.map(CStr::to_bytes), prepared))
            } else if name_bytes.first() == Some(&b'@') {
                let Some(value) = value else {
                    release_monitors(&mut removed_monitors);
                    ctx.error_fmt(|message| message.bytes(b"empty value"));
                    break '_fail;
                };
                oo.with_mut(|options| {
                    options.set_string(name_bytes, value, append);
                });
                Ok(())
            } else if array_key.is_none() && !is_array {
                let definition = definition.expect("a schema option has a definition");
                if definition
                    .kind
                    .is_command()
                {
                    match value {
                        Some(value) => match CmdList::parse(value, None).map_err(OptionError::from) {
                            Ok(command) => {
                                oo.with_mut(|options| {
                                    options.set_command(name_bytes, command);
                                });
                                Ok(())
                            }
                            Err(error) => Err(error),
                        },
                        None => Err("empty value".into()),
                    }
                } else {
                    let inherited_number = (value.is_none()
                        && matches!(
                            definition.kind,
                            crate::config::options::OptionKind::Flag
                                | crate::config::options::OptionKind::Choice
                        ))
                    .then(|| {
                        core.options(owner)
                            .number(name_bytes)
                    });
                    core.with_style_hyperlinks(|links| {
                        oo.with_mut(|options| {
                            options.set_from_text(
                                links,
                                Some(definition),
                                definition
                                    .name
                                    .as_bytes(),
                                value.map(|text| text.as_ref()),
                                append,
                                inherited_number,
                            )
                        })
                    })
                }
            } else {
                let Some(value) = value else {
                    release_monitors(&mut removed_monitors);
                    ctx.error_fmt(|message| message.bytes(b"empty value"));
                    break '_fail;
                };
                let value = build_c_string_or_fatal(|output| output.bytes(value));
                let definition = definition.expect("an array option has a definition");
                oo.set_array(definition, array_key, &value, append)
            };
            if let Err(error) = result {
                release_monitors(&mut removed_monitors);
                ctx.error_fmt(|message| {
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    )
                });
                break '_fail;
            }
            release_monitors(&mut removed_monitors);
            if name_bytes.first() == Some(&b'@') && cmd_get_entry(self_0) == &raw const cmd_set_hook_entry {
                hooks_add_event(name);
            }
            push_option_changes(core, name);
        }
        return Ok(CmdFlow::Normal);
    }
    Err(CmdError)
}
