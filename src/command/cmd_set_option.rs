use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
use crate::events::hooks::{hooks_monitor_add, hooks_monitor_remove, hooks_run};
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::events::monitor::monitor_type;
use crate::format::format_single_from_target;
pub use crate::mux::session::session;
pub use crate::mux::window::window_pane;

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_client, event_payload_set_int, event_payload_set_pane,
    event_payload_set_session, event_payload_set_target, event_payload_set_window,
};

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::tmux::{global_options, global_s_options, global_w_options};
use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::config::options::{
    OptionEntry, OptionMatchError, OptionStore, options_array_assign, options_array_clear, options_array_get,
    options_array_set, options_empty, options_get, options_get_only, options_get_string, options_is_array,
    options_match_name, options_push_changes, options_remove_or_default, options_scope_from_name,
    options_set_from_string, options_set_string_value, options_table_entry,
};
use crate::config::options_table::OptionScope;
use crate::events::hooks::hooks_add_event;
use crate::events::monitor::monitor_parse;
use crate::platform::xmalloc::{xasprintf, xstrdup};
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
    mut args: *mut Args,
    mut idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if args_has(args, 'B' as u8) != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    if idx == 1 as u32 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe fn cmd_set_hook_event_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut c: *mut client = ptr::null_mut();
    let mut argument: *mut ::core::ffi::c_char = ptr::null_mut();
    if args_count(args) == 0 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    if args_count(args) != 1 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u32));
    if *argument as i32 != '@' as i32 {
        cmdq_error_fmt(item, |message| message.bytes(b"event name must start with @"));
        free(argument as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    ep = event_payload_create();
    event_payload_set_target(ep, target);
    c = cmdq_get_client(item);
    if !c.is_null() {
        event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    let session = target.session();
    if !session.is_null() {
        event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, session);
    }
    let window = target.window();
    if !window.is_null() {
        event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, window);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        event_payload_set_int(ep, b"window_index\0".as_ptr() as *const ::core::ffi::c_char, (*winlink).idx);
    } else if target.index != -1 {
        event_payload_set_int(ep, b"window_index\0".as_ptr() as *const ::core::ffi::c_char, target.index);
    }
    let pane = target.pane();
    if !pane.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, pane);
    }
    events_fire(argument, ep);
    free(argument as *mut ::core::ffi::c_void);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_set_hook_monitor_exec(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut window: i32,
) -> CmdResult {
    let target = cmdq_get_target(item);
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut newvalue: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut old: *const ::core::ffi::c_char = ptr::null();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: i32 = 0;
    let mut flags: i32 = 0 as i32;
    if args_count(args) > 1 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return Err(CmdError);
    }
    value = args_get(args, 'B' as u8);
    if args_has(args, 'u' as u8) != 0 {
        if monitor_parse(value, &raw mut name, &raw mut r#type, &raw mut id, &raw mut format) != 0 as i32 {
            name = xstrdup(value);
        }
        free(format as *mut ::core::ffi::c_void);
        format = ptr::null_mut();
    } else if monitor_parse(value, &raw mut name, &raw mut r#type, &raw mut id, &raw mut format) != 0 as i32 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid subscription: ");
            message.c_str(value);
        });
        return Err(CmdError);
    }
    if *name as i32 != '@' as i32 {
        cmdq_error_fmt(item, |message| message.bytes(b"monitor hook name must start with @"));
    } else {
        match options_scope_from_name(args, window != 0, name, target) {
            Err(error) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(
                        error
                            .message()
                            .to_bytes(),
                    )
                });
            }
            Ok((_, tree)) => {
                oo = tree;
                if args_has(args, 'u' as u8) != 0 {
                    hooks_monitor_remove(oo, name);
                } else {
                    if args_count(args) != 0 as u32 {
                        value = args_string(args, 0 as u32);
                        if args_has(args, b'F') != 0 {
                            expanded = format_single_from_target(core, item, value);
                            value = expanded;
                        }
                        o = options_get_only(oo, name);
                        if args_has(args, 'o' as u8) == 0 || o.is_null() {
                            if args_has(args, b'a') != 0 && !o.is_null() {
                                old = options_get_string(oo, name);
                                xasprintf(
                                    &raw mut newvalue,
                                    b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    old,
                                    value,
                                );
                                value = newvalue;
                            }
                            options_set_string_value(
                                oo,
                                CStr::from_ptr(name),
                                false,
                                CStr::from_ptr(value).to_bytes(),
                            );
                            options_push_changes(name);
                        }
                    }
                    if !ptr::addr_eq(oo, global_options)
                        && !ptr::addr_eq(oo, global_s_options)
                        && !ptr::addr_eq(oo, global_w_options)
                    {
                        s = target.session();
                    }
                    if args_has(args, 'T' as u8) != 0 {
                        flags |= MONITOR_NOTIFY_TRUE;
                    }
                    hooks_monitor_add(core, item, oo, name, r#type, id, format, flags, target, s);
                }
                free(newvalue as *mut ::core::ffi::c_void);
                free(expanded as *mut ::core::ffi::c_void);
                free(name as *mut ::core::ffi::c_void);
                free(format as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    free(newvalue as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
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
    let args: *mut Args = cmd_get_args(self_0);
    let mut append: i32 = args_has(args, b'a');
    let target = cmdq_get_target(item);
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let mut parent: *mut OptionEntry = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut po: *mut OptionEntry = ptr::null_mut();
    let mut argument: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut window: i32 = 0;
    let mut already: i32 = 0;
    window = (cmd_get_entry(self_0) == &raw const cmd_set_window_option_entry) as i32;
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'E' as u8) != 0 {
        return cmd_set_hook_event_exec(command, item, io);
    }
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'B' as u8) != 0 {
        return cmd_set_hook_monitor_exec(io.core_handle(), item, args, window);
    }
    if args_count(args) == 0 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return Err(CmdError);
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u32));
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'R' as u8) != 0 {
        hooks_run(io.core_handle(), item, argument);
        free(argument as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    }
    let (option_name, array_key) = match options_match_name(CStr::from_ptr(argument)) {
        Ok(matched) => matched,
        Err(error) => {
            let quiet = args_has(args, 'q' as u8) != 0;
            if !quiet {
                let what: &[u8] = if error == OptionMatchError::Ambiguous {
                    b"ambiguous option: "
                } else {
                    b"invalid option: "
                };
                cmdq_error_fmt(item, |message| {
                    message.bytes(what);
                    message.c_str(argument);
                });
            }
            free(argument as *mut ::core::ffi::c_void);
            return if quiet { Ok(CmdFlow::Normal) } else { Err(CmdError) };
        }
    };
    let name = option_name.as_ptr();
    let array_key = array_key.as_deref();
    '_fail: {
        '_out: {
            if args_count(args) < 2 as u32 {
                value = ptr::null();
            } else {
                value = args_string(args, 1 as u32);
            }
            if !value.is_null() && args_has(args, b'F') != 0 {
                expanded = format_single_from_target(io.core_handle(), item, value);
                value = expanded;
            }
            let (scope, oo) = match options_scope_from_name(args, window != 0, name, target) {
                Ok(found) => found,
                Err(error) => {
                    if args_has(args, 'q' as u8) != 0 {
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
            o = options_get_only(oo, name);
            parent = options_get(oo, name);
            if array_key.is_some() && (*name as i32 == '@' as i32 || options_is_array(parent) == 0) {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"not an array: ");
                    message.c_str(argument);
                });
                break '_fail;
            } else {
                if args_has(args, 'u' as u8) == 0 && args_has(args, 'o' as u8) != 0 {
                    already = match array_key {
                        None => !o.is_null(),
                        Some(key) => !o.is_null() && !options_array_get(o, key.as_ptr()).is_null(),
                    } as i32;
                    if already != 0 {
                        if args_has(args, 'q' as u8) != 0 {
                            break '_out;
                        } else {
                            cmdq_error_fmt(item, |message| {
                                message.bytes(b"already set: ");
                                message.c_str(argument);
                            });
                            break '_fail;
                        }
                    }
                }
                's_259: {
                    if args_has(args, 'U' as u8) != 0 && scope == OptionScope::WINDOW {
                        r#loop = crate::mux::window::window_pane_first(target.window());
                        loop {
                            if r#loop.is_null() {
                                break 's_259;
                            }
                            po = options_get_only((*r#loop).options, name);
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
                if args_has(args, 'u' as u8) != 0 || args_has(args, 'U' as u8) != 0 {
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
                } else if *name as i32 == '@' as i32 {
                    if value.is_null() {
                        cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                        break '_fail;
                    } else {
                        options_set_string_value(
                            oo,
                            &option_name,
                            append != 0,
                            CStr::from_ptr(value).to_bytes(),
                        );
                        if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry {
                            hooks_add_event(name);
                        }
                    }
                } else if array_key.is_none() && options_is_array(parent) == 0 {
                    let result = options_set_from_string(
                        oo,
                        options_table_entry(parent),
                        (*options_table_entry(parent))
                            .name
                            .as_ptr(),
                        (!value.is_null()).then(|| CStr::from_ptr(value)),
                        append != 0,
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
                } else if value.is_null() {
                    cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                    break '_fail;
                } else {
                    if o.is_null() {
                        o = options_empty(oo, options_table_entry(parent));
                    }
                    let result = match array_key {
                        None => {
                            if append == 0 {
                                options_array_clear(o);
                            }
                            options_array_assign(o, CStr::from_ptr(value))
                        }
                        Some(key) => options_array_set(o, key, CStr::from_ptr(value), append != 0),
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
        free(argument as *mut ::core::ffi::c_void);
        free(expanded as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    }
    free(argument as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
    Err(CmdError)
}
