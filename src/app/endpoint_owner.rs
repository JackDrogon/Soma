use crate::kernel::model_key::{ClientKey, PaneKey};

/// Registry identity of the owner whose endpoint was serviced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EndpointOwner {
    Pane(PaneKey),
    Pipe(PaneKey),
    Control(ClientKey),
}
