/// String-ending identity from tmux `enum input_end_type`, retained for matching reply framing.
/// Only the ST and BEL associated constants can construct values outside this module.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct InputTerminator(u32);
impl InputTerminator {
    pub(crate) const INPUT_END_ST: Self = Self(0);
    pub(crate) const INPUT_END_BEL: Self = Self(1);

    /// Returns the numeric identity retained in clipboard query indices.
    pub(crate) fn into_inner(self) -> u32 {
        self.0
    }

    /// What ends a reply to a string that ended this way.
    pub(super) fn terminator(self) -> &'static [u8] {
        if self == Self::INPUT_END_BEL {
            b"\x07"
        } else {
            b"\x1B\\"
        }
    }
}
