use super::*;
use crate::geometry::Point;

/// Inclusive terminal scroll-region and horizontal-margin bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TtyRegion {
    pub(super) upper: u32,
    pub(super) lower: u32,
    pub(super) left: u32,
    pub(super) right: u32,
}

/// Cursor appearance and region state last sent to the outer terminal.
pub(super) struct TtyCursor {
    row: Option<u32>,
    style: CursorStyle,
    colour: Colour,
    region: TtyRegion,
}

impl TtyCursor {
    pub(super) fn new() -> Self {
        Self {
            row: None,
            style: CursorStyle::Default,
            colour: Colour::Unset,
            region: TtyRegion::default(),
        }
    }

    pub(super) fn row(&self) -> Option<u32> {
        self.row
    }

    pub(super) fn set_row(&mut self, row: Option<u32>) {
        self.row = row;
    }

    pub(super) fn style(&self) -> CursorStyle {
        self.style
    }

    pub(super) fn colour(&self) -> Colour {
        self.colour
    }

    pub(super) fn set_style(&mut self, style: CursorStyle) {
        self.style = style;
    }

    pub(super) fn set_colour(&mut self, colour: Colour) {
        self.colour = colour;
    }

    pub(super) fn region(&self) -> TtyRegion {
        self.region
    }

    pub(super) fn set_region(&mut self, upper: u32, lower: u32) {
        self.region
            .upper = upper;
        self.region
            .lower = lower;
    }

    pub(super) fn set_margins(&mut self, left: u32, right: u32) {
        self.region
            .left = left;
        self.region
            .right = right;
    }

    pub(super) fn invalidate_region(&mut self) {
        self.region = TtyRegion {
            upper: u32::MAX,
            lower: u32::MAX,
            left: u32::MAX,
            right: u32::MAX,
        };
    }
}

pub(super) fn tty_force_cursor_colour_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>, colour: Colour) {
    // Unset and the default colours have no RGB value, so they reset the
    // cursor colour.
    let rgb = out
        .map_theme_colour(colour)
        .to_rgb();
    let colour = rgb.map_or(Colour::Unset, |(r, g, b)| Colour::Rgb(r, g, b));
    if colour
        == tty
            .cursor
            .colour()
    {
        return;
    }
    if let Some((r, g, b)) = rgb {
        let spec = format!("rgb:{r:02x}/{g:02x}/{b:02x}");
        tty.put_code_s(out, TtyCode::TTYC_CS, spec.as_bytes());
    } else {
        tty.put_code(out, TtyCode::TTYC_CR);
    }
    tty.cursor
        .set_colour(colour);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
fn tty_update_cursor(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    mode: ScreenMode,
    screen: Option<TtyScreenMode>,
) -> ScreenMode {
    let mut cursor_mode = mode;
    if let Some(screen) = screen {
        let colour = if screen.cursor_colour == Colour::Unset {
            screen.default_cursor_colour
        } else {
            screen.cursor_colour
        };
        tty_force_cursor_colour_output(tty, out, colour);
    }
    if !cursor_mode.contains(ScreenMode::CURSOR) {
        if tty
            .mode
            .contains(ScreenMode::CURSOR)
        {
            tty.put_code(out, TtyCode::TTYC_CIVIS);
        }
        return cursor_mode;
    }

    // A screen with the default style uses its default style and, unless
    // blinking was set explicitly, its default blinking.
    let style = match screen {
        None => tty
            .cursor
            .style(),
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
    let changed = cursor_mode ^ tty.mode;
    if !changed.intersects(ScreenMode::CURSOR_MODES)
        && style
            == tty
                .cursor
                .style()
    {
        return cursor_mode;
    }

    tty.put_code(out, TtyCode::TTYC_CNORM);
    let blinking = cursor_mode.contains(ScreenMode::CURSOR_BLINKING);
    let has_reset_style = tty
        .term()
        .has(TtyCode::TTYC_SE);
    let has_set_style = tty
        .term()
        .has(TtyCode::TTYC_SS);
    // DECSCUSR shapes: each style is blinking N or steady N + 1.
    let shape = match style {
        CursorStyle::Default => {
            if tty
                .cursor
                .style()
                != CursorStyle::Default
            {
                if has_reset_style {
                    tty.put_code(out, TtyCode::TTYC_SE);
                } else {
                    tty.put_code_i(out, TtyCode::TTYC_SS, 0);
                }
            }
            if cursor_mode.intersects(ScreenMode::CURSOR_BLINKING | ScreenMode::CURSOR_VERY_VISIBLE) {
                tty.put_code(out, TtyCode::TTYC_CVVIS);
            }
            None
        }
        CursorStyle::Block => Some(1),
        CursorStyle::Underline => Some(3),
        CursorStyle::Bar => Some(5),
    };
    if let Some(blinking_shape) = shape {
        if has_set_style {
            let shape = if blinking { blinking_shape } else { blinking_shape + 1 };
            tty.put_code_i(out, TtyCode::TTYC_SS, shape);
        } else if blinking {
            tty.put_code(out, TtyCode::TTYC_CVVIS);
        }
    }
    tty.cursor
        .set_style(style);
    cursor_mode
}

pub(super) fn tty_update_mode_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    mut mode: ScreenMode,
    screen: Option<TtyScreenMode>,
) {
    if tty
        .flags
        .contains(TtyFlags::NO_CURSOR)
    {
        mode.remove(ScreenMode::CURSOR);
    }
    let blinking = tty_update_cursor(tty, out, mode, screen).contains(ScreenMode::CURSOR_BLINKING);
    mode.set(ScreenMode::CURSOR_BLINKING, blinking);
    let changed = mode ^ tty.mode;
    if !changed.is_empty() {
        crate::log_debug!("{}: current mode {}", LogBytes(out.name()), tty.mode);
        crate::log_debug!("{}: setting mode {mode}", LogBytes(out.name()));
    }
    if changed.intersects(ScreenMode::ALL_MOUSE_MODES)
        && tty
            .term()
            .has(TtyCode::TTYC_KMOUS)
    {
        tty.put_bytes(out, b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l");
        if mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
            tty.put_bytes(out, b"\x1B[?1006h");
        }
        if mode.contains(ScreenMode::MOUSE_ALL) {
            tty.put_bytes(out, b"\x1B[?1000h\x1B[?1002h\x1B[?1003h");
        } else if mode.contains(ScreenMode::MOUSE_BUTTON) {
            tty.put_bytes(out, b"\x1B[?1000h\x1B[?1002h");
        } else if mode.contains(ScreenMode::MOUSE_STANDARD) {
            tty.put_bytes(out, b"\x1B[?1000h");
        }
    }
    tty.mode = mode;
}

pub(super) fn tty_reset_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    let cell = *tty
        .attributes
        .current();
    if cell != grid_default_cell {
        if cell
            .link
            .is_some()
        {
            tty.put_code_ss(out, TtyCode::TTYC_HLS, b"", b"");
        }
        if cell
            .attributes
            .contains(CellAttributes::CHARSET)
            && crate::terminal::tty_acs::tty_acs_needed_for(tty, out.flags())
        {
            tty.put_code(out, TtyCode::TTYC_RMACS);
        }
        tty.put_code(out, TtyCode::TTYC_SGR0);
        *tty.attributes
            .current_mut() = grid_default_cell;
    }
    tty.attributes
        .remember(grid_default_cell);
}

fn invalidate_cache(tty: &mut Tty) {
    tty.attributes
        .invalidate();
    tty.cursor_x = None;
    tty.cursor
        .set_row(None);
    tty.cursor
        .invalidate_region();
}

pub(super) fn tty_invalidate_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    invalidate_cache(tty);
    if !tty
        .flags
        .contains(TtyFlags::STARTED)
    {
        tty.mode = ScreenMode::CURSOR;
        return;
    }
    if tty
        .term()
        .flags
        .contains(TermFlags::DECSLRM)
    {
        tty.put_code(out, TtyCode::TTYC_ENMG);
    }
    tty.put_code(out, TtyCode::TTYC_SGR0);
    tty.mode = ScreenMode::ALL_MODES;
    tty_update_mode_output(tty, out, ScreenMode::CURSOR, None);
    tty_cursor_output(tty, out, 0, 0);
    tty_region_off_output(tty, out);
    tty_margin_off_output(tty, out);
}

pub(super) fn tty_region_off_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    if let Some(last_row) = tty.last_row() {
        tty_region_output(tty, out, 0, last_row);
    }
}

pub(super) fn tty_region_pane_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    upper: u32,
    lower: u32,
) {
    if let (Some(upper), Some(lower)) = (context.terminal_y(upper), context.terminal_y(lower)) {
        tty_region_output(tty, out, upper, lower);
    }
}

pub(super) fn tty_region_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>, upper: u32, lower: u32) {
    let region = tty
        .cursor
        .region();
    if region.lower == lower && region.upper == upper {
        return;
    }
    if !tty
        .term()
        .has(TtyCode::TTYC_CSR)
    {
        return;
    }
    tty.cursor
        .set_region(upper, lower);
    // Some terminals wrap a cursor past the last column when the region is
    // set, so move it back first.
    if tty
        .cursor_x
        .is_none_or(|x| x >= tty.width)
    {
        let y = tty
            .cursor
            .row()
            .unwrap_or(0);
        tty_cursor_output(tty, out, 0, y);
    }
    tty.put_code_ii(out, TtyCode::TTYC_CSR, upper as i32, lower as i32);
    tty.cursor_x = None;
    tty.cursor
        .set_row(None);
}

pub(super) fn tty_margin_off_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    if let Some(last_column) = tty.last_column() {
        tty_margin_output(tty, out, 0, last_column);
    }
}

pub(super) fn tty_margin_pane_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
) {
    let (left, right) = pane_margin_bounds(context);
    tty_margin_output(tty, out, left, right);
}

/// The margins of a pane after clipping its signed offset to the visible window.
pub(super) fn pane_margin_bounds(context: &TtyCommandContext) -> (u32, u32) {
    let offset = context
        .terminal_offset()
        .x
        - context
            .visible_rect()
            .origin
            .x as i32;
    let left = offset;
    let right = offset
        + context
            .size()
            .width as i32
        - 1;
    let widest = context.visible_width as i32;
    let clamp = |column: i32| {
        column
            .max(0)
            .min(widest) as u32
    };
    (clamp(left), clamp(right))
}

pub(super) fn tty_margin_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>, left: u32, right: u32) {
    if !tty
        .term()
        .flags
        .contains(TermFlags::DECSLRM)
    {
        return;
    }
    let region = tty
        .cursor
        .region();
    if region.left == left && region.right == right {
        return;
    }
    tty.put_code_ii(out, TtyCode::TTYC_CSR, region.upper as i32, region.lower as i32);
    tty.cursor
        .set_margins(left, right);
    if left == 0 && Some(right) == tty.last_column() {
        tty.put_code(out, TtyCode::TTYC_CLMG);
    } else {
        tty.put_code_ii(out, TtyCode::TTYC_CMG, left as i32, right as i32);
    }
    tty.cursor_x = None;
    tty.cursor
        .set_row(None);
}

pub(super) fn tty_cursor_pane_unless_wrap_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    position: Point,
) {
    if !tty.will_wrap(context, position) {
        tty_cursor_pane_output(tty, out, context, position);
        return;
    }
    crate::log_debug!(
        "tty_cursor_pane_unless_wrap: will wrap at {:?},{:?}",
        tty.cursor_x,
        tty.cursor
            .row()
    );
}

pub(super) fn tty_cursor_pane_output(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    context: &TtyCommandContext,
    position: Point,
) {
    if let (Some(x), Some(y)) = (context.terminal_x(position.x), context.terminal_y(position.y)) {
        tty_cursor_output(tty, out, x, y);
    }
}

pub(super) fn tty_cursor_output(tty: &mut Tty, out: &mut TtyOutputContext<'_>, mut cx: u32, cy: u32) {
    if tty
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return;
    }
    let (this_x, this_y) = (
        tty.cursor_x,
        tty.cursor
            .row(),
    );
    // Already in the automatic margin space and wanted there: do not move.
    if Some(cx) == this_x && Some(cy) == this_y && cx == tty.width {
        return;
    }
    let Some(last_column) = tty.last_column() else {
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
    if !matches!(this_x, Some(x) if x <= last_column && tty_cursor_relative(tty, out, x, relative_row, cx, cy)) {
        tty.put_code_ii(out, TtyCode::TTYC_CUP, cy as i32, cx as i32);
    }
    tty.cursor_x = Some(cx);
    tty.cursor
        .set_row(Some(cy));
}

/// How C stores an outer-terminal row it does not know. Only `tty_cursor`'s
/// relative-move choice still sees it, because C compares that value as a row.
const UNKNOWN_ROW: u32 = u32::MAX;

/// Moves the cursor from `this_x`,`this_y` (inside the line) to `cx`,`cy` with
/// a short relative sequence; false when there is none and an absolute move
/// is needed. `this_y` is [`UNKNOWN_ROW`] when the row is not known.
fn tty_cursor_relative(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    this_x: u32,
    this_y: u32,
    cx: u32,
    cy: u32,
) -> bool {
    let has = |tty: &Tty, code| {
        tty.term()
            .has(code)
    };
    let margins = tty
        .term()
        .flags
        .contains(TermFlags::DECSLRM);
    let region = tty
        .cursor
        .region();
    // Carriage return goes to column 0 unless a left margin is set.
    let return_reaches_edge = !margins || region.left == 0;
    // An unknown row (UINT_MAX) advances to row 0, as in C.
    let next_row = this_y.wrapping_add(1);

    if cx == 0 && cy == 0 && has(tty, TtyCode::TTYC_HOME) {
        tty.put_code(out, TtyCode::TTYC_HOME);
        return true;
    }
    if cx == 0 && cy == next_row && this_y != region.lower && return_reaches_edge {
        tty.put_byte(out, b'\r');
        tty.put_byte(out, b'\n');
        return true;
    }

    if cy == this_y {
        // Step 1: the column alone moves.
        if cx == 0 && return_reaches_edge {
            tty.put_byte(out, b'\r');
            return true;
        }
        if this_x > 0 && cx == this_x - 1 && has(tty, TtyCode::TTYC_CUB1) {
            tty.put_code(out, TtyCode::TTYC_CUB1);
            return true;
        }
        if cx == this_x + 1 && has(tty, TtyCode::TTYC_CUF1) {
            tty.put_code(out, TtyCode::TTYC_CUF1);
            return true;
        }
        // C narrows the signed difference before choosing a terminfo capability.
        let left = this_x.wrapping_sub(cx) as i32;
        // HPA when the move is longer than the column itself, else CUB/CUF.
        if left.unsigned_abs() > cx && has(tty, TtyCode::TTYC_HPA) {
            tty.put_code_i(out, TtyCode::TTYC_HPA, cx as i32);
            return true;
        }
        if left > 0 && has(tty, TtyCode::TTYC_CUB) && !margins {
            if left == 2 && has(tty, TtyCode::TTYC_CUB1) {
                tty.put_code(out, TtyCode::TTYC_CUB1);
                tty.put_code(out, TtyCode::TTYC_CUB1);
            } else {
                tty.put_code_i(out, TtyCode::TTYC_CUB, left);
            }
            return true;
        }
        if left < 0 && has(tty, TtyCode::TTYC_CUF) && !margins {
            // A terminal reply may put the column at the signed boundary.
            tty.put_code_i(out, TtyCode::TTYC_CUF, left.wrapping_neg());
            return true;
        }
    } else if cx == this_x {
        // Step 2: the row alone moves.
        if this_y != region.upper && this_y > 0 && cy == this_y - 1 && has(tty, TtyCode::TTYC_CUU1) {
            tty.put_code(out, TtyCode::TTYC_CUU1);
            return true;
        }
        if this_y != region.lower && cy == next_row && has(tty, TtyCode::TTYC_CUD1) {
            tty.put_code(out, TtyCode::TTYC_CUD1);
            return true;
        }
        // C narrows the signed distance; the target comparison is unsigned in C.
        let up = this_y.wrapping_sub(cy) as i32;
        let target = i64::from(cy) - i64::from(up);
        // VPA when the move is longer than the row itself or would cross the
        // scroll region, else CUU/CUD.
        if up.unsigned_abs() > cy
            || up < 0 && target > i64::from(region.lower)
            || up > 0 && target >= 0 && target < i64::from(region.upper)
        {
            if has(tty, TtyCode::TTYC_VPA) {
                tty.put_code_i(out, TtyCode::TTYC_VPA, cy as i32);
                return true;
            }
        } else if up > 0 && has(tty, TtyCode::TTYC_CUU) {
            tty.put_code_i(out, TtyCode::TTYC_CUU, up);
            return true;
        } else if up < 0 && has(tty, TtyCode::TTYC_CUD) {
            // A terminal reply may put the row at the signed boundary.
            tty.put_code_i(out, TtyCode::TTYC_CUD, up.wrapping_neg());
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::dispatch_client_tty_output;
    use crate::terminal::tty::tests::Fixture;

    mod motion_choices {
        use super::*;

        /// Given cached margins, when the cursor cache is invalidated, then no stale bound remains usable.
        #[test]
        fn invalidation_forgets_every_region_bound() {
            // Given
            let mut cursor = TtyCursor::new();
            cursor.set_region(2, 18);
            cursor.set_margins(3, 70);
            // When
            cursor.invalidate_region();
            // Then
            assert_eq!(
                cursor.region(),
                TtyRegion {
                    upper: u32::MAX,
                    lower: u32::MAX,
                    left: u32::MAX,
                    right: u32::MAX,
                },
                "invalidated region {:?}",
                cursor.region()
            );
        }
    }

    #[test]
    fn unknown_cursor_uses_absolute_position_and_zero_width_has_no_last_column() {
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::OptionDef;

        let _guard = global_options_guard();
        let fixture = Fixture::new();
        {
            let mut global_options = fixture
                .core()
                .global_options()
                .borrow_mut();
            for name in [c"terminal-overrides", c"terminal-features"] {
                let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                global_options.set_default(fixture.core(), definition);
            }
        }
        let caps =
            [bstr::BString::from(b"clear=\x1B[H\x1B[2J"), bstr::BString::from(b"cup=\x1B[%i%p1%d;%p2%dH")];
        let term = tty_term_create(fixture.core(), fixture.client_key(), b"test", &caps)
            .expect("test terminal has clear and cup");
        fixture.with_registered_tty(|terminal| {
            terminal.term = Some(term);
            terminal.cursor_x = None;
            terminal
                .cursor
                .set_row(None);
        });
        dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Cursor(3, 4));
        fixture.with_registered_tty(|terminal| {
            let chunks = terminal
                .output
                .chunks()
                .iter();
            let output = chunks
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\x1B[5;4H");
            assert_eq!(
                (
                    terminal.cursor_x,
                    terminal
                        .cursor
                        .row()
                ),
                (Some(3), Some(4))
            );

            terminal
                .output
                .clear();
            terminal.cursor_x = Some(3);
            terminal
                .cursor
                .set_row(None);
            terminal
                .cursor
                .set_region(
                    terminal
                        .cursor
                        .region()
                        .upper,
                    23,
                );
        });
        dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Cursor(0, 0));
        fixture.with_registered_tty(|terminal| {
            let chunks = terminal
                .output
                .chunks()
                .iter();
            let output = chunks
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\r\n");
            assert_eq!(
                (
                    terminal.cursor_x,
                    terminal
                        .cursor
                        .row()
                ),
                (Some(0), Some(0))
            );

            terminal.width = 0;
            assert_eq!(terminal.last_column(), None);
            assert_eq!(terminal.last_row(), Some(23));
            terminal
                .output
                .clear();
        });
        dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Cursor(0, 0));
        fixture.with_registered_tty(|terminal| {
            assert!(
                terminal
                    .output
                    .chunks()
                    .is_empty()
            );
        });
        let term = fixture.with_registered_tty(|terminal| {
            terminal
                .term
                .take()
        });
        drop(term);
    }
}
