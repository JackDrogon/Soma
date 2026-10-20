use super::ServerBorrow;
use crate::events::PaneModeNotification::{Changed, Entered, Exited};
use crate::events::pane_mode_notification;
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::server::ServerActions;
use crate::server::layout_fix::fix_panes;
use crate::ui::mode::descriptor::{ModeInitArgs, WindowModeDescriptor};
use crate::ui::mode::id::ModeId;
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::{ModeCtx, ModeFreed, Modes};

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
                .to_bytes()
        });
    let name = ticket
        .descriptor
        .name()
        .to_bytes();
    let actions = ServerActions::new(server);
    actions.redraw_window_borders(window);
    actions.status_window(window);
    let notification =
        pane_mode_notification(server.mux(), Entered, mode_id.pane(), previous_name, Some(name), true);
    crate::server::event_dispatch::fire(server, notification);
    let notification =
        pane_mode_notification(server.mux(), Changed, mode_id.pane(), previous_name, Some(name), true);
    crate::server::event_dispatch::fire(server, notification);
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
    crate::server::event_dispatch::fire(server, notification);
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
    crate::server::event_dispatch::fire(server, notification);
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
    use super::*;
    use crate::app::core::CoreState;
    use crate::emulator::pane_screens::ScreenFlags;
    use crate::emulator::screen::Screen;
    use crate::mux::window::PaneFlags;
    use crate::mux::window::test_support;
    use crate::ui::mode::ModeCtx;
    use crate::ui::mode::WindowModeEntry;
    use crate::ui::mode::panes::WindowPanesFlags;

    mod activation {
        use super::*;
        use crate::emulator::screen::CursorStyle;
        use crate::events::{Events, probe};
        use crate::format::FormatTree;
        use crate::kernel::geometry::Size;
        use crate::mux::window::test_support::{TestMode, install_mode_screen};
        use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
        use crate::ui::mode::state::ModeStateScreen;
        use bstr::{BString, ByteSlice};
        use std::cell::RefCell;
        use std::rc::Rc;

        fn enter_mode(
            core: &CoreState,
            pane: PaneKey,
            descriptor: &'static WindowModeDescriptor,
            init: impl FnOnce(&mut ModeCtx<'_>, ModeInitArgs<'_>) -> bool,
            kill: bool,
        ) -> bool {
            enter(
                core.server_borrow(),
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

        fn init(context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let state = context.install_state(TestMode::new(Some(Box::new(screen))), false);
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
            assert!(Rc::ptr_eq(&state, &context.state::<TestMode>()));
            let expected = state
                .borrow()
                .read_screen(|screen| BString::from(format!("{screen:p}:Bar")));
            assert_eq!(tree.expand(b"#{mode_screen_witness}"), expected);
            true
        }

        fn formats(context: &ModeFormatContext<'_>, tree: &mut FormatTree) {
            let state = context.state::<TestMode>();
            let witness = state
                .borrow()
                .read_screen(|screen| BString::from(format!("{screen:p}:{:?}", screen.cursor_style())));
            tree.add_owned(b"mode_screen_witness", witness);
        }

        fn reject(_context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
            false
        }

        fn free(_context: &mut ModeCtx<'_>, _args: ()) {}

        static MODE: ModeFixture = {
            let mut mode = ModeFixture::new(&MODE, c"activation", WindowPanesFlags::empty(), free);
            mode.set_formats(Some(formats));
            mode
        };
        static REJECTED_MODE: ModeFixture =
            ModeFixture::new(&REJECTED_MODE, c"rejected", WindowPanesFlags::empty(), free);

        fn trace_transitions(core: &CoreState, pane: PaneKey) -> Rc<RefCell<Vec<&'static str>>> {
            let trace = Rc::new(RefCell::new(Vec::new()));
            let pins = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane_pins(pane)
                        .unwrap()
                });
            for (name, label) in [
                (b"pane-mode-entered".as_slice(), "entered"),
                (b"pane-mode-exited".as_slice(), "exited"),
                (b"pane-mode-changed".as_slice(), "changed"),
            ] {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    name,
                    probe::sink(move |context| {
                        let server = context.server();
                        let mux = server.mux();
                        let data = context.data();
                        assert_eq!(data.pane_key(b"pane"), Some(pane));
                        let entering = data.get(b"current_mode") == Some(b"activation".as_bstr());
                        let (previous, current, entered) = if entering {
                            (b"test-mode".as_slice(), b"activation".as_slice(), b"1".as_slice())
                        } else {
                            (b"activation".as_slice(), b"test-mode".as_slice(), b"0".as_slice())
                        };
                        assert_eq!(data.get(b"previous_mode"), Some(previous.as_bstr()));
                        assert_eq!(data.get(b"current_mode"), Some(current.as_bstr()));
                        let mut mode_entered = None;
                        for field in data.public_fields() {
                            if field.name() == b"mode_entered" {
                                mode_entered = Some(
                                    field
                                        .render(
                                            server
                                                .control()
                                                .events(),
                                        )
                                        .into_owned(),
                                );
                            }
                        }
                        assert_eq!(mode_entered.as_deref(), Some(entered));
                        mux.with_registry(|registry| {
                            let mode_pane = registry
                                .pane(pane)
                                .unwrap();
                            let window_key = mode_pane
                                .window_key()
                                .unwrap();
                            let window = registry
                                .window(window_key)
                                .unwrap();
                            assert_eq!(data.window_key(b"window"), Some(window_key));
                            assert!(
                                window
                                    .panes()
                                    .contains(&pane)
                            );
                            // Payloads carry keys only; dispatch leaves the pane's references untouched.
                            assert_eq!(registry.pane_pins(pane), Some(pins));
                        });
                        trace
                            .borrow_mut()
                            .push(label);
                    }),
                );
            }
            trace
        }

        /// Given a stacked mode, entering and resetting publish separate, ordered transition payloads.
        #[test]
        fn transitions_publish_entered_or_exited_before_changed() {
            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
            let previous = install_mode_screen(&core, pane, Screen::default());
            let trace = trace_transitions(&core, pane);

            assert!(enter_mode(&core, pane, MODE.descriptor(), init, false));
            reset_pane(core.server_borrow(), pane);

            assert_eq!(*trace.borrow(), ["entered", "changed", "exited", "changed"]);
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.current_mode_id()),
                Some(Some(previous))
            );
        }

        /// Given a kill-on-exit mode, both exit notifications run before kill changes active-pane membership.
        #[test]
        fn kill_on_exit_follows_both_notifications() {
            let core = crate::app::core::test_support::test_core();
            let (window, pane, survivor) = crate::mux::test_support::split_window(&core, 80, 24);
            install_mode_screen(&core, pane, Screen::default());
            let trace = trace_transitions(&core, pane);
            assert!(enter_mode(&core, pane, MODE.descriptor(), init, true));
            trace
                .borrow_mut()
                .clear();
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"window-pane-changed",
                probe::sink({
                    let trace = Rc::clone(&trace);
                    move |context| {
                        assert_eq!(
                            context
                                .data()
                                .pane_key(b"old_pane"),
                            Some(pane)
                        );
                        assert_eq!(
                            context
                                .data()
                                .pane_key(b"new_pane"),
                            Some(survivor)
                        );
                        trace
                            .borrow_mut()
                            .push("kill");
                    }
                }),
            );

            reset_pane(core.server_borrow(), pane);

            assert_eq!(*trace.borrow(), ["exited", "changed", "kill"]);
            core.mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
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
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, Size::default());
            let mux = core.mux_borrow();
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                let window = pane
                    .window_key()
                    .unwrap();
                registry
                    .pin_window(window)
                    .unwrap();
            });

            // When
            assert!(enter_mode(&core, pane, MODE.descriptor(), init, false));
            let ui = core.ui_borrow();
            let id = ui
                .with_pane_ui(pane, |ui| ui.current_mode_id())
                .unwrap();
            assert!(id.is_some());
            let state = Modes::new(ui)
                .with_current(pane, |context| context.state::<TestMode>())
                .unwrap();
            let expected = {
                let mut state = state.borrow_mut();
                let screen = state
                    .screen_mut()
                    .as_deref_mut()
                    .unwrap();
                screen.set_cursor_style(CursorStyle::Underline);
                BString::from(format!("{screen:p}:Underline"))
            };
            ui.with_mode(|input| {
                let mut tree =
                    FormatTree::new_with_defaults(input.formats(), None, None, None, None, Some(pane));
                assert_eq!(tree.expand(b"#{mode_screen_witness}"), expected);
                assert_eq!(tree.expand(b"#{cursor_shape}"), BString::from("underline"));
            });
            Modes::new(ui)
                .with_current(pane, |context| {
                    assert!(Rc::ptr_eq(&state, &context.state::<TestMode>()));
                })
                .unwrap();
            assert!(!enter_mode(&core, pane, MODE.descriptor(), init, false));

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
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, Size::default());
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let previous = install_mode_screen(&core, pane, screen);
            let trace = trace_transitions(&core, pane);

            // When
            assert!(!enter_mode(&core, pane, REJECTED_MODE.descriptor(), reject, false));

            // Then
            assert!(
                trace
                    .borrow()
                    .is_empty(),
                "rejected initialization published a mode transition"
            );
            core.ui_borrow()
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
            fn initialize(context: &mut ModeCtx<'_>, args: ModeInitArgs<'_>) -> bool {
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
                        assert_eq!(
                            pane.size()
                                .width,
                            39,
                            "layout ran before init"
                        );
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::CHANGED)
                        );
                    });
                let initialized = init(context, args);
                context.set_prefix(73);
                initialized
            }

            let core = crate::app::core::test_support::test_core();
            let (window, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
            let mux = core.mux_borrow();
            let mut previous = Screen::default();
            previous.set_cursor_style(CursorStyle::Underline);
            install_mode_screen(&core, pane, previous);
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
            let trace = Rc::new(RefCell::new(Vec::new()));
            for (event, label) in [
                (b"pane-resized".as_slice(), "layout"),
                (b"pane-mode-entered", "entered"),
                (b"pane-mode-changed", "changed"),
            ] {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |event| {
                        let server = event.server();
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
                                        .with_screen(|screen| screen.cursor_style()),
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
                                    && mux
                                        .screens()
                                        .flags(pane.model_key())
                                        .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                            );
                            if label != "layout" {
                                assert!(
                                    registry
                                        .window(window)
                                        .unwrap()
                                        .redraw_scene_generation()
                                        > generation
                                );
                            }
                        });
                        trace
                            .borrow_mut()
                            .push(label);
                    }),
                );
            }

            assert!(enter_mode(&core, pane, MODE.descriptor(), initialize, false));
            assert_eq!(*trace.borrow(), ["layout", "entered", "changed"]);
        }

        /// C window.c:1815-1822 moves an existing stacked entry to the front without initializing it again.
        #[test]
        fn selecting_a_stacked_mode_reuses_its_identity_and_state() {
            fn unexpected_init(_context: &mut ModeCtx<'_>, _args: ModeInitArgs<'_>) -> bool {
                panic!("stacked mode was initialized twice");
            }

            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
            assert!(enter_mode(&core, pane, MODE.descriptor(), init, false));
            let ui = core.ui_borrow();
            let (original, state) = Modes::new(ui)
                .with_current(pane, |context| (context.id(), context.state::<TestMode>()))
                .unwrap();
            let previous = install_mode_screen(&core, pane, Screen::default());
            let trace = trace_transitions(&core, pane);

            assert!(enter_mode(&core, pane, MODE.descriptor(), unexpected_init, false));

            ui.with_pane_ui(pane, |ui| assert_eq!(ui.mode_ids(), &[original, previous]));
            Modes::new(ui)
                .with_current(pane, |context| {
                    assert_eq!(context.id(), original);
                    assert!(Rc::ptr_eq(&state, &context.state::<TestMode>()));
                })
                .unwrap();
            assert_eq!(*trace.borrow(), ["entered", "changed"]);
        }

        /// C window.c:1865-1889 unlinks and frees before resizing the survivor and publishing exit notices.
        #[test]
        fn reset_frees_before_restoring_next_and_clears_unseen_at_base() {
            fn free_current(context: &mut ModeCtx<'_>, (): ()) {
                let ui = context.ui();
                let current = context.id();
                ui.with_pane_ui(current.pane(), |ui| assert_ne!(ui.current_mode_id(), Some(current)));
                context
                    .state::<TestMode>()
                    .borrow_mut()
                    .set_screen(None);
                Modes::new(ui)
                    .with_current(current.pane(), |next| next.set_prefix(41))
                    .unwrap();
            }
            fn resize_next(context: &mut ModeCtx<'_>, size: (u32, u32)) {
                assert_eq!(context.prefix(), 41, "resize ran before free");
                let pane_size = context
                    .ui()
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(context.pane_key())
                            .unwrap()
                            .size()
                    });
                assert_eq!(size, (pane_size.width, pane_size.height));
                context
                    .state::<TestMode>()
                    .borrow_mut()
                    .screen_mut()
                    .as_deref_mut()
                    .unwrap()
                    .set_cursor_style(CursorStyle::Underline);
                context.set_prefix(42);
            }
            static NEXT: ModeFixture = {
                let mut mode = ModeFixture::new(&NEXT, c"next", WindowPanesFlags::empty(), free);
                mode.set_resize(Some(resize_next));
                mode
            };
            static CURRENT: ModeFixture =
                ModeFixture::new(&CURRENT, c"current", WindowPanesFlags::empty(), free_current);

            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let ids = [NEXT.descriptor(), CURRENT.descriptor()].map(|descriptor| {
                let entry = mux.with_registry(|registry| {
                    WindowModeEntry::new(
                        registry
                            .pane(pane)
                            .unwrap(),
                        None,
                        descriptor,
                        ui.new_mode_instance(),
                    )
                });
                let id = ui
                    .with_pane_ui_mut(pane, |ui| ui.insert_mode_entry(0, entry))
                    .unwrap();
                Modes::new(ui)
                    .with_mode(id, |context| {
                        context.install_state(TestMode::new(Some(Box::default())), false);
                    })
                    .unwrap();
                ui.with_pane_ui_mut(pane, |ui| {
                    ui.mode_entry_mut(id)
                        .unwrap()
                        .finish_initialization()
                });
                id
            });
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::UNSEENCHANGES)
            });
            let trace = Rc::new(RefCell::new(Vec::new()));
            for (event, label) in [(b"pane-mode-exited".as_slice(), "exited"), (b"pane-mode-changed", "changed")]
            {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |event| {
                        let server = event.server();
                        let mux = server.mux();
                        server
                            .ui()
                            .with_pane_ui(pane, |ui| {
                                assert!(
                                    ui.find_mode_entry(ids[1])
                                        .is_none()
                                );
                                if let Some(next) = ui.current_mode_id() {
                                    assert_eq!(next, ids[0]);
                                    assert_eq!(
                                        ui.mode_entry(next)
                                            .prefix(),
                                        42
                                    );
                                    assert_eq!(
                                        ui.visible_mode()
                                            .unwrap()
                                            .with_screen(|screen| screen.cursor_style()),
                                        CursorStyle::Underline
                                    );
                                } else {
                                    assert!(
                                        ui.visible_mode()
                                            .is_none()
                                    );
                                }
                            });
                        mux.with_registry(|registry| {
                            let flags = registry
                                .pane(pane)
                                .unwrap()
                                .flags();
                            assert!(
                                flags.contains(PaneFlags::CHANGED)
                                    && mux
                                        .screens()
                                        .flags(pane)
                                        .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                            );
                            if event
                                .data()
                                .get(b"current_mode")
                                == Some(b"".as_bstr())
                            {
                                assert!(!flags.contains(PaneFlags::UNSEENCHANGES));
                            }
                        });
                        trace
                            .borrow_mut()
                            .push(label);
                    }),
                );
            }

            let server = core.server_borrow();
            reset_pane(server, pane);
            assert_eq!(ui.with_pane_ui(pane, |ui| ui.current_mode_id()), Some(Some(ids[0])));
            reset_pane(server, pane);
            reset_pane(server, pane);
            assert_eq!(*trace.borrow(), ["exited", "changed", "exited", "changed"]);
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
