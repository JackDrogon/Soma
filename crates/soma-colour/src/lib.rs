//! Shared colour values, tmux encodings and palette conversions from `colour.c`, and the terminal-reported theme.

pub mod colour;
/// Per-pane default colours and indexed overrides from applications and options.
pub mod colour_palette;
pub mod palette_conversions;
/// Describes terminal-reported colour components and light or dark preferences.
pub mod theme;
mod x11_colours;

#[cfg(test)]
mod test_fixtures;
