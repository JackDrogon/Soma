//! The emulator-owned screen companion of one pane, keyed by its model generation.
//! Owns the base-screen slot taken by writers and restored to its exact owner, the status screen,
//! colour palette, synchronized-output dirty rows and deadline order, OSC 133 shell marks, and the input parser
//! handle.
//! Parser registration and lifecycle remain with `InputContexts`; this component owns only its handle.

use soma_cell::cell::Cell;
use soma_colour::colour::Colour;
use soma_colour::colour_palette::ColourPalette;
use soma_timer::deadlines::DeadlineDispatchOrder;

use crate::emulator_timer::InputDeadlineOwner;
use crate::input::parser::input_parser_handle::InputParserHandle;
use crate::pane_settings::PaneSettings;
use crate::screen::screen::Screen;
use crate::screen_write::dirty_rows::DirtyRows;
use crate::shell_marks::ShellMarks;

bitflags::bitflags! {
    /// Live output suppression and presentation invalidation owned by the pane's screens.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ScreenFlags: u8 {
        /// A pending full redraw supersedes incremental pane output.
        const REDRAW = 0x1;
        /// Incremental pane output is explicitly suppressed.
        const DROP = 0x2;
        /// Cached pane styles must be recomputed before use.
        const STYLECHANGED = 0x4;
        /// The pane's theme must be reevaluated for application reporting.
        const THEMECHANGED = 0x8;
        /// The pane's scrollbar needs a redraw independently of its content.
        const REDRAWSCROLLBAR = 0x10;
    }
}

/// Screens, colour overrides and synchronized-output state owned by one pane.
pub struct PaneScreens {
    sync_dirty: DirtyRows,
    sync_deadline_order: Option<DeadlineDispatchOrder>,
    ictx: Option<InputParserHandle>,
    palette: ColourPalette,
    base: Option<Box<Screen>>,
    status_screen: Screen,
    settings: PaneSettings,
    flags: ScreenFlags,
    cached_gc: Cell,
    cached_active_gc: Cell,
    cached_dim: u32,
    cached_active_dim: u32,
    shell_marks: ShellMarks,
}

impl PaneScreens {
    /// Builds empty screen state with an owned base slot and no registered parser or deadline order.
    pub fn new(settings: PaneSettings) -> Self {
        Self {
            sync_dirty: DirtyRows::default(),
            sync_deadline_order: None,
            ictx: None,
            palette: ColourPalette::default(),
            base: Some(Box::default()),
            status_screen: Screen::default(),
            settings,
            flags: ScreenFlags::empty(),
            cached_gc: Cell::ZEROED,
            cached_active_gc: Cell::ZEROED,
            cached_dim: 0,
            cached_active_dim: 0,
            shell_marks: ShellMarks::default(),
        }
    }

    /// What the pane's shell last reported through OSC 133.
    pub fn shell_marks(&self) -> ShellMarks {
        self.shell_marks
    }

    /// The OSC 133 marks the pane's input parser updates.
    pub(crate) fn shell_marks_mut(&mut self) -> &mut ShellMarks {
        &mut self.shell_marks
    }

    /// Returns maintained pane policies even while a writer owns the base-screen slot.
    pub(crate) fn settings(&self) -> PaneSettings {
        self.settings
    }

    /// Initializes or replaces policies at creation, option commit or parent-change boundaries.
    pub fn set_settings(&mut self, settings: PaneSettings) {
        self.settings = settings;
    }

    /// Screen invalidation is live even while a writer owns the base-screen slot.
    pub(crate) fn flags(&self) -> ScreenFlags {
        self.flags
    }

    /// Marks screen state without clearing previously pending invalidation.
    pub fn insert_flags(&mut self, flags: ScreenFlags) {
        self.flags
            .insert(flags);
    }

    /// Acknowledges only the specified screen state.
    pub(crate) fn remove_flags(&mut self, flags: ScreenFlags) {
        self.flags
            .remove(flags);
    }

    /// The cached `window-active-style` or `window-style` cell and its dim level.
    pub(crate) fn cached_window_cell(&self, active: bool) -> (Cell, u32) {
        if active {
            (self.cached_active_gc, self.cached_active_dim)
        } else {
            (self.cached_gc, self.cached_dim)
        }
    }

    /// Publishes a recursive-format base without changing dim or requesting redraw.
    pub(crate) fn set_cached_window_cell(&mut self, active: bool, cell: Cell) {
        if active {
            self.cached_active_gc = cell;
        } else {
            self.cached_gc = cell;
        }
    }

    /// Commits one resolved window-style dim level independently of its cached cell.
    pub(crate) fn set_cached_window_dim(&mut self, active: bool, dim: u32) {
        if active {
            self.cached_active_dim = dim;
        } else {
            self.cached_dim = dim;
        }
    }

    /// Whether the base has saved its primary grid while displaying the alternate screen.
    ///
    /// # Panics
    /// Panics while the base is with its writer; query only at a released boundary.
    pub fn is_alternate(&self) -> bool {
        self.base()
            .saved_grid()
            .is_some()
    }

    /// Borrows the pane-owned base, not a mode screen; invalid while a writer has taken the base slot.
    pub fn base(&self) -> &Screen {
        self.base
            .as_deref()
            .expect("pane screen is with its writer")
    }

    /// Exclusively borrows the base screen; its writer must have restored ownership before this call.
    pub fn base_mut(&mut self) -> &mut Screen {
        self.base
            .as_deref_mut()
            .expect("pane screen is with its writer")
    }

    /// Transfers the screen to its writer until that writer restores it.
    pub(crate) fn take_base(&mut self) -> Box<Screen> {
        self.base
            .take()
            .expect("pane screen is with its writer")
    }

    /// Restores the writer-owned base into its empty slot without changing any mode screen ownership.
    pub(crate) fn restore_base(&mut self, screen: Box<Screen>) {
        debug_assert!(
            self.base
                .is_none(),
            "pane screen was not taken by its writer"
        );
        self.base = Some(screen);
    }

    /// Pane palette override for a colour, or `None` when the caller should retain its existing value.
    pub fn palette(&self, colour: Colour) -> Option<Colour> {
        self.palette
            .get(colour)
    }

    /// Installed parser's stable registry identity; absent before setup or after detaching its handle.
    pub fn input_parser_owner(&self) -> Option<InputDeadlineOwner> {
        self.ictx
            .as_ref()
            .map(InputParserHandle::owner)
    }

    /// Detaches the registration for explicit release after the screen-store borrow ends (respawn, destroy).
    ///
    /// # Panics
    /// Does not panic.
    pub fn take_input_parser(&mut self) -> Option<InputParserHandle> {
        self.ictx
            .take()
    }

    /// Pane-owned colour overrides, independent of which screen a writer currently owns.
    pub fn colour_palette(&self) -> &ColourPalette {
        &self.palette
    }

    /// Borrows pane colour overrides; callers must release this borrow before external effects.
    pub fn colour_palette_mut(&mut self) -> &mut ColourPalette {
        &mut self.palette
    }

    /// Pane status-line screen, separate from the base screen and its writer ownership slot.
    pub fn status_screen(&self) -> &Screen {
        &self.status_screen
    }

    /// Borrows the pane status screen for rebuilding its rendered contents.
    pub fn status_screen_mut(&mut self) -> &mut Screen {
        &mut self.status_screen
    }

    /// Installs a registration, returning any previous lease for explicit release outside the store borrow.
    ///
    /// # Panics
    /// Does not panic.
    pub fn install_input_parser(&mut self, parser: InputParserHandle) -> Option<InputParserHandle> {
        self.ictx
            .replace(parser)
    }

    /// Stable synchronized-output dispatch rank, absent until the pane's deadlines are initialized.
    pub(crate) fn sync_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.sync_deadline_order
    }

    /// Records the order allocated between the pane's resize and scrollbar deadline orders.
    pub fn set_sync_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.sync_deadline_order = Some(order);
    }

    /// Borrows screen-row dirty flags held until synchronized output ends; an empty tracker has no rows.
    pub(crate) fn sync_dirty_rows_mut(&mut self) -> &mut Vec<bool> {
        self.sync_dirty
            .rows_mut()
    }

    /// Borrows both dirty rows and deferred scrolling for a single synchronized-output update.
    pub fn sync_output_mut(&mut self) -> &mut DirtyRows {
        &mut self.sync_dirty
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use soma_cell::cell::{Cell, GRID_DEFAULT_CELL};
    use soma_cell::geometry::Point;
    use soma_colour::colour::Colour;

    use super::PaneScreens;
    use crate::input::parser::input_parser::InputOwner;
    use crate::input::parser::input_parser_handle::InputParserHandle;
    use crate::screen::screen::ScreenMode;
    use crate::test_fixtures::fixture::{EmulatorFixture, default_settings};

    #[test]
    fn defaults_match_empty_pane_screen_state() {
        let mut screens = PaneScreens::new(default_settings().window_defaults);

        assert_eq!(screens.cached_window_cell(false), (Cell::ZEROED, 0));
        assert_eq!(screens.cached_window_cell(true), (Cell::ZEROED, 0));

        assert!(
            screens
                .base
                .is_some()
        );
        assert_eq!(
            screens
                .base()
                .cursor(),
            Point::default()
        );
        assert_eq!(
            screens
                .base()
                .mode(),
            ScreenMode::empty()
        );
        assert_eq!(
            screens
                .base()
                .title(),
            b""
        );
        assert_eq!(
            screens
                .status_screen()
                .cursor(),
            Point::default()
        );
        assert_eq!(
            screens
                .status_screen()
                .mode(),
            ScreenMode::empty()
        );
        assert_eq!(
            screens
                .status_screen()
                .title(),
            b""
        );
        assert_eq!(
            screens
                .colour_palette()
                .foreground(),
            Colour::default()
        );
        assert_eq!(
            screens
                .colour_palette()
                .background(),
            Colour::default()
        );
        assert_eq!(screens.palette(Colour::Palette(1)), None);
        assert_eq!(screens.sync_deadline_order(), None);
        assert_eq!(screens.input_parser_owner(), None);
        assert!(
            screens
                .take_input_parser()
                .is_none()
        );
        assert!(
            screens
                .sync_dirty_rows_mut()
                .is_empty()
        );
    }

    /// Publishing a recursive-format base preserves dim and does not change the other style.
    #[test]
    fn window_cells_and_dims_publish_independently() {
        let mut screens = PaneScreens::new(default_settings().window_defaults);
        for active in [false, true] {
            let cell = Cell {
                foreground: Colour::Palette(7),
                ..GRID_DEFAULT_CELL
            };
            screens.set_cached_window_dim(active, 37);
            screens.set_cached_window_cell(active, cell);
            assert_eq!(screens.cached_window_cell(active), (cell, 37));
            screens.set_cached_window_dim(active, 12);
            assert_eq!(screens.cached_window_cell(active), (cell, 12));
            if !active {
                assert_eq!(screens.cached_window_cell(true), (Cell::ZEROED, 0));
            }
        }
    }

    #[test]
    fn take_restore_returns_the_same_base_to_its_slot() {
        let mut screens = PaneScreens::new(default_settings().window_defaults);
        screens
            .base_mut()
            .set_cursor_x(2);
        screens
            .status_screen_mut()
            .set_cursor_x(9);
        screens
            .colour_palette_mut()
            .set_foreground(Colour::Palette(3));
        let address = ptr::from_ref(screens.base());

        let mut base = screens.take_base();
        assert!(
            screens
                .base
                .is_none()
        );
        assert_eq!(ptr::from_ref(base.as_ref()), address);
        assert_eq!(base.cursor_x(), 2);
        base.set_cursor_x(7);
        screens.restore_base(base);

        assert!(
            screens
                .base
                .is_some()
        );
        assert_eq!(ptr::from_ref(screens.base()), address);
        assert_eq!(
            screens
                .base()
                .cursor_x(),
            7
        );
        assert_eq!(
            screens
                .status_screen()
                .cursor_x(),
            9
        );
        assert_eq!(
            screens
                .colour_palette()
                .foreground(),
            Colour::Palette(3)
        );
    }

    #[test]
    fn parser_handle_install_take_keeps_registration_until_explicit_release() {
        use crate::test_fixtures::input;
        let fixture = EmulatorFixture::new();
        let other = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
        let mut screens = PaneScreens::new(default_settings().window_defaults);
        assert!(
            screens
                .take_input_parser()
                .is_none()
        );
        let handle = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
        let owner = handle.owner();

        assert!(
            screens
                .install_input_parser(handle)
                .is_none()
        );
        assert_eq!(screens.input_parser_owner(), Some(owner));
        let handle = screens
            .take_input_parser()
            .unwrap();

        assert_eq!(handle.owner(), owner);
        assert_eq!(screens.input_parser_owner(), None);
        assert!(
            screens
                .take_input_parser()
                .is_none()
        );
        let emulator = fixture.emulator();
        assert_eq!(emulator.with_input_parser(owner, |_| ()), Some(()));
        fixture.with_paneless_input(|input| handle.release(input));
        assert_eq!(emulator.with_input_parser(owner, |_| ()), None);
        assert_eq!(input::parser_count(fixture.emulator()), 1);
        fixture.with_paneless_input(|input| other.release(input));
    }

    #[test]
    fn dirty_rows_reuse_the_same_vec_allocation() {
        let mut screens = PaneScreens::new(default_settings().window_defaults);
        let rows = screens.sync_dirty_rows_mut();
        rows.resize(24, false);
        rows[3] = true;
        let address = rows.as_ptr();
        let capacity = rows.capacity();

        assert!(screens.sync_dirty_rows_mut()[3]);
        screens
            .sync_dirty_rows_mut()
            .clear();
        let rows = screens.sync_dirty_rows_mut();
        assert!(rows.is_empty());
        assert_eq!(rows.capacity(), capacity);
        rows.resize(12, false);
        assert_eq!(rows.as_ptr(), address);
        assert!(
            rows.iter()
                .all(|dirty| !dirty)
        );
    }
}
