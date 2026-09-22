pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_defer_completion;
use crate::environment::{environ, environ_create, environ_free, environ_put};
use crate::mux::spawn::{
    RespawnTarget, commit_respawn_request_now, prepare_respawn_request, spawn_context,
};
use crate::mux::window::{window_pane_request_respawn, window_pane_respawn_needs_close};
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_first_value, args_get, args_has, args_next_value, args_to_vector, args_value,
};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_free_argv, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::mux::session::session;
pub use crate::mux::window::{layout_cell, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_char;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_KILL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_RESPAWN: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const SPAWN_EMPTY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_respawn_pane_entry: cmd_entry = cmd_entry {
    name: b"respawn-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"respawnp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"c:e:Ekt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Ek] [-c start-directory] [-e environment] [-t target-pane] [shell-command [argument ...]]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_respawn_pane_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
unsafe extern "C" fn cmd_respawn_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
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
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    sc.item = item;
    sc.s = s;
    sc.wl = wl;
    sc.wp0 = wp;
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
    sc.idx = -1 as ::core::ffi::c_int;
    sc.cwd = args_get(args, 'c' as u_char);
    sc.flags = SPAWN_RESPAWN;
    if args_has(args, 'E' as u_char) != 0 {
        sc.flags |= SPAWN_EMPTY;
    }
    if args_has(args, 'k' as u_char) != 0 {
        sc.flags |= SPAWN_KILL;
    }
    let request = match prepare_respawn_request(
        item,
        sc.s,
        sc.wl,
        sc.wp0,
        sc.argc,
        sc.argv,
        sc.environ,
        sc.cwd,
        sc.flags,
        RespawnTarget::Pane,
    ) {
        Ok(request) => request,
        Err(error) => {
            cause = error;
            cmdq_error_fmt(item, |message| {
                message.bytes(b"respawn pane failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            if !sc.argv.is_null() {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    sc.argc = 0;
    sc.argv = ::core::ptr::null_mut();
    sc.environ = ::core::ptr::null_mut();
    if !window_pane_respawn_needs_close(wp) {
        return commit_respawn_request_now(request);
    }
    if !cmdq_defer_completion(item) {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"respawn pane failed: command completion unavailable")
        });
        drop(request);
        if !sc.argv.is_null() {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let _ = window_pane_request_respawn(wp, request);
    cmd_retval::CMD_RETURN_WAIT
}
