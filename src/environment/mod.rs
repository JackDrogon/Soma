use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::tmux::getversion;
use crate::config::options::{OptionOwner, string as option_string};
use crate::mux::model::SessionKey;
use crate::platform::bytes::{build_bytes, c_string_bytes};
use crate::platform::fnmatch;
use bstr::{BStr, BString};
use std::collections::BTreeMap;

/// Environment variables kept by the server, a session, a client or a child being spawned.
///
/// Names and values are raw bytes without NUL, which is the POSIX environment contract.
/// Entries are ordered by name bytes, which is the `strcmp` order tmux iterates in.
#[derive(Clone, Default)]
pub struct Environment {
    entries: BTreeMap<BString, EnvironmentEntry>,
}

#[derive(Clone)]
struct EnvironmentEntry {
    /// `None` marks a variable for removal while a missing map entry remains inherited.
    value: Option<BString>,
    /// `set-environment -h`: kept out of children and shown only by `show-environment -h`.
    hidden: bool,
}

fn environment_string(bytes: &[u8]) -> BString {
    BString::from(c_string_bytes(bytes))
}

/// One variable borrowed from an [`Environment`].
#[derive(Clone, Copy)]
pub(crate) struct EnvironmentEntryView<'a> {
    name: &'a BStr,
    entry: &'a EnvironmentEntry,
}

impl<'a> From<(&'a BString, &'a EnvironmentEntry)> for EnvironmentEntryView<'a> {
    #[inline]
    fn from((name, entry): (&'a BString, &'a EnvironmentEntry)) -> Self {
        Self {
            name: name.as_ref(),
            entry,
        }
    }
}

impl<'a> EnvironmentEntryView<'a> {
    /// The variable name as stored raw bytes.
    #[inline]
    pub(crate) fn name(self) -> &'a BStr {
        self.name
    }

    /// An owned byte value, or `None` when this entry is cleared.
    pub(crate) fn value(self) -> Option<BString> {
        self.entry
            .value
            .clone()
    }

    #[inline]
    pub(crate) fn is_hidden(self) -> bool {
        self.entry
            .hidden
    }
}

impl Environment {
    /// Finds a variable by raw name bytes.
    ///
    /// Input is cut at its first NUL, matching the C-string API being replaced.
    pub(crate) fn find(&self, name: &[u8]) -> Option<EnvironmentEntryView<'_>> {
        let name = environment_string(name);
        self.entries
            .get_key_value(&name)
            .map(EnvironmentEntryView::from)
    }

    /// Every variable as a raw-byte view, in name byte order.
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'_>> {
        self.entries
            .iter()
            .map(EnvironmentEntryView::from)
    }

    /// Gives `name` a byte value; the hidden flag is replaced along with it.
    /// Name and value are each cut at their first NUL.
    pub(crate) fn set(&mut self, name: &[u8], value: impl AsRef<[u8]>, hidden: bool) {
        let entry = EnvironmentEntry {
            value: Some(environment_string(value.as_ref())),
            hidden,
        };
        self.entries
            .insert(environment_string(name), entry);
    }

    /// Marks the byte `name` cleared. An existing entry keeps its hidden flag.
    /// The name is cut at its first NUL.
    pub(crate) fn clear(&mut self, name: &[u8]) {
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
    pub(crate) fn unset(&mut self, name: &[u8]) {
        let name = environment_string(name);
        self.entries
            .remove(&name);
    }

    /// Sets a variable from `NAME=value` text split at the first `=`. Text without `=`
    /// is ignored, as tmux does.
    pub(crate) fn put(&mut self, variable: &[u8], hidden: bool) {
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
    pub(crate) fn copy_from(&mut self, source: &Environment) {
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

    /// Debug-logs every named variable that has a value as `<prefix>NAME=value`,
    /// hidden ones included; the log escapes the raw bytes.
    pub(crate) fn log_variables(&self, prefix: &str) {
        for variable in self.entries() {
            let Some(value) = variable.value() else {
                continue;
            };
            let name = variable.name();
            if name.is_empty() {
                continue;
            }
            crate::log_debug!("{prefix}{}={}", LogBytes::new(name), LogBytes::new(&value),);
        }
    }
}

impl Environment {
    /// Updates selected variables from a client, clearing patterns that have no match.
    pub fn update_from(
        &mut self,
        session_options: crate::config::options::OptionView<'_>,
        source: &Environment,
    ) {
        let patterns = session_options.with_entry(b"update-environment", |entry| {
            entry.map(|entry| {
                entry
                    .array_items()
                    .map(|item| item.string())
                    .collect::<Vec<_>>()
            })
        });
        let Some(patterns) = patterns else {
            return;
        };
        for pattern in patterns {
            let mut found = false;
            for variable in source.entries() {
                let name = variable.name();
                if fnmatch::matches(&pattern, name, false) {
                    let value = variable.value();
                    match value {
                        Some(value) => self.set(name, value, false),
                        // Fixed C formatted a cleared source with `%s`; Linux prints this.
                        None => self.set(name, b"(null)", false),
                    }
                    found = true;
                }
            }
            if !found {
                self.clear(&pattern);
            }
        }
    }
    /// Builds the environment a child of `session` starts with (none for a job
    /// outside any session): global variables, then the session's, then the terminal
    /// identity when `include_term` is set, and last `TMUX` pointing back at this server.
    pub fn for_session(core: &CoreState, session: Option<SessionKey>, include_term: bool) -> Self {
        let mut environment = core
            .global_environment()
            .borrow()
            .clone();
        let session_id = core.with_registry(|registry| match session {
            Some(key) => {
                let session = registry
                    .session(key)
                    .expect("child environment session is registered");
                environment.copy_from(session.environ());
                session
                    .id()
                    .get() as i32
            }
            None => -1,
        });

        if include_term {
            let default_terminal = option_string(core, OptionOwner::Global, b"default-terminal");
            environment.set(b"TERM", default_terminal, false);
            environment.set(b"TERM_PROGRAM", b"tmux", false);
            environment.set(b"TERM_PROGRAM_VERSION", getversion(), false);
            environment.set(b"COLORTERM", b"truecolor", false);
        }

        // C printed the unsigned session id with `%d`; -1 stands for no session.
        let socket_path = core.socket_path();
        let value = build_bytes(|formatted| {
            formatted.bytes(&socket_path);
            write!(formatted, ",{},{session_id}", std::process::id());
        });
        environment.set(b"TMUX", value, false);
        environment
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod child_environment {
        use super::*;

        /// Given a child requesting terminal identity, when built, then raw socket bytes and fixed version survive.
        #[test]
        fn terminal_identity_keeps_the_version_and_raw_socket_path() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.set_socket_path(BString::from(b"/socket-\xfe"));
            let definition = crate::config::options::OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "default-terminal")
                .unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, definition);

            // When
            let child = Environment::for_session(&core, None, true);

            // Then
            assert_eq!(found(&child, b"TERM_PROGRAM"), (value(b"tmux"), false));
            assert_eq!(found(&child, b"TERM_PROGRAM_VERSION"), (value(getversion()), false));
            assert_eq!(found(&child, b"COLORTERM"), (value(b"truecolor"), false));
            let expected = format!(",{},-1", std::process::id());
            let mut tmux = b"/socket-\xfe".to_vec();
            tmux.extend_from_slice(expected.as_bytes());
            assert_eq!(found(&child, b"TMUX"), (value(&tmux), false));
        }

        /// Given global raw and hidden values, when a sessionless child is built, then overlay bytes and TMUX survive.
        #[test]
        fn sessionless_children_keep_global_bytes_without_adding_terminal_identity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.set_socket_path(BString::from(b"/socket-\xff"));
            core.global_environment()
                .borrow_mut()
                .set(b"RAW", b"value-\xfe", false);
            core.global_environment()
                .borrow_mut()
                .set(b"SECRET", b"hidden", true);
            core.global_environment()
                .borrow_mut()
                .set(b"TERM", b"existing", false);

            // When
            let child = Environment::for_session(&core, None, false);

            // Then
            assert_eq!(found(&child, b"RAW"), (value(b"value-\xfe"), false));
            assert_eq!(found(&child, b"SECRET"), (value(b"hidden"), true));
            assert_eq!(found(&child, b"TERM"), (value(b"existing"), false));
            let mut tmux = b"/socket-\xff,".to_vec();
            tmux.extend_from_slice(format!("{},-1", std::process::id()).as_bytes());
            assert_eq!(found(&child, b"TMUX"), (Some(BString::from(tmux)), false));
            assert!(
                child
                    .find(b"TERM_PROGRAM")
                    .is_none()
            );
        }
    }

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

    #[test]
    fn update_copies_matching_client_variables_and_clears_unmatched_patterns() {
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::{OPTIONS_TABLE, OptionOwner};

        let _guard = global_options_guard();
        let core = crate::app::core::test_support::test_core();
        let table = OPTIONS_TABLE
            .iter()
            .find(|entry| entry.name == "update-environment")
            .expect("update-environment is in the options table");
        {
            let mut options = core
                .global_session_options()
                .borrow_mut();
            let update = options.set_default(&core, table);
            update.array_clear();
            for (index, pattern) in [c"0", c"1", c"2"]
                .iter()
                .zip([c"DISPLAY", c"SSH_*", c"MISSING"])
            {
                assert!(
                    update
                        .array_set(&core, index.to_bytes(), pattern.to_bytes(), false)
                        .is_ok()
                );
            }
        }

        let mut client = Environment::default();
        client.set(b"DISPLAY", b":0", false);
        client.set(b"SSH_AUTH_SOCK", b"/raw/\xfe", true);
        client.clear(b"SSH_AGENT_PID");
        client.set(b"OTHER", b"ignored", false);
        let mut session = Environment::default();
        session.set(b"DISPLAY", b"old", true);
        session.set(b"MISSING", b"stale", true);

        session.update_from(core.options(OptionOwner::GlobalSession), &client);

        assert_eq!(
            listed(&session),
            [
                (b"DISPLAY".to_vec(), value(b":0"), false),
                (b"MISSING".to_vec(), None, true),
                // Fixed C formatted a cleared source with `%s`; Linux prints "(null)".
                (b"SSH_AGENT_PID".to_vec(), value(b"(null)"), false),
                (b"SSH_AUTH_SOCK".to_vec(), value(b"/raw/\xfe"), false),
            ]
        );
    }
}
