use super::colours::tty_map_theme_colour;
use super::*;

pub(super) unsafe fn tty_force_cursor_colour(tty: *mut Tty, colour: Colour) {
    // Unset and the default colours have no RGB value, so they reset the
    // cursor colour.
    let rgb = tty_map_theme_colour(tty, colour).to_rgb();
    let colour = rgb.map_or(Colour::Unset, |(r, g, b)| Colour::Rgb(r, g, b));
    if colour == (*tty).cursor_colour {
        return;
    }
    if let Some((r, g, b)) = rgb {
        let spec = CString::new(format!("rgb:{r:02x}/{g:02x}/{b:02x}")).expect("a colour spec has no NUL");
        tty_putcode_s(tty, TtyCode::TTYC_CS, spec.as_ptr());
    } else {
        tty_putcode(tty, TtyCode::TTYC_CR);
    }
    (*tty).cursor_colour = colour;
}

#[derive(Clone, Copy)]
pub(crate) struct TtyScreenMode {
    pub(crate) cursor_style: CursorStyle,
    pub(crate) default_cursor_style: CursorStyle,
    pub(crate) cursor_colour: Colour,
    pub(crate) default_cursor_colour: Colour,
    pub(crate) default_mode: ScreenMode,
}

impl From<&Screen> for TtyScreenMode {
    fn from(screen: &Screen) -> Self {
        Self {
            cursor_style: screen.cursor_style,
            default_cursor_style: screen.default_cursor_style,
            cursor_colour: screen.cursor_colour,
            default_cursor_colour: screen.default_cursor_colour,
            default_mode: screen.default_mode,
        }
    }
}

/// Brings the terminal's cursor colour, visibility, style and blinking in
/// line with `mode` and an optional screen mode snapshot.
/// Returns `mode` with blinking as it now is.
unsafe fn tty_update_cursor(tty: *mut Tty, mode: ScreenMode, screen: Option<TtyScreenMode>) -> ScreenMode {
    let mut cursor_mode = mode;
    if let Some(screen) = screen {
        let colour = if screen.cursor_colour == Colour::Unset {
            screen.default_cursor_colour
        } else {
            screen.cursor_colour
        };
        tty_force_cursor_colour(tty, colour);
    }
    if !cursor_mode.contains(ScreenMode::CURSOR) {
        if (*tty)
            .mode
            .contains(ScreenMode::CURSOR)
        {
            tty_putcode(tty, TtyCode::TTYC_CIVIS);
        }
        return cursor_mode;
    }

    // A screen with the default style uses its default style and, unless
    // blinking was set explicitly, its default blinking.
    let style = match screen {
        None => (*tty).cursor_style,
        Some(screen) if screen.cursor_style != CursorStyle::Default => screen.cursor_style,
        Some(screen) => {
            if !cursor_mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
                cursor_mode.set(
                    ScreenMode::CURSOR_BLINKING,
                    screen
                        .default_mode
                        .contains(ScreenMode::CURSOR_BLINKING),
                );
            }
            screen.default_cursor_style
        }
    };
    let changed = cursor_mode ^ (*tty).mode;
    if !changed.intersects(ScreenMode::CURSOR_MODES) && style == (*tty).cursor_style {
        return cursor_mode;
    }

    tty_putcode(tty, TtyCode::TTYC_CNORM);
    let blinking = cursor_mode.contains(ScreenMode::CURSOR_BLINKING);
    let term = (*tty).term();
    // DECSCUSR shapes: each style is blinking N or steady N + 1.
    let shape = match style {
        CursorStyle::Default => {
            if (*tty).cursor_style != CursorStyle::Default {
                if term.has(TtyCode::TTYC_SE) {
                    tty_putcode(tty, TtyCode::TTYC_SE);
                } else {
                    tty_putcode_i(tty, TtyCode::TTYC_SS, 0);
                }
            }
            if cursor_mode.intersects(ScreenMode::CURSOR_BLINKING | ScreenMode::CURSOR_VERY_VISIBLE) {
                tty_putcode(tty, TtyCode::TTYC_CVVIS);
            }
            None
        }
        CursorStyle::Block => Some(1),
        CursorStyle::Underline => Some(3),
        CursorStyle::Bar => Some(5),
    };
    if let Some(blinking_shape) = shape {
        if term.has(TtyCode::TTYC_SS) {
            let shape = if blinking { blinking_shape } else { blinking_shape + 1 };
            tty_putcode_i(tty, TtyCode::TTYC_SS, shape);
        } else if blinking {
            tty_putcode(tty, TtyCode::TTYC_CVVIS);
        }
    }
    (*tty).cursor_style = style;
    cursor_mode
}

/// Puts the terminal in `mode` for screen `s`: the cursor, then the mouse
/// reporting modes that changed.
pub unsafe fn tty_update_mode(tty: *mut Tty, mode: ScreenMode, s: *mut Screen) {
    let screen = s
        .as_ref()
        .map(TtyScreenMode::from);
    tty_update_mode_with_screen(tty, mode, screen);
}

pub(crate) unsafe fn tty_update_mode_with_screen(
    tty: *mut Tty,
    mut mode: ScreenMode,
    screen: Option<TtyScreenMode>,
) {
    if (*tty)
        .flags
        .contains(TtyFlags::NO_CURSOR)
    {
        mode.remove(ScreenMode::CURSOR);
    }
    let blinking = tty_update_cursor(tty, mode, screen).contains(ScreenMode::CURSOR_BLINKING);
    mode.set(ScreenMode::CURSOR_BLINKING, blinking);
    let changed = mode ^ (*tty).mode;
    if !changed.is_empty() {
        let client_name = (&*tty).client_name();
        crate::log_debug!("{}: current mode {}", LogBytes(&client_name), (*tty).mode);
        crate::log_debug!("{}: setting mode {mode}", LogBytes(&client_name));
    }
    let term = (*tty).term();
    if changed.intersects(ScreenMode::ALL_MOUSE_MODES) && term.has(TtyCode::TTYC_KMOUS) {
        tty_put_bytes(tty, b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l");
        if mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
            tty_put_bytes(tty, b"\x1B[?1006h");
        }
        if mode.contains(ScreenMode::MOUSE_ALL) {
            tty_put_bytes(tty, b"\x1B[?1000h\x1B[?1002h\x1B[?1003h");
        } else if mode.contains(ScreenMode::MOUSE_BUTTON) {
            tty_put_bytes(tty, b"\x1B[?1000h\x1B[?1002h");
        } else if mode.contains(ScreenMode::MOUSE_STANDARD) {
            tty_put_bytes(tty, b"\x1B[?1000h");
        }
    }
    (*tty).mode = mode;
}

/// Returns the terminal to the default cell, with SGR 0 if anything was set.
pub unsafe fn tty_reset(tty: *mut Tty) {
    let cell = &raw mut (*tty).cell;
    if *cell != grid_default_cell {
        if (*cell)
            .link
            .is_some()
        {
            tty_putcode_ss(tty, TtyCode::TTYC_HLS, c"".as_ptr(), c"".as_ptr());
        }
        if (*cell)
            .attributes
            .contains(CellAttributes::CHARSET)
            && tty_acs_needed(tty)
        {
            tty_putcode(tty, TtyCode::TTYC_RMACS);
        }
        tty_putcode(tty, TtyCode::TTYC_SGR0);
        *cell = grid_default_cell;
    }
    (*tty).last_cell = grid_default_cell;
}

/// Forgets what is known about the terminal's cell, cursor, region and modes;
/// a started terminal is reset to known ones.
pub unsafe fn tty_invalidate(tty: *mut Tty) {
    (*tty).cell = grid_default_cell;
    (*tty).last_cell = grid_default_cell;
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
    (*tty).scroll_upper = u32::MAX;
    (*tty).scroll_left = u32::MAX;
    (*tty).scroll_lower = u32::MAX;
    (*tty).scroll_right = u32::MAX;
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        (*tty).mode = ScreenMode::CURSOR;
        return;
    }
    let terminal = &*tty;
    let term = terminal.term();
    if term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        tty_putcode(tty, TtyCode::TTYC_ENMG);
    }
    tty_putcode(tty, TtyCode::TTYC_SGR0);
    (*tty).mode = ScreenMode::ALL_MODES;
    tty_update_mode(tty, ScreenMode::CURSOR, ptr::null_mut());
    tty_cursor(tty, 0, 0);
    tty_region_off(tty);
    tty_margin_off(tty);
}

/// Sets the scroll region to the whole terminal.
pub unsafe fn tty_region_off(tty: *mut Tty) {
    if let Some(last_row) = (*tty).last_row() {
        tty_region(tty, 0, last_row);
    }
}

/// Sets the scroll region to rows `upper` to `lower` of the target region.
pub(super) unsafe fn tty_region_pane(tty: *mut Tty, ctx: *const TtyCommandContext, upper: u32, lower: u32) {
    if let (Some(upper), Some(lower)) = ((*ctx).terminal_y(upper), (*ctx).terminal_y(lower)) {
        tty_region(tty, upper, lower);
    }
}

/// Sets the scroll region to rows `upper` to `lower`; the cursor is unknown
/// afterwards.
pub(super) unsafe fn tty_region(tty: *mut Tty, upper: u32, lower: u32) {
    if (*tty).scroll_lower == lower && (*tty).scroll_upper == upper {
        return;
    }
    let term = (*tty).term();
    if !term.has(TtyCode::TTYC_CSR) {
        return;
    }
    (*tty).scroll_upper = upper;
    (*tty).scroll_lower = lower;
    // Some terminals wrap a cursor past the last column when the region is
    // set, so move it back first.
    if (*tty)
        .cursor_x
        .is_none_or(|x| x >= (*tty).width)
    {
        let y = (*tty)
            .cursor_y
            .unwrap_or(0);
        tty_cursor(tty, 0, y);
    }
    tty_putcode_ii(tty, TtyCode::TTYC_CSR, upper as i32, lower as i32);
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

/// Sets the margins to the whole terminal.
pub unsafe fn tty_margin_off(tty: *mut Tty) {
    if let Some(last_column) = (*tty).last_column() {
        tty_margin(tty, 0, last_column);
    }
}

/// Sets the margins to the target region's columns that the terminal shows.
pub(super) unsafe fn tty_margin_pane(tty: *mut Tty, ctx: *const TtyCommandContext) {
    let (left, right) = pane_margin_bounds(&*ctx);
    tty_margin(tty, left, right);
}

/// The margins of a pane after clipping its signed offset to the visible window.
pub(super) fn pane_margin_bounds(ctx: &TtyCommandContext) -> (u32, u32) {
    let offset = ctx.offset_x - ctx.visible_x as i32;
    let left = offset;
    let right = offset + ctx.width as i32 - 1;
    let widest = ctx.visible_width as i32;
    let clamp = |column: i32| {
        column
            .max(0)
            .min(widest) as u32
    };
    (clamp(left), clamp(right))
}

/// Sets the left and right margins when the terminal has them; the cursor is
/// unknown afterwards.
pub(super) unsafe fn tty_margin(tty: *mut Tty, left: u32, right: u32) {
    let terminal = &*tty;
    let term = terminal.term();
    if !term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        return;
    }
    if (*tty).scroll_left == left && (*tty).scroll_right == right {
        return;
    }
    tty_putcode_ii(tty, TtyCode::TTYC_CSR, (*tty).scroll_upper as i32, (*tty).scroll_lower as i32);
    (*tty).scroll_left = left;
    (*tty).scroll_right = right;
    if left == 0 && Some(right) == (*tty).last_column() {
        tty_putcode(tty, TtyCode::TTYC_CLMG);
    } else {
        tty_putcode_ii(tty, TtyCode::TTYC_CMG, left as i32, right as i32);
    }
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

/// Whether writing at `cx`,`cy` of the target will land where the terminal
/// already is: the text continues a wrapped line and the terminal's cursor
/// sits past the end of the line above, so it wraps there by itself.
pub(super) unsafe fn tty_will_wrap(tty: *mut Tty, ctx: *const TtyCommandContext, cx: u32, cy: u32) -> bool {
    let terminal = &*tty;
    let term = terminal.term();
    (*ctx)
        .flags
        .contains(TtyContextFlags::WRAPPED)
        && (&*tty).full_width(&*ctx)
        && !term.flags.contains(TermFlags::NO_AM)
        && (*ctx).offset_x + cx as i32 == 0
        && i64::from((*ctx).offset_y + cy as i32)
            == i64::from((*tty)
                .cursor_y
                .map_or(0, |row| row + 1))
        // C also treats its unknown-column sentinel as past the right edge.
        && (*tty)
            .cursor_x
            .is_none_or(|x| x >= (*tty).width)
        && (*tty).cursor_y != Some((*tty).scroll_lower)
}

/// Moves to `cx`,`cy` of the target, unless the terminal will wrap there.
pub(super) unsafe fn tty_cursor_pane_unless_wrap(
    tty: *mut Tty,
    ctx: *const TtyCommandContext,
    cx: u32,
    cy: u32,
) {
    if !tty_will_wrap(tty, ctx, cx, cy) {
        tty_cursor_pane(tty, ctx, cx, cy);
        return;
    }
    crate::log_debug!("tty_cursor_pane_unless_wrap: will wrap at {:?},{:?}", (*tty).cursor_x, (*tty).cursor_y);
}

/// Moves to `cx`,`cy` of the target region.
pub(super) unsafe fn tty_cursor_pane(tty: *mut Tty, ctx: *const TtyCommandContext, cx: u32, cy: u32) {
    if let (Some(x), Some(y)) = ((*ctx).terminal_x(cx), (*ctx).terminal_y(cy)) {
        tty_cursor(tty, x, y);
    }
}

/// Moves the terminal's cursor to `cx`,`cy` with the shortest sequence the
/// terminal has; a column past the last one is pulled back to it.
pub unsafe fn tty_cursor(tty: *mut Tty, mut cx: u32, cy: u32) {
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return;
    }
    let (this_x, this_y) = ((*tty).cursor_x, (*tty).cursor_y);
    // Already in the automatic margin space and wanted there: do not move.
    if Some(cx) == this_x && Some(cy) == this_y && cx == (*tty).width {
        return;
    }
    let Some(last_column) = (*tty).last_column() else {
        return;
    };
    if cx > last_column {
        crate::log_debug!("tty_cursor: x too big {cx} > {last_column}");
        cx = last_column;
    }
    if Some(cx) == this_x && Some(cy) == this_y {
        return;
    }
    // Relative moves need a known column inside the line; otherwise move absolutely.
    // The row may still be unknown: C keeps it as UINT_MAX and compares it anyway, so
    // `tty_putn` from an unknown cursor (column known, row not) can still take a
    // relative path whose "next row" is row 0. Keep that quirk.
    let relative_row = this_y.unwrap_or(UNKNOWN_ROW);
    if !matches!(this_x, Some(x) if x <= last_column && tty_cursor_relative(tty, x, relative_row, cx, cy)) {
        tty_putcode_ii(tty, TtyCode::TTYC_CUP, cy as i32, cx as i32);
    }
    (*tty).cursor_x = Some(cx);
    (*tty).cursor_y = Some(cy);
}

/// How C stores an outer-terminal row it does not know. Only `tty_cursor`'s
/// relative-move choice still sees it, because C compares that value as a row.
const UNKNOWN_ROW: u32 = u32::MAX;

/// Moves the cursor from `this_x`,`this_y` (inside the line) to `cx`,`cy` with
/// a short relative sequence; false when there is none and an absolute move
/// is needed. `this_y` is [`UNKNOWN_ROW`] when the row is not known.
unsafe fn tty_cursor_relative(tty: *mut Tty, this_x: u32, this_y: u32, cx: u32, cy: u32) -> bool {
    let term = (*tty).term();
    let has = |code| term.has(code);
    let margins = term
        .flags
        .contains(TermFlags::DECSLRM);
    // Carriage return goes to column 0 unless a left margin is set.
    let return_reaches_edge = !margins || (*tty).scroll_left == 0;
    // An unknown row (UINT_MAX) advances to row 0, as in C.
    let next_row = this_y.wrapping_add(1);

    if cx == 0 && cy == 0 && has(TtyCode::TTYC_HOME) {
        tty_putcode(tty, TtyCode::TTYC_HOME);
        return true;
    }
    if cx == 0 && cy == next_row && this_y != (*tty).scroll_lower && return_reaches_edge {
        tty_putc(tty, b'\r');
        tty_putc(tty, b'\n');
        return true;
    }

    if cy == this_y {
        // Step 1: the column alone moves.
        if cx == 0 && return_reaches_edge {
            tty_putc(tty, b'\r');
            return true;
        }
        if this_x > 0 && cx == this_x - 1 && has(TtyCode::TTYC_CUB1) {
            tty_putcode(tty, TtyCode::TTYC_CUB1);
            return true;
        }
        if cx == this_x + 1 && has(TtyCode::TTYC_CUF1) {
            tty_putcode(tty, TtyCode::TTYC_CUF1);
            return true;
        }
        // C narrows the signed difference before choosing a terminfo capability.
        let left = this_x.wrapping_sub(cx) as i32;
        // HPA when the move is longer than the column itself, else CUB/CUF.
        if left.unsigned_abs() > cx && has(TtyCode::TTYC_HPA) {
            tty_putcode_i(tty, TtyCode::TTYC_HPA, cx as i32);
            return true;
        }
        if left > 0 && has(TtyCode::TTYC_CUB) && !margins {
            if left == 2 && has(TtyCode::TTYC_CUB1) {
                tty_putcode(tty, TtyCode::TTYC_CUB1);
                tty_putcode(tty, TtyCode::TTYC_CUB1);
            } else {
                tty_putcode_i(tty, TtyCode::TTYC_CUB, left);
            }
            return true;
        }
        if left < 0 && has(TtyCode::TTYC_CUF) && !margins {
            // A terminal reply may put the column at the signed boundary.
            tty_putcode_i(tty, TtyCode::TTYC_CUF, left.wrapping_neg());
            return true;
        }
    } else if cx == this_x {
        // Step 2: the row alone moves.
        if this_y != (*tty).scroll_upper && this_y > 0 && cy == this_y - 1 && has(TtyCode::TTYC_CUU1) {
            tty_putcode(tty, TtyCode::TTYC_CUU1);
            return true;
        }
        if this_y != (*tty).scroll_lower && cy == next_row && has(TtyCode::TTYC_CUD1) {
            tty_putcode(tty, TtyCode::TTYC_CUD1);
            return true;
        }
        // C narrows the signed distance; the target comparison is unsigned in C.
        let up = this_y.wrapping_sub(cy) as i32;
        let target = i64::from(cy) - i64::from(up);
        // VPA when the move is longer than the row itself or would cross the
        // scroll region, else CUU/CUD.
        if up.unsigned_abs() > cy
            || up < 0 && target > i64::from((*tty).scroll_lower)
            || up > 0 && target >= 0 && target < i64::from((*tty).scroll_upper)
        {
            if has(TtyCode::TTYC_VPA) {
                tty_putcode_i(tty, TtyCode::TTYC_VPA, cy as i32);
                return true;
            }
        } else if up > 0 && has(TtyCode::TTYC_CUU) {
            tty_putcode_i(tty, TtyCode::TTYC_CUU, up);
            return true;
        } else if up < 0 && has(TtyCode::TTYC_CUD) {
            // A terminal reply may put the row at the signed boundary.
            tty_putcode_i(tty, TtyCode::TTYC_CUD, up.wrapping_neg());
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::tty::tests::Fixture;

    #[test]
    fn unknown_cursor_uses_absolute_position_and_zero_width_has_no_last_column() {
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::OptionDef;

        let _guard = global_options_guard();
        unsafe {
            let mut fixture = Fixture::new();
            {
                let mut global_options = fixture
                    .handle()
                    .state()
                    .global_options()
                    .borrow_mut();
                for name in [c"terminal-overrides", c"terminal-features"] {
                    let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                    global_options.set_default(definition);
                }
            }
            let tty = fixture.tty_ptr();
            let caps =
                [bstr::BString::from(b"clear=\x1B[H\x1B[2J"), bstr::BString::from(b"cup=\x1B[%i%p1%d;%p2%dH")];
            (*tty).term = Some(
                tty_term_create(fixture.core(), tty, b"test", &caps).expect("test terminal has clear and cup"),
            );
            (*tty).cursor_x = None;
            (*tty).cursor_y = None;
            tty_cursor(tty, 3, 4);
            let output = (&*(*tty).native)
                .output_backlog
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\x1B[5;4H");
            assert_eq!(((*tty).cursor_x, (*tty).cursor_y), (Some(3), Some(4)));

            (&mut *(*tty).native)
                .output_backlog
                .clear();
            (*tty).cursor_x = Some(3);
            (*tty).cursor_y = None;
            (*tty).scroll_lower = 23;
            tty_cursor(tty, 0, 0);
            let output = (&*(*tty).native)
                .output_backlog
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\r\n");
            assert_eq!(((*tty).cursor_x, (*tty).cursor_y), (Some(0), Some(0)));

            (*tty).width = 0;
            assert_eq!((*tty).last_column(), None);
            assert_eq!((*tty).last_row(), Some(23));
            (&mut *(*tty).native)
                .output_backlog
                .clear();
            tty_cursor(tty, 0, 0);
            assert!(
                (&*(*tty).native)
                    .output_backlog
                    .is_empty()
            );
            drop(
                (*tty)
                    .term
                    .take(),
            );
        }
    }
}
