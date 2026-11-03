use std::ptr;

use soma_client::client_flags::ClientFlags;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_config::options::option_owner::OptionOwner;
use soma_error::error::{Error, MuxError, Result};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_id::queue_item::QueueFlow;
use soma_language::catalogue::window::{CMD_NEXT_LAYOUT_ENTRY, CMD_PREVIOUS_LAYOUT_ENTRY};
use soma_language::command::Command;
use soma_mux::layout::custom::layout_dump;
use soma_mux::layout::preset_layout::preset_layout_index;
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::WindowResizes;
use soma_server::{custom_layout, event_dispatch, layout_fix};

pub(crate) const CMD_SELECT_LAYOUT_EXEC: CmdExec = cmd_select_layout_exec;

/// Executes `select-layout`, `next-layout`, and `previous-layout`, port of `cmd_select_layout_exec()`
/// in `cmd-select-layout.c`. Unzooms `-t`, snapshots the old layout, then cycles (`-n`/`-p`), spreads
/// (`-E`), restores (`-o`), or applies a preset/custom layout. Parse failures restore the saved-layout
/// slot and are reported; successful changes recalculate sizes, redraw, and notify in that order.
/// # Panics
/// Panics if the queue-resolved window or requested spread pane is no longer live.
/// # Errors
/// Reports and returns custom-layout parse failure after restoring the prior saved layout.
fn cmd_select_layout_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("layout target window key");
    // Step 1: unzoom and save the current layout before choosing its replacement.
    ServerActions::new(command_pack.server()).unzoom_window(window);
    let next = ptr::eq(command.entry(), &CMD_NEXT_LAYOUT_ENTRY) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &CMD_PREVIOUS_LAYOUT_ENTRY) || arguments.flag_count(b'p') != 0;
    let old_format = command_pack
        .clients()
        .with_clients(|clients| {
            ctx.target_client_key()
                .and_then(|key| clients.client(key))
                .is_some_and(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::CONTROL)
                        && !client
                            .flags()
                            .contains(ClientFlags::CONTROL_NEW_LAYOUTS)
                })
        });
    let old_layout = mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(None)
    });
    let base_index = command_pack
        .formats()
        .options(OptionOwner::Window(window))
        .number(b"pane-base-index") as u32;
    let saved_layout = layout_dump(mux.mux(), base_index, window, false, old_format);
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(saved_layout);
    });

    // Step 2: apply the requested layout; only parse errors restore the previous saved slot.
    match apply_requested_layout(
        command,
        ctx,
        next,
        previous,
        old_layout
            .as_ref()
            .map(|layout| layout.as_slice()),
    ) {
        Ok(false) => return Ok(QueueFlow::Normal),
        Ok(true) => {}
        Err(error) => {
            ctx.report(&error);
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .expect("layout window must be live")
                    .replace_old_layout(old_layout);
            });
            return Err(error);
        }
    }

    // Step 3: publish changed geometry only after a replacement was actually applied.
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    ServerActions::new(command_pack.server()).redraw_window(window);
    event_dispatch::fire(
        command_pack.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(mux, window)),
    );
    Ok(QueueFlow::Normal)
}

/// Applies the selection section of `cmd_select_layout_exec()` to a saved, unzoomed target.
/// Returns false when no layout was named; leaves rollback and notification to the caller.
/// # Panics
/// Panics if the queue-resolved window or spread target pane is absent.
/// # Errors
/// Returns the custom-layout parse failure without reporting it or restoring the saved slot.
fn apply_requested_layout(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    next: bool,
    previous: bool,
    old_layout: Option<&[u8]>,
) -> Result<bool> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("layout target window key");
    if next || previous {
        if next {
            layout_fix::set_next(command_pack.server(), window);
        } else {
            layout_fix::set_previous(command_pack.server(), window);
        }
        return Ok(true);
    }
    if arguments.flag_count(b'E') != 0 {
        layout_fix::spread_out(
            command_pack.server(),
            target
                .pane_key()
                .expect("layout target pane key"),
        );
        return Ok(true);
    }
    let layout_name: Option<&[u8]> = if arguments.count() != 0 {
        Some(
            arguments
                .string(0)
                .expect("layout argument must be text")
                .as_ref(),
        )
    } else if arguments.flag_count(b'o') != 0 {
        old_layout
    } else {
        None
    };
    if arguments.flag_count(b'o') == 0 {
        let layout = if let Some(layout_name) = layout_name {
            preset_layout_index(layout_name)
        } else {
            command_pack
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .expect("layout window must be live")
                        .last_layout()
                })
        };
        if let Some(layout) = layout {
            layout_fix::set_select(command_pack.server(), window, layout as u32);
            return Ok(true);
        }
    }
    let Some(layout_name) = layout_name else {
        return Ok(false);
    };
    if let Err(cause) = custom_layout::apply_custom_layout(command_pack.server(), window, layout_name) {
        let error = Error::from(MuxError::LayoutApply {
            layout: layout_name.into(),
            cause: Box::new(cause),
        });
        return Err(error);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::str;

    use soma_cell::geometry::Size;
    use soma_client::client_flags::ClientFlags;
    use soma_command::parser;
    use soma_command::queue::executor::Executor;
    use soma_command::queue::queues::cmdq_next;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_id::model_key::{PaneKey, SessionKey, WindowKey};
    use soma_id::queue_item::QueueItemId;
    use soma_id::resolved_target::ResolvedTarget;
    use soma_language::command_id::CommandId;
    use soma_mux::window::flags::PaneFlags;
    use soma_mux::window::windows::Windows;
    use soma_queue::queue_item::ItemLifecycle;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_state::QueueState;
    use soma_server::event_dispatch::SinkExecutor;
    use soma_server::server_borrow::ServerBorrow;
    use soma_server::server_io::ServerIo;
    use soma_server::{custom_layout, event_dispatch, pane_create, session_links};
    use soma_test_harness::local_runtime::run_local as run_role;

    use crate::table::registration;
    use crate::test_fixtures;
    use crate::test_fixtures::root::{clients, split_window};
    use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading, mock};

    /// One observed notice: event name, the payload pane's fixture index (3 for a pane the command created)
    /// and the window size at dispatch.
    type Observation = String;

    static EXECUTOR: Executor = Executor::new(
        |id, command, context| match id {
            CommandId::KillServer => mock::command(id, command, context),
            _ => mock::handler(id, command, context),
        },
        mock::continuation,
        mock::prompt_input,
    )
    .with_async(registration::async_command);
    static SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        event_dispatch::hook_event,
        event_dispatch::hook_monitor,
        observe_layout,
    );

    fn observe_layout(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
        let state = server
            .clients()
            .queue()
            .with_item(item, |item| Rc::clone(item.state()));
        let window = state
            .current_target()
            .window
            .unwrap();
        let pane = notification
            .data()
            .pane_key(b"pane")
            .map(|pane| {
                let key = format!("{pane:?}");
                let formats = state.formats();
                formats
                    .get(key.as_bytes())
                    .map_or(3, |index| {
                        str::from_utf8(index)
                            .unwrap()
                            .parse::<usize>()
                            .unwrap()
                    })
            });
        let size = server
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window)
                    .unwrap()
                    .size()
            });
        let event = str::from_utf8(notification.name()).unwrap();
        test_fixtures::record_trace(&state, &observation(event, pane, size));
    }

    fn observation(event: &str, pane: Option<usize>, size: Size) -> Observation {
        format!("{event} {pane:?} {}x{}", size.width, size.height)
    }

    /// What setup and action closures work on: session `wit`, its only window and its three panes.
    struct Fixture<'a> {
        core: &'a CommandFixture,
        window: WindowKey,
        panes: [PaneKey; 3],
        session: SessionKey,
    }

    const LAYOUT_EVENTS: &[&str] = &["pane-resized", "window-layout-changed", "window-resized"];

    /// What one command left behind: its notices in dispatch order, the final window size and preset history.
    #[derive(Debug, PartialEq)]
    struct Witness {
        trace: Vec<Observation>,
        size: Size,
        last_layout: Option<usize>,
    }

    fn size(width: u32, height: u32) -> Size {
        Size {
            width,
            height,
        }
    }

    /// Runs one queued command against session `wit`, whose only window holds three tiled panes laid out
    /// 40/20/19 columns wide, recording `pane-resized`, `window-layout-changed` and `window-resized`.
    fn witness(layout: &'static [u8], height: u32, command: &'static str) -> Witness {
        observe(layout, height, LAYOUT_EVENTS, |_| {}, queued(command))
    }

    /// Queues one command on the global queue and runs it.
    fn queued(command: &'static str) -> impl FnOnce(&Fixture<'_>, &mut ServerIo<'_>) {
        move |fixture, io| {
            let list = parser::entry::parse(
                fixture
                    .core
                    .command_borrow(),
                command.as_bytes(),
                None,
            )
            .unwrap();
            let clients = fixture
                .core
                .client_borrow();
            clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            assert_eq!(
                cmdq_next(
                    fixture
                        .core
                        .command_borrow(),
                    None,
                    io
                ),
                1
            );
        }
    }

    /// Lays three panes out in `layout`, links the window into session `wit`, runs `setup` unobserved, then
    /// runs `action` while recording `events` in dispatch order.
    fn observe(
        layout: &'static [u8],
        height: u32,
        events: &'static [&'static str],
        setup: impl FnOnce(&Fixture<'_>) + 'static,
        action: impl FnOnce(&Fixture<'_>, &mut ServerIo<'_>) + 'static,
    ) -> Witness {
        run_role(|| async move {
            // Given
            let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, left, right) = split_window(&core, 81, height);
            let server = core.server_borrow();
            let third = pane_create::add_pane(server, window, Some(right), 0, Default::default());
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(left));
                });
            custom_layout::apply_custom_layout(server, window, layout).unwrap();
            let session = clients::session(&core, b"wit");
            let link = session_links::attach(server, session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
            let panes = [left, right, third];
            let fixture = Fixture {
                core: &core,
                window,
                panes,
                session,
            };
            setup(&fixture);
            let trace = Rc::new(QueueState::default());
            trace.set_current(ResolvedTarget {
                window: Some(window),
                ..ResolvedTarget::EMPTY
            });
            for (index, pane) in panes
                .iter()
                .enumerate()
            {
                trace.add_format(format!("{pane:?}").as_bytes(), |value| {
                    value.bytes(
                        index
                            .to_string()
                            .as_bytes(),
                    )
                });
            }
            let observer = clients::register_test_client(&core, b"layout-observer");
            let waiting = test_fixtures::waiting_command(core.command_borrow(), Some(observer));
            let item = waiting.item;
            let observer_state = core
                .client_borrow()
                .queue()
                .with_item(item, |item| Rc::clone(item.state()));
            observer_state.set_current(trace.current_target());
            observer_state.add_format_entries(
                trace
                    .formats()
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
            let mut sinks = Vec::new();
            for &event in events {
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(event.as_bytes(), SinkKind::WaitFor(item));
                sinks.push(sink);
            }
            let mut driver = IoFixture::start(owner).unwrap();
            // When the observer is the configuration client, loading already fires its item; either way it ends up waiting.
            finish_loading(core.command_borrow(), &mut driver.io_context());
            cmdq_next(core.command_borrow(), Some(observer), &mut driver.io_context());
            let is_observer_waiting = core
                .client_borrow()
                .queue()
                .with_item(item, |item| item.lifecycle())
                == ItemLifecycle::Waiting;
            assert!(is_observer_waiting, "the observer item must hold its queue while events are recorded");

            // When
            action(&fixture, &mut driver.io_context());

            // Then
            let (size, last_layout) = core
                .mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    (window.size(), window.last_layout())
                });
            for sink in sinks {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
            assert!(
                !waiting
                    .release
                    .is_abandoned()
            );
            waiting
                .release
                .complete(());
            // Production event hooks may have queued continuations behind the observer.
            cmdq_next(core.command_borrow(), Some(observer), &mut driver.io_context());
            assert_eq!(cmdq_next(core.command_borrow(), Some(observer), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
            Witness {
                trace: test_fixtures::queue_trace(&observer_state),
                size,
                last_layout,
            }
        })
        .unwrap()
    }

    const TALL: &[u8] = b"c412,81x24,0,0{40x24,0,0,20x24,41,0,19x24,62,0}";
    const SHORT: &[u8] = b"fbbb,81x4,0,0{40x4,0,0,20x4,41,0,19x4,62,0}";

    fn resized(pane: usize, window: Size) -> Observation {
        observation("pane-resized", Some(pane), window)
    }

    fn layout_changed(window: Size) -> Observation {
        observation("window-layout-changed", None, window)
    }

    /// C `layout_close_pane()`: the neighbour taking the space resizes, then one layout notice follows.
    #[test]
    fn kill_pane_resizes_survivors_before_one_layout_notice() {
        let tall = size(81, 24);
        let witness = witness(TALL, 24, "kill-pane -t wit:0.1");
        assert_eq!(
            witness,
            Witness {
                trace: vec![resized(2, tall), layout_changed(tall)],
                size: tall,
                last_layout: None,
            }
        );
    }

    /// C `layout_set_select()`: arrange, fix panes, resize the window to the arranged root, notify, then the
    /// command's own notice; the selected preset is recorded.
    #[test]
    fn select_layout_preset_grows_the_window_and_records_history() {
        let (short, grown) = (size(81, 4), size(81, 5));
        let witness = witness(SHORT, 4, "select-layout -t wit:0 even-vertical");
        assert_eq!(
            witness,
            Witness {
                trace: vec![
                    resized(0, short),
                    resized(1, short),
                    resized(2, short),
                    layout_changed(grown),
                    layout_changed(grown),
                ],
                size: grown,
                last_layout: Some(1),
            }
        );
    }

    /// `next-layout` without history selects the first preset through the same publication order.
    #[test]
    fn next_layout_starts_at_the_first_preset() {
        let tall = size(81, 24);
        let witness = witness(TALL, 24, "next-layout -t wit:0");
        assert_eq!(
            witness,
            Witness {
                trace: vec![
                    resized(0, tall),
                    resized(1, tall),
                    resized(2, tall),
                    layout_changed(tall),
                    layout_changed(tall),
                ],
                size: tall,
                last_layout: Some(0),
            }
        );
    }

    /// C `layout_resize_pane()` via `resize-pane -L`: both sides of the border resize, then the layout
    /// function's notice precedes the command's.
    #[test]
    fn resize_pane_left_resizes_neighbours_before_one_layout_notice() {
        let tall = size(81, 24);
        let witness = witness(TALL, 24, "resize-pane -t wit:0.1 -L 3");
        assert_eq!(
            witness,
            Witness {
                trace: vec![resized(1, tall), resized(2, tall), layout_changed(tall), layout_changed(tall)],
                size: tall,
                last_layout: None,
            }
        );
    }

    /// C `layout_resize_pane_to()` via `resize-pane -x`: the absolute size goes through the same resize path.
    #[test]
    fn resize_pane_to_width_resizes_neighbours_before_one_layout_notice() {
        let tall = size(81, 24);
        let witness = witness(TALL, 24, "resize-pane -t wit:0.1 -x 10");
        assert_eq!(
            witness,
            Witness {
                trace: vec![resized(1, tall), resized(2, tall), layout_changed(tall), layout_changed(tall)],
                size: tall,
                last_layout: None,
            }
        );
    }

    /// C `resize_window()` via `resize-window -x`: the layout resizes every pane at the old window size, then
    /// the window commits its new size before `window-layout-changed` and `window-resized`.
    #[test]
    fn resize_window_resizes_panes_before_layout_and_window_notices() {
        let (tall, wide) = (size(81, 24), size(91, 24));
        let witness = witness(TALL, 24, "resize-window -t wit:0 -x 91");
        assert_eq!(
            witness,
            Witness {
                trace: vec![
                    resized(0, tall),
                    resized(1, tall),
                    resized(2, tall),
                    layout_changed(wide),
                    observation("window-resized", None, wide),
                ],
                size: wide,
                last_layout: None,
            }
        );
    }

    /// C `layout_spread_out()` sends no notice itself; only `select-layout -E` notifies after the fix.
    #[test]
    fn spread_out_resizes_panes_before_the_command_notice() {
        let tall = size(81, 24);
        let witness = witness(TALL, 24, "select-layout -t wit:0.1 -E");
        assert_eq!(
            witness,
            Witness {
                trace: vec![resized(0, tall), resized(1, tall), resized(2, tall), layout_changed(tall)],
                size: tall,
                last_layout: None,
            }
        );
    }

    mod selection_and_zoom {
        use soma_server::window_zoom;

        use super::*;

        /// Two tiled panes 40 columns wide and pane 2 floating 18x6 at (4, 2); pane 0 is active.
        const FLOAT: &[u8] = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1},{"t":"p","w":18,"h":6,"x":4,"y":2,"i":2,"z":0}]}}"#;
        /// As [`FLOAT`], but tiled pane 0 is one column wide, leaving no room to split it horizontally.
        const NARROW: &[u8] = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":1,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":79,"h":24,"x":2,"y":0,"i":1},{"t":"p","w":18,"h":6,"x":4,"y":2,"i":2,"z":0}]}}"#;

        const EVENTS: &[&str] = &[
            "pane-focus-out",
            "pane-focus-in",
            "window-pane-changed",
            "pane-resized",
            "window-zoomed",
            "window-unzoomed",
            "window-layout-changed",
        ];

        const TALL_SIZE: Size = Size {
            width: 81,
            height: 24,
        };

        fn seen(event: &'static str, pane: Option<usize>) -> Observation {
            observation(event, pane, TALL_SIZE)
        }

        fn unchanged_window(trace: Vec<Observation>) -> Witness {
            Witness {
                trace,
                size: TALL_SIZE,
                last_layout: None,
            }
        }

        fn zoom(fixture: &Fixture<'_>, pane: usize) {
            assert!(window_zoom::zoom(
                fixture
                    .core
                    .server_borrow(),
                fixture.panes[pane]
            ));
        }

        /// Makes floating pane 2 stay above a later zoom, as `new-pane -A` would.
        fn float_over_zoom(fixture: &Fixture<'_>) {
            fixture
                .core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.panes[2])
                        .unwrap()
                        .insert_flags(PaneFlags::FLOATOVERZOOM)
                });
        }

        /// Zooms tiled pane 0 with floating pane 2 kept above it and active.
        fn zoom_under_active_float(fixture: &Fixture<'_>) {
            float_over_zoom(fixture);
            zoom(fixture, 0);
            fixture
                .core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(fixture.window)
                        .unwrap()
                        .set_active(Some(fixture.panes[2]));
                });
        }

        /// C `window_set_active_pane()` with focus-events: the old pane loses and the new pane gains focus
        /// before `window-pane-changed`.
        #[test]
        fn select_pane_moves_focus_before_the_pane_changed_notice() {
            use crate::test_fixtures::root::clients;
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |fixture| {
                    let core = fixture.core;
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_number(b"focus-events", 1);
                    clients::register_test_client_with_flags_and_session(
                        core,
                        b"focused",
                        ClientFlags::FOCUSED,
                        Some(fixture.session),
                    );
                    core.mux_borrow()
                        .with_registry_mut(|registry| {
                            registry
                                .session_mut(fixture.session)
                                .unwrap()
                                .note_attached_client();
                            registry
                                .pane_mut(fixture.panes[0])
                                .unwrap()
                                .insert_flags(PaneFlags::FOCUSED);
                        });
                },
                queued("select-pane -t wit:0.1"),
            );
            assert_eq!(
                witness,
                unchanged_window(vec![
                    seen("pane-focus-out", Some(0)),
                    seen("pane-focus-in", Some(1)),
                    seen("window-pane-changed", Some(1)),
                ])
            );
        }

        /// A malformed request must leave the overlay's current zoom intact without any notices.
        fn geometry_error_trace(command: &'static str) -> Witness {
            observe(FLOAT, 24, EVENTS, zoom_under_active_float, move |fixture, io| {
                queued(command)(fixture, io);
                assert!(
                    Windows::new(
                        fixture
                            .core
                            .mux_borrow()
                    )
                    .is_zoomed(fixture.window)
                );
                assert_eq!(
                    Windows::new(
                        fixture
                            .core
                            .mux_borrow()
                    )
                    .zoomed_pane(fixture.window),
                    Some(fixture.panes[0])
                );
            })
        }

        /// layout_get_tiled_cell() rejects invalid sizes before pushing an overlay's saved zoom.
        #[test]
        fn split_geometry_errors_precede_zoom_policy() {
            assert_eq!(geometry_error_trace("new-pane -L -l invalid -t wit:0.0"), unchanged_window(Vec::new()));
        }

        /// layout_get_floating_cell() uses the same boundary for invalid floating placement.
        #[test]
        fn floating_geometry_errors_precede_zoom_policy() {
            assert_eq!(geometry_error_trace("new-pane -x invalid -t wit:0.0"), unchanged_window(Vec::new()));
        }

        /// Selecting a pane hidden by zoom unzooms first: restored panes resize, then the unzoom and layout
        /// notices, and only then the selection's `window-pane-changed`.
        fn hidden_selection_trace() -> Witness {
            unchanged_window(vec![
                seen("pane-resized", Some(0)),
                seen("window-unzoomed", None),
                seen("window-layout-changed", None),
                seen("window-pane-changed", Some(1)),
            ])
        }

        /// `select-pane` on a pane hidden by zoom pushes the zoom first, with the same order.
        #[test]
        fn select_pane_on_a_hidden_pane_unzooms_before_the_selection() {
            let witness =
                observe(TALL, 24, EVENTS, |fixture| zoom(fixture, 0), queued("select-pane -t wit:0.1"));
            assert_eq!(witness, hidden_selection_trace());
        }

        fn zoom_trace() -> Witness {
            unchanged_window(vec![
                seen("window-pane-changed", Some(1)),
                seen("pane-resized", Some(1)),
                seen("window-zoomed", None),
                seen("window-layout-changed", None),
            ])
        }

        /// C `window_zoom()` via `resize-pane -Z`: the target is selected, `layout_init()` resizes it, then
        /// `window-zoomed` precedes `window-layout-changed`.
        #[test]
        fn zoom_resizes_the_target_before_the_zoom_and_layout_notices() {
            let witness = observe(TALL, 24, EVENTS, |_| {}, queued("resize-pane -Z -t wit:0.1"));
            assert_eq!(witness, zoom_trace());
        }

        /// A float kept above the zoom is reassigned without changing its size or the notice order.
        #[test]
        fn zoom_reassigns_a_float_over_zoom_without_resizing_it() {
            let witness = observe(FLOAT, 24, EVENTS, float_over_zoom, queued("resize-pane -Z -t wit:0.1"));
            assert_eq!(witness, zoom_trace());
        }

        /// C `window_unzoom()` via `resize-pane -Z`: restored panes resize before `window-unzoomed`, then
        /// `window-layout-changed`.
        #[test]
        fn unzoom_resizes_restored_panes_before_the_unzoom_and_layout_notices() {
            let witness =
                observe(TALL, 24, EVENTS, |fixture| zoom(fixture, 0), queued("resize-pane -Z -t wit:0.0"));
            assert_eq!(
                witness,
                unchanged_window(vec![
                    seen("pane-resized", Some(0)),
                    seen("window-unzoomed", None),
                    seen("window-layout-changed", None),
                ])
            );
        }

        /// Unzooming pane 0: it shrinks back to its tiled cell before the notices.
        fn unzoom_trace() -> Vec<Observation> {
            vec![
                seen("pane-resized", Some(0)),
                seen("window-unzoomed", None),
                seen("window-layout-changed", None),
            ]
        }

        /// Splitting pane 0 in two: both halves resize, then the spawn's layout notice.
        fn split_trace() -> Vec<Observation> {
            vec![
                seen("pane-resized", Some(0)),
                seen("pane-resized", Some(3)),
                seen("window-layout-changed", None),
            ]
        }

        /// Zooming pane 0 again after the split.
        fn rezoom_trace() -> Vec<Observation> {
            vec![seen("pane-resized", Some(0)), seen("window-zoomed", None), seen("window-layout-changed", None)]
        }

        /// `split-window` in a zoomed window unzooms for the split and, without `-Z`, stays unzoomed.
        #[test]
        fn split_in_a_zoomed_window_stays_unzoomed_without_z() {
            let witness =
                observe(TALL, 24, EVENTS, |fixture| zoom(fixture, 0), queued("split-window -d -E -t wit:0.0"));
            let mut trace = unzoom_trace();
            trace.extend(split_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// `split-window -Z` zooms again after the split.
        #[test]
        fn split_with_z_zooms_again_after_the_split() {
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |fixture| zoom(fixture, 0),
                queued("split-window -d -E -Z -t wit:0.0"),
            );
            let mut trace = unzoom_trace();
            // The new pane is spawned for the coming zoom, so only pane 0 resizes for the split.
            trace.extend([seen("pane-resized", Some(0)), seen("window-layout-changed", None)]);
            trace.extend(rezoom_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// With an active float above the zoom, `split-window` keeps the zoom: it is pushed for the split and
        /// popped afterwards.
        #[test]
        fn split_under_an_active_float_over_zoom_keeps_the_zoom() {
            let witness =
                observe(FLOAT, 24, EVENTS, zoom_under_active_float, queued("split-window -d -E -t wit:0.0"));
            let mut trace = unzoom_trace();
            trace.extend(split_trace());
            trace.extend(rezoom_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// A split refused for lack of space still restores a zoom kept by an active float.
        #[test]
        fn refused_split_under_an_active_float_over_zoom_restores_the_zoom() {
            let witness =
                observe(NARROW, 24, EVENTS, zoom_under_active_float, queued("split-window -h -d -E -t wit:0.0"));
            let mut trace = unzoom_trace();
            trace.extend(rezoom_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// A floating `new-pane` in a zoomed window unzooms and stays unzoomed.
        #[test]
        fn new_float_in_a_zoomed_window_stays_unzoomed() {
            let witness =
                observe(TALL, 24, EVENTS, |fixture| zoom(fixture, 0), queued("new-pane -d -E -t wit:0.0"));
            let mut trace = unzoom_trace();
            trace.extend(new_float_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// `new-pane -A` floats over the zoom, so the zoom is pushed and popped around it.
        #[test]
        fn new_float_over_zoom_keeps_the_zoom() {
            let witness =
                observe(TALL, 24, EVENTS, |fixture| zoom(fixture, 0), queued("new-pane -A -d -E -t wit:0.0"));
            let mut trace = unzoom_trace();
            trace.extend(new_float_trace());
            trace.extend(rezoom_trace());
            assert_eq!(witness, unchanged_window(trace));
        }

        /// The new float alone resizes, then the spawn's layout notice.
        fn new_float_trace() -> Vec<Observation> {
            vec![seen("pane-resized", Some(3)), seen("window-layout-changed", None)]
        }

        /// A split refused for lack of space leaves an ordinary zoom undone.
        #[test]
        fn refused_split_leaves_an_ordinary_zoom_undone() {
            let witness = observe(
                NARROW,
                24,
                EVENTS,
                |fixture| zoom(fixture, 0),
                queued("split-window -h -d -E -t wit:0.0"),
            );
            assert_eq!(witness, unchanged_window(unzoom_trace()));
        }
    }
}
