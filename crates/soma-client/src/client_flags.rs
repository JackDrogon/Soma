//! Wire-level client state and startup flags shared across contexts.
//! The flag value lives on the client aggregate.

bitflags::bitflags! {
    /// Client state and startup options using the fixed tmux wire bits.
    /// Mirrors `CLIENT_*` flags on `struct client`; unknown bits survive identify.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct ClientFlags: u64 {
        /// A terminal has been installed for this client.
        const TERMINAL = 0x1;
        /// Start the client-requested shell as a login shell.
        const LOGIN = 0x2;
        /// An exit reply is pending once outstanding client work permits it.
        const EXIT = 0x4;
        /// The client's visible window needs repainting.
        const REDRAW_WINDOW = 0x8;
        /// Recompute the status line and repaint it if its contents changed.
        const REDRAW_STATUS = 0x10;
        /// Repeatable key bindings remain eligible without another prefix key.
        const REPEAT = 0x20;
        /// Terminal input and redraw are suspended until wakeup or unlock.
        const SUSPENDED = 0x40;
        /// The client has completed attachment to a session.
        const ATTACHED = 0x80;
        /// Exit framing has already begun and must not be sent twice.
        const EXITED = 0x100;
        /// The peer is unavailable for ordinary client work pending reclamation.
        const DEAD = 0x200;
        /// Pane borders need repainting independently of pane contents.
        const REDRAW_BORDERS = 0x400;
        /// Reject bindings and commands that are not permitted for a read-only client.
        const READ_ONLY = 0x800;
        /// Refuse to start a server when connecting, as requested by `-N`.
        const NO_START_SERVER = 0x1000;
        /// Exchange the public control-mode text protocol instead of an interactive display.
        const CONTROL = 0x2000;
        /// Use `-CC` control mode with terminal setup and DCS framing over the shared stdin endpoint.
        const CONTROL_CONTROL = 0x4000;
        /// The outer terminal currently reports that it has focus.
        const FOCUSED = 0x8000;
        /// The client supports UTF-8 terminal input and output.
        const UTF8 = 0x10000;
        /// Exclude this client's dimensions when choosing shared window sizes.
        const IGNORE_SIZE = 0x20000;
        /// The initial identify message sequence has completed.
        const IDENTIFIED = 0x40000;
        /// Force status generation for the next redraw, then consume the request.
        const STATUS_FORCE = 0x80000;
        /// A first mouse click is awaiting a possible second click before its deadline.
        const DOUBLE_CLICK = 0x100000;
        /// A second mouse click is awaiting a possible third click before its deadline.
        const TRIPLE_CLICK = 0x200000;
        /// Whole-client dimensions changed and need resize processing.
        const SIZE_CHANGED = 0x400000;
        /// Status is effectively suppressed, independently of the configured status option.
        const STATUS_OFF = 0x800000;
        /// Repaint the status line even when its recomputed contents compare equal.
        const REDRAW_STATUS_ALWAYS = 0x1000000;
        /// Suppress pane-output delivery to a control client.
        const CONTROL_NO_OUTPUT = 0x4000000;
        /// The selected server socket is in the default socket directory.
        const DEFAULT_SOCKET = 0x8000000;
        /// The requested operation may start a server if none is running.
        const START_SERVER = 0x10000000;
        /// The client's menu overlay needs repainting.
        const REDRAW_MENU = 0x20000000;
        /// Keep the server in the foreground instead of forking, as requested by `-D`.
        const NO_FORK = 0x40000000;
        /// Pane scrollbars need repainting independently of pane contents.
        const REDRAW_SCROLLBARS = 0x80000000;
        /// Pause overdue control-mode pane output at the configured age instead of disconnecting.
        const CONTROL_PAUSE_AFTER = 0x100000000;
        /// Wait for an input line after sending the control client's `%exit` message.
        const CONTROL_WAIT_EXIT = 0x200000000;
        /// A control client's per-window size override needs resize processing.
        const WINDOW_SIZE_CHANGED = 0x400000000;
        /// Include floating-pane information in the control client's extended layout representation.
        const CONTROL_NEW_LAYOUTS = 0x800000000;
        /// Input is currently inside a bracketed-paste sequence.
        const BRACKET_PASTING = 0x1000000000;
        /// Rapid input is currently classified as a paste by the timing heuristic.
        const ASSUME_PASTING = 0x2000000000;
        /// The client acknowledges file writes, so completion waits for its acknowledgement.
        const WRITE_ACK = 0x4000000000;
        /// Prefer a fallback session over detaching when the current session is destroyed.
        const NO_DETACH_ON_DESTROY = 0x8000000000;
        /// Drop future control replies after the reply-buffer budget has been exceeded.
        const CONTROL_DISCARD = 0x10000000000;

        /// Combined window, status, border and menu redraw requests, excluding scrollbar-only requests.
        const ALL_REDRAW = Self::REDRAW_WINDOW.bits()
            | Self::REDRAW_STATUS.bits()
            | Self::REDRAW_STATUS_ALWAYS.bits()
            | Self::REDRAW_BORDERS.bits()
            | Self::REDRAW_MENU.bits();
        /// States that exclude the client from work requiring an active attachment.
        const UNATTACHED = Self::DEAD.bits() | Self::SUSPENDED.bits() | Self::EXIT.bits();
        /// States that prevent sending another detach request.
        const NO_DETACH = Self::DEAD.bits() | Self::EXIT.bits();
        /// Lifecycle states whose dimensions do not participate in window-size selection.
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
