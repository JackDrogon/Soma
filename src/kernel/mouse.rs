use crate::kernel::key::Key;
use crate::kernel::mux_id::{SessionId, WindowId};
use crate::kernel::pane_id::PaneId;

/// One mouse report from the client terminal, and where the server resolved it.
///
/// `tty_keys_mouse` fills the coordinates and buttons from the terminal's
/// sequence; `server_client_check_mouse` then records the status line layout,
/// the window view offset and the session, window and pane under the pointer.
/// The default value is the all-zero event C code built with `memset`.
/// Mirrors `struct mouse_event`; this copied value owns no terminal resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    /// Set once the server has resolved this event as mouse input; key events
    /// carry an event that is not valid.
    pub valid: bool,
    /// The event came from a double-click timeout and must not be passed on to
    /// the pane.
    pub ignore: bool,
    /// The mouse key the server resolved the event to.
    pub key: Key,
    /// First status line row, absent when the client shows no status line.
    pub status_at: Option<u32>,
    pub status_lines: u32,
    pub x: u32,
    pub y: u32,
    /// Button and modifier bits in the terminal's encoding (see `mouse_button`).
    pub button: u32,
    /// Position and button of the previous report from this terminal.
    pub last_x: u32,
    pub last_y: u32,
    pub last_button: u32,
    /// Top-left of the window area this client shows, from `Tty::viewport`.
    pub offset_x: u32,
    pub offset_y: u32,
    pub session_id: Option<SessionId>,
    pub window_id: Option<WindowId>,
    pub pane_id: Option<PaneId>,
    /// SGR final byte (`M` press, `m` release), absent for other encodings.
    pub sgr_type: Option<u8>,
    /// Button bits as the SGR sequence sent them, before release rewriting.
    pub sgr_button: u32,
}

impl Default for MouseEvent {
    /// Builds the unresolved, zero-initialized `struct mouse_event` used by `tty_keys_next()`.
    /// Optional routing fields retain zero IDs until mouse resolution records their absence.
    fn default() -> Self {
        // C zero-initialized unresolved events; absence is only recorded during resolution.
        Self {
            valid: false,
            ignore: false,
            key: Key::from(0),
            status_at: Some(0),
            status_lines: 0,
            x: 0,
            y: 0,
            button: 0,
            last_x: 0,
            last_y: 0,
            last_button: 0,
            offset_x: 0,
            offset_y: 0,
            session_id: Some(SessionId::new(0)),
            window_id: Some(WindowId::new(0)),
            pane_id: Some(PaneId::new(0)),
            sgr_type: Some(0),
            sgr_button: 0,
        }
    }
}

impl MouseEvent {
    /// The bottom boundary used by mouse routing; wrapped rows from undersized terminals remain offscreen.
    pub fn bottom_status_row(&self) -> Option<u32> {
        // C tested this row as a positive signed int, unlike status range hit testing.
        self.status_at
            .filter(|&row| (1..=i32::MAX as u32).contains(&row))
    }
}

/// What the legacy mouse encoding adds to the button, so that it is printable.
pub const MOUSE_PARAM_BTN_OFF: u32 = 0x20;
/// What the legacy mouse encoding adds to a zero-based position.
pub const MOUSE_PARAM_POS_OFF: u32 = 0x21;
/// Raw terminal button values and masks, shared by decoding, routing and forwarding.
pub mod mouse_button {
    pub const BUTTON_MASK: u32 = 195;
    pub const SHIFT: u32 = 4;
    pub const META: u32 = 8;
    pub const CTRL: u32 = 16;
    pub const DRAG: u32 = 32;
    pub const WHEEL_UP: u32 = 64;
    pub const WHEEL_DOWN: u32 = 65;
    pub const LEFT: u32 = 0;
    pub const MIDDLE: u32 = 1;
    pub const RIGHT: u32 = 2;
    pub const BUTTON_6: u32 = 66;
    pub const BUTTON_7: u32 = 67;
    pub const BUTTON_8: u32 = 128;
    pub const BUTTON_9: u32 = 129;
    pub const BUTTON_10: u32 = 130;
    pub const BUTTON_11: u32 = 131;
}

#[cfg(test)]
mod tests {
    use super::{Key, MouseEvent, PaneId, SessionId, WindowId};

    #[test]
    fn default_event_is_the_zeroed_c_event() {
        let zeroed = MouseEvent::default();
        assert_eq!(
            zeroed,
            MouseEvent {
                valid: false,
                ignore: false,
                key: Key::from(0),
                status_at: Some(0),
                status_lines: 0,
                x: 0,
                y: 0,
                button: 0,
                last_x: 0,
                last_y: 0,
                last_button: 0,
                offset_x: 0,
                offset_y: 0,
                pane_id: Some(PaneId::new(0)),
                session_id: Some(SessionId::new(0)),
                window_id: Some(WindowId::new(0)),
                sgr_type: Some(0),
                sgr_button: 0,
            }
        );
        assert!(!zeroed.valid);
        assert_eq!(zeroed.pane_id, Some(PaneId::new(0)));
    }
}
