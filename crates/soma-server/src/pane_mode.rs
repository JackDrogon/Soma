use soma_events::payload::window_notifications::PaneModeNotification::{Changed, Entered, Exited};
use soma_events::payload::window_notifications::pane_mode_notification;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_ui::mode::descriptor::{ModeInitArgs, WindowModeDescriptor};
use soma_ui::mode::id::ModeId;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::{ModeFreed, Modes};
use soma_ui::mode::panes::flags::WindowPanesFlags;

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;
use crate::layout_fix::fix_panes;
use crate::server_actions::ServerActions;

/// Stack admission result; only a newly inserted entry needs initialization before completion.
#[must_use]
enum EntryBegin {
    AlreadyCurrent,
    Reused(EntryTicket),
    NeedsInit(EntryTicket),
}

/// Single-use completion authority for the exact admitted entry and its original transition context.
#[must_use]
struct EntryTicket {
    id: ModeId,
    original_window: WindowKey,
    previous: Option<&'static WindowModeDescriptor>,
    descriptor: &'static WindowModeDescriptor,
}

/// Enters through a transient initializer without retaining owner-store borrows across callbacks.
/// Returns false when the mode is already current, rejects initialization or removes itself during init.
/// The entry stores only its kind and installed state. Port of `window_pane_set_mode()`.
///
/// # Panics
/// Panics if required pane/window/entry storage is absent outside supported reentrant removal.
pub fn enter(
    server: ServerBorrow<'_>,
    pane: PaneKey,
    source_pane: Option<PaneKey>,
    descriptor: &'static WindowModeDescriptor,
    init: impl FnOnce(&mut ModeCtx<'_>, ModeInitArgs<'_>) -> bool,
    args: ModeInitArgs<'_>,
    kill: bool,
) -> bool {
    // Step 1: settle stack admission before running the initializer.
    let begin = begin_entry(server, pane, source_pane, descriptor);
    // Step 2: only newly inserted entries run initialization, outside store borrows.
    let (ticket, initialized) = match begin {
        EntryBegin::AlreadyCurrent => return false,
        EntryBegin::Reused(ticket) => (ticket, None),
        EntryBegin::NeedsInit(ticket) => {
            let initialized = Modes::new(server.ui())
                .with_mode(ticket.id, |context| init(context, args))
                .expect("new mode entry disappeared before initialization");
            (ticket, Some(initialized))
        }
    };
    // Step 3: finish the admitted transition before returning to the caller.
    finish_entry(server, ticket, initialized, kill)
}

/// Begins `window_pane_set_mode()` without choosing or executing an initializer.
/// Registered target/source storage must remain available outside supported initializer reentry.
fn begin_entry(
    server: ServerBorrow<'_>,
    pane_key: PaneKey,
    source_pane: Option<PaneKey>,
    descriptor: &'static WindowModeDescriptor,
) -> EntryBegin {
    // Step 1: sample the original window before settling a non-stackable entry's exit.
    let current = server
        .ui()
        .with_pane_ui(pane_key, |ui| ui.current_mode_descriptor())
        .flatten();
    let original_window = server
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mode pane disappeared");
            pane.window_key()
                .expect("mode pane window key")
        });
    if let Some(current) = current {
        if current
            .kind()
            .same_as(descriptor.kind())
        {
            return EntryBegin::AlreadyCurrent;
        }
        if current
            .flags()
            .contains(WindowPanesFlags::NO_STACK)
        {
            reset_pane(server, pane_key);
        }
    }
    // Step 2: requery only after teardown and kill have finished, before reusing or stacking an entry.
    let (previous, existing) = server
        .ui()
        .with_pane_ui(pane_key, |pane| {
            let previous = pane.current_mode_descriptor();
            let existing = pane
                .mode_ids()
                .iter()
                .position(|&id| {
                    pane.mode_entry(id)
                        .kind()
                        .same_as(descriptor.kind())
                });
            (previous, existing)
        })
        .expect("mode pane ui disappeared");
    let modes = Modes::new(server.ui());
    let id = match existing {
        Some(index) => modes.reuse_entry(pane_key, index),
        None => modes.insert_entry(pane_key, source_pane, descriptor),
    };
    let ticket = EntryTicket {
        id,
        original_window,
        previous,
        descriptor,
    };
    match existing {
        Some(_) => EntryBegin::Reused(ticket),
        None => EntryBegin::NeedsInit(ticket),
    }
}

/// Completes an admitted entry; pass `Some(result)` after initialization and `None` for reuse.
/// Rejected or reentrantly removed new entries publish no entry transition.
fn finish_entry(server: ServerBorrow<'_>, ticket: EntryTicket, initialized: Option<bool>, kill: bool) -> bool {
    // Step 1: only successful, retained new entries may supply the visible screen.
    let modes = Modes::new(server.ui());
    if let Some(initialized) = initialized
        && modes
            .finish_entry(ticket.id, initialized)
            .is_none()
    {
        return false;
    }
    // Step 2: commit flags and geometry before firing each synchronous transition notification.
    let mode_id = ticket.id;
    let window = modes.mark_entered(mode_id, i32::from(kill));
    fix_panes(server, ticket.original_window, None);

    // Step 3: publish the tail of window_pane_set_mode in C order, before returning to the caller.
    let previous_name = ticket
        .previous
        .map(|mode| {
            mode.name()
                .as_bytes()
        });
    let name = ticket
        .descriptor
        .name()
        .as_bytes();
    let actions = ServerActions::new(server);
    actions.redraw_window_borders(window);
    actions.status_window(window);
    let notification =
        pane_mode_notification(server.mux(), Entered, mode_id.pane(), previous_name, Some(name), true);
    event_dispatch::fire(server, notification);
    let notification =
        pane_mode_notification(server.mux(), Changed, mode_id.pane(), previous_name, Some(name), true);
    event_dispatch::fire(server, notification);
    true
}

/// Frees the current mode and its client pin before restoring the next, then announces the exit
/// and settles kill-on-exit immediately after the two mode notifications.
/// Port of `window_pane_reset_mode()`; a missing pane or empty stack is a no-op.
pub fn reset_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let modes = Modes::new(server.ui());
    // Step 1: unstack and free the current mode.
    let Some(mut released) = modes.release_current(pane) else {
        return;
    };
    // Step 2: settle free effects before restoring the next mode.
    settle_free(server, released.freed_mut());
    let actions = ServerActions::new(server);
    // Step 3: restore the next mode only after teardown has finished.
    let exited = modes.mark_exited(released);
    // Step 4: fix the layout before the new view is announced.
    fix_panes(server, exited.window(), None);
    // Step 5: redraw and fire exited before changed.
    actions.redraw_window_borders(exited.window());
    actions.status_window(exited.window());
    let notification = pane_mode_notification(
        server.mux(),
        Exited,
        exited
            .id()
            .pane(),
        Some(exited.exited_name()),
        exited.current_name(),
        false,
    );
    event_dispatch::fire(server, notification);
    let notification = pane_mode_notification(
        server.mux(),
        Changed,
        exited
            .id()
            .pane(),
        Some(exited.exited_name()),
        exited.current_name(),
        false,
    );
    event_dispatch::fire(server, notification);
    let outcome = Modes::finish_exit(exited);

    if let Some(pane) = outcome.kill {
        ServerActions::new(server).kill_pane(pane);
    }
}

/// Rechecks membership after each complete reset, including its kill and any reentrant mode changes.
/// Port of `window_pane_reset_mode_all()`; absent panes and empty stacks finish without effects.
pub fn reset_all(server: ServerBorrow<'_>, pane: PaneKey) {
    while server
        .ui()
        .with_pane_ui(pane, |ui| {
            ui.current_mode_id()
                .is_some()
        })
        .unwrap_or(false)
    {
        reset_pane(server, pane);
    }
}

/// Settles one VIEW free at its original point, before restore-next or further pane destruction.
pub(super) fn settle_free(server: ServerBorrow<'_>, freed: &mut ModeFreed) {
    // Step 1: settle window_panes_free redraw requests before its temporary zoom is undone.
    let actions = ServerActions::new(server);
    if let Some(window) = freed.redraw_window {
        actions.redraw_window(window);
        actions.redraw_window_borders(window);
        actions.status_window(window);
    }
    if let Some(request) = freed
        .unzoom
        .take()
    {
        actions.unzoom_window(request.window);
    }
    // Step 2: C releases the selection after unzoom, before restore-next and its mode notifications.
    if let Some(pin) = freed
        .released_pin
        .take()
    {
        let clients = server.clients();
        clients
            .pins()
            .release(pin);
    }
}

#[cfg(test)]
mod tests {
    use soma_emulator::screen::screen::Screen;
    use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};

    fn install_mode_screen(
        server: super::ServerBorrow<'_>,
        pane: super::PaneKey,
        screen: Screen,
    ) -> super::ModeId {
        assert!(super::enter(
            server,
            pane,
            None,
            &WINDOW_CLOCK_MODE,
            |context, _| {
                let order = server
                    .mux()
                    .deadlines()
                    .new_deadline_order();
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
            super::ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));
        server
            .ui()
            .with_pane_ui(pane, |ui| {
                ui.current_mode_id()
                    .unwrap()
            })
            .unwrap()
    }

    fn set_cursor_style(server: super::ServerBorrow<'_>, screen: &mut Screen, bytes: &[u8]) {
        use soma_emulator::input::parser::input_parser::InputOwner;
        use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
        use soma_emulator::input::parser::pane::input_parse_screen;

        server.with_input(None, |input| {
            let handle = InputParserHandle::new(input, InputOwner::default());
            input
                .emulator()
                .with_input_parser(handle.owner(), |parser| {
                    input_parse_screen(input, parser, screen, None, Default::default(), bytes);
                })
                .unwrap();
            handle.release(input);
        });
    }

    use crate::test_fixtures as S;

    mod terminal_state {
        use super::S;

        /// Builtins read the visible screen at expansion time, not when the tree is assembled.
        #[test]
        fn key_mode_follows_visible_screen_after_tree_creation() {
            use soma_emulator::screen::screen::{Screen, ScreenMode};

            use super::install_mode_screen;
            use crate::pane_mode;

            let fixture = S::PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            let mut tree = S::format_tree(server);
            server
                .mux()
                .with_registry(|registry| tree.set_pane(registry.pane(pane)));
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"VT10x");

            let mut screen = Screen::default();
            screen.insert_mode(ScreenMode::EXTENDED_KEYS_2);
            install_mode_screen(server, pane, screen);
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"Ext 2");

            pane_mode::reset_all(server, pane);
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"VT10x");
        }
    }

    /// Mode transitions publish scrollbar admission before initialization; hit testing reads mux, not UI storage.
    #[test]
    fn mode_enter_exit_updates_mux_scrollbar_geometry_for_pane_at() {
        use soma_kernel::geometry::{Point, Size};
        use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
        use soma_mux::window::windows::Windows;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::panes::display_panes_mode_state::{DisplayPanesModeState, WINDOW_PANES_MODE};

        use crate::layout_fix::resize_pane;
        use crate::pane_mode::{enter, reset_pane};
        use crate::test_fixtures::PaneFixture;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let key = fixture.pane();
        let window = mux.with_registry_mut(|registry| {
            let window = registry
                .pane(key)
                .unwrap()
                .window_key()
                .unwrap();
            let owner = registry
                .window_mut(window)
                .unwrap();
            owner.set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
            // Hiding follows the window's active pane, so the fixture pane must be the active one.
            owner.set_active(Some(key));
            window
        });
        Windows::new(mux).set_zoomed(window, true);
        for (phase, hidden) in [(0, false), (1, true), (2, false)] {
            if phase == 1 {
                assert!(enter(
                    server,
                    key,
                    None,
                    &WINDOW_PANES_MODE,
                    |context, _| {
                        context
                            .ui()
                            .mux()
                            .with_registry(|registry| {
                                let pane = registry
                                    .pane(context.pane_key())
                                    .unwrap();
                                assert!(
                                    pane.scrollbar_mode()
                                        .hides
                                );
                            });
                        let ui = context.ui();
                        let (pane, width, height, _) = DisplayPanesModeState::initial_geometry(context, window);
                        context.install_state(
                            DisplayPanesModeState::with_screen(
                                ui,
                                pane,
                                None,
                                Size {
                                    width,
                                    height,
                                },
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
            } else if phase == 2 {
                reset_pane(server, key);
                mux.with_registry(|registry| {
                    assert!(
                        !registry
                            .pane(key)
                            .unwrap()
                            .scrollbar_mode()
                            .hides
                    );
                });
            }
            // Hold content geometry fixed so the hit witnesses scrollbar admission, not layout resizing.
            resize_pane(
                server,
                key,
                Size {
                    width: 8,
                    height: 3,
                },
            );
            let hit_x = mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.set_position(Point {
                    x: 4,
                    y: 1,
                });
                assert_eq!(
                    pane.scrollbar_mode()
                        .hides,
                    hidden
                );
                let style = pane.scrollbar_style();
                let width = style.scrollbar_width() + style.scrollbar_pad();
                assert!(width > 0);
                12 + width as u32
            });
            server
                .ui()
                .with_pane_ui_mut(key, |_| {
                    assert_eq!(Windows::new(mux).pane_at(window, hit_x, 2), (!hidden).then_some(key));
                });
        }
    }

    mod activation {
        use std::rc::Rc;

        use bstr::{BString, ByteSlice};
        use soma_emulator::pane_screens::ScreenFlags;
        use soma_emulator::screen::default_cursor::CursorStyle;
        use soma_emulator::screen::screen::Screen;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_format::format_tree::FormatTree;
        use soma_kernel::model_key::PaneKey;
        use soma_mux::window::flags::PaneFlags;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;
        use soma_ui::mode::copy::mode::{self, WINDOW_VIEW_MODE};
        use soma_ui::mode::descriptor::{ModeInitArgs, WindowModeDescriptor};
        use soma_ui::mode::mode_ctx::ModeCtx;
        use soma_ui::mode::modes::Modes;

        use super::{install_mode_screen, set_cursor_style};
        use crate::event_dispatch::{self, SinkExecutor};
        use crate::pane_mode::{enter, reset_pane};
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures as S;

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_transition,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        fn enter_mode(
            server: ServerBorrow<'_>,
            pane: PaneKey,
            descriptor: &'static WindowModeDescriptor,
            init: impl FnOnce(&mut ModeCtx<'_>, ModeInitArgs<'_>) -> bool,
            kill: bool,
        ) -> bool {
            enter(
                server,
                pane,
                None,
                descriptor,
                init,
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None,
                },
                kill,
            )
        }

        fn init(server: ServerBorrow<'_>, context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            let mut tree = FormatTree::new_with_defaults(
                context
                    .input()
                    .formats(),
                None,
                None,
                None,
                None,
                Some(context.pane_key()),
            );
            let previous_cursor = tree.expand(b"#{cursor_shape}");
            let mut screen = Screen::default();
            let ui = context.ui();
            screen.init(ui.screen_resources(), 39, 24, 0);
            set_cursor_style(server, &mut screen, b"\x1b[5 q");
            let order = ui
                .mux()
                .deadlines()
                .new_deadline_order();
            let state = context.install_state(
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
            assert!(Rc::ptr_eq(&state, &context.state::<ClockMode>()));
            assert_eq!(
                state
                    .borrow_mut()
                    .screen_mut()
                    .cursor_style(),
                CursorStyle::Bar
            );
            assert_eq!(tree.expand(b"#{cursor_shape}"), previous_cursor);
            true
        }

        fn reject(_context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            false
        }

        fn trace_transitions(server: ServerBorrow<'_>) {
            for name in [b"pane-mode-entered".as_slice(), b"pane-mode-exited", b"pane-mode-changed"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(name, SinkKind::HookEvent);
            }
        }

        fn observe_transition(server: ServerBorrow<'_>, notification: &Notification) {
            let data = notification.data();
            // The active-pane change also carries a `pane` key, so it is told apart by name.
            if notification.name() == b"window-pane-changed" {
                server
                    .mux()
                    .with_registry(|registry| {
                        let window = registry
                            .window(
                                data.window_key(b"window")
                                    .unwrap(),
                            )
                            .unwrap();
                        assert_eq!(data.pane_key(b"new_pane"), window.active_key());
                        assert_ne!(data.pane_key(b"old_pane"), window.active_key());
                    });
                S::record_tag(server, b"kill");
                return;
            }
            let pane = data
                .pane_key(b"pane")
                .expect("mode transitions name their pane");
            let entering = data.get(b"current_mode") == Some(b"clock-mode".as_bstr());
            let (previous, current, entered) = if entering {
                (b"view-mode".as_slice(), b"clock-mode".as_slice(), b"1".as_slice())
            } else {
                (b"clock-mode".as_slice(), b"view-mode".as_slice(), b"0".as_slice())
            };
            assert_eq!(data.get(b"previous_mode"), Some(previous.as_bstr()));
            assert_eq!(data.get(b"current_mode"), Some(current.as_bstr()));
            let mode_entered = data
                .public_fields()
                .find(|field| field.name() == b"mode_entered")
                .unwrap();
            assert_eq!(
                mode_entered
                    .render(server.events())
                    .as_ref(),
                entered
            );
            server
                .mux()
                .with_registry(|registry| {
                    let window_key = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    assert_eq!(data.window_key(b"window"), Some(window_key));
                    assert!(
                        registry
                            .window(window_key)
                            .unwrap()
                            .panes()
                            .contains(&pane)
                    );
                });
            let label = match notification.name() {
                b"pane-mode-entered" => b"entered".as_slice(),
                b"pane-mode-exited" => b"exited",
                b"pane-mode-changed" => b"changed",
                name => panic!("unexpected transition {name:?}"),
            };
            S::record_tag(server, label);
        }

        #[test]
        fn transition_payloads_do_not_retain_panes() {
            use soma_mux::window::panes::Panes;

            use crate::window_lifecycle;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            let (_, pane, _) = S::split_window(server, 80, 24);
            let panes = Panes::new(server.mux());
            assert!(enter_mode(server, pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            trace_transitions(server);
            assert!(enter_mode(
                server,
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| init(server, context, args),
                false
            ));
            assert!(
                panes
                    .take_reclaimable_pane(pane)
                    .is_none(),
                "live pane lost its owner"
            );
            reset_pane(server, pane);
            assert!(
                panes
                    .take_reclaimable_pane(pane)
                    .is_none(),
                "mode exit released the live pane"
            );
            window_lifecycle::destroy_pane(server, pane);
            let _ = panes.take_destroyed_pane_lifecycle(pane);
            panes.finish_pane_destroy(pane);
            window_lifecycle::reclaim_pane(server, pane);
            assert!(
                server
                    .mux()
                    .with_registry(|registry| registry
                        .pane(pane)
                        .is_none())
            );
        }

        /// Given a stacked mode, entering and resetting publish separate, ordered transition payloads.
        #[test]
        fn transitions_publish_entered_or_exited_before_changed() {
            // View mode arms its refresh deadline on a Tokio timer.
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let (_, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            assert!(enter_mode(fixture.borrow(), pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            let previous = fixture
                .borrow()
                .ui()
                .with_pane_ui(pane, |ui| ui.current_mode_id())
                .flatten()
                .unwrap();
            trace_transitions(fixture.borrow());

            assert!(enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| init(fixture.borrow(), context, args),
                false
            ));
            reset_pane(fixture.borrow(), pane);

            assert_eq!(
                S::tags(fixture.borrow()),
                [b"entered".to_vec(), b"changed".to_vec(), b"exited".to_vec(), b"changed".to_vec()]
            );
            assert_eq!(
                fixture
                    .borrow()
                    .ui()
                    .with_pane_ui(pane, |ui| ui.current_mode_id()),
                Some(Some(previous))
            );
        }

        /// Given a kill-on-exit mode, both exit notifications run before kill changes active-pane membership.
        #[test]
        fn kill_on_exit_follows_both_notifications() {
            // View mode arms its refresh deadline on a Tokio timer.
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let (window, pane, survivor) = S::split_window(fixture.borrow(), 80, 24);
            assert!(enter_mode(fixture.borrow(), pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            assert!(enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| init(fixture.borrow(), context, args),
                true
            ));
            trace_transitions(fixture.borrow());
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"window-pane-changed", SinkKind::HookEvent);

            reset_pane(fixture.borrow(), pane);

            assert_eq!(S::tags(fixture.borrow()), [b"exited".to_vec(), b"changed".to_vec(), b"kill".to_vec()]);
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(window.active_key(), Some(survivor));
                    assert!(
                        !window
                            .panes()
                            .contains(&pane)
                    );
                });
        }

        /// Given a pane, when a mode initializes with a reentrant format read and is selected again, then its ID stays.
        #[test]
        fn selecting_the_current_mode_preserves_its_identity() {
            // Given
            let fixture = S::ServerFixture::new();
            let (_, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            let mux = fixture
                .borrow()
                .mux();
            // When
            assert!(enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| init(fixture.borrow(), context, args),
                false
            ));
            let ui = fixture
                .borrow()
                .ui();
            let id = ui
                .with_pane_ui(pane, |ui| ui.current_mode_id())
                .unwrap();
            assert!(id.is_some());
            let state = Modes::new(ui)
                .with_current(pane, |context| context.state::<ClockMode>())
                .unwrap();
            {
                let mut state = state.borrow_mut();
                set_cursor_style(fixture.borrow(), state.screen_mut(), b"\x1b[3 q");
            }
            ui.with_mode(|input| {
                let mut tree =
                    FormatTree::new_with_defaults(input.formats(), None, None, None, None, Some(pane));
                assert_eq!(tree.expand(b"#{cursor_shape}"), BString::from("underline"));
            });
            Modes::new(ui)
                .with_current(pane, |context| {
                    assert!(Rc::ptr_eq(&state, &context.state::<ClockMode>()));
                })
                .unwrap();
            assert!(!enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |_, _| panic!("current mode initialized twice"),
                false
            ));

            // Then
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                ui.with_pane_ui(pane.model_key(), |ui| {
                    assert_eq!(ui.current_mode_id(), id);
                    assert_eq!(
                        ui.mode_ids()
                            .len(),
                        1
                    );
                });
                assert!(
                    pane.flags()
                        .contains(PaneFlags::CHANGED)
                        && mux
                            .screens()
                            .flags(pane.model_key())
                            .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                );
            });
        }

        /// Given a visible mode, when a new mode rejects initialization, then its entry disappears and the old screen stays.
        #[test]
        fn rejected_initialization_restores_the_previous_mode() {
            // Given
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let (_, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .borrow()
                    .ui()
                    .screen_resources(),
                80,
                24,
                0,
            );
            set_cursor_style(fixture.borrow(), &mut screen, b"\x1b[5 q");
            let previous = install_mode_screen(fixture.borrow(), pane, screen);
            trace_transitions(fixture.borrow());

            // When
            assert!(!enter_mode(fixture.borrow(), pane, &WINDOW_VIEW_MODE, reject, false));

            // Then
            assert!(S::tags(fixture.borrow()).is_empty(), "rejected initialization published a mode transition");
            fixture
                .borrow()
                .ui()
                .with_pane_ui(pane, |pane| {
                    assert_eq!(pane.current_mode_id(), Some(previous));
                    assert_eq!(pane.mode_ids(), &[previous]);
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Bar
                    );
                });
        }

        /// C window.c:1828-1846 publishes init before layout damage, then entered before changed.
        #[test]
        fn initialization_precedes_layout_invalidation_and_entered_changed() {
            fn initialize(server: ServerBorrow<'_>, context: &mut ModeCtx<'_>, args: ModeInitArgs<'_>) -> bool {
                let ui = context.ui();
                ui.with_pane_ui(context.pane_key(), |ui| {
                    assert_eq!(ui.current_mode_id(), Some(context.id()));
                    assert_eq!(
                        ui.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Underline
                    );
                });
                ui.mux()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(context.pane_key())
                            .unwrap();
                        // The split's left pane is 40 wide; the test resizes its cell to 38 before entering.
                        assert_eq!(
                            pane.size()
                                .width,
                            40,
                            "layout ran before init"
                        );
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::CHANGED)
                        );
                    });
                let initialized = init(server, context, args);
                context.set_prefix(73);
                initialized
            }

            static ORDER_SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                |server, notification| {
                    let pane = notification
                        .data()
                        .pane_key(b"pane")
                        .unwrap();
                    let mux = server.mux();
                    Modes::new(server.ui())
                        .with_current(pane, |context| assert_eq!(context.prefix(), 73))
                        .unwrap();
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| {
                            assert_eq!(
                                ui.visible_mode()
                                    .unwrap()
                                    .with_screen(Screen::cursor_style),
                                CursorStyle::Bar
                            );
                        });
                    mux.with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert_eq!(
                            pane.size()
                                .width,
                            38
                        );
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::CHANGED)
                        );
                        assert!(
                            mux.screens()
                                .flags(pane.model_key())
                                .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                        );
                        if notification.name() != b"pane-resized" {
                            let generation: u64 = String::from_utf8(S::observer_value(server, b"@generation"))
                                .unwrap()
                                .parse()
                                .unwrap();
                            assert!(
                                registry
                                    .window(
                                        pane.window_key()
                                            .unwrap()
                                    )
                                    .unwrap()
                                    .redraw_scene_generation()
                                    > generation
                            );
                        }
                    });
                    let label = match notification.name() {
                        b"pane-resized" => b"layout".as_slice(),
                        b"pane-mode-entered" => b"entered",
                        b"pane-mode-changed" => b"changed",
                        name => panic!("unexpected notification {name:?}"),
                    };
                    S::record_tag(server, label);
                },
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            // View mode arms its refresh deadline on a Tokio timer.
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&ORDER_SINKS);
            let (window, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            let mux = fixture
                .borrow()
                .mux();
            let mut previous = Screen::default();
            previous.init(
                fixture
                    .borrow()
                    .ui()
                    .screen_resources(),
                80,
                24,
                0,
            );
            set_cursor_style(fixture.borrow(), &mut previous, b"\x1b[3 q");
            assert!(enter_mode(fixture.borrow(), pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            Modes::new(
                fixture
                    .borrow()
                    .ui(),
            )
            .with_current(pane, |context| {
                *context
                    .state::<CopyModeState>()
                    .borrow_mut()
                    .screen_mut() = previous;
            })
            .unwrap();
            let generation = mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.remove_flags(PaneFlags::CHANGED);
                mux.screens()
                    .remove_flags(pane.model_key(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
                let cell = pane
                    .layout_cell()
                    .unwrap();
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window
                    .layout_mut()
                    .set_size(cell, 38, 24, 0, 0);
                window.redraw_scene_generation()
            });
            S::set_observer_value(
                fixture.borrow(),
                b"@generation",
                generation
                    .to_string()
                    .as_bytes(),
            );
            for event in [b"pane-resized".as_slice(), b"pane-mode-entered", b"pane-mode-changed"] {
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(event, SinkKind::HookEvent);
            }

            assert!(enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| initialize(fixture.borrow(), context, args),
                false
            ));
            assert_eq!(
                S::tags(fixture.borrow()),
                [b"layout".to_vec(), b"entered".to_vec(), b"changed".to_vec()]
            );
        }

        /// C window.c:1815-1822 moves an existing stacked entry to the front without initializing it again.
        #[test]
        fn selecting_a_stacked_mode_reuses_its_identity_and_state() {
            fn unexpected_init(_context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
                panic!("stacked mode was initialized twice");
            }

            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let (_, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            assert!(enter_mode(
                fixture.borrow(),
                pane,
                &WINDOW_CLOCK_MODE,
                |context, args| init(fixture.borrow(), context, args),
                false
            ));
            let ui = fixture
                .borrow()
                .ui();
            let (original, state) = Modes::new(ui)
                .with_current(pane, |context| (context.id(), context.state::<ClockMode>()))
                .unwrap();
            assert!(enter_mode(fixture.borrow(), pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            let previous = ui
                .with_pane_ui(pane, |ui| ui.current_mode_id())
                .flatten()
                .unwrap();
            trace_transitions(fixture.borrow());

            assert!(enter_mode(fixture.borrow(), pane, &WINDOW_CLOCK_MODE, unexpected_init, false));

            ui.with_pane_ui(pane, |ui| assert_eq!(ui.mode_ids(), &[original, previous]));
            Modes::new(ui)
                .with_current(pane, |context| {
                    assert_eq!(context.id(), original);
                    assert!(Rc::ptr_eq(&state, &context.state::<ClockMode>()));
                })
                .unwrap();
            assert_eq!(S::tags(fixture.borrow()), [b"entered".to_vec(), b"changed".to_vec()]);
        }

        /// C window.c:1865-1889 unlinks and frees before resizing the survivor and publishing exit notices.
        #[test]
        fn reset_frees_before_restoring_next_and_clears_unseen_at_base() {
            static RESET_SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                |server, notification| {
                    let pane = notification
                        .data()
                        .pane_key(b"pane")
                        .unwrap();
                    let size = server
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .pane(pane)
                                .unwrap()
                                .size()
                        });
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| {
                            assert!(
                                ui.mode_ids()
                                    .len()
                                    <= 1,
                                "exited mode was retained"
                            );
                            if let Some(visible) = ui.visible_mode() {
                                assert_eq!(visible.with_screen(Screen::cursor_style), CursorStyle::Underline);
                                assert_eq!(
                                    visible.with_screen(|screen| (
                                        screen
                                            .grid()
                                            .width(),
                                        screen
                                            .grid()
                                            .height()
                                    )),
                                    (size.width, size.height)
                                );
                            } else {
                                assert!(
                                    ui.current_mode_id()
                                        .is_none()
                                );
                            }
                        });
                    let _ = Modes::new(server.ui()).with_current(pane, |context| {
                        assert_eq!(context.prefix(), 42);
                    });
                    server
                        .mux()
                        .with_registry(|registry| {
                            let flags = registry
                                .pane(pane)
                                .unwrap()
                                .flags();
                            assert!(flags.contains(PaneFlags::CHANGED));
                            assert!(
                                server
                                    .mux()
                                    .screens()
                                    .flags(pane)
                                    .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                            );
                            if notification
                                .data()
                                .get(b"current_mode")
                                == Some(b"".as_bstr())
                            {
                                assert!(!flags.contains(PaneFlags::UNSEENCHANGES));
                            }
                        });
                    let label = match notification.name() {
                        b"pane-mode-exited" => b"exited".as_slice(),
                        b"pane-mode-changed" => b"changed",
                        name => panic!("unexpected notification {name:?}"),
                    };
                    S::record_tag(server, label);
                },
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&RESET_SINKS);
            let (window, pane, _) = S::split_window(fixture.borrow(), 80, 24);
            let server = fixture.borrow();
            let ui = fixture
                .borrow()
                .ui();
            let mux = fixture
                .borrow()
                .mux();
            assert!(enter_mode(server, pane, &WINDOW_VIEW_MODE, mode::window_copy_view_init, false));
            let next = Modes::new(ui)
                .with_current(pane, |context| {
                    context.set_prefix(42);
                    set_cursor_style(
                        server,
                        context
                            .state::<CopyModeState>()
                            .borrow_mut()
                            .screen_mut(),
                        b"\x1b[3 q",
                    );
                    context.id()
                })
                .unwrap();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 40, 24, 0);
            let current = install_mode_screen(server, pane, screen);
            let released = Modes::new(ui)
                .with_mode(current, |context| Rc::downgrade(&context.state::<ClockMode>()))
                .unwrap();
            mux.with_registry_mut(|registry| {
                let model = registry
                    .pane_mut(pane)
                    .unwrap();
                model.insert_flags(PaneFlags::UNSEENCHANGES);
                let cell = model
                    .layout_cell()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut()
                    .set_size(cell, 38, 24, 0, 0);
            });
            for event in [b"pane-mode-exited".as_slice(), b"pane-mode-changed"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(event, SinkKind::HookEvent);
            }

            reset_pane(server, pane);
            assert!(
                released
                    .upgrade()
                    .is_none(),
                "exited mode state was retained"
            );
            assert_eq!(Modes::new(ui).with_mode(current, |_| ()), None);
            assert_eq!(ui.with_pane_ui(pane, |ui| ui.current_mode_id()), Some(Some(next)));
            reset_pane(server, pane);
            reset_pane(server, pane);
            assert_eq!(
                S::tags(server),
                [b"exited".to_vec(), b"changed".to_vec(), b"exited".to_vec(), b"changed".to_vec()]
            );
            assert!(!mux.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .flags()
                    .contains(PaneFlags::UNSEENCHANGES)
            }));
        }
    }
}
