use crate::kernel::model_key::ClientKey;
use crate::kernel::mux_id::WindowId;
use crate::kernel::pane_id::PaneId;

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
    #[default]
    None,
    Window(WindowId),
    Pane(PaneId),
}
