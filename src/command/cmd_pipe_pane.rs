use std::ffi::{CStr, CString};

use crate::platform::libc_bindings::{
    __errno_location, _PATH_BSHELL, close, environ as libc_environ, fork, free, memcpy, sigfillset,
    sigprocmask, socketpair, strerror,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::{ChildEnvp, PipePaneSpawnData, PreparedArgv, pipe_pane_child_exec};

use crate::app::log::log_debug;
use crate::app::server_fn::server_destroy_pane;
use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_complete_pending, cmdq_defer_completion, cmdq_error_fmt, cmdq_get_client, cmdq_get_target,
    cmdq_get_target_client,
};
use crate::format::{format_create, format_defaults, format_expand_time, format_free};
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_exited;
pub use crate::mux::window::window_pane_offset;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use std::os::fd::{FromRawFd, OwnedFd};

use crate::app::driver::IoContext;
use crate::app::endpoint::{EndpointHandle, NativeEndpoint};
use crate::mux::model::PaneKey;
use crate::mux::window::{
    window_pane_destroy_ready, window_pane_pipe_endpoint, window_pane_request_pipe_close,
    window_pane_request_pipe_command, window_pane_write,
};
use crate::process::job_driver::{JobDriverEvent, JobTerminalCause};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;

pub use crate::platform::libc_bindings::{
    __socket_type, AF_UNIX, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, pid_t, sigset_t, u_char, u_int,
};
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_pipe_pane_entry: cmd_entry = cmd_entry {
    name: b"pipe-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"pipep\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"IOot:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-IOo] [-t target-pane] [shell-command]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_pipe_pane_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_pipe_pane_exec(
    self_0: *mut cmd,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let args = cmd_get_args(self_0);
    let target = cmdq_get_target(item);
    let tc = cmdq_get_target_client(item);
    let wp = (*target).wp;
    let s = (*target).s;
    let wl = (*target).wl;
    if window_pane_exited(wp) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"target pane has exited"));
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let old_fd = (*wp).pipe_fd;
    let empty_command = args_count(args) == 0 as u_int
        || *args_string(args, 0 as u_int) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int;
    let close_only =
        empty_command || (args_has(args, 'o' as u_char) != 0 && old_fd != -1 as ::core::ffi::c_int);
    if close_only && old_fd == -1 as ::core::ffi::c_int {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let (r#in, out) = if args_has(args, 'I' as u_char) != 0 {
        (true, args_has(args, 'O' as u_char) != 0)
    } else {
        (false, true)
    };
    let command = if close_only {
        None
    } else {
        let ft = format_create(
            io.core_handle(),
            cmdq_get_client(item),
            item,
            FORMAT_NONE,
            0 as ::core::ffi::c_int,
        );
        format_defaults(ft, tc, s, wl, wp);
        let formatted = format_expand_time(ft, args_string(args, 0 as u_int));
        format_free(ft);
        let command = CStr::from_ptr(formatted).to_owned();
        free(formatted.cast());
        Some(command)
    };
    let request = prepare_pipe_pane_request(item, wp, command, out, r#in);

    if old_fd != -1 as ::core::ffi::c_int {
        if !cmdq_defer_completion(item) {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"pipe-pane failed: command completion unavailable")
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let _ = window_pane_request_pipe_command(wp, request);
        return cmd_retval::CMD_RETURN_WAIT;
    }

    commit_pipe_pane_request_now(request, wp, io)
}

pub(crate) struct OwnedPipePaneRequest {
    item: *mut cmdq_item,
    pane: PaneKey,
    command: Option<CString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

unsafe fn prepare_pipe_pane_request(
    item: *mut cmdq_item,
    wp: *mut window_pane,
    command: Option<CString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
) -> OwnedPipePaneRequest {
    OwnedPipePaneRequest {
        item,
        pane: (*wp).key.expect("registered pipe-pane must have a key"),
        command,
        pipe_to_stdin,
        pipe_from_stdout,
    }
}

unsafe fn run_pipe_pane_request(
    request: &OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> cmd_retval {
    if (*wp).key != Some(request.pane) {
        cmdq_error_fmt(request.item, |message| {
            message.bytes(b"pipe-pane failed: target no longer exists")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let Some(command) = request.command.as_ref() else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let mut pipe_fd: [::core::ffi::c_int; 2] = [0; 2];
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PIPE_PANE);
    if socketpair(
        AF_UNIX,
        __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
        PF_UNSPEC,
        &raw mut pipe_fd as *mut ::core::ffi::c_int,
    ) != 0 as ::core::ffi::c_int
    {
        let spawn_error = *__errno_location();
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__parent!(|| (
            crate::runtime::trace::SPAWN_PIPE_PANE,
            -1,
            spawn_error,
        ));
        cmdq_error_fmt(request.item, |message| {
            message.bytes(b"socketpair error: ");
            message.c_str(strerror(spawn_error));
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let mut exec_argv = [
        c"sh".as_ptr().cast_mut(),
        c"-c".as_ptr().cast_mut(),
        command.as_ptr().cast_mut(),
    ];
    let prepared_argv = PreparedArgv::prepare(
        exec_argv.len() as ::core::ffi::c_int,
        exec_argv.as_mut_ptr(),
    )
    .ok();
    let argv_view = prepared_argv
        .as_ref()
        .map(PreparedArgv::child_view)
        .unwrap_or_else(crate::process::ChildArgv::failed);
    let environment_view = ChildEnvp::borrowed(libc_environ);
    let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
    let prepared_path = PreparedExec::prepare_path_for(shell_fallback, environment_view).ok();
    let prepared_exec = prepared_path.as_ref().and_then(|path| {
        PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok()
    });
    let mut set = sigset_t { __val: [0; 16] };
    let mut oldset = sigset_t { __val: [0; 16] };
    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    let spawn_data = PipePaneSpawnData::prepare(
        prepared_exec
            .as_ref()
            .map(ChildExec::borrowed)
            .unwrap_or_else(ChildExec::failed),
        oldset,
        pipe_fd,
        request.pipe_to_stdin,
        request.pipe_from_stdout,
    );
    (*wp).pipe_pid = fork() as pid_t;
    match (*wp).pipe_pid {
        -1 => {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                -1,
                spawn_error,
            ));
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            cmdq_error_fmt(request.item, |message| {
                message.bytes(b"fork error: ");
                message.c_str(strerror(spawn_error));
            });
            close(pipe_fd[0usize]);
            close(pipe_fd[1usize]);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        0 => pipe_pane_child_exec(&spawn_data),
        _ => {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                (*wp).pipe_pid,
                0,
            ));
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            close(pipe_fd[1usize]);
            (*wp).pipe_fd = pipe_fd[0usize];
            let wpo = &raw mut (*wp).pipe_offset;
            memcpy(
                wpo as *mut ::core::ffi::c_void,
                &raw mut (*wp).offset as *const ::core::ffi::c_void,
                ::core::mem::size_of::<window_pane_offset>(),
            );
            // `-O` enables writing pane output to the pipe, `-I` reading the
            // pipe into the pane (upstream EV_WRITE / EV_READ enables).
            (*wp).pipe_endpoint = EndpointHandle::new(NativeEndpoint::create(
                OwnedFd::from_raw_fd((*wp).pipe_fd),
                ModelLink::Pane((*wp).id),
                request.pipe_from_stdout,
                request.pipe_to_stdin,
            ));
            window_pane_pipe_endpoint(wp)
                .expect("new pipe endpoint must be owner-visible")
                .open(io);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    };
}

pub(crate) unsafe fn commit_pipe_pane_request_now(
    request: OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> cmd_retval {
    run_pipe_pane_request(&request, wp, io)
}

pub(crate) unsafe fn commit_pipe_pane_request(
    request: OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = run_pipe_pane_request(&request, wp, io);
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn complete_pipe_pane_request(
    request: OwnedPipePaneRequest,
    retval: cmd_retval,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_pipe_pane_request(
    request: OwnedPipePaneRequest,
    io: &mut IoContext<'_>,
) -> bool {
    cmdq_error_fmt(request.item, |message| {
        message.bytes(b"pipe-pane failed: target no longer exists")
    });
    complete_pipe_pane_request(request, cmd_retval::CMD_RETURN_ERROR, io)
}

pub(crate) unsafe fn fail_pipe_pane_close(
    request: OwnedPipePaneRequest,
    io: &mut IoContext<'_>,
) -> bool {
    cmdq_error_fmt(request.item, |message| {
        message.bytes(b"pipe-pane failed: endpoint close failed")
    });
    complete_pipe_pane_request(request, cmd_retval::CMD_RETURN_ERROR, io)
}
/// Route an endpoint task event to the pane whose pipe-pane owns `source`.
/// Mirrors the upstream read/write/error bufferevent callbacks.
pub(crate) unsafe fn pipe_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &JobDriverEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for wp in panes {
        let Some(pipe) = window_pane_pipe_endpoint(wp).filter(|pipe| pipe.is_source(source)) else {
            continue;
        };
        pipe.observe(event);
        match event {
            JobDriverEvent::Output { .. } => {
                let bytes = std::mem::take(&mut pipe.ingress);
                log_debug(
                    b"%%%u pipe read %zu\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                    bytes.len(),
                );
                window_pane_write(wp, &bytes);
            }
            JobDriverEvent::WriteProgress { .. } => {
                if pipe.pending_write_bytes() == 0 {
                    log_debug(
                        b"%%%u pipe empty\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp).id.get(),
                    );
                    if window_pane_destroy_ready(wp) != 0 {
                        server_destroy_pane(wp, 1);
                    }
                }
            }
            JobDriverEvent::Terminal { cause, .. } => {
                if *cause != JobTerminalCause::Cancelled {
                    log_debug(
                        b"%%%u pipe error\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp).id.get(),
                    );
                    let _ = window_pane_request_pipe_close(wp);
                }
            }
        }
        return true;
    }
    false
}
