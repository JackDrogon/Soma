use std::os::fd::OwnedFd;

use soma_runtime::witness::descriptor::Descriptor;

/// The one descriptor retained from a `recvmsg` batch, available to the first complete marked header.
/// An unclaimed descriptor is closed when this batch is dropped, even if the codec holds a split header.
#[derive(Debug)]
pub(crate) struct ReceivedDescriptors {
    descriptor: Option<Descriptor<OwnedFd>>,
}

impl ReceivedDescriptors {
    /// Keep the one descriptor a frame can bind and close the rest, which is
    /// the existing wire behavior. The surplus descriptors are dropped as
    /// carriers, so each one is counted from the moment the role acquired it
    /// until this close, instead of disappearing untracked.
    /// Port of the SCM_RIGHTS selection in `msgbuf_read()`.
    pub(crate) fn new(descriptors: impl IntoIterator<Item = Descriptor<OwnedFd>>) -> Self {
        let mut descriptors = descriptors.into_iter();
        let descriptor = descriptors.next();
        drop(descriptors);
        Self {
            descriptor,
        }
    }

    /// Transfers the batch's descriptor, witness intact, after a marked header passes length validation.
    pub(super) fn take(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor
            .take()
    }
}
