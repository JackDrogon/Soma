use super::clip::tty_check_overlay;
use super::colours::{
    ColourCapabilities, TtyColourWriter, select_background, select_foreground, select_underline, write_colours,
};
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
        self.current = grid_default_cell;
        self.last = grid_default_cell;
    }
}

/// Italics, or standout for `screen` terminals, whose `sitm` means standout.
fn tty_set_italics(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    let term = tty.term();
    if term.has(TtyCode::TTYC_SITM) && !out.default_terminal_is_screen() {
        tty.put_code(out, TtyCode::TTYC_SITM);
        return;
    }
    tty.put_code(out, TtyCode::TTYC_SMSO);
}

/// Draws one cell at the terminal's cursor, unless an overlay covers it or it would scroll a terminal without
/// automatic margins.
pub(super) fn tty_cell_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    cell: &Cell,
    style: TtyCellStyle<'_>,
) {
    let term = tty.term();
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && tty
            .cursor
            .row()
            .is_some()
        && tty
            .cursor
            .row()
            == tty.last_row()
        && tty
            .cursor_x
            .is_some()
        && tty.cursor_x == tty.last_column()
    {
        return;
    }
    if cell
        .flags
        .contains(CellFlags::PADDING)
    {
        return;
    }
    let column = tty
        .cursor_x
        .unwrap_or(u32::MAX);
    let row = tty
        .cursor
        .row()
        .unwrap_or(u32::MAX);
    if !tty_check_overlay(tty, out, column, row) {
        return;
    }
    let cell = tty.check_codeset_for(cell, out.flags());
    tty_attributes_output(tty, out, &cell, style);
    let character = &cell.character;
    if character.len() == 1 {
        if is_printable(character.first_byte()) {
            tty.put_byte(out, character.first_byte());
        }
        return;
    }
    tty.put_text(out, character.as_bytes(), u32::from(character.width()));
}

/// Switches the terminal to the cell's hyperlink (OSC 8), when it differs
/// and the screen's links are known.
fn tty_hyperlink(tty: &mut Tty, out: &mut TtyOutputContext<'_>, cell: &Cell, hyperlinks: Option<&Hyperlinks>) {
    if cell.link
        == tty
            .attributes
            .current()
            .link
    {
        return;
    }
    tty.attributes
        .current_mut()
        .link = cell.link;
    let Some(hyperlinks) = hyperlinks else {
        return;
    };
    let hyperlink = cell
        .link
        .and_then(|link| hyperlinks.get(link));
    let (external_id, uri) = match hyperlink.as_deref() {
        None => (b"".as_slice(), b"".as_slice()),
        Some(hyperlink) => (hyperlink.external_id(), hyperlink.uri()),
    };
    let expanded = tty_term_string_ss(tty.term(), TtyCode::TTYC_HLS, external_id, uri);
    tty.put_bytes(out, &expanded);
}

pub(super) fn tty_attributes_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    cell: &Cell,
    style: TtyCellStyle<'_>,
) {
    let defaults = style.defaults;
    let palette = style.palette;
    let mut drawn = *cell;
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
    {
        if drawn.foreground == Colour::Default {
            drawn.foreground = defaults.foreground;
        }
        if drawn.background == Colour::Default {
            drawn.background = defaults.background;
        }
        if let Some(palette) = palette {
            if let Some(colour) = palette.get(drawn.foreground) {
                drawn.foreground = colour;
            }
            if let Some(colour) = palette.get(drawn.background) {
                drawn.background = colour;
            }
        }
    }
    drawn.foreground = out.map_theme_colour(drawn.foreground);
    drawn.background = out.map_theme_colour(drawn.background);
    drawn.underline_colour = out.map_theme_colour(drawn.underline_colour);
    if style.dim != 0 {
        drawn.foreground = tty.dim_default_colour_for(drawn.foreground, true, out.theme());
        drawn.background = tty.dim_default_colour_for(drawn.background, false, out.theme());
        drawn.foreground = drawn
            .foreground
            .dimmed(style.dim);
        drawn.background = drawn
            .background
            .dimmed(style.dim);
    }
    let last_cell = tty
        .attributes
        .last();
    if drawn.attributes == last_cell.attributes
        && drawn.foreground == last_cell.foreground
        && drawn.background == last_cell.background
        && drawn.underline_colour == last_cell.underline_colour
        && drawn.link == last_cell.link
    {
        return;
    }
    // Without setab, reverse video stands in for a background colour.
    let has_setab = tty
        .term()
        .has(TtyCode::TTYC_SETAB);
    if !has_setab {
        if drawn
            .attributes
            .contains(CellAttributes::REVERSE)
        {
            if drawn.foreground != Colour::Basic(AnsiColour::White)
                && !drawn
                    .foreground
                    .is_default_or_terminal()
            {
                drawn
                    .attributes
                    .remove(CellAttributes::REVERSE);
            }
        } else if drawn.background != Colour::Basic(AnsiColour::Black)
            && !drawn
                .background
                .is_default_or_terminal()
        {
            drawn
                .attributes
                .insert(CellAttributes::REVERSE);
        }
    }
    let capabilities = ColourCapabilities::of(tty.term());
    let theme_colours = Some(out.theme_colours());
    select_foreground(&mut drawn, palette, theme_colours, &capabilities);
    select_background(&mut drawn, palette, theme_colours, &capabilities);
    select_underline(&mut drawn, palette, theme_colours, &capabilities);
    // tmux resets for an underline colour of 0 (black) as well as for removed attributes.
    let current = tty
        .attributes
        .current();
    if !current
        .attributes
        .difference(drawn.attributes)
        .is_empty()
        || current.underline_colour != drawn.underline_colour
            && drawn.underline_colour == Colour::Basic(AnsiColour::Black)
    {
        cursor::tty_reset_output(tty, out);
    }
    write_colours(&mut TtyColourWriter::new(tty, out), &drawn, &capabilities);
    let added = drawn
        .attributes
        .difference(
            tty.attributes
                .current()
                .attributes,
        );
    tty.attributes
        .current_mut()
        .attributes = drawn.attributes;
    if added.contains(CellAttributes::BRIGHT) {
        tty.put_code(out, TtyCode::TTYC_BOLD);
    }
    if added.contains(CellAttributes::DIM) {
        tty.put_code(out, TtyCode::TTYC_DIM);
    }
    if added.contains(CellAttributes::ITALICS) {
        tty_set_italics(tty, out);
    }
    if added.intersects(CellAttributes::ALL_UNDERSCORES) {
        if added.contains(CellAttributes::UNDERSCORE) {
            tty.put_code(out, TtyCode::TTYC_SMUL);
        } else if added.contains(CellAttributes::DOUBLE_UNDERSCORE) {
            tty.put_code_i(out, TtyCode::TTYC_SMULX, 2);
        } else if added.contains(CellAttributes::CURLY_UNDERSCORE) {
            tty.put_code_i(out, TtyCode::TTYC_SMULX, 3);
        } else if added.contains(CellAttributes::DOTTED_UNDERSCORE) {
            tty.put_code_i(out, TtyCode::TTYC_SMULX, 4);
        } else if added.contains(CellAttributes::DASHED_UNDERSCORE) {
            tty.put_code_i(out, TtyCode::TTYC_SMULX, 5);
        }
    }
    if added.contains(CellAttributes::BLINK) {
        tty.put_code(out, TtyCode::TTYC_BLINK);
    }
    if added.contains(CellAttributes::REVERSE) {
        if tty
            .term()
            .has(TtyCode::TTYC_REV)
        {
            tty.put_code(out, TtyCode::TTYC_REV);
        } else if tty
            .term()
            .has(TtyCode::TTYC_SMSO)
        {
            tty.put_code(out, TtyCode::TTYC_SMSO);
        }
    }
    if added.contains(CellAttributes::HIDDEN) {
        tty.put_code(out, TtyCode::TTYC_INVIS);
    }
    if added.contains(CellAttributes::STRIKETHROUGH) {
        tty.put_code(out, TtyCode::TTYC_SMXX);
    }
    if added.contains(CellAttributes::OVERLINE) {
        tty.put_code(out, TtyCode::TTYC_SMOL);
    }
    if added.contains(CellAttributes::CHARSET) && crate::terminal::tty_acs::tty_acs_needed_for(tty, out.flags())
    {
        tty.put_code(out, TtyCode::TTYC_SMACS);
    }
    tty_hyperlink(tty, out, cell, style.hyperlinks);
    tty.attributes
        .remember(drawn);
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
            tty.term = Some(TermCaps::unregistered_for_test());
            let explicit_cell = Cell {
                background: Colour::Palette(42),
                ..grid_default_cell
            };
            // When / Then
            assert!(!tty.fake_bce(&grid_default_cell, Colour::Default), "default backgrounds may be erased");
            assert!(
                tty.fake_bce(&explicit_cell, Colour::Default),
                "the cell's explicit background needs spaces"
            );
            assert!(
                tty.fake_bce(&grid_default_cell, Colour::Palette(42)),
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
