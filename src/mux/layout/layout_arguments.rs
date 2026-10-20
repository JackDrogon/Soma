use crate::kernel::error::NumberRefusal;

/// Lazy argument reads and expansion needed to choose pane layout geometry.
///
/// Presence checks do not expand values. Numeric reads expand only the requested flag at the
/// caller's read point, retaining parser refusals and bounds derived from earlier dimensions.
pub trait LayoutArguments {
    /// Reports whether the flag occurred, including occurrences without a value.
    fn has_flag(&self, flag: u8) -> bool;

    /// Expands the last value as a number or percentage of the supplied current dimension.
    fn percentage(
        &self,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> std::result::Result<i64, NumberRefusal>;

    /// Expands the last value as a number within the supplied inclusive bounds.
    fn number(&self, flag: u8, min_value: i64, max_value: i64) -> std::result::Result<i64, NumberRefusal>;
}
