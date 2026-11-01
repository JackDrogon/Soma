use crate::alerts::AlertFlags;

bitflags::bitflags! {
    /// Pane state bits matching the fixed tmux pane flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct PaneFlags: i32 {
        /// Records the last focused state reported to the application (`PANE_FOCUSED`).
        const FOCUSED = 0x4;
        /// Tracks pane history membership or temporary layout traversal (`PANE_VISITED`).
        const VISITED = 0x8;
        /// Identifies the pane currently enlarged by window zoom (`PANE_ZOOMED`).
        const ZOOMED = 0x10;
        /// Requires the pane-border status contents to be refreshed (`PANE_NEWSTATUS`).
        const NEWSTATUS = 0x20;
        /// Disables application input to this pane (`PANE_INPUTOFF`).
        const INPUTOFF = 0x40;
        /// Records changes pending pane-name or presentation processing (`PANE_CHANGED`).
        const CHANGED = 0x80;
        /// Records that the pane's process or endpoint has exited (`PANE_EXITED`).
        const EXITED = 0x100;
        /// Records that child exit status is available (`PANE_STATUSREADY`).
        const STATUSREADY = 0x200;
        /// Records that the remain-on-exit status has been drawn (`PANE_STATUSDRAWN`).
        const STATUSDRAWN = 0x400;
        /// Identifies a pane created without a child process (`PANE_EMPTY`).
        const EMPTY = 0x800;
        /// Records output changes hidden while a pane mode is active (`PANE_UNSEENCHANGES`).
        const UNSEENCHANGES = 0x4000;
        /// Marks semantic destruction before retained storage is reclaimed (`PANE_DESTROYED`).
        const DESTROYED = 0x10000;
        /// Records input activity already noticed in the current processing interval (`PANE_ACTIVITY`).
        const ACTIVITY = 0x40000;
        /// Closes a modal pane when the user clicks outside it (`PANE_CLOSEONCLICK`).
        const CLOSEONCLICK = 0x80000;
        /// Sends eligible keys directly to the application before key bindings (`PANE_CAPTUREALLKEYS`).
        const CAPTUREALLKEYS = 0x100000;
        /// Keeps a floating pane above a zoomed pane (`PANE_FLOATOVERZOOM`).
        const FLOATOVERZOOM = 0x200000;
        /// Closes a modal pane on Escape or Control-C (`PANE_CLOSEONCANCEL`).
        const CLOSEONCANCEL = 0x400000;
    }
}

bitflags::bitflags! {
    /// Window state bits matching the fixed tmux flags, including the combined alert mask.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WindowFlags: i32 {
        /// Records a window bell awaiting alert handling (`WINDOW_BELL`).
        const BELL = 0x1;
        /// Records window activity awaiting alert handling (`WINDOW_ACTIVITY`).
        const ACTIVITY = 0x2;
        /// Records an expired silence interval awaiting alert handling (`WINDOW_SILENCE`).
        const SILENCE = 0x4;
        /// Indicates an active zoom layout (`WINDOW_ZOOMED`).
        const ZOOMED = 0x8;
        /// Remembers zoom state for restoration after a temporary unzoom (`WINDOW_WASZOOMED`).
        const WASZOOMED = 0x10;
        /// Marks a pending window resize (`WINDOW_RESIZE`).
        const RESIZE = 0x20;
        /// Combines bell, activity and silence without geometry flags (`WINDOW_ALERTFLAGS`).
        const ALERTFLAGS = Self::BELL.bits() | Self::ACTIVITY.bits() | Self::SILENCE.bits();
    }
}

impl From<AlertFlags> for WindowFlags {
    /// Converts queued alerts to window-local bits without importing zoom or resize state.
    fn from(alerts: AlertFlags) -> Self {
        let mut flags = Self::empty();
        flags.set(Self::BELL, alerts.contains(AlertFlags::BELL));
        flags.set(Self::ACTIVITY, alerts.contains(AlertFlags::ACTIVITY));
        flags.set(Self::SILENCE, alerts.contains(AlertFlags::SILENCE));
        flags
    }
}

bitflags::bitflags! {
    /// Per-link alerts and history membership, matching the fixed tmux flag bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WinLinkFlags: i32 {
        /// Records a bell alert for this session's window link (`WINLINK_BELL`).
        const BELL = 0x1;
        /// Records an activity alert for this session's window link (`WINLINK_ACTIVITY`).
        const ACTIVITY = 0x2;
        /// Records a silence alert for this session's window link (`WINLINK_SILENCE`).
        const SILENCE = 0x4;
        /// Marks membership in the session's most-recently-used history (`WINLINK_VISITED`).
        const VISITED = 0x8;
        /// Combines per-link alerts without history membership (`WINLINK_ALERTFLAGS`).
        const ALERTS = Self::BELL.bits() | Self::ACTIVITY.bits() | Self::SILENCE.bits();
    }
}

impl From<AlertFlags> for WinLinkFlags {
    /// Copies only alert bits into link-local state; history membership is not inherited.
    fn from(alerts: AlertFlags) -> Self {
        let mut flags = Self::empty();
        flags.set(Self::BELL, alerts.contains(AlertFlags::BELL));
        flags.set(Self::ACTIVITY, alerts.contains(AlertFlags::ACTIVITY));
        flags.set(Self::SILENCE, alerts.contains(AlertFlags::SILENCE));
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::{WinLinkFlags, WindowFlags};

    /// Given the fixed tmux bit assignments, when inspected, then every state bit and alert mask is unchanged.
    #[test]
    fn bits_match_the_fixed_tmux_window_flags() {
        // Given / When / Then
        assert_eq!(WindowFlags::BELL.bits(), 0x1, "bell");
        assert_eq!(WindowFlags::ACTIVITY.bits(), 0x2, "activity");
        assert_eq!(WindowFlags::SILENCE.bits(), 0x4, "silence");
        assert_eq!(WindowFlags::ZOOMED.bits(), 0x8, "zoomed");
        assert_eq!(WindowFlags::WASZOOMED.bits(), 0x10, "was zoomed");
        assert_eq!(WindowFlags::RESIZE.bits(), 0x20, "resize");
        assert_eq!(WindowFlags::ALERTFLAGS.bits(), 0x7, "combined alert mask");
    }

    /// Given the fixed tmux flags, when inspected, then alerts and visits occupy their original bits.
    #[test]
    fn bits_match_the_fixed_constants() {
        // Given / When / Then
        assert_eq!(
            (
                WinLinkFlags::BELL.bits(),
                WinLinkFlags::ACTIVITY.bits(),
                WinLinkFlags::SILENCE.bits(),
                WinLinkFlags::VISITED.bits()
            ),
            (1, 2, 4, 8)
        );
        assert_eq!(WinLinkFlags::ALERTS.bits(), 7, "alert mask excludes visits");
        assert_eq!(WinLinkFlags::BELL.bits(), 1, "bell bit");
        assert_eq!(WinLinkFlags::ACTIVITY.bits(), 2, "activity bit");
        assert_eq!(WinLinkFlags::SILENCE.bits(), 4, "silence bit");
        assert_eq!(WinLinkFlags::VISITED.bits(), 8, "visited bit");
        assert_eq!(WinLinkFlags::ALERTS.bits(), 7, "alert mask");
    }
}
