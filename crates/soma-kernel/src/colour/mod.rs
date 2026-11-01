//! Shared colour values, tmux encodings and palette conversions from `colour.c`.

pub mod colour;
/// Per-pane default colours and indexed overrides from applications and options.
pub mod colour_palette;
pub mod palette_conversions;
mod x11_colours;
