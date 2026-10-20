//! Wire-level client state and startup flags shared across contexts.
//! The flag value lives on the client aggregate.

bitflags::bitflags! {
    /// Client state and startup options using the fixed tmux wire bits.
    /// Mirrors `CLIENT_*` flags on `struct client`; unknown bits survive identify.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct ClientFlags: u64 {
        const TERMINAL = 0x1;
        const LOGIN = 0x2;
        const EXIT = 0x4;
        const REDRAW_WINDOW = 0x8;
        const REDRAW_STATUS = 0x10;
        const REPEAT = 0x20;
        const SUSPENDED = 0x40;
        const ATTACHED = 0x80;
        const EXITED = 0x100;
        const DEAD = 0x200;
        const REDRAW_BORDERS = 0x400;
        const READ_ONLY = 0x800;
        const NO_START_SERVER = 0x1000;
        const CONTROL = 0x2000;
        const CONTROL_CONTROL = 0x4000;
        const FOCUSED = 0x8000;
        const UTF8 = 0x10000;
        const IGNORE_SIZE = 0x20000;
        const IDENTIFIED = 0x40000;
        const STATUS_FORCE = 0x80000;
        const DOUBLE_CLICK = 0x100000;
        const TRIPLE_CLICK = 0x200000;
        const SIZE_CHANGED = 0x400000;
        const STATUS_OFF = 0x800000;
        const REDRAW_STATUS_ALWAYS = 0x1000000;
        const CONTROL_NO_OUTPUT = 0x4000000;
        const DEFAULT_SOCKET = 0x8000000;
        const START_SERVER = 0x10000000;
        const REDRAW_MENU = 0x20000000;
        const NO_FORK = 0x40000000;
        const REDRAW_SCROLLBARS = 0x80000000;
        const CONTROL_PAUSE_AFTER = 0x100000000;
        const CONTROL_WAIT_EXIT = 0x200000000;
        const WINDOW_SIZE_CHANGED = 0x400000000;
        const CONTROL_NEW_LAYOUTS = 0x800000000;
        const BRACKET_PASTING = 0x1000000000;
        const ASSUME_PASTING = 0x2000000000;
        const WRITE_ACK = 0x4000000000;
        const NO_DETACH_ON_DESTROY = 0x8000000000;
        const CONTROL_DISCARD = 0x10000000000;

        const ALL_REDRAW = Self::REDRAW_WINDOW.bits()
            | Self::REDRAW_STATUS.bits()
            | Self::REDRAW_STATUS_ALWAYS.bits()
            | Self::REDRAW_BORDERS.bits()
            | Self::REDRAW_MENU.bits();
        const UNATTACHED = Self::DEAD.bits() | Self::SUSPENDED.bits() | Self::EXIT.bits();
        const NO_DETACH = Self::DEAD.bits() | Self::EXIT.bits();
        const NO_SIZE = Self::DEAD.bits() | Self::SUSPENDED.bits() | Self::EXIT.bits();
    }
}

#[cfg(test)]
mod tests {
    use super::ClientFlags;

    #[test]
    fn redraw_flags_leave_the_removed_overlay_bit_unused() {
        assert_eq!(ClientFlags::ALL_REDRAW.bits(), 0x21000418);
        assert_eq!(ClientFlags::CONTROL_NO_OUTPUT.bits(), 0x4000000);
        assert_eq!(ClientFlags::REDRAW_MENU.bits(), 0x20000000);
        assert!(!ClientFlags::all().intersects(ClientFlags::from_bits_retain(0x2000000)));
    }

    #[test]
    fn control_discard_does_not_alias_bracket_paste() {
        assert_eq!(ClientFlags::CONTROL_DISCARD.bits(), 0x10000000000);
        assert!(!ClientFlags::CONTROL_DISCARD.intersects(ClientFlags::BRACKET_PASTING));
    }
}
