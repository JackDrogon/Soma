use crate::app::core::CoreState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::format::FormatContext;
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::mux::model::{ClientKey, PaneKey, WindowKey};
use crate::mux::window::PaneBorderLines;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::Utf8Char;
use crate::ui::screen_redraw::{BorderCellType, RedrawSpan, redraw_get_status_border_cell_type};

pub const CELL_BORDERS: [u8; 14] = *b" xqlkmjwvtun~\0";
pub const SIMPLE_BORDERS: [u8; 14] = *b" |-+++++++++.\0";
pub const FORMAT_STATUS: i32 = 0x1;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_PANE: u32 = 0x80000000;
pub const FORMAT_WINDOW: u32 = 0x40000000;

/// C `format_create` takes the tag as `int`. `FORMAT_PANE` is `0x80000000`, so this is a bit cast.
fn format_tag(flag: u32, id: u32) -> i32 {
    (flag | id) as i32
}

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
        let mut cell = grid_default_cell;
        cell.attributes
            .insert(CellAttributes::CHARSET);
        cell.character = Utf8Char::from_byte(CELL_BORDERS[BorderCellType::None as usize]);
        // Preserve the default fill visible to format callbacks before replacing it with the drawn cell.
        let (id, pane) = self
            .core
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("fill window disappeared");
                if inside {
                    window.inside_cell = cell;
                } else {
                    window.outside_cell = cell;
                }
                let id = window
                    .id
                    .get();
                (id, window.active_key())
            });
        let mut formats = FormatTree::new_for_keys(
            self.core,
            FormatContext::NoJobs,
            None,
            None,
            format_tag(FORMAT_WINDOW, id),
            FORMAT_NOJOBS,
        );
        formats.defaults_by_key(None, None, None, pane);
        formats.add(b"is_inside", |message| write!(message, "{}", i32::from(inside)));
        formats.add(b"is_outside", |message| write!(message, "{}", i32::from(!inside)));
        let fill = option_string(self.core, OptionOwner::Window(key), b"fill-character");
        let expanded = formats.expand(&fill);
        let mut screen = Screen::default();
        screen.init(self.core, 1, 1, 0);
        let mut writer = ScreenWriter::start(self.core, &mut screen);
        format_draw(&mut writer, &grid_default_cell, 1, &expanded, None, false);
        writer.finish();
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
}

#[cfg(test)]
mod tests {
    use super::*;

    mod border_characters {
        use super::*;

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
                    let mut cell = grid_default_cell;
                    // When
                    cell.set_border_character(style, kind, None);
                    // Then
                    let mut bytes = [0; 4];
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        character
                            .encode_utf8(&mut bytes)
                            .as_bytes(),
                        "style {}, junction {kind:?}",
                        style.0
                    );
                    assert_eq!(
                        cell.attributes
                            .contains(CellAttributes::CHARSET),
                        charset,
                        "style {}, junction {kind:?}",
                        style.0
                    );
                }
            }
        }
    }

    #[test]
    fn numbered_borders_preserve_last_digit_and_missing_pane_marker() {
        let mut cell = grid_default_cell;
        cell.set_border_character(PaneBorderLines::PANE_LINES_NUMBER, BorderCellType::Horizontal, Some(27));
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
        cell.set_border_character(PaneBorderLines::PANE_LINES_NUMBER, BorderCellType::Horizontal, None);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"*"
        );
        cell.set_border_character(PaneBorderLines::PANE_LINES_NUMBER, BorderCellType::None, Some(27));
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
        let mut cell = grid_default_cell;
        cell.set_border_character(PaneBorderLines::PANE_LINES_SINGLE, BorderCellType::Cross, None);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"n"
        );
        assert!(
            cell.attributes
                .contains(CellAttributes::CHARSET)
        );
        cell.set_border_character(PaneBorderLines::PANE_LINES_SIMPLE, BorderCellType::Cross, None);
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
        cell.set_border_character(PaneBorderLines::PANE_LINES_NONE, BorderCellType::Cross, None);
        assert_eq!(
            cell.character
                .as_bytes(),
            b" "
        );
    }

    #[test]
    fn default_fill_colours_do_not_replace_the_border_style() {
        let mut cell = grid_default_cell;
        cell.foreground = Colour::Palette(3);
        cell.background = Colour::Palette(4);
        cell.underline_colour = Colour::Palette(5);
        let mut fill = grid_default_cell;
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

pub fn window_set_fill_cells(core: &CoreState, key: WindowKey) {
    let borders = WindowBorder::new(core);
    let inside = borders.window_fill_cell(key, true);
    core.with_registry_mut(|registry| {
        registry
            .window_mut(key)
            .expect("fill window disappeared")
            .inside_cell = inside;
    });
    let outside = borders.window_fill_cell(key, false);
    core.with_registry_mut(|registry| {
        registry
            .window_mut(key)
            .expect("fill window disappeared")
            .outside_cell = outside;
    });
}

impl Cell {
    pub(crate) fn set_border_character(
        &mut self,
        lines: PaneBorderLines,
        kind: BorderCellType,
        pane_index: Option<u32>,
    ) {
        self.attributes
            .remove(CellAttributes::CHARSET);
        self.character = match lines {
            PaneBorderLines::PANE_LINES_NUMBER if kind == BorderCellType::None => {
                self.attributes
                    .insert(CellAttributes::CHARSET);
                Utf8Char::from_byte(CELL_BORDERS[kind as usize])
            }
            PaneBorderLines::PANE_LINES_NUMBER => {
                let character = match pane_index {
                    Some(index) => b'0' + (index % 10) as u8,
                    None => b'*',
                };
                Utf8Char::from_byte(character)
            }
            PaneBorderLines::PANE_LINES_DOUBLE => *tty_acs_double_borders(kind as i32),
            PaneBorderLines::PANE_LINES_HEAVY => *tty_acs_heavy_borders(kind as i32),
            PaneBorderLines::PANE_LINES_ROUNDED => *tty_acs_rounded_borders(kind as i32),
            PaneBorderLines::PANE_LINES_SIMPLE => Utf8Char::from_byte(SIMPLE_BORDERS[kind as usize]),
            PaneBorderLines::PANE_LINES_NONE | PaneBorderLines::PANE_LINES_SPACES => Utf8Char::from_byte(b' '),
            _ => {
                self.attributes
                    .insert(CellAttributes::CHARSET);
                Utf8Char::from_byte(CELL_BORDERS[kind as usize])
            }
        };
    }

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
                let cached = if active {
                    if pane.active_border_gc_set != 0 {
                        Some(pane.active_border_gc)
                    } else {
                        None
                    }
                } else if pane.border_gc_set != 0 {
                    Some(pane.border_gc)
                } else {
                    None
                };
                (active, cached)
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
        let mut formats = FormatTree::new_for_keys(self.core, FormatContext::Jobs, None, None, 0, 0);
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
                if active {
                    pane.active_border_gc = cell;
                    pane.active_border_gc_set = 1;
                } else {
                    pane.border_gc = cell;
                    pane.border_gc_set = 1;
                }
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
                    pane.id
                        .get(),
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
            format_tag(FORMAT_PANE, pane_id),
            FORMAT_STATUS,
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
                    std::mem::take(&mut pane.status_screen),
                    std::mem::take(
                        &mut pane
                            .border_status_line
                            .ranges,
                    ),
                )
            });
        let mut screen = Screen::default();
        screen.init(self.core, width, 1, 0);
        screen.mode = ScreenMode::empty();
        let mut writer = ScreenWriter::start(self.core, &mut screen);
        for column in 0..width {
            let kind = redraw_get_status_border_cell_type(&mut spans, column);
            cell.set_border_character(lines, kind, pane_index);
            writer.write_cell(&cell);
        }
        cell.attributes
            .remove(CellAttributes::CHARSET);
        writer.cursor_move(Some(0), Some(0), false);
        ranges.clear();
        format_draw(&mut writer, &cell, width, &expanded, Some(&mut ranges), false);
        writer.finish();
        drop(formats);
        let changed = !screen
            .grid()
            .has_same_cells(old.grid());
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("status pane disappeared");
                pane.status_screen = screen;
                pane.border_status_line
                    .ranges = ranges;
                pane.border_status_line
                    .expanded = Some(expanded);
            });
        old.free();
        changed
    }
}
