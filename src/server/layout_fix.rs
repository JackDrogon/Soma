//! Pane layout repair and resize use cases in the order of tmux's `layout_fix_panes()` and
//! `window_pane_resize()`, and the layout functions of `layout.c`/`layout-set.c` built on them.
//!
//! Hooks parse their commands when `pane-resized` fires and `%if` reads the state of that moment, so
//! each pane's notice is dispatched right after its own resize, before the next pane is projected.
//! Each layout function is a mux tree step, then [`fix_panes`], then `window-layout-changed` where C fires it.

use super::ServerBorrow;
use crate::events::payload::window_notifications::{prepare_layout_changed, prepare_pane_resized};
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::mux::layout::{
    PaneFixPolicy, PresetSelection, layout_invalidate_scene, layout_resize_pane_to_change, next_preset_layout,
    previous_preset_layout, step_layout_assign_pane, step_layout_close_pane, step_layout_init,
    step_layout_resize, step_layout_resize_layout, step_layout_resize_pane, step_layout_set_select,
    step_layout_spread_out,
};
use crate::mux::window::{LayoutCellKind, commit_pane_resize};
use crate::server::ServerActions;
use crate::ui::mode::Modes;

/// Applies layout geometry and decorations to a live window's panes, optionally leaving one untouched.
/// Port of `layout_fix_panes()`: panes are fixed in stored order, each resize and `pane-resized` finishes
/// before the next pane, and changed geometry invalidates the window scene once at the end.
/// # Panics
/// The window, its ordered panes and any assigned cells must remain live throughout the pass.
pub fn fix_panes(server: ServerBorrow<'_>, window: WindowKey, skip: Option<PaneKey>) {
    let mux = server.mux();
    let formats = server.formats();
    // Step 1: sample window-wide decoration policy once, before any pane is projected.
    let policy = PaneFixPolicy::sample(mux, window);
    // Step 2: commit each pane's origin, then resize and notify it before projecting the next pane.
    let mut changed = false;
    for &pane in policy.panes() {
        if Some(pane) == skip {
            continue;
        }
        let Some(mode) = formats.pane_mode_facts(pane) else {
            continue;
        };
        if let Some(fix) = policy.commit_pane_origin(mux, pane, mode) {
            resize_pane(server, pane, fix.size());
            changed |= fix.finish(mux);
        }
    }
    // Step 3: invalidate the scene once, after every resize has observed the new geometry.
    if changed {
        layout_invalidate_scene(mux, window);
    }
}

/// Resizes a registered pane, then its current mode, then fires `pane-resized`; unchanged sizes do nothing.
/// Port of `window_pane_resize()`: the mode resize is a view callback that runs after the size commit,
/// and the notice carries the committed old/new dimensions.
/// # Panics
/// The pane must be registered with a window, process record and screens.
pub fn resize_pane(server: ServerBorrow<'_>, pane: PaneKey, size: Size) {
    let mux = server.mux();
    // Step 1: commit dimensions, PTY transition and base screen; an unchanged size stops here.
    let facts = server
        .ui()
        .with_pane_writer(pane, |writer| commit_pane_resize(mux, writer, pane, size));
    let Some(facts) = facts else {
        return;
    };
    // Step 2: let the current mode follow the new size, outside any model borrow.
    Modes::new(server.ui()).with_current(pane, |mode| mode.resize(size.width, size.height));
    // Step 3: publish the resize while hooks can still observe the remaining panes at their old sizes.
    crate::server::event_dispatch::fire(server, prepare_pane_resized(mux, facts));
}

/// Gives a registered window its first layout, a single root leaf bound to the pane, and resizes the pane.
/// Port of `layout_init()`; the window must be ready for its initial layout.
pub fn init(server: ServerBorrow<'_>, window: WindowKey, pane: PaneKey) {
    step_layout_init(server.mux(), window, pane);
    fix_panes(server, window, None);
}

/// Binds a cell of the window's tree to a registered pane, then fixes the window's panes.
/// Port of `layout_assign_pane()`; `do_not_resize` leaves only the assigned pane untouched.
pub fn assign_pane(
    server: ServerBorrow<'_>,
    window: WindowKey,
    cell: LayoutNodeKey,
    pane: PaneKey,
    do_not_resize: bool,
) {
    step_layout_assign_pane(server.mux(), window, cell, pane);
    let skip = if do_not_resize { Some(pane) } else { None };
    fix_panes(server, window, skip);
}

/// Removes a pane's cell from its window's layout, fixes the surviving panes and notifies the change.
/// Port of `layout_close_pane()`; a pane without a cell is a no-op, and a window left without a root still
/// gets `window-layout-changed`.
pub fn close_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let Some(closed) = step_layout_close_pane(server.mux(), pane) else {
        return;
    };
    if closed.root_survives {
        fix_panes(server, closed.window, None);
    }
    layout_changed(server, closed.window);
}

/// Spreads the nearest usable ancestor of a pane and fixes the window's panes if anything moved.
/// Port of `layout_spread_out()`, which sends no notice; `select-layout -E` sends its own.
pub fn spread_out(server: ServerBorrow<'_>, pane: PaneKey) {
    if let Some(window) = step_layout_spread_out(server.mux(), pane) {
        fix_panes(server, window, None);
    }
}

/// Resizes a live window's layout to new dimensions and fixes its panes.
/// Port of `layout_resize()`, which sends no notice; `resize_window()` notifies after committing the window size.
pub(crate) fn resize_window_layout(server: ServerBorrow<'_>, window: WindowKey, width: u32, height: u32) {
    step_layout_resize(server.mux(), window, width, height);
    fix_panes(server, window, None);
}

/// Resizes a tiled subtree by `change` cells, fixes the window's panes and notifies the change.
/// Port of `layout_resize_layout()`.
pub fn resize_layout_cell(
    server: ServerBorrow<'_>,
    window: WindowKey,
    cell: LayoutNodeKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    step_layout_resize_layout(server.mux(), window, cell, kind, change, opposite);
    fix_panes(server, window, None);
    layout_changed(server, window);
}

/// Resizes the split enclosing a pane on one axis by `change` cells; a pane without such a split or a usable
/// neighbour changes nothing and sends no notice. Port of `layout_resize_pane()`.
pub fn resize_pane_cell(
    server: ServerBorrow<'_>,
    pane: PaneKey,
    kind: LayoutCellKind,
    change: i32,
    opposite: bool,
) {
    let Some(window) = step_layout_resize_pane(server.mux(), pane, kind, change, opposite) else {
        return;
    };
    fix_panes(server, window, None);
    layout_changed(server, window);
}

/// Resizes the split enclosing a pane on one axis so the pane gets `new_size` cells.
/// Port of `layout_resize_pane_to()`; a pane without a split on that axis is a no-op.
pub fn resize_pane_to(server: ServerBorrow<'_>, pane: PaneKey, kind: LayoutCellKind, new_size: u32) {
    let Some(change) = layout_resize_pane_to_change(server.mux(), pane, kind, new_size) else {
        return;
    };
    resize_pane_cell(server, pane, kind, change, true);
}

/// Applies a preset layout to a window and returns the selected preset index.
/// Port of `layout_set_select()`: out-of-range indexes clamp to the last preset, and windows with at most one
/// tiled pane only record the selection. Call without model borrows; the notice and redraw can re-enter.
pub fn set_select(server: ServerBorrow<'_>, window: WindowKey, layout: u32) -> u32 {
    let mux = server.mux();
    // Step 1: arrange the tree; trivial windows only record the selection.
    let arranged = match step_layout_set_select(mux, window, layout) {
        PresetSelection::Recorded(layout) => return layout,
        PresetSelection::Arranged(arranged) => arranged,
    };
    // Step 2: fix panes against the new tree, then trace it and fit the window to the arranged root.
    fix_panes(server, window, None);
    let size = arranged.trace_root_size(mux);
    crate::server::window_resizes::resize_window(server, window, size, None, None);
    // Step 3: notify and redraw before recording history, as upstream does.
    layout_changed(server, window);
    ServerActions::new(server).redraw_window(window);
    arranged.record(mux)
}

/// Cycles forward from the window's remembered preset; port of `layout_set_next()`.
pub fn set_next(server: ServerBorrow<'_>, window: WindowKey) -> u32 {
    set_select(server, window, next_preset_layout(server.mux(), window))
}

/// Cycles backward from the window's remembered preset; port of `layout_set_previous()`.
pub fn set_previous(server: ServerBorrow<'_>, window: WindowKey) -> u32 {
    set_select(server, window, previous_preset_layout(server.mux(), window))
}

/// Fires `window-layout-changed` for a live window, targeting its most recent session.
/// The single server-side rule for this notice; custom layout application uses it too.
pub(crate) fn layout_changed(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    let target = mux
        .with_registry(|registry| {
            registry
                .targets()
                .window_target(window, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    crate::server::event_dispatch::fire(server, prepare_layout_changed(mux, window, target));
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::command::queue::cmdq_next;
    use crate::config::test_support::finish_loading;
    use crate::events::{Events, probe};
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::{PaneKey, SessionKey, WindowKey};
    use crate::mux::layout::test_support::split_window;
    use crate::mux::window::{PaneFlags, Windows};
    use crate::queue::cmdq_get_command;
    use crate::server::ServerIo;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// One observed notice: event name, the payload pane's fixture index (3 for a pane the command created)
    /// and the window size at dispatch.
    type Observation = (&'static str, Option<usize>, Size);

    /// What setup and action closures work on: session `wit`, its only window and its three panes.
    struct Fixture<'a> {
        core: &'a CoreState,
        window: WindowKey,
        panes: [PaneKey; 3],
        session: SessionKey,
    }

    const LAYOUT_EVENTS: &[&str] = &["pane-resized", "window-layout-changed", "window-resized"];

    /// The hiding mode restores the zoomed pane's full cell instead of reserving a status row.
    #[test]
    fn fix_panes_keeps_zoomed_hiding_mode_geometry() {
        use crate::kernel::geometry::Point;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;

        static MODE: ModeFixture =
            ModeFixture::new(&MODE, c"hidden-status", WindowPanesFlags::HIDE_PANE_STATUS, |_, ()| {});
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let mux = core.mux_borrow();
        let window = mux.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .window_key()
                .unwrap()
        });
        let globals = mux.globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"pane-border-status", 1);
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::ZOOMED)
        });
        super::fix_panes(core.server_borrow(), window, None);
        assert_eq!(
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                (pane.position(), pane.size())
            }),
            (
                Point {
                    x: 0,
                    y: 1
                },
                size(20, 4)
            )
        );
        let entry = mux.with_registry(|registry| {
            WindowModeEntry::new(
                registry
                    .pane(pane)
                    .unwrap(),
                None,
                MODE.descriptor(),
                core.ui_borrow()
                    .new_mode_instance(),
            )
        });
        core.ui_borrow()
            .with_pane_ui_mut(pane, |ui| ui.insert_mode_entry(0, entry))
            .unwrap();
        for _ in 0..2 {
            super::fix_panes(core.server_borrow(), window, None);
            assert_eq!(
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    (pane.position(), pane.size())
                }),
                (
                    Point {
                        x: 0,
                        y: 0
                    },
                    size(20, 5)
                )
            );
        }
    }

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
            let list = crate::command::parser::parse(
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
            let owner = test_core();
            let core = owner.shared_state();
            crate::command::test_support::initialize_options(&core);
            let (window, left, right) = split_window(&core, 81, height);
            let server = core.server_borrow();
            let third = crate::server::pane_create::add_pane(server, window, Some(right), 0, Default::default());
            crate::server::custom_layout::apply_custom_layout(server, window, layout).unwrap();
            let session = crate::client::test_support::session(&core, b"wit");
            let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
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
            let trace = Rc::new(RefCell::new(Vec::<Observation>::new()));
            for &event in events {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    event.as_bytes(),
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        let pane = context
                            .data()
                            .pane_key(b"pane")
                            .map(|key| {
                                panes
                                    .iter()
                                    .position(|&pane| pane == key)
                                    .unwrap_or(panes.len())
                            });
                        let size = mux.with_registry(|registry| {
                            registry
                                .window(window)
                                .unwrap()
                                .size()
                        });
                        trace
                            .borrow_mut()
                            .push((event, pane, size));
                    }),
                );
            }
            let mut driver = RoleDriver::start(owner).unwrap();
            finish_loading(&core, &mut driver.io_context());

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
            driver
                .shutdown()
                .await
                .unwrap();
            Witness {
                trace: trace.take(),
                size,
                last_layout,
            }
        })
        .unwrap()
    }

    const TALL: &[u8] = b"c412,81x24,0,0{40x24,0,0,20x24,41,0,19x24,62,0}";
    const SHORT: &[u8] = b"fbbb,81x4,0,0{40x4,0,0,20x4,41,0,19x4,62,0}";

    fn resized(pane: usize, window: Size) -> Observation {
        ("pane-resized", Some(pane), window)
    }

    fn layout_changed(window: Size) -> Observation {
        ("window-layout-changed", None, window)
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
                    ("window-resized", None, wide),
                ],
                size: wide,
                last_layout: None,
            }
        );
    }

    /// `window-layout-changed` targets the window's most recent link and samples the active pane at each
    /// dispatch; the payload holds keys only, leaving every reference count at its fixture value.
    #[test]
    fn layout_changed_targets_the_most_recent_link_and_current_active_pane() {
        let core = crate::app::core::test_support::shared_core();
        let (window, left, right) = split_window(&core, 80, 24);
        let session = crate::mux::test_support::register_session(&core, 0, b"layout-trace", 1);
        let mux = core.mux_borrow();
        let link = mux.with_registry_mut(|registry| {
            registry.index_session(session);
            let link = registry
                .winlinks_mut()
                .add_winlink(session, 7)
                .unwrap();
            registry
                .session_mut(session)
                .unwrap()
                .set_current_key(Some(link));
            link
        });
        crate::server::window_lifecycle::set_link_window(core.server_borrow(), link, window);
        let observed = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&observed);
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"window-layout-changed",
            probe::sink(move |context| {
                let mux = context
                    .server()
                    .mux();
                let mut target = crate::command::target::FindState::default();
                let mut snapshot = target.snapshot();
                assert!(
                    context
                        .data()
                        .get_target(mux, &mut snapshot)
                );
                target.import_target(snapshot);
                assert_eq!(target.window_key(), Some(window));
                assert_eq!(target.session_key(), Some(session));
                assert_eq!(target.winlink_key(), Some(link));
                assert_eq!(
                    context
                        .data()
                        .window_key(b"window"),
                    Some(window)
                );
                received
                    .borrow_mut()
                    .push(target.pane_key());
            }),
        );
        let assert_unpinned = || {
            mux.with_registry(|registry| {
                assert_eq!(registry.session_pins(session), Some(1));
                let usage = registry
                    .window_usage(window)
                    .unwrap();
                assert_eq!(usage.pins, 1);
                assert_eq!(registry.pane_pins(left), Some(1));
                assert_eq!(registry.pane_pins(right), Some(1));
            })
        };

        super::layout_changed(core.server_borrow(), window);
        assert_unpinned();
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_active_key(Some(right));
        });
        super::layout_changed(core.server_borrow(), window);
        assert_unpinned();

        assert_eq!(*observed.borrow(), [Some(left), Some(right)]);
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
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
            (event, pane, TALL_SIZE)
        }

        fn unchanged_window(trace: Vec<Observation>) -> Witness {
            Witness {
                trace,
                size: TALL_SIZE,
                last_layout: None,
            }
        }

        fn zoom(fixture: &Fixture<'_>, pane: usize) {
            assert!(crate::server::window_zoom::zoom(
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
                        .set_active_key(Some(fixture.panes[2]))
                });
        }

        /// C `window_set_active_pane()` with focus-events: the old pane loses and the new pane gains focus
        /// before `window-pane-changed`.
        #[test]
        fn select_pane_moves_focus_before_the_pane_changed_notice() {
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
                    crate::client::test_support::register_test_client_with_flags_and_session(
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

        /// C window_set_active_pane() commits the terminal viewport and redraws before announcing selection.
        #[test]
        fn selection_updates_viewport_and_redraw_before_the_notice() {
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |_| {},
                |fixture, _| {
                    let core = fixture.core;
                    let client = crate::client::test_support::register_test_client_with_flags_and_session(
                        core,
                        b"viewport-order",
                        ClientFlags::TERMINAL | ClientFlags::READ_ONLY,
                        Some(fixture.session),
                    );
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut();
                            tty.set_size(size(20, 24), tty.cell_pixels());
                        });
                    crate::server::terminal_viewport::update_window(core.server_borrow(), fixture.window);
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let client = clients
                                .client_mut(client)
                                .unwrap();
                            let (_, view) = client
                                .tty()
                                .window_view();
                            assert_eq!(
                                view.origin
                                    .x,
                                0
                            );
                            client.apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                        });
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"window-pane-changed",
                        probe::sink(move |context| {
                            let clients = context
                                .server()
                                .clients();
                            clients.with_clients(|clients| {
                                let client = clients
                                    .client(client)
                                    .unwrap();
                                let (bigger, view) = client
                                    .tty()
                                    .window_view();
                                assert!(bigger);
                                assert!(
                                    view.origin
                                        .x
                                        > 0,
                                    "viewport must follow the new pane before dispatch"
                                );
                                assert_eq!(
                                    view.size
                                        .width,
                                    20
                                );
                                assert!(
                                    client
                                        .flags()
                                        .contains(
                                            ClientFlags::READ_ONLY
                                                | ClientFlags::REDRAW_WINDOW
                                                | ClientFlags::REDRAW_BORDERS
                                                | ClientFlags::REDRAW_STATUS
                                        )
                                );
                            });
                        }),
                    );
                    assert!(crate::server::pane_selection::set_active_pane(
                        core.server_borrow(),
                        fixture.window,
                        fixture.panes[1],
                        true
                    ));
                },
            );
            assert_eq!(witness, unchanged_window(vec![seen("window-pane-changed", Some(1))]));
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

        #[test]
        fn selecting_a_hidden_pane_unzooms_before_the_selection() {
            let direct = observe(
                TALL,
                24,
                EVENTS,
                |fixture| zoom(fixture, 0),
                |fixture, _| {
                    assert!(crate::server::pane_selection::set_active_pane(
                        fixture
                            .core
                            .server_borrow(),
                        fixture.window,
                        fixture.panes[1],
                        true
                    ));
                },
            );
            assert_eq!(direct, hidden_selection_trace());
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

        /// C `window_push_zoom()` then `window_pop_zoom()`: the round trip unzooms and zooms the original
        /// target again.
        #[test]
        fn push_and_pop_restore_the_original_zoom_target() {
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |fixture| zoom(fixture, 1),
                |fixture, _| {
                    let windows = Windows::new(
                        fixture
                            .core
                            .mux_borrow(),
                    );
                    assert!(crate::server::window_zoom::push_zoom(
                        fixture
                            .core
                            .server_borrow(),
                        fixture.window,
                        false,
                        true
                    ));
                    assert!(crate::server::window_zoom::pop_zoom(
                        fixture
                            .core
                            .server_borrow(),
                        fixture.window
                    ));
                    assert_eq!(windows.zoomed_pane(fixture.window), Some(fixture.panes[1]));
                },
            );
            assert_eq!(
                witness,
                unchanged_window(vec![
                    seen("pane-resized", Some(1)),
                    seen("window-unzoomed", None),
                    seen("window-layout-changed", None),
                    seen("pane-resized", Some(1)),
                    seen("window-zoomed", None),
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
