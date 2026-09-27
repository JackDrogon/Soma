use crate::app::log::LogBytes;
use crate::app::tmux::{getversion, global_environ, global_options, socket_path};
use crate::config::options::{
    OptionStore, options_array_first, options_array_item_string, options_array_next, options_get,
    options_get_string,
};
use crate::mux::session::session;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::libc_bindings::fnmatch;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::ptr;

/// Environment variables kept by the server, a session, a client or a child being spawned.
///
/// Names and values are raw bytes without NUL, which is the POSIX environment contract.
/// They are stored as `CString` because every reader is still a C-string boundary (the
/// child `envp`, `%s` formatting, `xstrdup`) and borrows them without copying. Entries
/// are ordered by name bytes, which is the `strcmp` order tmux iterates in.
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

    #[inline]
    pub(crate) fn value(self) -> &'a EnvironmentValue {
        &self
            .entry
            .value
    }

    #[inline]
    pub(crate) fn is_hidden(self) -> bool {
        self.entry
            .hidden
    }
}

impl Environment {
    pub(crate) fn find(&self, name: &CStr) -> Option<EnvironmentEntryView<'_>> {
        self.entries
            .get_key_value(name)
            .map(EnvironmentEntryView::from)
    }

    /// Every variable, in name byte order.
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'_>> {
        self.entries
            .iter()
            .map(EnvironmentEntryView::from)
    }

    /// Gives `name` a value; the hidden flag is replaced along with it.
    pub(crate) fn set(&mut self, name: &CStr, value: CString, hidden: bool) {
        let entry = EnvironmentEntry {
            value: EnvironmentValue::Value(value),
            hidden,
        };
        self.entries
            .insert(name.to_owned(), entry);
    }

    /// Marks `name` cleared. An existing entry keeps its hidden flag.
    pub(crate) fn clear(&mut self, name: &CStr) {
        self.entries
            .entry(name.to_owned())
            .and_modify(|entry| entry.value = EnvironmentValue::Cleared)
            .or_insert(EnvironmentEntry {
                value: EnvironmentValue::Cleared,
                hidden: false,
            });
    }

    /// Drops the entry, so `name` becomes missing rather than cleared.
    pub(crate) fn unset(&mut self, name: &CStr) {
        self.entries
            .remove(name);
    }

    /// Sets a variable from `NAME=value` text split at the first `=`. Text without `=`
    /// is ignored, as tmux does.
    pub(crate) fn put(&mut self, variable: &CStr, hidden: bool) {
        let variable = variable.to_bytes();
        let Some(separator) = variable
            .iter()
            .position(|byte| *byte == b'=')
        else {
            return;
        };
        // Both halves are cut from one C string, so neither holds a NUL.
        let name = CString::new(&variable[..separator]).unwrap();
        let value = CString::new(&variable[separator + 1..]).unwrap();
        self.set(&name, value, hidden);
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

    /// Debug-logs every named variable that has a value as `<prefix>NAME=value`,
    /// hidden ones included; the log escapes the raw bytes.
    pub(crate) fn log_variables(&self, prefix: &str) {
        for variable in self.entries() {
            let EnvironmentValue::Value(value) = variable.value() else {
                continue;
            };
            if variable
                .name()
                .is_empty()
            {
                continue;
            }
            crate::log_debug!(
                "{prefix}{}={}",
                LogBytes(
                    variable
                        .name()
                        .to_bytes()
                ),
                LogBytes(value.to_bytes()),
            );
        }
    }
}

// Pointer-shaped entry points for owners that still hold `*mut Environment` (sessions,
// clients, spawn contexts) and C-string names. Every `env` must point to a live
// environment made by `environ_create`; a returned view borrows it and must not outlive
// it or be held across a change to it.

pub unsafe fn environ_create() -> *mut Environment {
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
    name: *const ::core::ffi::c_char,
    hidden: bool,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = build_c_string_or_fatal(build);
    (*env).set(CStr::from_ptr(name), value, hidden);
}

pub(crate) unsafe fn set_value(
    env: *mut Environment,
    name: *const ::core::ffi::c_char,
    value: *const ::core::ffi::c_char,
    hidden: bool,
) {
    environ_set(env, name, hidden, |formatted| {
        // Cleared entries reach here as NULL. Fixed C used `%s` on that pointer;
        // Linux libc prints "(null)", which is the reachable value, not empty or cleared.
        if value.is_null() {
            formatted.bytes(b"(null)");
        } else {
            formatted.c_str(value);
        }
    });
}

pub(crate) unsafe fn clear_value(env: *mut Environment, name: *const ::core::ffi::c_char) {
    (*env).clear(CStr::from_ptr(name));
}

pub(crate) unsafe fn remove(env: *mut Environment, name: *const ::core::ffi::c_char) {
    (*env).unset(CStr::from_ptr(name));
}

pub(crate) unsafe fn put(env: *mut Environment, variable: *const ::core::ffi::c_char, hidden: bool) {
    (*env).put(CStr::from_ptr(variable), hidden);
}

pub(crate) unsafe fn find_entry<'a>(
    env: *mut Environment,
    name: *const ::core::ffi::c_char,
) -> Option<EnvironmentEntryView<'a>> {
    let env: &'a Environment = &*env;
    env.find(CStr::from_ptr(name))
}

pub(crate) unsafe fn entries<'a>(
    env: *mut Environment,
) -> impl ExactSizeIterator<Item = EnvironmentEntryView<'a>> {
    let env: &'a Environment = &*env;
    env.entries()
}

pub unsafe fn environ_update(
    session_options: *mut OptionStore,
    source: *mut Environment,
    destination: *mut Environment,
) {
    let patterns = options_get(session_options, c"update-environment".as_ptr());
    if patterns.is_null() {
        return;
    }
    let source: &Environment = &*source;
    let mut item = options_array_first(patterns);
    while !item.is_null() {
        let pattern = options_array_item_string(item);
        let mut found = false;
        for variable in source.entries() {
            if fnmatch(
                pattern,
                variable
                    .name()
                    .as_ptr(),
                0,
            ) == 0
            {
                let value = match variable.value() {
                    EnvironmentValue::Cleared => ptr::null(),
                    EnvironmentValue::Value(value) => value.as_ptr(),
                };
                set_value(
                    destination,
                    variable
                        .name()
                        .as_ptr(),
                    value,
                    false,
                );
                found = true;
            }
        }
        if !found {
            clear_value(destination, pattern);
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
        let default_terminal = options_get_string(global_options, c"default-terminal".as_ptr());
        environ_set(env, c"TERM".as_ptr(), false, |formatted| formatted.c_str(default_terminal));
        environ_set(env, c"TERM_PROGRAM".as_ptr(), false, |formatted| formatted.bytes(b"tmux"));
        environ_set(env, c"TERM_PROGRAM_VERSION".as_ptr(), false, |formatted| formatted.c_str(getversion()));
        environ_set(env, c"COLORTERM".as_ptr(), false, |formatted| formatted.bytes(b"truecolor"));
    }

    // C printed the unsigned session id with `%d`; -1 stands for no session.
    let session_id = if s.is_null() {
        -1
    } else {
        (*s).id
            .get() as i32
    };
    environ_set(env, c"TMUX".as_ptr(), false, |formatted| {
        formatted.c_str(socket_path);
        write!(formatted, ",{},{session_id}", std::process::id());
    });
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(bytes: &[u8]) -> EnvironmentValue {
        EnvironmentValue::Value(CString::new(bytes).unwrap())
    }

    /// Every entry as (name, value, hidden), in iteration order.
    fn listed(env: &Environment) -> Vec<(Vec<u8>, EnvironmentValue, bool)> {
        env.entries()
            .map(|entry| {
                (
                    entry
                        .name()
                        .to_bytes()
                        .to_vec(),
                    entry
                        .value()
                        .clone(),
                    entry.is_hidden(),
                )
            })
            .collect()
    }

    fn found(env: &Environment, name: &CStr) -> (EnvironmentValue, bool) {
        let entry = env
            .find(name)
            .expect("the entry exists");
        (
            entry
                .value()
                .clone(),
            entry.is_hidden(),
        )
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
                (b"a\x7f".to_vec(), EnvironmentValue::Cleared, false),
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
        env.set(c"NAME", c"old".to_owned(), true);
        env.set(c"NAME", CString::new(b"new-\xfe".as_slice()).unwrap(), false);
        assert_eq!(found(&env, c"NAME"), (value(b"new-\xfe"), false));

        env.set(c"NAME", c"again".to_owned(), true);
        assert_eq!(found(&env, c"NAME"), (value(b"again"), true));
    }

    #[test]
    fn clear_keeps_an_existing_hidden_flag_and_adds_visible_markers() {
        let mut env = Environment::default();
        env.set(c"SECRET", c"value".to_owned(), true);
        env.clear(c"SECRET");
        env.clear(c"NEW");

        assert_eq!(found(&env, c"SECRET"), (EnvironmentValue::Cleared, true));
        assert_eq!(found(&env, c"NEW"), (EnvironmentValue::Cleared, false));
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
            env.entries()
                .len(),
            0
        );
    }

    #[test]
    fn put_splits_at_first_equals_and_ignores_missing_separator() {
        let mut env = Environment::default();
        env.put(c"NAME=one=two", true);
        env.put(c"EMPTY=", false);
        env.put(c"=nameless", false);
        env.put(c"IGNORED", false);

        assert_eq!(
            listed(&env),
            [
                (Vec::new(), value(b"nameless"), false),
                (b"EMPTY".to_vec(), value(b""), false),
                (b"NAME".to_vec(), value(b"one=two"), true),
            ]
        );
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
                (b"KEEP_HIDDEN".to_vec(), EnvironmentValue::Cleared, true),
                (b"NEW_CLEAR".to_vec(), EnvironmentValue::Cleared, false),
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
                    (b"MISSING".to_vec(), EnvironmentValue::Cleared, true),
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
            environ_set(env, c"NAME".as_ptr(), true, |formatted| formatted.bytes(b"visible\0hidden"));
            assert_eq!(found(&*env, c"NAME"), (value(b"visible"), true));
            environ_free(env);
        }
    }

    #[test]
    fn a_cleared_source_value_formats_as_linux_null() {
        unsafe {
            let env = environ_create();
            set_value(env, c"PATH".as_ptr(), ptr::null(), false);
            assert_eq!(found(&*env, c"PATH"), (value(b"(null)"), false));
            environ_free(env);
        }
    }

    #[test]
    fn tmux_and_pane_formats_keep_signed_widths_and_percent() {
        unsafe {
            let env = environ_create();
            let socket = c"/tmp/sock";
            environ_set(env, c"TMUX".as_ptr(), false, |formatted| {
                formatted.c_str(socket.as_ptr());
                write!(formatted, ",{},{}", -2i64, -1i32);
            });
            environ_set(env, c"TMUX_PANE".as_ptr(), false, |formatted| {
                write!(formatted, "%{}", u32::MAX);
            });

            assert_eq!(found(&*env, c"TMUX").0, value(b"/tmp/sock,-2,-1"));
            assert_eq!(found(&*env, c"TMUX_PANE").0, value(b"%4294967295"));
            environ_free(env);
        }
    }

    mod formatted_message {
        //! Exit behaviour of environment formatted values when they cannot be allocated.
        //!
        //! `environ_set` builds a whole value before it is stored, so a refused
        //! allocation has to end the process the way tmux's `fatal` does instead of
        //! leaving a half-written entry. That is a process-level fact, so every case
        //! re-runs this test binary as a child under the shared allocation interposer.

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

            let env = unsafe { environ_create() };
            arm_interposer();
            unsafe {
                environ_set(env, c"NAME".as_ptr(), false, |formatted| formatted.bytes(&text));
            }

            let entry = unsafe { find_entry(env, c"NAME".as_ptr()) }.unwrap();
            let EnvironmentValue::Value(value) = entry.value() else {
                panic!("the value was cleared");
            };
            assert_eq!(value.to_bytes(), text, "the value did not reach the map");
            std::fs::write(PROCEEDED, b"1").expect("failed to record environment allocation progress");
            unsafe { environ_free(env) };
        }
    }
}
