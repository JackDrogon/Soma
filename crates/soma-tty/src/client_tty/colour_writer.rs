use soma_kernel::cell::Cell;

use crate::term::TtyCode;

/// Where chosen colours go: the tty, or a recorder in tests.
pub(super) trait ColourWriter {
    /// The colours the terminal is set to now (`tty->cell`).
    fn current(&mut self) -> &mut Cell;
    /// `tty_reset`: back to the default cell, with SGR 0 if anything was set.
    fn reset(&mut self);
    /// A literal `ESC [ parameter m`.
    fn sgr(&mut self, parameter: u32);
    /// Queues an unparameterized colour capability; absent capabilities produce no bytes.
    fn code(&mut self, code: TtyCode);
    /// Expands and queues a colour capability with one numeric parameter, if present.
    fn code_number(&mut self, code: TtyCode, number: i32);
    /// Expands and queues a colour capability with red, green and blue byte-valued parameters.
    fn code_rgb(&mut self, code: TtyCode, red: u8, green: u8, blue: u8);
}
