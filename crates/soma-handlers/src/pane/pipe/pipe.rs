use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::{Error, MuxError, ProcessError};
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_id::model_key::PaneKey;
use soma_id::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_mux::window::pane_stream_facts::PaneStreamFacts;
use soma_mux::window::panes::Panes;
use soma_mux::window::pipe_command_request::PipeCommandRequest;
use soma_pane_io::pane_io::PaneIo;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::native_endpoint::native_endpoint::EndpointEvent;
use soma_server::pane_wait;
use soma_server::server_actions::ServerActions;

use super::owned_pipe_pane_request::run_pipe_pane_request;

pub(crate) const CMD_PIPE_PANE_EXEC: CmdExec = cmd_pipe_pane_exec;
/// Executes `pipe-pane`, port of `cmd_pipe_pane_exec()` in `cmd-pipe-pane.c`.
/// Expands shell text for `-t`; `-I` reads into the pane and `-O` writes pane output (the default).
/// Empty text or `-o` with an existing pipe closes it. Replacement waits for endpoint closure;
/// exited panes, unavailable deferred completion, or pipe startup failures are reported.
fn cmd_pipe_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("pipe-pane target has a pane");
    let (has_exited, old_pipe) = mux.with_registry_and_pane_process(|registry, processes| {
        let pane = registry
            .pane(pane_key)
            .expect("pipe-pane target is registered");
        let empty = PaneIo::default();
        let io = processes
            .streams()
            .get(pane_key)
            .unwrap_or(&empty);
        (
            pane.has_exited(PaneStreamFacts::of(io)),
            io.pipe_descriptor()
                .is_some(),
        )
    });
    if has_exited {
        let error = Error::from(MuxError::PaneExited);
        ctx.report(&error);
        return Err(error);
    }

    let command_format = arguments.string(0);
    let empty_command = match command_format {
        Some(value) => value.is_empty(),
        None => true,
    };
    let close_only = empty_command || (arguments.flag_count(b'o') != 0 && old_pipe);
    if close_only && !old_pipe {
        return Ok(QueueFlow::Normal);
    }

    let (pipe_to_stdin, pipe_from_stdout) = if arguments.flag_count(b'I') != 0 {
        (true, arguments.flag_count(b'O') != 0)
    } else {
        (false, true)
    };
    let pipe_command = if close_only {
        None
    } else {
        let (target_client, _) = CommandQueues::new(command_pack)
            .item(ctx.item_id())
            .target_keys();
        let mut tree = FormatTree::new(
            command_pack.formats(),
            ctx.client_key(),
            ctx.item_id(),
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.defaults(target_client, target.session_key(), target.winlink_key(), Some(pane_key));
        let formatted = tree.expand_time(command_format.expect("nonempty command must have a format"));
        Some(formatted)
    };
    let request =
        PipeCommandRequest::new(ctx.item_id(), pane_key, pipe_command, pipe_from_stdout, pipe_to_stdin);

    if old_pipe {
        if !ctx.defer_completion() {
            let error = Error::from(ProcessError::PipePaneCompletionUnavailable);
            ctx.report(&error);
            return Err(error);
        }
        let _ = Panes::new(mux).request_pipe_command(pane_key, request);
        return Ok(QueueFlow::Wait);
    }

    run_pipe_pane_request(
        command_pack,
        &request,
        ctx.io()
            .io(),
    )
}

/// Route an endpoint event to the pane whose pipe-pane owns `source`.
/// Mirrors the upstream read/write/error bufferevent callbacks.
pub fn pipe_pane_endpoint_event(
    command: CommandBorrow<'_>,
    key: PaneKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) {
    // Step 1: verify endpoint ownership before forwarding bytes or inspecting destruction readiness.
    let mux = command.mux();
    let awaits_status = pane_wait::awaits_exit_status(command.server(), key);
    let destroy = mux.with_registry_and_pane_process_mut(|registry, processes| {
        // Detached panes retain their pipe until the endpoint close barrier completes.
        let pane = registry.pane_mut(key)?;
        let mut record = processes.get_mut(key)?;
        let pipe = record
            .io_mut()
            .pipe_endpoint_mut()?;
        if !pipe.is_source(source) {
            return None;
        }
        match event {
            EndpointEvent::Output => {
                let length = pipe
                    .ingress()
                    .len();
                soma_log::log_debug!(
                    "%{} pipe read {}",
                    pane.id()
                        .get(),
                    length
                );
                record
                    .io_mut()
                    .forward_pipe_input();
                Some(false)
            }
            EndpointEvent::WriteProgress {
                ..
            } => {
                if record
                    .io()
                    .pipe_queue()
                    != 0
                {
                    return Some(false);
                }
                soma_log::log_debug!(
                    "%{} pipe empty",
                    pane.id()
                        .get()
                );
                Some(
                    pane.is_destroy_ready(
                        PaneStreamFacts::for_destroy_check(
                            pane.id()
                                .get(),
                            record.io(),
                        ),
                        awaits_status,
                    ),
                )
            }
            EndpointEvent::Terminal {
                ..
            } => {
                soma_log::log_debug!(
                    "%{} pipe error",
                    pane.id()
                        .get()
                );
                Some(false)
            }
        }
    });
    let Some(destroy) = destroy else { return };
    // Step 2: release model/process borrows before destruction or requesting endpoint closure.
    if destroy {
        ServerActions::new(command.server()).destroy_pane(key, true);
    }
    if matches!(event, EndpointEvent::Terminal { .. }) {
        let _ = Panes::new(mux).request_pipe_close(key);
    }
}
