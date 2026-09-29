use crate::app::log::LogBytes;
use crate::app::tmux::getversion;
use crate::config::options::{OptionOwner, string as option_string};
use crate::mux::session::Session;
use crate::platform::bytes::{c_string_bytes, try_build_bytes};
use crate::platform::fnmatch;
use bstr::{BStr, BString};
use std::collections::BTreeMap;
use std::ffi::CString;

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

    /// Converts exported entries to the NUL-terminated strings required by exec `envp`.
    pub(crate) fn to_child_envp(&self) -> Vec<CString> {
        let mut envp = Vec::new();
        for (name, entry) in &self.entries {
            let Some(value) = &entry.value else {
                continue;
            };
            let name = name.as_slice();
            if entry.hidden || name.is_empty() || name.contains(&b'=') {
                continue;
            }

            let mut variable = Vec::with_capacity(name.len() + value.len() + 1);
            variable.extend_from_slice(name);
            variable.push(b'=');
            variable.extend_from_slice(value);
            envp.push(CString::new(variable).expect("stored environment bytes do not contain NULs"));
        }
        envp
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

pub unsafe fn environ_update(
    session_options: crate::config::options::OptionView<'_>,
    source: &Environment,
    destination: &mut Environment,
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
                    Some(value) => destination.set(name, value, false),
                    // Fixed C formatted a cleared source with `%s`; Linux prints this.
                    None => destination.set(name, b"(null)", false),
                }
                found = true;
            }
        }
        if !found {
            destination.clear(&pattern);
        }
    }
}
/// Builds the environment a child of session `s` starts with (`s` is null for a job
/// outside any session): global variables, then the session's, then the terminal
/// identity when `include_term` is set, and last `TMUX` pointing back at this server.
pub unsafe fn environ_for_session(s: *mut Session, include_term: bool) -> Environment {
    let core = crate::app::core::current_core();
    let state = core.state();
    let mut environment = state
        .global_environment()
        .borrow()
        .clone();
    if !s.is_null() {
        environment.copy_from(&(*s).environ);
    }

    if include_term {
        let default_terminal = option_string(state, OptionOwner::Global, b"default-terminal");
        environment.set(b"TERM", default_terminal, false);
        environment.set(b"TERM_PROGRAM", b"tmux", false);
        let version = match try_build_bytes(|value| value.c_str(getversion())) {
            Ok(version) => version,
            Err(_) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
        };
        environment.set(b"TERM_PROGRAM_VERSION", version, false);
        environment.set(b"COLORTERM", b"truecolor", false);
    }

    // C printed the unsigned session id with `%d`; -1 stands for no session.
    let session_id = if s.is_null() {
        -1
    } else {
        (*s).id
            .get() as i32
    };
    let socket_path = state.socket_path();
    let value = match try_build_bytes(|formatted| {
        formatted.bytes(&socket_path);
        write!(formatted, ",{},{session_id}", std::process::id());
    }) {
        Ok(value) => value,
        Err(_) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
    };
    environment.set(b"TMUX", value, false);
    environment
}

#[cfg(test)]
mod tests {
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
    fn child_envp_contains_only_exported_c_strings() {
        let mut env = Environment::default();
        env.set(b"VISIBLE", b"raw-\xfe", false);
        env.set(b"EMPTY_VALUE", b"", false);
        env.set(b"HIDDEN", b"secret", true);
        env.set(b"", b"nameless", false);
        env.set(b"INVALID=NAME", b"value", false);
        env.clear(b"CLEARED");

        let envp: Vec<Vec<u8>> = env
            .to_child_envp()
            .iter()
            .map(|variable| {
                variable
                    .as_bytes()
                    .to_vec()
            })
            .collect();
        assert_eq!(envp, [b"EMPTY_VALUE=".to_vec(), b"VISIBLE=raw-\xfe".to_vec()]);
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
        unsafe {
            let core = crate::app::core::test_core();
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "update-environment")
                .expect("update-environment is in the options table");
            {
                let mut options = core
                    .global_session_options()
                    .borrow_mut();
                let update = options.insert_empty(table);
                for (index, pattern) in [c"0", c"1", c"2"]
                    .iter()
                    .zip([c"DISPLAY", c"SSH_*", c"MISSING"])
                {
                    assert!(
                        update
                            .array_set(index.to_bytes(), pattern.to_bytes(), false)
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

            environ_update(core.options(OptionOwner::GlobalSession), &client, &mut session);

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
}
