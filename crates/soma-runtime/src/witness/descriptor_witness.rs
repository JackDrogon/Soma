#[cfg(soma_internal_resource_probe)]
use super::lifetime::Lifetime;
#[cfg(soma_internal_resource_probe)]
use super::lifetime::Tracked;

/// The witnesses a descriptor carrier holds.
#[cfg(soma_internal_resource_probe)]
pub(super) struct DescriptorWitness {
    _descriptor: Lifetime,
    /// A Tokio socket registers with the reactor when it is built and stays
    /// registered for as long as it exists. A raw descriptor does not, so this
    /// is `None` rather than a fabricated registration.
    _registration: Option<Lifetime>,
}

/// Zero-sized descriptor/registration witness; the descriptor carrier still owns the actual resource.
#[cfg(not(soma_internal_resource_probe))]
pub(super) struct DescriptorWitness;

impl DescriptorWitness {
    /// Witness one owned descriptor without fabricating a reactor registration.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn owned() -> Self {
        Self {
            _descriptor: Lifetime::begin(Tracked::Descriptor),
            _registration: None,
        }
    }

    /// Creates an empty witness; the carrier, not this marker, still owns the raw descriptor.
    #[cfg(not(soma_internal_resource_probe))]
    pub(super) fn owned() -> Self {
        Self
    }

    /// Witness a descriptor whose owning native socket also owns a registration until drop.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn registered() -> Self {
        Self {
            _descriptor: Lifetime::begin(Tracked::Descriptor),
            _registration: Some(Lifetime::begin(Tracked::Registration)),
        }
    }

    /// Creates an empty witness for a carrier whose native socket already owns its registration.
    #[cfg(not(soma_internal_resource_probe))]
    pub(super) fn registered() -> Self {
        Self
    }
}
