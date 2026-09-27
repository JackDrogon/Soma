use crate::app::core::CoreHandle;
use crate::events::hooks::{hooks_monitor_add, hooks_monitor_remove, hooks_run};
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::events::monitor::monitor_type;
use crate::format::format_single_from_target_bytes;
pub use crate::mux::window::window_pane;

use crate::events::events_fire;
use crate::events::payload::{event_payload_create, event_payload_set_target};

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::tmux::{global_options, global_s_options, global_w_options};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::config::options::{
    OptionEntry, OptionMatchError, options_array_assign, options_array_clear, options_array_set, options_empty,
    options_is_array, options_match_name, options_push_changes, options_remove_or_default,
    options_scope_from_name, options_set_from_string, options_table_entry,
};
use crate::config::options_table::OptionScope;
use crate::events::hooks::hooks_add_event;
use crate::events::monitor::monitor_parse;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::xmalloc::xstrdup;
use bstr::BStr;
use std::ffi::CStr;
pub const MONITOR_NOTIFY_TRUE: i32 = 0x2 as i32;
pub static cmd_set_option_entry: cmd_entry = cmd_entry {
    name: c"set-option",
    alias: Some(c"set"),
    args: args_parse {
        template: c"aFgopqst:uUw",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgopqsuUw] [-t target-pane] option [value]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_option_exec,
};
pub static cmd_set_window_option_entry: cmd_entry = cmd_entry {
    name: c"set-window-option",
    alias: Some(c"setw"),
    args: args_parse {
        template: c"aFgoqt:u",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgoqu] [-t target-window] option [value]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_option_exec,
};
pub static cmd_set_hook_entry: cmd_entry = cmd_entry {
    name: c"set-hook",
    alias: None,
    args: args_parse {
        template: c"agpERTt:uB:w",
        lower: 0,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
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
) -> args_parse_type {
    // SAFETY: argument parsing keeps this argument set live during the callback.
    let arguments = &*args;
    if arguments.flag_count(b'B') != 0 || idx == 1 {
        args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
    } else {
        args_parse_type::ARGS_PARSE_STRING
    }
}
unsafe fn cmd_set_hook_event_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    if arguments.count() == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    if arguments.count() != 1 {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    let event_name = arguments
        .string(0)
        .expect("set-hook event name exists");
    let argument = format_single_from_target_bytes(io.core_handle(), item, event_name);
    if argument.first() != Some(&b'@') {
        cmdq_error_fmt(item, |message| message.bytes(b"event name must start with @"));
        return Err(CmdError);
    }
    let ep = event_payload_create();
    event_payload_set_target(ep, target);
    // SAFETY: `ep` is the live payload created above and is handed off to `events_fire` below.
    let payload = &mut *ep;
    let client = cmdq_get_client(item);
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
    events_fire(build_c_string_or_fatal(|value| value.bytes(&argument)).as_ptr(), ep);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_set_hook_monitor_exec(
    core: CoreHandle,
    item: *mut cmdq_item,
    args: *mut Args,
    window: i32,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*args;
    let target = cmdq_get_target(item);
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: i32 = 0;
    if arguments.count() > 1 {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    let subscription = arguments
        .get(b'B')
        .expect("-B carries a subscription");
    if arguments.flag_count(b'u') != 0 {
        if monitor_parse(
            build_c_string_or_fatal(|value| value.bytes(subscription)).as_ptr(),
            &raw mut name,
            &raw mut r#type,
            &raw mut id,
            &raw mut format,
        ) != 0 as i32
        {
            name = xstrdup(build_c_string_or_fatal(|value| value.bytes(subscription)).as_ptr());
        }
        free(format as *mut ::core::ffi::c_void);
        format = ptr::null_mut();
    } else if monitor_parse(
        build_c_string_or_fatal(|value| value.bytes(subscription)).as_ptr(),
        &raw mut name,
        &raw mut r#type,
        &raw mut id,
        &raw mut format,
    ) != 0 as i32
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid subscription: ");
            message.bytes(subscription);
        });
        return Err(CmdError);
    }
    if *name as i32 != '@' as i32 {
        cmdq_error_fmt(item, |message| message.bytes(b"monitor hook name must start with @"));
    } else {
        match options_scope_from_name(args, window != 0, name, target) {
            Err(error) => {
                let error_message = error.message();
                cmdq_error_fmt(item, |message| message.bytes(error_message.to_bytes()));
            }
            Ok((_, oo)) => {
                if arguments.flag_count(b'u') != 0 {
                    hooks_monitor_remove(oo, name);
                } else {
                    if arguments.count() != 0 {
                        let original_value = arguments
                            .string(0)
                            .expect("monitor command exists");
                        let expanded = (arguments.flag_count(b'F') != 0)
                            .then(|| format_single_from_target_bytes(core, item, original_value));
                        let value = match &expanded {
                            Some(expanded) => BStr::new(expanded.as_slice()),
                            None => original_value,
                        };
                        let name_bytes = CStr::from_ptr(name).to_bytes();
                        // SAFETY: the selected option store remains live during this command.
                        let option = (&mut *oo).get_only(name_bytes);
                        if arguments.flag_count(b'o') == 0 || option.is_null() {
                            (&mut *oo).set_string(name_bytes, value, arguments.flag_count(b'a') != 0);
                            options_push_changes(name);
                        }
                    }
                    let session = if !ptr::addr_eq(oo, global_options)
                        && !ptr::addr_eq(oo, global_s_options)
                        && !ptr::addr_eq(oo, global_w_options)
                    {
                        target.session()
                    } else {
                        ptr::null_mut()
                    };
                    let flags = if arguments.flag_count(b'T') != 0 {
                        MONITOR_NOTIFY_TRUE
                    } else {
                        0
                    };
                    hooks_monitor_add(core, item, oo, name, r#type, id, format, flags, target, session);
                }
                free(name as *mut ::core::ffi::c_void);
                free(format as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
    Err(CmdError)
}
unsafe fn cmd_set_option_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let arguments_pointer = cmd_get_args(self_0);
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*arguments_pointer;
    let append = arguments.flag_count(b'a') != 0;
    let target = cmdq_get_target(item);
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let mut parent: *mut OptionEntry = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut po: *mut OptionEntry = ptr::null_mut();
    let mut already: i32 = 0;
    let window = (cmd_get_entry(self_0) == &raw const cmd_set_window_option_entry) as i32;
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'E') != 0 {
        return cmd_set_hook_event_exec(command, item, io);
    }
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'B') != 0 {
        return cmd_set_hook_monitor_exec(io.core_handle(), item, arguments_pointer, window);
    }
    if arguments.count() == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    let argument = format_single_from_target_bytes(
        io.core_handle(),
        item,
        arguments
            .string(0)
            .expect("set-option argument exists"),
    );
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && arguments.flag_count(b'R') != 0 {
        hooks_run(io.core_handle(), item, build_c_string_or_fatal(|value| value.bytes(&argument)).as_ptr());
        return Ok(CmdFlow::Normal);
    }
    let parsed_argument = build_c_string_or_fatal(|value| value.bytes(&argument));
    let (option_name, array_key) = match options_match_name(&parsed_argument) {
        Ok(matched) => matched,
        Err(error) => {
            let quiet = arguments.flag_count(b'q') != 0;
            if !quiet {
                let what: &[u8] = if error == OptionMatchError::Ambiguous {
                    b"ambiguous option: "
                } else {
                    b"invalid option: "
                };
                cmdq_error_fmt(item, |message| {
                    message.bytes(what);
                    message.bytes(&argument);
                });
            }
            return if quiet { Ok(CmdFlow::Normal) } else { Err(CmdError) };
        }
    };
    let name = option_name.as_ptr();
    let name_bytes = option_name.to_bytes();
    let array_key = array_key.as_deref();
    '_fail: {
        '_out: {
            let original_value = arguments.string(1);
            let expanded = if arguments.flag_count(b'F') != 0 {
                original_value.map(|value| format_single_from_target_bytes(io.core_handle(), item, value))
            } else {
                None
            };
            let value = match &expanded {
                Some(expanded) => Some(BStr::new(expanded.as_slice())),
                None => original_value,
            };
            let (scope, oo) = match options_scope_from_name(arguments_pointer, window != 0, name, target) {
                Ok(found) => found,
                Err(error) => {
                    if arguments.flag_count(b'q') != 0 {
                        break '_out;
                    }
                    cmdq_error_fmt(item, |message| {
                        message.bytes(
                            error
                                .message()
                                .to_bytes(),
                        )
                    });
                    break '_fail;
                }
            };
            // SAFETY: the selected option store remains live during this command.
            o = (&mut *oo).get_only(name_bytes);
            parent = (&mut *oo).get(name_bytes);
            if array_key.is_some() && (name_bytes.first() == Some(&b'@') || options_is_array(parent) == 0) {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"not an array: ");
                    message.bytes(&argument);
                });
                break '_fail;
            } else {
                if arguments.flag_count(b'u') == 0 && arguments.flag_count(b'o') != 0 {
                    already = match array_key {
                        None => !o.is_null(),
                        Some(key) => {
                            !o.is_null()
                                && !(&mut *o)
                                    .array_item(key.to_bytes())
                                    .is_null()
                        }
                    } as i32;
                    if already != 0 {
                        if arguments.flag_count(b'q') != 0 {
                            break '_out;
                        } else {
                            cmdq_error_fmt(item, |message| {
                                message.bytes(b"already set: ");
                                message.bytes(&argument);
                            });
                            break '_fail;
                        }
                    }
                }
                's_259: {
                    if arguments.flag_count(b'U') != 0 && scope == OptionScope::WINDOW {
                        r#loop = crate::mux::window::window_pane_first(target.window());
                        loop {
                            if r#loop.is_null() {
                                break 's_259;
                            }
                            // SAFETY: pane iteration keeps this pane and its option store live.
                            let pane = &mut *r#loop;
                            let pane_options = &mut *pane.options;
                            po = pane_options.get_only(name_bytes);
                            if !po.is_null() {
                                if let Err(error) = options_remove_or_default(po, array_key) {
                                    cmdq_error_fmt(item, |message| {
                                        message.bytes(
                                            error
                                                .message()
                                                .to_bytes(),
                                        )
                                    });
                                    break '_fail;
                                }
                            }
                            r#loop = crate::mux::window::window_pane_next(target.window(), r#loop);
                        }
                    }
                }
                if arguments.flag_count(b'u') != 0 || arguments.flag_count(b'U') != 0 {
                    if o.is_null() {
                        break '_out;
                    } else if let Err(error) = options_remove_or_default(o, array_key) {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            )
                        });
                        break '_fail;
                    }
                } else if name_bytes.first() == Some(&b'@') {
                    if value.is_none() {
                        cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                        break '_fail;
                    } else {
                        (&mut *oo).set_string(name_bytes, value.expect("the value was checked"), append);
                        if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry {
                            hooks_add_event(name);
                        }
                    }
                } else if array_key.is_none() && options_is_array(parent) == 0 {
                    let value = value.map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
                    let definition = options_table_entry(parent);
                    let result = options_set_from_string(
                        oo,
                        definition,
                        (*definition)
                            .name
                            .as_ptr(),
                        value.as_deref(),
                        append,
                    );
                    if let Err(error) = result {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            )
                        });
                        break '_fail;
                    }
                } else if value.is_none() {
                    cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                    break '_fail;
                } else {
                    if o.is_null() {
                        o = options_empty(oo, options_table_entry(parent));
                    }
                    let value =
                        build_c_string_or_fatal(|output| output.bytes(value.expect("the value was checked")));
                    let result = match array_key {
                        None => {
                            if !append {
                                options_array_clear(o);
                            }
                            options_array_assign(o, &value)
                        }
                        Some(key) => options_array_set(o, key, &value, append),
                    };
                    if let Err(error) = result {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            )
                        });
                        break '_fail;
                    }
                }
                options_push_changes(name);
            }
        }
        return Ok(CmdFlow::Normal);
    }
    Err(CmdError)
}
