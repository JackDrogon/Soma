use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct SessionId(::core::ffi::c_uint);

impl SessionId {
    pub(crate) const fn new(value: ::core::ffi::c_uint) -> Self {
        Self(value)
    }

    pub(crate) const fn get(self) -> ::core::ffi::c_uint {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "${}", self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct WindowId(::core::ffi::c_uint);

impl WindowId {
    pub(crate) const fn new(value: ::core::ffi::c_uint) -> Self {
        Self(value)
    }

    pub(crate) const fn get(self) -> ::core::ffi::c_uint {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct PaneId(::core::ffi::c_uint);

impl PaneId {
    pub(crate) const fn new(value: ::core::ffi::c_uint) -> Self {
        Self(value)
    }

    pub(crate) const fn get(self) -> ::core::ffi::c_uint {
        self.0
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "%{}", self.0)
    }
}

pub mod alerts;
pub mod layout;
pub mod layout_custom;
pub mod layout_set;
pub(crate) mod model;
pub mod names;
pub mod resize;
pub mod session;
pub mod spawn;
pub mod window;
pub mod window_visible;

#[cfg(test)]
mod tests {
    use super::{PaneId, SessionId, WindowId};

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
