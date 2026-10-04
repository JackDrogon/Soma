#![allow(unsafe_code)]

use crate::command::command_queues::CommandQueues;
use bstr::BString;
use nix::sys::signal::{SigSet, SigmaskHow};
use nix::unistd::{ForkResult, fork};
use rustix::net::{AddressFamily, SocketFlags, SocketType};

use crate::platform::PATH_BSHELL;
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::{PipePaneSpawnData, PreparedArgv, ProcessEnvironment, pipe_pane_child_exec};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::QueueItemId;
use crate::format::{FormatFlags, FormatTag, FormatTree};
use crate::platform::bytes::build_c_string;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use std::io;
use std::os::fd::AsFd;

use crate::app::driver::IoContext;
use crate::app::endpoint::{EndpointEvent, NativeEndpoint};
use crate::mux::model::PaneKey;
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;

use crate::command::cmd::CmdEntryFlags;
pub static CMD_PIPE_PANE_ENTRY: CommandEntry = CommandEntry {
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
        let mut tree =
            FormatTree::new(core, ctx.client_key(), ctx.item_id(), FormatTag::None, FormatFlags::empty());
        tree.defaults(target_client, target.session_key(), target.winlink_key(), Some(pane_key));
        let formatted = tree.expand_time(command_format.expect("nonempty command must have a format"));
        Some(formatted)
    };
    let request = OwnedPipePaneRequest {
        item: ctx.item_id(),
        pane: pane_key,
        command,
        pipe_to_stdin: pipe_from_stdout,
        pipe_from_stdout: pipe_to_stdin,
    };

    if old_pipe {
        if !ctx.defer_completion() {
            ctx.error_fmt(|message| message.bytes(b"pipe-pane failed: command completion unavailable"));
            return Err(CmdError);
        }
        let _ = core
            .panes()
            .request_pipe_command(pane_key, request);
        return Ok(CmdFlow::Wait);
    }

    request.run(ctx.io())
}

pub(crate) struct OwnedPipePaneRequest {
    item: QueueItemId,
    pane: PaneKey,
    command: Option<BString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl OwnedPipePaneRequest {
    fn run(&self, io: &mut IoContext<'_>) -> CmdResult {
        let core = io.core();
        let exists = core.with_registry(|registry| {
            registry
                .pane(self.pane)
                .is_some()
        });
        if !exists {
            CommandQueues::new(core)
                .item(self.item)
                .error_fmt(|message| message.bytes(b"pipe-pane failed: target no longer exists"));
            return Err(CmdError);
        }
        let Some(command) = self
            .command
            .as_ref()
        else {
            return Ok(CmdFlow::Normal);
        };
        let command = build_c_string(|output| output.bytes(command));
        let descriptor = {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PIPE_PANE);
            let (parent, child) = match rustix::net::socketpair(
                AddressFamily::UNIX,
                SocketType::STREAM,
                SocketFlags::empty(),
                None,
            )
            .map_err(io::Error::from)
            {
                Ok(descriptors) => descriptors,
                Err(error) => {
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::spawn__parent!(|| (
                        crate::runtime::trace::SPAWN_PIPE_PANE,
                        -1,
                        error
                            .raw_os_error()
                            .expect("socketpair OS error"),
                    ));
                    CommandQueues::new(core)
                        .item(self.item)
                        .error_fmt(|message| {
                            message.bytes(b"socketpair error: ");
                            message.os_error(&error);
                        });
                    return Err(CmdError);
                }
            };
            let prepared_argv = PreparedArgv::from_words(&[c"sh", c"-c", command.as_c_str()]);
            let argv_view = prepared_argv.child_view();
            let environment = ProcessEnvironment::capture();
            let environment_view = environment.child_view();
            let prepared_path = PreparedExec::prepare_path_for(PATH_BSHELL, environment_view);
            let prepared_exec = PreparedExec::prepare(argv_view, environment_view, &prepared_path, PATH_BSHELL);
            let oldset = SigSet::all()
                .thread_swap_mask(SigmaskHow::SIG_BLOCK)
                .unwrap_or_else(|error| crate::fatal!(error, "sigprocmask"));
            let spawn_data = PipePaneSpawnData::prepare(
                ChildExec::borrowed(&prepared_exec),
                oldset,
                [parent.as_fd(), child.as_fd()],
                self.pipe_to_stdin,
                self.pipe_from_stdout,
            );
            // SAFETY: prepared exec views and masks stay live in both fork branches.
            // Only the parent resumes Rust; the child immediately execs or _exits without allocation or Drop.
            let fork_result = unsafe {
                match fork() {
                    Ok(ForkResult::Child) => pipe_pane_child_exec(&spawn_data),
                    Ok(ForkResult::Parent {
                        child,
                    }) => Ok(child),
                    Err(error) => Err(error),
                }
            }
            .map_err(io::Error::from);
            match fork_result {
                Err(error) => {
                    core.with_registry_mut(|registry| {
                        registry
                            .pane_mut(self.pane)
                            .expect("pipe pane disappeared")
                            .set_pipe_pid(None);
                    });
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::spawn__parent!(|| (
                        crate::runtime::trace::SPAWN_PIPE_PANE,
                        -1,
                        error
                            .raw_os_error()
                            .expect("pipe fork OS error"),
                    ));
                    let _ = oldset.thread_set_mask();
                    CommandQueues::new(core)
                        .item(self.item)
                        .error_fmt(|message| {
                            message.bytes(b"fork error: ");
                            message.os_error(&error);
                        });
                    return Err(CmdError);
                }
                Ok(pipe_pid) => {
                    core.with_registry_mut(|registry| {
                        registry
                            .pane_mut(self.pane)
                            .expect("pipe pane disappeared")
                            .set_pipe_pid(Some(pipe_pid));
                    });
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::spawn__parent!(|| (
                        crate::runtime::trace::SPAWN_PIPE_PANE,
                        pipe_pid.as_raw(),
                        0,
                    ));
                    let _ = oldset.thread_set_mask();
                    drop(child);
                    parent
                }
            }
        };
        // `-O` enables writing pane output to the pipe, `-I` reading the
        // pipe into the pane (upstream EV_WRITE / EV_READ enables).
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(self.pane)
                .expect("pipe pane disappeared");
            pane.start_pipe(NativeEndpoint::create(
                descriptor,
                ModelLink::Pane(pane.id()),
                self.pipe_from_stdout,
                self.pipe_to_stdin,
            ));
            pane.pipe_endpoint_mut()
                .expect("new pipe endpoint must be owner-visible")
                .open(io);
        });
        Ok(CmdFlow::Normal)
    }
}

pub(crate) fn commit_pipe_pane_request(
    request: OwnedPipePaneRequest,
    pane: PaneKey,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = if pane == request.pane {
        request.run(io)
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
                let length = pipe
                    .ingress()
                    .len();
                crate::log_debug!(
                    "%{} pipe read {}",
                    pane.id()
                        .get(),
                    length
                );
                pane.forward_pipe_input();
                Some(false)
            }
            EndpointEvent::WriteProgress {
                ..
            } => {
                if pane.pipe_queue() == 0 {
                    crate::log_debug!(
                        "%{} pipe empty",
                        pane.id()
                            .get()
                    );
                    return Some(pane.is_destroy_ready());
                }
                Some(false)
            }
            EndpointEvent::Terminal {
                ..
            } => {
                crate::log_debug!(
                    "%{} pipe error",
                    pane.id()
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
        let _ = core
            .panes()
            .request_pipe_close(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod error_text {
        use super::*;

        /// Given an exhausted descriptor limit, when pipe-pane and a format job start, then their errors stay exact.
        #[test]
        fn descriptor_exhaustion_preserves_user_visible_errors() {
            use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

            const CHILD_ENV: &str = "SOMA_PIPE_PANE_ERROR_CHILD";
            if std::env::var_os(CHILD_ENV).is_none() {
                let output = std::process::Command::new("/usr/bin/timeout")
                    .args([
                        "--signal=TERM",
                        "--kill-after=1s",
                        "10s",
                        "/usr/bin/bwrap",
                        "--unshare-all",
                        "--die-with-parent",
                        "--new-session",
                        "--ro-bind",
                        "/",
                        "/",
                        "--tmpfs",
                        "/tmp",
                        "--proc",
                        "/proc",
                        "--dev",
                        "/dev",
                        "--clearenv",
                        "--setenv",
                        "PATH",
                        "/bin:/usr/bin",
                        "--setenv",
                        CHILD_ENV,
                        "1",
                    ])
                    .arg(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "command::cmd_pipe_pane::tests::error_text::descriptor_exhaustion_preserves_user_visible_errors",
                        "--nocapture",
                        "--test-threads=1",
                    ])
                    .output()
                    .expect("isolated error test");
                assert!(
                    output
                        .stdout
                        .windows(b"running 1 test".len())
                        .any(|bytes| bytes == b"running 1 test"),
                    "isolated child did not run the requested test: {output:?}"
                );
                assert!(
                    output
                        .status
                        .success(),
                    "isolated error test failed: {output:?}"
                );
                return;
            }

            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).expect("test driver");
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                for name in [b"message-limit".as_slice(), b"default-terminal"] {
                    core.global_options()
                        .borrow_mut()
                        .set_default(&core, crate::config::options::OptionDef::find(name).expect("test option"));
                }
                let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
                let item = CommandQueues::new(&core).append(
                    None,
                    crate::command::cmd_queue::QueueItemBatch::callback(b"pipe error", |_, _| {
                        Ok(CmdFlow::Normal)
                    }),
                );
                let request = OwnedPipePaneRequest {
                    item,
                    pane,
                    command: Some(
                        b"printf job"
                            .as_slice()
                            .into(),
                    ),
                    pipe_to_stdin: false,
                    pipe_from_stdout: true,
                };
                let mut tree = FormatTree::new(&core, None, None, FormatTag::None, FormatFlags::empty());
                assert!(
                    tree.expand(b"#(printf job)")
                        .is_empty()
                );
                let limit = getrlimit(Resource::Nofile);
                setrlimit(
                    Resource::Nofile,
                    Rlimit {
                        current: Some(0),
                        ..limit
                    },
                )
                .expect("limit descriptors");
                // When
                let result = request.run(&mut driver.io_context());
                crate::format::format_job_dispatch(&mut driver, &mut 16);
                setrlimit(Resource::Nofile, limit).expect("restore descriptors");
                // Then
                assert_eq!(result, Err(CmdError));
                let messages = crate::app::server_actions::ServerActions::new(&core).messages_newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: socketpair error: Too many open files"
                );
                assert_eq!(tree.expand(b"#(printf job)"), b"<'printf job' didn't start>");
                crate::command::cmd_queue::cmdq_next(None, &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }

    mod endpoint_routing {
        use super::*;

        /// Given an open pipe and a pending PTY, when dispatch services binary pipe input, then only its pane queues it.
        #[test]
        fn dispatch_routes_pipe_output_to_its_pane() {
            use std::io::Write;
            use std::time::Duration;

            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, [_pane_peer, mut pipe_peer]) = registered_pipe_pane(&root, &mut driver, b"").await;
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
                    driver.dispatch_endpoints();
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
                            .ingress()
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

        /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
        async fn registered_pipe_pane(
            core: &crate::app::core::CoreState,
            driver: &mut crate::app::driver::RoleDriver,
            input: &[u8],
        ) -> (PaneKey, [std::os::unix::net::UnixStream; 2]) {
            use std::os::unix::net::UnixStream;

            let window = crate::command::test_support::window(
                core,
                crate::geometry::Size {
                    width: 80,
                    height: 24,
                },
            );
            let key = core
                .panes()
                .add(window, None, 0, Default::default());
            let (pane_socket, pane_peer) = UnixStream::pair().expect("pane socket");
            let (pipe_socket, mut pipe_peer) = UnixStream::pair().expect("pipe socket");
            let id = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("pipe pane")
                    .id()
            });
            let mut pipe = NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true);
            if !input.is_empty() {
                crate::app::endpoint::test_support::receive_input(
                    driver,
                    |edit| edit(&mut pipe),
                    &mut pipe_peer,
                    input,
                )
                .await;
            }
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.install_endpoint(NativeEndpoint::create(
                    pane_socket.into(),
                    ModelLink::Pane(id),
                    true,
                    true,
                ));
                pane.start_pipe(pipe);
            });
            (key, [pane_peer, pipe_peer])
        }

        /// Given a detached pipe with binary input, when output arrives, then its retained pane receives the bytes.
        #[test]
        fn matched_sources_forward_binary_input() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, &mut driver, b"in\0\xff").await;
                let source = root.with_registry(|registry| {
                    let pipe = registry
                        .pane(key)
                        .expect("pipe pane")
                        .pipe_endpoint()
                        .expect("pipe endpoint");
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
                            .ingress()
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
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, &mut driver, b"in").await;
                let source = root.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("pipe pane");
                    let pipe = pane
                        .pipe_endpoint()
                        .expect("pipe endpoint");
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
                            .ingress(),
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
