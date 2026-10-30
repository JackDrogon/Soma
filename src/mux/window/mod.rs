mod appearance;
mod flags;
mod layout_types;
mod pane;
pub mod visible;
mod win_link;
mod win_links_mut;
mod window;
mod window_registry;
mod window_registry_mut;
mod windows;

mod links;
mod pane_close_set;
mod pane_records;
mod pane_records_mut;
mod panes;
pub mod pipe_command_request;
mod window_close_set;
mod window_pending_lifecycle;

pub use crate::emulator::screen::Screen;
pub use crate::kernel::key::Key;

pub(crate) use appearance::pane_border_lines;
pub use appearance::{PaneStatus, ScrollbarMode, ScrollbarPosition, default_cursor_value};
pub use flags::WindowFlags;
pub use flags::{PaneFlags, WinLinkFlags};
pub use layout_types::{LayoutCellKind, LayoutGeometry, LayoutTree};
pub use links::CurrentLinkChange;
pub use links::{WinLinkMap, WinLinkStack};
pub use pane::Pane;
pub use pane::{PaneClientFacts, PaneScrollbarMode, PaneScrollbarModes};
pub use pane_close_set::PaneCloseAction;
pub use pane_close_set::PaneLifecycleResult;
pub(crate) use pane_records_mut::PaneRecordsMut;
pub use panes::commit_pane_resize;
pub use panes::window_pane_request_server_destroy;
pub use panes::{PaneLifecycleCompletion, PaneResizeFacts, Panes};
pub use visible::VisibleRange;
pub use win_link::WinLink;
pub use win_links_mut::WinLinksMut;
pub(crate) use window::CoordinateTarget;
pub use window::Direction;
pub use window::{WINDOW_MAXIMUM, WINDOW_MINIMUM, Window};
pub use window_pending_lifecycle::WindowLifecycleStep;
pub use window_registry::WindowRegistry;
pub use window_registry_mut::WindowRegistryMut;
pub use windows::Windows;
pub use windows::parse_window_name;

/// Default pixels per terminal cell on the horizontal axis when no size is reported.
pub const DEFAULT_XPIXEL: i32 = 16;
/// Default pixels per terminal cell on the vertical axis when no size is reported.
pub const DEFAULT_YPIXEL: i32 = 32;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const WINDOW_PANE_COPY_MODE: i32 = 1;
pub const WINDOW_PANE_VIEW_MODE: i32 = 2;
pub const MIN_PANE_SIZE: u32 = 1;
pub const MAX_PANE_SIZE: u32 = 10000;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub mod pane {
        pub use super::super::pane::test_hooks::{
            action, advance_lifecycle, enqueue_lifecycle, pending_lifecycle, pending_lifecycle_mut,
            queue_resize, restore_close, take_close, take_queued,
        };
    }
    pub mod pane_close_set {
        pub use super::super::pane_close_set::test_hooks::{failure_reported, pane, started};
    }
    pub mod pane_records_mut {
        pub use super::super::pane_records_mut::test_hooks::insert_pane_order;
    }
    pub mod window {
        pub use super::super::window::test_hooks::{
            pending_lifecycle, pending_lifecycle_mut, start_pending_lifecycle,
        };
    }
    pub mod window_pending_lifecycle {
        pub use super::super::window_pending_lifecycle::WindowQueuedAction;
        pub use super::super::window_pending_lifecycle::test_hooks::{enqueue, has_respawn, new, next_action};
    }
    pub mod window_registry {
        pub use super::super::window_registry::test_hooks::window_references;
    }
}
