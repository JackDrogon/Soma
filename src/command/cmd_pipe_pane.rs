use bstr::BString;
use std::ffi::CStr;
use std::ptr;

use crate::platform::libc_bindings::{
    __errno_location, _PATH_BSHELL, close, fork, memcpy, sigfillset, sigprocmask, socketpair, strerror,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::{PipePaneSpawnData, PreparedArgv, ProcessEnvironment, pipe_pane_child_exec};

use crate::app::server_fn::server_destroy_pane;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
use crate::format::FormatTree;
pub use crate::mux::window::Pane;
pub use crate::mux::window::PaneBufferOffset;
use crate::mux::window::window_pane_exited;
use crate::platform::bytes::build_c_string_or_fatal;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use std::os::fd::{FromRawFd, OwnedFd};

use crate::app::driver::IoContext;
use crate::app::endpoint::{EndpointEvent, EndpointHandle, NativeEndpoint};
use crate::mux::model::PaneKey;
use crate::mux::window::{
    window_pane_destroy_ready, window_pane_pipe_endpoint, window_pane_pipe_fd, window_pane_request_pipe_close,
    window_pane_request_pipe_command, window_pane_write,
};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{__socket_type, AF_UNIX, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, sigset_t};
pub const FORMAT_NONE: i32 = 0 as i32;
pub static cmd_pipe_pane_entry: CommandEntry = CommandEntry {
    name: c"pipe-pane",
    alias: Some(c"pipep"),
    args: ArgumentParseSpec {
        template: c"IOot:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-IOo] [-t target-pane] [shell-command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_pipe_pane_exec,
};
unsafe fn cmd_pipe_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let tc = ctx.target_client();
    let wp = target.pane();
    let s = target.session();
    let wl = target.winlink();
    if window_pane_exited(wp) != 0 {
        ctx.error_fmt(|message| message.bytes(b"target pane has exited"));
        return Err(CmdError);
    }

    let old_pipe = window_pane_pipe_fd(wp).is_some();
    let command_format = arguments.string(0);
    let empty_command = match command_format {
        Some(value) => value.is_empty(),
        None => true,
    };
    let close_only = empty_command || (arguments.flag_count(b'o') != 0 && old_pipe);
    if close_only && !old_pipe {
        return Ok(CmdFlow::Normal);
    }

    let (r#in, out) = if arguments.flag_count(b'I') != 0 {
        (true, arguments.flag_count(b'O') != 0)
    } else {
        (false, true)
    };
    let command = if close_only {
        None
    } else {
        let mut ft = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), FORMAT_NONE, 0 as i32);
        ft.defaults(tc, s, wl, wp);
        // SAFETY: the format tree is live and uniquely used until it is freed below.
        let tree = &mut *ft;
        let formatted = tree.expand_time(command_format.expect("nonempty command must have a format"));
        drop(ft);
        Some(formatted)
    };
    // SAFETY: target resolution keeps the pane alive while this handler runs.
    let request = prepare_pipe_pane_request(ctx.item_id(), &*wp, command, out, r#in);

    if old_pipe {
        if !ctx.defer_completion() {
            ctx.error_fmt(|message| message.bytes(b"pipe-pane failed: command completion unavailable"));
            return Err(CmdError);
        }
        let _ = window_pane_request_pipe_command(wp, request);
        return Ok(CmdFlow::Wait);
    }

    commit_pipe_pane_request_now(request, wp, ctx.io())
}

pub(crate) struct OwnedPipePaneRequest {
    item: QueueItemId,
    pane: PaneKey,
    command: Option<BString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

fn prepare_pipe_pane_request(
    item: QueueItemId,
    pane: &Pane,
    command: Option<BString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
) -> OwnedPipePaneRequest {
    OwnedPipePaneRequest {
        item,
        pane: pane
            .key
            .expect("registered pipe-pane must have a key"),
        command,
        pipe_to_stdin,
        pipe_from_stdout,
    }
}

unsafe fn run_pipe_pane_request(
    request: &OwnedPipePaneRequest,
    wp: *mut Pane,
    io: &mut IoContext<'_>,
) -> CmdResult {
    if (*wp).key != Some(request.pane) {
        io.core()
            .queue_item(request.item)
            .error_fmt(|message| message.bytes(b"pipe-pane failed: target no longer exists"));
        return Err(CmdError);
    }
    let Some(command) = request
        .command
        .as_ref()
    else {
        return Ok(CmdFlow::Normal);
    };
    let command = build_c_string_or_fatal(|output| output.bytes(command));

    let mut pipe_fd: [i32; 2] = [0; 2];
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PIPE_PANE);
    if socketpair(AF_UNIX, __socket_type::SOCK_STREAM.0 as i32, PF_UNSPEC, &raw mut pipe_fd as *mut i32)
        != 0 as i32
    {
        let spawn_error = *__errno_location();
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__parent!(|| (
            crate::runtime::trace::SPAWN_PIPE_PANE,
            -1,
            spawn_error,
        ));
        io.core()
            .queue_item(request.item)
            .error_fmt(|message| {
                message.bytes(b"socketpair error: ");
                message.c_str(strerror(spawn_error));
            });
        return Err(CmdError);
    }
    let mut exec_argv = [
        c"sh"
            .as_ptr()
            .cast_mut(),
        c"-c"
            .as_ptr()
            .cast_mut(),
        command
            .as_ptr()
            .cast_mut(),
    ];
    let prepared_argv = PreparedArgv::prepare(exec_argv.len() as i32, exec_argv.as_mut_ptr()).ok();
    let argv_view = prepared_argv
        .as_ref()
        .map(PreparedArgv::child_view)
        .unwrap_or_else(crate::process::ChildArgv::failed);
    let environment = ProcessEnvironment::capture();
    let environment_view = environment.child_view();
    let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
    let prepared_path = PreparedExec::prepare_path_for(shell_fallback, environment_view).ok();
    let prepared_exec = prepared_path
        .as_ref()
        .and_then(|path| PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok());
    let mut set = sigset_t {
        __val: [0; 16],
    };
    let mut oldset = sigset_t {
        __val: [0; 16],
    };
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
    let pipe_pid = fork();
    match pipe_pid {
        -1 => {
            (*wp).pipe_pid = None;
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                -1,
                spawn_error,
            ));
            sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
            io.core()
                .queue_item(request.item)
                .error_fmt(|message| {
                    message.bytes(b"fork error: ");
                    message.c_str(strerror(spawn_error));
                });
            close(pipe_fd[0usize]);
            close(pipe_fd[1usize]);
            return Err(CmdError);
        }
        0 => pipe_pane_child_exec(&spawn_data),
        _ => {
            (*wp).pipe_pid = Some(nix::unistd::Pid::from_raw(pipe_pid));
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                pipe_pid,
                0,
            ));
            sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
            close(pipe_fd[1usize]);
            let wpo = &raw mut (*wp).pipe_offset;
            memcpy(
                wpo as *mut ::core::ffi::c_void,
                &raw mut (*wp).offset as *const ::core::ffi::c_void,
                size_of::<PaneBufferOffset>(),
            );
            // `-O` enables writing pane output to the pipe, `-I` reading the
            // pipe into the pane (upstream EV_WRITE / EV_READ enables).
            (*wp).pipe_endpoint = EndpointHandle::new(NativeEndpoint::create(
                OwnedFd::from_raw_fd(pipe_fd[0usize]),
                ModelLink::Pane((*wp).id),
                request.pipe_from_stdout,
                request.pipe_to_stdin,
            ));
            window_pane_pipe_endpoint(wp)
                .expect("new pipe endpoint must be owner-visible")
                .open(io);
            return Ok(CmdFlow::Normal);
        }
    };
}

pub(crate) unsafe fn commit_pipe_pane_request_now(
    request: OwnedPipePaneRequest,
    wp: *mut Pane,
    io: &mut IoContext<'_>,
) -> CmdResult {
    run_pipe_pane_request(&request, wp, io)
}

pub(crate) unsafe fn commit_pipe_pane_request(
    request: OwnedPipePaneRequest,
    wp: *mut Pane,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = run_pipe_pane_request(&request, wp, io);
    drop(request);
    io.core_handle()
        .state()
        .complete_pending(item, retval, io)
}

pub(crate) unsafe fn complete_pipe_pane_request(
    request: OwnedPipePaneRequest,
    retval: CmdResult,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    drop(request);
    io.core_handle()
        .state()
        .complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_pipe_pane_request(request: OwnedPipePaneRequest, io: &mut IoContext<'_>) -> bool {
    io.core()
        .queue_item(request.item)
        .error_fmt(|message| message.bytes(b"pipe-pane failed: target no longer exists"));
    complete_pipe_pane_request(request, Err(CmdError), io)
}

pub(crate) unsafe fn fail_pipe_pane_close(request: OwnedPipePaneRequest, io: &mut IoContext<'_>) -> bool {
    io.core()
        .queue_item(request.item)
        .error_fmt(|message| message.bytes(b"pipe-pane failed: endpoint close failed"));
    complete_pipe_pane_request(request, Err(CmdError), io)
}
/// Route an endpoint event to the pane whose pipe-pane owns `source`.
/// Mirrors the upstream read/write/error bufferevent callbacks.
pub(crate) unsafe fn pipe_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for wp in panes {
        let Some(pipe) = window_pane_pipe_endpoint(wp).filter(|pipe| pipe.is_source(source)) else {
            continue;
        };
        match event {
            EndpointEvent::Output => {
                let bytes = std::mem::take(&mut pipe.ingress);
                crate::log_debug!(
                    "%{} pipe read {}",
                    (*wp)
                        .id
                        .get(),
                    bytes.len()
                );
                window_pane_write(wp, &bytes);
            }
            EndpointEvent::WriteProgress {
                ..
            } => {
                if pipe.pending_write_bytes() == 0 {
                    crate::log_debug!(
                        "%{} pipe empty",
                        (*wp)
                            .id
                            .get()
                    );
                    if window_pane_destroy_ready(wp) != 0 {
                        server_destroy_pane(wp, true);
                    }
                }
            }
            EndpointEvent::Terminal {
                ..
            } => {
                crate::log_debug!(
                    "%{} pipe error",
                    (*wp)
                        .id
                        .get()
                );
                let _ = window_pane_request_pipe_close(wp);
            }
        }
        return true;
    }
    false
}
