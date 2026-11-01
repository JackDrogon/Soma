use std::collections::BTreeMap;

use bstr::BString;
use soma_text::c_string::c_string_bytes;

use super::environment_entry_view::EnvironmentEntryView;

/// Owned value and hidden flag corresponding to tmux's `struct environ_entry`, keyed by its name.
/// A cleared value remains present so overlays can distinguish removal from inheritance.
#[derive(Clone)]
pub(super) struct EnvironmentEntry {
    /// `None` marks a variable for removal while a missing map entry remains inherited.
    pub value: Option<BString>,
    /// `set-environment -h`: kept out of children and shown only by `show-environment -h`.
    pub hidden: bool,
}

/// Environment variables kept by the server, a session, a client or a child being spawned.
///
/// Names and values are raw bytes without NUL, which is the POSIX environment contract.
/// Entries are ordered by name bytes, which is the `strcmp` order tmux iterates in.
#[derive(Clone, Default)]
pub struct Environment {
    entries: BTreeMap<BString, EnvironmentEntry>,
}

fn environment_string(bytes: &[u8]) -> BString {
    BString::from(c_string_bytes(bytes))
}

impl Environment {
    /// Finds a variable by raw name bytes.
    ///
    /// Input is cut at its first NUL, matching the C-string API being replaced.
    pub fn find(&self, name: &[u8]) -> Option<EnvironmentEntryView<'_>> {
        let name = environment_string(name);
        self.entries
            .get_key_value(&name)
            .map(EnvironmentEntryView::from)
    }

    /// Every variable as a raw-byte view, in name byte order.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'_>> {
        self.entries
            .iter()
            .map(EnvironmentEntryView::from)
    }

    /// Gives `name` a byte value; the hidden flag is replaced along with it.
    /// Name and value are each cut at their first NUL.
    pub fn set(&mut self, name: &[u8], value: impl AsRef<[u8]>, hidden: bool) {
        let entry = EnvironmentEntry {
            value: Some(environment_string(value.as_ref())),
            hidden,
        };
        self.entries
            .insert(environment_string(name), entry);
    }

    /// Marks the byte `name` cleared. An existing entry keeps its hidden flag.
    /// The name is cut at its first NUL.
    pub fn clear(&mut self, name: &[u8]) {
        self.entries
            .entry(environment_string(name))
            .and_modify(|entry| entry.value = None)
            .or_insert(EnvironmentEntry {
                value: None,
                hidden: false,
            });
    }

    /// Drops the byte-named entry, so it becomes missing rather than cleared.
    /// The name is cut at its first NUL.
    pub fn unset(&mut self, name: &[u8]) {
        let name = environment_string(name);
        self.entries
            .remove(&name);
    }

    /// Sets a variable from `NAME=value` text split at the first `=`. Text without `=`
    /// is ignored, as tmux does.
    pub fn put(&mut self, variable: &[u8], hidden: bool) {
        let variable = c_string_bytes(variable);
        let Some(separator) = variable
            .iter()
            .position(|byte| *byte == b'=')
        else {
            return;
        };
        self.set(&variable[..separator], &variable[separator + 1..], hidden);
    }

    /// Overlays `source` the way a child inherits from its parents: values replace
    /// whole entries, cleared entries clear.
    pub fn copy_from(&mut self, source: &Environment) {
        for (name, entry) in &source.entries {
            match &entry.value {
                Some(_) => {
                    self.entries
                        .insert(name.clone(), entry.clone());
                }
                None => self.clear(name),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bstr::BStr;

    use super::*;

    fn value(bytes: &[u8]) -> Option<BString> {
        Some(BString::from(bytes))
    }

    fn listed(env: &Environment) -> Vec<(Vec<u8>, Option<BString>, bool)> {
        env.entries()
            .map(|entry| {
                (
                    entry
                        .name()
                        .to_vec(),
                    entry.value(),
                    entry.is_hidden(),
                )
            })
            .collect()
    }

    fn found(env: &Environment, name: &[u8]) -> (Option<BString>, bool) {
        let entry = env
            .find(name)
            .expect("the entry exists");
        (entry.value(), entry.is_hidden())
    }

    #[test]
    fn iteration_follows_strcmp_order_over_raw_and_prefix_sharing_names() {
        let mut env = Environment::default();
        env.set(b"z", b"last", false);
        env.clear(b"a\x7f");
        env.set(b"a\xff", b"value-\xfe", true);
        env.set(b"a", b"", false);
        env.set(b"ab", b"b", false);
        env.set(b"PWD-", b"dash", false);
        env.set(b"PWD", b"plain", false);
        env.set(b"PW", b"prefix", false);

        assert_eq!(
            listed(&env),
            [
                (b"PW".to_vec(), value(b"prefix"), false),
                (b"PWD".to_vec(), value(b"plain"), false),
                (b"PWD-".to_vec(), value(b"dash"), false),
                (b"a".to_vec(), value(b""), false),
                (b"ab".to_vec(), value(b"b"), false),
                (b"a\x7f".to_vec(), None, false),
                (b"a\xff".to_vec(), value(b"value-\xfe"), true),
                (b"z".to_vec(), value(b"last"), false),
            ]
        );
        assert_eq!(
            env.entries()
                .len(),
            8
        );
    }

    #[test]
    fn set_replaces_value_and_hidden_flag() {
        let mut env = Environment::default();
        env.set(b"NAME", b"old", true);
        env.set(b"NAME", b"new-\xfe", false);
        assert_eq!(found(&env, b"NAME"), (value(b"new-\xfe"), false));

        env.set(b"NAME", b"again", true);
        assert_eq!(found(&env, b"NAME"), (value(b"again"), true));
    }

    #[test]
    fn methods_preserve_raw_bytes_and_cut_inputs_at_nul() {
        let mut env = Environment::default();
        env.set(b"NAME\0ignored", b"value-\xff\0ignored", true);
        env.set(b"EMPTY", b"", false);

        let entry = env
            .find(b"NAME\0another suffix")
            .expect("the byte name exists");
        assert_eq!(entry.name(), BStr::new(b"NAME"));
        assert_eq!(entry.value(), Some(BString::from(&b"value-\xff"[..])));
        assert!(entry.is_hidden());
        assert!(
            env.find(b"MISSING")
                .is_none()
        );

        let names: Vec<&BStr> = env
            .entries()
            .map(EnvironmentEntryView::name)
            .collect();
        assert_eq!(names, [BStr::new(b"EMPTY"), BStr::new(b"NAME")]);

        env.clear(b"NAME\0ignored again");
        assert_eq!(
            env.find(b"NAME")
                .unwrap()
                .value(),
            None
        );
        env.unset(b"NAME\0ignored once more");
        assert!(
            env.find(b"NAME")
                .is_none()
        );
    }

    #[test]
    fn clear_keeps_an_existing_hidden_flag_and_adds_visible_markers() {
        let mut env = Environment::default();
        env.set(b"SECRET", b"value", true);
        env.clear(b"SECRET");
        env.clear(b"NEW");

        assert_eq!(found(&env, b"SECRET"), (None, true));
        assert_eq!(found(&env, b"NEW"), (None, false));
    }

    #[test]
    fn unset_makes_a_name_missing_rather_than_cleared() {
        let mut env = Environment::default();
        env.set(b"VALUE", b"value", false);
        env.clear(b"CLEARED");
        env.unset(b"VALUE");
        env.unset(b"CLEARED");
        env.unset(b"NEVER_SET");

        assert!(
            env.find(b"VALUE")
                .is_none()
        );
        assert!(
            env.find(b"CLEARED")
                .is_none()
        );
        assert_eq!(
            env.entries()
                .len(),
            0
        );
    }

    #[test]
    fn put_splits_at_first_equals_and_ignores_missing_separator() {
        let mut env = Environment::default();
        env.put(b"NAME=one=two", true);
        env.put(b"EMPTY=", false);
        env.put(b"=nameless", false);
        env.put(b"RAW=\xfe\0ignored", false);
        env.put(b"IGNORED", false);

        assert_eq!(
            listed(&env),
            [
                (Vec::new(), value(b"nameless"), false),
                (b"EMPTY".to_vec(), value(b""), false),
                (b"NAME".to_vec(), value(b"one=two"), true),
                (b"RAW".to_vec(), value(b"\xfe"), false),
            ]
        );
    }

    #[test]
    fn copy_overlays_values_and_keeps_destination_flags_for_cleared_entries() {
        let mut source = Environment::default();
        let mut destination = Environment::default();
        source.set(b"VALUE", b"new", true);
        source.clear(b"KEEP_HIDDEN");
        source.clear(b"NEW_CLEAR");
        destination.set(b"VALUE", b"old", false);
        destination.set(b"KEEP_HIDDEN", b"destination", true);
        destination.set(b"UNTOUCHED", b"stays", false);

        destination.copy_from(&source);

        assert_eq!(
            listed(&destination),
            [
                (b"KEEP_HIDDEN".to_vec(), None, true),
                (b"NEW_CLEAR".to_vec(), None, false),
                (b"UNTOUCHED".to_vec(), value(b"stays"), false),
                (b"VALUE".to_vec(), value(b"new"), true),
            ]
        );
    }
}
