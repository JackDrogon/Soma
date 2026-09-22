use crate::app::core::CoreHandle;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::events::monitor::monitor_type;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_add_tv, format_create_from_target, format_expand, format_free,
    format_single_from_target,
};

pub use crate::config::options::options_entry;

pub use crate::config::options::options_array_item;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_c_str};
use crate::config::options::{
    options_array_first, options_array_item_key, options_array_next, options_first, options_get,
    options_get_fire_count, options_get_fire_time, options_get_monitor_data, options_get_only,
    options_is_array, options_is_string, options_match, options_name, options_next,
    options_scope_from_flags, options_scope_from_name, options_table_entry, options_to_string,
};
use crate::config::options_table::options_table;
use crate::events::hooks::{
    hooks_is_event, hooks_monitor_get, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};
pub use crate::platform::libc_bindings::{__time_t, time_t, timeval, u_char, u_int};
use crate::platform::xmalloc::{xasprintf, xstrdup};
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_HOOK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SHOW_OPTIONS_TEMPLATE: [::core::ffi::c_char; 202] = unsafe {
    ::core::mem::transmute::<
        [u8; 202],
        [::core::ffi::c_char; 202],
    >(
        *b"#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}\0",
    )
};
pub const SHOW_HOOKS_MONITOR_TEMPLATE: [::core::ffi::c_char; 61] = unsafe {
    ::core::mem::transmute::<[u8; 61], [::core::ffi::c_char; 61]>(
        *b"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_show_options_entry: cmd_entry = cmd_entry {
    name: b"show-options\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"show\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"AgF:Hpqst:vw\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-AgHpqsvw] [-F format] [-t target-pane] [option]\0".as_ptr()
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
        cmd_show_options_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_show_window_options_entry: cmd_entry = cmd_entry {
    name: b"show-window-options\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"F:gvt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-gv] [-F format] [-t target-window] [option]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
        cmd_show_options_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_show_hooks_entry: cmd_entry = cmd_entry {
    name: b"show-hooks\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"BF:gpt:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Bgpw] [-F format] [-t target-pane] [hook]\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_show_options_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_show_options_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut array_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut window: ::core::ffi::c_int = 0;
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut parent: ::core::ffi::c_int = 0;
    let mut print_parent: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    window =
        (cmd_get_entry(self_0) == &raw const cmd_show_window_options_entry) as ::core::ffi::c_int;
    if args_count(args) == 0 as u_int {
        scope = options_scope_from_flags(args, window, target, &raw mut oo, &raw mut cause);
        if scope == OPTIONS_TABLE_NONE {
            if args_has(args, 'q' as u_char) != 0 {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
            && args_has(args, 'B' as u_char) != 0
        {
            o = options_first(oo);
            while !o.is_null() {
                cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                o = options_next(o);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        return cmd_show_options_all(io.core_handle(), self_0, item, scope, oo);
    }
    argument = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    name = options_match(argument, &raw mut array_key, &raw mut ambiguous);
    '_fail: {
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
            scope =
                options_scope_from_name(args, window, name, target, &raw mut oo, &raw mut cause);
            if scope == OPTIONS_TABLE_NONE {
                if args_has(args, 'q' as u_char) == 0 {
                    cmdq_error_fmt(item, |message| message.c_str(cause));
                    free(cause as *mut ::core::ffi::c_void);
                    break '_fail;
                }
            } else {
                o = options_get_only(oo, name);
                if args_has(args, 'A' as u_char) != 0 && o.is_null() {
                    o = options_get(oo, name);
                    parent = 1 as ::core::ffi::c_int;
                } else {
                    parent = 0 as ::core::ffi::c_int;
                }
                if !o.is_null() {
                    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
                        && args_has(args, 'B' as u_char) != 0
                    {
                        cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                    } else {
                        print_parent = parent;
                        if array_key.is_null()
                            && options_is_array(o) != 0
                            && options_array_first(o).is_null()
                        {
                            print_parent = 0 as ::core::ffi::c_int;
                        }
                        cmd_show_options_print(
                            io.core_handle(),
                            self_0,
                            item,
                            o,
                            array_key,
                            print_parent,
                        );
                    }
                } else if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
                    if args_has(args, 'q' as u_char) == 0 {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"invalid option: ");
                            message.c_str(argument);
                        });
                        break '_fail;
                    }
                }
            }
        }
        free(name as *mut ::core::ffi::c_void);
        free(array_key as *mut ::core::ffi::c_void);
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    free(name as *mut ::core::ffi::c_void);
    free(array_key as *mut ::core::ffi::c_void);
    free(argument as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_show_options_print(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut options_entry,
    mut array_key: *const ::core::ffi::c_char,
    mut parent: ::core::ffi::c_int,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut template: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tv: timeval = timeval {
        tv_sec: 0 as __time_t,
        tv_usec: 0,
    };
    let mut fire_count: u_int = 0;
    let mut fire_time: time_t = 0;
    let mut is_hook: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_user: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut has_value: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    let mut oe: *const options_table_entry = options_table_entry(o);
    if !array_key.is_null() {
        value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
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
        if template.is_null() && args_has(args, 'v' as u_char) != 0 {
            return;
        }
        value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        has_value = 0 as ::core::ffi::c_int;
    } else {
        value = options_to_string(
            o,
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
        );
    }
    if template.is_null() {
        template = SHOW_OPTIONS_TEMPLATE.as_ptr();
    }
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
        is_hook = 1 as ::core::ffi::c_int;
    } else if oe.is_null() {
        is_user = 1 as ::core::ffi::c_int;
    }
    ft = format_create_from_target(core, item);
    format_add(
        ft,
        b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    format_add(
        ft,
        b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
    format_add(
        ft,
        b"option_value_only\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        args_has(args, 'v' as u_char),
    );
    format_add(
        ft,
        b"option_is_parent\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        parent,
    );
    format_add(
        ft,
        b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        options_is_array(o),
    );
    format_add(
        ft,
        b"option_is_string\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        options_is_string(o),
    );
    format_add(
        ft,
        b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        is_hook,
    );
    format_add(
        ft,
        b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        is_user,
    );
    format_add(
        ft,
        b"option_has_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        has_value,
    );
    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry {
        fire_count = options_get_fire_count(o);
        format_add(
            ft,
            b"hook_fire_count\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            fire_count,
        );
        fire_time = options_get_fire_time(o);
        if fire_time != 0 as time_t {
            tv.tv_sec = fire_time as __time_t;
            format_add_tv(
                ft,
                b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tv,
            );
        }
    }
    if !array_key.is_null() {
        format_add(
            ft,
            b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            array_key,
        );
        format_add(
            ft,
            b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"1\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        format_add(
            ft,
            b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
        format_add(
            ft,
            b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"0\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print_c_str(item, line);
    free(line as *mut ::core::ffi::c_void);
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_show_hooks_print_monitor(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut options_entry,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut template: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    let mut format: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut target: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tv: timeval = timeval {
        tv_sec: 0 as __time_t,
        tv_usec: 0,
    };
    let mut fire_count: u_int = 0;
    let mut fire_time: time_t = 0;
    let mut id: ::core::ffi::c_int = 0;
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
            xasprintf(
                &raw mut target,
                b"%%%d\0".as_ptr() as *const ::core::ffi::c_char,
                id,
            );
        }
        monitor_type::MONITOR_ALL_PANES => {
            target = xstrdup(b"%*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        monitor_type::MONITOR_WINDOW => {
            xasprintf(
                &raw mut target,
                b"@%d\0".as_ptr() as *const ::core::ffi::c_char,
                id,
            );
        }
        monitor_type::MONITOR_ALL_WINDOWS => {
            target = xstrdup(b"@*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        _ => {}
    }
    ft = format_create_from_target(core, item);
    format_add(
        ft,
        b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        options_name(o),
    );
    format_add(
        ft,
        b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
    format_add(
        ft,
        b"option_value_only\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_parent\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_string\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_has_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"\0".as_ptr() as *const ::core::ffi::c_char,
    );
    format_add(
        ft,
        b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
        b"0\0".as_ptr() as *const ::core::ffi::c_char,
    );
    format_add(
        ft,
        b"hook_monitor_target\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        target,
    );
    format_add(
        ft,
        b"hook_monitor_format\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        format,
    );
    fire_count = hooks_monitor_get_fire_count(o);
    format_add(
        ft,
        b"hook_fire_count\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        fire_count,
    );
    fire_time = hooks_monitor_get_fire_time(o);
    if fire_time != 0 as time_t {
        tv.tv_sec = fire_time as __time_t;
        format_add_tv(
            ft,
            b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tv,
        );
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print_c_str(item, line);
    free(line as *mut ::core::ffi::c_void);
    free(target as *mut ::core::ffi::c_void);
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_show_options_all(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut scope: ::core::ffi::c_int,
    mut oo: *mut options,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut parent: ::core::ffi::c_int = 0;
    let mut is_user_hook: ::core::ffi::c_int = 0;
    o = options_first(oo);
    while !o.is_null() {
        if options_table_entry(o).is_null() {
            name = options_name(o);
            is_user_hook = 0 as ::core::ffi::c_int;
            if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
                if hooks_is_event(name) != 0 || !options_get_monitor_data(o).is_null() {
                    is_user_hook = 1 as ::core::ffi::c_int;
                }
            }
            if cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry {
                if is_user_hook == 0 || args_has(args, 'H' as u_char) != 0 {
                    cmd_show_options_print(
                        core,
                        self_0,
                        item,
                        o,
                        ::core::ptr::null::<::core::ffi::c_char>(),
                        0 as ::core::ffi::c_int,
                    );
                }
            } else if is_user_hook != 0 {
                cmd_show_options_print(
                    core,
                    self_0,
                    item,
                    o,
                    ::core::ptr::null::<::core::ffi::c_char>(),
                    0 as ::core::ffi::c_int,
                );
            }
        }
        o = options_next(o);
    }
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        's_96: {
            if !(*oe).scope & scope == 0 {
                if !(cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry
                    && args_has(args, 'H' as u_char) == 0
                    && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0
                    || cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
                        && !(*oe).flags & OPTIONS_TABLE_IS_HOOK != 0)
                {
                    o = options_get_only(oo, (*oe).name);
                    if o.is_null() {
                        if args_has(args, 'A' as u_char) == 0 {
                            break 's_96;
                        } else {
                            o = options_get(oo, (*oe).name);
                            if o.is_null() {
                                break 's_96;
                            } else {
                                parent = 1 as ::core::ffi::c_int;
                            }
                        }
                    } else {
                        parent = 0 as ::core::ffi::c_int;
                    }
                    cmd_show_options_print(
                        core,
                        self_0,
                        item,
                        o,
                        ::core::ptr::null::<::core::ffi::c_char>(),
                        parent,
                    );
                }
            }
        }
        oe = oe.offset(1);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
