//! Window-menu installation and close use cases in tmux's `menu.c` order.

use soma_kernel::model_key::{ClientKey, WindowKey};
use soma_mux::layout::layout_tree::layout_invalidate_scene;
use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, install_menu, prepare_window_menu, take_menu};

use super::server_borrow::ServerBorrow;
use crate::pane_focus;
use crate::server_actions::ServerActions;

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
    use soma_emulator::screen::screen::ScreenMode;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_kernel::border::BoxLines;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::geometry::{Point, Size};
    use soma_kernel::key::key::Key;
    use soma_kernel::model_key::ClientKey;
    use soma_ui::overlay::menu::{self, Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec};

    use super::{close_menu as menu_close, display_menu as menu_display};
    use crate::event_dispatch::{self, SinkExecutor};
    use crate::server_borrow::ServerBorrow;
    use crate::test_fixtures as S;

    fn menu_fixture(server: ServerBorrow<'_>, client: ClientKey) -> Menu {
        let mut menu = Menu::new(
            server
                .mux()
                .widths(),
            b"",
        );
        for name in [b"one".as_slice(), b"", b"-hidden", b"four"] {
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
        menu
    }

    mod display {
        use super::*;
        use crate::test_fixtures::PaneFixture;

        #[test]
        fn borderless_size_ignores_the_title_and_drives_placement_cursor_and_resize() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                for starting_choice in [0, 3, -1] {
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
                                starting_choice,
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
                    let area = server
                        .ui()
                        .with_window_ui(window, |ui| ui.menu_area())
                        .flatten()
                        .unwrap();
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
                            assert_eq!(area.size, expected_size);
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
                                area.origin,
                                if borderless {
                                    Point {
                                        x: 10,
                                        y: 1,
                                    }
                                } else {
                                    Point::default()
                                }
                            );
                            let border = u32::from(!borderless);
                            assert_eq!(
                                state.cursor(),
                                Point {
                                    x: area
                                        .origin
                                        .x
                                        + 1
                                        + border,
                                    y: if starting_choice < 0 {
                                        area.origin
                                            .y
                                    } else {
                                        area.origin
                                            .y
                                            + border
                                            + starting_choice as u32
                                    },
                                }
                            );
                        })
                        .unwrap();
                    assert!(menu::resize_window_menu(
                        server.ui(),
                        window,
                        Size {
                            width: 9,
                            height: 3
                        }
                    ));
                    let resized = server
                        .ui()
                        .with_window_ui(window, |ui| ui.menu_area())
                        .flatten()
                        .unwrap();
                    assert_eq!(resized.origin, Point::default());
                    assert_eq!(resized.size, area.size);
                }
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
                menu_fixture(fixture.borrow(), client),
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

        /// Given an attached client, when mouse input is disabled, then installation selects the next usable row.
        #[test]
        fn mouse_flags_control_initial_selection_and_screen_mode() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                    menu_fixture(server, client),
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
                let area = server
                    .ui()
                    .with_window_ui(window, |ui| ui.menu_area())
                    .flatten()
                    .unwrap();
                server
                    .ui()
                    .with_window_ui_mut(window, |ui| {
                        let menu = ui
                            .menu_mut()
                            .as_deref_mut()
                            .unwrap();
                        assert_eq!(
                            menu.cursor()
                                .y,
                            expected.map_or(
                                area.origin
                                    .y,
                                |index| area
                                    .origin
                                    .y
                                    + 1
                                    + index
                            )
                        );
                        assert_eq!(
                            menu.screen()
                                .mode()
                                .contains(ScreenMode::MOUSE_ALL),
                            flags.is_empty()
                        );
                        assert_eq!(
                            area.origin,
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

    /// Menu construction uses the production installer; moving the owner preserves its identity.
    #[test]
    fn install_menu_borrow_mutate_and_take_round_trip() {
        use std::ptr;

        use soma_kernel::target::ResolvedTarget;

        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        // The menu screen reads window options during initialisation.
        S::install_non_command_defaults(
            server
                .mux()
                .globals(),
        );
        let size = Size {
            width: 80,
            height: 24,
        };
        let key = S::window(server, size);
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
        let identity = ptr::from_ref(menu.as_ref());
        server
            .ui()
            .with_window_ui_mut(key, |ui| {
                *ui.menu_mut() = Some(menu);
                assert_eq!(
                    ptr::from_ref(
                        ui.menu()
                            .unwrap()
                    ),
                    identity
                );
            });
        assert!(menu::resize_window_menu(
            server.ui(),
            key,
            Size {
                width: 8,
                height: 2,
            }
        ));
        let area = server
            .ui()
            .with_window_ui(key, |ui| ui.menu_area())
            .flatten()
            .unwrap();
        assert_eq!(area.origin, Point::default());
        let menu = server
            .ui()
            .with_window_ui_mut(key, |ui| {
                ui.menu_mut()
                    .take()
            })
            .flatten()
            .unwrap();
        assert!(
            server
                .ui()
                .with_window_ui(key, |ui| ui
                    .menu()
                    .is_none())
                .unwrap()
        );
        assert_eq!(ptr::from_ref(menu.as_ref()), identity);
        drop(menu);
    }

    #[test]
    fn menu_area_projects_installed_bounds_resize_and_removal() {
        use soma_kernel::geometry::Rect;
        use soma_ui::overlay::menu;

        use crate::test_fixtures::PaneFixture;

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
        assert!(menu::resize_window_menu(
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
        menu::take_menu(ui, window);
        assert_eq!(
            ui.with_window_ui(window, |ui| ui.menu_area())
                .flatten(),
            None
        );
    }

    mod scene_building {
        /// Menu geometry is returned by value; resizing cannot rewrite an earlier projection.
        #[test]
        fn menu_and_fill_cells_remain_scene_snapshots() {
            use soma_kernel::border::BoxLines;
            use soma_kernel::geometry::{Point, Size};
            use soma_runtime::runtime_startup;
            use soma_ui::overlay::menu::{self, Menu, MenuDisplayOptions, MenuFlags};

            use crate::test_fixtures::PaneFixture;
            use crate::window_menu::display_menu as menu_display;

            let runtime = runtime_startup::build_current_thread().unwrap();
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
            let area = server
                .ui()
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten()
                .unwrap();
            assert!(menu::resize_window_menu(
                server.ui(),
                window,
                Size {
                    width: 4,
                    height: 2
                }
            ));
            let resized_area = server
                .ui()
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten()
                .unwrap();

            assert_ne!(resized_area, area);
        }
    }

    #[test]
    fn replacing_a_menu_restores_focus_before_suppressing_it_again() {
        use soma_runtime::runtime_startup;

        use crate::pane_focus;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        fn observe(server: ServerBorrow<'_>, event: &Notification) {
            S::record_tag(server, event.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        let (window, _, client) = pane_focus::tests::focused_client(&fixture);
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
        pane_focus::update_window_focus(server, Some(window));
        install();
        for event in ["pane-focus-in", "pane-focus-out"] {
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(event.as_bytes(), SinkKind::HookEvent);
        }
        install();
        assert_eq!(S::tags(server), [b"pane-focus-in".to_vec(), b"pane-focus-out".to_vec()]);
    }

    #[test]
    fn closing_a_menu_restores_focus_before_requesting_window_redraw() {
        use soma_runtime::runtime_startup;

        use crate::pane_focus;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        fn observe(server: ServerBorrow<'_>, event: &Notification) {
            server
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(clients.client_keys()[0])
                        .unwrap();
                    assert!(
                        !client
                            .flags()
                            .contains(ClientFlags::REDRAW_WINDOW)
                    );
                });
            S::record_tag(server, event.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        let (window, _, client) = pane_focus::tests::focused_client(&fixture);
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
        Events::new(
            server
                .events()
                .dispatch(),
        )
        .add_sink(b"pane-focus-in", SinkKind::HookEvent);
        menu_close(server, window);
        assert_eq!(S::tags(server), [b"pane-focus-in".to_vec()]);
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
