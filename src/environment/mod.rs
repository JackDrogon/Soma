use crate::app::log::LogBytes;
use crate::app::tmux::{getversion, global_environ, global_options, socket_path};
use crate::config::options::{OptionStore, options_array_first, options_array_next};
use crate::mux::session::session;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::fnmatch;
use bstr::{BStr, BString};
use core::ffi;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::ptr;

macro_rules! borrowed_c_str {
    ($pointer:expr) => {
        CStr::from_ptr($pointer)
    };
}

/// Environment variables kept by the server, a session, a client or a child being spawned.
///
/// Names and values are raw bytes without NUL, which is the POSIX environment contract.
/// They remain `CString` while compatibility views expose `&CStr` and callers borrow
/// `.as_ptr()` from values. Entries are ordered by name bytes, which is the `strcmp`
/// order tmux iterates in.
#[derive(Default)]
pub struct Environment {
    entries: BTreeMap<CString, EnvironmentEntry>,
}

/// State of a variable that has an entry; a name without an entry is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EnvironmentValue {
    /// Marked for removal (`set-environment -r`, an unmatched `update-environment`
    /// pattern): shown as `-NAME` and left out of children, unlike a missing name,
    /// which children inherit from the parent environment.
    Cleared,
    Value(CString),
}

#[derive(Clone)]
struct EnvironmentEntry {
    value: EnvironmentValue,
    /// `set-environment -h`: kept out of children and shown only by `show-environment -h`.
    hidden: bool,
}

fn environment_c_string(bytes: &[u8]) -> CString {
    CString::new(c_string_bytes(bytes)).expect("c_string_bytes removes embedded NULs")
}

/// One variable borrowed from an [`Environment`].
#[derive(Clone, Copy)]
pub(crate) struct EnvironmentEntryView<'a> {
    name: &'a CStr,
    entry: &'a EnvironmentEntry,
}

impl<'a> From<(&'a CString, &'a EnvironmentEntry)> for EnvironmentEntryView<'a> {
    #[inline]
    fn from((name, entry): (&'a CString, &'a EnvironmentEntry)) -> Self {
        Self {
            name,
            entry,
        }
    }
}

impl<'a> EnvironmentEntryView<'a> {
    #[inline]
    pub(crate) fn name(self) -> &'a CStr {
        self.name
    }

    /// The variable name without exposing its stored C representation.
    #[inline]
    pub(crate) fn name_bytes(self) -> &'a BStr {
        BStr::new(
            self.name
                .to_bytes(),
        )
    }

    #[inline]
    pub(crate) fn value(self) -> &'a EnvironmentValue {
        &self
            .entry
            .value
    }

    /// An owned byte value, or `None` when this entry is cleared.
    pub(crate) fn value_bytes(self) -> Option<BString> {
        match &self
            .entry
            .value
        {
            EnvironmentValue::Cleared => None,
            EnvironmentValue::Value(value) => Some(BString::from(value.to_bytes())),
        }
    }

    #[inline]
    pub(crate) fn is_hidden(self) -> bool {
        self.entry
            .hidden
    }
}

impl Environment {
    pub(crate) fn find(&self, name: &CStr) -> Option<EnvironmentEntryView<'_>> {
        self.find_bytes(name.to_bytes())
    }

    /// Finds a variable by raw name bytes.
    ///
    /// Input is cut at its first NUL, matching the C-string API being replaced.
    pub(crate) fn find_bytes(&self, name: &[u8]) -> Option<EnvironmentEntryView<'_>> {
        let name = environment_c_string(name);
        self.entries
            .get_key_value(name.as_c_str())
            .map(EnvironmentEntryView::from)
    }

    /// Every variable, in name byte order.
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'_>> {
        self.entries_bytes()
    }

    /// Every variable as a byte-accessible view, in name byte order.
    pub(crate) fn entries_bytes(&self) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'_>> {
        self.entries
            .iter()
            .map(EnvironmentEntryView::from)
    }

    /// Gives `name` a value; the hidden flag is replaced along with it.
    pub(crate) fn set(&mut self, name: &CStr, value: CString, hidden: bool) {
        self.set_bytes(name.to_bytes(), value.as_bytes(), hidden);
    }

    /// Gives `name` a byte value; the hidden flag is replaced along with it.
    /// Name and value are each cut at their first NUL.
    pub(crate) fn set_bytes(&mut self, name: &[u8], value: impl AsRef<[u8]>, hidden: bool) {
        let entry = EnvironmentEntry {
            value: EnvironmentValue::Value(environment_c_string(value.as_ref())),
            hidden,
        };
        self.entries
            .insert(environment_c_string(name), entry);
    }

    /// Marks `name` cleared. An existing entry keeps its hidden flag.
    pub(crate) fn clear(&mut self, name: &CStr) {
        self.clear_bytes(name.to_bytes());
    }

    /// Marks the byte `name` cleared. An existing entry keeps its hidden flag.
    /// The name is cut at its first NUL.
    pub(crate) fn clear_bytes(&mut self, name: &[u8]) {
        self.entries
            .entry(environment_c_string(name))
            .and_modify(|entry| entry.value = EnvironmentValue::Cleared)
            .or_insert(EnvironmentEntry {
                value: EnvironmentValue::Cleared,
                hidden: false,
            });
    }

    /// Drops the entry, so `name` becomes missing rather than cleared.
    pub(crate) fn unset(&mut self, name: &CStr) {
        self.unset_bytes(name.to_bytes());
    }

    /// Drops the byte-named entry, so it becomes missing rather than cleared.
    /// The name is cut at its first NUL.
    pub(crate) fn unset_bytes(&mut self, name: &[u8]) {
        let name = environment_c_string(name);
        self.entries
            .remove(name.as_c_str());
    }

    /// Sets a variable from `NAME=value` text split at the first `=`. Text without `=`
    /// is ignored, as tmux does.
    pub(crate) fn put(&mut self, variable: &CStr, hidden: bool) {
        self.put_bytes(variable.to_bytes(), hidden);
    }

    /// Sets a variable from byte `NAME=value` text split at the first `=`.
    pub(crate) fn put_bytes(&mut self, variable: &[u8], hidden: bool) {
        let variable = environment_c_string(variable);
        let variable = variable.as_bytes();
        let Some(separator) = variable
            .iter()
            .position(|byte| *byte == b'=')
        else {
            return;
        };
        self.set_bytes(&variable[..separator], &variable[separator + 1..], hidden);
    }

    /// Overlays `source` the way a child inherits from its parents: values replace
    /// whole entries, cleared entries clear.
    pub(crate) fn copy_from(&mut self, source: &Environment) {
        for (name, entry) in &source.entries {
            match entry.value {
                EnvironmentValue::Value(_) => {
                    self.entries
                        .insert(name.clone(), entry.clone());
                }
                EnvironmentValue::Cleared => self.clear(name),
            }
        }
    }

    /// Converts exported entries to the NUL-terminated strings required by exec `envp`.
    pub(crate) fn to_child_envp(&self) -> Vec<CString> {
        let mut envp = Vec::new();
        for (name, entry) in &self.entries {
            let EnvironmentValue::Value(value) = &entry.value else {
                continue;
            };
            let name = name.to_bytes();
            if entry.hidden || name.is_empty() || name.contains(&b'=') {
                continue;
            }

            let mut variable = Vec::with_capacity(
                name.len()
                    + value
                        .as_bytes()
                        .len()
                    + 1,
            );
            variable.extend_from_slice(name);
            variable.push(b'=');
            variable.extend_from_slice(value.as_bytes());
            envp.push(CString::new(variable).expect("stored environment bytes do not contain NULs"));
        }
        envp
    }

    /// Debug-logs every named variable that has a value as `<prefix>NAME=value`,
    /// hidden ones included; the log escapes the raw bytes.
    pub(crate) fn log_variables(&self, prefix: &str) {
        for variable in self.entries_bytes() {
            let Some(value) = variable.value_bytes() else {
                continue;
            };
            let name = variable.name_bytes();
            if name.is_empty() {
                continue;
            }
            crate::log_debug!("{prefix}{}={}", LogBytes::new(name), LogBytes::new(&value),);
        }
    }
}

// Pointer-shaped entry points for owners that still hold `*mut Environment` (sessions,
// clients, spawn contexts) and C-string names. Every `env` must point to a live
// environment made by `environ_create`; a returned view borrows it and must not outlive
// it or be held across a change to it.

pub fn environ_create() -> *mut Environment {
    Box::into_raw(Box::default())
}
pub unsafe fn environ_free(env: *mut Environment) {
    if env.is_null() {
        return;
    }
    drop(Box::from_raw(env));
}
pub unsafe fn environ_copy(source: *mut Environment, destination: *mut Environment) {
    if ptr::eq(source, destination) {
        return;
    }
    (*destination).copy_from(&*source);
}
pub(crate) unsafe fn environ_set(
    env: *mut Environment,
    name: *const ffi::c_char,
    hidden: bool,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = build_c_string_or_fatal(build);
    (*env).set_bytes(borrowed_c_str!(name).to_bytes(), value.as_bytes(), hidden);
}

pub(crate) unsafe fn set_value(
    env: *mut Environment,
    name: *const ffi::c_char,
    value: *const ffi::c_char,
    hidden: bool,
) {
    let environment = &mut *env;
    let name = borrowed_c_str!(name).to_bytes();
    // Cleared entries reach here as NULL. Fixed C used `%s` on that pointer;
    // Linux libc prints "(null)", which is the reachable value, not empty or cleared.
    if value.is_null() {
        environment.set_bytes(name, b"(null)", hidden);
    } else {
        environment.set_bytes(name, borrowed_c_str!(value).to_bytes(), hidden);
    }
}

pub(crate) unsafe fn clear_value(env: *mut Environment, name: *const ffi::c_char) {
    (*env).clear_bytes(borrowed_c_str!(name).to_bytes());
}

pub(crate) unsafe fn remove(env: *mut Environment, name: *const ffi::c_char) {
    (*env).unset_bytes(borrowed_c_str!(name).to_bytes());
}

pub(crate) unsafe fn put(env: *mut Environment, variable: *const ffi::c_char, hidden: bool) {
    (*env).put_bytes(borrowed_c_str!(variable).to_bytes(), hidden);
}

pub(crate) unsafe fn find_entry<'a>(
    env: *mut Environment,
    name: *const ffi::c_char,
) -> Option<EnvironmentEntryView<'a>> {
    let env: &'a Environment = &*env;
    env.find_bytes(borrowed_c_str!(name).to_bytes())
}

pub(crate) unsafe fn entries<'a>(
    env: *mut Environment,
) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'a>> {
    let env: &'a Environment = &*env;
    env.entries_bytes()
}

pub unsafe fn environ_update(
    session_options: *mut OptionStore,
    source: *mut Environment,
    destination: *mut Environment,
) {
    // SAFETY: update runs with live session options and environment stores.
    let options = &mut *session_options;
    let patterns = options.get(b"update-environment");
    if patterns.is_null() {
        return;
    }
    let source: &Environment = &*source;
    let destination = &mut *destination;
    let mut item = options_array_first(patterns);
    while !item.is_null() {
        let pattern = (&*item).string();
        let mut found = false;
        for variable in source.entries_bytes() {
            let name = variable.name_bytes();
            if fnmatch(
                build_c_string_or_fatal(|value| value.bytes(&pattern)).as_ptr(),
                build_c_string_or_fatal(|value| value.bytes(name)).as_ptr(),
                0,
            ) == 0
            {
                let value = variable.value_bytes();
                match value {
                    Some(value) => destination.set_bytes(name, value, false),
                    None => destination.set_bytes(name, b"(null)", false),
                }
                found = true;
            }
        }
        if !found {
            destination.clear_bytes(&pattern);
        }
        item = options_array_next(item);
    }
}
/// Builds the environment a child of session `s` starts with (`s` is null for a job
/// outside any session): global variables, then the session's, then the terminal
/// identity when `include_term` is set, and last `TMUX` pointing back at this server.
pub unsafe fn environ_for_session(s: *mut session, include_term: bool) -> *mut Environment {
    let env = environ_create();
    environ_copy(global_environ, env);
    if !s.is_null() {
        environ_copy(
            (*s).environ
                .as_mut(),
            env,
        );
    }

    if include_term {
        // SAFETY: the server keeps both global stores live.
        let options = &mut *global_options;
        let environment = &mut *env;
        let default_terminal = options.string(b"default-terminal");
        environment.set_bytes(b"TERM", default_terminal, false);
        environment.set_bytes(b"TERM_PROGRAM", b"tmux", false);
        environment.set_bytes(b"TERM_PROGRAM_VERSION", borrowed_c_str!(getversion()).to_bytes(), false);
        environment.set_bytes(b"COLORTERM", b"truecolor", false);
    }

    // C printed the unsigned session id with `%d`; -1 stands for no session.
    let session_id = if s.is_null() {
        -1
    } else {
        (*s).id
            .get() as i32
    };
    let value = build_c_string_or_fatal(|formatted| {
        formatted.bytes(borrowed_c_str!(socket_path).to_bytes());
        write!(formatted, ",{},{session_id}", std::process::id());
    });
    (&mut *env).set_bytes(b"TMUX", value.as_bytes(), false);
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(bytes: &[u8]) -> Option<BString> {
        Some(BString::from(bytes))
    }

    fn listed(env: &Environment) -> Vec<(Vec<u8>, Option<BString>, bool)> {
        env.entries_bytes()
            .map(|entry| {
                (
                    entry
                        .name_bytes()
                        .to_vec(),
                    entry.value_bytes(),
                    entry.is_hidden(),
                )
            })
            .collect()
    }

    fn found(env: &Environment, name: &CStr) -> (Option<BString>, bool) {
        let entry = env
            .find_bytes(name.to_bytes())
            .expect("the entry exists");
        (entry.value_bytes(), entry.is_hidden())
    }

    #[test]
    fn iteration_follows_strcmp_order_over_raw_and_prefix_sharing_names() {
        let mut env = Environment::default();
        env.set(c"z", c"last".to_owned(), false);
        env.clear(c"a\x7f");
        env.set(
            CStr::from_bytes_with_nul(b"a\xff\0").unwrap(),
            CString::new(b"value-\xfe".as_slice()).unwrap(),
            true,
        );
        env.set(c"a", c"".to_owned(), false);
        env.set(c"ab", c"b".to_owned(), false);
        env.set(c"PWD-", c"dash".to_owned(), false);
        env.set(c"PWD", c"plain".to_owned(), false);
        env.set(c"PW", c"prefix".to_owned(), false);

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
            env.entries_bytes()
                .len(),
            8
        );
    }

    #[test]
    fn set_replaces_value_and_hidden_flag() {
        let mut env = Environment::default();
        env.set(c"NAME", c"old".to_owned(), true);
        env.set(c"NAME", CString::new(b"new-\xfe".as_slice()).unwrap(), false);
        assert_eq!(found(&env, c"NAME"), (value(b"new-\xfe"), false));

        env.set(c"NAME", c"again".to_owned(), true);
        assert_eq!(found(&env, c"NAME"), (value(b"again"), true));
    }

    #[test]
    fn byte_methods_preserve_raw_bytes_and_cut_inputs_at_nul() {
        let mut env = Environment::default();
        env.set_bytes(b"NAME\0ignored", b"value-\xff\0ignored", true);
        env.set_bytes(b"EMPTY", b"", false);

        let entry = env
            .find_bytes(b"NAME\0another suffix")
            .expect("the byte name exists");
        assert_eq!(entry.name_bytes(), BStr::new(b"NAME"));
        assert_eq!(entry.value_bytes(), Some(BString::from(&b"value-\xff"[..])));
        assert!(entry.is_hidden());
        assert!(
            env.find_bytes(b"MISSING")
                .is_none()
        );

        let names: Vec<&BStr> = env
            .entries_bytes()
            .map(EnvironmentEntryView::name_bytes)
            .collect();
        assert_eq!(names, [BStr::new(b"EMPTY"), BStr::new(b"NAME")]);

        env.clear_bytes(b"NAME\0ignored again");
        assert_eq!(
            env.find_bytes(b"NAME")
                .unwrap()
                .value_bytes(),
            None
        );
        env.unset_bytes(b"NAME\0ignored once more");
        assert!(
            env.find_bytes(b"NAME")
                .is_none()
        );
    }

    #[test]
    fn clear_keeps_an_existing_hidden_flag_and_adds_visible_markers() {
        let mut env = Environment::default();
        env.set(c"SECRET", c"value".to_owned(), true);
        env.clear(c"SECRET");
        env.clear(c"NEW");

        assert_eq!(found(&env, c"SECRET"), (None, true));
        assert_eq!(found(&env, c"NEW"), (None, false));
    }

    #[test]
    fn unset_makes_a_name_missing_rather_than_cleared() {
        let mut env = Environment::default();
        env.set(c"VALUE", c"value".to_owned(), false);
        env.clear(c"CLEARED");
        env.unset(c"VALUE");
        env.unset(c"CLEARED");
        env.unset(c"NEVER_SET");

        assert!(
            env.find(c"VALUE")
                .is_none()
        );
        assert!(
            env.find(c"CLEARED")
                .is_none()
        );
        assert_eq!(
            env.entries_bytes()
                .len(),
            0
        );
    }

    #[test]
    fn put_splits_at_first_equals_and_ignores_missing_separator() {
        let mut env = Environment::default();
        env.put_bytes(b"NAME=one=two", true);
        env.put_bytes(b"EMPTY=", false);
        env.put_bytes(b"=nameless", false);
        env.put_bytes(b"RAW=\xfe\0ignored", false);
        env.put_bytes(b"IGNORED", false);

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
        env.set_bytes(b"VISIBLE", b"raw-\xfe", false);
        env.set_bytes(b"EMPTY_VALUE", b"", false);
        env.set_bytes(b"HIDDEN", b"secret", true);
        env.set_bytes(b"", b"nameless", false);
        env.set_bytes(b"INVALID=NAME", b"value", false);
        env.clear_bytes(b"CLEARED");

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
        source.set(c"VALUE", c"new".to_owned(), true);
        source.clear(c"KEEP_HIDDEN");
        source.clear(c"NEW_CLEAR");
        destination.set(c"VALUE", c"old".to_owned(), false);
        destination.set(c"KEEP_HIDDEN", c"destination".to_owned(), true);
        destination.set(c"UNTOUCHED", c"stays".to_owned(), false);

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
    fn copying_an_environment_onto_itself_changes_nothing() {
        unsafe {
            let env = environ_create();
            (*env).set(c"NAME", c"value".to_owned(), true);
            environ_copy(env, env);
            assert_eq!(listed(&*env), [(b"NAME".to_vec(), value(b"value"), true)]);
            environ_free(env);
            environ_free(ptr::null_mut());
        }
    }

    #[test]
    fn update_copies_matching_client_variables_and_clears_unmatched_patterns() {
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::{options_array_set, options_create, options_empty, options_free};
        use crate::config::options_table::OPTIONS_TABLE;

        let _guard = global_options_guard();
        unsafe {
            let options = options_create(None);
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == c"update-environment")
                .expect("update-environment is in the options table");
            let update = options_empty(options, table);
            for (index, pattern) in [c"0", c"1", c"2"]
                .iter()
                .zip([c"DISPLAY", c"SSH_*", c"MISSING"])
            {
                assert!(options_array_set(update, index, pattern, false).is_ok());
            }

            let client = environ_create();
            (*client).set(c"DISPLAY", c":0".to_owned(), false);
            (*client).set(c"SSH_AUTH_SOCK", CString::new(b"/raw/\xfe".as_slice()).unwrap(), true);
            (*client).clear(c"SSH_AGENT_PID");
            (*client).set(c"OTHER", c"ignored".to_owned(), false);
            let session = environ_create();
            (*session).set(c"DISPLAY", c"old".to_owned(), true);
            (*session).set(c"MISSING", c"stale".to_owned(), true);

            environ_update(options, client, session);

            assert_eq!(
                listed(&*session),
                [
                    (b"DISPLAY".to_vec(), value(b":0"), false),
                    (b"MISSING".to_vec(), None, true),
                    // Fixed C formatted a cleared source with `%s`; Linux prints "(null)".
                    (b"SSH_AGENT_PID".to_vec(), value(b"(null)"), false),
                    (b"SSH_AUTH_SOCK".to_vec(), value(b"/raw/\xfe"), false),
                ]
            );

            environ_free(session);
            environ_free(client);
            options_free(options);
        }
    }

    #[test]
    fn a_formatted_value_ends_at_its_first_nul() {
        unsafe {
            let env = environ_create();
            let built_value = build_c_string_or_fatal(|formatted| formatted.bytes(b"visible\0hidden"));
            (&mut *env).set_bytes(b"NAME", built_value.as_bytes(), true);
            assert_eq!(found(&*env, c"NAME"), (value(b"visible"), true));
            environ_free(env);
        }
    }

    #[test]
    fn a_cleared_source_value_formats_as_linux_null() {
        unsafe {
            let env = environ_create();
            (&mut *env).set_bytes(b"PATH", b"(null)", false);
            assert_eq!(found(&*env, c"PATH"), (value(b"(null)"), false));
            environ_free(env);
        }
    }

    #[test]
    fn tmux_and_pane_formats_keep_signed_widths_and_percent() {
        unsafe {
            let env = environ_create();
            let socket = c"/tmp/sock";
            let tmux = build_c_string_or_fatal(|formatted| {
                formatted.bytes(socket.to_bytes());
                write!(formatted, ",{},{}", -2i64, -1i32);
            });
            (&mut *env).set_bytes(b"TMUX", tmux.as_bytes(), false);
            let pane = build_c_string_or_fatal(|formatted| {
                write!(formatted, "%{}", u32::MAX);
            });
            (&mut *env).set_bytes(b"TMUX_PANE", pane.as_bytes(), false);

            assert_eq!(found(&*env, c"TMUX").0, value(b"/tmp/sock,-2,-1"));
            assert_eq!(found(&*env, c"TMUX_PANE").0, value(b"%4294967295"));
            environ_free(env);
        }
    }

    mod formatted_message {
        //! Exit behaviour of environment formatted values when they cannot be allocated.
        //!
        //! A formatted value is complete before storage, so allocation failure is
        //! fatal rather than storing a partial value. Each case therefore re-runs
        //! this test binary under the shared allocation interposer.

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        /// Bytes the child's value carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6169;

        const CHILD_ENV: &str = "SOMA_ENVIRONMENT_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "environment::tests::formatted_message::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-environment-allocation-";
        const PROCEEDED: &str = "proceeded";

        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            prove_fatal("environment-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// `try_build_c_string` copies the assembled bytes into a second, independent
        /// NUL-terminated buffer. Failing that reservation is a different allocation
        /// from the ByteWriter that built the value.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("environment-nul", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed. The value is then stored, so the fatal exits above are
        /// attributable to the injected failure rather than to the payload or the
        /// harness.
        #[test]
        fn setting_a_value_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("environment-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never stored its value",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the environment allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} stored a value after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the environment allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"environment-allocation".as_ptr());
            }

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            let env = environ_create();
            arm_interposer();
            let value = build_c_string_or_fatal(|formatted| formatted.bytes(&text));
            unsafe { (&mut *env).set_bytes(b"NAME", value.as_bytes(), false) };

            let entry = unsafe { (&*env).find_bytes(b"NAME") }.unwrap();
            assert_eq!(entry.value_bytes(), Some(BString::from(text)), "the value did not reach the map");
            std::fs::write(PROCEEDED, b"1").expect("failed to record environment allocation progress");
            unsafe { environ_free(env) };
        }
    }
}
