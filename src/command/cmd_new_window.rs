pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::environment::{environ, environ_create, environ_free, environ_put};
use crate::platform::libc_bindings::{free, strcmp};

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
use crate::format::format_single;
pub use crate::mux::session::session;
pub use crate::mux::window::{layout_cell, window, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::app::server_fn::{
    server_redraw_session, server_redraw_session_group, server_status_session_group,
};
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::args_value;
use crate::command::arguments::{
    args_count, args_first_value, args_get, args_has, args_next_value, args_string, args_to_vector,
};
use crate::command::cmd::{cmd_free_argv, cmd_get_args};
use crate::command::cmd_find::cmd_find_from_winlink;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_target, cmdq_insert_hook, cmdq_print_c_str,
};
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::session_set_current;
use crate::mux::spawn::spawn_context;
use crate::mux::spawn::spawn_window;
use crate::mux::window::{
    winlink_find_by_index, winlink_shuffle_up, winlinks_RB_MINMAX, winlinks_RB_NEXT,
};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMD_FIND_WINDOW_INDEX: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const SPAWN_KILL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_DETACHED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SPAWN_EMPTY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const NEW_WINDOW_TEMPLATE: [::core::ffi::c_char; 46] = unsafe {
    ::core::mem::transmute::<[u8; 46], [::core::ffi::c_char; 46]>(
        *b"#{session_name}:#{window_index}.#{pane_index}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_new_window_entry: cmd_entry = cmd_entry {
    name: b"new-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"neww\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"abc:de:EF:kn:PSt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: CMD_FIND_WINDOW_INDEX,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_new_window_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
unsafe extern "C" fn cmd_new_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_client(item);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut sc: spawn_context = spawn_context {
        item: ::core::ptr::null_mut::<cmdq_item>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        tc: ::core::ptr::null_mut::<client>(),
        wp0: ::core::ptr::null_mut::<window_pane>(),
        lc: ::core::ptr::null_mut::<layout_cell>(),
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        argc: 0,
        environ: ::core::ptr::null_mut::<environ>(),
        idx: 0,
        cwd: ::core::ptr::null::<::core::ffi::c_char>(),
        flags: 0,
    };
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut new_wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut idx: ::core::ffi::c_int = (*target).idx;
    let mut before: ::core::ffi::c_int = 0;
    let mut count: ::core::ffi::c_int = args_count(args) as ::core::ffi::c_int;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut wname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if args_has(args, 'E' as u_char) != 0
        && count != 0 as ::core::ffi::c_int
        && (count != 1 as ::core::ffi::c_int
            || *args_string(args, 0 as u_int) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int)
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"command cannot be given for empty pane")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    name = args_get(args, 'n' as u_char);
    if !name.is_null() {
        expanded = format_single(
            io.core_handle(),
            item,
            name,
            c,
            s,
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        if check_name(expanded) == 0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid window name: ");
                message.c_str(expanded);
            });
            free(expanded as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        wname = clean_name(expanded, 0 as ::core::ffi::c_int);
        free(expanded as *mut ::core::ffi::c_void);
    }
    if args_has(args, 'S' as u_char) != 0 {
        if idx != -1 as ::core::ffi::c_int {
            new_wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        } else if !wname.is_null() {
            expanded = format_single(
                io.core_handle(),
                item,
                wname,
                c,
                s,
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
            wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
            while !wl.is_null() {
                if strcmp((*(*wl).window).name, expanded) == 0 as ::core::ffi::c_int {
                    if new_wl.is_null() {
                        new_wl = wl;
                    } else {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"multiple windows named ");
                            message.c_str(wname);
                        });
                        free(wname as *mut ::core::ffi::c_void);
                        free(expanded as *mut ::core::ffi::c_void);
                        return cmd_retval::CMD_RETURN_ERROR;
                    }
                }
                wl = winlinks_RB_NEXT(wl);
            }
            free(expanded as *mut ::core::ffi::c_void);
        }
    }
    if !new_wl.is_null() {
        free(wname as *mut ::core::ffi::c_void);
        if args_has(args, 'd' as u_char) != 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if session_set_current(s, new_wl) == 0 as ::core::ffi::c_int {
            server_redraw_session(s);
        }
        if !c.is_null() && !(*c).session.is_null() {
            (*(*(*s).curw).window).latest = c as *mut ::core::ffi::c_void;
        }
        recalculate_sizes();
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    before = args_has(args, 'b' as u_char);
    if args_has(args, 'a' as u_char) != 0 || before != 0 {
        idx = winlink_shuffle_up(s, wl, before);
        if idx == -1 as ::core::ffi::c_int {
            idx = (*target).idx;
        }
    }
    sc.item = item;
    sc.s = s;
    sc.tc = tc;
    sc.name = wname;
    args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
    sc.environ = environ_create();
    av = args_first_value(args, 'e' as u_char);
    while !av.is_null() {
        environ_put(
            sc.environ,
            (*av).c2rust_unnamed.string,
            0 as ::core::ffi::c_int,
        );
        av = args_next_value(av);
    }
    sc.idx = idx;
    sc.cwd = args_get(args, 'c' as u_char);
    sc.flags = 0 as ::core::ffi::c_int;
    if args_has(args, 'E' as u_char) != 0
        || count == 1 as ::core::ffi::c_int
            && *args_string(args, 0 as u_int) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        sc.flags |= SPAWN_EMPTY;
    }
    if args_has(args, 'd' as u_char) != 0 {
        sc.flags |= SPAWN_DETACHED;
    }
    if args_has(args, 'k' as u_char) != 0 {
        sc.flags |= SPAWN_KILL;
    }
    new_wl = spawn_window(&raw mut sc, &raw mut cause);
    if new_wl.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"create window failed: ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        if !sc.argv.is_null() {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        free(wname as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    } else {
        if args_has(args, 'd' as u_char) == 0 || new_wl == (*s).curw {
            cmd_find_from_winlink(current, new_wl, 0 as ::core::ffi::c_int);
            server_redraw_session_group(s);
        } else {
            server_status_session_group(s);
        }
        if args_has(args, 'P' as u_char) != 0 {
            template = args_get(args, 'F' as u_char);
            if template.is_null() {
                template = NEW_WINDOW_TEMPLATE.as_ptr();
            }
            cp = format_single(
                io.core_handle(),
                item,
                template,
                tc,
                s,
                new_wl,
                (*(*new_wl).window).active,
            );
            cmdq_print_c_str(item, cp);
            free(cp as *mut ::core::ffi::c_void);
        }
        cmd_find_from_winlink(&raw mut fs, new_wl, 0 as ::core::ffi::c_int);
        cmdq_insert_hook(
            s,
            item,
            &raw mut fs,
            b"after-new-window\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if !sc.argv.is_null() {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        free(wname as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    };
}
