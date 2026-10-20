use crate::mux::alerts::AlertFlags;

bitflags::bitflags! {
    /// Pane state bits matching the fixed tmux pane flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct PaneFlags: i32 {
        const FOCUSED = 0x4;
        const VISITED = 0x8;
        const ZOOMED = 0x10;
        const NEWSTATUS = 0x20;
        const INPUTOFF = 0x40;
        const CHANGED = 0x80;
        const EXITED = 0x100;
        const STATUSREADY = 0x200;
        const STATUSDRAWN = 0x400;
        const EMPTY = 0x800;
        const UNSEENCHANGES = 0x4000;
        const DESTROYED = 0x10000;
        const ACTIVITY = 0x40000;
        const CLOSEONCLICK = 0x80000;
        const CAPTUREALLKEYS = 0x100000;
        const FLOATOVERZOOM = 0x200000;
        const CLOSEONCANCEL = 0x400000;
    }
}

bitflags::bitflags! {
    /// Window state bits matching the fixed tmux flags, including the combined alert mask.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WindowFlags: i32 {
        const BELL = 0x1;
        const ACTIVITY = 0x2;
        const SILENCE = 0x4;
        const ZOOMED = 0x8;
        const WASZOOMED = 0x10;
        const RESIZE = 0x20;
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
        const BELL = 0x1;
        const ACTIVITY = 0x2;
        const SILENCE = 0x4;
        const VISITED = 0x8;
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
