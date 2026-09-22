use crate::app::core::CoreHandle;
use crate::app::driver::IoContext;
use crate::app::log::fatalx;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::cmd_find::cmd_find_from_nothing;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{free, strtod, toupper};
use crate::platform::xmalloc::{xasprintf, xsnprintf, xstrdup};

use std::time::Duration;

use tokio::time::Instant;

pub use crate::command::arguments::args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::arguments::{
    args_count, args_get, args_has, args_make_commands, args_make_commands_free, args_string,
};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_list, cmd_list_free};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_get_command, cmdq_get_state,
    cmdq_get_target, cmdq_get_target_client, cmdq_insert_after, cmdq_print_c_str,
};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create_from_target, format_expand, format_free};
use crate::mux::PaneId;
use crate::mux::model::RunShellKey;
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_remove_ref};
pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{window_pane_find_by_id, window_pane_set_mode};
use crate::ui::status::status_message_set;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

pub use crate::environment::environ;

pub use crate::command::cmd_queue::cmdq_state;

pub use crate::process::job::job;
use crate::process::job::{job_get_data, job_get_status, job_run, job_take_output};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};

pub use crate::command::arguments::args_command_state;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{__suseconds_t, time_t, u_char, u_int};

#[repr(C)]
pub struct cmd_run_shell_data {
    pub(crate) core: CoreHandle,
    pub(crate) key: Option<RunShellKey>,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub client: *mut client,
    pub cmd: *mut ::core::ffi::c_char,
    pub state: *mut args_command_state,
    pub cwd: *mut ::core::ffi::c_char,
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wp_id: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
}
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const JOB_SHOWSTDERR: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_run_shell_entry: cmd_entry = cmd_entry {
    name: b"run-shell\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"run\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"bd:Ct:Es:c:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: Some(
            cmd_run_shell_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage:
        b"[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]\0"
            .as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_run_shell_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_run_shell_args_parse(
    mut args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if args_has(args, 'C' as u_char) != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe extern "C" fn cmd_run_shell_print(mut job: *mut job, mut msg: *const ::core::ffi::c_char) {
    let mut cdata: *mut cmd_run_shell_data = job_get_data(job) as *mut cmd_run_shell_data;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if (*cdata).wp_id != -1 as ::core::ffi::c_int {
        wp = window_pane_find_by_id(PaneId::new((*cdata).wp_id as u_int));
    }
    if wp.is_null() {
        if !(*cdata).item.is_null() {
            cmdq_print_c_str((*cdata).item, msg);
            return;
        }
        if !(*cdata).client.is_null() && !(*(*cdata).client).session.is_null() {
            wp = (*(*(*(*(*cdata).client).session).curw).window).active;
        }
        if wp.is_null()
            && cmd_find_from_nothing(&raw mut fs, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            wp = fs.wp;
        }
        if wp.is_null() {
            return;
        }
    }
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).mode != &raw const window_view_mode {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_view_mode,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<args>(),
        );
    }
    window_copy_add(wp, 1 as ::core::ffi::c_int, |line| line.c_str(msg));
}
unsafe extern "C" fn cmd_run_shell_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wp: *mut window_pane = (*target).wp;
    let mut delay: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut d: ::core::ffi::c_double = 0.;
    let mut end: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: [::core::ffi::c_char; 16] = [0; 16];
    let mut i: u_int = 0;
    let mut wait: ::core::ffi::c_int = (args_has(args, 'b' as u_char) == 0) as ::core::ffi::c_int;
    delay = args_get(args, 'd' as u_char);
    if !delay.is_null() {
        d = strtod(delay, &raw mut end);
        if *end as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid delay time: ");
                message.c_str(delay);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args_count(args) == 0 as u_int {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let core = io.core_handle();
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"run-shell deadline order exhausted\0".as_ptr().cast()));
    let mut owner = Box::new(cmd_run_shell_data {
        core,
        key: None,
        deadline_order,
        client: ::core::ptr::null_mut(),
        cmd: ::core::ptr::null_mut(),
        state: ::core::ptr::null_mut(),
        cwd: ::core::ptr::null_mut(),
        item: ::core::ptr::null_mut(),
        s: ::core::ptr::null_mut(),
        wp_id: 0,
        flags: 0,
    });
    let cdata = owner.as_mut() as *mut cmd_run_shell_data;
    if args_has(args, 'C' as u_char) == 0 {
        cmd = args_string(args, 0 as u_int);
        if !cmd.is_null() {
            ft = format_create_from_target(core, item);
            i = 1 as u_int;
            while i < args_count(args) {
                xsnprintf(
                    &raw mut key as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    i,
                );
                format_add(
                    ft,
                    &raw mut key as *mut ::core::ffi::c_char,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    args_string(args, i),
                );
                i = i.wrapping_add(1);
            }
            (*cdata).cmd = format_expand(ft, cmd);
            format_free(ft);
        }
    } else {
        (*cdata).state = args_make_commands_prepare(
            core,
            self_0,
            item,
            0 as u_int,
            ::core::ptr::null::<::core::ffi::c_char>(),
            wait,
            1 as ::core::ffi::c_int,
        );
    }
    if args_has(args, 't' as u_char) != 0 && !wp.is_null() {
        (*cdata).wp_id = (*wp).id.get() as ::core::ffi::c_int;
    } else {
        (*cdata).wp_id = -1 as ::core::ffi::c_int;
    }
    if wait != 0 {
        (*cdata).client = c;
        (*cdata).item = item;
    } else {
        (*cdata).client = tc;
        (*cdata).flags |= JOB_NOWAIT;
    }
    if !(*cdata).client.is_null() {
        (*(*cdata).client).references += 1;
    }
    if args_has(args, 'c' as u_char) != 0 {
        (*cdata).cwd = xstrdup(args_get(args, 'c' as u_char));
    } else {
        (*cdata).cwd = xstrdup(server_client_get_cwd(c, s));
    }
    if args_has(args, 'E' as u_char) != 0 {
        (*cdata).flags |= JOB_SHOWSTDERR;
    }
    (*cdata).s = s;
    if !s.is_null() {
        session_add_ref(
            s,
            b"cmd_run_shell_exec\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    let start_delay = if delay.is_null() {
        Duration::ZERO
    } else {
        let seconds = d as time_t;
        let microseconds = ((d - seconds as ::core::ffi::c_double)
            * 1000000 as ::core::ffi::c_uint as ::core::ffi::c_double)
            as __suseconds_t;
        let total_microseconds =
            (i128::from(seconds) * 1_000_000 + i128::from(microseconds)).max(0);
        let total_microseconds = u64::try_from(total_microseconds)
            .unwrap_or_else(|_| fatalx(b"run-shell delay too large\0".as_ptr().cast()));
        Duration::from_micros(total_microseconds)
    };
    let key = core.with_registry(|registry| {
        let key = registry
            .try_insert_run_shell(owner)
            .unwrap_or_else(|_| fatalx(b"run-shell registry full\0".as_ptr().cast()));
        registry
            .run_shell_mut(key)
            .expect("newly registered run-shell disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*cdata).key, Some(key));
    core.try_arm(
        DeadlineOwner::RunShell(key),
        DeadlineKind::RunShell,
        (*cdata).deadline_order,
        Instant::now() + start_delay,
    )
    .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    if wait == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_WAIT;
}

pub(crate) unsafe fn cmd_run_shell_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::RunShell(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::RunShell {
        return;
    }
    let cdata = io.core_handle().with_registry(|registry| {
        registry
            .run_shell_mut(key)
            .map(|owner| owner as *mut cmd_run_shell_data)
    });
    if let Some(cdata) = cdata {
        cmd_run_shell_start(cdata, io);
    }
}

unsafe fn cmd_run_shell_start(
    mut cdata: *mut cmd_run_shell_data,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut c: *mut client = (*cdata).client;
    let mut cmd: *const ::core::ffi::c_char = (*cdata).cmd;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*cdata).state.is_null() {
        if cmd.is_null() {
            if !(*cdata).item.is_null() {
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
            return;
        }
        if job_run(
            io,
            cmd,
            0 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            ::core::ptr::null_mut::<environ>(),
            (*cdata).s,
            (*cdata).cwd,
            None,
            Some(cmd_run_shell_callback),
            Some(cmd_run_shell_free as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()),
            cdata as *mut ::core::ffi::c_void,
            (*cdata).flags,
            -1 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
        )
        .is_null()
        {
            if (*cdata).item.is_null() {
                status_message_set(
                    c,
                    -1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    |message| {
                        message.bytes(b"failed to run command: ");
                        message.c_str(cmd);
                    },
                );
            } else {
                cmdq_error_fmt((*cdata).item, |message| {
                    message.bytes(b"failed to run command: ");
                    message.c_str(cmd);
                });
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
        }
        return;
    }
    cmdlist = args_make_commands(
        (*cdata).state,
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        &raw mut error,
    );
    if cmdlist.is_null() {
        if (*cdata).item.is_null() {
            *error = toupper(*error as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                |message| message.c_str(error),
            );
        } else {
            cmdq_error_fmt((*cdata).item, |message| message.c_str(error));
        }
        free(error as *mut ::core::ffi::c_void);
    } else if item.is_null() {
        new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
        cmdq_append(c, new_item);
        cmd_list_free(cmdlist);
    } else {
        new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
        cmdq_insert_after(item, new_item);
        cmd_list_free(cmdlist);
    }
    if !(*cdata).item.is_null() {
        cmdq_continue((*cdata).item);
    }
    cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
}
unsafe fn cmd_run_shell_callback(mut job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let mut cdata: *mut cmd_run_shell_data = job_get_data(job) as *mut cmd_run_shell_data;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut cmd: *mut ::core::ffi::c_char = (*cdata).cmd;
    let mut msg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut retcode: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    let output = job_take_output(job);
    // Upstream: evbuffer_readline per line, then the unterminated tail only
    // when it is non-empty. Empty output prints nothing.
    let mut lines = output.split(|byte| *byte == b'\n').peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() && lines.peek().is_none() {
            break;
        }
        let mut terminated = Vec::with_capacity(line.len() + 1);
        terminated.extend_from_slice(line);
        terminated.push(0);
        cmd_run_shell_print(job, terminated.as_ptr().cast());
    }
    status = job_get_status(job);
    if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        retcode = (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
        if retcode != 0 as ::core::ffi::c_int {
            xasprintf(
                &raw mut msg,
                b"'%s' returned %d\0".as_ptr() as *const ::core::ffi::c_char,
                cmd,
                retcode,
            );
        }
    } else if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int
        >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        retcode = status & 0x7f as ::core::ffi::c_int;
        xasprintf(
            &raw mut msg,
            b"'%s' terminated by signal %d\0".as_ptr() as *const ::core::ffi::c_char,
            cmd,
            retcode,
        );
        retcode += 128 as ::core::ffi::c_int;
    } else {
        retcode = 0 as ::core::ffi::c_int;
    }
    if !msg.is_null() {
        cmd_run_shell_print(job, msg);
    }
    free(msg as *mut ::core::ffi::c_void);
    if !item.is_null() {
        if !cmdq_get_client(item).is_null() && (*cmdq_get_client(item)).session.is_null() {
            (*cmdq_get_client(item)).retval = retcode;
        }
        cmdq_continue(item);
    }
}
unsafe extern "C" fn cmd_run_shell_free(mut data: *mut ::core::ffi::c_void) {
    let mut cdata: *mut cmd_run_shell_data = data as *mut cmd_run_shell_data;
    let core = (*cdata).core;
    let key = (*cdata).key.expect("registered run-shell has no model key");
    core.remove_deadline_owner(DeadlineOwner::RunShell(key));
    if !(*cdata).s.is_null() {
        session_remove_ref(
            (*cdata).s,
            b"cmd_run_shell_free\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*cdata).client.is_null() {
        server_client_unref((*cdata).client);
    }
    if !(*cdata).state.is_null() {
        args_make_commands_free((*cdata).state);
    }
    free((*cdata).cwd as *mut ::core::ffi::c_void);
    free((*cdata).cmd as *mut ::core::ffi::c_void);
    let owner = core
        .with_registry(|registry| registry.remove_run_shell(key))
        .expect("run-shell registry entry disappeared before final free");
    assert_eq!(
        owner.as_ref() as *const cmd_run_shell_data,
        cdata as *const cmd_run_shell_data
    );
    drop(owner);
}
