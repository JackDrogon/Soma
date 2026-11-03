use std::sync::Arc;

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CommandFailure, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_command::wait::wait_channels::WaitChannels;
use soma_error::error::{CommandError, Error, EventsError, Result};
use soma_events::event_registry::SinkKind;
use soma_events::events::Events;
use soma_events::hooks::hooks::hooks_valid_event_name;
use soma_language::args::Args;
use soma_server::wait_release;
use soma_turn::completion::Completion;

/// Short-lived view of one parsed wait-for invocation from `cmd-wait-for.c`.
/// Borrows its execution context and arguments only during dispatch; registrations
/// remain owned by wait state, and no state borrow spans queue or sink effects.
struct WaitCommand<'a, 'ctx, 'root> {
    ctx: &'a CmdCtx<'ctx, 'root>,
    arguments: &'a Args,
}

impl WaitCommand<'_, '_, '_> {
    /// Port of `cmd_wait_for_event()`: validates the event before list/wake dispatch.
    /// Otherwise requires an invoking client, registers its sink before its waiter
    /// metadata and returns a receiver; invalid names or clientless waits are reported errors.
    fn event(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let arguments = self.arguments;
        let filter = arguments.get(b'F');

        if !hooks_valid_event_name(name) {
            let error = Error::from(EventsError::EventInvalid {
                name: BString::from(name),
            });
            ctx.report(&error);
            return Err(error);
        }

        if arguments.flag_count(b'l') != 0 {
            return self.event_list(name);
        }

        if arguments.flag_count(b'w') != 0 {
            return self.event_wake(name);
        }

        let client = ctx.client_key();
        if client.is_none() {
            let error = Error::from(CommandError::WaitChannelWaitUnavailable);
            ctx.report(&error);
            return Err(error);
        }

        let owned_name = BString::from(name);
        let filter = filter.map(|filter| {
            let bytes: &[u8] = filter.as_ref();
            Arc::from(bytes)
        });
        let item = ctx.item_id();
        let command = ctx.command_borrow();

        let sink = Events::new(
            command
                .ui()
                .events()
                .dispatch(),
        )
        .add_sink(name, SinkKind::WaitFor(item));
        let receiver = command
            .server()
            .wait()
            .with_records_mut(|state| {
                let is_verbose = arguments.flag_count(b'v') != 0;
                state.push_event_waiter(item, sink, owned_name, filter, is_verbose)
            });
        Ok(Some(receiver))
    }

    /// Port of `cmd_wait_for_event_list()`: prints matching event clients in
    /// registration order after snapshotting their items; no matches still succeed.
    fn event_list(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let command = ctx.command_borrow();
        let items = command
            .server()
            .wait()
            .with_records_mut(|state| state.event_waiters(name));

        for item in items {
            let client_name = CommandQueues::new(command)
                .item(item)
                .client_name();
            ctx.print_fmt(|message| message.bytes(&client_name));
        }
        Ok(None)
    }

    /// Port of `cmd_wait_for_event_wake()`: requires a parsed `-w` value and wakes
    /// the first matching event client, sending completion before removing its sink.
    /// Unlike regular wake, a missing waiter is reported and returned as an error.
    fn event_wake(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let command = ctx.command_borrow();
        let arguments = self.arguments;
        let client_name = arguments
            .get(b'w')
            .expect("-w has a value");
        let items = command
            .server()
            .wait()
            .with_records_mut(|state| state.event_waiters(name));

        for item in items {
            let waiting_client_name = CommandQueues::new(command)
                .item(item)
                .client_name();

            if waiting_client_name.as_slice() == client_name {
                wait_release::wake_event_waiter(command.server(), item);
                return Ok(None);
            }
        }

        let error = Error::from(CommandError::WaitChannelWaiterMissing {
            name: BString::from(client_name),
        });
        ctx.report(&error);
        Err(error)
    }

    /// Port of `cmd_wait_for_list()`: prints ordinary waiters then lockers, both FIFO,
    /// after ending the state borrow. Missing channels produce no output and succeed.
    fn list(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let command = ctx.command_borrow();
        let items = command
            .server()
            .wait()
            .with_records_mut(|state| state.waiting_items(name));

        for item in items {
            let client_name = CommandQueues::new(command)
                .item(item)
                .client_name();
            ctx.print_fmt(|message| message.bytes(&client_name));
        }
        Ok(None)
    }

    /// Port of `cmd_wait_for_wake()`: requires a parsed `-w` value and searches
    /// ordinary waiters before lockers. Detaches the first match before sending completion;
    /// unlike event wake, no match silently succeeds.
    fn wake(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let arguments = self.arguments;
        let command = ctx.command_borrow();
        let client_name = arguments
            .get(b'w')
            .expect("-w has a value");
        let items = command
            .server()
            .wait()
            .with_records_mut(|state| state.waiting_items(name));

        for item in items {
            let waiting_client_name = CommandQueues::new(command)
                .item(item)
                .client_name();

            if waiting_client_name.as_slice() == client_name {
                let waiter = command
                    .server()
                    .wait()
                    .with_records_mut(|state| state.wake(name, item));
                waiter.complete();
                break;
            }
        }
        Ok(None)
    }

    /// Port of `cmd_wait_for_signal()`: resumes ordinary waiters FIFO or remembers
    /// a pending signal. Lockers are unaffected; queue effects follow the state borrow.
    fn signal(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        WaitChannels::new(
            self.ctx
                .command_borrow(),
        )
        .signal(name);
        Ok(None)
    }

    /// Port of `cmd_wait_for_wait()`: reports an error without an invoking client.
    /// Otherwise consumes a remembered signal or queues a sender and returns its receiver.
    fn wait(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let client = ctx.client_key();
        if client.is_none() {
            let error = Error::from(CommandError::WaitChannelWaitUnavailable);
            ctx.report(&error);
            return Err(error);
        }

        let command = ctx.command_borrow();
        Ok(command
            .server()
            .wait()
            .with_records_mut(|state| state.wait(name, ctx.item_id())))
    }

    /// Port of `cmd_wait_for_lock()`: reports an error without an invoking client.
    /// Otherwise acquires a free lock or queues a sender as a FIFO locker and returns its receiver.
    fn lock(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        let client = ctx.client_key();
        if client.is_none() {
            let error = Error::from(CommandError::WaitChannelLockUnavailable);
            ctx.report(&error);
            return Err(error);
        }

        let command = ctx.command_borrow();
        Ok(command
            .server()
            .wait()
            .with_records_mut(|state| state.lock(name, ctx.item_id())))
    }

    /// Port of `cmd_wait_for_unlock()`: transfers the held lock to the oldest locker
    /// or releases it, then sends completion outside the state borrow.
    /// Missing or unlocked channels are reported and returned as errors.
    fn unlock(&self, name: &[u8]) -> Result<Option<Completion<()>>> {
        let ctx = self.ctx;
        if let Err(error) = WaitChannels::new(ctx.command_borrow()).unlock(name) {
            ctx.report(&error);
            return Err(error);
        }

        Ok(None)
    }
}

/// Opens the wait source inside the block; only a pending source releases the block.
pub(crate) const WAIT_FOR: CmdAsync = |cx| Box::pin(wait_for(cx));

/// Event callbacks retain printing and filtering at event time; this command only awaits completion.
async fn wait_for(cx: CmdCx) -> CommandResult {
    let receiver = cx
        .step(prepare)
        .await
        .map_err(CommandFailure::Reported)?;

    if let Some(receiver) = receiver {
        // A dropped sender also releases the wait, including when domain state is discarded.
        let _ = cx
            .wait(receiver)
            .await;
    }

    Ok(())
}

/// Port of `cmd_wait_for_exec()`: dispatches a parsed name in flag priority order.
/// Event mode precedes regular list, wake, signal, lock, unlock and default wait.
fn prepare(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
    let arguments = ctx
        .command()
        .args();
    let name = arguments
        .string(0)
        .expect("wait-for requires one name");
    let wait = WaitCommand {
        ctx,
        arguments,
    };

    if arguments.flag_count(b'E') != 0 {
        return wait.event(name);
    }

    if arguments.flag_count(b'l') != 0 {
        return wait.list(name);
    }

    if arguments.flag_count(b'w') != 0 {
        return wait.wake(name);
    }

    if arguments.flag_count(b'S') != 0 {
        return wait.signal(name);
    }

    if arguments.flag_count(b'L') != 0 {
        return wait.lock(name);
    }

    if arguments.flag_count(b'U') != 0 {
        return wait.unlock(name);
    }

    wait.wait(name)
}

#[cfg(test)]
mod tests {
    mod event_output {
        use std::rc::Rc;

        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_format::format_borrow;
        use soma_id::model_key::{ClientKey, PaneKey};
        use soma_id::queue_item::QueueItemId;
        use soma_queue::queue_item::ItemLifecycle;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;
        use soma_server::event_dispatch::{self, SinkExecutor, fire};
        use soma_server::pane_mode::reset_pane;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{layout_fix, wait_release};
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::{count_calls, record_call};
        use crate::table;
        use crate::test_fixtures::root::clients::register_test_client_with_session;
        use crate::test_fixtures::{CommandFixture, IoFixture, config_cause_target, initialize_options};

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_mode_order,
            event_dispatch::hook_monitor,
            |server, notification, item| {
                if server
                    .wait()
                    .with_records_mut(|state| state.event_waiter_options(item))
                    .is_some()
                {
                    event_dispatch::wait_for(server, notification, item);
                } else {
                    observe_output(server, notification);
                }
            },
        );

        fn observer_kind(core: &CommandFixture) -> SinkKind {
            use crate::test_fixtures;
            let item = test_fixtures::empty_command(core.client_borrow())
                .into_inner()
                .pop_front()
                .unwrap();
            SinkKind::WaitFor(item.id())
        }

        /// Records synchronous delivery in fixture-owned options, never in a callback capture.
        fn trace(server: ServerBorrow<'_>, name: &[u8]) {
            let mut value = server
                .clients()
                .options()
                .at(OptionOwner::Global)
                .string(b"@trace")
                .to_vec();
            value.extend_from_slice(name);
            value.push(b' ');
            server
                .mux()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@trace", value, false);
        }

        /// Observes real entry/exit notifications and reenters only at the original delivery point.
        fn observe_mode_order(server: ServerBorrow<'_>, notification: &Notification) {
            use soma_client::client_flags::ClientFlags;
            use soma_emulator::pane_screens::ScreenFlags;
            use soma_mux::window::flags::PaneFlags;
            use soma_ui::mode::copy::mode::WINDOW_VIEW_MODE;
            use soma_ui::mode::modes::Modes;

            let name = notification.name();
            if !matches!(
                name,
                b"pane-resized"
                    | b"pane-mode-entered"
                    | b"pane-mode-exited"
                    | b"pane-mode-changed"
                    | b"@inside"
                    | b"@nested"
            ) {
                event_dispatch::hook_event(server, notification);
                return;
            }
            let scenario = server
                .clients()
                .options()
                .at(OptionOwner::Global)
                .string(b"@scenario");
            let (client, pane) = scene_target(server);
            let mux = server.mux();
            if scenario == b"replacement" {
                let view = Modes::new(server.ui()).is_current(pane, &WINDOW_VIEW_MODE);
                trace(server, name);
                trace(server, if view { b"view" } else { b"base" });
                return;
            }
            if name == b"@inside" {
                trace(server, b"inside");
                return;
            }
            if name == b"@nested" {
                let window_line = mux.with_registry(|models| {
                    let window = models
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    format!(
                        "z_window={}",
                        models
                            .window(window)
                            .unwrap()
                            .id()
                    )
                    .into_bytes()
                });
                assert_eq!(
                    lines(server.formats(), pane, 3),
                    [b"a_first=one".to_vec(), b"event=@nested".to_vec(), window_line]
                );
                assert!(
                    server
                        .wait()
                        .with_records_mut(|state| state
                            .event_waiters(name)
                            .is_empty()),
                    "filter read the renamed window after printing"
                );
                let item = server
                    .clients()
                    .queue()
                    .with_queue(QueueOwner::Client(client), |queue| queue.current())
                    .unwrap();
                assert_eq!(
                    server
                        .clients()
                        .queue()
                        .with_item(item, |item| item.lifecycle()),
                    ItemLifecycle::Waiting
                );
                trace(server, b"later-sink");
                return;
            }
            assert!(Modes::new(server.ui()).is_current(pane, &WINDOW_VIEW_MODE));
            let window = mux.with_registry(|models| {
                let owner = models
                    .pane(pane)
                    .unwrap();
                assert!(
                    owner
                        .flags()
                        .contains(PaneFlags::CHANGED)
                );
                owner
                    .window_key()
                    .unwrap()
            });
            assert!(
                mux.screens()
                    .flags(pane)
                    .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
            );
            assert_eq!(lines(server.formats(), pane, 1)[0], b"", "first append follows all entry notifications");
            let flags = server
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                });
            if name == b"pane-resized" {
                assert!(!flags.intersects(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS));
            } else {
                assert!(flags.contains(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS));
            }
            trace(server, name);
            if name == b"pane-mode-entered" {
                mux.with_registry_mut(|models| {
                    models
                        .window_mut(window)
                        .unwrap()
                        .rename(
                            b"changed"
                                .as_slice()
                                .into(),
                        )
                });
                fire(server, Notification::custom(b"@inside", NotificationData::new()));
                trace(server, b"entered-return");
            }
        }

        fn observe_output(server: ServerBorrow<'_>, notification: &Notification) {
            let name = notification.name();
            let clients = server.clients();
            let (client, pane) = scene_target(server);
            if name == b"@output" {
                let item = server
                    .wait()
                    .with_records_mut(|state| state.event_waiters(name)[0]);
                assert_eq!(
                    lines(server.formats(), pane, 3),
                    [b"a_first=first".to_vec(), b"event=@output".to_vec(), b"z_last=done".to_vec()]
                );
                assert_eq!(
                    clients
                        .queue()
                        .with_item(item, |item| item.lifecycle()),
                    ItemLifecycle::Waiting
                );
            } else if name == b"@hook-output" {
                let item = clients
                    .queue()
                    .with_queue(QueueOwner::Client(client), |queue| queue.current())
                    .unwrap();
                assert_eq!(lines(server.formats(), pane, 1)[0], b"event=@hook-output");
                assert_eq!(
                    clients
                        .queue()
                        .with_item(item, |item| item.lifecycle()),
                    ItemLifecycle::Waiting
                );
                assert_eq!(
                    server
                        .mux()
                        .globals()
                        .global_environment()
                        .borrow()
                        .find(b"WAIT_HOOK_ORDER")
                        .unwrap()
                        .value(),
                    Some(
                        b"visible"
                            .as_slice()
                            .into()
                    )
                );
                clients
                    .options()
                    .at(OptionOwner::Global)
                    .with_entry(b"@not-yet", |entry| assert!(entry.is_none()));
            } else {
                event_dispatch::hook_event(server, notification);
                return;
            }
            record_call(server, b"@observed");
        }

        /// Resolves the attached scene without retaining model or client borrows across callbacks.
        fn scene_target(server: ServerBorrow<'_>) -> (ClientKey, PaneKey) {
            server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients
                        .first_client()
                        .unwrap();
                    let session = models
                        .session(
                            client
                                .session_key()
                                .unwrap(),
                        )
                        .unwrap();
                    let link = models
                        .winlink(
                            session
                                .current_key()
                                .unwrap(),
                        )
                        .unwrap();
                    (
                        client
                            .key()
                            .unwrap(),
                        models
                            .window(
                                link.window_key()
                                    .unwrap(),
                            )
                            .unwrap()
                            .active_key()
                            .unwrap(),
                    )
                })
        }

        fn with_client(run: impl FnOnce(&CommandFixture, ClientKey, PaneKey, &mut IoFixture)) {
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&table::EXECUTOR, &SINKS));
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
                core.mux_borrow()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@observed", b"0", false);
                let (session, pane) = config_cause_target(core.server_borrow(), b"event-output");
                let window = core
                    .mux_borrow()
                    .with_registry(|models| {
                        models
                            .pane(pane)
                            .unwrap()
                            .window_key()
                            .unwrap()
                    });
                layout_fix::init(core.server_borrow(), window, pane);
                let client = register_test_client_with_session(&core, b"event-client", session);
                let mut driver = IoFixture::start(owner).unwrap();
                run(&core, client, pane, &mut driver);
                wait_release::flush(core.server_borrow());
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context());
                reset_pane(core.server_borrow(), pane);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        fn wait(
            core: &CommandFixture,
            client: ClientKey,
            driver: &mut IoFixture,
            command: &[u8],
        ) -> QueueItemId {
            let commands = parser::entry::parse(core.command_borrow(), command, None).unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(commands, None));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            assert_eq!(
                core.client_borrow()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Waiting
            );
            item
        }

        /// Rows not written yet read as empty, as C `window_copy_get_line` returns no text for them.
        fn lines(formats: format_borrow::FormatBorrow<'_>, pane: PaneKey, count: u32) -> Vec<Vec<u8>> {
            (0..count)
                .map(|row| {
                    let line = formats
                        .presentation()
                        .copy_line(pane, row);
                    match line {
                        Some(line) => line.to_vec(),
                        None => Vec::new(),
                    }
                })
                .collect()
        }

        #[test]
        fn verbose_false_filter_prints_every_public_field_and_keeps_waiting() {
            with_client(|core, client, pane, driver| {
                let item = wait(core, client, driver, b"wait-for -v -E -F 0 @output");
                let mut payload = NotificationData::new();
                payload.set(b"z_last", b"done");
                payload.set(b"a_first", b"first");
                payload.set(b"_private", b"hidden");
                payload.set_queue_item(item);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"@output", observer_kind(core));
                fire(core.server_borrow(), Notification::custom(b"@output", payload));
                fire(core.server_borrow(), Notification::custom(b"@output", NotificationData::new()));
                assert_eq!(
                    count_calls(core.server_borrow(), b"@observed"),
                    2,
                    "false filter keeps the registered sink"
                );
                assert_eq!(lines(core.format_borrow(), pane, 4)[3], b"event=@output");
            });
        }

        #[test]
        fn nested_view_entry_finishes_before_the_next_field_filter_and_sink() {
            use soma_client::client_flags::ClientFlags;
            use soma_emulator::pane_screens::ScreenFlags;
            use soma_mux::window::flags::PaneFlags;

            with_client(|core, client, pane, driver| {
                let _item =
                    wait(core, client, driver, b"wait-for -v -E -F '#{==:#{z_window_name},changed}' @nested");
                let mux = core.mux_borrow();
                mux.globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", b"", false);
                mux.globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@scenario", b"nested", false);
                let window = mux.with_registry_mut(|models| {
                    let pane = models
                        .pane_mut(pane)
                        .unwrap();
                    pane.remove_flags(PaneFlags::CHANGED);
                    let cell = pane
                        .layout_cell()
                        .unwrap();
                    let window = pane
                        .window_key()
                        .unwrap();
                    models
                        .window_mut(window)
                        .unwrap()
                        .layout_mut()
                        .set_size(cell, 79, 24, 0, 0);
                    window
                });
                mux.screens()
                    .remove_flags(pane, ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
                    });
                // The fixture's teardown leaves view mode; these entry observers must not see that exit.
                let events = core.events_borrow();
                let mut entry_sinks = Vec::new();
                for name in ["pane-resized", "pane-mode-entered", "pane-mode-changed"] {
                    let sink = Events::new(events.dispatch()).add_sink(name.as_bytes(), SinkKind::HookEvent);
                    entry_sinks.push(sink);
                }
                Events::new(events.dispatch()).add_sink(b"@inside", SinkKind::HookEvent);
                Events::new(events.dispatch()).add_sink(b"@nested", SinkKind::HookEvent);
                let mut payload = NotificationData::new();
                payload.set_window_key(mux, b"z_window", window);
                payload.set(b"a_first", b"one");
                fire(core.server_borrow(), Notification::custom(b"@nested", payload));
                assert_eq!(
                    core.client_borrow()
                        .options()
                        .at(OptionOwner::Global)
                        .string(b"@trace"),
                    b"pane-resized pane-mode-entered inside entered-return pane-mode-changed later-sink "
                );
                assert_eq!(
                    mux.with_registry(|models| models
                        .pane(pane)
                        .unwrap()
                        .window_key()),
                    Some(window)
                );
                for sink in entry_sinks {
                    Events::new(events.dispatch()).remove_sink(sink);
                }
            });
        }

        #[test]
        fn raw_hook_side_effects_reach_wait_filter_and_later_notifications_cannot_overtake_output() {
            with_client(|core, client, pane, driver| {
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@hook-output", b"WAIT_HOOK_ORDER=visible; set-option -sg @not-yet yes", false);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"@hook-output");
                let first = wait(
                    core,
                    client,
                    driver,
                    b"wait-for -v -E -F '#{==:#{WAIT_HOOK_ORDER},visible}' @hook-output",
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"@hook-output", observer_kind(core));
                fire(core.server_borrow(), Notification::custom(b"@hook-output", NotificationData::new()));
                assert_eq!(count_calls(core.server_borrow(), b"@observed"), 1);
                assert_eq!(
                    core.client_borrow()
                        .queue()
                        .with_item(first, |item| item.lifecycle()),
                    ItemLifecycle::Waiting
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                wait(core, client, driver, b"wait-for -v -E @second-output");
                fire(core.server_borrow(), Notification::custom(b"@second-output", NotificationData::new()));
                assert_eq!(
                    lines(core.format_borrow(), pane, 2),
                    [b"event=@hook-output".to_vec(), b"event=@second-output".to_vec()]
                );
                assert_eq!(
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                    1,
                    "hook execution stays queued"
                );
            });
        }

        #[test]
        fn view_replacement_releases_display_panes_owner_between_exit_and_entry() {
            use soma_command::parser;
            use soma_server::client_print::print_client;
            use soma_ui::mode::modes::Modes;
            use soma_ui::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;

            use crate::test_fixtures::root::clients;

            with_client(|core, client, pane, driver| {
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                clients::install_status_deadline_orders(core, client);
                let list = parser::entry::parse(command, b"display-panes -Z -d 0", None).unwrap();
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE));
                let id = ui
                    .with_pane_ui(pane, |ui| ui.current_mode_id())
                    .unwrap()
                    .unwrap();
                let options = core
                    .mux_borrow()
                    .globals()
                    .global_options();
                options
                    .borrow_mut()
                    .set_string(b"@trace", b"", false);
                options
                    .borrow_mut()
                    .set_string(b"@scenario", b"replacement", false);
                let mut sinks = Vec::new();
                for name in ["pane-mode-exited", "pane-mode-entered", "pane-mode-changed"] {
                    sinks.push(
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(name.as_bytes(), SinkKind::HookEvent),
                    );
                }
                print_client(core.server_borrow(), Some(client), false, b"replacement");
                assert_eq!(
                    core.client_borrow().options().at(OptionOwner::Global).string(b"@trace"),
                    b"pane-mode-exited base pane-mode-changed base pane-mode-entered view pane-mode-changed view "
                );
                assert!(
                    Modes::new(ui)
                        .with_mode(id, |_| ())
                        .is_none(),
                    "old mode owner was retired"
                );
                for sink in sinks {
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                }
            });
        }

        #[test]
        fn waking_takes_waiter_then_sends_completion_then_removes_sink_once() {
            use crate::test_fixtures::mock;
            use crate::test_fixtures::root::clients;
            static WAKE_SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                |server, notification| {
                    let client = server
                        .clients()
                        .with_clients(|clients| {
                            clients
                                .first_client()
                                .unwrap()
                                .key()
                                .unwrap()
                        });
                    let item = server
                        .clients()
                        .queue()
                        .with_queue(QueueOwner::Client(client), |queue| queue.current())
                        .unwrap();
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state.event_waiter_options(item))
                            .is_none()
                    );
                    assert_eq!(
                        server
                            .clients()
                            .queue()
                            .with_item(item, |item| item.lifecycle()),
                        ItemLifecycle::Waiting
                    );
                    if count_calls(server, b"@reentered") == 0 {
                        record_call(server, b"@reentered");
                        fire(server, Notification::custom(notification.name(), NotificationData::new()));
                    }
                },
                event_dispatch::hook_monitor,
                |server, notification, item| {
                    record_call(server, b"@calls");
                    event_dispatch::wait_for(server, notification, item);
                },
            );
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &WAKE_SINKS));
                let core = owner.shared_state();
                let command = core.command_borrow();
                let server = core.server_borrow();
                let events = core.events_borrow();
                let client = clients::register_test_client(&core, b"wake-once");
                for name in [b"@calls".as_slice(), b"@reentered"] {
                    core.mux_borrow()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(name, b"0", false);
                }
                let mut driver = IoFixture::start(owner).unwrap();
                let item = super::waiting_source(&core, Some(client), |command, item| {
                    let sink = Events::new(
                        command
                            .ui()
                            .events()
                            .dispatch(),
                    )
                    .add_sink(b"@wake", SinkKind::WaitFor(item));
                    command
                        .server()
                        .wait()
                        .with_records_mut(|state| {
                            state.push_event_waiter(
                                item,
                                sink,
                                b"@wake"
                                    .as_slice()
                                    .into(),
                                None,
                                /* verbose */ false,
                            )
                        })
                });
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                let later = Events::new(events.dispatch()).add_sink(b"@wake", SinkKind::HookEvent);
                fire(server, Notification::custom(b"@wake", NotificationData::new()));
                wait_release::wake_event_waiter(server, item);
                Events::new(events.dispatch()).remove_sink(later);
                fire(server, Notification::custom(b"@wake", NotificationData::new()));
                assert_eq!(count_calls(server, b"@calls"), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod wait_command {
        use std::rc::Rc;

        use soma_command::parser;
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues::cmdq_next;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_server::wait_release;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::table::registration;
        use crate::test_fixtures;
        use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading, initialize_options, mock};

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| match id {
                CommandId::KillServer => mock::command(id, command, context),
                _ => mock::handler(id, command, context),
            },
            mock::continuation,
            mock::prompt_input,
        )
        .with_async(registration::async_command);

        /// Command source, optional reported error and whether a pending signal must remain.
        type CommandCase<'a> = (&'a [u8], Option<&'a [u8]>, bool);

        /// Runs real handlers and observes error reporting, same-group pruning and pending signals.
        fn assert_commands(cases: &[CommandCase<'_>]) {
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let commands = core.command_borrow();
                let clients = core.client_borrow();
                let message_log = core
                    .ui_borrow()
                    .message_log();
                initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for &(command, expected_error, expected_signal) in cases {
                    // Given a same-group successor, an error must prune it while Normal runs it.
                    let mut source = command.to_vec();
                    source.extend_from_slice(b" ; wait-for -l @successor");
                    let list = parser::entry::parse(commands, &source, None).unwrap();
                    let before = message_log
                        .newest_first()
                        .len();
                    clients
                        .admission()
                        .append(None, cmdq_get_command(list, None));

                    // When / Then
                    let ran = cmdq_next(commands, None, &mut driver.io_context());
                    assert_eq!(ran, if expected_error.is_some() { 1 } else { 2 }, "{command:?}");
                    let messages = message_log.newest_first();
                    assert_eq!(messages.len(), before + 2, "{command:?}: commands or one report");
                    if let Some(error) = expected_error {
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"message: ".as_slice(), error].concat()
                        );
                    }
                    assert_eq!(cmdq_next(commands, None, &mut driver.io_context()), 0, "{command:?}: drained");

                    // The source's presence reveals whether the selected branch left a signal.
                    let probe = test_fixtures::empty_command(core.client_borrow())
                        .into_inner()
                        .pop_front()
                        .unwrap();
                    let receiver = core
                        .server_borrow()
                        .wait()
                        .with_records_mut(|state| state.wait(b"@event", probe.id()));
                    assert_eq!(receiver.is_none(), expected_signal, "{command:?}");
                    wait_release::flush(core.server_borrow());
                    assert_eq!(cmdq_next(commands, None, &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given no matching waiter, regular wake succeeds silently while event wake reports an error.
        #[test]
        fn missing_waiter_policies_stay_distinct() {
            assert_commands(&[
                (b"wait-for -w missing @event", None, false),
                (b"wait-for -E -w missing @event", Some(b"waiter missing not found"), false),
            ]);
        }

        /// Conflicting flags preserve event validation and E > l > w > S > L > U > default wait.
        #[test]
        fn flag_precedence_preserves_selected_effects() {
            assert_commands(&[
                (b"wait-for -ElSLU -w missing invalid", Some(b"invalid event: invalid"), false),
                (b"wait-for -ElSLU -w missing @event", None, false),
                (b"wait-for -ESLU -w missing @event", Some(b"waiter missing not found"), false),
                (b"wait-for -ESLU @event", Some(b"not able to wait"), false),
                (b"wait-for -lSLU -w missing @event", None, false),
                (b"wait-for -SLU -w missing @event", None, false),
                (b"wait-for -SLU @event", None, true),
                (b"wait-for -LU @event", Some(b"not able to lock"), false),
                (b"wait-for -U @event", Some(b"channel @event not locked"), false),
                (b"wait-for @event", Some(b"not able to wait"), false),
            ]);
        }
    }

    use std::rc::Rc;

    use soma_command::command_borrow::CommandBorrow;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::option_owner::OptionOwner;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_id::model_key::ClientKey;
    use soma_id::queue_item::QueueItemId;
    use soma_server::event_dispatch::{self, SinkExecutor};
    use soma_server::server_borrow::ServerBorrow;
    use soma_server::wait_release::flush;
    use soma_test_harness::local_runtime;
    use soma_turn::completion::Completion;

    use crate::test_fixtures::root::clients::register_test_client;
    use crate::test_fixtures::{CommandFixture, mock};

    /// Gives release tests a real item-owned future instead of an unrelated legacy waiting callback.
    fn waiting_source(
        core: &CommandFixture,
        client: Option<ClientKey>,
        register: impl FnOnce(CommandBorrow<'_>, QueueItemId) -> Completion<()> + 'static,
    ) -> QueueItemId {
        let command = core.command_borrow();
        command
            .command_state()
            .tasks()
            .append(command, client, b"wait source", |cx, item| {
                Box::pin(async move {
                    let receiver = cx
                        .step(move |command, _| register(command, item))
                        .await;

                    let _ = receiver.await;
                    Ok(())
                })
            })
    }

    fn count_calls(server: ServerBorrow<'_>, name: &[u8]) -> u32 {
        use std::str;
        let options = server
            .clients()
            .options();
        let value = options
            .at(OptionOwner::Global)
            .string(name);
        str::from_utf8(&value)
            .unwrap()
            .parse()
            .unwrap()
    }

    fn record_call(server: ServerBorrow<'_>, name: &[u8]) {
        let calls = count_calls(server, name) + 1;
        let options = server
            .mux()
            .globals()
            .global_options();
        options
            .borrow_mut()
            .set_string(name, calls.to_string(), false);
    }

    static COUNT_SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        event_dispatch::hook_event,
        event_dispatch::hook_monitor,
        |server, _, _| {
            record_call(server, b"@calls");
        },
    );

    #[test]
    fn client_loss_resumes_its_waits_and_releases_only_its_event_sink() {
        use std::os::unix::net::UnixStream;

        use soma_client::client_view::ClientView;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data;
        use soma_queue::queue_item::ItemLifecycle;
        use soma_queue::queue_owner::QueueOwner;
        use soma_server::{client_loss, event_dispatch};

        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &COUNT_SINKS));
            let root = owner.shared_state();
            let core = root.as_ref();
            test_fixtures::initialize_options(core.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let lost = driver.connect(socket.into());
            let live = register_test_client(core, b"live");
            let clients = core.client_borrow();
            // Both registrations share item context, but only the event receiver owns this task's wait.
            let register = |command: CommandBorrow<'_>, item| {
                let sink = Events::new(
                    command
                        .ui()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"client-closed", SinkKind::WaitFor(item));
                command
                    .server()
                    .wait()
                    .with_records_mut(|state| {
                        let receiver = state.push_event_waiter(
                            item,
                            sink,
                            b"client-closed"
                                .as_slice()
                                .into(),
                            None,
                            /* verbose */ false,
                        );
                        state.wait(b"channel", item);
                        receiver
                    })
            };
            let lost_item = waiting_source(core, Some(lost), register);
            let live_item = waiting_source(core, Some(live), register);
            let command = core.command_borrow();
            for client in [lost, live] {
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
            }
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@calls", b"0", false);
            let server = core.server_borrow();

            client_loss::server_client_lost(server, lost);
            client_loss::server_client_lost(server, lost);

            clients
                .queue()
                .with_item(lost_item, |item| assert_eq!(item.lifecycle(), ItemLifecycle::Waiting));
            assert_eq!(
                clients
                    .queue()
                    .running(QueueOwner::Client(lost)),
                None,
                "sending completion does not execute the waiting queue"
            );
            assert_eq!(
                clients
                    .queue()
                    .running(QueueOwner::Client(live)),
                None
            );
            server
                .wait()
                .with_records_mut(|state| {
                    assert_eq!(
                        state
                            .event_waiters(b"client-closed")
                            .as_slice(),
                        [live_item]
                    );
                    assert_eq!(
                        state
                            .waiting_items(b"channel")
                            .as_slice(),
                        [live_item]
                    );
                });
            let target = ClientView::new(clients, lost).notification_target();
            event_dispatch::fire(
                server,
                Notification::ClientClosed(notification_data::NotificationData::for_client(
                    core.events_borrow(),
                    lost,
                    target,
                )),
            );
            assert_eq!(count_calls(server, b"@calls"), 1, "lost event sink remained registered");
            assert_eq!(cmdq_next(command, Some(lost), &mut driver.io_context()), 1);
            flush(server);
            assert_eq!(cmdq_next(command, Some(live), &mut driver.io_context()), 1);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod flushing {
        use bstr::BString;
        use soma_command::queue::queues::cmdq_next;

        use super::*;

        /// Given channel waiters or lockers, when flushed, then their queues resume and channel state is gone.
        #[test]
        fn flush_resumes_channel_waiters_and_lockers() {
            use soma_queue::queue_owner::QueueOwner;

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                for locked in [false, true] {
                    // Given
                    waiting_source(core, None, move |command, item| {
                        command
                            .server()
                            .wait()
                            .with_records_mut(|state| {
                                if locked {
                                    assert!(
                                        state
                                            .lock(b"channel-\xff", item)
                                            .is_none()
                                    );
                                    state
                                        .lock(b"channel-\xff", item)
                                        .unwrap()
                                } else {
                                    state
                                        .wait(b"channel-\xff", item)
                                        .unwrap()
                                }
                            })
                    });
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);

                    // When
                    flush(server);

                    // Then
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Global),
                        None,
                        "sending completion must not execute the queue"
                    );
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state
                                .take_channels()
                                .is_empty()),
                        "flush retained a channel"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "completed source must resume its future"
                    );
                    assert!(
                        clients
                            .queue()
                            .with_queue(QueueOwner::Global, |queue| queue
                                .items()
                                .is_empty())
                    );
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a waiting event queue and a live sink, when woken or flushed, then both are released once.
        #[test]
        fn wake_and_flush_resume_event_waiters_and_release_their_sinks() {
            use soma_events::payload::notification::Notification;
            use soma_events::payload::notification_data::NotificationData;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::wait_release;

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &COUNT_SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                for flush in [false, true] {
                    // Given
                    let item = waiting_source(core, None, |command, item| {
                        let sink = Events::new(
                            command
                                .ui()
                                .events()
                                .dispatch(),
                        )
                        .add_sink(b"event-\xff", SinkKind::WaitFor(item));
                        command
                            .server()
                            .wait()
                            .with_records_mut(|state| {
                                state.push_event_waiter(
                                    item,
                                    sink,
                                    BString::from(b"event-\xff".as_slice()),
                                    None,
                                    /* verbose */ false,
                                )
                            })
                    });
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    core.mux_borrow()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@calls", b"0", false);

                    event_dispatch::fire(server, Notification::custom(b"event-\xff", NotificationData::new()));
                    assert_eq!(count_calls(server, b"@calls"), 1);
                    core.mux_borrow()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@calls", b"0", false);

                    // When
                    if flush {
                        wait_release::flush(server);
                    } else {
                        wait_release::wake_event_waiter(server, item);
                    }
                    wait_release::wake_event_waiter(server, item);
                    wait_release::flush(server);

                    // Then
                    event_dispatch::fire(server, Notification::custom(b"event-\xff", NotificationData::new()));
                    assert_eq!(count_calls(server, b"@calls"), 0, "event sink outlived its waiter");
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state
                                .take_event_waiters()
                                .is_empty()),
                        "event waiter remained"
                    );
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Global),
                        None,
                        "sending completion must not execute the queue"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "completed event source must resume its future"
                    );
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod queue_order {
        use soma_command::parser;
        use soma_queue::queue_item::ItemLifecycle;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;

        use super::*;
        use crate::table;
        use crate::test_fixtures::{IoFixture, initialize_options};

        /// Uses real handlers and list grouping so a wait's successor shares its queue position.
        fn enqueue(core: &CommandFixture, client: ClientKey, source: &[u8]) {
            let list = parser::entry::parse(core.command_borrow(), source, None).unwrap();
            core.client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
        }

        #[test]
        fn signal_continues_in_the_same_or_next_drain_pass_by_queue_order() {
            local_runtime::run_local(|| async {
                // The driver and test share one role, but command futures never retain that root.
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
                let signaller = register_test_client(&core, b"A");
                let waiter = register_test_client(&core, b"B");
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();

                for order in [[signaller, waiter], [waiter, signaller]] {
                    enqueue(&core, waiter, b"wait-for x; set-option -sg @waited yes");
                    assert_eq!(cmdq_next(command, Some(waiter), &mut driver.io_context()), 1);
                    let queue = command
                        .clients()
                        .queue();
                    let item = queue
                        .with_queue(QueueOwner::Client(waiter), |queue| queue.current())
                        .unwrap();
                    queue.with_item(item, |item| {
                        assert_eq!(item.lifecycle(), ItemLifecycle::Waiting);
                        assert!(!item.has_open_block(), "a pending source must release its block");
                    });
                    enqueue(&core, signaller, b"wait-for -S x");

                    // Each pair of visits is one pass of server_loop's ordered queue drain, without timers.
                    let first = order.map(|client| cmdq_next(command, Some(client), &mut driver.io_context()));
                    let second = order.map(|client| cmdq_next(command, Some(client), &mut driver.io_context()));
                    let is_waiter_after_signaller = order[0] == signaller;
                    if is_waiter_after_signaller {
                        assert_eq!(first, [1, 2]);
                        assert_eq!(second, [0, 0]);
                    } else {
                        assert_eq!(first, [0, 1]);
                        assert_eq!(second, [2, 0]);
                    }

                    assert_eq!(
                        command
                            .clients()
                            .options()
                            .at(OptionOwner::Global)
                            .string(b"@waited"),
                        b"yes"
                    );
                    assert!(queue.with_queue(QueueOwner::Client(waiter), |queue| {
                        queue
                            .items()
                            .is_empty()
                    }));
                }

                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn remembered_signal_finishes_inside_its_block_without_suspending() {
            local_runtime::run_local(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
                let client = register_test_client(&core, b"remembered");
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                enqueue(&core, client, b"wait-for -S x; wait-for x; set-option -sg @passed yes");

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 3);
                assert_eq!(
                    command
                        .clients()
                        .options()
                        .at(OptionOwner::Global)
                        .string(b"@passed"),
                    b"yes"
                );
                assert!(
                    command
                        .server()
                        .wait()
                        .with_records_mut(|state| state
                            .take_channels()
                            .is_empty())
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);

                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn unlock_resumes_contending_commands_fifo() {
            local_runtime::run_local(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
                let holder = register_test_client(&core, b"holder");
                let first = register_test_client(&core, b"first");
                let second = register_test_client(&core, b"second");
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                enqueue(&core, holder, b"wait-for -L x");
                assert_eq!(cmdq_next(command, Some(holder), &mut driver.io_context()), 1);

                for client in [first, second] {
                    enqueue(&core, client, b"wait-for -L x; wait-for -U x");
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                }

                enqueue(&core, holder, b"wait-for -U x");
                assert_eq!(cmdq_next(command, Some(holder), &mut driver.io_context()), 1);
                assert_eq!(
                    cmdq_next(command, Some(second), &mut driver.io_context()),
                    0,
                    "second cannot overtake first"
                );
                assert_eq!(cmdq_next(command, Some(first), &mut driver.io_context()), 2);
                assert_eq!(cmdq_next(command, Some(second), &mut driver.io_context()), 2);

                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn dropping_wait_state_also_continues_the_command() {
            local_runtime::run_local(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
                let client = register_test_client(&core, b"dropped source");
                let mut driver = IoFixture::start(owner).unwrap();
                let command = core.command_borrow();
                enqueue(&core, client, b"wait-for x; set-option -sg @continued yes");
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);

                let channels = command
                    .server()
                    .wait()
                    .with_records_mut(|state| state.take_channels());
                drop(channels);

                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                assert_eq!(
                    command
                        .clients()
                        .options()
                        .at(OptionOwner::Global)
                        .string(b"@continued"),
                    b"yes"
                );

                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
