#![allow(unsafe_code)]

use crate::command::command_queues::CommandQueues;
use bstr::BString;
use std::ffi::CStr;
use std::ptr;

use crate::platform::libc_bindings::{
    __errno_location, _PATH_BSHELL, close, fork, sigfillset, sigprocmask, socketpair, strerror,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::{PipePaneSpawnData, PreparedArgv, ProcessEnvironment, pipe_pane_child_exec};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
use crate::format::FormatTree;
use crate::platform::bytes::build_c_string_or_fatal;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use std::os::fd::{FromRawFd, OwnedFd};

use crate::app::driver::IoContext;
use crate::app::endpoint::{EndpointEvent, NativeEndpoint};
use crate::mux::model::PaneKey;
use crate::mux::window::{
    window_pane_destroy_ready, window_pane_request_pipe_close, window_pane_request_pipe_command,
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
fn cmd_pipe_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("pipe-pane target has a pane");
    let (has_exited, old_pipe) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("pipe-pane target is registered");
        (
            pane.has_exited(),
            pane.pipe_descriptor()
                .is_some(),
        )
    });
    if has_exited {
        ctx.error_fmt(|message| message.bytes(b"target pane has exited"));
        return Err(CmdError);
    }

    let command_format = arguments.string(0);
    let empty_command = match command_format {
        Some(value) => value.is_empty(),
        None => true,
    };
    let close_only = empty_command || (arguments.flag_count(b'o') != 0 && old_pipe);
    if close_only && !old_pipe {
        return Ok(CmdFlow::Normal);
    }

    let (pipe_to_stdin, pipe_from_stdout) = if arguments.flag_count(b'I') != 0 {
        (true, arguments.flag_count(b'O') != 0)
    } else {
        (false, true)
    };
    let command = if close_only {
        None
    } else {
        let (target_client, _) = core
            .command_queues()
            .item(ctx.item_id())
            .target_keys();
        let mut tree = FormatTree::new(core, ctx.client_key(), ctx.item_id(), FORMAT_NONE, 0);
        tree.defaults(target_client, target.session_key(), target.winlink_key(), Some(pane_key));
        let formatted = tree.expand_time(command_format.expect("nonempty command must have a format"));
        Some(formatted)
    };
    let request = prepare_pipe_pane_request(ctx.item_id(), pane_key, command, pipe_from_stdout, pipe_to_stdin);

    if old_pipe {
        if !ctx.defer_completion() {
            ctx.error_fmt(|message| message.bytes(b"pipe-pane failed: command completion unavailable"));
            return Err(CmdError);
        }
        let _ = window_pane_request_pipe_command(core, pane_key, request);
        return Ok(CmdFlow::Wait);
    }

    run_pipe_pane_request(&request, ctx.io())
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
    pane: PaneKey,
    command: Option<BString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
) -> OwnedPipePaneRequest {
    OwnedPipePaneRequest {
        item,
        pane,
        command,
        pipe_to_stdin,
        pipe_from_stdout,
    }
}

fn run_pipe_pane_request(request: &OwnedPipePaneRequest, io: &mut IoContext<'_>) -> CmdResult {
    let core = io.core();
    let exists = core.with_registry(|registry| {
        registry
            .pane(request.pane)
            .is_some()
    });
    if !exists {
        CommandQueues::new(core)
            .item(request.item)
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
    // SAFETY: the fork/exec boundary uses live argv and signal/socket storage. Only the
    // parent resumes Rust code; it owns both socket descriptors until close or transfer.
    let descriptor = unsafe {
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
            CommandQueues::new(core)
                .item(request.item)
                .error_fmt(|message| {
                    message.bytes(b"socketpair error: ");
                    message.bytes(CStr::from_ptr(strerror(spawn_error)).to_bytes());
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
                let spawn_error = *__errno_location();
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(request.pane)
                        .expect("pipe pane disappeared")
                        .pipe_pid = None;
                });
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_PIPE_PANE,
                    -1,
                    spawn_error,
                ));
                sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
                CommandQueues::new(core)
                    .item(request.item)
                    .error_fmt(|message| {
                        message.bytes(b"fork error: ");
                        message.bytes(CStr::from_ptr(strerror(spawn_error)).to_bytes());
                    });
                close(pipe_fd[0usize]);
                close(pipe_fd[1usize]);
                return Err(CmdError);
            }
            0 => pipe_pane_child_exec(&spawn_data),
            _ => {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(request.pane)
                        .expect("pipe pane disappeared")
                        .pipe_pid = Some(nix::unistd::Pid::from_raw(pipe_pid));
                });
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_PIPE_PANE,
                    pipe_pid,
                    0,
                ));
                sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
                close(pipe_fd[1usize]);
                OwnedFd::from_raw_fd(pipe_fd[0usize])
            }
        }
    };
    // `-O` enables writing pane output to the pipe, `-I` reading the
    // pipe into the pane (upstream EV_WRITE / EV_READ enables).
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(request.pane)
            .expect("pipe pane disappeared");
        pane.pipe_offset = pane.offset;
        pane.pipe_endpoint = Some(NativeEndpoint::create(
            descriptor,
            ModelLink::Pane(pane.id),
            request.pipe_from_stdout,
            request.pipe_to_stdin,
        ));
        pane.pipe_endpoint_mut()
            .expect("new pipe endpoint must be owner-visible")
            .open(io);
    });
    Ok(CmdFlow::Normal)
}

pub(crate) fn commit_pipe_pane_request(
    request: OwnedPipePaneRequest,
    pane: PaneKey,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = if pane == request.pane {
        run_pipe_pane_request(&request, io)
    } else {
        CommandQueues::new(io.core())
            .item(item)
            .error_fmt(|message| {
                message.bytes(b"pipe-pane failed: target no longer exists");
            });
        Err(CmdError)
    };
    drop(request);
    CommandQueues::new(io.core()).complete_pending(item, retval, io)
}

pub(crate) fn complete_pipe_pane_request(
    request: OwnedPipePaneRequest,
    retval: CmdResult,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    drop(request);
    io.core()
        .command_queues()
        .complete_pending(item, retval, io)
}

pub(crate) fn cancel_pipe_pane_request(request: OwnedPipePaneRequest, io: &mut IoContext<'_>) -> bool {
    CommandQueues::new(io.core())
        .item(request.item)
        .error_fmt(|message| message.bytes(b"pipe-pane failed: target no longer exists"));
    complete_pipe_pane_request(request, Err(CmdError), io)
}

pub(crate) fn fail_pipe_pane_close(request: OwnedPipePaneRequest, io: &mut IoContext<'_>) -> bool {
    CommandQueues::new(io.core())
        .item(request.item)
        .error_fmt(|message| message.bytes(b"pipe-pane failed: endpoint close failed"));
    complete_pipe_pane_request(request, Err(CmdError), io)
}
/// Route an endpoint event to the pane whose pipe-pane owns `source`.
/// Mirrors the upstream read/write/error bufferevent callbacks.
pub(crate) fn pipe_pane_endpoint_event(
    io: &mut IoContext<'_>,
    key: PaneKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) {
    let core = io.core();
    let destroy = core.with_registry_mut(|registry| {
        // Detached panes retain their pipe until the endpoint close barrier completes.
        let pane = registry.pane_mut(key)?;
        let pipe = pane.pipe_endpoint_mut()?;
        if !pipe.is_source(source) {
            return None;
        }
        match event {
            EndpointEvent::Output => {
                let mut bytes = std::mem::take(&mut pipe.ingress);
                crate::log_debug!(
                    "%{} pipe read {}",
                    pane.id
                        .get(),
                    bytes.len()
                );
                // Endpoint writes only enqueue bytes and wake the role; they do not re-enter the pane.
                if let Some(endpoint) = pane.endpoint_mut() {
                    endpoint.write(&bytes);
                }
                bytes.clear();
                pane.pipe_endpoint_mut()
                    .expect("matched pipe endpoint")
                    .ingress = bytes;
                Some(false)
            }
            EndpointEvent::WriteProgress {
                ..
            } => {
                if pane.pipe_queue() == 0 {
                    crate::log_debug!(
                        "%{} pipe empty",
                        pane.id
                            .get()
                    );
                    return Some(window_pane_destroy_ready(pane));
                }
                Some(false)
            }
            EndpointEvent::Terminal {
                ..
            } => {
                crate::log_debug!(
                    "%{} pipe error",
                    pane.id
                        .get()
                );
                Some(false)
            }
        }
    });
    let Some(destroy) = destroy else { return };
    if destroy {
        crate::app::server_actions::ServerActions::new(core).destroy_pane(key, true);
    }
    if matches!(event, EndpointEvent::Terminal { .. }) {
        let _ = window_pane_request_pipe_close(core, key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod endpoint_routing {
        use super::*;

        /// Given an open pipe and a pending PTY, when dispatch services binary pipe input, then only its pane queues it.
        #[test]
        fn dispatch_routes_pipe_output_to_its_pane() {
            use std::io::Write;
            use std::os::unix::net::UnixStream;
            use std::time::Duration;

            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_core();
                let id = crate::mux::PaneId::new(43);
                let (pane_socket, _pane_peer) = UnixStream::pair().expect("pane socket");
                let (pipe_socket, mut pipe_peer) = UnixStream::pair().expect("pipe socket");
                let mut pane = Box::new(crate::mux::window::Pane::empty());
                pane.id = id;
                pane.model = Some(core.handle());
                pane.endpoint =
                    Some(NativeEndpoint::create(pane_socket.into(), ModelLink::Pane(id), true, true));
                pane.pipe_endpoint =
                    Some(NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true));
                let key = core.with_registry_mut(|registry| {
                    let key = registry
                        .try_insert_pane(pane)
                        .unwrap_or_else(|_| panic!("pane registry"));
                    registry
                        .pane_mut(key)
                        .expect("inserted pane")
                        .key = Some(key);
                    key
                });
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                root.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .expect("pipe pane");
                    pane.pipe_endpoint_mut()
                        .expect("pipe endpoint")
                        .open(&mut driver.io_context());
                });

                // When
                pipe_peer
                    .write_all(b"in\0\xff")
                    .expect("binary pipe input");
                for _ in 0..16 {
                    if let Ok(progress) =
                        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress()).await
                    {
                        progress.expect("endpoint progress");
                    }
                    crate::app::endpoint::endpoint_dispatch(&mut driver);
                    if root.with_registry(|registry| {
                        let pane = registry
                            .pane(key)
                            .expect("pipe pane");
                        pane.endpoint()
                            .expect("pane endpoint")
                            .pending_write_bytes()
                            == 4
                    }) {
                        break;
                    }
                }

                // Then
                root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane");
                    assert_eq!(
                        pane.endpoint()
                            .expect("pane endpoint")
                            .pending_write_bytes(),
                        4
                    );
                    assert!(
                        pane.pipe_endpoint()
                            .expect("pipe endpoint")
                            .ingress
                            .is_empty()
                    );
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// A retained pane with a pending PTY and pipe, plus the peers keeping both descriptors live.
        fn registered_pipe_pane(
            core: &crate::app::core::CoreState,
        ) -> (PaneKey, [std::os::unix::net::UnixStream; 2]) {
            use std::os::unix::net::UnixStream;

            let id = crate::mux::PaneId::new(42);
            let (pane_socket, pane_peer) = UnixStream::pair().expect("pane socket");
            let (pipe_socket, pipe_peer) = UnixStream::pair().expect("pipe socket");
            let mut pane = Box::new(crate::mux::window::Pane::empty());
            pane.id = id;
            pane.model = Some(core.handle());
            pane.endpoint = Some(NativeEndpoint::create(pane_socket.into(), ModelLink::Pane(id), true, true));
            pane.pipe_endpoint =
                Some(NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true));
            let key = core.with_registry_mut(|registry| {
                let key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane registry"));
                registry
                    .pane_mut(key)
                    .expect("inserted pane")
                    .key = Some(key);
                key
            });
            (key, [pane_peer, pipe_peer])
        }

        /// Given a detached pipe with binary input, when output arrives, then its retained pane receives the bytes.
        #[test]
        fn matched_sources_forward_binary_input() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_core();
                let (key, _peers) = registered_pipe_pane(&core);
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let source = root.with_registry_mut(|registry| {
                    let pipe = registry
                        .pane_mut(key)
                        .expect("pipe pane")
                        .pipe_endpoint_mut()
                        .expect("pipe endpoint");
                    pipe.open(&mut driver.io_context());
                    pipe.ingress
                        .extend_from_slice(b"in\0\xff");
                    pipe.source()
                        .expect("opened pipe source")
                });
                // When
                pipe_pane_endpoint_event(&mut driver.io_context(), key, source, &EndpointEvent::Output);
                // Then
                root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane");
                    assert_eq!(
                        pane.endpoint()
                            .expect("pane endpoint")
                            .pending_write_bytes(),
                        4
                    );
                    assert!(
                        pane.pipe_endpoint()
                            .expect("pipe endpoint")
                            .ingress
                            .is_empty()
                    );
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given buffered pipe input, when a stale source is routed, then neither the pipe nor PTY is changed.
        #[test]
        fn stale_sources_leave_the_pane_untouched() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_core();
                let (key, _peers) = registered_pipe_pane(&core);
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let source = root.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .expect("pipe pane");
                    let pipe = pane
                        .pipe_endpoint_mut()
                        .expect("pipe endpoint");
                    pipe.open(&mut driver.io_context());
                    pipe.ingress
                        .extend_from_slice(b"in");
                    pipe.source()
                        .expect("opened pipe source")
                });
                let stale = ResourceEpoch::new(
                    source.resource(),
                    crate::runtime::identity::IoEpoch::new(
                        source
                            .epoch()
                            .get()
                            + 1,
                    )
                    .expect("foreign epoch"),
                );
                // When
                pipe_pane_endpoint_event(&mut driver.io_context(), key, stale, &EndpointEvent::Output);
                // Then
                root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane");
                    assert_eq!(
                        pane.pipe_endpoint()
                            .expect("pipe endpoint")
                            .ingress,
                        b"in",
                        "stale source consumed input"
                    );
                    assert_eq!(
                        pane.endpoint()
                            .expect("pane endpoint")
                            .pending_write_bytes(),
                        0,
                        "stale source queued PTY input"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }
}
