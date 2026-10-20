//! Shared colour values, tmux encodings and palette conversions from `colour.c`.

mod colour;
mod colour_palette;
mod palette_conversions;
mod x11_colours;

pub use colour::{AnsiColour, Colour, InvalidColour, ThemeColour};
pub use colour::{ColourEscapeFacts, X11Parse, parse_x11};
pub use colour_palette::ColourPalette;
pub use palette_conversions::{nearest_palette_index, palette_to_sixteen};
