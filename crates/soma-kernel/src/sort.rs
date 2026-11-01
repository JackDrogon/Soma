use std::cmp::{Ordering, Reverse};

use bstr::BString;
use jiff::Timestamp;

/// Shared sort selector for choose modes and object lists; `SORT_END` disables sorting or ends a cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortOrder(u32);
impl SortOrder {
    /// Orders objects by their activity metadata rather than their names.
    pub const SORT_ACTIVITY: Self = Self(0);
    /// Orders objects by creation time or creation sequence.
    pub const SORT_CREATION: Self = Self(1);
    /// Orders objects by their numeric index, identifier or key code.
    pub const SORT_INDEX: Self = Self(2);
    /// Groups key bindings by their modifier bits before comparing key codes.
    pub const SORT_MODIFIER: Self = Self(3);
    /// Orders objects by their name or pane title bytes.
    pub const SORT_NAME: Self = Self(4);
    /// Preserves input order, or reverses it when the reverse flag is set.
    pub const SORT_ORDER: Self = Self(5);
    /// Orders objects by the size metric defined by their owning context.
    pub const SORT_SIZE: Self = Self(6);
    /// Orders panes by their stacking index within a window.
    pub const SORT_Z: Self = Self(7);
    /// Disables sorting and terminates a mode's selectable order sequence.
    pub const SORT_END: Self = Self(8);

    /// The fixed user-visible spelling; the end sentinel has no name.
    pub fn name(self) -> Option<&'static str> {
        ["activity", "creation", "index", "modifier", "name", "order", "size", "z"]
            .get(self.0 as usize)
            .copied()
    }
}

/// Primary comparison value selected by an object's sort policy.
/// Activity sorts newest first; extents compare width then height, not area.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Primary {
    /// No primary metric applies, so name bytes determine the rank.
    Empty,
    /// A signed numeric index compared in ascending order.
    I32(i32),
    /// An unsigned identifier, counter or size compared in ascending order.
    U32(u32),
    /// A creation timestamp compared oldest first.
    Created(Timestamp),
    /// An activity timestamp compared newest first before optional reversal.
    Activity(Reverse<Timestamp>),
    /// Terminal dimensions in cells, compared by width and then height.
    Extent(u32, u32),
}

/// Owned snapshot rank: the selected primary value, then raw name bytes for deterministic ties.
pub type Rank = (Primary, BString);

/// A mode's active ordering, reverse flag and borrowed static order cycle.
/// Nonzero `reversed` requests descending order; the cycle may end with `SORT_END`.
#[derive(Copy, Clone)]
pub struct SortCriteria {
    order: SortOrder,
    reversed: i32,
    order_seq: &'static [SortOrder],
}

impl SortCriteria {
    /// Keeps the selected order, direction and borrowed cycle as supplied.
    pub fn new(order: SortOrder, reversed: i32, order_seq: &'static [SortOrder]) -> Self {
        Self {
            order,
            reversed,
            order_seq,
        }
    }

    /// Returns the selected ordering without advancing its cycle.
    pub fn order(&self) -> SortOrder {
        self.order
    }

    /// Replaces the selected ordering without changing its direction or cycle.
    pub fn set_order(&mut self, order: SortOrder) {
        self.order = order;
    }

    /// Returns the direction flag; any nonzero value requests descending order.
    pub fn reversed(&self) -> i32 {
        self.reversed
    }

    /// Replaces the direction flag without changing the selected order.
    pub fn set_reversed(&mut self, reversed: i32) {
        self.reversed = reversed;
    }

    /// Returns the retained static cycle independently of this criteria borrow.
    pub fn order_seq(&self) -> &'static [SortOrder] {
        self.order_seq
    }

    /// Replaces the borrowed cycle without defaulting the selected ordering.
    pub fn set_order_seq(&mut self, order_seq: &'static [SortOrder]) {
        self.order_seq = order_seq;
    }

    /// Installs a mode's order cycle, defaulting an unspecified order to its first entry.
    /// The sequence must contain a first entry when the current order is `SORT_END`.
    pub fn set_order_sequence(&mut self, sequence: &'static [SortOrder]) {
        self.order_seq = sequence;
        if self.order == SortOrder::SORT_END {
            self.order = sequence[0];
        }
    }

    /// Advances the order cycle without changing its direction.
    pub fn next_order(&mut self) {
        let sequence = self.order_seq;
        if sequence.is_empty() {
            return;
        }
        let end = sequence
            .iter()
            .position(|order| *order == SortOrder::SORT_END)
            .unwrap_or(sequence.len());
        let next = match sequence[..end]
            .iter()
            .position(|order| *order == self.order)
        {
            Some(index) if index + 1 < end => index + 1,
            _ => 0,
        };
        self.order = sequence[next];
    }
}

/// Sorts owned ranks after their source borrow ends, using the same ordering for models and clients.
/// Returns keys without retaining comparison values; reversal and disabled/input-order criteria
/// follow `sort_qsort()` without reading or reordering the source objects.
pub fn keys_from_ranks<K: Copy>(mut ranked: Vec<(K, Rank)>, criteria: &SortCriteria) -> Vec<K> {
    sort_qsort(&mut ranked, criteria, |left, right, criteria| {
        let rank = &left.1;
        let order = rank.cmp(&right.1);
        if criteria.reversed != 0 { order.reverse() } else { order }
    });
    let mut keys = Vec::with_capacity(ranked.len());
    for (key, _) in ranked {
        keys.push(key);
    }
    keys
}

/// Reorders a snapshot with the fixed glibc merge procedure used by the tmux baseline.
/// `SORT_END` leaves it untouched; `SORT_ORDER` only reverses input order when requested.
/// Other orders delegate direction and tie-breaking to `compare`, which may be non-total.
pub fn sort_qsort<T: Clone>(
    entries: &mut [T],
    criteria: &SortCriteria,
    mut compare: impl FnMut(&T, &T, &SortCriteria) -> Ordering,
) {
    if entries.len() < 2 || criteria.order == SortOrder::SORT_END {
        return;
    }
    if criteria.order == SortOrder::SORT_ORDER {
        if criteria.reversed != 0 {
            entries.reverse();
        }
    } else {
        glibc_merge_sort(entries, &mut |a, b| compare(a, b, criteria));
    }
}

/// The order glibc's qsort gives (msort_with_tmp, glibc 2.39+): split at n / 2, sort both
/// halves, then merge taking the left entry unless it compares greater. Equal to a stable sort
/// for a total order, but C tmux's key binding comparator is not one, so its list order
/// depends on this exact procedure.
fn glibc_merge_sort<T: Clone>(entries: &mut [T], compare: &mut impl FnMut(&T, &T) -> Ordering) {
    if entries.len() < 2 {
        return;
    }
    let (left, right) = entries.split_at_mut(entries.len() / 2);
    glibc_merge_sort(left, compare);
    glibc_merge_sort(right, compare);

    let mut merged = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if compare(&left[i], &right[j]) == Ordering::Greater {
            merged.push(right[j].clone());
            j += 1;
        } else {
            merged.push(left[i].clone());
            i += 1;
        }
    }
    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    entries.clone_from_slice(&merged);
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::{SortCriteria, SortOrder, glibc_merge_sort, sort_qsort};

    mod orders {
        use super::{SortCriteria, SortOrder, sort_qsort};

        /// Given an unterminated sequence, when advanced past its last entry, then it returns to the first.
        #[test]
        fn cycling_without_a_sentinel_preserves_reverse_policy() {
            // Given
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_SIZE,
                reversed: 1,
                order_seq: &[SortOrder::SORT_NAME, SortOrder::SORT_SIZE],
            };
            // When
            criteria.next_order();
            // Then
            assert_eq!(criteria.order, SortOrder::SORT_NAME);
            assert_eq!(criteria.reversed, 1, "cycling does not change direction");
        }

        /// Given input-order sorting, when reversed or disabled, then only the reverse policy changes entries.
        #[test]
        fn input_order_and_end_sentinel_do_not_compare_entries() {
            // Given
            let mut entries = [3, 1, 2];
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_ORDER,
                reversed: 1,
                order_seq: &[],
            };
            // When
            sort_qsort(&mut entries, &criteria, |_, _, _| panic!("input order must not compare"));
            // Then
            assert_eq!(entries, [2, 1, 3]);
            // When
            criteria.order = SortOrder::SORT_END;
            sort_qsort(&mut entries, &criteria, |_, _, _| panic!("disabled sort must not compare"));
            // Then
            assert_eq!(entries, [2, 1, 3]);
        }

        /// Given a sentinel-terminated sequence, when advanced, then the last and unknown order wrap first.
        #[test]
        fn cycling_wraps_and_empty_sequences_do_not_change_order() {
            // Given
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_END,
                reversed: 0,
                order_seq: &[SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_END],
            };
            for expected in [SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_NAME] {
                // When
                criteria.next_order();
                // Then
                assert_eq!(criteria.order, expected);
            }
            criteria.order_seq = &[];
            criteria.next_order();
            assert_eq!(criteria.order, SortOrder::SORT_NAME);
        }
    }

    #[test]
    fn equal_sort_keys_keep_input_order() {
        let mut entries = [(2, 0), (1, 1), (2, 2)];
        let criteria = SortCriteria {
            order: SortOrder::SORT_NAME,
            reversed: 0,
            order_seq: &[],
        };
        sort_qsort(&mut entries, &criteria, |a, b, _| {
            a.0.cmp(&b.0)
        });
        let ids: Vec<_> = entries
            .iter()
            .map(|entry| entry.1)
            .collect();
        assert_eq!(ids, [1, 0, 2]);
    }

    #[test]
    fn a_comparator_that_always_says_greater_reverses_like_glibc_qsort() {
        // C tmux's key binding comparator answers "greater" for any two bindings in
        // the same table; glibc's merge then always takes the right half first.
        let mut entries: Vec<u32> = (0..7).collect();
        glibc_merge_sort(&mut entries, &mut |_, _| Ordering::Greater);
        assert_eq!(entries, [6, 5, 4, 3, 2, 1, 0]);
    }
}
