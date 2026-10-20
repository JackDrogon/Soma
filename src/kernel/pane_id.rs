use std::fmt;

/// User-visible pane identity, formatted as `%n` independently of pane positions.
/// Mirrors `struct window_pane`'s `id`; zero is valid. It is a non-owning value,
/// not a process ID or a generational registry key. Allocation stays with mux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct PaneId(u32);

impl PaneId {
    /// Wraps an already assigned public ID, including zero; does not allocate or retain a pane.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Numeric portion of the `%n` target spelling, not a pane index or process ID.
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "%{}", self.0)
    }
}
