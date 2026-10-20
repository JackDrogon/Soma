//! Per-window presentation state, separate from the mux model and its ownership counts.

use crate::kernel::cell::Cell;
use crate::kernel::geometry::{Point, Rect};
use crate::ui::overlay::MenuState;

/// Per-window presentation state owned by the UI context, keyed by the model's `WindowKey`.
pub struct WindowUi {
    menu: Option<Box<MenuState>>,
    menu_last_px: u32,
    menu_last_py: u32,
    inside_cell: Cell,
    outside_cell: Cell,
}

impl Default for WindowUi {
    /// Preserves the empty menu, origin and zeroed border cells of a newly created window.
    fn default() -> Self {
        Self {
            menu: None,
            menu_last_px: 0,
            menu_last_py: 0,
            inside_cell: Cell::ZEROED,
            outside_cell: Cell::ZEROED,
        }
    }
}

impl WindowUi {
    /// Menu geometry copied by callers at the visibility/focus computation point.
    pub fn menu_area(&self) -> Option<Rect> {
        self.menu()
            .map(|menu| menu.area())
    }

    /// Borrows the installed menu for a non-reentrant read, without transferring callback ownership.
    pub fn menu(&self) -> Option<&MenuState> {
        self.menu
            .as_deref()
    }

    /// Lends the owner slot so callers can detach it before cancellation or reentrant callbacks.
    pub fn menu_mut(&mut self) -> &mut Option<Box<MenuState>> {
        &mut self.menu
    }

    /// Owns a prepared menu after the caller has cancelled and detached any previous menu.
    pub(crate) fn install_menu(&mut self, menu: Box<MenuState>) {
        self.menu = Some(menu);
    }

    /// Snapshots the last menu's window-relative cell position without retaining the menu.
    pub fn menu_last(&self) -> Point {
        Point {
            x: self.menu_last_px,
            y: self.menu_last_py,
        }
    }

    /// Remembers the last menu position in window-relative cells even after the menu closes.
    pub(crate) fn set_menu_last(&mut self, point: Point) {
        self.menu_last_px = point.x;
        self.menu_last_py = point.y;
    }

    /// Copies the last resolved inside/outside border cells, in that order.
    pub(crate) fn border_cells(&self) -> (Cell, Cell) {
        (self.inside_cell, self.outside_cell)
    }

    /// Commits resolved border styles without performing option lookup or drawing.
    pub(crate) fn set_border_cells(&mut self, inside: Cell, outside: Cell) {
        self.inside_cell = inside;
        self.outside_cell = outside;
    }
}

#[cfg(test)]
mod tests {
    use super::WindowUi;
    use crate::app::core::test_support::test_core;
    use crate::client::test_support::register_test_client;
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::border::BoxLines;
    use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use crate::kernel::geometry::{Point, Size};
    use crate::kernel::target::ResolvedTarget;
    use crate::mux::window::WindowRegistryMut;
    use crate::mux::window::test_support::window;
    use crate::server::window_menu::display_menu as menu_display;
    use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

    #[test]
    fn default_matches_new_window_presentation_state() {
        let mut ui = WindowUi::default();

        assert!(
            ui.menu()
                .is_none()
        );
        assert!(
            ui.menu_mut()
                .is_none()
        );
        assert_eq!(ui.menu_last(), Point::default());
        assert_eq!(ui.border_cells(), (Cell::ZEROED, Cell::ZEROED));
    }

    /// Menu construction uses the production installer; moving the owner preserves its identity.
    #[test]
    fn install_menu_borrow_mutate_and_take_round_trip() {
        let core = test_core();
        // The menu screen reads window options during initialisation.
        crate::config::test_support::install_non_command_defaults(&core);
        let size = Size {
            width: 80,
            height: 24,
        };
        let owner = Box::new(window(&core, size));
        let key = core
            .mux_borrow()
            .with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(owner));
        core.ui_borrow()
            .windows()
            .register(key);
        let client = register_test_client(&core, b"window-ui-menu");
        let target = ResolvedTarget {
            window: Some(key),
            ..ResolvedTarget::ZEROED
        };
        assert_eq!(
            menu_display(
                core.server_borrow(),
                Menu::new(
                    core.mux_borrow()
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
        let menu = core
            .ui_borrow()
            .with_window_ui_mut(key, |ui| {
                ui.menu_mut()
                    .take()
            })
            .flatten()
            .unwrap();
        let identity = std::ptr::from_ref(menu.as_ref());
        let mut ui = WindowUi::default();

        ui.install_menu(menu);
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
        installed.resize(Size {
            width: 8,
            height: 2,
        });
        let area = ui
            .menu()
            .unwrap()
            .area();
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
    fn last_menu_position_round_trips_without_a_menu() {
        let mut ui = WindowUi::default();
        let position = Point {
            x: 17,
            y: 9,
        };

        ui.set_menu_last(position);

        assert_eq!(ui.menu_last(), position);
        assert!(
            ui.menu()
                .is_none()
        );
    }

    #[test]
    fn border_cells_round_trip_in_inside_outside_order() {
        let mut ui = WindowUi::default();
        let inside = Cell {
            attributes: CellAttributes::BRIGHT,
            ..GRID_DEFAULT_CELL
        };
        let outside = Cell {
            attributes: CellAttributes::REVERSE,
            ..GRID_DEFAULT_CELL
        };

        ui.set_border_cells(inside, outside);

        assert_eq!(ui.border_cells(), (inside, outside));
    }

    #[test]
    fn menu_area_projects_installed_bounds_resize_and_removal() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::geometry::Rect;

        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let ui = core.ui_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        let window = core
            .mux_borrow()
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
            core.server_borrow(),
            Menu::new(
                core.mux_borrow()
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
}
