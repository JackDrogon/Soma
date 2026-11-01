use std::rc::Rc;

use crate::mode::buffer::buffer_mode_item::BufferModeItem;
use crate::mode::client::client_mode_item::ClientModeItem;
use crate::mode::customize::customize_item::CustomizeItem;
use crate::mode::tree::window_tree_item::WindowTreeItem;

/// Owns the mode-specific value represented by a tree node.
/// Shared buffer/client/customize payloads survive callback snapshots; window-tree
/// payloads are copied registry identities. Each callback must use its mode's variant.
#[derive(Clone)]
pub enum TreeItem {
    /// No mode-specific payload, as for a group heading or empty selection.
    None,
    /// Shared paste-buffer row snapshot retained across callbacks.
    Buffer(Rc<BufferModeItem>),
    /// Shared client row snapshot; registry pin ownership remains with the client mode.
    Client(Rc<ClientModeItem>),
    /// Shared editable-resource snapshot whose weak link does not keep customize mode alive.
    Customize(Rc<CustomizeItem>),
    /// Copied session, window or pane target identity, resolved again when the row is used.
    Tree(WindowTreeItem),
}

impl TreeItem {
    /// Clones the shared buffer row; callers must be dispatching a buffer-mode item.
    pub fn buffer(&self) -> Rc<BufferModeItem> {
        match self {
            Self::Buffer(item) => Rc::clone(item),
            _ => unreachable!("buffer tree item belongs to another mode"),
        }
    }

    /// Clones the shared client row without acquiring another registry pin.
    /// Callers must be dispatching a client-mode item.
    pub fn client(&self) -> Rc<ClientModeItem> {
        match self {
            Self::Client(item) => Rc::clone(item),
            _ => unreachable!("client tree item belongs to another mode"),
        }
    }

    /// Clones a customize row, or returns `None` for an empty selection.
    /// Nonempty items must belong to customize mode.
    pub fn customize(&self) -> Option<Rc<CustomizeItem>> {
        match self {
            Self::Customize(item) => Some(Rc::clone(item)),
            Self::None => None,
            _ => unreachable!("customize tree item belongs to another mode"),
        }
    }

    /// Copies a window-tree target identity; callers must be dispatching tree mode.
    pub fn tree(&self) -> WindowTreeItem {
        match self {
            Self::Tree(item) => *item,
            _ => unreachable!("tree item belongs to another mode"),
        }
    }
}
