use std::cell::Cell;
use std::rc::Rc;

/// Drop counter shared by the kernel's owner-container tests.
#[derive(Debug)]
pub(crate) struct Fixture {
    drops: Rc<Cell<usize>>,
}

impl Fixture {
    /// A value that counts its drop into `drops`.
    pub(crate) fn new(drops: Rc<Cell<usize>>) -> Self {
        Self {
            drops,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.drops
            .set(
                self.drops
                    .get()
                    + 1,
            );
    }
}
