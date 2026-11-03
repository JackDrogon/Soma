use bstr::BString;
use soma_client::client_view::server_client_get_cwd;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_config::options::option_owner::OptionOwner;
use soma_error::error::{Error, MuxError, Result};
use soma_format::format_tree::FormatTree;
use soma_id::model_key::{PaneKey, WindowKey};
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::options::option_views::OptionViews;
use soma_mux::session::sessions::Sessions;
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::spawn::owned_respawn_request::{OwnedRespawnRequest, RespawnInputs, RespawnTarget};
use soma_server::server_actions::ServerActions;
use soma_server::server_io::ServerIo;
use soma_server::window_lifecycle;

use super::spawn_context::{SpawnContext, inherit_spawn_path, make_absolute_cwd, spawn_pane, spawn_window};

/// Validates live respawn targets and owns command inputs before asynchronous close begins.
/// Requires the context's session/winlink and any pane target to be registered and
/// the queue item to exist. Without `KILL`, returns `PaneActive` or `WindowActive`
/// before acquiring pins. Snapshots cwd and inherited PATH, then pins session and
/// window; endpoint closure and process creation are left to the committing caller.
/// # Panics
/// Context targets and the queue item must remain live throughout synchronous preparation.
/// # Errors
/// Returns the pane/window active error before snapshots and pins unless kill is set.
pub fn prepare_respawn_request(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    mut context: SpawnContext,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest> {
    // Step 1: resolve and validate the live target before input expansion or pin acquisition.
    let session_key = context
        .session_key()
        .expect("respawn session is registered");
    let flags = context.flags();
    let (window_key, window_index, has_running_pane) = respawn_window_state(command.mux(), &context, target);
    let pane =
        validate_respawn_target(command.mux(), &context, target, window_key, window_index, has_running_pane)?;

    // Step 2: freeze cwd and inherited PATH before asynchronous endpoint closure can change their sources.
    let requested_cwd = context
        .cwd()
        .as_ref()
        .map(|cwd| cwd.as_slice());
    let cwd = respawn_snapshot_cwd(command, item, requested_cwd);
    inherit_spawn_path(
        context.environment_mut(),
        command,
        CommandQueues::new(command)
            .item(item)
            .client_key(),
    );

    // Step 3: retain session then window only after successful validation and snapshot preparation.
    let inputs = RespawnInputs {
        argv: context.take_argv(),
        environment: context.take_environment(),
        cwd,
        flags,
    };
    Ok(OwnedRespawnRequest::pin(command.mux(), item, session_key, window_key, window_index, pane, inputs))
}

/// Samples the linked window and its running-process guard without retaining any registry borrow.
/// The window-active scan is intentionally skipped for pane-only and kill requests.
/// # Panics
/// Context winlink and window identities must be live.
fn respawn_window_state(
    input: MuxBorrow<'_>,
    context: &SpawnContext,
    target: RespawnTarget,
) -> (WindowKey, i32, bool) {
    let winlink_key = context
        .winlink_key()
        .expect("respawn winlink is registered");
    let flags = context.flags();
    input.with_registry_and_pane_process(|registry, processes| {
        let winlink = registry
            .winlink(winlink_key)
            .expect("respawn winlink is live");
        let window_key = winlink
            .window_key()
            .expect("respawn winlink has a window");
        let window = registry
            .window(window_key)
            .expect("respawn window is live");
        let has_running_pane = matches!(target, RespawnTarget::Window)
            && !flags.contains(SpawnFlags::KILL)
            && window
                .pane_keys()
                .any(|key| {
                    processes
                        .streams()
                        .get(key)
                        .is_some_and(|io| io.has_live_pty())
                });
        (window_key, winlink.index(), has_running_pane)
    })
}

/// Applies pane/window active-process admission before `prepare_respawn_request()` acquires pins.
/// Mirrors the active checks in C `spawn_pane()`/`spawn_window()`; native close remains a later phase.
/// # Panics
/// The context session/window and a pane target's identity must be live.
/// # Errors
/// Returns the original active error with raw session name and configured pane index unless kill is set.
fn validate_respawn_target(
    input: MuxBorrow<'_>,
    context: &SpawnContext,
    target: RespawnTarget,
    window_key: WindowKey,
    window_index: i32,
    has_running_pane: bool,
) -> Result<Option<PaneKey>> {
    let options = OptionViews::new(input.mux(), input.globals());
    let session_key = context
        .session_key()
        .expect("respawn session is registered");
    let flags = context.flags();
    let session_name = input.with_registry(|registry| {
        let session = registry
            .session(session_key)
            .expect("respawn session is live");
        session
            .name()
            .to_owned()
    });
    match target {
        RespawnTarget::Pane => {
            let pane_key = context
                .pane_key()
                .expect("respawn pane is registered");
            let has_descriptor = input
                .with_pane_process(pane_key, |record| {
                    record
                        .io()
                        .has_live_pty()
                })
                .unwrap_or(false);
            if has_descriptor && !flags.contains(SpawnFlags::KILL) {
                let base = options
                    .at(OptionOwner::Window(window_key))
                    .number(b"pane-base-index") as u32;
                let pane_index = input
                    .with_registry(|registry| {
                        registry
                            .window(window_key)
                            .expect("respawn window is live")
                            .pane_index(pane_key, base)
                    })
                    .unwrap_or(0);
                return Err(MuxError::PaneActive {
                    session: session_name,
                    window_index,
                    pane_index,
                }
                .into());
            }
            Ok(Some(pane_key))
        }
        RespawnTarget::Window => {
            if !flags.contains(SpawnFlags::KILL) && has_running_pane {
                return Err(MuxError::WindowActive {
                    session: session_name,
                    index: window_index,
                }
                .into());
            }
            Ok(None)
        }
    }
}

/// Executes a respawn whose endpoints need no deferred close, then releases request pins.
/// An item no longer current is a no-op returning normal flow. Otherwise returns
/// the reported respawn result; does not complete an asynchronous pending item.
pub fn commit_respawn_request_now(
    command: CommandBorrow<'_>,
    mut request: OwnedRespawnRequest,
) -> Result<QueueFlow> {
    if !CommandQueues::new(command)
        .item(request.item())
        .is_current()
    {
        release_respawn_pins(command, request);
        return Ok(QueueFlow::Normal);
    }
    let retval = run_respawn_request(command, &mut request);
    release_respawn_pins(command, request);
    retval
}

/// Commits after closure, releases window then session, and wakes/drains the command before FIFO advancement.
/// Removed items do not spawn; their request pins are still returned.
pub fn commit_respawn_request(
    command: CommandBorrow<'_>,
    mut request: OwnedRespawnRequest,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    if !CommandQueues::new(command)
        .item(item)
        .is_current()
    {
        return finish_respawn_request(command, request, Ok(QueueFlow::Normal), io);
    }
    let retval = run_respawn_request(command, &mut request);
    finish_respawn_request(command, request, retval, io)
}

/// Reports a vanished target, returning pins before delivering the error and draining the command.
/// Removed items only return their request pins.
pub fn cancel_respawn_request(
    command: CommandBorrow<'_>,
    request: OwnedRespawnRequest,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    if !CommandQueues::new(command)
        .item(item)
        .is_current()
    {
        return finish_respawn_request(command, request, Ok(QueueFlow::Normal), io);
    }
    let error = respawn_error(&request, MuxError::SpawnTargetGone.into());
    CommandQueues::new(command)
        .item(item)
        .report(&error);
    finish_respawn_request(command, request, Err(error), io)
}

/// Pin-release effects precede result delivery and queue re-entry on both commit and cancellation.
fn finish_respawn_request(
    command: CommandBorrow<'_>,
    mut request: OwnedRespawnRequest,
    result: Result<QueueFlow>,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    let completion = request.take_completion();
    release_respawn_pins(command, request);
    if let Some(completion) = completion {
        completion.complete(result);
    }

    CommandQueues::new(command).continue_woken(item, io)
}

/// Returns a consumed request's window pin before its session pin at the original commit/cancel point.
/// Port of the respawn request's reference-release tail; owner liveness checks preserve the old drop semantics.
pub fn release_respawn_pins(command: CommandBorrow<'_>, request: OwnedRespawnRequest) {
    let (session, window) = request.into_pins();
    // Step 1: window release may notify and destroy, so it runs outside the model borrow.
    if command
        .mux()
        .with_registry(|registry| {
            registry
                .window(window)
                .is_some()
        })
    {
        window_lifecycle::release_window(command.server(), window, b"respawn request");
    }
    // Step 2: only after window effects return may the session's request pin end.
    if command
        .mux()
        .with_registry(|registry| {
            registry
                .session(session)
                .is_some()
        })
    {
        Sessions::new(command.mux()).unpin(session, b"respawn request");
    }
}

/// Wraps a spawn failure in the pane or window respawn error chosen by the request's target.
fn respawn_error(request: &OwnedRespawnRequest, cause: Error) -> Error {
    let cause = Box::new(cause);
    Error::from(
        if request
            .pane()
            .is_some()
        {
            MuxError::PaneRespawn {
                cause,
            }
        } else {
            MuxError::WindowRespawn {
                cause,
            }
        },
    )
}

/// Expands a requested respawn cwd against the current queue item's client/target snapshot.
/// The queue item must exist. `None` preserves the pane's existing cwd; relative
/// results are joined to the client/session base now, before deferred execution.
fn respawn_snapshot_cwd(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    requested_cwd: Option<&[u8]>,
) -> Option<BString> {
    let requested_cwd = requested_cwd?;

    let client = CommandQueues::new(command)
        .item(item)
        .client_key();
    let target_session = CommandQueues::new(command)
        .item(item)
        .target()
        .session_key();
    Some(FormatTree::with_expanded_cwd(command.formats(), item, client, target_session, requested_cwd, |cwd| {
        if cwd.starts_with(b"/") {
            return cwd;
        }
        let base = server_client_get_cwd(command.clients(), client, target_session);
        make_absolute_cwd(cwd, &base)
    }))
}

/// Consumes saved inputs to respawn a revalidated target and apply its redraw/status effects.
/// The queue item must remain available. Missing targets yield `SpawnTargetGone`;
/// all failures are wrapped as pane/window respawn errors and reported to the item.
/// Request pins remain owned until the committing caller explicitly releases the request.
fn run_respawn_request(command: CommandBorrow<'_>, request: &mut OwnedRespawnRequest) -> Result<QueueFlow> {
    let mux = command.mux();
    let result = if let Some(winlink) = request.target_winlink(mux) {
        let inputs = request.take_inputs();
        let mut context = SpawnContext::default();
        context.set_session_key(Some(request.session()));
        context.set_winlink_key(Some(winlink));
        context.set_pane_key(request.pane());
        context.set_argv(inputs.argv);
        context.set_environment(inputs.environment);
        context.set_cwd(inputs.cwd);
        context.set_flags(inputs.flags);
        if request
            .pane()
            .is_some()
        {
            spawn_pane(command, &mut context, Some(request.item()), None).map(|pane_key| {
                let window = mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane_key)
                        .expect("respawn pane is live");
                    mux.screens()
                        .mark_redraw(pane_key);
                    pane.window_key()
                        .expect("respawn pane window key")
                });
                ServerActions::new(command.server()).redraw_window_borders(window);
                ServerActions::new(command.server()).status_window(window);
            })
        } else {
            spawn_window(command, &mut context, Some(request.item()), None).map(|winlink_key| {
                let window = mux.with_registry(|registry| {
                    registry
                        .winlink(winlink_key)
                        .expect("respawn link is live")
                        .window_key()
                        .expect("respawn window key")
                });
                ServerActions::new(command.server()).redraw_window(window);
            })
        }
    } else {
        Err(MuxError::SpawnTargetGone.into())
    };
    if let Err(cause) = result {
        let error = respawn_error(request, cause);
        CommandQueues::new(command)
            .item(request.item())
            .report(&error);
        return Err(error);
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    /// All three consumers return pins even when their queue item has already disappeared.
    #[test]
    fn stale_respawn_consumers_return_window_and_session_pins() {
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_mux::deferred_free::DeferredFree;
        use soma_mux::session::sessions::{SessionInit, Sessions};
        use soma_server::window_lifecycle;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::{
            OwnedRespawnRequest, QueueFlow, RespawnInputs, cancel_respawn_request, commit_respawn_request,
            commit_respawn_request_now,
        };
        use crate::test_fixtures::{IoFixture, completed_item, initialize_options, test_core};
        // A completed item drives its own runtime, so it is made before this test's runtime starts.
        let stale = completed_item();
        run_role(|| async {
            let core = test_core();
            let root = core.shared_state();
            initialize_options(root.mux_borrow());
            let mut driver = IoFixture::start(core).unwrap();
            for consumer in 0..3 {
                let session = Sessions::new(root.mux_borrow()).register_session(SessionInit {
                    prefix: None,
                    name: Some(b"stale-respawn"),
                    cwd: None,
                    environment: Box::default(),
                    options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
                    termios: None,
                });
                let window = window_lifecycle::create_window(root.server_borrow(), 8, 4, 0, 0);
                Sessions::new(root.mux_borrow())
                    .link_window(session, window, 0)
                    .unwrap();
                let before = root
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window_usage(window)
                            .unwrap()
                    });
                let mut request = OwnedRespawnRequest::pin(
                    root.mux_borrow(),
                    stale,
                    session,
                    window,
                    0,
                    None,
                    RespawnInputs::default(),
                );
                let committed = request.wait_for_commit();
                drop(committed);
                let sessions = Sessions::new(root.mux_borrow());
                sessions.unpin(session, b"test owner");
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_none()
                );
                match consumer {
                    0 => assert_eq!(
                        commit_respawn_request_now(root.command_borrow(), request).unwrap(),
                        QueueFlow::Normal
                    ),
                    1 => assert!(!commit_respawn_request(
                        root.command_borrow(),
                        request,
                        &mut driver.io_context()
                    )),
                    _ => assert!(!cancel_respawn_request(
                        root.command_borrow(),
                        request,
                        &mut driver.io_context()
                    )),
                }
                root.mux_borrow()
                    .with_registry(|registry| {
                        let usage = registry
                            .window_usage(window)
                            .unwrap();
                        assert_eq!((usage.links, usage.pins), (before.links, before.pins));
                    });
                let mut cutoff = root.deferred_free_turn_cutoff(64);
                assert_eq!(root.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
                assert!(
                    sessions
                        .take_reclaimable_session(session)
                        .is_some()
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
