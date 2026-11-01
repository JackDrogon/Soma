bitflags::bitflags! {
    /// Request policy bits mirroring tmux's `SPAWN_*` flags.
    /// These control replacement, selection, placement, notification, and empty panes;
    /// the caller must combine them consistently with its target and prepared layout cell.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SpawnFlags: u32 {
        /// Allows replacement of an occupied target or a running process (`SPAWN_KILL`).
        const KILL = 0x1;
        /// Leaves the new window or pane unselected (`SPAWN_DETACHED`).
        const DETACHED = 0x2;
        /// Reuses an existing target instead of allocating a new one (`SPAWN_RESPAWN`).
        const RESPAWN = 0x4;
        /// Places the new pane before the placement anchor (`SPAWN_BEFORE`).
        const BEFORE = 0x8;
        /// Suppresses spawn notifications for caller-controlled publication (`SPAWN_NONOTIFY`).
        const NONOTIFY = 0x10;
        /// Uses the full window rather than only the target pane for a split (`SPAWN_FULLSIZE`).
        const FULLSIZE = 0x20;
        /// Creates an empty pane without starting a child process (`SPAWN_EMPTY`).
        const EMPTY = 0x40;
        /// Requests zoom handling for the newly spawned pane (`SPAWN_ZOOM`).
        const ZOOM = 0x80;
        /// Creates a floating pane outside the tiled layout (`SPAWN_FLOATING`).
        const FLOATING = 0x100;
        /// Splits along the horizontal axis, placing panes side by side (`SPAWN_HORIZONTAL`).
        const HORIZONTAL = 0x200;
        /// Applies split-request rules when deriving floating-pane geometry (`SPAWN_SPLIT`).
        const SPLIT = 0x400;
        /// Makes the floating pane the window's modal input target (`SPAWN_MODAL`).
        const MODAL = 0x800;
        /// Keeps a floating pane visible above a zoomed tiled pane (`SPAWN_FLOATOVERZOOM`).
        const FLOATOVERZOOM = 0x1000;
    }
}
