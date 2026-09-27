use crate::app::core::CoreHandle;
use crate::platform::libc_bindings::free;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::events::monitor::monitor_type;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_add_time, format_create_from_target, format_expand, format_free,
    format_single_from_target,
};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_c_str};
use crate::config::options::{
    OptionArrayItem, OptionEntry, OptionMatchError, OptionStore, options_array_first, options_array_item_key,
    options_array_next, options_copied_string, options_first, options_get, options_get_fire_count,
    options_get_fire_time, options_get_monitor_data, options_get_only, options_is_array, options_is_string,
    options_match_name, options_name, options_next, options_scope_from_flags, options_scope_from_name,
    options_table_entry, options_to_string,
};
use crate::config::options_table::{OPTIONS_TABLE, OptionDef, OptionFlags, OptionScope};
use crate::events::hooks::{
    hooks_is_event, hooks_monitor_get, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};

use crate::platform::xmalloc::{xasprintf, xstrdup};
use std::ffi::{CStr, CString};
pub const SHOW_OPTIONS_TEMPLATE: [::core::ffi::c_char; 202] = unsafe {
    mem::transmute::<
        [u8; 202],
        [::core::ffi::c_char; 202],
    >(
        *b"#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}\0",
    )
};
pub const SHOW_HOOKS_MONITOR_TEMPLATE: [::core::ffi::c_char; 61] = unsafe {
    mem::transmute::<[u8; 61], [::core::ffi::c_char; 61]>(
        *b"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}\0",
    )
};
pub static cmd_show_options_entry: cmd_entry = cmd_entry {
    name: c"show-options",
    alias: Some(c"show"),
    args: args_parse {
        template: c"AgF:Hpqst:vw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-AgHpqsvw] [-F format] [-t target-pane] [option]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_window_options_entry: cmd_entry = cmd_entry {
    name: c"show-window-options",
    alias: Some(c"showw"),
    args: args_parse {
        template: c"F:gvt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-gv] [-F format] [-t target-window] [option]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_hooks_entry: cmd_entry = cmd_entry {
    name: c"show-hooks",
    alias: None,
    args: args_parse {
        template: c"BF:gpt:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Bgpw] [-F format] [-t target-pane] [hook]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
unsafe fn cmd_show_options_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(self_0);
    let target = cmdq_get_target(item);
    let mut argument: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut window: i32 = 0;
    let mut parent: i32 = 0;
    let mut print_parent: i32 = 0;
    let mut o: *mut OptionEntry = ptr::null_mut();
    window = (cmd_get_entry(self_0) == &raw const cmd_show_window_options_entry) as i32;
    if args_count(args) == 0 as u32 {
        let (scope, oo) = match options_scope_from_flags(args, window != 0, target) {
            Ok(found) => found,
            Err(error) => {
                if args_has(args, 'q' as u8) != 0 {
                    return Ok(CmdFlow::Normal);
                }
                cmdq_error_fmt(item, |message| {
                    message.bytes(
                        error
                            .message()
                            .to_bytes(),
                    )
                });
                return Err(CmdError);
            }
        };
        if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry && args_has(args, 'B' as u8) != 0 {
            o = options_first(oo);
            while !o.is_null() {
                cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                o = options_next(o);
            }
            return Ok(CmdFlow::Normal);
        }
        return cmd_show_options_all(io.core_handle(), self_0, item, scope, oo);
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u32));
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
    let array_key = array_key
        .as_deref()
        .map_or(ptr::null(), CStr::as_ptr);
    '_fail: {
        match options_scope_from_name(args, window != 0, name, target) {
            Err(error) => {
                if args_has(args, 'q' as u8) == 0 {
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
            Ok((_, oo)) => {
                o = options_get_only(oo, name);
                if args_has(args, 'A' as u8) != 0 && o.is_null() {
                    o = options_get(oo, name);
                    parent = 1 as i32;
                } else {
                    parent = 0 as i32;
                }
                if !o.is_null() {
                    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry && args_has(args, 'B' as u8) != 0
                    {
                        cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                    } else {
                        print_parent = parent;
                        if array_key.is_null() && options_is_array(o) != 0 && options_array_first(o).is_null() {
                            print_parent = 0 as i32;
                        }
                        cmd_show_options_print(io.core_handle(), self_0, item, o, array_key, print_parent);
                    }
                } else if *name as i32 == '@' as i32 {
                    if args_has(args, 'q' as u8) == 0 {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"invalid option: ");
                            message.c_str(argument);
                        });
                        break '_fail;
                    }
                }
            }
        }
        free(argument as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    }
    free(argument as *mut ::core::ffi::c_void);
    Err(CmdError)
}
unsafe extern "C" fn cmd_show_options_print(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut OptionEntry,
    mut array_key: *const ::core::ffi::c_char,
    mut parent: i32,
) {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut a: *mut OptionArrayItem = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut template: *const ::core::ffi::c_char = args_get(args, b'F');
    let value: CString;
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut fire_count: u32 = 0;
    let mut fire_time: i64 = 0;
    let mut is_hook: i32 = 0 as i32;
    let mut is_user: i32 = 0 as i32;
    let mut has_value: i32 = 1 as i32;
    let mut oe: *const OptionDef = options_table_entry(o);
    if !array_key.is_null() {
        value = options_to_string(o, array_key, 0 as i32);
    } else if options_is_array(o) != 0 {
        a = options_array_first(o);
        if !a.is_null() {
            while !a.is_null() {
                array_key = options_array_item_key(a);
                cmd_show_options_print(core, self_0, item, o, array_key, parent);
                a = options_array_next(a);
            }
            return;
        }
        if template.is_null() && args_has(args, 'v' as u8) != 0 {
            return;
        }
        // An array with no elements prints the same empty value as any other
        // option, so it joins the same owned representation here.
        value = options_copied_string(b"\0".as_ptr() as *const ::core::ffi::c_char);
        has_value = 0 as i32;
    } else {
        value = options_to_string(o, ptr::null(), 0 as i32);
    }
    if template.is_null() {
        template = SHOW_OPTIONS_TEMPLATE.as_ptr();
    }
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)
    {
        is_hook = 1 as i32;
    } else if oe.is_null() {
        is_user = 1 as i32;
    }
    ft = format_create_from_target(core, item);
    format_add(ft, c"option_name".as_ptr(), |message| message.c_str(name));
    format_add(ft, c"option_value".as_ptr(), |message| message.bytes(value.as_bytes()));
    for (field, field_value) in [
        (c"option_value_only", args_has(args, b'v')),
        (c"option_is_parent", parent),
        (c"option_is_array", options_is_array(o)),
        (c"option_is_string", options_is_string(o)),
        (c"option_is_hook", is_hook),
        (c"option_is_user", is_user),
        (c"option_has_value", has_value),
    ] {
        format_add(ft, field.as_ptr(), |message| write!(message, "{field_value}"));
    }
    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry {
        fire_count = options_get_fire_count(o);
        format_add(ft, c"hook_fire_count".as_ptr(), |message| write!(message, "{fire_count}"));
        fire_time = options_get_fire_time(o);
        if fire_time != 0 {
            format_add_time(ft, b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char, fire_time);
        }
    }
    if !array_key.is_null() {
        format_add(ft, c"option_array_key".as_ptr(), |message| message.c_str(array_key));
        format_add(ft, c"option_has_array_key".as_ptr(), |message| message.bytes(b"1"));
    } else {
        format_add(ft, c"option_array_key".as_ptr(), |message| {
            message.c_str(b"\0".as_ptr() as *const ::core::ffi::c_char)
        });
        format_add(ft, c"option_has_array_key".as_ptr(), |message| message.bytes(b"0"));
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print_c_str(item, line);
    free(line as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_show_hooks_print_monitor(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut OptionEntry,
) {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut template: *const ::core::ffi::c_char = args_get(args, b'F');
    let mut format: *const ::core::ffi::c_char = ptr::null();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut target: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut fire_count: u32 = 0;
    let mut fire_time: i64 = 0;
    let mut id: i32 = 0;
    value = hooks_monitor_to_string(o);
    if value.is_null() {
        return;
    }
    if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
        free(value as *mut ::core::ffi::c_void);
        return;
    }
    if template.is_null() {
        template = SHOW_HOOKS_MONITOR_TEMPLATE.as_ptr();
    }
    match r#type {
        monitor_type::MONITOR_SESSION => {
            target = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        monitor_type::MONITOR_PANE => {
            xasprintf(&raw mut target, b"%%%d\0".as_ptr() as *const ::core::ffi::c_char, id);
        }
        monitor_type::MONITOR_ALL_PANES => {
            target = xstrdup(b"%*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        monitor_type::MONITOR_WINDOW => {
            xasprintf(&raw mut target, b"@%d\0".as_ptr() as *const ::core::ffi::c_char, id);
        }
        monitor_type::MONITOR_ALL_WINDOWS => {
            target = xstrdup(b"@*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        _ => {}
    }
    ft = format_create_from_target(core, item);
    format_add(ft, c"option_name".as_ptr(), |message| message.c_str(options_name(o)));
    format_add(ft, c"option_value".as_ptr(), |message| message.c_str(value));
    for (field, field_value) in [
        (c"option_value_only", 0),
        (c"option_is_parent", 0),
        (c"option_is_array", 0),
        (c"option_is_string", 1),
        (c"option_is_hook", 1),
        (c"option_is_user", 1),
        (c"option_has_value", 1),
    ] {
        format_add(ft, field.as_ptr(), |message| write!(message, "{field_value}"));
    }
    format_add(ft, c"option_array_key".as_ptr(), |message| {
        message.c_str(b"\0".as_ptr() as *const ::core::ffi::c_char)
    });
    format_add(ft, c"option_has_array_key".as_ptr(), |message| message.bytes(b"0"));
    format_add(ft, c"hook_monitor_target".as_ptr(), |message| message.c_str(target));
    format_add(ft, c"hook_monitor_format".as_ptr(), |message| message.c_str(format));
    fire_count = hooks_monitor_get_fire_count(o);
    format_add(ft, c"hook_fire_count".as_ptr(), |message| write!(message, "{fire_count}"));
    fire_time = hooks_monitor_get_fire_time(o);
    if fire_time != 0 {
        format_add_time(ft, b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char, fire_time);
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print_c_str(item, line);
    free(line as *mut ::core::ffi::c_void);
    free(target as *mut ::core::ffi::c_void);
    free(value as *mut ::core::ffi::c_void);
}
unsafe fn cmd_show_options_all(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    scope: OptionScope,
    mut oo: *mut OptionStore,
) -> CmdResult {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut parent: i32 = 0;
    let mut is_user_hook: i32 = 0;
    o = options_first(oo);
    while !o.is_null() {
        if options_table_entry(o).is_null() {
            name = options_name(o);
            is_user_hook = 0 as i32;
            if *name as i32 == '@' as i32 {
                if hooks_is_event(name) != 0 || !options_get_monitor_data(o).is_null() {
                    is_user_hook = 1 as i32;
                }
            }
            if cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry {
                if is_user_hook == 0 || args_has(args, 'H' as u8) != 0 {
                    cmd_show_options_print(core, self_0, item, o, ptr::null(), 0 as i32);
                }
            } else if is_user_hook != 0 {
                cmd_show_options_print(core, self_0, item, o, ptr::null(), 0 as i32);
            }
        }
        o = options_next(o);
    }
    for oe in OPTIONS_TABLE {
        if !(*oe)
            .scope
            .contains(scope)
        {
            continue;
        }
        let showing_hooks = cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry;
        let is_hook = (*oe)
            .flags
            .contains(OptionFlags::HOOK);
        if (showing_hooks && !is_hook) || (!showing_hooks && args_has(args, b'H') == 0 && is_hook) {
            continue;
        }
        o = options_get_only(
            oo,
            (*oe)
                .name
                .as_ptr(),
        );
        parent = 0;
        if o.is_null() {
            if args_has(args, b'A') == 0 {
                continue;
            }
            o = options_get(
                oo,
                (*oe)
                    .name
                    .as_ptr(),
            );
            if o.is_null() {
                continue;
            }
            parent = 1;
        }
        cmd_show_options_print(core, self_0, item, o, ptr::null(), parent);
    }
    Ok(CmdFlow::Normal)
}
