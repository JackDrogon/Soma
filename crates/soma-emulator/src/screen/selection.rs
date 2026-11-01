//! Copy-mode selection geometry and cell styling from tmux `screen.c`.

use core::cmp::Ordering;

use soma_kernel::attributes::CellAttributes;
use soma_kernel::cell::Cell;
use soma_kernel::option_choices::ModeKeys;

/// The selected area of a screen (tmux `struct screen_sel`): which cells copy
/// mode draws selected, and the cell they are drawn with. A screen owns an optional
/// selection; hiding it preserves geometry while suppressing both coverage and styling.
#[derive(Clone, Copy)]
pub struct Selection {
    /// Kept but not drawn, as when both ends scroll off the same side of the view.
    hidden: bool,
    rectangle: bool,
    mode_keys: ModeKeys,
    /// Where the selection was started (tmux `sx`, `sy`).
    start_x: u32,
    start_y: u32,
    /// The other end, where the cursor is (tmux `ex`, `ey`).
    end_x: u32,
    end_y: u32,
    /// First selectable column: the columns left of it hold copy mode's line numbers.
    clip_x: u32,
    /// The style selected cells are drawn with.
    cell: Cell,
}
impl Selection {
    /// Creates a visible selection with the supplied geometry, clipping and cell style.
    pub fn new(
        rectangle: bool,
        mode_keys: ModeKeys,
        start: (u32, u32),
        end: (u32, u32),
        clip_x: u32,
        cell: Cell,
    ) -> Self {
        Self {
            hidden: false,
            rectangle,
            mode_keys,
            start_x: start.0,
            start_y: start.1,
            end_x: end.0,
            end_y: end.1,
            clip_x,
            cell,
        }
    }

    /// Changes visibility without discarding the stored selection geometry.
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// The screen row where the selection started.
    pub fn start_y(&self) -> u32 {
        self.start_y
    }

    /// The screen row of the selection's other endpoint.
    pub fn end_y(&self) -> u32 {
        self.end_y
    }

    /// Tests visible coverage, excluding hidden selections and columns left of `clip_x`.
    /// Port of `screen_check_selection()`; stream endpoints depend on the key mode.
    pub fn contains(&self, x: u32, y: u32) -> bool {
        if self.hidden || x < self.clip_x {
            return false;
        }
        if self.rectangle {
            self.rectangle_contains(x, y)
        } else {
            self.stream_contains(x, y)
        }
    }

    /// `src` as drawn inside the selection, or `None` while the selection is hidden.
    /// Port of `screen_select_cell()`: the selection style, keeping `src`'s character
    /// and flags, and its colours where the style leaves them default. Does not test geometry.
    pub fn selected_cell(&self, src: &Cell) -> Option<Cell> {
        if self.hidden {
            return None;
        }
        let mut cell = self.cell;
        if cell
            .foreground
            .is_default_or_terminal()
        {
            cell.foreground = src.foreground;
        }
        if cell
            .background
            .is_default_or_terminal()
        {
            cell.background = src.background;
        }
        cell.character
            .copy_from(&src.character);
        cell.flags = src.flags;
        if cell
            .attributes
            .contains(CellAttributes::NO_ATTRIBUTES)
        {
            cell.attributes
                .insert(src.attributes & CellAttributes::CHARSET);
        } else {
            cell.attributes
                .insert(src.attributes);
        }
        Some(cell)
    }

    /// Tests the inclusive rectangle between either ordering of the endpoints.
    /// Rectangular branch of `screen_check_selection()`; key mode does not affect it.
    fn rectangle_contains(&self, x: u32, y: u32) -> bool {
        let rows = self
            .start_y
            .min(self.end_y)
            ..=self
                .start_y
                .max(self.end_y);
        let columns = self
            .start_x
            .min(self.end_x)
            ..=self
                .start_x
                .max(self.end_x);
        rows.contains(&y) && columns.contains(&x)
    }

    /// Tests reading-order coverage regardless of which endpoint the cursor occupies.
    /// Stream branch of `screen_check_selection()`; an upward start at column zero
    /// excludes its start row in both key modes.
    fn stream_contains(&self, x: u32, y: u32) -> bool {
        match self
            .start_y
            .cmp(&self.end_y)
        {
            Ordering::Less => {
                (self.start_y..=self.end_y).contains(&y)
                    && !(y == self.start_y && x < self.start_x)
                    && !(y == self.end_y && x > self.last_column(self.end_x))
            }
            Ordering::Greater => {
                // As in tmux, a start at column 0 selects nothing on its row in
                // either key mode, not only where emacs' `sx - 1` would wrap.
                (self.end_y..=self.start_y).contains(&y)
                    && !(y == self.end_y && x < self.end_x)
                    && !(y == self.start_y && (self.start_x == 0 || x > self.last_column(self.start_x)))
            }
            Ordering::Equal => {
                let (first, last) = if self.end_x < self.start_x {
                    (self.end_x, self.last_column(self.start_x))
                } else {
                    (self.start_x, self.last_column(self.end_x))
                };
                y == self.start_y && (first..=last).contains(&x)
            }
        }
    }

    /// The last column covered on the row that ends at `column`: vi selects the
    /// cell there, emacs stops before it, saturating at column zero as in `screen_check_selection()`.
    fn last_column(&self, column: u32) -> u32 {
        match self.mode_keys {
            ModeKeys::Emacs => column.saturating_sub(1),
            ModeKeys::Vi => column,
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::attributes::CellAttributes;
    use soma_kernel::cell::{Cell, CellFlags};
    use soma_kernel::colour::colour::{AnsiColour, Colour};
    use soma_text::utf8::utf8_char::Utf8Char;

    use super::{ModeKeys, Selection};

    const COLUMNS: u32 = 6;
    const ROWS: u32 = 3;

    /// A visible stream selection from `start` to `end`, as (column, row).
    fn stream(start: (u32, u32), end: (u32, u32), mode_keys: ModeKeys) -> Selection {
        Selection::new(false, mode_keys, start, end, 0, Cell::default())
    }

    /// Which cells of a small grid the selection covers, a row per string, `#`
    /// for a selected cell.
    fn drawn(selection: &Selection) -> Vec<String> {
        (0..ROWS)
            .map(|y| {
                (0..COLUMNS)
                    .map(|x| if selection.contains(x, y) { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn stream_selection_ends_on_the_cursor_in_vi_and_before_it_in_emacs() {
        let forward_vi = stream((2, 0), (3, 2), ModeKeys::Vi);
        assert_eq!(drawn(&forward_vi), ["..####", "######", "####.."]);
        let forward_emacs = stream((2, 0), (3, 2), ModeKeys::Emacs);
        assert_eq!(drawn(&forward_emacs), ["..####", "######", "###..."]);

        let backward_vi = stream((3, 2), (2, 0), ModeKeys::Vi);
        assert_eq!(drawn(&backward_vi), ["..####", "######", "####.."]);
        let backward_emacs = stream((3, 2), (2, 0), ModeKeys::Emacs);
        assert_eq!(drawn(&backward_emacs), ["..####", "######", "###..."]);
    }

    #[test]
    fn backward_selection_started_at_column_zero_skips_its_start_row() {
        for mode_keys in [ModeKeys::Vi, ModeKeys::Emacs] {
            let selection = stream((0, 2), (2, 0), mode_keys);
            assert_eq!(drawn(&selection), ["..####", "######", "......"]);
        }
    }

    #[test]
    fn single_row_selection_reads_the_same_in_either_direction() {
        for (start, end) in [((1, 1), (4, 1)), ((4, 1), (1, 1))] {
            let vi = stream(start, end, ModeKeys::Vi);
            assert_eq!(drawn(&vi), ["......", ".####.", "......"]);
            let emacs = stream(start, end, ModeKeys::Emacs);
            assert_eq!(drawn(&emacs), ["......", ".###..", "......"]);
        }
    }

    #[test]
    fn rectangle_selection_covers_both_ends_in_any_order_and_key_mode() {
        for mode_keys in [ModeKeys::Vi, ModeKeys::Emacs] {
            for (start, end) in [((1, 0), (4, 2)), ((4, 2), (1, 0)), ((1, 2), (4, 0))] {
                let selection = Selection {
                    rectangle: true,
                    ..stream(start, end, mode_keys)
                };
                assert_eq!(drawn(&selection), [".####.", ".####.", ".####."]);
            }
        }
    }

    #[test]
    fn columns_left_of_the_clip_are_never_selected() {
        let stream_selection = Selection {
            clip_x: 2,
            ..stream((0, 0), (5, 2), ModeKeys::Vi)
        };
        assert_eq!(drawn(&stream_selection), ["..####", "..####", "..####"]);
        let rectangle_selection = Selection {
            rectangle: true,
            ..stream_selection
        };
        assert_eq!(drawn(&rectangle_selection), ["..####", "..####", "..####"]);
    }

    #[test]
    fn hidden_selection_selects_and_styles_nothing() {
        let selection = Selection {
            hidden: true,
            ..stream((0, 0), (5, 2), ModeKeys::Vi)
        };
        assert_eq!(drawn(&selection), ["......", "......", "......"]);
        assert!(
            selection
                .selected_cell(&Cell::default())
                .is_none()
        );
    }

    #[test]
    fn selected_cell_keeps_the_source_text_and_fills_default_colours() {
        let source = Cell {
            character: Utf8Char::from_byte(b'x'),
            attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
            flags: CellFlags::SELECTED,
            foreground: Colour::Basic(AnsiColour::Red),
            background: Colour::Basic(AnsiColour::Blue),
            ..Cell::default()
        };
        let style = Cell {
            foreground: Colour::Default,
            background: Colour::Basic(AnsiColour::Yellow),
            attributes: CellAttributes::UNDERSCORE,
            ..Cell::default()
        };
        let selection = Selection {
            cell: style,
            ..stream((0, 0), (0, 0), ModeKeys::Vi)
        };

        let drawn = selection
            .selected_cell(&source)
            .expect("visible selection");
        assert_eq!(
            drawn
                .character
                .as_bytes(),
            b"x"
        );
        assert_eq!(drawn.flags, CellFlags::SELECTED);
        assert_eq!(drawn.foreground, Colour::Basic(AnsiColour::Red));
        assert_eq!(drawn.background, Colour::Basic(AnsiColour::Yellow));
        assert_eq!(
            drawn.attributes,
            CellAttributes::UNDERSCORE | CellAttributes::BRIGHT | CellAttributes::CHARSET
        );

        // A `noattr` selection style keeps only the source's character set.
        let plain = Selection {
            cell: Cell {
                attributes: CellAttributes::NO_ATTRIBUTES,
                ..style
            },
            ..selection
        };
        let drawn = plain
            .selected_cell(&source)
            .expect("visible selection");
        assert_eq!(drawn.attributes, CellAttributes::NO_ATTRIBUTES | CellAttributes::CHARSET);
    }
}
