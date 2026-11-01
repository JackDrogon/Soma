use std::{fmt, ops};

use crate::witness::payload::Payload;

/// Bytes on their way from a task to the owner that will keep them.
///
/// Read payload crosses the driver's event channels as a plain owned buffer
/// that no credit and no channel capacity describes, so the only honest way to
/// count it is to attach a witness to the buffer itself. Payload discarded
/// with a closed channel then stops counting on its own, instead of relying on
/// a consumer to remember to say so.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::transit_bytes::TransitBytes;
///
/// let payload = TransitBytes::hold(vec![0, 0xff, b'\n']);
/// assert_eq!(&*payload, &[0, 0xff, b'\n']);
/// assert_eq!(payload.len(), 3);
/// ```
pub struct TransitBytes {
    bytes: Vec<u8>,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    witness: Payload,
}

impl TransitBytes {
    /// Take ownership of a read buffer and witness its length and allocation until the carrier drops.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transit_bytes::TransitBytes;
    ///
    /// let mut buffer = Vec::with_capacity(16);
    /// buffer.extend_from_slice(b"frame");
    /// let allocation = buffer.as_ptr();
    /// let payload = TransitBytes::hold(buffer);
    /// assert_eq!(payload.as_ptr(), allocation);
    /// assert_eq!(&*payload, b"frame");
    /// ```
    pub fn hold(bytes: Vec<u8>) -> Self {
        Self {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
        }
    }
}

impl ops::Deref for TransitBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for TransitBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.bytes
            .fmt(formatter)
    }
}
