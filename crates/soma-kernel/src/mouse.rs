use crate::key::key::Key;
use crate::mux_id::{SessionId, WindowId};
use crate::pane_id::PaneId;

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
    /// Number of status rows recorded by server-side mouse routing.
    pub status_lines: u32,
    /// Zero-based terminal column reported by the input decoder, before viewport adjustment.
    pub x: u32,
    /// Zero-based terminal row reported by the input decoder, including any status rows.
    pub y: u32,
    /// Button and modifier bits in the terminal's encoding (see `mouse_button`).
    pub button: u32,
    /// Position and button of the previous report from this terminal.
    pub last_x: u32,
    /// Zero-based terminal row of the previous report, used to classify motion and drag starts.
    pub last_y: u32,
    /// Previous report's encoded button bits, used when a release omits the button identity.
    pub last_button: u32,
    /// Top-left of the window area this client shows, from `Tty::viewport`.
    pub offset_x: u32,
    /// Window-space row of the viewport origin, added after removing terminal status rows.
    pub offset_y: u32,
    /// Session selected by mouse routing, which may be specified by a status-line range.
    pub session_id: Option<SessionId>,
    /// Window selected by hit testing or a status-line range; absent when no window was resolved.
    pub window_id: Option<WindowId>,
    /// Pane selected by hit testing or a status-line range; absent when no pane was resolved.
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
    /// Isolates button identity bits, excluding motion and modifiers (C `MOUSE_MASK_BUTTONS`).
    pub const BUTTON_MASK: u32 = 195;
    /// Marks Shift in a terminal mouse report (C `MOUSE_MASK_SHIFT`).
    pub const SHIFT: u32 = 4;
    /// Marks Meta in a terminal mouse report (C `MOUSE_MASK_META`).
    pub const META: u32 = 8;
    /// Marks Control in a terminal mouse report (C `MOUSE_MASK_CTRL`).
    pub const CTRL: u32 = 16;
    /// Marks pointer motion, combined with button bits to distinguish dragging (C `MOUSE_MASK_DRAG`).
    pub const DRAG: u32 = 32;
    /// Encodes an upward wheel step as a terminal button value (C `MOUSE_WHEEL_UP`).
    pub const WHEEL_UP: u32 = 64;
    /// Encodes a downward wheel step as a terminal button value (C `MOUSE_WHEEL_DOWN`).
    pub const WHEEL_DOWN: u32 = 65;
    /// Encodes the left button as terminal button zero (C `MOUSE_BUTTON_1`).
    pub const LEFT: u32 = 0;
    /// Encodes the middle button as terminal button one (C `MOUSE_BUTTON_2`).
    pub const MIDDLE: u32 = 1;
    /// Encodes the right button as terminal button two (C `MOUSE_BUTTON_3`).
    pub const RIGHT: u32 = 2;
    /// Encodes extended button six in a terminal mouse report (C `MOUSE_BUTTON_6`).
    pub const BUTTON_6: u32 = 66;
    /// Encodes extended button seven in a terminal mouse report (C `MOUSE_BUTTON_7`).
    pub const BUTTON_7: u32 = 67;
    /// Encodes extended button eight in a terminal mouse report (C `MOUSE_BUTTON_8`).
    pub const BUTTON_8: u32 = 128;
    /// Encodes extended button nine in a terminal mouse report (C `MOUSE_BUTTON_9`).
    pub const BUTTON_9: u32 = 129;
    /// Encodes extended button ten in a terminal mouse report (C `MOUSE_BUTTON_10`).
    pub const BUTTON_10: u32 = 130;
    /// Encodes extended button eleven in a terminal mouse report (C `MOUSE_BUTTON_11`).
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
