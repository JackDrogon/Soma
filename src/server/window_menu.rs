//! Window-menu installation and close use cases in tmux's `menu.c` order.

use super::ServerBorrow;
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::mux::layout::layout_invalidate_scene;
use crate::server::{ServerActions, pane_focus};
use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, install_menu, prepare_window_menu, take_menu};

/// Port of `menu_close()`: releases the menu before invalidation, focus restoration and redraw.
/// Cancellation runs outside UI borrows and may remove or replace the owner; a missing menu is a no-op.
pub fn close_menu(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    // Step 1: cancellation may reenter; no menu borrow survives it.
    if !take_menu(server.ui(), window) {
        return;
    }
    if !mux.with_registry(|registry| {
        registry
            .window(window)
            .is_some()
    }) {
        return;
    }

    // Step 2: focus observers see the removed menu before the full-window redraw request.
    layout_invalidate_scene(mux, window);
    pane_focus::update_window_focus(server, Some(window));
    ServerActions::new(server).redraw_window(window);
}

/// Port of `menu_display()`: prepares the new owner before closing the old one, then installs it.
/// Replacement includes the old menu's focus/redraw effects before the new menu suppresses focus.
/// Returns `None` if no target window is resolved or it disappears during cancellation/installation.
pub fn display_menu(
    server: ServerBorrow<'_>,
    menu: Menu,
    client: ClientKey,
    options: MenuDisplayOptions<'_>,
) -> Option<()> {
    // Step 1: resolve the target and prepare its owner before cancelling the installed menu.
    let window = match options.target {
        Some(target) => target.window,
        None => server
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client)
                    .and_then(|window| window.key())
            }),
    }?;
    let menu = prepare_window_menu(server.ui(), menu, window, options);

    // Step 2: closing the old menu must restore focus before the new menu is installed.
    close_menu(server, window);
    install_menu(server.ui(), window, menu)?;

    // Step 3: the new menu's scene and focus are committed before requesting redraw.
    layout_invalidate_scene(server.mux(), window);
    pane_focus::update_window_focus(server, Some(window));
    ServerActions::new(server).redraw_window(window);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::{close_menu as menu_close, display_menu as menu_display};
    use crate::emulator::screen::ScreenMode;
    use crate::events::Events;
    use crate::kernel::border::BoxLines;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::geometry::{Point, Size};
    use crate::kernel::key::Key;
    use crate::kernel::model_key::ClientKey;
    use crate::server::test_support as S;
    use crate::server::test_support::probe;
    use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec};
    use crate::ui::test_support as U;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn display_menu_with_callback(
        server: crate::server::ServerBorrow<'_>,
        client: ClientKey,
        callback: crate::server::test_support::menu_probe::Observer,
    ) -> Option<()> {
        use crate::server::test_support::menu_probe as probe;

        menu_display(
            server,
            U::menu::menu_fixture(),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: 0,
                event: None,
                position: Point::default(),
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: Some(probe::completion(callback)),
            },
        )
    }

    mod display {
        use super::*;
        use crate::server::ServerActions;
        use crate::server::test_support::PaneFixture;

        #[test]
        fn borderless_size_ignores_the_title_and_drives_placement_cursor_and_resize() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (client, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            server
                .mux()
                .with_registry_mut(|models| {
                    models
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(b"menu-border-lines", 6);
                });
            for lines in [BoxLines::BOX_LINES_NONE, BoxLines::BOX_LINES_DEFAULT, BoxLines::BOX_LINES_SINGLE] {
                let mut menu = Menu::new(
                    server
                        .mux()
                        .widths(),
                    b"This title must not reserve width",
                );
                for name in [b"one".as_slice(), b"", b"-disabled", b"four"] {
                    menu.add_item(
                        server.ui(),
                        MenuItemSpec {
                            name,
                            key: Key::NONE,
                            command: None,
                        },
                        None,
                        client,
                        None,
                    );
                }
                assert_eq!(
                    menu.size(BoxLines::BOX_LINES_NONE),
                    Size {
                        width: 10,
                        height: 4
                    }
                );
                assert_eq!(
                    menu.size(BoxLines::BOX_LINES_SINGLE),
                    Size {
                        width: 37,
                        height: 6
                    }
                );
                assert_eq!(
                    menu_display(
                        server,
                        menu,
                        client,
                        MenuDisplayOptions {
                            flags: MenuFlags::NO_MOUSE,
                            starting_choice: 0,
                            event: None,
                            position: Point {
                                x: 99,
                                y: 99
                            },
                            lines,
                            styles: [None; 3],
                            target: None,
                            callback: None,
                        }
                    ),
                    Some(())
                );
                server
                    .ui()
                    .with_window_ui_mut(window, |ui| {
                        let state = ui
                            .menu_mut()
                            .as_deref_mut()
                            .unwrap();
                        let borderless = lines != BoxLines::BOX_LINES_SINGLE;
                        let expected_size = if borderless {
                            Size {
                                width: 10,
                                height: 4,
                            }
                        } else {
                            Size {
                                width: 37,
                                height: 6,
                            }
                        };
                        assert_eq!(U::menu_state::area(state).size, expected_size);
                        assert_eq!(
                            (
                                state
                                    .screen()
                                    .grid()
                                    .width(),
                                state
                                    .screen()
                                    .grid()
                                    .height()
                            ),
                            (expected_size.width, expected_size.height)
                        );
                        assert_eq!(
                            U::menu_state::area(state).origin,
                            if borderless {
                                Point {
                                    x: 10,
                                    y: 1,
                                }
                            } else {
                                Point::default()
                            }
                        );
                        assert_eq!(
                            state.cursor(),
                            if borderless {
                                Point {
                                    x: 11,
                                    y: 1,
                                }
                            } else {
                                Point {
                                    x: 2,
                                    y: 1,
                                }
                            }
                        );
                        U::menu_state::select_initial(state, 3);
                        assert_eq!(
                            state
                                .cursor()
                                .y,
                            4
                        );
                        U::menu_state::select_initial(state, -1);
                        assert_eq!(
                            state
                                .cursor()
                                .y,
                            U::menu_state::area(state)
                                .origin
                                .y
                        );
                        U::menu_state::resize(
                            state,
                            Size {
                                width: 9,
                                height: 3,
                            },
                        );
                        assert_eq!(U::menu_state::area(state).origin, Point::default());
                        assert_eq!(U::menu_state::area(state).size, expected_size);
                    })
                    .unwrap();
            }
            menu_close(server, window);
        }

        /// Given no current window, when a menu is displayed, then installation fails without creating state.
        #[test]
        fn missing_window_does_not_install_a_menu() {
            // Given
            let fixture = S::ServerFixture::new();
            let client = fixture
                .ui()
                .client(b"menu-missing");
            // When
            let result = menu_display(
                fixture.borrow(),
                U::menu::menu_fixture(),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::empty(),
                    starting_choice: 0,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                },
            );
            // Then
            assert_eq!(result, None);
        }

        #[test]
        fn replacing_a_menu_can_destroy_its_window_from_the_cancel_callback_without_repeating_completion() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Rc::new(PaneFixture::new(1));
            let server = fixture
                .fixture()
                .borrow();
            let (client, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            let log = Rc::new(std::cell::RefCell::new(Vec::new()));
            let first_log = Rc::clone(&log);
            let first_root = Rc::downgrade(&fixture);
            assert_eq!(
                display_menu_with_callback(
                    server,
                    client,
                    Box::new(move |supplied_core, index, key| {
                        assert!(supplied_core.is_none());
                        assert_eq!((index, key), (u32::MAX, Key::NONE));
                        first_log
                            .borrow_mut()
                            .push("first-cancel");
                        let fixture = first_root
                            .upgrade()
                            .unwrap();
                        let server = fixture
                            .fixture()
                            .borrow();
                        menu_close(server, window);
                        ServerActions::new(server).kill_window(window, false);
                        server
                            .mux()
                            .with_registry(|registry| {
                                assert!(
                                    registry
                                        .window(window)
                                        .is_none()
                                );
                                assert!(
                                    registry
                                        .window_storage(window)
                                        .unwrap()
                                        .destroyed()
                                );
                            });
                        first_log
                            .borrow_mut()
                            .push("destroy-returned");
                    })
                ),
                Some(())
            );
            assert!(
                log.borrow()
                    .is_empty()
            );
            let second_log = Rc::clone(&log);
            let second_root = Rc::downgrade(&fixture);

            let installed = display_menu_with_callback(
                server,
                client,
                Box::new(move |supplied_core, index, key| {
                    assert!(supplied_core.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    let fixture = second_root
                        .upgrade()
                        .unwrap();
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry(|registry| {
                            assert!(
                                registry
                                    .window(window)
                                    .is_none()
                            )
                        });
                    second_log
                        .borrow_mut()
                        .push("second-cancel");
                }),
            );

            assert_eq!(installed, None, "replacement must not revive the destroyed window");
            assert_eq!(*log.borrow(), ["first-cancel", "destroy-returned", "second-cancel"]);
            menu_close(server, window);
            drop(fixture);
            assert_eq!(*log.borrow(), ["first-cancel", "destroy-returned", "second-cancel"]);
        }

        /// Given an attached client, when mouse input is disabled, then installation selects the next usable row.
        #[test]
        fn mouse_flags_control_initial_selection_and_screen_mode() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (client, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    (
                        client,
                        clients
                            .client_current_window(models, client)
                            .unwrap()
                            .key()
                            .unwrap(),
                    )
                });
            for (flags, expected) in [(MenuFlags::empty(), None), (MenuFlags::NO_MOUSE, Some(3))] {
                // When
                let result = menu_display(
                    server,
                    U::menu::menu_fixture(),
                    client,
                    MenuDisplayOptions {
                        flags,
                        starting_choice: 2,
                        event: None,
                        position: Point {
                            x: 99,
                            y: 99,
                        },
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    },
                );
                // Then
                assert_eq!(result, Some(()));
                server
                    .ui()
                    .with_window_ui_mut(window, |ui| {
                        let menu = ui
                            .menu_mut()
                            .as_deref_mut()
                            .unwrap();
                        assert_eq!(U::menu_state::choice(menu), expected);
                        assert_eq!(
                            menu.screen()
                                .mode()
                                .contains(ScreenMode::MOUSE_ALL),
                            flags.is_empty()
                        );
                        assert_eq!(
                            U::menu_state::area(menu).origin,
                            Point {
                                x: 10,
                                y: 0
                            }
                        );
                    })
                    .unwrap();
            }
            menu_close(server, window);
        }
    }

    mod ownership {
        use super::*;
        use crate::server::test_support::PaneFixture;

        /// Replacement cancels the first owner once; closing cancels only the second owner, once.
        #[test]
        fn teardown_delivers_the_cancel_key_once() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (client, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
            for owner in ["first", "second"] {
                let observed = Rc::clone(&calls);
                assert_eq!(
                    display_menu_with_callback(
                        server,
                        client,
                        Box::new(move |supplied_server, index, key| {
                            assert!(supplied_server.is_none());
                            observed
                                .borrow_mut()
                                .push((owner, index, key));
                        })
                    ),
                    Some(())
                );
                let expected = if owner == "first" {
                    Vec::new()
                } else {
                    vec![("first", u32::MAX, Key::NONE)]
                };
                assert_eq!(*calls.borrow(), expected);
            }

            menu_close(server, window);
            assert_eq!(*calls.borrow(), [("first", u32::MAX, Key::NONE), ("second", u32::MAX, Key::NONE)]);
            menu_close(server, window);
            drop(fixture);
            assert_eq!(*calls.borrow(), [("first", u32::MAX, Key::NONE), ("second", u32::MAX, Key::NONE)]);
        }
    }

    /// C menu.c:265–271 delivers cancellation once before releasing the menu screen's resources.
    #[test]
    fn cancellation_reenters_before_the_screen_resources_are_released() {
        use crate::emulator::hyperlinks::HyperlinkStore;
        use crate::emulator::test_support::hyperlinks::new_hyperlinks;
        use crate::server::test_support::PaneFixture;
        use std::cell::{Cell, RefCell};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = Rc::new(PaneFixture::new(1));
        let server = fixture
            .fixture()
            .borrow();
        let (client, window) = server
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client_keys()[0];
                (
                    client,
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap(),
                )
            });
        let store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(
            server
                .mux()
                .widths(),
        ))));
        let screen_lifetime = Rc::downgrade(&store);
        let during_cancel = screen_lifetime.clone();
        let calls = Rc::new(Cell::new(0));
        let observed = Rc::clone(&calls);
        let cleanup = Rc::downgrade(&fixture);
        assert_eq!(
            display_menu_with_callback(
                server,
                client,
                Box::new(move |supplied, index, key| {
                    assert!(supplied.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    assert!(
                        during_cancel
                            .upgrade()
                            .is_some(),
                        "cancel must precede screen free"
                    );
                    let fixture = cleanup
                        .upgrade()
                        .unwrap();
                    let server = fixture
                        .fixture()
                        .borrow();
                    server
                        .ui()
                        .with_window_ui_mut(window, |ui| {
                            assert!(
                                ui.menu_mut()
                                    .is_none()
                            )
                        });
                    menu_close(server, window);
                    observed.set(observed.get() + 1);
                })
            ),
            Some(())
        );
        // A private hyperlink store makes the screen's existing resource ownership observable without a hook.
        server
            .ui()
            .with_window_ui_mut(window, |ui| {
                ui.menu_mut()
                    .as_mut()
                    .unwrap()
                    .screen()
                    .set_hyperlinks(Some(new_hyperlinks(store)));
            });
        menu_close(server, window);
        assert_eq!(calls.get(), 1);
        assert!(
            screen_lifetime
                .upgrade()
                .is_none()
        );
        menu_close(server, window);
        assert_eq!(calls.get(), 1);
    }

    /// Menu construction uses the production installer; moving the owner preserves its identity.
    #[test]
    fn install_menu_borrow_mutate_and_take_round_trip() {
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::test_support::{window, window_registry_mut};
        use crate::mux::window::WindowRegistryMut;
        use crate::ui::test_support::presentation::WindowUi;

        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        // The menu screen reads window options during initialisation.
        crate::config::test_support::install_non_command_defaults(
            server
                .mux()
                .globals(),
        );
        let size = Size {
            width: 80,
            height: 24,
        };
        let owner = window(server.mux(), size);
        let key = server
            .mux()
            .with_registry_mut(|registry| {
                window_registry_mut::create_window(&mut WindowRegistryMut::new(registry), owner)
            });
        server
            .ui()
            .windows()
            .register(key);
        let client = fixture
            .ui()
            .client(b"window-ui-menu");
        let target = ResolvedTarget {
            window: Some(key),
            ..ResolvedTarget::ZEROED
        };
        assert_eq!(
            menu_display(
                server,
                Menu::new(
                    server
                        .mux()
                        .widths(),
                    b"menu"
                ),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::empty(),
                    starting_choice: -1,
                    event: None,
                    position: Point {
                        x: 6,
                        y: 7
                    },
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: Some(&target),
                    callback: None,
                },
            ),
            Some(())
        );
        let menu = server
            .ui()
            .with_window_ui_mut(key, |ui| {
                ui.menu_mut()
                    .take()
            })
            .flatten()
            .unwrap();
        let identity = std::ptr::from_ref(menu.as_ref());
        let mut ui = WindowUi::default();

        U::window_ui::install_menu(&mut ui, menu);
        assert_eq!(
            std::ptr::from_ref(
                ui.menu()
                    .unwrap()
            ),
            identity
        );
        let installed = ui
            .menu_mut()
            .as_deref_mut()
            .unwrap();
        U::menu_state::resize(
            installed,
            Size {
                width: 8,
                height: 2,
            },
        );
        let area = U::menu_state::area(
            ui.menu()
                .unwrap(),
        );
        assert_eq!(area.origin, Point::default());
        let menu = ui
            .menu_mut()
            .take()
            .unwrap();
        assert!(
            ui.menu()
                .is_none()
        );
        assert_eq!(std::ptr::from_ref(menu.as_ref()), identity);
        drop(menu);
    }

    #[test]
    fn menu_area_projects_installed_bounds_resize_and_removal() {
        use crate::kernel::geometry::Rect;
        use crate::server::test_support::PaneFixture;

        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let ui = server.ui();
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        let window = server
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
        assert_eq!(
            ui.with_window_ui(window, |ui| ui.menu_area())
                .flatten(),
            None
        );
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
        assert_eq!(
            ui.with_window_ui(window, |ui| ui.menu_area())
                .flatten(),
            Some(Rect {
                origin: Point {
                    x: 6,
                    y: 1
                },
                size: Size {
                    width: 8,
                    height: 2
                },
            })
        );
        assert!(crate::ui::overlay::menu::resize_window_menu(
            ui,
            window,
            Size {
                width: 10,
                height: 2
            }
        ));
        let area = ui
            .with_window_ui(window, |ui| ui.menu_area())
            .flatten()
            .unwrap();
        assert_eq!(
            area.origin,
            Point {
                x: 2,
                y: 0
            }
        );
        crate::ui::overlay::menu::take_menu(ui, window);
        assert_eq!(
            ui.with_window_ui(window, |ui| ui.menu_area())
                .flatten(),
            None
        );
    }

    mod scene_building {
        use super::*;
        use crate::kernel::cell::Cell;
        use crate::text::utf8::Utf8Char;
        use crate::ui::test_support::screen_redraw::{RedrawMenuCell, RedrawSpanContent};

        /// Menu geometry and fill cells are sampled once; later UI mutations cannot rewrite a built scene.
        #[test]
        fn menu_and_fill_cells_remain_scene_snapshots() {
            use crate::kernel::border::BoxLines;
            use crate::kernel::cell::GRID_DEFAULT_CELL;
            use crate::kernel::geometry::Size;
            use crate::server::test_support::PaneFixture;
            use crate::server::window_menu::display_menu as menu_display;
            use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (client, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap();
                    (
                        client,
                        window
                            .key()
                            .unwrap(),
                    )
                });
            assert_eq!(
                menu_display(
                    server,
                    Menu::new(
                        server
                            .mux()
                            .widths(),
                        b"menu"
                    ),
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::empty(),
                        starting_choice: -1,
                        event: None,
                        position: Point {
                            x: 6,
                            y: 2
                        },
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    },
                ),
                Some(())
            );
            let inside = Cell {
                character: Utf8Char::from_byte(b'i'),
                ..GRID_DEFAULT_CELL
            };
            let outside = Cell {
                character: Utf8Char::from_byte(b'o'),
                ..GRID_DEFAULT_CELL
            };
            let area = server
                .ui()
                .with_window_ui_mut(window, |ui| {
                    U::window_ui::set_border_cells(ui, inside, outside);
                    U::menu_state::area(
                        ui.menu()
                            .unwrap(),
                    )
                })
                .unwrap();
            let scene = U::screen_redraw::make_scene(server.ui(), client).unwrap();
            assert_eq!(U::scene::menu_geometry(&scene), Some(area));
            assert_eq!((U::scene::inside_cell(&scene), U::scene::outside_cell(&scene)), (inside, outside));
            let spans = &U::scene::lines(&scene)[area
                .origin
                .y as usize]
                .spans[U::screen_redraw::MENU_SPANS];
            let first = spans
                .first()
                .unwrap();
            assert_eq!(
                (first.x, first.width),
                (
                    area.origin
                        .x,
                    area.size
                        .width
                )
            );
            assert!(
                first.data
                    == RedrawSpanContent::Menu(RedrawMenuCell {
                        px: 0,
                        py: 0
                    })
            );

            let resized_area = server
                .ui()
                .with_window_ui_mut(window, |ui| {
                    U::window_ui::set_border_cells(ui, outside, inside);
                    let menu = ui
                        .menu_mut()
                        .as_deref_mut()
                        .unwrap();
                    U::menu_state::resize(
                        menu,
                        Size {
                            width: 4,
                            height: 2,
                        },
                    );
                    U::menu_state::area(menu)
                })
                .unwrap();

            assert_ne!(resized_area, area);
            assert_eq!(U::scene::menu_geometry(&scene), Some(area));
            assert_eq!((U::scene::inside_cell(&scene), U::scene::outside_cell(&scene)), (inside, outside));
            assert_eq!(
                (first.x, first.width),
                (
                    area.origin
                        .x,
                    area.size
                        .width
                )
            );
        }
    }

    #[test]
    fn replacing_a_menu_restores_focus_before_suppressing_it_again() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let (window, _, client) = super::super::pane_focus::tests::focused_client(&fixture);
        let install = || {
            assert_eq!(
                menu_display(
                    server,
                    Menu::new(
                        server
                            .mux()
                            .widths(),
                        b"focus"
                    ),
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: -1,
                        event: None,
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    }
                ),
                Some(())
            );
        };
        crate::server::pane_focus::update_window_focus(server, Some(window));
        install();
        let observed = Rc::new(RefCell::new(Vec::new()));
        for event in ["pane-focus-in", "pane-focus-out"] {
            let observed = Rc::clone(&observed);
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                event.as_bytes(),
                probe::sink(move |_| {
                    observed
                        .borrow_mut()
                        .push(event)
                }),
            );
        }
        install();
        assert_eq!(*observed.borrow(), ["pane-focus-in", "pane-focus-out"]);
    }

    #[test]
    fn closing_a_menu_restores_focus_before_requesting_window_redraw() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let (window, _, client) = super::super::pane_focus::tests::focused_client(&fixture);
        assert_eq!(
            menu_display(
                server,
                Menu::new(
                    server
                        .mux()
                        .widths(),
                    b"focus"
                ),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::NO_MOUSE,
                    starting_choice: -1,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                }
            ),
            Some(())
        );
        server
            .clients()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
            });
        let observed = Rc::new(std::cell::Cell::new(false));
        let seen = Rc::clone(&observed);
        Events::new(
            server
                .events()
                .dispatch(),
        )
        .add_sink(
            b"pane-focus-in",
            probe::sink(move |context| {
                let clients = context
                    .server()
                    .clients();
                clients.with_clients(|clients| {
                    assert!(
                        !clients
                            .client(client)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::REDRAW_WINDOW)
                    );
                });
                seen.set(true);
            }),
        );
        menu_close(server, window);
        assert!(observed.get());
        server
            .clients()
            .with_clients(|clients| {
                assert!(
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::REDRAW_WINDOW)
                )
            });
    }
}
