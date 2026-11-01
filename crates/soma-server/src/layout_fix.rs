//! Pane layout repair and resize use cases in the order of tmux's `layout_fix_panes()` and
//! `window_pane_resize()`, and the layout functions of `layout.c`/`layout-set.c` built on them.
//!
//! Hooks parse their commands when `pane-resized` fires and `%if` reads the state of that moment, so
//! each pane's notice is dispatched right after its own resize, before the next pane is projected.
//! Each layout function is a mux tree step, then [`fix_panes`], then `window-layout-changed` where C fires it.

use soma_events::payload::window_notifications::{prepare_layout_changed, prepare_pane_resized};
use soma_kernel::geometry::Size;
use soma_kernel::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use soma_kernel::target::ResolvedTarget;
use soma_mux::layout::layout_tree::{
    PaneFixPolicy, layout_invalidate_scene, layout_resize_pane_to_change, step_layout_assign_pane,
    step_layout_close_pane, step_layout_init, step_layout_resize, step_layout_resize_layout,
    step_layout_resize_pane, step_layout_spread_out,
};
use soma_mux::layout::preset_layout::{
    PresetSelection, next_preset_layout, previous_preset_layout, step_layout_set_select,
};
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::layout_types::LayoutCellKind;
use soma_mux::window::panes::commit_pane_resize;
use soma_ui::mode::modes::Modes;

use super::server_borrow::ServerBorrow;
use crate::server_actions::ServerActions;
use crate::{event_dispatch, window_resizes};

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
    event_dispatch::fire(server, prepare_pane_resized(mux, facts));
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
    window_resizes::resize_window(server, window, size, None, None);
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
    event_dispatch::fire(server, prepare_layout_changed(mux, window, target));
}

#[cfg(test)]
mod tests {
    use soma_kernel::border::PaneBorderLines;
    use soma_mux::window::visible::window_visible_ranges;

    use crate::test_fixtures::{self as S, PaneFixture};
    use crate::{custom_layout, pane_create, session_links};

    fn display_menu(fixture: &PaneFixture) {
        use soma_kernel::border::BoxLines;
        use soma_kernel::geometry::Point;
        use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

        use crate::window_menu::display_menu as menu_display;

        let server = fixture
            .fixture()
            .borrow();
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        menu_display(
            server,
            Menu::new(
                server
                    .mux()
                    .widths(),
                b"menu",
            ),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point {
                    x: 6,
                    y: 1,
                },
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn borrowed_input_reads_latest_menu_and_border_policy() {
        use soma_kernel::geometry::{Point, Size};
        use soma_mux::layout::layout_tree;
        use soma_mux::spawn::flags::SpawnFlags;
        use soma_mux::window::layout_types::LayoutGeometry;
        use soma_runtime::runtime_startup;
        use soma_ui::overlay::menu;

        use crate::layout_fix::resize_pane;
        use crate::pane_create;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let input = server.mux();
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let spans = |row| {
            let menu_area = server
                .ui()
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten();
            window_visible_ranges(Some((input, fixture.pane())), menu_area, 0, row, 20)
                .iter()
                .map(|range| (range.px, range.nx))
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(1), [(0, 20)]);
        display_menu(&fixture);
        assert_eq!(spans(1), [(0, 6), (14, 6)]);
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        menu::take_menu(server.ui(), window);
        assert_eq!(spans(1), [(0, 20)]);

        let floating = pane_create::add_pane(server, window, None, 0, SpawnFlags::FLOATING);
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            let cell = layout_tree::layout_floating_pane(
                window,
                None,
                LayoutGeometry {
                    sx: 4,
                    sy: 1,
                    xoff: 3,
                    yoff: 3,
                },
            );
            window
                .layout_mut()
                .set_floating(cell, true);
            let pane = registry
                .pane_mut(floating)
                .unwrap();
            pane.set_layout_cell(Some(cell));
            pane.set_position(Point {
                x: 3,
                y: 3,
            });
        });
        resize_pane(
            server,
            floating,
            Size {
                width: 4,
                height: 1,
            },
        );
        for (lines, expected) in [
            (PaneBorderLines::PANE_LINES_SINGLE, [(0, 2), (8, 12)]),
            (PaneBorderLines::PANE_LINES_NONE, [(0, 3), (7, 13)]),
            (PaneBorderLines::PANE_LINES_SINGLE, [(0, 2), (8, 12)]),
        ] {
            input.with_registry_mut(|registry| {
                registry
                    .pane_mut(floating)
                    .unwrap()
                    .options_mut()
                    .set_number(b"pane-border-lines", lines.choice());
            });
            assert_eq!(spans(3), expected);
        }
    }

    #[test]
    fn menu_overlap_obscures_but_touching_edges_do_not() {
        use soma_kernel::border::BoxLines;
        use soma_kernel::geometry::{Point, Size};
        use soma_runtime::runtime_startup;
        use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

        use crate::layout_fix::resize_pane;
        use crate::window_menu::display_menu as menu_display;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        menu_display(
            server,
            Menu::new(mux.widths(), b"menu"),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point {
                    x: 6,
                    y: 1,
                },
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: None,
            },
        )
        .unwrap();

        let obscured = || {
            let (window, position, size) = mux.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                (
                    pane.window_key()
                        .unwrap(),
                    pane.position(),
                    pane.size(),
                )
            });
            let menu = server
                .ui()
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten();
            (0..size.height).any(|row| {
                let ranges = window_visible_ranges(
                    Some((mux, fixture.pane())),
                    menu,
                    position.x,
                    position.y + row as i32,
                    size.width,
                );
                ranges
                    .iter()
                    .map(|range| range.nx)
                    .sum::<u32>()
                    != size.width
            })
        };
        assert!(obscured());
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(fixture.pane())
                .unwrap()
                .set_position(Point {
                    x: 14,
                    y: 1,
                })
        });
        // Keep the pane inside the window so only menu intersection is tested.
        resize_pane(
            server,
            fixture.pane(),
            Size {
                width: 6,
                height: 3,
            },
        );
        assert!(!obscured());
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(fixture.pane())
                .unwrap()
                .set_position(Point {
                    x: 0,
                    y: 3,
                })
        });
        resize_pane(
            server,
            fixture.pane(),
            Size {
                width: 20,
                height: 2,
            },
        );
        assert!(!obscured());
    }

    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::geometry::Size;
    use soma_kernel::model_key::{PaneKey, SessionKey, WindowKey};
    use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
    use soma_test_harness::local_runtime::run_local;

    use super::{set_next, set_previous, set_select};
    use crate::event_dispatch;
    use crate::event_dispatch::SinkExecutor;
    use crate::server_borrow::ServerBorrow;
    use crate::server_io::ServerIo;
    use crate::test_fixtures::split_window;

    #[test]
    fn fixing_panes_in_an_empty_window_is_a_noop() {
        use crate::layout_fix;
        let fixture = S::ServerFixture::new();
        let key = S::window(fixture.borrow(), Size::default());
        layout_fix::fix_panes(fixture.borrow(), key, None);
    }

    #[test]
    fn fixing_panes_redraws_scrollbars_only_when_geometry_changes() {
        use crate::layout_fix;
        let fixture = S::ServerFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        let (window, left, right) = split_window(fixture.borrow(), 81, 24);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
        });
        layout_fix::fix_panes(fixture.borrow(), window, None);
        mux.with_registry_mut(|registry| {
            for key in [left, right] {
                mux.screens()
                    .remove_flags(key, ScreenFlags::REDRAWSCROLLBAR);
            }
            let cell = registry
                .pane(right)
                .unwrap()
                .layout_cell()
                .unwrap();
            let layout = registry
                .window_mut(window)
                .unwrap()
                .layout_mut();
            let x = layout
                .geometry(cell)
                .xoff;
            layout.set_xoff(cell, x + 1);
        });
        layout_fix::fix_panes(fixture.borrow(), window, None);
        use soma_emulator::pane_screens::ScreenFlags;
        assert!(
            !mux.screens()
                .flags(left)
                .contains(ScreenFlags::REDRAWSCROLLBAR)
        );
        assert!(
            mux.screens()
                .flags(right)
                .contains(ScreenFlags::REDRAWSCROLLBAR)
        );
    }

    #[test]
    fn predefined_layouts_ignore_a_rootless_empty_window() {
        let fixture = S::ServerFixture::new();
        let key = S::window(fixture.borrow(), Size::default());
        for layout in 0..7 {
            set_select(fixture.borrow(), key, layout);
            assert_eq!(
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| registry
                        .window(key)
                        .unwrap()
                        .layout_root()),
                None
            );
        }
    }

    mod layout_history {
        use super::*;

        /// Given an empty window, when cycling layouts, then unknown history and both wrap edges are preserved.
        #[test]
        fn empty_windows_remember_clamped_and_cycled_layouts() {
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let key = S::window(fixture.borrow(), Size::default());
            assert_eq!(
                mux.with_registry(|registry| registry
                    .window(key)
                    .unwrap()
                    .last_layout()),
                None
            );

            // When / Then
            assert_eq!(set_previous(fixture.borrow(), key), 6, "unknown previous starts at the last preset");
            assert_eq!(set_next(fixture.borrow(), key), 0, "next wraps to the first preset");
            assert_eq!(set_previous(fixture.borrow(), key), 6, "previous wraps to the last preset");
            assert_eq!(set_select(fixture.borrow(), key, u32::MAX), 6, "invalid indexes clamp");
            assert_eq!(
                mux.with_registry(|registry| registry
                    .window(key)
                    .unwrap()
                    .last_layout()),
                Some(6)
            );
        }
    }

    mod io {
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_emulator::screen::screen::ScreenMode;

        use crate::layout_fix::resize_pane;
        use crate::test_fixtures as S;

        /// An unchanged size must not end sync output or touch either pending resize state or deadlines.
        #[test]
        fn unchanged_size_keeps_synchronized_output_active() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let key = fixture.pane();
            fixture.parse(b"\x1b[?2026h");
            let size = mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .size()
            });
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput)
            );
            resize_pane(server, key, size);
            mux.with_registry_and_screens(|_, screens| {
                assert!(
                    screens
                        .get(key)
                        .unwrap()
                        .base()
                        .mode()
                        .contains(ScreenMode::SYNC)
                );
            });
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput)
            );
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .io()
                    .has_pending_resizes()),
                Some(false)
            );
        }
    }

    /// One observed notice: event name, the payload pane's fixture index (3 for a pane the command created)
    /// and the window size at dispatch.
    type Observation = (Vec<u8>, Option<usize>, Size);

    /// What setup and action closures work on: session `wit`, its only window and its three panes.
    struct Fixture<'a> {
        core: &'a S::ServerFixture,
        window: WindowKey,
        panes: [PaneKey; 3],
        session: SessionKey,
    }

    /// The hiding mode restores the zoomed pane's full cell instead of reserving a status row.
    #[test]
    fn fix_panes_keeps_zoomed_hiding_mode_geometry() {
        use soma_kernel::geometry::Point;
        use soma_mux::window::flags::PaneFlags;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::panes::display_panes_mode_state::{DisplayPanesModeState, WINDOW_PANES_MODE};

        use crate::pane_mode;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let pane = fixture.pane();
        let mux = server.mux();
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
        super::fix_panes(server, window, None);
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
        assert!(pane_mode::enter(
            server,
            pane,
            None,
            &WINDOW_PANES_MODE,
            |context, _| {
                let (pane, width, height, _) = DisplayPanesModeState::initial_geometry(context, window);
                context.install_state(
                    DisplayPanesModeState::with_screen(
                        context.ui(),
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
        for _ in 0..2 {
            super::fix_panes(server, window, None);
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

    /// Lays three panes out in `layout`, links the window into session `wit`, runs `setup` unobserved, then
    /// runs `action` while recording `events` in dispatch order.
    fn observe(
        layout: &'static [u8],
        height: u32,
        events: &'static [&'static str],
        setup: impl FnOnce(&Fixture<'_>) + 'static,
        action: impl FnOnce(&Fixture<'_>, &mut ServerIo<'_>) + 'static,
    ) -> Witness {
        use soma_config::options::option_def::OptionDef;
        run_local(|| async move {
            // Given
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe_layout,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let core = S::ServerFixture::with_sinks(&SINKS);
            S::install_non_command_defaults(
                core.borrow()
                    .mux()
                    .globals(),
            );
            let (window, left, right) = split_window(core.borrow(), 81, height);
            let server = core.borrow();
            let third = pane_create::add_pane(server, window, Some(right), 0, Default::default());
            custom_layout::apply_custom_layout(server, window, layout).unwrap();
            let session = S::session(core.borrow(), b"wit");
            let link = session_links::attach(server, session, window, 0).unwrap();
            core.borrow()
                .mux()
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
            for &event in events {
                Events::new(
                    core.borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(event.as_bytes(), SinkKind::HookEvent);
            }
            let mut io = S::ServerIoFixture::new();
            let globals = core
                .borrow()
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"history-file").unwrap(), None);
            globals.set_cfg_client(None);
            let config = core
                .borrow()
                .clients()
                .config();
            assert!(config.mark_started());
            assert!(config.mark_finished());

            // When
            action(&fixture, &mut io.io_context());

            // Then
            let (size, last_layout) = core
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    (window.size(), window.last_layout())
                });
            Witness {
                trace: S::observations(core.borrow())
                    .into_iter()
                    .map(|record| {
                        let pane = &record[b"pane".as_slice()];
                        let pane = if pane.is_empty() {
                            None
                        } else {
                            Some(
                                String::from_utf8(pane.clone())
                                    .unwrap()
                                    .parse()
                                    .unwrap(),
                            )
                        };
                        let width = String::from_utf8(record[b"width".as_slice()].clone())
                            .unwrap()
                            .parse()
                            .unwrap();
                        let height = String::from_utf8(record[b"height".as_slice()].clone())
                            .unwrap()
                            .parse()
                            .unwrap();
                        (
                            record[b"event".as_slice()].clone(),
                            pane,
                            Size {
                                width,
                                height,
                            },
                        )
                    })
                    .collect(),
                size,
                last_layout,
            }
        })
        .unwrap()
    }

    const TALL: &[u8] = b"c412,81x24,0,0{40x24,0,0,20x24,41,0,19x24,62,0}";

    fn observe_layout(server: ServerBorrow<'_>, notification: &Notification) {
        use std::collections::BTreeMap;
        let (pane, size) = server
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(
                        registry
                            .first_window_key()
                            .unwrap(),
                    )
                    .unwrap();
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .map(|key| {
                        window
                            .panes()
                            .iter()
                            .position(|&pane| pane == key)
                            .unwrap_or(
                                window
                                    .panes()
                                    .len(),
                            )
                    });
                (pane, window.size())
            });
        S::record_observation(
            server,
            &BTreeMap::from([
                (
                    b"event".to_vec(),
                    notification
                        .name()
                        .to_vec(),
                ),
                (
                    b"pane".to_vec(),
                    pane.map(|index| {
                        index
                            .to_string()
                            .into_bytes()
                    })
                    .unwrap_or_default(),
                ),
                (
                    b"width".to_vec(),
                    size.width
                        .to_string()
                        .into_bytes(),
                ),
                (
                    b"height".to_vec(),
                    size.height
                        .to_string()
                        .into_bytes(),
                ),
            ]),
        );
        if notification.name() != b"window-pane-changed" || S::observer_value(server, b"@viewport-check") != b"1"
        {
            return;
        }
        server
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(clients.client_keys()[0])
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
    }

    /// `window-layout-changed` targets the window's most recent link and samples the active pane at each
    /// dispatch; the payload holds keys only, leaving every reference count at its fixture value.
    #[test]
    fn layout_changed_targets_the_most_recent_link_and_current_active_pane() {
        use soma_config::options::option_def::OptionDef;
        use soma_events::hooks::hooks;

        use crate::window_lifecycle;
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let snapshot = hooks::hooks_event(server.events(), notification)
                .unwrap()
                .state
                .current_target();
            let mux = server.mux();
            mux.with_registry(|registry| {
                let session = registry
                    .session_key_by_name(b"layout-trace")
                    .unwrap();
                let link = registry
                    .session(session)
                    .unwrap()
                    .current_key()
                    .unwrap();
                let window = registry
                    .winlink(link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                assert_eq!(snapshot.window, Some(window));
                assert_eq!(snapshot.session, Some(session));
                assert_eq!(snapshot.winlink, Some(link));
                assert_eq!(
                    notification
                        .data()
                        .window_key(b"window"),
                    Some(window)
                );
                S::record_tag(server, format!("{:?}", snapshot.pane).as_bytes());
            });
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let (window, left, right) = split_window(fixture.borrow(), 80, 24);
        let session = S::session(fixture.borrow(), b"layout-trace");
        let mux = fixture
            .borrow()
            .mux();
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
        window_lifecycle::set_link_window(fixture.borrow(), link, window);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options_mut()
                .set_default(OptionDef::find(b"window-layout-changed").unwrap(), None);
        });
        let sink = Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"window-layout-changed", SinkKind::HookEvent);
        let assert_unpinned = || {
            mux.with_registry(|registry| {
                let usage = registry
                    .window_usage(window)
                    .unwrap();
                assert_eq!(usage.pins, 1);
            })
        };

        super::layout_changed(fixture.borrow(), window);
        assert_unpinned();
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_active(Some(right));
        });
        super::layout_changed(fixture.borrow(), window);
        assert_unpinned();

        assert_eq!(
            S::tags(fixture.borrow()),
            [format!("{:?}", Some(left)).into_bytes(), format!("{:?}", Some(right)).into_bytes()]
        );
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .remove_sink(sink);
    }

    mod selection_and_zoom {
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::Size;
        use soma_mux::window::windows::Windows;

        use super::{Fixture, Observation, TALL, Witness, observe, size};
        use crate::{test_fixtures as S, window_zoom};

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
            (
                event
                    .as_bytes()
                    .to_vec(),
                pane,
                TALL_SIZE,
            )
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
                    .borrow(),
                fixture.panes[pane]
            ));
        }

        /// C window_set_active_pane() commits the terminal viewport and redraws before announcing selection.
        #[test]
        fn selection_updates_viewport_and_redraw_before_the_notice() {
            use crate::{pane_selection, terminal_viewport};
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |_| {},
                |fixture, _| {
                    let core = fixture.core;
                    let client = core
                        .ui()
                        .client_with(
                            b"viewport-order",
                            ClientFlags::TERMINAL | ClientFlags::READ_ONLY,
                            Some(fixture.session),
                        );
                    core.borrow()
                        .clients()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut();
                            tty.set_size(size(20, 24), tty.cell_pixels());
                        });
                    terminal_viewport::update_window(core.borrow(), fixture.window);
                    core.borrow()
                        .clients()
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
                    S::set_observer_value(core.borrow(), b"@viewport-check", b"1");
                    assert!(pane_selection::set_active_pane(
                        core.borrow(),
                        fixture.window,
                        fixture.panes[1],
                        true
                    ));
                },
            );
            assert_eq!(witness, unchanged_window(vec![seen("window-pane-changed", Some(1))]));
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
            use crate::pane_selection;
            let direct = observe(
                TALL,
                24,
                EVENTS,
                |fixture| zoom(fixture, 0),
                |fixture, _| {
                    assert!(pane_selection::set_active_pane(
                        fixture
                            .core
                            .borrow(),
                        fixture.window,
                        fixture.panes[1],
                        true
                    ));
                },
            );
            assert_eq!(direct, hidden_selection_trace());
        }

        /// C `window_push_zoom()` then `window_pop_zoom()`: the round trip unzooms and zooms the original
        /// target again.
        #[test]
        fn push_and_pop_restore_the_original_zoom_target() {
            use crate::window_zoom;
            let witness = observe(
                TALL,
                24,
                EVENTS,
                |fixture| zoom(fixture, 1),
                |fixture, _| {
                    let windows = Windows::new(
                        fixture
                            .core
                            .borrow()
                            .mux(),
                    );
                    assert!(window_zoom::push_zoom(
                        fixture
                            .core
                            .borrow(),
                        fixture.window,
                        false,
                        true
                    ));
                    assert!(window_zoom::pop_zoom(
                        fixture
                            .core
                            .borrow(),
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
    }
}
