use soma_emulator::drawing_context::DrawingFacts;

use super::tty::TtyRegion;
use crate::client_tty::tty::Tty;
use crate::client_tty::tty_output_context::TtyOutputContext;
use crate::term::{TermFlags, TtyCode};

/// The margins of a pane after clipping its signed offset to the visible window.
pub(super) fn clipped_pane_margins(context: &DrawingFacts) -> (u32, u32) {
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
    let widest = context
        .visible_rect()
        .size
        .width as i32;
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
/// Port of the relative-choice portion of `tty_cursor()`; caller commits final coordinates or emits CUP.
///
/// # Panics
/// Requires installed terminal capabilities and an in-line current column supplied by the caller.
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
        .cursor()
        .region();
    // Carriage return goes to column 0 unless a left margin is set.
    let return_reaches_edge = !margins || region.left == 0;
    // An unknown row (UINT_MAX) advances to row 0, as in C.
    let next_row = this_y.wrapping_add(1);

    // Step 1: home and next-line carriage return precede axis-specific capability choices.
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
        // Step 2: column-only movement prefers short single steps before distance-based capabilities.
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
        // Step 3: row-only movement must preserve scroll-region boundaries before choosing CUU/CUD.
        return try_row_motion(tty, out, this_y, next_row, cy, region);
    }
    false
}

/// Row-only choice phase of `tty_cursor()` after home/carriage-return and column-motion precedence.
/// Keeps the original signed-distance and scroll-region tests; false delegates to absolute CUP output.
///
/// # Panics
/// Requires installed terminal capabilities; `next_row` is the caller's wrapping successor of `this_y`.
fn try_row_motion(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    this_y: u32,
    next_row: u32,
    cy: u32,
    region: TtyRegion,
) -> bool {
    let has = |tty: &Tty, code| {
        tty.term()
            .has(code)
    };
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
    false
}
