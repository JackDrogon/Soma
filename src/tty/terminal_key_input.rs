use crate::kernel::key::Key;
use crate::kernel::mouse::MouseEvent;
use std::rc::Rc;

/// Decoded terminal input whose bytes outlive the terminal borrow, before client routing.
pub struct TerminalKeyInput {
    key: Key,
    mouse: MouseEvent,
    bytes: Rc<[u8]>,
}

impl TerminalKeyInput {
    /// Takes the decoder's existing byte owner without copying it.
    pub(crate) fn new(key: Key, mouse: MouseEvent, bytes: Rc<[u8]>) -> Self {
        Self {
            key,
            mouse,
            bytes,
        }
    }

    /// Decoded key identity used for pre-routing focus/theme handling; raw input remains owned here.
    pub fn key(&self) -> Key {
        self.key
    }

    /// Transfers the original byte owner to the client event constructor.
    pub fn into_parts(self) -> (Key, MouseEvent, Rc<[u8]>) {
        (self.key, self.mouse, self.bytes)
    }
}

/// Test hook other crates' tests use; `TerminalKeyInput::new` is not widened for it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    use super::TerminalKeyInput;
    use crate::kernel::key::Key;
    use crate::kernel::mouse::MouseEvent;
    use std::rc::Rc;

    /// `TerminalKeyInput::new`: decoded input that keeps the decoder's byte owner.
    pub fn new(key: Key, mouse: MouseEvent, bytes: Rc<[u8]>) -> TerminalKeyInput {
        TerminalKeyInput::new(key, mouse, bytes)
    }
}
