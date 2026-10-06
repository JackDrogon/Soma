use crate::events::hooks::Hooks;
use std::ffi::CStr;
use std::ptr;

use crate::app::option_changes::OptionChanges;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdList, CmdResult, Command};
pub use crate::events::monitor::MonitorTargetKind;
use crate::format::format_single_from_target;

use crate::events::{Events, Notification, NotificationData};

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd_queue::CmdCtx;
use crate::command::option_target::scope_from_name;
use crate::config::options::{OptionEntry, OptionName, OptionScope, OptionTextUpdate};
use crate::error::{
    Code, CommandError, ConfigError, ControlError, Error, EventsError, OptionName as ErrorOptionName,
};
use crate::events::monitor::{MonitorNotifyFlags, monitor_parse};
use crate::platform::bytes::build_c_string;
use bstr::{BStr, BString};
pub static CMD_SET_OPTION_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_SET_WINDOW_OPTION_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_SET_HOOK_ENTRY: CommandEntry = CommandEntry {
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
fn cmd_set_option_args_parse(
    arguments: &Args,
    index: usize,
    _cursor: &mut usize,
) -> crate::error::Result<ArgumentParseKind> {
    if arguments.flag_count(b'B') != 0 || index == 1 {
        Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
    } else {
        Ok(ArgumentParseKind::ARGS_PARSE_STRING)
    }
}
fn cmd_set_hook_event_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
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
    let argument = format_single_from_target(ctx.core(), ctx.item_id(), event_name);
    if argument.first() != Some(&b'@') {
        let error = Error::from(EventsError::EventNamePrefix);
        ctx.report(&error);
        return Err(error);
    }
    let mut event = NotificationData::new();
    event.set_target_keys(core, target);
    if let Some(client) = ctx.client_key() {
        event.set_client_key(core, b"client", client);
    }
    if let Some(session) = target.session_key() {
        event.set_session_key(core, b"session", session);
    }
    if let Some(window) = target.window_key() {
        event.set_window_key(core, b"window", window);
    }
    let window_index = core.with_registry(|registry| {
        let winlink = registry.winlink(target.winlink_key()?);
        winlink.map(|winlink| winlink.index())
    });
    if let Some(index) = window_index.or(target.index()) {
        event.set_int(b"window_index", index);
    }
    if let Some(pane) = target.pane_key() {
        event.set_pane_key(core, b"pane", pane);
    }
    Events::new(core).fire(Notification::custom(&argument, event));
    Ok(CmdFlow::Normal)
}
fn cmd_set_hook_monitor_exec(ctx: &CmdCtx<'_, '_>, command: &Command, window: bool) -> CmdResult {
    let arguments = command.args();
    let core_state = ctx.core();
    let target = ctx.target();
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
    let (name, r#type, id, format) = match parsed {
        Some(parsed) => (parsed.name, parsed.r#type, parsed.id, parsed.format),
        None => (BString::from(subscription), MonitorTargetKind::MONITOR_SESSION, -1, BString::default()),
    };
    if name.first() != Some(&b'@') {
        let error = Error::from(EventsError::MonitorNamePrefix);
        ctx.report(&error);
        Err(error)
    } else {
        let monitor_value = if !unset && arguments.count() != 0 {
            let original = arguments
                .string(0)
                .expect("monitor command exists");
            Some(if arguments.flag_count(b'F') != 0 {
                format_single_from_target(core_state, ctx.item_id(), original)
            } else {
                BString::from(original)
            })
        } else {
            None
        };
        match scope_from_name(core_state, arguments, window, &name, target) {
            Err(error) => {
                ctx.report(&error);
                Err(error)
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
                    let session = if global { None } else { target.session_key() };
                    let flags = if arguments.flag_count(b'T') != 0 {
                        MonitorNotifyFlags::TRUE_ONLY
                    } else {
                        MonitorNotifyFlags::empty()
                    };
                    if changed {
                        OptionChanges::new(core_state).push(&name);
                    }
                    Hooks::new(core_state).add_monitor(
                        crate::events::hooks::HookMonitorSpec {
                            name: &name,
                            kind: r#type,
                            id,
                            format: &format,
                            flags,
                        },
                        target,
                        session,
                        scope,
                        global,
                    );
                }
                Ok(CmdFlow::Normal)
            }
        }
    }
}

fn cmd_set_option_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let append = arguments.flag_count(b'a') != 0;
    let target = ctx.target();
    let window = ptr::eq(command.entry(), &CMD_SET_WINDOW_OPTION_ENTRY) as i32;
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'E') != 0 {
        return cmd_set_hook_event_exec(command, ctx);
    }
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'B') != 0 {
        return cmd_set_hook_monitor_exec(ctx, command, window != 0);
    }
    let core = ctx.core();
    if arguments.count() == 0 {
        let error = Error::from(CommandError::ArgumentsMissing);
        ctx.report(&error);
        return Err(error);
    }
    let argument = format_single_from_target(
        ctx.core(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("set-option argument exists"),
    );
    if ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) && arguments.flag_count(b'R') != 0 {
        Hooks::new(ctx.core()).run(ctx.item_id(), &argument);
        return Ok(CmdFlow::Normal);
    }
    let matched = match OptionName::resolve(&argument) {
        Ok(matched) => matched,
        Err(error) => {
            if arguments.flag_count(b'q') != 0 {
                return Ok(CmdFlow::Normal);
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
    let name_bytes = matched.name();
    let array_key_c = matched
        .key()
        .map(|key| build_c_string(|value| value.bytes(key)));
    let array_key = array_key_c.as_deref();
    '_out: {
        let original_value = arguments.string(1);
        let expanded = if arguments.flag_count(b'F') != 0 {
            original_value.map(|value| format_single_from_target(ctx.core(), ctx.item_id(), value))
        } else {
            None
        };
        let value = match &expanded {
            Some(expanded) => Some(BStr::new(expanded.as_slice())),
            None => original_value,
        };
        let (scope, mut oo) = match scope_from_name(core, arguments, window != 0, name_bytes, target) {
            Ok(found) => found,
            Err(error) => {
                if arguments.flag_count(b'q') != 0 {
                    break '_out;
                }
                ctx.report(&error);
                return Err(error);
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
                    break '_out;
                }
                let error = Error::from(ConfigError::OptionAlreadySet {
                    name: argument,
                });
                ctx.report(&error);
                return Err(error);
            }
        }
        let mut pane_error = None;
        if arguments.flag_count(b'U') != 0 && scope == OptionScope::WINDOW {
            let pane_keys = core.with_registry(|registry| {
                registry
                    .window_pane_keys(
                        target
                            .window_key()
                            .expect("window scope has a window"),
                    )
                    .expect("target window is registered")
            });
            for pane_key in pane_keys {
                let result = core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane_key)
                        .expect("window pane is registered");
                    let pane_options = pane.options_mut();
                    if pane_options
                        .get_only(name_bytes)
                        .is_some()
                    {
                        if array_key.is_none()
                            && let Some(monitor) = pane_options
                                .get_only_mut(name_bytes)
                                .and_then(OptionEntry::take_monitor)
                        {
                            removed_monitors.push(monitor);
                        }
                        return pane_options.unset(core, name_bytes, array_key.map(CStr::to_bytes), None);
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    pane_error = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = pane_error {
            release_monitors(&mut removed_monitors);
            ctx.report(&error);
            return Err(error);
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
                    Some(definition.default_command(core))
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
            oo.with_mut(|options| options.unset(core, name_bytes, array_key.map(CStr::to_bytes), prepared))
        } else if name_bytes.first() == Some(&b'@') {
            let Some(value) = value else {
                release_monitors(&mut removed_monitors);
                let error = Error::from(ConfigError::OptionValueEmpty);
                ctx.report(&error);
                return Err(error);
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
                    Some(value) => match CmdList::parse(core, value, None) {
                        Ok(command) => {
                            oo.with_mut(|options| {
                                options.set_command(name_bytes, command);
                            });
                            Ok(())
                        }
                        Err(error) => Err(error),
                    },
                    None => Err(ConfigError::OptionValueEmpty.into()),
                }
            } else {
                let inherited_number = (value.is_none()
                    && matches!(
                        definition.kind,
                        crate::config::options::OptionKind::Flag | crate::config::options::OptionKind::Choice
                    ))
                .then(|| {
                    core.options(owner)
                        .number(name_bytes)
                });
                core.with_style_hyperlinks(|links| {
                    oo.with_mut(|options| {
                        options.set_from_text(
                            core,
                            links,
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
                })
            }
        } else {
            let Some(value) = value else {
                release_monitors(&mut removed_monitors);
                let error = Error::from(ConfigError::OptionValueEmpty);
                ctx.report(&error);
                return Err(error);
            };
            let value = build_c_string(|output| output.bytes(value));
            let definition = definition.expect("an array option has a definition");
            oo.set_array(core, definition, array_key, &value, append)
        };
        if let Err(error) = result {
            release_monitors(&mut removed_monitors);
            ctx.report(&error);
            return Err(error);
        }
        release_monitors(&mut removed_monitors);
        if name_bytes.first() == Some(&b'@') && ptr::eq(command.entry(), &CMD_SET_HOOK_ENTRY) {
            Events::new(core).add_hook(name_bytes);
        }
        OptionChanges::new(core).push(name_bytes);
    }
    Ok(CmdFlow::Normal)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;

    mod reports {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_actions::ServerActions;
        use crate::command::cmd::CmdListPrint;
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
        use crate::config::options::OptionDef;

        /// Given invalid options and hooks, when queued, then each reports once unless quiet suppresses it.
        #[test]
        fn messages_and_quiet() {
            // Given
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::config::options::test_support::install_non_command_defaults(&core);
                core.global_options()
                    .borrow_mut()
                    .set_default(&core, OptionDef::find(b"message-limit").unwrap());
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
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
                    (b"set-option -qg no-such-option x", None),
                    (b"show-options -qg no-such-option", None),
                    (b"set-option -qog status-interval 1", None),
                ];
                for &(command, expected) in cases {
                    let list = CmdList::parse(&core, command, None).unwrap();
                    let printed = list.print(CmdListPrint::empty());
                    core.command_queues()
                        .append(None, cmdq_get_command(list, None));
                    let before = ServerActions::new(&core)
                        .messages_newest_first()
                        .len();

                    // When
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 1, "{command:?}");

                    // Then
                    let messages = ServerActions::new(&core).messages_newest_first();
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
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};

        /// Given a user option, when appending and then setting only if unset, then the original byte value survives.
        #[test]
        fn append_and_only_if_unset_preserve_existing_values() {
            // Given
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("test driver");
                let commands = CmdList::parse(
                    &core,
                    b"set-option -g @probe first; set-option -ag @probe second; set-option -oqg @probe ignored",
                    None,
                )
                .unwrap_or_else(|error| panic!("test commands: {:?}", error.message()));
                core.command_queues()
                    .append(None, cmdq_get_command(commands, None));
                // When
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 3);
                // Then
                let value = core
                    .global_session_options()
                    .borrow()
                    .get_only(b"@probe")
                    .expect("user option")
                    .to_bytes(core.utf8(), None, false);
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
            // Given
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("test driver");
                let commands = CmdList::parse(&core, b"set-option -g @probe value; set-option -ug @probe", None)
                    .unwrap_or_else(|error| panic!("test commands: {:?}", error.message()));
                core.command_queues()
                    .append(None, cmdq_get_command(commands, None));
                // When
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 2);
                // Then
                assert!(
                    core.global_session_options()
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
}
