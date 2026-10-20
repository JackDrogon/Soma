use std::fmt;

/// User-visible session identity, formatted as `$n` for targets and notifications.
/// Mirrors `struct session`'s `id`; zero is valid. This value neither owns nor
/// keeps a session alive and is distinct from its generational registry key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct SessionId(u32);

impl SessionId {
    /// Wraps an already assigned public ID, including zero; does not allocate or retain a session.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Numeric portion of the `$n` target spelling, not a generational registry key.
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "${}", self.0)
    }
}

/// User-visible window identity, formatted as `@n` independently of session indexes.
/// Mirrors `struct window`'s `id`; zero is valid. Copies do not retain the shared
/// window and must not be used as generational registry keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct WindowId(u32);

impl WindowId {
    /// Wraps an already assigned public ID, including zero; does not allocate or retain a window.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Numeric portion of the `@n` target spelling, independent of a session's window index.
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionId, WindowId};
    use crate::kernel::pane_id::PaneId;

    #[test]
    fn public_ids_keep_zero_and_identity() {
        assert_eq!(SessionId::new(0).get(), 0);
        assert_eq!(WindowId::new(0).get(), 0);
        assert_eq!(PaneId::new(0).get(), 0);

        assert_eq!(SessionId::new(17), SessionId::new(17));
        assert_eq!(WindowId::new(17), WindowId::new(17));
        assert_eq!(PaneId::new(17), PaneId::new(17));
    }

    #[test]
    fn public_ids_keep_tmux_formatting() {
        assert_eq!(SessionId::new(0).to_string(), "$0");
        assert_eq!(WindowId::new(12).to_string(), "@12");
        assert_eq!(PaneId::new(u32::MAX).to_string(), format!("%{}", u32::MAX));
    }
}
