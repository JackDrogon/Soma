//! Lifecycle of window model objects: creation, reference release, destruction and storage reclamation.

use soma_events::hooks;
use soma_events::payload::window_notifications::{prepare_window_closed, prepare_window_link_closed};
use soma_id::model_key::{PaneKey, WinLinkKey, WindowKey};
use soma_id::resolved_target::ResolvedTarget;
use soma_log::log_bytes::LogBytes;
use soma_mux::deferred_free::DeferredFree;
use soma_mux::mux_timer::MuxTimerOwner;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::links::WinLinkMap;
use soma_mux::window::pane_close_slots::PaneCloseAction;
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_ui::overlay::menu::take_menu;
use soma_ui::ui_timer::UiTimerOwner;

use crate::pane_prompt::clear_prompt;
use crate::server_borrow::ServerBorrow;
use crate::server_timer::ServerTimerOwner;
use crate::{event_dispatch, pane_editor, pane_mode, pane_wait};

/// Port of `window_create()`: pairs the indexed model with UI before queuing initial activity.
pub fn create_window(server: ServerBorrow<'_>, width: u32, height: u32, xpixel: u32, ypixel: u32) -> WindowKey {
    // Step 1: create and index the mux owner with its option policy and timer ranks.
    let windows = Windows::new(server.mux());
    let window = windows.register_window(width, height, xpixel, ypixel);
    // Step 2: presentation must exist before activity can retain and queue the window.
    server
        .ui()
        .windows()
        .register(window);
    windows.finish_window_creation(window);
    window
}

/// Storage-free boundary of `window_destroy()`, deferred until the last retained pane has gone.
pub(crate) fn reclaim_window_storage(server: ServerBorrow<'_>, window: WindowKey) {
    // Step 1: leave live or retained-parent storage and its UI untouched.
    let Some(mut owner) = Windows::new(server.mux()).reclaim_window_storage(window) else {
        return;
    };
    // Step 2: cancellation may re-enter, so retire UI outside its borrow before dropping the model.
    drop(
        server
            .ui()
            .windows()
            .take(window),
    );
    for monitor in owner
        .options_mut()
        .take_monitors()
    {
        hooks::hook_monitor_state::release_hook_monitor(
            server
                .control()
                .events(),
            monitor,
        );
    }
    drop(owner);
}

/// Port of `window_pane_free()`: explicitly releases companions before their destroyed parent.
pub fn reclaim_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let mux = server.mux();
    // Step 1: pinned storage survives; a reclaimable pane leaves all three stores together.
    let Some(mut retired) = Panes::new(mux).take_reclaimable_pane(pane) else {
        return;
    };
    let parent = retired
        .owner
        .window_key();
    retired.free_screens();
    // Step 2: UI destruction precedes process/model destruction and runs outside every store borrow.
    let mut ui = server
        .ui()
        .panes()
        .take(pane);
    if let Some(ui) = ui.as_mut() {
        ui.border_status_line_mut()
            .cache_expanded(None);
    }
    drop(ui);
    // The pane's exit work goes with its process record: an editor file still held here is unlinked now.
    let state = server.state();
    state
        .pane_waits()
        .set(pane, None);
    let editor = state
        .pane_editors()
        .take(pane);
    // The process record goes before the streams, so the endpoints close after nothing names the child.
    drop(retired.process);
    drop(retired.io);
    drop(editor);
    for monitor in retired
        .owner
        .options_mut()
        .take_monitors()
    {
        hooks::hook_monitor_state::release_hook_monitor(
            server
                .control()
                .events(),
            monitor,
        );
    }
    drop(retired.owner);
    // Step 3: residual parser registration ends at the retired screen record's drop boundary.
    if let Some(screens) = retired
        .screens
        .as_mut()
        && let Some(parser) = screens.take_input_parser()
    {
        server.with_input(None, |input| parser.release(input));
    }
    drop(retired.screens);
    // Step 4: the parent outlives every retained pane, including its parser and screens.
    if let Some(window) = parent {
        let destroyed = mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .expect("pane parent storage must outlive pane")
                .destroyed()
        });
        if destroyed {
            reclaim_window_storage(server, window);
        }
    }
}

/// Releases a temporary pin, announcing the final close while its owner is still readable.
/// Port of `window_remove_ref()`; the live window must have a matching pin.
pub fn release_window(server: ServerBorrow<'_>, window: WindowKey, source: &[u8]) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: sample the reference count before the close notification can re-enter.
    let (id, references) = windows.reference_state(window);
    if references == 1 {
        event_dispatch::fire(server, prepare_window_closed(mux, window));
    }
    // Step 2: consume the pin only after synchronous observers return.
    mux.with_registry_mut(|registry| {
        registry
            .unpin_window(window)
            .expect("failed to unpin window");
    });
    let (_, remaining) = windows.reference_state(window);
    soma_log::log_debug!("window_remove_ref: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
    if remaining == 0 {
        destroy_window(server, window);
    }
}

/// Releases link ownership after removing the reverse link, before unlinking the session index.
/// Port of the link-reference use of `window_remove_ref()`; requires a retained live window.
fn release_link(server: ServerBorrow<'_>, window: WindowKey, source: &[u8]) {
    let mux = server.mux();
    // Step 1: preserve the final-link target sampling point before the reference decrement.
    let (_, references) = Windows::new(mux).reference_state(window);
    if references == 1 {
        let target = mux
            .with_registry(|registry| {
                registry
                    .targets()
                    .window_target(window, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        event_dispatch::fire(server, prepare_window_link_closed(mux, window, target));
    }
    // Step 2: consume the reference, then destroy only when every link and pin is gone.
    let remaining = mux
        .with_registry_mut(|registry| {
            if registry
                .release_window_link(window)
                .is_err()
            {
                return None;
            }
            let usage = registry.window_usage(window)?;
            Some(usage.links + usage.pins)
        })
        .unwrap_or_else(|| soma_log::fatalx!("failed to release window link"));
    let id = mux.with_registry(|registry| {
        registry
            .window(window)
            .expect("released window disappeared")
            .id()
    });
    soma_log::log_debug!("window_release_link: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
    if remaining == 0 {
        destroy_window(server, window);
    }
}

/// Rebinds a live link, releasing its old window before retaining the new one.
/// Port of `winlink_set_window()`; rebinding to the same window remains a no-op.
pub fn set_link_window(server: ServerBorrow<'_>, link: WinLinkKey, window: WindowKey) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: identical targets must not release their own last reference.
    let previous = mux.with_registry(|registry| {
        registry
            .winlink(link)
            .expect("registered link disappeared")
            .window_key()
    });
    if previous == Some(window) {
        return;
    }
    // Step 2: remove the reverse membership before notifying or destroying the previous window.
    if let Some(previous) = previous {
        windows.unbind_link(link, previous);
        release_link(server, previous, b"winlink_set_window");
    }
    // Step 3: publish the new relationship and retain its link reference together.
    windows.bind_link(link, window);
}

/// Releases a link's window before removing its live or detached session-map entry.
/// Port of `winlink_remove()`; history/selection repair belongs to the caller, and storage free is deferred.
pub fn remove_link(server: ServerBorrow<'_>, link: WinLinkKey, detached: Option<&mut WinLinkMap>) {
    let mux = server.mux();
    // Step 1: capture the original owner/index before close observers can re-enter.
    let (window, session, index) = mux.with_registry(|registry| {
        let owner = registry
            .winlink(link)
            .expect("removed link disappeared");
        (
            owner.window_key(),
            owner
                .session_key()
                .expect("link owner key"),
            owner.index(),
        )
    });
    if let Some(window) = window {
        Windows::new(mux).unbind_link(link, window);
        release_link(server, window, b"winlink_remove");
    }
    // Step 2: only the supplied map loses the index; the link owner survives until deferred free.
    match detached {
        Some(links) => {
            links.remove(&index);
        }
        None => mux.with_registry_mut(|registry| {
            let owner = registry
                .session_mut(session)
                .expect("link owner disappeared");
            owner
                .windows_mut()
                .remove(&index);
        }),
    }
    mux.defer_free(DeferredFree::WinLink(link));
}

/// Destroys a released window without restoring zoom geometry or publishing layout notifications.
/// Port of `window_destroy()`; pane storage retains its parent until deferred endpoint closure finishes.
fn destroy_window(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: discard zoom snapshots and public identity before clearing layout.
    windows.prepare_destroy(window);
    windows.clear_destroyed_layout(window);
    // Step 2: menu cancellation must run outside UI borrows, before any pane teardown callback.
    take_menu(server.ui(), window);
    destroy_panes(server, window);
    // Step 3: retire timers and mark the parent before attempting storage reclamation.
    server
        .ui()
        .timers()
        .remove_owner(UiTimerOwner::Window(window));
    mux.timers()
        .remove_owner(MuxTimerOwner::Window(window));
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("destroyed window disappeared")
            .mark_destroyed()
    });
    reclaim_window_storage(server, window);
}

/// Removes panes in index order, keeping remaining membership readable to teardown callbacks.
/// Port of `window_destroy_panes()`; endpoint closure and storage reclamation remain deferred.
pub fn destroy_panes(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    // Step 1: history is empty before the ordered teardown snapshot is captured.
    let panes = Windows::new(mux).take_destroyed_panes(window);
    // Step 2: detach each member immediately before its reentrant cleanup, not all at once.
    for pane in panes {
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .expect("window disappeared")
                .remove_pane_order(pane)
        });
        destroy_pane(server, pane);
    }
}

/// Detaches pane identity and performs parent-facing cleanup before enqueueing its close barrier.
/// Port of `window_pane_destroy()`; requires pane storage and an undispatched parser.
pub(crate) fn destroy_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let mux = server.mux();
    // Step 1: complete wait/editor work before identity retirement and parent-facing callbacks.
    pane_wait::finish_wait(server, pane);
    // STATUSREADY is only set by record_exit_status, immediately followed by the app's finish_editor.
    pane_editor::abandon_editor(server, pane);
    Panes::new(mux).detach_destroyed_pane(pane);
    clear_prompt(server, pane);
    free_pane_modes(server, pane);
    // Step 2: release parser ownership outside all store borrows, then retire timers and pending resizes.
    let parser = mux
        .screens()
        .with_pane_mut(pane, |screens| {
            screens
                .sync_output_mut()
                .clear();
            screens.take_input_parser()
        })
        .flatten();
    if let Some(parser) = parser {
        server.with_input(Some(pane), |input| parser.release(input));
    }
    server
        .timers()
        .remove_owner(ServerTimerOwner::Pane(pane));
    mux.timers()
        .remove_owner(MuxTimerOwner::Pane(pane));
    mux.with_pane_process_mut(pane, |record| {
        record
            .io_mut()
            .clear_pending_resizes()
    });
    // Step 3: the existing lifecycle FIFO owns endpoint closure and releases the initial pane pin afterwards.
    Panes::enqueue_pane_lifecycle(mux, pane, PaneCloseAction::Reclaim);
}

/// Frees stacked modes without reset notifications, applying each callback's unzoom at its original point.
/// Port of `window_pane_free_modes()`; selection pins are released after each entry's unzoom.
pub(crate) fn free_pane_modes(server: ServerBorrow<'_>, pane: PaneKey) {
    loop {
        // Step 1: take the stacked entry's identity before its release callback can re-enter.
        let id = server
            .ui()
            .with_pane_ui_mut(pane, |ui| {
                let id = ui.current_mode_id()?;
                ui.remove_mode_from_stack(0);
                Some(id)
            })
            .flatten();
        let Some(id) = id else { return };
        // Step 2: settle the free before continuing with the next stacked entry.
        let mut freed = soma_ui::mode::modes::Modes::new(server.ui()).release_entry(id);
        pane_mode::settle_free(server, &mut freed);
    }
}

#[cfg(test)]
mod tests {
    mod selection_release {
        use soma_cell::geometry::Size;
        use soma_client::client_flags::ClientFlags;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
        use soma_id::resolved_target::ResolvedTarget;
        use soma_mux::window::flags::WindowFlags;
        use soma_queue::prepared_command::PreparedCommand;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::modes::Modes;
        use soma_ui::mode::panes::display_panes_mode_state::{DisplayPanesModeState, WINDOW_PANES_MODE};

        use crate::event_dispatch::{self, SinkExecutor};
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self, ServerFixture};
        use crate::{pane_mode, session_links, window_lifecycle, window_zoom};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            test_fixtures::record_tag(server, notification.name());
            if notification.name() == b"window-unzoomed" {
                let pins = server
                    .clients()
                    .with_clients(|clients| {
                        let keys = clients.client_keys();
                        assert_eq!(keys.len(), 1);
                        clients
                            .client_pins(keys[0])
                            .unwrap()
                    });
                test_fixtures::set_observer_value(
                    server,
                    b"@pins-at-unzoom",
                    pins.to_string()
                        .as_bytes(),
                );
            }
        }

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        /// Builds the real selection state without depending on command parsing or its execution table.
        fn with_selection(run: impl FnOnce(ServerBorrow<'_>, PaneKey, ClientKey, WindowKey)) {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            test_fixtures::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let (window, pane, _) = test_fixtures::split_window(server, 80, 24);
            let session = test_fixtures::session(server, b"selection-release");
            let link = session_links::attach(server, session, window, 0).unwrap();
            server
                .mux()
                .with_registry_mut(|models| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
            let client = fixture
                .ui()
                .client_with(b"selection-client", ClientFlags::empty(), Some(session));
            let target = ResolvedTarget {
                session: Some(session),
                window: Some(window),
                pane: Some(pane),
                ..ResolvedTarget::ZEROED
            };
            assert!(pane_mode::enter(
                server,
                pane,
                None,
                &WINDOW_PANES_MODE,
                |context, _| {
                    let (identity, width, height, _) = DisplayPanesModeState::initial_geometry(context, window);
                    let mut state = DisplayPanesModeState::with_screen(
                        server.ui(),
                        identity,
                        Some(session),
                        Size {
                            width,
                            height,
                        },
                    );
                    state.configure(&target, 0, false, Some(false));
                    let mut selection = Box::<PreparedCommand>::default();
                    selection.set_retained_client(Some(
                        server
                            .clients()
                            .pins()
                            .retain(client),
                    ));
                    state.set_selection(Some(selection));
                    context.install_state(state, false);
                    true
                },
                ModeInitArgs {
                    item: None,
                    target: Some(&target),
                    arguments: None
                },
                false
            ));
            assert!(window_zoom::zoom(server, pane));
            for name in [b"window-unzoomed".as_slice(), b"window-layout-changed"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(name, SinkKind::HookEvent);
            }
            run(server, pane, client, window);
        }

        #[test]
        fn pane_destruction_unzooms_before_releasing_the_display_panes_owner() {
            with_selection(|server, pane, client, window| {
                let clients = server.clients();
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    Some(2),
                    "registration and prepared selection pins"
                );
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
                });
                window_lifecycle::free_pane_modes(server, pane);
                assert!(clients.with_clients(|clients| {
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::ALL_REDRAW)
                }));
                assert_eq!(
                    test_fixtures::tags(server),
                    [b"window-unzoomed".to_vec(), b"window-layout-changed".to_vec()]
                );
                assert!(
                    !server
                        .mux()
                        .with_registry(|models| models
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED))
                );
                assert_eq!(
                    test_fixtures::observer_value(server, b"@pins-at-unzoom"),
                    b"2",
                    "unzoom runs before the owner is released"
                );
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    Some(1),
                    "the selection owner is released"
                );
            });
        }

        #[test]
        fn pane_destruction_releases_the_selection_owner() {
            with_selection(|server, pane, client, _| {
                Modes::new(server.ui())
                    .with_current(pane, |context| {
                        window_lifecycle::free_pane_modes(server, pane);
                        let state = context.state::<DisplayPanesModeState>();
                        assert!(
                            state
                                .borrow_mut()
                                .take_selection()
                                .is_none()
                        );
                        assert!(
                            state
                                .borrow()
                                .freed()
                        );
                        assert_eq!(
                            server
                                .clients()
                                .with_clients(|clients| clients.client_pins(client)),
                            Some(1)
                        );
                    })
                    .unwrap();
            });
        }
    }

    mod mode_ports {
        #[test]
        fn visible_screen_ports_choose_initialized_mode_then_return_to_base() {
            use soma_emulator::screen::screen::Screen;
            use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
            use soma_ui::mode::descriptor::ModeInitArgs;
            use soma_ui::mode::modes::Modes;
            use soma_ui::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;

            use crate::{pane_mode, test_fixtures as S, window_lifecycle};

            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let (_, pane) = S::window_with_pane(server);
            server
                .mux()
                .with_registry_and_screens_mut(|_, screens| {
                    screens
                        .get_mut(pane)
                        .unwrap()
                        .base_mut()
                        .set_cursor_x(1);
                });
            assert_eq!(
                server
                    .visible_screens()
                    .read(pane, Screen::cursor_x),
                Some(1)
            );
            assert!(pane_mode::enter(
                server,
                pane,
                None,
                &WINDOW_CLOCK_MODE,
                |context, _| {
                    let mut screen = Screen::default();
                    screen.set_cursor_x(7);
                    let order = server
                        .mux()
                        .ranks()
                        .next();
                    context.install_state(
                        ClockMode::new(
                            Some(Box::new(screen)),
                            0,
                            order,
                            context
                                .id()
                                .deadline_owner(),
                        ),
                        false,
                    );
                    true
                },
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false,
            ));
            let modes = Modes::new(server.ui());
            let pending = modes.insert_entry(pane, None, &WINDOW_PANES_MODE);
            assert!(
                server
                    .ui()
                    .pane_mode_active(pane)
            );
            assert_eq!(
                server
                    .visible_screens()
                    .read(pane, Screen::cursor_x),
                Some(7)
            );
            server
                .visible_screens()
                .write(pane, |screen| screen.set_cursor_x(8));
            assert_eq!(
                server
                    .visible_screens()
                    .read(pane, Screen::cursor_x),
                Some(8)
            );
            assert_eq!(modes.finish_entry(pending, false), None);
            window_lifecycle::free_pane_modes(server, pane);
            assert_eq!(
                server
                    .visible_screens()
                    .read(pane, Screen::cursor_x),
                Some(1)
            );
        }
    }

    use std::rc::Weak;

    use soma_cell::geometry::Size;
    use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
    use soma_language::cmd_list::CmdList;
    use soma_mux::window::windows::Windows;

    use super::{release_window, remove_link, set_link_window};
    use crate::server_borrow::ServerBorrow;
    use crate::test_fixtures::{self as S, RegisteredSession};

    /// Retains a real command block so prompt ownership is visible without a destructor callback.
    fn install_prompt_capture(server: ServerBorrow<'_>, pane: PaneKey) -> Weak<CmdList> {
        use std::rc::Rc;

        use soma_config::options::option_owner::OptionOwner;
        use soma_language::cmd_list::CmdList;
        use soma_queue::prepared_command::PreparedCommand;
        use soma_ui::pane::prompt::{PanePromptSpec, PanePrompts};
        use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_kind::PromptKind;

        // The option block and the prepared prompt share only this test's command list.
        let commands = Rc::new(CmdList::new(
            server
                .clients()
                .queue()
                .list_groups(),
            server
                .mux()
                .widths(),
        ));
        let lifetime = Rc::downgrade(&commands);
        let mut prepared = PreparedCommand::default();
        prepared.set_commands(Some(commands));
        let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
            Box::new(prepared),
            PromptFlags::empty(),
            PromptKind::default(),
            Some(pane),
            Vec::new(),
            0,
            Vec::new(),
        ));
        assert!(
            PanePrompts::new(
                server.ui(),
                server
                    .ui()
                    .prompt()
            )
            .install(pane, None, OptionOwner::GlobalSession, PanePromptSpec::default(), continuation, None)
            .is_none()
        );
        lifetime
    }

    /// Retained children gate parent reclamation and release their model, process and UI resources.
    #[test]
    fn reclaim_retires_ui_before_process_and_model_and_waits_for_last_pane() {
        use std::fs;
        use std::os::unix::ffi::OsStrExt;
        use std::rc::Rc;

        use bstr::BString;
        use soma_config::options::option_def::OptionDef;
        use soma_language::cmd_list::CmdList;
        use soma_mux::window::panes::Panes;
        use soma_test_harness::child_run;

        use crate::editor_file::EditorFile;
        use crate::pane_create;
        let fixture = S::ServerFixture::new();
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let server = fixture.borrow();
        let window = super::create_window(server, 80, 24, 0, 0);
        let first = pane_create::add_pane(server, window, None, 0, Default::default());
        let last = pane_create::add_pane(server, window, Some(first), 0, Default::default());
        let mux = fixture
            .borrow()
            .mux();
        let pane_commands = Rc::new(CmdList::new(
            fixture
                .borrow()
                .clients()
                .queue()
                .list_groups(),
            mux.widths(),
        ));
        let pane_lifetime = Rc::downgrade(&pane_commands);
        let window_commands = Rc::new(CmdList::new(
            fixture
                .borrow()
                .clients()
                .queue()
                .list_groups(),
            mux.widths(),
        ));
        let window_lifetime = Rc::downgrade(&window_commands);
        mux.with_registry_mut(|registry| {
            let definition = OptionDef::find(b"default-client-command").unwrap();
            let pane = registry
                .pane_mut(last)
                .unwrap();
            pane.options_mut()
                .set_default(definition, Some(pane_commands));
            let window = registry
                .window_mut(window)
                .unwrap();
            window
                .options_mut()
                .set_default(definition, Some(window_commands));
        });
        let root = child_run::new_run_root("reclaim-order");
        let path = root.join("process-owner");
        fs::write(&path, b"editor").unwrap();
        assert!(
            server
                .state()
                .pane_editors()
                .install(
                    last,
                    Box::new(EditorFile::new(
                        Some(BString::from(
                            path.as_os_str()
                                .as_bytes()
                        )),
                        Some(42),
                    ))
                )
                .is_none()
        );
        let ui = server.ui();
        let prompt_lifetime = install_prompt_capture(server, last);
        Windows::new(mux).prepare_destroy(window);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .mark_destroyed();
        });
        for pane in [first, last] {
            Panes::new(mux).detach_destroyed_pane(pane);
            Panes::new(mux).finish_pane_destroy(pane);
        }
        super::reclaim_window_storage(server, window);
        assert_eq!(ui.with_window_ui(window, |_| ()), Some(()));
        super::reclaim_pane(server, first);
        assert_eq!(ui.with_window_ui(window, |_| ()), Some(()));
        assert!(
            prompt_lifetime
                .upgrade()
                .is_some()
        );
        assert!(path.exists());
        assert!(mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .is_some()
        }));
        super::reclaim_pane(server, last);
        assert!(
            prompt_lifetime
                .upgrade()
                .is_none()
        );
        assert!(!path.exists());
        assert_eq!(ui.with_window_ui(window, |_| ()), None);
        assert_eq!(pane_lifetime.strong_count(), 0);
        assert_eq!(window_lifetime.strong_count(), 0);
        for pane in [first, last] {
            assert_eq!(ui.with_pane_ui(pane, |_| ()), None);
            assert_eq!(mux.with_pane_process(pane, |_| ()), None);
            assert_eq!(
                mux.screens()
                    .with_pane(pane, |_| ()),
                None
            );
        }
        assert!(mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .is_none()
        }));
    }

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let link_key = mux.with_registry_mut(|registry| {
            let key = registry
                .winlinks_mut()
                .add_winlink(fixture.key(), 0)
                .unwrap();
            registry
                .session_mut(fixture.key())
                .unwrap()
                .set_current_key(Some(key));
            key
        });
        remove_link(server, link_key, None);
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            let current = registry
                .winlink(
                    session
                        .current_key()
                        .unwrap(),
                )
                .unwrap();
            assert!(
                session
                    .windows()
                    .is_empty()
            );
            assert_eq!(session.current_key(), Some(link_key));
            assert_eq!(current.index(), 0);
            assert_eq!(current.key(), Some(link_key));
        });
        let owner = mux.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .assign_current(None);
            registry.remove_winlink(link_key)
        });
        assert!(owner.is_some(), "deferred winlink owner disappeared");
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            assert!(
                session
                    .current_key()
                    .is_none()
            );
            assert!(
                registry
                    .winlink(link_key)
                    .is_none(),
                "teardown releases detached link storage"
            );
        });
    }

    #[test]
    fn destroying_a_zoomed_window_discards_snapshots_without_restoring_pane_geometry() {
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_mux::window::flags::{PaneFlags, WindowFlags};

        use crate::event_dispatch::{self, SinkExecutor};
        use crate::window_zoom;
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            S::record_notification,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
        assert!(window_zoom::zoom(fixture.borrow(), left));
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"window-layout-changed", SinkKind::HookEvent);

        release_window(fixture.borrow(), window, b"zoom teardown");

        assert!(S::observations(fixture.borrow()).is_empty());
        fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                let owner = registry
                    .window_storage(window)
                    .unwrap();
                assert!(owner.destroyed());
                assert!(
                    !owner
                        .flags()
                        .contains(WindowFlags::ZOOMED)
                );
                assert_eq!(owner.layout_root(), None);
                assert_eq!(owner.saved_layout_root(), None);
                for (key, width) in [(left, 81), (right, 40)] {
                    let pane = registry
                        .pane(key)
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        width
                    );
                    assert_eq!(pane.layout_cell(), None);
                    assert_eq!(pane.saved_layout_cell(), None);
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::ZOOMED)
                    );
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                }
            });
    }

    /// Destroying a window retires the model timers of the window and of every pane it held.
    #[test]
    fn destroying_a_window_retires_its_and_its_panes_model_timers() {
        use soma_mux::mux_timer::{MuxTimer, MuxTimerOwner};
        use soma_runtime::runtime_startup;
        use soma_ui::ui_timer::{UiTimer, UiTimerOwner};

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
        let timers = fixture
            .borrow()
            .mux()
            .timers();
        let armed = [
            (MuxTimerOwner::Window(window), MuxTimer::WindowSilenceAlert),
            (MuxTimerOwner::Window(window), MuxTimer::WindowName),
            (MuxTimerOwner::Pane(left), MuxTimer::PaneScrollbar),
            (MuxTimerOwner::Pane(right), MuxTimer::PaneScrollbar),
        ];
        for (owner, kind) in armed {
            timers.arm(owner, kind, timers.new_order(), timers.now());
        }
        let ui_timers = fixture
            .borrow()
            .ui()
            .timers();
        let offset = UiTimerOwner::Window(window);
        ui_timers.arm(offset, UiTimer::WindowOffset, ui_timers.new_order(), ui_timers.now());

        release_window(fixture.borrow(), window, b"timer teardown");

        for (owner, kind) in armed {
            assert!(!timers.is_armed(owner, kind), "{kind:?} outlived {owner:?}");
        }
        assert!(!ui_timers.is_armed(offset, UiTimer::WindowOffset), "offset timer outlived its window");
    }

    mod teardown_order {
        /// Given retained pane storage with live screens, when reclaim sees pins then zero pins,
        /// then the first call is untouched and the final owner drops before its destroyed parent is reclaimed.
        #[test]
        fn final_reclaim_preserves_pinned_storage_and_frees_screens_before_owner_and_parent() {
            use std::rc::Rc;

            use bstr::BString;
            use soma_emulator::input::parser::input_parser::InputOwner;
            use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
            use soma_emulator::screen::screen::Screen;
            use soma_mux::window::panes::Panes;
            use soma_mux::window::windows::Windows;

            use super::install_prompt_capture;
            use crate::{test_fixtures as S, window_lifecycle};
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let ui = fixture
                .borrow()
                .ui();
            S::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            let (window, key) = S::window_with_pane(fixture.borrow());
            let parser = fixture
                .borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
            let input = parser.owner();
            mux.screens()
                .with_pane_mut(key, |screens| {
                    *screens.base_mut() = Screen::default();
                    *screens.status_screen_mut() = Screen::default();
                });
            let characters_before = Rc::strong_count(
                fixture
                    .borrow()
                    .formats()
                    .characters(),
            );
            let mut base = Screen::default();
            let mut status = Screen::default();
            base.init(ui.screen_resources(), 2, 2, 0);
            status.init(ui.screen_resources(), 2, 1, 0);
            ui.with_pane_ui_mut(key, |ui| {
                ui.border_status_line_mut()
                    .cache_expanded(Some(BString::from("border")));
            });
            mux.with_registry_and_screens_mut(|_, screens| {
                let screen = screens
                    .get_mut(key)
                    .unwrap();
                assert!(
                    screen
                        .install_input_parser(parser)
                        .is_none()
                );
                *screen.base_mut() = base;
                *screen.status_screen_mut() = status;
            });
            Windows::new(mux).prepare_destroy(window);
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .mark_destroyed()
            });
            Panes::new(mux).detach_destroyed_pane(key);
            assert_eq!(
                Rc::strong_count(
                    fixture
                        .borrow()
                        .formats()
                        .characters()
                ),
                characters_before + 2
            );
            let prompt_lifetime = install_prompt_capture(fixture.borrow(), key);

            // When / Then
            window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                Some(())
            );
            assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
            ui.with_pane_ui_mut(key, |ui| {
                assert_eq!(
                    ui.border_status_line_mut()
                        .expanded(),
                    Some(&BString::from("border"))
                );
            });
            mux.with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(key)
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .grid()
                        .height(),
                    2
                );
                assert_eq!(
                    pane.status_screen()
                        .grid()
                        .height(),
                    1
                );
            });
            assert!(
                prompt_lifetime
                    .upgrade()
                    .is_some()
            );
            Panes::new(mux).finish_pane_destroy(key);
            window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                None
            );
            assert_eq!(ui.with_pane_ui(key, |_| ()), None);
            assert_eq!(mux.with_pane_process(key, |_| ()), None);
            assert_eq!(
                mux.screens()
                    .with_pane(key, |_| ()),
                None
            );
            assert!(mux.with_registry(|registry| {
                registry
                    .window_storage(window)
                    .is_none()
            }));
            assert!(
                prompt_lifetime
                    .upgrade()
                    .is_none()
            );
            assert_eq!(
                Rc::strong_count(
                    fixture
                        .borrow()
                        .formats()
                        .characters()
                ),
                characters_before
            );
        }
    }

    mod lifecycle {
        use soma_mux::window::windows::Windows;

        use super::*;

        mod orchestration {
            use super::*;

            /// Given a retained window, when a temporary pin is released, then its original ownership remains.
            #[test]
            fn temporary_pins_balance_without_destroying_the_window() {
                // Given
                let fixture = S::ServerFixture::new();
                let mux = fixture
                    .borrow()
                    .mux();
                let key = S::window(fixture.borrow(), Size::default());
                Windows::new(mux).retain_window(key, b"original");

                // When
                Windows::new(mux).retain_window(key, b"temporary");
                release_window(fixture.borrow(), key, b"temporary");

                // Then
                assert_eq!(
                    Windows::new(mux)
                        .reference_state(key)
                        .1,
                    1,
                    "original pin remains"
                );
                mux.with_registry(|registry| {
                    assert!(
                        registry
                            .window(key)
                            .is_some(),
                        "window is still registered"
                    );
                });
            }
        }
    }

    mod teardown {
        /// Destruction releases a real prompt, retires public identity and retains storage for the close barrier.
        #[test]
        fn prompt_cleanup_observes_destroyed_storage_and_no_public_identity() {
            use soma_mux::window::flags::PaneFlags;

            use super::install_prompt_capture;
            use crate::{test_fixtures as S, window_lifecycle};
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let (_, pane) = S::window_with_pane(server);
            let prompt_lifetime = install_prompt_capture(server, pane);
            assert!(
                prompt_lifetime
                    .upgrade()
                    .is_some()
            );

            // When
            window_lifecycle::destroy_pane(fixture.borrow(), pane);

            // Then
            assert!(
                prompt_lifetime
                    .upgrade()
                    .is_none(),
                "cleanup releases the captured command"
            );
            assert_eq!(
                server
                    .ui()
                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                Some(false)
            );
            window_lifecycle::reclaim_pane(server, pane);
            server
                .mux()
                .with_registry(|registry| {
                    let owner = registry
                        .pane(pane)
                        .expect("the close barrier retains storage");
                    assert!(
                        owner
                            .flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                    assert_eq!(registry.pane_key_by_id(owner.id()), None);
                });
        }

        /// Destroying a pane in synchronized output retires the emulator's flush timer with its other timers.
        #[test]
        fn destroying_a_synchronized_pane_retires_its_flush_timer() {
            use soma_emulator::emulator_timer::{EmulatorTimer, EmulatorTimerOwner};
            use soma_runtime::runtime_startup;

            use crate::{test_fixtures as S, window_lifecycle};
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let timers = server
                .ui()
                .emulator()
                .timers();
            let owner = EmulatorTimerOwner::Pane(fixture.pane());
            fixture.parse(b"\x1b[?2026h");
            assert!(timers.is_armed(owner, EmulatorTimer::SynchronizedOutput));

            // When
            window_lifecycle::destroy_pane(server, fixture.pane());

            // Then
            assert!(!timers.is_armed(owner, EmulatorTimer::SynchronizedOutput), "flush timer outlived its pane");
        }
    }

    mod creation {
        /// Given inherited window options, when created, then identity, geometry and timers are initialized.
        #[test]
        fn creation_initializes_owned_state_and_registration() {
            use soma_cell::geometry::Size;
            use soma_config::options::option_def::OptionDef;
            use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
            use soma_runtime::runtime_startup;

            use crate::{test_fixtures as S, window_lifecycle};
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"monitor-silence",
                b"monitor-activity",
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(name).unwrap(), None);
            }
            let expected_scrollbar = (ScrollbarMode::Off, ScrollbarPosition::Right);
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"monitor-activity", 1);

            // When
            let first = window_lifecycle::create_window(fixture.borrow(), 81, 25, 0, 7);
            let second = window_lifecycle::create_window(fixture.borrow(), 40, 12, 9, 0);

            // Then
            for key in [first, second] {
                assert_eq!(
                    fixture
                        .borrow()
                        .ui()
                        .with_window_ui(key, |_| ()),
                    Some(())
                );
                assert!((0..2).any(|index| {
                    mux.mux()
                        .alerts()
                        .queued_window(index)
                        == Some(key)
                }));
            }
            mux.with_registry(|registry| {
                let window = registry
                    .window(first)
                    .unwrap();
                assert_eq!(window.key(), Some(first), "registered key");
                assert_eq!(registry.window_key_by_id(window.id()), Some(first), "public index");
                assert_eq!(
                    window.size(),
                    Size {
                        width: 81,
                        height: 25
                    },
                    "cell dimensions"
                );
                assert_eq!(window.manual_size(), window.size(), "manual dimensions start at cell size");
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 16,
                        height: 7
                    },
                    "defaults apply per axis"
                );
                assert_eq!(window.scrollbar(), expected_scrollbar, "inherited scrollbar options");
                assert_eq!(window.last_layout(), None, "no previous layout");
                assert!(
                    window
                        .offset_deadline_order()
                        .is_some(),
                    "offset timer order"
                );
                assert!(
                    window
                        .activity_time()
                        .as_second()
                        > 0,
                    "activity timestamp"
                );
                let other = registry
                    .window(second)
                    .unwrap();
                assert_ne!(window.id(), other.id(), "distinct public IDs");
                assert_eq!(
                    other.pixels(),
                    Size {
                        width: 9,
                        height: 32
                    },
                    "vertical default"
                );
            });
        }
    }

    mod menu_lifecycle {
        #[test]
        fn destroying_a_window_cancels_its_menu_after_layout_clear_and_before_pane_teardown() {
            use soma_cell::border::BoxLines;
            use soma_cell::geometry::Point;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_mux::window::flags::PaneFlags;
            use soma_mux::window::windows::Windows;
            use soma_runtime::runtime_startup;
            use soma_ui::overlay::menu::{
                Menu, MenuDisplayOptions, MenuFlags, install_menu, prepare_window_menu,
            };

            use super::install_prompt_capture;
            use crate::event_dispatch::{self, SinkExecutor};
            use crate::server_borrow::ServerBorrow;
            use crate::test_fixtures as S;
            use crate::window_lifecycle::release_window;

            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                let window = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                server
                    .mux()
                    .with_registry(|registry| {
                        let window_state = registry
                            .window_storage(window)
                            .unwrap();
                        assert_eq!(registry.window_key_by_id(window_state.id()), Some(window));
                        assert!(
                            window_state
                                .layout_root()
                                .is_some()
                        );
                        assert!(!window_state.destroyed());
                        let pane_state = registry
                            .pane(window_state.panes()[0])
                            .unwrap();
                        assert!(
                            pane_state
                                .layout_cell()
                                .is_some()
                        );
                        assert!(
                            !pane_state
                                .flags()
                                .contains(PaneFlags::DESTROYED)
                        );
                    });
                S::record_tag(server, notification.name());
            }

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let (window, pane) = S::window_with_pane(fixture.borrow());
            Windows::new(
                fixture
                    .borrow()
                    .mux(),
            )
            .retain_window(window, b"menu lifecycle");
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"window-closed", SinkKind::HookEvent);
            let server = fixture.borrow();
            let prompt_alive = install_prompt_capture(server, pane);
            let menu = prepare_window_menu(
                server.ui(),
                Menu::new(
                    server
                        .mux()
                        .widths(),
                    b"owner",
                ),
                window,
                MenuDisplayOptions {
                    flags: MenuFlags::empty(),
                    starting_choice: -1,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                },
            );
            assert_eq!(install_menu(server.ui(), window, menu), Some(()));
            assert!(
                prompt_alive
                    .upgrade()
                    .is_some()
            );

            release_window(fixture.borrow(), window, b"menu lifecycle");

            assert_eq!(S::tags(server), [b"window-closed".to_vec()]);
            assert!(
                prompt_alive
                    .upgrade()
                    .is_none()
            );
            assert_eq!(
                server
                    .ui()
                    .with_window_ui(window, |ui| ui
                        .menu()
                        .is_none()),
                Some(true)
            );
            assert_eq!(
                fixture
                    .borrow()
                    .ui()
                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                Some(false)
            );
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let window_state = registry
                        .window_storage(window)
                        .unwrap();
                    assert!(window_state.destroyed());
                    assert_eq!(registry.window_key_by_id(window_state.id()), None);
                    assert_eq!(window_state.layout_root(), None);
                    assert_eq!(window_state.saved_layout_root(), None);
                    assert!(
                        !window_state
                            .panes()
                            .contains(&pane)
                    );
                    let pane_state = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        pane_state
                            .flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                    assert_eq!(pane_state.layout_cell(), None);
                });
        }
    }

    mod links {
        use soma_mux::window::links::WinLinkMap;

        use super::*;

        /// Given pinned windows, when a link is attached twice, rebound and removed, then ownership balances.
        #[test]
        fn rebinding_and_removing_preserve_pins_and_reverse_links() {
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let session = S::session(fixture.borrow(), b"rebind");
            let (first, link) = window_and_link(fixture.borrow(), session, 0);
            let (second, _) = window_and_link(fixture.borrow(), session, 1);

            // When
            set_link_window(fixture.borrow(), link, first);
            set_link_window(fixture.borrow(), link, first);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    1,
                    "same-window attach is a no-op"
                );
                assert_eq!(
                    registry
                        .window(first)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
            });
            set_link_window(fixture.borrow(), link, second);

            // Then
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .pins,
                    1
                );
                let first_window = registry
                    .window(first)
                    .unwrap();
                assert!(
                    first_window
                        .winlinks()
                        .is_empty()
                );
                assert_eq!(
                    registry
                        .window(second)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
                assert_eq!(
                    registry
                        .winlink(link)
                        .unwrap()
                        .window_key(),
                    Some(second)
                );
            });

            // When / Then
            remove_link(fixture.borrow(), link, None);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(0),
                    None
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .pins,
                    1
                );
                let second_window = registry
                    .window(second)
                    .unwrap();
                assert!(
                    second_window
                        .winlinks()
                        .is_empty()
                );
            });
        }

        /// Given a detached map, when its link is removed, then only that map loses the index.
        #[test]
        fn detached_removal_leaves_the_session_map_untouched() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = S::session(fixture.borrow(), b"detached");
            let (window, link) = window_and_link(fixture.borrow(), session, 3);
            set_link_window(fixture.borrow(), link, window);
            let mut detached = WinLinkMap::from([(3, link)]);

            // When
            remove_link(fixture.borrow(), link, Some(&mut detached));

            // Then
            assert!(detached.is_empty());
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .session(session)
                            .unwrap()
                            .winlink_at_index(3),
                        Some(link)
                    );
                    assert_eq!(
                        registry
                            .window_usage(window)
                            .unwrap()
                            .links,
                        0
                    );
                    assert_eq!(
                        registry
                            .window_usage(window)
                            .unwrap()
                            .pins,
                        1
                    );
                });
        }
    }

    fn window_and_link(server: ServerBorrow<'_>, session: SessionKey, index: i32) -> (WindowKey, WinLinkKey) {
        let window = S::window(server, Size::default());
        Windows::new(server.mux()).retain_window(window, b"fixture");
        let link = server
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, index)
                    .unwrap()
            });
        (window, link)
    }
}
