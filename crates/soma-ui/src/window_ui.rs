//! Per-window presentation state, separate from the mux model and its ownership counts.

use soma_kernel::cell::Cell;
use soma_kernel::geometry::{Point, Rect};

use crate::overlay::menu_state::MenuState;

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

/// Test access to installing window menus and seeding menu-position and border-fill state.
#[cfg(test)]
pub mod test_hooks {
    use super::{Cell, MenuState, Point, WindowUi};

    /// Records the resolved inside and outside border cells.
    pub fn set_border_cells(window: &mut WindowUi, inside: Cell, outside: Cell) {
        window.set_border_cells(inside, outside);
    }

    /// Remembers the last menu's window-relative position.
    pub fn set_menu_last(window: &mut WindowUi, point: Point) {
        window.set_menu_last(point);
    }

    /// Installs a prepared window menu.
    pub fn install_menu(window: &mut WindowUi, menu: Box<MenuState>) {
        window.install_menu(menu);
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::attributes::CellAttributes;
    use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use soma_kernel::geometry::Point;

    use super::WindowUi;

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
}
