use soma_id::model_key::ClientKey;

/// Registry identity of the owner whose endpoint was serviced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EndpointOwner {
    Control(ClientKey),
}
