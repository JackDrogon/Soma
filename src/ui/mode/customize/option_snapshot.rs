use super::customize_owner::CustomizeOwner;
use crate::config::options::{OptionDef, OptionEntry, OptionFlags, OptionKind};
use crate::platform::bytes::build_c_string;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use bstr::BString;

/// Owned array-element display data captured under a store borrow for later format expansion.
/// Its tag is an identity token only; `changed` is meaningful when default comparison was requested.
pub struct CustomizeArraySnapshot {
    pub key: BString,
    pub value: BString,
    pub tag: u64,
    pub changed: bool,
}

/// Owned option, monitor and array preview data, retaining only a static schema reference and non-owning owner.
/// Store borrows end before consumers expand formats or draw; live values may change after this snapshot.
pub struct CustomizeOptionSnapshot {
    pub owner: CustomizeOwner,
    pub name: BString,
    pub definition: Option<&'static OptionDef>,
    /// Tree row identity of the option, stable across rebuilds while the schema entry or user option lives.
    pub tag: u64,
    pub value: BString,
    /// Numeric colour for a scalar colour preview; other kinds and arrays have no numeric projection.
    pub number: Option<i64>,
    pub changed: bool,
    pub is_monitor: bool,
    pub monitor: Option<BString>,
    pub fire_count: u32,
    pub fire_time: i64,
    pub array: Vec<CustomizeArraySnapshot>,
}

/// Identity, default comparisons and live monitor history prepared at the original read point.
/// Array annotations retain entry order and contain each key, tag and changed flag, not serialized values.
pub(super) struct CustomizeOptionAnnotations {
    pub row_identity: u64,
    pub changed: bool,
    pub monitor: Option<BString>,
    pub fire_count: u32,
    pub fire_time: i64,
    pub array: Vec<(BString, u64, bool)>,
}

impl CustomizeOptionSnapshot {
    /// Projects one read-only local entry into owned display data without resolving owners or live services.
    /// Whole arrays have no scalar text; only scalar colours carry a numeric preview.
    pub(super) fn from_entry(
        entry: &OptionEntry,
        characters: &LoggedCharacterTable,
        owner: CustomizeOwner,
        array_key: Option<&[u8]>,
        annotations: CustomizeOptionAnnotations,
    ) -> Self {
        let definition = entry.definition();
        let is_array = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        });
        let value = if is_array && array_key.is_none() {
            BString::default()
        } else {
            entry.to_bytes(characters, array_key, false)
        };
        // An array of colours has no single numeric preview.
        let number = definition
            .filter(|definition| definition.kind == OptionKind::Colour && !is_array)
            .map(|_| entry.required_number(entry.name()));
        let array = annotations
            .array
            .into_iter()
            .map(|(key, tag, changed)| {
                let key_string = build_c_string(|output| output.bytes(&key));
                CustomizeArraySnapshot {
                    value: entry.to_bytes(characters, Some(key_string.to_bytes()), false),
                    key,
                    tag,
                    changed,
                }
            })
            .collect();
        Self {
            owner,
            name: BString::from(entry.name()),
            definition,
            tag: annotations.row_identity,
            value,
            number,
            changed: annotations.changed,
            is_monitor: entry
                .monitor()
                .is_some(),
            monitor: annotations.monitor,
            fire_count: annotations.fire_count,
            fire_time: annotations.fire_time,
            array,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::OptionStore;
    use crate::ui::mode::customize::customize_owner::CustomizeOwnerName;

    fn annotations() -> CustomizeOptionAnnotations {
        CustomizeOptionAnnotations {
            row_identity: 17,
            changed: false,
            monitor: None,
            fire_count: 3,
            fire_time: 11,
            array: Vec::new(),
        }
    }

    #[test]
    fn read_only_projection_preserves_scalar_colour_and_owned_bytes() {
        let characters = LoggedCharacterTable::default();
        let owner = CustomizeOwner::new(CustomizeOwnerName::GlobalSession);
        let mut options = OptionStore::new(None);
        let definition = OptionDef::find(b"status-bg").unwrap();
        options.set_default(definition, None);
        options.set_number(b"status-bg", 1);
        let entry = options
            .get_only(b"status-bg")
            .unwrap();
        let snapshot = CustomizeOptionSnapshot::from_entry(entry, &characters, owner, None, annotations());
        assert!(snapshot.owner == owner);
        assert!(std::ptr::eq(
            snapshot
                .definition
                .unwrap(),
            definition
        ));
        assert_eq!(snapshot.name, b"status-bg");
        assert_eq!(snapshot.value, b"red");
        assert_eq!(snapshot.number, Some(1));
        assert_eq!(snapshot.tag, 17);
        assert!(!snapshot.changed);
        assert!(!snapshot.is_monitor);
        assert_eq!(snapshot.monitor, None);
        assert_eq!((snapshot.fire_count, snapshot.fire_time), (3, 11));
        assert!(
            snapshot
                .array
                .is_empty()
        );

        options.set_string(b"@raw", b"value-\xff\0ignored", false);
        let raw = CustomizeOptionSnapshot::from_entry(
            options
                .get_only(b"@raw")
                .unwrap(),
            &characters,
            owner,
            None,
            annotations(),
        );
        options.set_string(b"@raw", b"replacement", false);
        assert_eq!(raw.value, b"value-\xff");
        assert!(
            raw.definition
                .is_none()
        );
        assert_eq!(raw.number, None);
    }

    #[test]
    fn read_only_projection_preserves_array_order_values_and_prepared_flags() {
        let characters = LoggedCharacterTable::default();
        let owner = CustomizeOwner::new(CustomizeOwnerName::GlobalWindow);
        let mut options = OptionStore::new(None);
        let entry = options.set_default(OptionDef::find(b"pane-colours").unwrap(), None);
        entry
            .array_set(b"2", b"red", false)
            .unwrap();
        entry
            .array_set(b"10", b"blue", false)
            .unwrap();
        let prepared = || CustomizeOptionAnnotations {
            array: vec![(BString::from("2"), 21, false), (BString::from("10"), 22, true)],
            ..annotations()
        };
        for (key, expected) in [(None, b"".as_slice()), (Some(b"10".as_slice()), b"blue".as_slice())] {
            let snapshot = CustomizeOptionSnapshot::from_entry(entry, &characters, owner, key, prepared());
            assert_eq!(
                snapshot
                    .value
                    .as_slice(),
                expected
            );
            assert_eq!(snapshot.number, None, "a colour array has no scalar number");
            let array: Vec<_> = snapshot
                .array
                .iter()
                .map(|item| {
                    (
                        item.key
                            .as_slice(),
                        item.value
                            .as_slice(),
                        item.tag,
                        item.changed,
                    )
                })
                .collect();
            assert_eq!(array, [(b"2".as_slice(), b"red".as_slice(), 21, false), (b"10", b"blue", 22, true)]);
        }
    }
}
