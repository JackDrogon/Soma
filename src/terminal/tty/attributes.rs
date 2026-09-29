use super::clip::tty_check_overlay;
use super::colours::{
    ColourCapabilities, TtyColourWriter, select_background, select_foreground, select_underline,
    tty_map_theme_colour, tty_theme_colours, write_colours,
};
use super::*;

/// Italics, or standout for `screen` terminals, whose `sitm` means standout.
unsafe fn tty_set_italics(tty: *mut Tty) {
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_SITM) {
        let default_terminal = (&*tty)
            .core()
            .state()
            .options(OptionOwner::Global)
            .string(b"default-terminal");
        if default_terminal != b"screen" && !default_terminal.starts_with(b"screen-") {
            tty_putcode(tty, TtyCode::TTYC_SITM);
            return;
        }
    }
    tty_putcode(tty, TtyCode::TTYC_SMSO);
}

/// Whether `bg` or the cell's background must be drawn with spaces because
/// the terminal does not erase with the current background.
pub unsafe fn tty_fake_bce(tty: *const Tty, gc: *const Cell, bg: Colour) -> i32 {
    let term = (*tty).term();
    if term.flag(TtyCode::TTYC_BCE) {
        return 0;
    }
    i32::from(
        !bg.is_default_or_terminal()
            || !(*gc)
                .background
                .is_default_or_terminal(),
    )
}

/// The cell as the client's terminal can show it: without UTF-8, a
/// non-ASCII character becomes its ACS equivalent or one `_` per column.
pub unsafe fn tty_check_codeset(tty: *mut Tty, gc: &Cell) -> Cell {
    if gc
        .character
        .len()
        == 1
        && gc
            .character
            .first_byte()
            < 0x7f
    {
        return *gc;
    }
    if gc
        .flags
        .contains(CellFlags::TAB)
    {
        return *gc;
    }
    let client_is_utf8 = (&*tty)
        .client_flags()
        .intersects(ClientFlags::UTF8);
    if client_is_utf8 {
        return *gc;
    }
    let mut cell = *gc;
    if let Some(acs) = tty_acs_reverse_get(&gc.character) {
        cell.character = Utf8Char::from_byte(acs);
        cell.attributes
            .insert(CellAttributes::CHARSET);
        return cell;
    }
    let underscores = usize::from(
        gc.character
            .width(),
    )
    .min(Utf8Char::CAPACITY);
    cell.character
        .set_bytes(&[b'_'; Utf8Char::CAPACITY][..underscores]);
    cell
}

/// Draws one cell at the terminal's cursor with `style_ctx` (null for the
/// default style), unless an overlay covers it or it would scroll a terminal
/// without automatic margins.
pub unsafe fn tty_cell(tty: *mut Tty, gc: *const Cell, style_ctx: *const TtyStyleContext) {
    let terminal = &*tty;
    let term = terminal.term();
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            .is_some()
        && (*tty).cursor_x == (*tty).last_column()
    {
        return;
    }
    if (*gc)
        .flags
        .contains(CellFlags::PADDING)
    {
        return;
    }
    if !tty_check_overlay(
        tty,
        (*tty)
            .cursor_x
            .unwrap_or(u32::MAX),
        (*tty)
            .cursor_y
            .unwrap_or(u32::MAX),
    ) {
        return;
    }
    let cell = tty_check_codeset(tty, &*gc);
    tty_attributes(tty, &cell, style_ctx);
    let character = &cell.character;
    if character.len() == 1 {
        if is_printable(character.first_byte()) {
            tty_putc(tty, character.first_byte());
        }
        return;
    }
    tty_putn(
        tty,
        character
            .as_ptr()
            .cast(),
        character.len(),
        u32::from(character.width()),
    );
}

/// Switches the terminal to the cell's hyperlink (OSC 8), when it differs
/// and the screen's links are known.
unsafe fn tty_hyperlink(tty: *mut Tty, cell: &Cell, hyperlinks: Option<&Hyperlinks>) {
    if cell.link
        == (*tty)
            .cell
            .link
    {
        return;
    }
    (*tty)
        .cell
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
    let expanded = tty_term_string_ss((*tty).term(), TtyCode::TTYC_HLS, external_id, uri);
    tty_put_bytes(tty, &expanded);
}

/// The colour a default `colour` dims from: the terminal's own foreground or
/// background once it reported them, else black or white by the client's
/// theme. Other colours are returned as they are.
unsafe fn tty_dim_default_colour(tty: *mut Tty, colour: Colour, foreground: bool) -> Colour {
    if !colour.is_default_or_terminal() {
        return colour;
    }
    let reported = if foreground { (*tty).fg } else { (*tty).bg };
    if let Some(reported) = reported {
        return reported;
    }
    let (light, dark) = (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black));
    let theme = (&*tty)
        .client_access()
        .read(|client| client.theme);
    if theme.0 == ClientTheme::THEME_DARK.0 {
        return if foreground { light } else { dark };
    }
    if theme.0 == ClientTheme::THEME_LIGHT.0 {
        return if foreground { dark } else { light };
    }
    colour
}

/// Brings the terminal's attributes and colours in line with the cell drawn
/// with `style_ctx` (null for the default style).
pub unsafe fn tty_attributes(tty: *mut Tty, gc: *const Cell, style_ctx: *const TtyStyleContext) {
    let default_style = TtyStyleContext {
        defaults: &raw const grid_default_cell,
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: ptr::null(),
    };
    let style_ctx = if style_ctx.is_null() {
        &raw const default_style
    } else {
        style_ctx
    };
    let style = &*style_ctx;
    let defaults = &*style.defaults;
    let tc: *mut Cell = &raw mut (*tty).cell;
    let palette = style.palette;
    let mut gc2 = *gc;
    if !(*gc)
        .flags
        .contains(CellFlags::NO_PALETTE)
    {
        if gc2.foreground == Colour::Default {
            gc2.foreground = defaults.foreground;
        }
        if gc2.background == Colour::Default {
            gc2.background = defaults.background;
        }
        if let Some(palette) = palette.as_ref() {
            if let Some(colour) = palette.get(gc2.foreground) {
                gc2.foreground = colour;
            }
            if let Some(colour) = palette.get(gc2.background) {
                gc2.background = colour;
            }
        }
    }
    gc2.foreground = tty_map_theme_colour(tty, gc2.foreground);
    gc2.background = tty_map_theme_colour(tty, gc2.background);
    gc2.underline_colour = tty_map_theme_colour(tty, gc2.underline_colour);
    if style.dim != 0 {
        gc2.foreground = tty_dim_default_colour(tty, gc2.foreground, true);
        gc2.background = tty_dim_default_colour(tty, gc2.background, false);
        gc2.foreground = gc2
            .foreground
            .dimmed(style.dim);
        gc2.background = gc2
            .background
            .dimmed(style.dim);
    }
    let last_cell = &(*tty).last_cell;
    if gc2.attributes == last_cell.attributes
        && gc2.foreground == last_cell.foreground
        && gc2.background == last_cell.background
        && gc2.underline_colour == last_cell.underline_colour
        && gc2.link == last_cell.link
    {
        return;
    }
    // Without setab, reverse video stands in for a background colour.
    let has_setab = (*tty)
        .term()
        .has(TtyCode::TTYC_SETAB);
    if !has_setab {
        if gc2
            .attributes
            .contains(CellAttributes::REVERSE)
        {
            if gc2.foreground != Colour::Basic(AnsiColour::White)
                && !gc2
                    .foreground
                    .is_default_or_terminal()
            {
                gc2.attributes
                    .remove(CellAttributes::REVERSE);
            }
        } else if gc2.background != Colour::Basic(AnsiColour::Black)
            && !gc2
                .background
                .is_default_or_terminal()
        {
            gc2.attributes
                .insert(CellAttributes::REVERSE);
        }
    }
    let capabilities = ColourCapabilities::of((*tty).term());
    let theme_colours = tty_theme_colours(tty);
    select_foreground(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    select_background(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    select_underline(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    // tmux resets for an underline colour of 0 (black) as well as for removed attributes.
    if !(*tc)
        .attributes
        .difference(gc2.attributes)
        .is_empty()
        || (*tc).underline_colour != gc2.underline_colour
            && gc2.underline_colour == Colour::Basic(AnsiColour::Black)
    {
        tty_reset(tty);
    }
    write_colours(&mut TtyColourWriter(&mut *tty), &gc2, &capabilities);
    let added = gc2
        .attributes
        .difference((*tc).attributes);
    (*tc).attributes = gc2.attributes;
    if added.contains(CellAttributes::BRIGHT) {
        tty_putcode(tty, TtyCode::TTYC_BOLD);
    }
    if added.contains(CellAttributes::DIM) {
        tty_putcode(tty, TtyCode::TTYC_DIM);
    }
    if added.contains(CellAttributes::ITALICS) {
        tty_set_italics(tty);
    }
    if added.intersects(CellAttributes::ALL_UNDERSCORES) {
        if added.contains(CellAttributes::UNDERSCORE) {
            tty_putcode(tty, TtyCode::TTYC_SMUL);
        } else if added.contains(CellAttributes::DOUBLE_UNDERSCORE) {
            tty_putcode_i(tty, TtyCode::TTYC_SMULX, 2);
        } else if added.contains(CellAttributes::CURLY_UNDERSCORE) {
            tty_putcode_i(tty, TtyCode::TTYC_SMULX, 3);
        } else if added.contains(CellAttributes::DOTTED_UNDERSCORE) {
            tty_putcode_i(tty, TtyCode::TTYC_SMULX, 4);
        } else if added.contains(CellAttributes::DASHED_UNDERSCORE) {
            tty_putcode_i(tty, TtyCode::TTYC_SMULX, 5);
        }
    }
    if added.contains(CellAttributes::BLINK) {
        tty_putcode(tty, TtyCode::TTYC_BLINK);
    }
    if added.contains(CellAttributes::REVERSE) {
        let term = (*tty).term();
        if term.has(TtyCode::TTYC_REV) {
            tty_putcode(tty, TtyCode::TTYC_REV);
        } else if term.has(TtyCode::TTYC_SMSO) {
            tty_putcode(tty, TtyCode::TTYC_SMSO);
        }
    }
    if added.contains(CellAttributes::HIDDEN) {
        tty_putcode(tty, TtyCode::TTYC_INVIS);
    }
    if added.contains(CellAttributes::STRIKETHROUGH) {
        tty_putcode(tty, TtyCode::TTYC_SMXX);
    }
    if added.contains(CellAttributes::OVERLINE) {
        tty_putcode(tty, TtyCode::TTYC_SMOL);
    }
    if added.contains(CellAttributes::CHARSET) && tty_acs_needed(tty) {
        tty_putcode(tty, TtyCode::TTYC_SMACS);
    }
    tty_hyperlink(
        tty,
        &*gc,
        style
            .hyperlinks
            .as_ref(),
    );
    (*tty).last_cell = gc2;
}

/// Sets the default attributes with background `bg`.
pub unsafe fn tty_default_attributes(tty: *mut Tty, bg: Colour, style_ctx: *const TtyStyleContext) {
    let cell = Cell {
        background: bg,
        ..grid_default_cell
    };
    tty_attributes(tty, &cell, style_ctx);
}
