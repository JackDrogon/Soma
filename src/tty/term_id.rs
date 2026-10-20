/// A terminal's entry in its role's `show-messages -T` list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TermId(u64);

impl TermId {
    /// Wraps the diagnostic serial issued by the role's terminal list.
    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Role-local diagnostic serial, not a descriptor or a model-registry key.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}
