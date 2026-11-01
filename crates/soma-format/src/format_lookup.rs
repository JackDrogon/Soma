use bstr::BString;
use soma_emulator::grid::grid::Grid;

/// The word at given coordinates: the cells around them that no word separator
/// interrupts, following a wrapped line in either direction.
pub fn format_grid_word(word_separators: &[u8], grid: &Grid, x: u32, y: u32) -> Option<BString> {
    grid.word_at(word_separators, x, y)
}
