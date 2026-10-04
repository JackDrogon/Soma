use super::*;

/// The word at given coordinates: the cells around them that no word separator
/// interrupts, following a wrapped line in either direction.
pub(crate) fn format_grid_word(core: &CoreState, grid: &Grid, x: u32, y: u32) -> Option<CString> {
    let word_separators = option_string(core, OptionOwner::GlobalSession, b"word-separators");
    grid.word_at(&word_separators, x, y)
}
