use super::*;

/// The attributes already emitted, and the last requested cell used to skip repeated work.
pub(super) struct TtyAttributes {
    current: Cell,
    last: Cell,
}

impl TtyAttributes {
    pub(super) fn new() -> Self {
        // Construction precedes invalidation: these are not default drawing cells yet.
        Self {
            current: Cell::ZEROED,
            last: Cell::ZEROED,
        }
    }

    pub(super) fn current(&self) -> &Cell {
        &self.current
    }

    pub(super) fn current_mut(&mut self) -> &mut Cell {
        &mut self.current
    }

    pub(super) fn last(&self) -> &Cell {
        &self.last
    }

    pub(super) fn remember(&mut self, cell: Cell) {
        self.last = cell;
    }

    pub(super) fn invalidate(&mut self) {
        self.current = GRID_DEFAULT_CELL;
        self.last = GRID_DEFAULT_CELL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod background_erase {
        use super::*;
        use crate::terminal::tty_term::TermCaps;

        /// Given a terminal without BCE, when erasing, then only explicit backgrounds need drawn spaces.
        #[test]
        fn explicit_backgrounds_need_spaces_without_bce() {
            // Given
            let mut tty = Tty::new();
            tty.term = Some(Box::new(TermCaps::new(None, b"test", None)));
            let explicit_cell = Cell {
                background: Colour::Palette(42),
                ..GRID_DEFAULT_CELL
            };
            // When / Then
            assert!(!tty.fake_bce(&GRID_DEFAULT_CELL, Colour::Default), "default backgrounds may be erased");
            assert!(
                tty.fake_bce(&explicit_cell, Colour::Default),
                "the cell's explicit background needs spaces"
            );
            assert!(
                tty.fake_bce(&GRID_DEFAULT_CELL, Colour::Palette(42)),
                "the requested explicit background needs spaces"
            );
        }
    }

    mod dimming {
        use super::*;

        /// Given reported terminal colours, when defaults are dimmed, then the report is the source colour.
        #[test]
        fn reported_colours_take_precedence_for_defaults() {
            // Given
            let mut tty = Tty::new();
            tty.fg = Some(Colour::Rgb(1, 2, 3));
            tty.bg = Some(Colour::Rgb(4, 5, 6));
            // When / Then
            assert_eq!(
                tty.dim_default_colour_for(Colour::Default, true, ClientTheme::THEME_UNKNOWN),
                Colour::Rgb(1, 2, 3),
                "foreground report"
            );
            assert_eq!(
                tty.dim_default_colour_for(Colour::Terminal, false, ClientTheme::THEME_UNKNOWN),
                Colour::Rgb(4, 5, 6),
                "background report"
            );
            assert_eq!(
                tty.dim_default_colour_for(Colour::Palette(42), true, ClientTheme::THEME_UNKNOWN),
                Colour::Palette(42),
                "explicit colours stay unchanged"
            );
        }
    }
}
