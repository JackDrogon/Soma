use crate::runtime::witness::Payload;

/// Bytes on their way from a task to the owner that will keep them.
///
/// Read payload crosses the driver's event channels as a plain owned buffer
/// that no credit and no channel capacity describes, so the only honest way to
/// count it is to attach a witness to the buffer itself. Payload discarded
/// with a closed channel then stops counting on its own, instead of relying on
/// a consumer to remember to say so.
pub struct TransitBytes {
    bytes: Vec<u8>,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    witness: Payload,
}

impl TransitBytes {
    /// Take ownership of a read buffer and witness its length and allocation until the carrier drops.
    pub fn hold(bytes: Vec<u8>) -> Self {
        Self {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
        }
    }
}

impl std::ops::Deref for TransitBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::fmt::Debug for TransitBytes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.bytes
            .fmt(formatter)
    }
}
