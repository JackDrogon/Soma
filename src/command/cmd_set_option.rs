use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::events::hooks::{hooks_monitor_add, hooks_monitor_remove, hooks_run};
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::events::monitor::monitor_type;
use crate::format::format_single_from_target;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::config::options::options_entry;

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_client, event_payload_set_int, event_payload_set_pane,
    event_payload_set_session, event_payload_set_target, event_payload_set_window,
};

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::app::tmux::{global_options, global_s_options, global_w_options};
use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_find::cmd_find_copy_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::config::options::{
    options_array_assign, options_array_clear, options_array_get, options_array_set, options_empty,
    options_from_string, options_get, options_get_only, options_get_string, options_is_array,
    options_match, options_push_changes, options_remove_or_default, options_scope_from_name,
    options_set_string, options_table_entry,
};
use crate::events::hooks::hooks_add_event;
use crate::events::monitor::monitor_parse;
pub use crate::platform::libc_bindings::{u_char, u_int};
use crate::platform::xmalloc::{xasprintf, xstrdup};
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const MONITOR_NOTIFY_TRUE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_set_option_entry: cmd_entry = cmd_entry {
    name: b"set-option\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"set\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aFgopqst:uUw\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-aFgopqsuUw] [-t target-pane] option [value]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_set_option_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_set_window_option_entry: cmd_entry = cmd_entry {
    name: b"set-window-option\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"setw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aFgoqt:u\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-aFgoqu] [-t target-window] option [value]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_set_option_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_set_hook_entry: cmd_entry = cmd_entry {
    name: b"set-hook\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"agpERTt:uB:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_set_option_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_set_option_args_parse(
    mut args: *mut args,
    mut idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if args_has(args, 'B' as u_char) != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    if idx == 1 as u_int {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe extern "C" fn cmd_set_hook_event_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if args_count(args) == 0 as u_int {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_count(args) != 1 as u_int {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    if *argument as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"event name must start with @")
        });
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    ep = event_payload_create();
    event_payload_set_target(ep, target);
    c = cmdq_get_client(item);
    if !c.is_null() {
        event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if !(*target).s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).s,
        );
    }
    if !(*target).w.is_null() {
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).w,
        );
    }
    if !(*target).wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*target).wl).idx,
        );
    } else if (*target).idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).idx,
        );
    }
    if !(*target).wp.is_null() {
        event_payload_set_pane(
            ep,
            b"pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).wp,
        );
    }
    events_fire(argument, ep);
    free(argument as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe fn cmd_set_hook_monitor_exec(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut args: *mut args,
    mut window: ::core::ffi::c_int,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut format: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut newvalue: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut old: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if args_count(args) > 1 as u_int {
        cmdq_error_fmt(item, |message| message.bytes(b"too many arguments"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    value = args_get(args, 'B' as u_char);
    if args_has(args, 'u' as u_char) != 0 {
        if monitor_parse(
            value,
            &raw mut name,
            &raw mut r#type,
            &raw mut id,
            &raw mut format,
        ) != 0 as ::core::ffi::c_int
        {
            name = xstrdup(value);
        }
        free(format as *mut ::core::ffi::c_void);
        format = ::core::ptr::null_mut::<::core::ffi::c_char>();
    } else if monitor_parse(
        value,
        &raw mut name,
        &raw mut r#type,
        &raw mut id,
        &raw mut format,
    ) != 0 as ::core::ffi::c_int
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid subscription: ");
            message.c_str(value);
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"monitor hook name must start with @")
        });
    } else {
        scope = options_scope_from_name(args, window, name, target, &raw mut oo, &raw mut cause);
        if scope == OPTIONS_TABLE_NONE {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
        } else {
            cmd_find_copy_state(&raw mut fs, target);
            if args_has(args, 'u' as u_char) != 0 {
                hooks_monitor_remove(oo, name);
            } else {
                if args_count(args) != 0 as u_int {
                    value = args_string(args, 0 as u_int);
                    if args_has(args, 'F' as u_char) != 0 {
                        expanded = format_single_from_target(core, item, value);
                        value = expanded;
                    }
                    o = options_get_only(oo, name);
                    if args_has(args, 'o' as u_char) == 0 || o.is_null() {
                        if args_has(args, 'a' as u_char) != 0 && !o.is_null() {
                            old = options_get_string(oo, name);
                            xasprintf(
                                &raw mut newvalue,
                                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                                old,
                                value,
                            );
                            value = newvalue;
                        }
                        options_set_string(
                            oo,
                            name,
                            0 as ::core::ffi::c_int,
                            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                            value,
                        );
                        options_push_changes(name);
                    }
                }
                if !std::ptr::addr_eq(oo, global_options)
                    && !std::ptr::addr_eq(oo, global_s_options)
                    && !std::ptr::addr_eq(oo, global_w_options)
                {
                    s = (*target).s;
                }
                if args_has(args, 'T' as u_char) != 0 {
                    flags |= MONITOR_NOTIFY_TRUE;
                }
                hooks_monitor_add(
                    core,
                    item,
                    oo,
                    name,
                    r#type,
                    id,
                    format,
                    flags,
                    &raw mut fs,
                    s,
                );
            }
            free(newvalue as *mut ::core::ffi::c_void);
            free(expanded as *mut ::core::ffi::c_void);
            free(name as *mut ::core::ffi::c_void);
            free(format as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    free(newvalue as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_set_option_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut append: ::core::ffi::c_int = args_has(args, 'a' as u_char);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut r#loop: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut parent: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut po: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut array_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut window: ::core::ffi::c_int = 0;
    let mut already: ::core::ffi::c_int = 0;
    let mut error: ::core::ffi::c_int = 0;
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    window =
        (cmd_get_entry(self_0) == &raw const cmd_set_window_option_entry) as ::core::ffi::c_int;
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'E' as u_char) != 0
    {
        return cmd_set_hook_event_exec(self_0, item, io);
    }
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'B' as u_char) != 0
    {
        return cmd_set_hook_monitor_exec(io.core_handle(), item, args, window);
    }
    if args_count(args) == 0 as u_int {
        cmdq_error_fmt(item, |message| message.bytes(b"missing argument"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry && args_has(args, 'R' as u_char) != 0
    {
        hooks_run(io.core_handle(), item, argument);
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    name = options_match(argument, &raw mut array_key, &raw mut ambiguous);
    '_fail: {
        '_out: {
            if name.is_null() {
                if args_has(args, 'q' as u_char) == 0 {
                    if ambiguous != 0 {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"ambiguous option: ");
                            message.c_str(argument);
                        });
                    } else {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"invalid option: ");
                            message.c_str(argument);
                        });
                    }
                    break '_fail;
                }
            } else {
                if args_count(args) < 2 as u_int {
                    value = ::core::ptr::null::<::core::ffi::c_char>();
                } else {
                    value = args_string(args, 1 as u_int);
                }
                if !value.is_null() && args_has(args, 'F' as u_char) != 0 {
                    expanded = format_single_from_target(io.core_handle(), item, value);
                    value = expanded;
                }
                scope = options_scope_from_name(
                    args,
                    window,
                    name,
                    target,
                    &raw mut oo,
                    &raw mut cause,
                );
                if scope == OPTIONS_TABLE_NONE {
                    if args_has(args, 'q' as u_char) == 0 {
                        cmdq_error_fmt(item, |message| message.c_str(cause));
                        free(cause as *mut ::core::ffi::c_void);
                        break '_fail;
                    }
                } else {
                    o = options_get_only(oo, name);
                    parent = options_get(oo, name);
                    if !array_key.is_null()
                        && (*name as ::core::ffi::c_int == '@' as ::core::ffi::c_int
                            || options_is_array(parent) == 0)
                    {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"not an array: ");
                            message.c_str(argument);
                        });
                        break '_fail;
                    } else {
                        if args_has(args, 'u' as u_char) == 0 && args_has(args, 'o' as u_char) != 0
                        {
                            if array_key.is_null() {
                                already = !o.is_null() as ::core::ffi::c_int;
                            } else if o.is_null() {
                                already = 0 as ::core::ffi::c_int;
                            } else if !options_array_get(o, array_key).is_null() {
                                already = 1 as ::core::ffi::c_int;
                            } else {
                                already = 0 as ::core::ffi::c_int;
                            }
                            if already != 0 {
                                if args_has(args, 'q' as u_char) != 0 {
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
                            if args_has(args, 'U' as u_char) != 0 && scope == OPTIONS_TABLE_WINDOW {
                                r#loop = (*(*target).w).panes.tqh_first;
                                loop {
                                    if r#loop.is_null() {
                                        break 's_259;
                                    }
                                    po = options_get_only((*r#loop).options, name);
                                    if !po.is_null() {
                                        if options_remove_or_default(po, array_key, &raw mut cause)
                                            != 0 as ::core::ffi::c_int
                                        {
                                            cmdq_error_fmt(item, |message| message.c_str(cause));
                                            free(cause as *mut ::core::ffi::c_void);
                                            break '_fail;
                                        }
                                    }
                                    r#loop = (*r#loop).entry.tqe_next;
                                }
                            }
                        }
                        if args_has(args, 'u' as u_char) != 0 || args_has(args, 'U' as u_char) != 0
                        {
                            if o.is_null() {
                                break '_out;
                            } else if options_remove_or_default(o, array_key, &raw mut cause)
                                != 0 as ::core::ffi::c_int
                            {
                                cmdq_error_fmt(item, |message| message.c_str(cause));
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        } else if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
                            if value.is_null() {
                                cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                                break '_fail;
                            } else {
                                options_set_string(
                                    oo,
                                    name,
                                    append,
                                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    value,
                                );
                                if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry {
                                    hooks_add_event(name);
                                }
                            }
                        } else if array_key.is_null() && options_is_array(parent) == 0 {
                            error = options_from_string(
                                oo,
                                options_table_entry(parent),
                                (*options_table_entry(parent)).name,
                                value,
                                args_has(args, 'a' as u_char),
                                &raw mut cause,
                            );
                            if error != 0 as ::core::ffi::c_int {
                                cmdq_error_fmt(item, |message| message.c_str(cause));
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        } else if value.is_null() {
                            cmdq_error_fmt(item, |message| message.bytes(b"empty value"));
                            break '_fail;
                        } else {
                            if o.is_null() {
                                o = options_empty(oo, options_table_entry(parent));
                            }
                            if array_key.is_null() {
                                if append == 0 {
                                    options_array_clear(o);
                                }
                                if options_array_assign(o, value, &raw mut cause)
                                    != 0 as ::core::ffi::c_int
                                {
                                    cmdq_error_fmt(item, |message| message.c_str(cause));
                                    free(cause as *mut ::core::ffi::c_void);
                                    break '_fail;
                                }
                            } else if options_array_set(o, array_key, value, append, &raw mut cause)
                                != 0 as ::core::ffi::c_int
                            {
                                cmdq_error_fmt(item, |message| message.c_str(cause));
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        }
                        options_push_changes(name);
                    }
                }
            }
        }
        free(argument as *mut ::core::ffi::c_void);
        free(expanded as *mut ::core::ffi::c_void);
        free(name as *mut ::core::ffi::c_void);
        free(array_key as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    free(argument as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    free(array_key as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
