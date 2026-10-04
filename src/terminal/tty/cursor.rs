use super::*;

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
            cursor_style: screen.cursor_style(),
            default_cursor_style: screen.default_cursor_style(),
            cursor_colour: screen.cursor_colour(),
            default_cursor_colour: screen.default_cursor_colour(),
            default_mode: screen.default_mode(),
        }
    }
}

/// The margins of a pane after clipping its signed offset to the visible window.
pub(super) fn clipped_pane_margins(context: &TtyCommandContext) -> (u32, u32) {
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

/// How C stores an outer-terminal row it does not know. Only `tty_cursor`'s
/// relative-move choice still sees it, because C compares that value as a row.
pub(super) const UNKNOWN_ROW: u32 = u32::MAX;

/// Moves the cursor from `this_x`,`this_y` (inside the line) to `cx`,`cy` with
/// a short relative sequence; false when there is none and an absolute move
/// is needed. `this_y` is [`UNKNOWN_ROW`] when the row is not known.
pub(super) fn try_relative_motion(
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
    let flags = tty
        .term()
        .flags();
    let margins = flags.contains(TermFlags::DECSLRM);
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
        assert_eq!(
            crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key()),
            b"\x1B[5;4H"
        );
        fixture.with_registered_tty(|terminal| {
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
        assert_eq!(crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key()), b"\r\n");
        fixture.with_registered_tty(|terminal| {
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
        assert!(crate::terminal::tty::test_support::tty_bytes(fixture.core(), fixture.client_key()).is_empty());
        let term = fixture.with_registered_tty(|terminal| {
            terminal
                .term
                .take()
        });
        drop(term);
    }
}
