use crate::kernel::cell::Cell;

/// The cell printed text takes its attributes from, and the character-set
/// state (tmux `struct input_cell`).
#[derive(Clone, Copy, Default)]
pub(in crate::emulator::input) struct InputCell {
    pub cell: Cell,
    /// SO switched to G1; SI goes back to G0 (tmux `set`).
    pub shifted_out: bool,
    /// Whether G0 is the DEC line-drawing set (tmux `g0set`).
    pub g0_line_drawing: bool,
    /// Whether G1 is the DEC line-drawing set (tmux `g1set`).
    pub g1_line_drawing: bool,
}

impl InputCell {
    /// Whether the set currently shifted in draws lines.
    #[inline]
    pub(in crate::emulator::input) fn line_drawing(&self) -> bool {
        if self.shifted_out {
            self.g1_line_drawing
        } else {
            self.g0_line_drawing
        }
    }
}
