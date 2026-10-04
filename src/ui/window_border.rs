use crate::app::core::CoreState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{FormatContext, FormatFlags, FormatTag};
use crate::mux::model::{ClientKey, PaneKey, WindowKey};
use crate::mux::window::PaneBorderLines;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
use crate::terminal::screen_write::BorderCellType;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::ui::screen_redraw::{RedrawSpan, redraw_get_status_border_cell_type};

/// Border styles, fill cells and pane status drawing over a borrowed role root.
#[derive(Clone, Copy)]
pub(crate) struct WindowBorder<'a> {
    core: &'a CoreState,
}

impl<'a> WindowBorder<'a> {
    /// Borrows the root for one border rendering call chain.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn window_fill_cell(&self, key: WindowKey, inside: bool) -> Cell {
        let mut cell = GRID_DEFAULT_CELL;
        cell.attributes
            .insert(CellAttributes::CHARSET);
        cell.character = BorderCellType::None.single();
        // Preserve the default fill visible to format callbacks before replacing it with the drawn cell.
        let (id, pane) = self
            .core
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("fill window disappeared");
                let (mut inside_cell, mut outside_cell) = window.border_cells();
                if inside {
                    inside_cell = cell;
                } else {
                    outside_cell = cell;
                }
                window.set_border_cells(inside_cell, outside_cell);
                let id = window.id();
                (id, window.active_key())
            });
        let mut formats = FormatTree::new_for_keys(
            self.core,
            FormatContext::NoJobs,
            None,
            None,
            FormatTag::Window(id),
            FormatFlags::NO_JOBS,
        );
        formats.defaults_by_key(None, None, None, pane);
        formats.add(b"is_inside", |message| write!(message, "{}", i32::from(inside)));
        formats.add(b"is_outside", |message| write!(message, "{}", i32::from(!inside)));
        let fill = option_string(self.core, OptionOwner::Window(key), b"fill-character");
        let expanded = formats.expand(&fill);
        let mut screen = Screen::default();
        screen.init(self.core, 1, 1, 0);
        let mut writer = ScreenWriter::start(self.core, &mut screen);
        format_draw(&mut writer, &GRID_DEFAULT_CELL, 1, &expanded, None, false);
        writer.finish();
        drop(writer);
        let drawn = screen
            .grid()
            .view_cell(0, 0);
        if drawn
            .character
            .width()
            == 1
        {
            cell = drawn;
        }
        screen.free();
        cell
    }

    /// Updates both fill cells in order, exposing the same intermediate values to format callbacks.
    pub(crate) fn set_fill_cells(&self, key: WindowKey) {
        let inside = self.window_fill_cell(key, true);
        self.core
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("fill window disappeared");
                let (_, outside) = window.border_cells();
                window.set_border_cells(inside, outside);
            });
        let outside = self.window_fill_cell(key, false);
        self.core
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("fill window disappeared");
                let (inside, _) = window.border_cells();
                window.set_border_cells(inside, outside);
            });
    }
}

impl Cell {
    pub(crate) fn apply_fill(&mut self, fill: &Cell) {
        self.character = fill.character;
        self.attributes
            .insert(fill.attributes);
        self.flags
            .insert(fill.flags);
        if fill.foreground != Colour::Default {
            self.foreground = fill.foreground;
        }
        if fill.background != Colour::Default {
            self.background = fill.background;
        }
        if fill.underline_colour != Colour::Default {
            self.underline_colour = fill.underline_colour;
        }
    }
}

impl WindowBorder<'_> {
    /// Resolves and caches the active or inactive pane border style outside format callbacks.
    pub(crate) fn pane_border_style(&self, pane_key: PaneKey, client_key: ClientKey) -> Cell {
        let (active, cached) = self
            .core
            .with_registry(|registry| {
                let active = registry
                    .client_current_window(client_key)
                    .is_some_and(|window| window.active_key() == Some(pane_key));
                let pane = registry
                    .pane(pane_key)
                    .expect("border pane disappeared");
                (active, pane.cached_border_cell(active))
            });
        if let Some(cell) = cached {
            return cell;
        }
        let (session, current) = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(client_key)
                    .expect("border client disappeared");
                let session_key = client
                    .session_key()
                    .expect("border client missing session");
                let session = registry
                    .session(session_key)
                    .expect("border session disappeared");
                (session_key, session.current_key())
            });
        // Default-only trees do not pin the target client as a job owner.
        let mut formats = FormatTree::new_for_keys(
            self.core,
            FormatContext::Jobs,
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        formats.defaults_by_key(Some(client_key), Some(session), current, Some(pane_key));
        let option = if active {
            b"pane-active-border-style".as_slice()
        } else {
            b"pane-border-style".as_slice()
        };
        let style = self
            .core
            .options(OptionOwner::Pane(pane_key))
            .style(option, Some(&mut formats));
        let cell = style
            .unwrap_or_default()
            .cell;
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("border pane disappeared during format expansion");
                pane.cache_border_cell(active, cell);
            });
        cell
    }
}

impl WindowBorder<'_> {
    /// Rebuilds a pane status screen and reports whether its visible cells changed.
    pub(crate) fn make_pane_status(
        &self,
        pane_key: PaneKey,
        client_key: ClientKey,
        width: u32,
        mut spans: &[RedrawSpan],
    ) -> bool {
        let (session, current, pane_id, window_key) = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(client_key)
                    .expect("status client disappeared");
                let session_key = client
                    .session_key()
                    .expect("status client missing session");
                let session = registry
                    .session(session_key)
                    .expect("status session disappeared");
                let pane = registry
                    .pane(pane_key)
                    .expect("status pane disappeared");
                (
                    session_key,
                    session.current_key(),
                    pane.id(),
                    pane.window_key()
                        .expect("status pane missing window"),
                )
            });
        let status = self
            .core
            .panes()
            .pane_status(pane_key);
        // A zero-width status line has no cells, just as in the C loop.
        if status == crate::mux::window::PaneStatus::Off || width == 0 {
            return false;
        }
        let mut formats = FormatTree::new_for_keys(
            self.core,
            FormatContext::Jobs,
            Some(client_key),
            None,
            FormatTag::Pane(pane_id),
            FormatFlags::STATUS,
        );
        formats.defaults_by_key(Some(client_key), Some(session), current, Some(pane_key));
        let border_format = option_string(self.core, OptionOwner::Pane(pane_key), b"pane-border-format");
        let expanded = formats.expand_time(&border_format);
        let mut cell = self.pane_border_style(pane_key, client_key);
        let lines = self
            .core
            .panes()
            .pane_border_lines(pane_key);
        let pane_index = if lines == PaneBorderLines::PANE_LINES_NUMBER {
            let base = option_number(self.core, OptionOwner::Window(window_key), b"pane-base-index") as u32;
            self.core
                .with_registry(|registry| {
                    let window = registry
                        .window_storage(window_key)
                        .expect("status window disappeared");
                    window.pane_index(pane_key, base)
                })
        } else {
            None
        };
        // Draw into detached storage so no registry borrow crosses writer effects.
        let (mut old, mut ranges) = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("status pane disappeared");
                (
                    std::mem::take(pane.status_screen_mut()),
                    std::mem::take(
                        pane.border_status_line_mut()
                            .ranges_mut(),
                    ),
                )
            });
        let mut screen = Screen::default();
        screen.init(self.core, width, 1, 0);
        screen.set_mode(ScreenMode::empty());
        let mut writer = ScreenWriter::start(self.core, &mut screen);
        for column in 0..width {
            let kind = redraw_get_status_border_cell_type(&mut spans, column);
            kind.set_pane_cell(lines, pane_index, &mut cell);
            writer.write_cell(&cell);
        }
        cell.attributes
            .remove(CellAttributes::CHARSET);
        writer.cursor_move(Some(0), Some(0), false);
        ranges.clear();
        format_draw(&mut writer, &cell, width, &expanded, Some(&mut ranges), false);
        writer.finish();
        drop(writer);
        drop(formats);
        let changed = !screen
            .grid()
            .has_same_cells(old.grid());
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("status pane disappeared");
                *pane.status_screen_mut() = screen;
                *pane.border_status_line_mut() = crate::terminal::style::StyleLine::new(expanded, ranges);
            });
        old.free();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::utf8::Utf8Char;

    mod cached_styles {
        use super::*;

        /// Given a cached inactive border, when drawn without a session, then the cache bypasses format expansion.
        #[test]
        fn an_inactive_cache_hit_keeps_the_complete_cell() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"border-cache");
            let cell = Cell {
                foreground: Colour::Palette(3),
                background: Colour::Palette(4),
                attributes: CellAttributes::BRIGHT,
                character: Utf8Char::from_byte(b'!'),
                ..GRID_DEFAULT_CELL
            };
            let pane = core.with_registry_mut(|registry| {
                let mut pane = crate::mux::window::Pane::empty();
                pane.cache_border_cell(false, cell);
                registry.insert_pane(Box::new(pane))
            });

            // When
            let drawn = WindowBorder::new(&core).pane_border_style(pane, client);

            // Then
            assert_eq!(drawn, cell, "a cached cell must not be recomputed or partially copied");
        }
    }

    mod border_characters {
        use super::*;

        /// Given a numbered border, when a pane is present or absent, then digits wrap and fill stays ACS.
        #[test]
        fn numbered_borders_keep_digits_and_the_no_pane_marker() {
            for (kind, pane, bytes, charset) in [
                (BorderCellType::Vertical, Some(0), b"0".as_slice(), false),
                (BorderCellType::Cross, Some(17), b"7".as_slice(), false),
                (BorderCellType::DownRight, None, b"*".as_slice(), false),
                (BorderCellType::None, Some(17), b"~".as_slice(), true),
            ] {
                let mut cell = GRID_DEFAULT_CELL;
                kind.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, pane, &mut cell);
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    bytes
                );
                assert_eq!(
                    cell.attributes
                        .contains(CellAttributes::CHARSET),
                    charset
                );
            }
        }

        /// Given each junction and border style, when selected, then its bytes and charset stay fixed.
        #[test]
        fn every_style_preserves_each_junction() {
            // Given
            let kinds = [
                BorderCellType::Vertical,
                BorderCellType::Horizontal,
                BorderCellType::DownRight,
                BorderCellType::DownLeft,
                BorderCellType::UpRight,
                BorderCellType::UpLeft,
                BorderCellType::DownTee,
                BorderCellType::UpTee,
                BorderCellType::RightTee,
                BorderCellType::LeftTee,
                BorderCellType::Cross,
                BorderCellType::None,
            ];
            let styles = [
                (PaneBorderLines::PANE_LINES_SINGLE, "xqlkmjwvtun~", true),
                (PaneBorderLines::PANE_LINES_SIMPLE, "|-+++++++++.", false),
                (PaneBorderLines::PANE_LINES_DOUBLE, "║═╔╗╚╝╦╩╠╣╬·", false),
                (PaneBorderLines::PANE_LINES_HEAVY, "┃━┏┓┗┛┳┻┣┫╋·", false),
                (PaneBorderLines::PANE_LINES_ROUNDED, "│─╭╮╰╯┳┻├┤╋·", false),
                (PaneBorderLines::PANE_LINES_NONE, "            ", false),
                (PaneBorderLines::PANE_LINES_SPACES, "            ", false),
            ];
            for (style, expected, charset) in styles {
                for (kind, character) in kinds
                    .into_iter()
                    .zip(expected.chars())
                {
                    let mut cell = GRID_DEFAULT_CELL;
                    // When
                    kind.set_pane_cell(style, None, &mut cell);
                    // Then
                    let mut bytes = [0; 4];
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        character
                            .encode_utf8(&mut bytes)
                            .as_bytes(),
                        "style {style:?}, junction {kind:?}"
                    );
                    assert_eq!(
                        cell.attributes
                            .contains(CellAttributes::CHARSET),
                        charset,
                        "style {style:?}, junction {kind:?}"
                    );
                }
            }
        }
    }

    mod fill_cells {
        use super::*;

        /// Given a double-width fill character, when drawn into one cell, then both sides contain its clipped space.
        #[test]
        fn wide_fill_characters_leave_a_clipped_space() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let window = core.with_registry(|registry| {
                registry
                    .pane(fixture.pane())
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            core.global_window_options()
                .borrow_mut()
                .set_string(b"fill-character", "界".as_bytes(), false);
            // When
            WindowBorder::new(core).set_fill_cells(window);
            // Then
            let (inside, outside) = core.with_registry(|registry| {
                registry
                    .window(window)
                    .unwrap()
                    .border_cells()
            });
            for cell in [inside, outside] {
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    b" "
                );
                assert!(
                    !cell
                        .attributes
                        .contains(CellAttributes::CHARSET)
                );
            }
        }
    }

    #[test]
    fn numbered_borders_preserve_last_digit_and_missing_pane_marker() {
        let mut cell = GRID_DEFAULT_CELL;
        BorderCellType::Horizontal.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, Some(27), &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"7"
        );
        assert!(
            !cell
                .attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Horizontal.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"*"
        );
        BorderCellType::None.set_pane_cell(PaneBorderLines::PANE_LINES_NUMBER, Some(27), &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"~"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
    }

    #[test]
    fn simple_and_single_borders_keep_charset_and_cell_bytes() {
        let mut cell = GRID_DEFAULT_CELL;
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_SINGLE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"n"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_SIMPLE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"+"
        );
        assert!(
            !cell
                .attributes
                .contains(CellAttributes::CHARSET)
        );
        BorderCellType::Cross.set_pane_cell(PaneBorderLines::PANE_LINES_NONE, None, &mut cell);
        assert_eq!(
            cell.character
                .as_bytes(),
            b" "
        );
    }

    #[test]
    fn default_fill_colours_do_not_replace_the_border_style() {
        let mut cell = GRID_DEFAULT_CELL;
        cell.foreground = Colour::Palette(3);
        cell.background = Colour::Palette(4);
        cell.underline_colour = Colour::Palette(5);
        let mut fill = GRID_DEFAULT_CELL;
        fill.character = Utf8Char::from_byte(b'.');
        cell.apply_fill(&fill);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"."
        );
        assert_eq!(cell.foreground, Colour::Palette(3));
        assert_eq!(cell.background, Colour::Palette(4));
        assert_eq!(cell.underline_colour, Colour::Palette(5));
    }
}
