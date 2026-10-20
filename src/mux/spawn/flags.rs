bitflags::bitflags! {
    /// Request policy bits mirroring tmux's `SPAWN_*` flags.
    /// These control replacement, selection, placement, notification, and empty panes;
    /// the caller must combine them consistently with its target and prepared layout cell.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SpawnFlags: u32 {
        const KILL = 0x1;
        const DETACHED = 0x2;
        const RESPAWN = 0x4;
        const BEFORE = 0x8;
        const NONOTIFY = 0x10;
        const FULLSIZE = 0x20;
        const EMPTY = 0x40;
        const ZOOM = 0x80;
        const FLOATING = 0x100;
        const HORIZONTAL = 0x200;
        const SPLIT = 0x400;
        const MODAL = 0x800;
        const FLOATOVERZOOM = 0x1000;
    }
}
