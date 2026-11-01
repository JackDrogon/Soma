use bstr::BString;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_kernel::cell::GRID_DEFAULT_CELL;

use super::customize_mode_state::window_customize_write_value;

/// Writes a labelled value or the cleared-entry message into the available preview rectangle.
/// Dimensions and cursor origin are in cells; returns `false` when the text cannot fit in `sy` lines.
pub(super) fn window_customize_write_environment_value(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    value: Option<BString>,
    value_label: &[u8],
    removed: &[u8],
) -> bool {
    match value {
        Some(value) => {
            window_customize_write_value(ctx, cx, sx, sy, 0, value_label, |out| out.bytes(&value)) != 0
        }
        None => ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| out.bytes(removed)),
    }
}
