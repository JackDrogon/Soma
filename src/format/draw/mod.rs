//! Styled format drawing, segment composition and mouse ranges.

mod drawing;
mod width;

pub use drawing::draw_exit;
pub use drawing::{FormatDrawInputs, format_draw};
pub use width::{format_trim_left, format_trim_right, format_width};
