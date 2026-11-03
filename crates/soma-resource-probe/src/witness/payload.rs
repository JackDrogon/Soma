#[cfg(soma_internal_resource_probe)]
use super::ledger::LEDGER;

/// A witness for bytes an owner still holds, together with the storage backing
/// them.
///
/// The two are separate because committing a short read shortens the payload
/// without returning the allocation, and the gate has to see both.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::census::resource_census::ResourceCensus;
/// use soma_resource_probe::witness::payload::Payload;
///
/// let witness = Payload::hold(3, 16);
/// let held = ResourceCensus::new(&[]).finish();
/// assert_eq!(held.payload_bytes, 3);
/// assert_eq!(held.payload_storage, 16);
/// drop(witness);
/// let released = ResourceCensus::new(&[]).finish();
/// assert_eq!(released.payload_bytes, 0);
/// assert_eq!(released.payload_storage, 0);
/// assert_eq!(released.faults, 0);
/// ```
#[cfg(soma_internal_resource_probe)]
#[derive(Debug)]
pub struct Payload {
    bytes: usize,
    storage: usize,
}

/// Zero-sized payload witness; ordinary builds retain no diagnostic byte/storage totals.
///
/// # Examples
///
/// ```
/// use soma_resource_probe::witness::payload::Payload;
///
/// assert_eq!(size_of::<Payload>(), 0);
/// ```
#[cfg(not(soma_internal_resource_probe))]
#[derive(Debug)]
pub struct Payload(());

impl Payload {
    /// Count payload bytes and backing capacity independently without owning the allocation itself.
    /// The carrier must keep the witness with the buffer and reshape it when that buffer changes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// let mut bytes = Vec::with_capacity(16);
    /// bytes.extend_from_slice(b"raw");
    /// let witness = Payload::hold(bytes.len(), bytes.capacity());
    /// let held = ResourceCensus::new(&[]).finish();
    /// assert_eq!(held.payload_bytes, bytes.len());
    /// assert_eq!(held.payload_storage, bytes.capacity());
    /// drop(witness);
    /// assert_eq!(bytes, b"raw");
    /// assert_eq!(
    ///     ResourceCensus::new(&[])
    ///         .finish()
    ///         .payload_bytes,
    ///     0
    /// );
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn hold(bytes: usize, storage: usize) -> Self {
        LEDGER.with(|ledger| {
            ledger.hold(ledger.payload_bytes(), bytes);
            ledger.hold(ledger.payload_storage(), storage);
        });
        Self {
            bytes,
            storage,
        }
    }

    /// Creates an empty marker; ordinary builds leave buffer ownership and byte accounting to the carrier.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// let bytes = b"frame".to_vec();
    /// let witness = Payload::hold(bytes.len(), bytes.capacity());
    /// assert_eq!(std::mem::size_of_val(&witness), 0);
    /// assert_eq!(bytes, b"frame");
    /// ```
    #[cfg(not(soma_internal_resource_probe))]
    pub fn hold(_bytes: usize, _storage: usize) -> Self {
        Self(())
    }

    /// A witness for an allocation whose bytes another owner already counts.
    ///
    /// A TTY owner knows how many submitted bytes are still unwritten but not
    /// which buffer they sit in, so it reports them as unbacked payload. The
    /// task holding that buffer supplies the missing half. Counting the bytes
    /// here as well would report one chunk twice.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// let bytes = b"frame".to_vec();
    /// let allocation = bytes.as_ptr();
    /// let witness = Payload::hold_storage(bytes.capacity());
    /// drop(witness);
    /// assert_eq!(bytes.as_ptr(), allocation);
    /// assert_eq!(bytes, b"frame");
    /// ```
    pub fn hold_storage(storage: usize) -> Self {
        Self::hold(0, storage)
    }

    /// Restate what the witness covers after the payload changed shape, such
    /// as a commit that truncates the bytes but keeps the allocation.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::census::resource_census::ResourceCensus;
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// let mut witness = Payload::hold(16, 64);
    /// witness.reshape(3, 64);
    /// let held = ResourceCensus::new(&[]).finish();
    /// assert_eq!(held.payload_bytes, 3);
    /// assert_eq!(held.payload_storage, 64);
    /// assert_eq!(held.faults, 0);
    /// drop(witness);
    /// let released = ResourceCensus::new(&[]).finish();
    /// assert_eq!(released.payload_bytes, 0);
    /// assert_eq!(released.payload_storage, 0);
    /// assert_eq!(released.faults, 0);
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn reshape(&mut self, bytes: usize, storage: usize) {
        LEDGER.with(|ledger| {
            ledger.restate(ledger.payload_bytes(), self.bytes, bytes);
            ledger.restate(ledger.payload_storage(), self.storage, storage);
        });
        self.bytes = bytes;
        self.storage = storage;
    }

    /// Ordinary-build no-op after a buffer changes shape; neither retains nor releases its storage.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource_probe::witness::payload::Payload;
    ///
    /// let mut bytes = b"frame".to_vec();
    /// let capacity = bytes.capacity();
    /// let mut witness = Payload::hold(bytes.len(), capacity);
    /// bytes.truncate(2);
    /// witness.reshape(bytes.len(), bytes.capacity());
    /// assert_eq!(bytes, b"fr");
    /// assert_eq!(bytes.capacity(), capacity);
    /// assert_eq!(std::mem::size_of_val(&witness), 0);
    /// ```
    #[cfg(not(soma_internal_resource_probe))]
    pub fn reshape(&mut self, _bytes: usize, _storage: usize) {}
}

#[cfg(soma_internal_resource_probe)]
impl Drop for Payload {
    /// Release the last recorded byte and storage contributions when the carrier goes away.
    fn drop(&mut self) {
        LEDGER.with(|ledger| {
            ledger.release(ledger.payload_bytes(), self.bytes);
            ledger.release(ledger.payload_storage(), self.storage);
        });
    }
}

#[cfg(not(soma_internal_resource_probe))]
const _: () = assert!(size_of::<Payload>() == 0);

#[cfg(test)]
#[cfg(soma_internal_resource_probe)]
mod tests {
    use super::Payload;
    use crate::witness::ledger::live_counts;

    #[test]
    fn payload_follows_its_carrier_and_a_commit_keeps_the_storage() {
        let baseline = live_counts();
        let mut witness = Payload::hold(64, 64);
        assert_eq!(live_counts().payload_bytes - baseline.payload_bytes, 64);

        witness.reshape(8, 64);
        let held = live_counts();
        assert_eq!(held.payload_bytes - baseline.payload_bytes, 8);
        assert_eq!(held.payload_storage - baseline.payload_storage, 64);

        drop(witness);
        let released = live_counts();
        assert_eq!(released.payload_bytes, baseline.payload_bytes);
        assert_eq!(released.payload_storage, baseline.payload_storage);
        assert_eq!(released.imbalances, baseline.imbalances);
    }

    /// A buffer whose bytes another owner already reports must add its
    /// allocation and nothing else, or one chunk would be counted twice.
    #[test]
    fn a_storage_only_witness_never_recounts_bytes_someone_else_reports() {
        let baseline = live_counts();
        let witness = Payload::hold_storage(4096);
        let held = live_counts();
        assert_eq!(held.payload_bytes, baseline.payload_bytes);
        assert_eq!(held.payload_storage - baseline.payload_storage, 4096);

        drop(witness);
        let released = live_counts();
        assert_eq!(released.payload_storage, baseline.payload_storage);
        assert_eq!(released.imbalances, baseline.imbalances);
    }
}
