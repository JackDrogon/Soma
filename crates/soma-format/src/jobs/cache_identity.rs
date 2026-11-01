use soma_kernel::model_key::ClientKey;
use soma_kernel::mux_id::WindowId;
use soma_kernel::pane_id::PaneId;

/// Namespace for format-job caching by owner, tag, and command bytes.
/// A client scope is a non-owning generational identity; role jobs have no client owner.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum FormatJobScope {
    Client(ClientKey),
    Role,
}

/// The object whose format jobs a tree shares: job cache entries are keyed by this tag and the command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormatTag {
    /// Shares jobs without a window or pane tag within the same owner scope.
    #[default]
    None,
    /// Separates jobs for this window from other objects in the same owner scope.
    Window(WindowId),
    /// Separates jobs for this pane from other objects in the same owner scope.
    Pane(PaneId),
}
