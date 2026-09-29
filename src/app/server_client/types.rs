use super::*;

bitflags::bitflags! {
    /// Client state and startup options using the fixed tmux wire bits.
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
        const REDRAW_OVERLAY = 0x2000000;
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
        const CONTROL_DISCARD = 0x1000000000;
        const ASSUME_PASTING = 0x2000000000;
        const WRITE_ACK = 0x4000000000;
        const NO_DETACH_ON_DESTROY = 0x8000000000;

        const ALL_REDRAW = Self::REDRAW_WINDOW.bits()
            | Self::REDRAW_STATUS.bits()
            | Self::REDRAW_STATUS_ALWAYS.bits()
            | Self::REDRAW_BORDERS.bits()
            | Self::REDRAW_OVERLAY.bits()
            | Self::REDRAW_MENU.bits();
        const UNATTACHED = Self::DEAD.bits() | Self::SUSPENDED.bits() | Self::EXIT.bits();
        const NO_DETACH = Self::DEAD.bits() | Self::EXIT.bits();
        const NO_SIZE = Self::DEAD.bits() | Self::SUSPENDED.bits() | Self::EXIT.bits();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClientExitType {
    #[default]
    Return,
    Shutdown,
    Detach,
}

/// One decoded client key with an owned copy of its terminal input bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub(crate) client: Option<ClientKey>,
    pub key: Key,
    pub m: MouseEvent,
    pub(crate) bytes: Rc<[u8]>,
}

impl Default for KeyEvent {
    fn default() -> Self {
        Self {
            client: None,
            key: Key::NONE,
            m: MouseEvent::default(),
            bytes: Rc::from([]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientTheme(pub u32);
impl ClientTheme {
    pub const THEME_UNKNOWN: Self = Self(0);
    pub const THEME_LIGHT: Self = Self(1);
    pub const THEME_DARK: Self = Self(2);
}

pub const KEYC_CLICK_TIMEOUT: u64 = 300;
pub const KEYC_MOUSE_LOCATION_SHIFT: i32 = 0;
pub const KEYC_MOUSE_BUTTON_SHIFT: i32 = 8;
pub const WINDOW_RESIZE: i32 = 0x20;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_LATEST: i32 = 3;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_MODAL: i32 = 1;
pub const PANE_SCROLLBARS_AUTOHIDE: i32 = 3;
pub const PANE_SCROLLBARS_RIGHT: i32 = 0;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub const MOUSE_MASK_BUTTONS: u32 = 195;
pub const MOUSE_MASK_SHIFT: u32 = 4;
pub const MOUSE_MASK_META: u32 = 8;
pub const MOUSE_MASK_CTRL: u32 = 16;
pub const MOUSE_MASK_DRAG: u32 = 32;
pub const MOUSE_WHEEL_UP: u32 = 64;
pub const MOUSE_WHEEL_DOWN: u32 = 65;
pub const MOUSE_BUTTON_1: u32 = 0;
pub const MOUSE_BUTTON_2: u32 = 1;
pub const MOUSE_BUTTON_3: u32 = 2;
pub const MOUSE_BUTTON_6: u32 = 66;
pub const MOUSE_BUTTON_7: u32 = 67;
pub const MOUSE_BUTTON_8: u32 = 128;
pub const MOUSE_BUTTON_9: u32 = 129;
pub const MOUSE_BUTTON_10: u32 = 130;
pub const MOUSE_BUTTON_11: u32 = 131;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_NONE: i32 = 0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_flags_keep_wire_bits_and_unknown_bits() {
        assert_eq!(ClientFlags::TERMINAL.bits(), 0x1);
        assert_eq!(ClientFlags::REDRAW_SCROLLBARS.bits(), 0x80000000);
        assert_eq!(ClientFlags::NO_DETACH_ON_DESTROY.bits(), 0x8000000000);
        assert_eq!(ClientFlags::from_bits_retain(u64::MAX).bits(), u64::MAX);
    }
}
