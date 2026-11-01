use bstr::BString;

/// One list value a callback joins item by item in a reusable scratch buffer.
pub(super) struct JoinedValue {
    joined: Vec<u8>,
}

impl JoinedValue {
    /// Starts an owned scratch list with no items or separators.
    pub(super) fn new() -> Self {
        Self {
            joined: Vec::new(),
        }
    }

    /// Reserves once for all pieces of an item before appending them in order.
    pub(super) fn append(&mut self, pieces: &[&[u8]]) {
        let appended: usize = pieces
            .iter()
            .map(|piece| piece.len())
            .sum();
        self.joined
            .reserve(appended);
        for piece in pieces {
            self.joined
                .extend_from_slice(piece);
        }
    }

    /// Transfers the assembled bytes without removing a separator or applying C-string truncation.
    pub(super) fn into_value(self) -> BString {
        self.joined
            .into()
    }

    /// The joined value with its trailing separator replaced by the terminator,
    /// C's overwrite of the separator it had appended after the last item.
    ///
    /// Only for a non-empty walk, which the empty list's own value covers.
    pub(super) fn into_value_over_trailing_separator(mut self) -> BString {
        self.joined
            .pop();
        self.into_value()
    }
}

#[cfg(test)]
mod tests {
    use super::JoinedValue;

    /// Given a growing list, when its trailing separator is removed, then all items stay in order.
    #[test]
    fn joined_items_survive_repeated_growth() {
        // Given
        let mut joined = JoinedValue::new();
        let mut expected = Vec::new();
        // When
        for _ in 0..2049 {
            joined.append(&[b"\xff", b","]);
            expected.extend_from_slice(b"\xff,");
        }
        expected.pop();
        // Then
        assert_eq!(
            joined
                .into_value_over_trailing_separator()
                .as_slice(),
            expected
        );
    }
}
