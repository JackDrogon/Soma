use super::KeyBinding;
use crate::kernel::key::Key;
use crate::kernel::sort::{SortCriteria, SortOrder, sort_qsort};
use crate::platform::bytes::c_string_bytes;
use bstr::{BStr, BString};
use jiff::Timestamp;
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// One named key table: its current bindings and the snapshot of the built-in
/// bindings that a reset returns to.
///
/// Tables live in `Rc` allocations so their addresses stay stable. Clients and
/// in-flight dispatches retain a [`super::KeyTableRef`], so a table may outlive its
/// removal from the name map.
/// Mirrors `struct key_table`; current and default maps use flag-free whole key codes.
pub struct KeyTable {
    name: BString,
    /// When a client last switched to this table; `prefix-timeout` counts from it.
    activity_time: Cell<Timestamp>,
    /// Keyed by the whole key code, the order C's tree compared bindings in.
    /// Boxed so a binding keeps its address while the map changes.
    bindings: RefCell<BTreeMap<Key, Box<KeyBinding>>>,
    default_bindings: RefCell<BTreeMap<Key, Box<KeyBinding>>>,
}

impl KeyTable {
    /// Initializes the empty current/default maps from `key_bindings_get_table()`.
    /// The supplied name is already NUL-truncated; activity starts at the Unix epoch.
    pub(super) fn new(name: &[u8]) -> Self {
        KeyTable {
            name: BString::from(name),
            activity_time: Cell::new(Timestamp::UNIX_EPOCH),
            bindings: RefCell::new(BTreeMap::new()),
            default_bindings: RefCell::new(BTreeMap::new()),
        }
    }

    /// The table name as raw bytes.
    #[inline]
    #[must_use]
    pub fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    /// Last client switch time, used by `prefix-timeout`; initially the Unix epoch.
    #[inline]
    #[must_use]
    pub fn activity_time(&self) -> Timestamp {
        self.activity_time
            .get()
    }

    /// Records a client switch time without changing bindings or scheduling a timeout.
    #[inline]
    pub fn set_activity_time(&self, activity_time: Timestamp) {
        self.activity_time
            .set(activity_time);
    }

    /// Tests `key_bindings_remove()`'s condition for removing a table from the name map.
    /// Saved defaults keep a table listed even when all current bindings are gone.
    pub(super) fn is_empty(&self) -> bool {
        self.bindings
            .borrow()
            .is_empty()
            && self
                .default_bindings
                .borrow()
                .is_empty()
    }

    /// Records the current bindings as the defaults a reset returns to. A key
    /// that already has a default keeps it, as C's tree insert did.
    /// Port of the per-table snapshot in `key_bindings_init_done()`; cloned bindings share command lists.
    pub(super) fn save_defaults(&self) {
        let bindings = self
            .bindings
            .borrow();
        let mut default_bindings = self
            .default_bindings
            .borrow_mut();
        for (key, binding) in bindings.iter() {
            default_bindings
                .entry(*key)
                .or_insert_with(|| binding.clone());
        }
    }

    /// Clones the current binding so no table borrow or binding pointer crosses a callback.
    /// Port of `key_bindings_get()` with owned results; returns `None` for a missing exact whole key.
    pub fn binding_cloned(&self, key: Key) -> Option<KeyBinding> {
        self.bindings
            .borrow()
            .get(&key)
            .map(|binding| (**binding).clone())
    }

    /// Clones the current bindings in whole-key order for callback-safe traversal.
    /// Mirrors `key_bindings_first()` / `key_bindings_next()` without retaining a map borrow.
    pub fn bindings(&self) -> Vec<KeyBinding> {
        self.bindings
            .borrow()
            .values()
            .map(|binding| (**binding).clone())
            .collect()
    }

    /// Borrows current binding entries without cloning their commands or notes.
    pub(crate) fn bindings_ref(&self) -> Ref<'_, BTreeMap<Key, Box<KeyBinding>>> {
        self.bindings
            .borrow()
    }

    /// Borrows the current bindings for an in-place table update.
    pub(crate) fn bindings_mut(&self) -> RefMut<'_, BTreeMap<Key, Box<KeyBinding>>> {
        self.bindings
            .borrow_mut()
    }

    /// Borrows the saved bindings used when resetting current entries.
    pub(crate) fn default_bindings(&self) -> Ref<'_, BTreeMap<Key, Box<KeyBinding>>> {
        self.default_bindings
            .borrow()
    }

    /// Returns this table's bindings in tmux's list order, owned by the caller.
    /// Port of `sort_get_key_bindings_table()`; neither sorting nor reversal changes the table.
    pub fn sorted_bindings(&self, criteria: &SortCriteria) -> Vec<KeyBinding> {
        let mut bindings = self.bindings();
        sort_qsort(&mut bindings, criteria, key_binding_order);
        bindings
    }

    /// Clones the saved default binding for `key`, if the key has one.
    /// Port of `key_bindings_get_default()`; the clone retains its shared command list.
    pub fn default_binding_cloned(&self, key: Key) -> Option<KeyBinding> {
        self.default_bindings
            .borrow()
            .get(&key)
            .map(|binding| (**binding).clone())
    }
}

/// Port of `sort_key_binding_cmp()`: compares whole keys or modifiers, then table names and whole keys.
/// Names stop at NUL and compare case-insensitively; reversal applies to the finished comparison.
pub fn key_binding_order(left: &KeyBinding, right: &KeyBinding, criteria: &SortCriteria) -> Ordering {
    let left_table_name = c_string_bytes(left.table_name());
    let right_table_name = c_string_bytes(right.table_name());
    let table_order = left_table_name
        .iter()
        .map(u8::to_ascii_lowercase)
        .cmp(
            right_table_name
                .iter()
                .map(u8::to_ascii_lowercase),
        );
    let primary = match criteria.order() {
        SortOrder::SORT_INDEX => left
            .key()
            .cmp(&right.key()),
        SortOrder::SORT_MODIFIER => {
            let left_modifiers = left
                .key()
                .modifiers()
                .bits();
            let right_modifiers = right
                .key()
                .modifiers()
                .bits();
            left_modifiers.cmp(&right_modifiers)
        }
        SortOrder::SORT_NAME => table_order,
        _ => Ordering::Equal,
    };
    let order = primary
        .then(table_order)
        .then_with(|| {
            left.key()
                .cmp(&right.key())
        });
    if criteria.reversed() != 0 {
        order.reverse()
    } else {
        order
    }
}

#[cfg(test)]
mod tests {
    use super::{Key, KeyBinding, SortCriteria, SortOrder, key_binding_order, sort_qsort};
    use crate::app::core::test_support::test_core;
    use crate::kernel::key::KeyModifiers;
    use crate::language::CmdList;
    use bstr::BString;
    use std::cmp::Ordering;
    use std::rc::Rc;

    #[test]
    fn key_sort_compares_whole_codes_and_modifiers_without_narrowing() {
        let core = test_core();
        let list: Rc<CmdList> = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let keys = [
            Key::from_char('b'),
            Key::UP,
            Key::MOUSEDOWN1_PANE,
            Key::from_char('a') | KeyModifiers::META,
            Key::from_char('a') | KeyModifiers::CTRL,
            Key::UP | KeyModifiers::SHIFT,
        ];
        let bindings: Vec<_> = keys
            .into_iter()
            .map(|key| KeyBinding::new(key, Rc::clone(&list), None, BString::from("same"), false))
            .collect();
        for order in [SortOrder::SORT_INDEX, SortOrder::SORT_MODIFIER] {
            for reversed in [0, 1] {
                let criteria = SortCriteria::new(order, reversed, &[]);
                for (i, left) in bindings
                    .iter()
                    .enumerate()
                {
                    for (j, right) in bindings
                        .iter()
                        .enumerate()
                    {
                        let expected = i.cmp(&j);
                        let expected = if reversed != 0 { expected.reverse() } else { expected };
                        assert_eq!(key_binding_order(left, right, &criteria), expected, "{order:?}, {i}, {j}");
                    }
                }
            }
        }
    }

    #[test]
    fn table_name_sort_breaks_case_insensitive_ties_by_whole_key() {
        let core = test_core();
        let list: Rc<CmdList> = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let mut bindings: Vec<_> = [
            (b"Z".as_slice(), Key::from_char('a')),
            (b"same", Key::from_char('c') | KeyModifiers::CTRL),
            (b"SAME", Key::from_char('b')),
            (b"same\0ignored", Key::from_char('a')),
            (b"a", Key::from_char('z')),
        ]
        .into_iter()
        .map(|(name, key)| KeyBinding::new(key, Rc::clone(&list), None, BString::from(name), false))
        .collect();
        let expected = [
            Key::from_char('z'),
            Key::from_char('a'),
            Key::from_char('b'),
            Key::from_char('c') | KeyModifiers::CTRL,
            Key::from_char('a'),
        ];
        for order in [SortOrder::SORT_NAME, SortOrder::SORT_ACTIVITY, SortOrder::SORT_SIZE] {
            let mut criteria = SortCriteria::new(order, 0, &[]);
            sort_qsort(&mut bindings, &criteria, key_binding_order);
            assert_eq!(
                bindings
                    .iter()
                    .map(KeyBinding::key)
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(key_binding_order(&bindings[1], &bindings[1], &criteria), Ordering::Equal);
            criteria.set_reversed(1);
            sort_qsort(&mut bindings, &criteria, key_binding_order);
            assert_eq!(
                bindings
                    .iter()
                    .map(KeyBinding::key)
                    .collect::<Vec<_>>(),
                expected
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
            );
        }
    }
}
