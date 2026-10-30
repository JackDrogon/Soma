use std::sync::Arc;

use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::command::wait::WaitChannels;
use crate::kernel::error::{CommandError, Error, EventsError};
use crate::kernel::queue_item::QueueFlow;
use crate::language::{Args, Command};
use bstr::BString;

use crate::events::hooks::hooks_valid_event_name;
use crate::events::{Events, SinkKind};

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
    /// metadata and returns `Wait`; invalid names or clientless waits are reported errors.
    fn event(&self, name: &[u8]) -> CmdResult {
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
        command
            .server()
            .wait()
            .with_records_mut(|state| {
                state.push_event_waiter(item, sink, owned_name, filter, arguments.flag_count(b'v') != 0)
            });
        Ok(QueueFlow::Wait)
    }
    /// Port of `cmd_wait_for_event_list()`: prints matching event clients in
    /// registration order after snapshotting their items; no matches still return `Normal`.
    fn event_list(&self, name: &[u8]) -> CmdResult {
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
        Ok(QueueFlow::Normal)
    }
    /// Port of `cmd_wait_for_event_wake()`: requires a parsed `-w` value and wakes
    /// the first matching event client, continuing its queue before removing its sink.
    /// Unlike regular wake, a missing waiter is reported and returned as an error.
    fn event_wake(&self, name: &[u8]) -> CmdResult {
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
                crate::server::wait_release::wake_event_waiter(command.server(), item);
                return Ok(QueueFlow::Normal);
            }
        }
        let error = Error::from(CommandError::WaitChannelWaiterMissing {
            name: BString::from(client_name),
        });
        ctx.report(&error);
        Err(error)
    }
    /// Port of `cmd_wait_for_list()`: prints ordinary waiters then lockers, both FIFO,
    /// after ending the state borrow. Missing channels produce no output and return `Normal`.
    fn list(&self, name: &[u8]) -> CmdResult {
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
        Ok(QueueFlow::Normal)
    }

    /// Port of `cmd_wait_for_wake()`: requires a parsed `-w` value and searches
    /// ordinary waiters before lockers. Detaches the first match before continuing its
    /// queue; unlike event wake, no match silently returns `Normal`.
    fn wake(&self, name: &[u8]) -> CmdResult {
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
                command
                    .server()
                    .wait()
                    .with_records_mut(|state| state.wake(name, item));
                command
                    .clients()
                    .queue()
                    .continue_item(item);
                break;
            }
        }
        Ok(QueueFlow::Normal)
    }

    /// Port of `cmd_wait_for_signal()`: resumes ordinary waiters FIFO or remembers
    /// a pending signal. Lockers are unaffected; queue effects follow the state borrow.
    fn signal(&self, name: &[u8]) -> CmdResult {
        WaitChannels::new(
            self.ctx
                .command_borrow(),
        )
        .signal(name);
        Ok(QueueFlow::Normal)
    }

    /// Port of `cmd_wait_for_wait()`: reports an error without an invoking client.
    /// Otherwise consumes a remembered signal (`Normal`) or queues this item (`Wait`).
    fn wait(&self, name: &[u8]) -> CmdResult {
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
    /// Otherwise acquires a free lock (`Normal`) or queues this item as a FIFO locker (`Wait`).
    fn lock(&self, name: &[u8]) -> CmdResult {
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
    /// or releases it, then continues any returned item outside the state borrow.
    /// Missing or unlocked channels are reported and returned as errors.
    fn unlock(&self, name: &[u8]) -> CmdResult {
        let ctx = self.ctx;
        if let Err(error) = WaitChannels::new(ctx.command_borrow()).unlock(name) {
            ctx.report(&error);
            return Err(error);
        }
        Ok(QueueFlow::Normal)
    }
}

pub(crate) const CMD_WAIT_FOR_EXEC: CmdExec = cmd_wait_for_exec;
/// Port of `cmd_wait_for_exec()`: dispatches a parsed name in flag priority order.
/// Event mode precedes regular list, wake, signal, lock, unlock and default wait.
fn cmd_wait_for_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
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
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::root::clients::register_test_client_with_session;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::command::test_support::{config_cause_target, initialize_options, waiting_command};
        use crate::events::{Events, Notification, NotificationData};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::{ClientKey, PaneKey};
        use crate::kernel::queue_item::QueueItemId;
        use crate::queue::{ItemLifecycle, cmdq_get_command};
        use crate::server::event_dispatch::fire;
        use crate::server::pane_mode::reset_pane;
        use crate::server::test_support::probe;
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        fn with_client(run: impl FnOnce(&CommandFixture, ClientKey, PaneKey, &mut IoFixture)) {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                initialize_options(core.mux_borrow());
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
                crate::server::layout_fix::init(core.server_borrow(), window, pane);
                let client = register_test_client_with_session(&core, b"event-client", session);
                let mut driver = IoFixture::start(owner).unwrap();
                run(&core, client, pane, &mut driver);
                crate::server::wait_release::flush(core.server_borrow());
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
            let commands = crate::command::parser::parse(core.command_borrow(), command, None).unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(commands, None));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            assert_eq!(
                core.client_borrow()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Waiting
            );
            item
        }

        /// Rows not written yet read as empty, as C `window_copy_get_line` returns no text for them.
        fn lines(formats: crate::format::FormatBorrow<'_>, pane: PaneKey, count: u32) -> Vec<Vec<u8>> {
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
                let observed = Rc::new(Cell::new(0));
                let calls = Rc::clone(&observed);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"@output",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let waits = server
                            .wait()
                            .records();
                        assert_eq!(
                            lines(server.formats(), pane, 3),
                            [b"a_first=first".to_vec(), b"event=@output".to_vec(), b"z_last=done".to_vec()]
                        );
                        assert_eq!(
                            waits
                                .borrow_mut()
                                .event_waiters(b"@output")
                                .as_slice(),
                            [item]
                        );
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.lifecycle()),
                            ItemLifecycle::Waiting
                        );
                        calls.set(calls.get() + 1);
                    }),
                );
                fire(core.server_borrow(), Notification::custom(b"@output", payload));
                fire(core.server_borrow(), Notification::custom(b"@output", NotificationData::new()));
                assert_eq!(observed.get(), 2, "false filter keeps the registered sink");
                assert_eq!(lines(core.format_borrow(), pane, 4)[3], b"event=@output");
            });
        }

        #[test]
        fn nested_view_entry_finishes_before_the_next_field_filter_and_sink() {
            use crate::command::test_support::root::registered_parser_count;
            use crate::emulator::pane_screens::ScreenFlags;
            use crate::mux::window::PaneFlags;
            use crate::ui::mode::copy::WINDOW_VIEW_MODE;

            with_client(|core, client, pane, driver| {
                let item =
                    wait(core, client, driver, b"wait-for -v -E -F '#{==:#{z_window_name},changed}' @nested");
                let trace = Rc::new(RefCell::new(Vec::new()));
                let mux = core.mux_borrow();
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
                let parsers = registered_parser_count(core);
                // The fixture's teardown leaves view mode; these entry observers must not see that exit.
                let events = core.events_borrow();
                let mut entry_sinks = Vec::new();
                for name in ["pane-resized", "pane-mode-entered", "pane-mode-changed"] {
                    let trace = Rc::clone(&trace);
                    let sink = Events::new(events.dispatch()).add_sink(
                        name.as_bytes(),
                        probe::sink(move |event| {
                            let server = event.server();
                            let mux = server.mux();
                            let clients = server.clients();
                            assert!(
                                crate::ui::mode::Modes::new(server.ui()).is_current(pane, &WINDOW_VIEW_MODE)
                            );
                            assert_eq!(
                                crate::emulator::test_support::input::parser_count(
                                    server
                                        .ui()
                                        .emulator()
                                ),
                                parsers + 1,
                                "view init precedes layout"
                            );
                            assert!(mux.with_registry(|models| {
                                models
                                    .pane(pane)
                                    .unwrap()
                                    .flags()
                                    .contains(PaneFlags::CHANGED)
                            }));
                            assert!(
                                mux.screens()
                                    .flags(pane)
                                    .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                            );
                            assert_eq!(
                                lines(server.formats(), pane, 1)[0],
                                b"",
                                "first append follows all entry notifications"
                            );
                            let flags = clients.with_clients(|clients| {
                                clients
                                    .client(client)
                                    .unwrap()
                                    .flags()
                            });
                            if name == "pane-resized" {
                                assert!(
                                    !flags.intersects(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS)
                                );
                            } else {
                                assert!(
                                    flags.contains(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS)
                                );
                            }
                            trace
                                .borrow_mut()
                                .push(name);
                            if name == "pane-mode-entered" {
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
                                trace
                                    .borrow_mut()
                                    .push("entered-return");
                            }
                        }),
                    );
                    entry_sinks.push(sink);
                }
                let inner = Rc::clone(&trace);
                Events::new(events.dispatch()).add_sink(
                    b"@inside",
                    probe::sink(move |_| {
                        inner
                            .borrow_mut()
                            .push("inside")
                    }),
                );
                let later = Rc::clone(&trace);
                let window_line = mux.with_registry(|models| {
                    format!(
                        "z_window={}",
                        models
                            .window(window)
                            .unwrap()
                            .id()
                    )
                    .into_bytes()
                });
                Events::new(events.dispatch()).add_sink(
                    b"@nested",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let waits = server
                            .wait()
                            .records();
                        assert_eq!(
                            lines(server.formats(), pane, 3),
                            [b"a_first=one".to_vec(), b"event=@nested".to_vec(), window_line.clone()]
                        );
                        assert!(
                            waits
                                .borrow_mut()
                                .event_waiter_options(item)
                                .is_none(),
                            "filter read the renamed window after printing"
                        );
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.lifecycle()),
                            ItemLifecycle::Fired
                        );
                        later
                            .borrow_mut()
                            .push("later-sink");
                    }),
                );
                let mut payload = NotificationData::new();
                payload.set_window_key(mux, b"z_window", window);
                payload.set(b"a_first", b"one");
                fire(core.server_borrow(), Notification::custom(b"@nested", payload));
                assert_eq!(
                    *trace.borrow(),
                    [
                        "pane-resized",
                        "pane-mode-entered",
                        "inside",
                        "entered-return",
                        "pane-mode-changed",
                        "later-sink"
                    ]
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
                let seen = Rc::new(Cell::new(false));
                let observed = Rc::clone(&seen);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"@hook-output",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        assert_eq!(lines(server.formats(), pane, 1)[0], b"event=@hook-output");
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(first, |item| item.lifecycle()),
                            ItemLifecycle::Fired
                        );
                        {
                            let environment = mux
                                .globals()
                                .global_environment()
                                .borrow();
                            assert_eq!(
                                environment
                                    .find(b"WAIT_HOOK_ORDER")
                                    .unwrap()
                                    .value(),
                                Some(
                                    b"visible"
                                        .as_slice()
                                        .into()
                                )
                            );
                        }
                        clients
                            .options()
                            .at(crate::config::options::OptionOwner::Global)
                            .with_entry(b"@not-yet", |entry| assert!(entry.is_none()));
                        observed.set(true);
                    }),
                );
                fire(core.server_borrow(), Notification::custom(b"@hook-output", NotificationData::new()));
                assert!(seen.get());
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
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
            use crate::server::client_print::print_client;
            use crate::ui::mode::Modes;
            use crate::ui::mode::copy::WINDOW_VIEW_MODE;
            use crate::ui::mode::panes::WINDOW_PANES_MODE;

            with_client(|core, client, pane, driver| {
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                crate::command::test_support::root::clients::install_status_deadline_orders(core, client);
                let list = crate::command::parser::parse(command, b"display-panes -Z -d 0", None).unwrap();
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE));
                let id = ui
                    .with_pane_ui(pane, |ui| ui.current_mode_id())
                    .unwrap()
                    .unwrap();
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                let trace = Rc::new(RefCell::new(Vec::new()));
                let mut sinks = Vec::new();
                for name in ["pane-mode-exited", "pane-mode-entered", "pane-mode-changed"] {
                    let trace = Rc::clone(&trace);
                    sinks.push(
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(
                            name.as_bytes(),
                            probe::sink(move |event| {
                                let server = event.server();
                                let clients = server.clients();
                                let view =
                                    crate::ui::mode::Modes::new(server.ui()).is_current(pane, &WINDOW_VIEW_MODE);
                                // C `window_panes_free` returns the selection's client before restore-next and notifications.
                                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                                assert_eq!(
                                    crate::emulator::test_support::input::parser_count(
                                        server
                                            .ui()
                                            .emulator()
                                    ),
                                    usize::from(view)
                                );
                                trace
                                    .borrow_mut()
                                    .push((name, view));
                            }),
                        ),
                    );
                }
                print_client(core.server_borrow(), Some(client), false, b"replacement");
                assert_eq!(
                    *trace.borrow(),
                    [
                        ("pane-mode-exited", false),
                        ("pane-mode-changed", false),
                        ("pane-mode-entered", true),
                        ("pane-mode-changed", true)
                    ]
                );
                assert!(
                    Modes::new(ui)
                        .with_mode(id, |_| ())
                        .is_none(),
                    "old mode owner was retired"
                );
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    Some(1),
                    "old owner cannot release twice"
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
        fn waking_takes_waiter_then_continues_item_then_removes_sink_once() {
            struct Released {
                core: std::rc::Rc<CommandFixture>,
                item: QueueItemId,
                drops: Rc<Cell<usize>>,
            }
            impl Drop for Released {
                fn drop(&mut self) {
                    let server = self
                        .core
                        .server_borrow();
                    let clients = self
                        .core
                        .client_borrow();
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state.event_waiter_options(self.item))
                            .is_none()
                    );
                    assert_eq!(
                        clients
                            .queue()
                            .with_item(self.item, |item| item.lifecycle()),
                        ItemLifecycle::Fired
                    );
                    self.drops
                        .set(
                            self.drops
                                .get()
                                + 1,
                        );
                }
            }
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let server = core.server_borrow();
                let events = core.events_borrow();
                let client =
                    crate::command::test_support::root::clients::register_test_client(&core, b"wake-once");
                let mut driver = IoFixture::start(owner).unwrap();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), waiting_command(core.client_borrow()));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                let drops = Rc::new(Cell::new(0));
                let calls = Rc::new(Cell::new(0));
                let released = Released {
                    core: std::rc::Rc::clone(&core),
                    item,
                    drops: Rc::clone(&drops),
                };
                let invoked = Rc::clone(&calls);
                let sink = Events::new(events.dispatch()).add_sink(
                    b"@wake",
                    probe::sink(move |event| {
                        let _keep = &released;
                        invoked.set(invoked.get() + 1);
                        crate::server::test_support::wait_events::handle(event.server(), event, item);
                    }),
                );
                server
                    .wait()
                    .with_records_mut(|state| {
                        state.push_event_waiter(
                            item,
                            sink,
                            b"@wake"
                                .as_slice()
                                .into(),
                            None,
                            false,
                        )
                    });
                let reentered = Cell::new(false);
                let later = Events::new(events.dispatch()).add_sink(
                    b"@wake",
                    probe::sink(move |event| {
                        if !reentered.replace(true) {
                            fire(event.server(), Notification::custom(b"@wake", NotificationData::new()));
                        }
                    }),
                );
                fire(server, Notification::custom(b"@wake", NotificationData::new()));
                crate::server::wait_release::wake_event_waiter(server, item);
                Events::new(events.dispatch()).remove_sink(later);
                fire(server, Notification::custom(b"@wake", NotificationData::new()));
                assert_eq!(calls.get(), 1);
                assert_eq!(drops.get(), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod wait_command {
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::finish_loading;
        use crate::command::test_support::initialize_options;
        use crate::command::test_support::test_core;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::kernel::queue_item::QueueFlow;
        use crate::queue::cmdq_get_command;

        /// Command source, optional reported error and whether a pending signal must remain.
        type CommandCase<'a> = (&'a [u8], Option<&'a [u8]>, bool);

        /// Runs real handlers and observes error reporting, same-group pruning and pending signals.
        fn assert_commands(cases: &[CommandCase<'_>]) {
            run_role(|| async {
                let owner = test_core();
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
                    let list = crate::command::parser::parse(commands, &source, None).unwrap();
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

                    // A live waiting callback reveals whether the selected branch left a signal.
                    let probe = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                    assert_eq!(cmdq_next(commands, None, &mut driver.io_context()), 0);
                    let flow = core
                        .server_borrow()
                        .wait()
                        .with_records_mut(|state| state.wait(b"@event", probe));
                    assert_eq!(
                        flow,
                        if expected_signal {
                            QueueFlow::Normal
                        } else {
                            QueueFlow::Wait
                        },
                        "{command:?}"
                    );
                    crate::server::wait_release::flush(core.server_borrow());
                    clients
                        .queue()
                        .continue_item(probe);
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

    use crate::command::queue::cmdq_next;
    use crate::command::test_support::root::clients::register_test_client;
    use crate::events::Events;
    use crate::server::test_support::probe;
    use crate::server::wait_release::flush;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn client_loss_resumes_its_waits_and_releases_only_its_event_sink() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            let lost = register_test_client(core, b"lost");
            let live = register_test_client(core, b"live");
            let clients = core.client_borrow();
            let lost_item = clients
                .admission()
                .append(Some(lost), crate::command::test_support::waiting_command(core.client_borrow()));
            let live_item = clients
                .admission()
                .append(Some(live), crate::command::test_support::waiting_command(core.client_borrow()));
            let command = core.command_borrow();
            for client in [lost, live] {
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
            }
            let calls = Rc::new(Cell::new(0));
            let server = core.server_borrow();
            for item in [lost_item, live_item] {
                let calls = Rc::clone(&calls);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"client-closed",
                    probe::sink(move |_| {
                        calls.set(calls.get() + 1);
                    }),
                );
                server
                    .wait()
                    .with_records_mut(|state| {
                        state.push_event_waiter(
                            item,
                            sink,
                            b"client-closed"
                                .as_slice()
                                .into(),
                            None,
                            false,
                        );
                        state.wait(b"channel", item);
                    });
            }

            crate::server::test_support::wait_release::client_lost(server, lost);
            crate::server::test_support::wait_release::client_lost(server, lost);

            assert_eq!(
                clients
                    .queue()
                    .running(crate::queue::QueueOwner::Client(lost)),
                Some(lost_item)
            );
            assert_eq!(
                clients
                    .queue()
                    .running(crate::queue::QueueOwner::Client(live)),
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
            let target = crate::client::ClientView::new(clients, lost).notification_target();
            crate::server::event_dispatch::fire(
                server,
                crate::events::Notification::ClientClosed(crate::events::NotificationData::for_client(
                    core.events_borrow(),
                    lost,
                    target,
                )),
            );
            assert_eq!(calls.get(), 1, "lost event sink remained registered");
            assert_eq!(cmdq_next(command, Some(lost), &mut driver.io_context()), 0);
            flush(server);
            assert_eq!(cmdq_next(command, Some(live), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod flushing {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::kernel::queue_item::QueueFlow;
        use bstr::BString;

        /// Given channel waiters or lockers, when flushed, then their queues resume and channel state is gone.
        #[test]
        fn flush_resumes_channel_waiters_and_lockers() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                for locked in [false, true] {
                    // Given
                    let item = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    server
                        .wait()
                        .with_records_mut(|state| {
                            if locked {
                                assert_eq!(state.lock(b"channel-\xff", item), QueueFlow::Normal);
                                assert_eq!(state.lock(b"channel-\xff", item), QueueFlow::Wait);
                            } else {
                                assert_eq!(state.wait(b"channel-\xff", item), QueueFlow::Wait);
                            }
                        });

                    // When
                    crate::server::wait_release::flush(server);

                    // Then
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Global),
                        Some(item),
                        "queue was not continued"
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
                        0,
                        "continued callback ran twice"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// A witness held by a real event sink until its registration is released.
        struct SinkDrop(std::rc::Rc<std::cell::Cell<bool>>);

        impl Drop for SinkDrop {
            fn drop(&mut self) {
                self.0
                    .set(true);
            }
        }

        /// Given a waiting event queue and a live sink, when woken or flushed, then both are released once.
        #[test]
        fn wake_and_flush_resume_event_waiters_and_release_their_sinks() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                for flush in [false, true] {
                    // Given
                    let item = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    let dropped = std::rc::Rc::new(std::cell::Cell::new(false));
                    let witness = SinkDrop(std::rc::Rc::clone(&dropped));
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"event-\xff",
                        probe::sink(move |_| {
                            let _ = &witness;
                        }),
                    );
                    server
                        .wait()
                        .with_records_mut(|state| {
                            state.push_event_waiter(
                                item,
                                sink,
                                BString::from(b"event-\xff".as_slice()),
                                None,
                                false,
                            )
                        });

                    // When
                    if flush {
                        crate::server::wait_release::flush(server);
                    } else {
                        crate::server::wait_release::wake_event_waiter(server, item);
                    }
                    crate::server::wait_release::wake_event_waiter(server, item);
                    crate::server::wait_release::flush(server);

                    // Then
                    assert!(dropped.get(), "event sink outlived its waiter");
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
                            .running(crate::queue::QueueOwner::Global),
                        Some(item),
                        "event queue was not continued"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        0,
                        "continued callback ran twice"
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
}
