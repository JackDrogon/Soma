use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::libc_bindings::{environ, fnmatch, getpid, setenv};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};

pub use crate::config::options::options;
pub use crate::mux::session::session;

pub use crate::config::options::options_entry;

pub use crate::config::options::options_array_item;
use crate::config::options::{
    options_array_first, options_array_item_string, options_array_next, options_get,
    options_get_string,
};

unsafe extern "C" {
    /// Opaque environment handle. Storage lives in `EnvironInner`.
    pub type environ;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    static mut global_options: *mut options;
    static mut global_environ: *mut environ;
    static mut socket_path: *const ::core::ffi::c_char;
    unsafe fn getversion() -> *const ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::size_t;

/// Private environment storage. Cross-module code only holds `*mut environ`.
struct EnvironInner {
    entries: BTreeMap<CString, Entry>,
}

struct Entry {
    value: Option<CString>,
    flags: ::core::ffi::c_int,
}

#[inline]
unsafe fn environ_inner<'a>(env: *mut environ) -> &'a mut EnvironInner {
    &mut *(env as *mut EnvironInner)
}

pub const ENVIRON_HIDDEN: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

#[derive(Clone, Copy)]
pub(crate) enum EnvironmentValue {
    Cleared,
    Value(*const ::core::ffi::c_char),
}

#[derive(Clone, Copy)]
pub(crate) struct EnvironmentEntryView {
    name: *const ::core::ffi::c_char,
    value: EnvironmentValue,
    flags: ::core::ffi::c_int,
}

impl EnvironmentEntryView {
    pub(crate) fn name(self) -> *const ::core::ffi::c_char {
        self.name
    }

    pub(crate) fn value(self) -> EnvironmentValue {
        self.value
    }

    pub(crate) fn is_hidden(self) -> bool {
        self.flags & ENVIRON_HIDDEN != 0
    }

    pub(crate) fn flags(self) -> ::core::ffi::c_int {
        self.flags
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_create() -> *mut environ {
    Box::into_raw(Box::new(EnvironInner {
        entries: BTreeMap::new(),
    })) as *mut environ
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_free(env: *mut environ) {
    if env.is_null() {
        return;
    }
    drop(Box::from_raw(env as *mut EnvironInner));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_copy(srcenv: *mut environ, dstenv: *mut environ) {
    if std::ptr::addr_eq(srcenv, dstenv) {
        return;
    }
    let src = environ_inner(srcenv);
    let dst = environ_inner(dstenv);
    for (name, source) in &src.entries {
        if let Some(value) = &source.value {
            dst.entries.insert(
                name.clone(),
                Entry {
                    value: Some(value.clone()),
                    flags: source.flags,
                },
            );
        } else if let Some(destination) = dst.entries.get_mut(name.as_c_str()) {
            destination.value = None;
        } else {
            dst.entries.insert(
                name.clone(),
                Entry {
                    value: None,
                    flags: 0,
                },
            );
        }
    }
}
pub(crate) unsafe fn environ_set(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = build_c_string_or_fatal(build);
    let name = CStr::from_ptr(name);
    if let Some(entry) = environ_inner(env).entries.get_mut(name) {
        entry.value = Some(value);
        entry.flags = flags;
    } else {
        environ_inner(env).entries.insert(
            name.to_owned(),
            Entry {
                value: Some(value),
                flags,
            },
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_clear(env: *mut environ, name: *const ::core::ffi::c_char) {
    let name = CStr::from_ptr(name);
    if let Some(entry) = environ_inner(env).entries.get_mut(name) {
        entry.value = None;
    } else {
        environ_inner(env).entries.insert(
            name.to_owned(),
            Entry {
                value: None,
                flags: 0,
            },
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_put(
    env: *mut environ,
    var: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
) {
    let variable = CStr::from_ptr(var).to_bytes();
    let Some(separator) = variable.iter().position(|byte| *byte == b'=') else {
        return;
    };
    let name = CString::new(&variable[..separator]).unwrap();
    let value = CString::new(&variable[separator + 1..]).unwrap();
    environ_inner(env).entries.insert(
        name,
        Entry {
            value: Some(value),
            flags,
        },
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_unset(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_inner(env).entries.remove(CStr::from_ptr(name));
}

pub(crate) unsafe fn set_value(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
    value: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
) {
    environ_set(env, name, flags, |formatted| {
        // Cleared entries reach here as NULL. Fixed C used `%s` on that pointer;
        // Linux libc prints "(null)", which is the reachable value, not empty or cleared.
        if value.is_null() {
            formatted.bytes(b"(null)");
        } else {
            formatted.c_str(value);
        }
    });
}

pub(crate) unsafe fn clear_value(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_clear(env, name);
}

pub(crate) unsafe fn remove(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_unset(env, name);
}

pub(crate) unsafe fn put(env: *mut environ, variable: *const ::core::ffi::c_char, hidden: bool) {
    let flags = if hidden { ENVIRON_HIDDEN } else { 0 };
    environ_put(env, variable, flags);
}

fn entry_view(name: &CString, entry: &Entry) -> EnvironmentEntryView {
    let value = entry
        .value
        .as_ref()
        .map_or(EnvironmentValue::Cleared, |value| {
            EnvironmentValue::Value(value.as_ptr())
        });
    EnvironmentEntryView {
        name: name.as_ptr(),
        value,
        flags: entry.flags,
    }
}

pub(crate) unsafe fn find_entry(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
) -> Option<EnvironmentEntryView> {
    environ_inner(env)
        .entries
        .get_key_value(CStr::from_ptr(name))
        .map(|(name, entry)| entry_view(name, entry))
}

pub(crate) unsafe fn visit_entries(env: *mut environ, mut visit: impl FnMut(EnvironmentEntryView)) {
    for (name, entry) in &environ_inner(env).entries {
        visit(entry_view(name, entry));
    }
}

pub(crate) unsafe fn snapshot(env: *mut environ) -> Vec<EnvironmentEntryView> {
    let mut entries = Vec::new();
    visit_entries(env, |entry| entries.push(entry));
    entries
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_update(oo: *mut options, src: *mut environ, dst: *mut environ) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut found: ::core::ffi::c_int = 0;
    o = options_get(
        oo,
        b"update-environment\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        return;
    }
    let source = &environ_inner(src).entries;
    a = options_array_first(o);
    while !a.is_null() {
        let pattern = options_array_item_string(a);
        found = 0 as ::core::ffi::c_int;
        for (name, entry) in source {
            if fnmatch(pattern, name.as_ptr(), 0 as ::core::ffi::c_int) == 0 {
                let value = entry
                    .value
                    .as_ref()
                    .map_or(::core::ptr::null(), |value| value.as_ptr());
                set_value(dst, name.as_ptr(), value, 0 as ::core::ffi::c_int);
                found = 1 as ::core::ffi::c_int;
            }
        }
        if found == 0 {
            environ_clear(dst, pattern);
        }
        a = options_array_next(a);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_push(env: *mut environ) {
    environ = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    for (name, entry) in &environ_inner(env).entries {
        if let Some(value) = &entry.value {
            if !name.as_bytes().is_empty() && entry.flags & ENVIRON_HIDDEN == 0 {
                setenv(name.as_ptr(), value.as_ptr(), 1 as ::core::ffi::c_int);
            }
        }
    }
}
pub(crate) unsafe fn environ_log(env: *mut environ, prefix: &CStr) {
    for (name, entry) in &environ_inner(env).entries {
        if let Some(value) = &entry.value {
            if !name.as_bytes().is_empty() {
                log_debug(
                    b"%s%s=%s\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix.as_ptr(),
                    name.as_ptr(),
                    value.as_ptr(),
                );
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_for_session(
    mut s: *mut session,
    mut no_TERM: ::core::ffi::c_int,
) -> *mut environ {
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_int = 0;
    env = environ_create() as *mut environ;
    environ_copy(global_environ, env);
    if !s.is_null() {
        environ_copy((*s).environ, env);
    }
    if no_TERM == 0 {
        value = options_get_string(
            global_options,
            b"default-terminal\0".as_ptr() as *const ::core::ffi::c_char,
        );
        environ_set(
            env,
            b"TERM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            |formatted| formatted.c_str(value),
        );
        environ_set(
            env,
            b"TERM_PROGRAM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            |formatted| formatted.bytes(b"tmux"),
        );
        environ_set(
            env,
            b"TERM_PROGRAM_VERSION\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            |formatted| formatted.c_str(getversion()),
        );
        environ_set(
            env,
            b"COLORTERM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            |formatted| formatted.bytes(b"truecolor"),
        );
    }
    if !s.is_null() {
        idx = (*s).id.get() as ::core::ffi::c_int;
    } else {
        idx = -1 as ::core::ffi::c_int;
    }
    environ_set(
        env,
        b"TMUX\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        |formatted| {
            formatted.c_str(socket_path);
            write!(formatted, ",{},{}", getpid() as ::core::ffi::c_long, idx);
        },
    );
    return env;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_bytes_order_tri_state_and_exact_flags_are_preserved() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"z".as_ptr(), 9, |formatted| formatted.bytes(b"last"));
            environ_clear(env, c"a\x7f".as_ptr());
            environ_set(env, b"a\xff\0".as_ptr().cast(), 0x1234, |formatted| {
                formatted.bytes(b"value-\xfe")
            });
            environ_set(env, c"a".as_ptr(), -7, |formatted| formatted.bytes(b""));

            let mut actual = Vec::new();
            visit_entries(env, |entry| {
                let name = CStr::from_ptr(entry.name()).to_bytes().to_vec();
                let value = match entry.value() {
                    EnvironmentValue::Cleared => None,
                    EnvironmentValue::Value(value) => {
                        Some(CStr::from_ptr(value).to_bytes().to_vec())
                    }
                };
                actual.push((name, value, entry.flags()));
            });

            assert_eq!(
                actual,
                [
                    (b"a".to_vec(), Some(Vec::new()), -7),
                    (b"a\x7f".to_vec(), None, 0),
                    (b"a\xff".to_vec(), Some(b"value-\xfe".to_vec()), 0x1234),
                    (b"z".to_vec(), Some(b"last".to_vec()), 9),
                ]
            );
            environ_free(env);
        }
    }

    #[test]
    fn copy_overlays_values_and_preserves_destination_flags_for_cleared_entries() {
        unsafe {
            let source = environ_create();
            let destination = environ_create();
            environ_set(source, c"VALUE".as_ptr(), 1, |formatted| {
                formatted.bytes(b"old")
            });
            environ_set(source, c"VALUE".as_ptr(), 0x2345, |formatted| {
                formatted.bytes(b"new")
            });
            environ_set(source, c"KEEP_FLAGS".as_ptr(), 0x55, |formatted| {
                formatted.bytes(b"source")
            });
            environ_clear(source, c"KEEP_FLAGS".as_ptr());
            environ_clear(source, c"NEW_CLEAR".as_ptr());
            environ_set(destination, c"KEEP_FLAGS".as_ptr(), 0x77, |formatted| {
                formatted.bytes(b"destination")
            });

            environ_copy(source, destination);

            let value = find_entry(destination, c"VALUE".as_ptr()).unwrap();
            assert_eq!(value.flags(), 0x2345);
            let EnvironmentValue::Value(value_pointer) = value.value() else {
                panic!("copied value was cleared");
            };
            assert_eq!(CStr::from_ptr(value_pointer).to_bytes(), b"new");

            let kept = find_entry(destination, c"KEEP_FLAGS".as_ptr()).unwrap();
            assert!(matches!(kept.value(), EnvironmentValue::Cleared));
            assert_eq!(kept.flags(), 0x77);

            let new_clear = find_entry(destination, c"NEW_CLEAR".as_ptr()).unwrap();
            assert!(matches!(new_clear.value(), EnvironmentValue::Cleared));
            assert_eq!(new_clear.flags(), 0);

            environ_free(source);
            environ_free(destination);
        }
    }

    #[test]
    fn put_splits_at_first_equals_and_ignores_missing_separator() {
        unsafe {
            let env = environ_create();
            environ_put(env, c"NAME=one=two".as_ptr(), 0x2468);
            environ_put(env, c"EMPTY=".as_ptr(), -3);
            environ_put(env, c"IGNORED".as_ptr(), 99);

            let name = find_entry(env, c"NAME".as_ptr()).unwrap();
            assert_eq!(name.flags(), 0x2468);
            let EnvironmentValue::Value(value) = name.value() else {
                panic!("put value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"one=two");

            let empty = find_entry(env, c"EMPTY".as_ptr()).unwrap();
            assert_eq!(empty.flags(), -3);
            let EnvironmentValue::Value(value) = empty.value() else {
                panic!("empty put value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"");
            assert!(find_entry(env, c"IGNORED".as_ptr()).is_none());

            environ_free(env);
            environ_free(::core::ptr::null_mut());
        }
    }

    #[test]
    fn a_formatted_value_ends_at_its_first_nul() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 3, |formatted| {
                formatted.bytes(b"visible\0hidden")
            });

            let entry = find_entry(env, c"NAME".as_ptr()).unwrap();
            assert_eq!(entry.flags(), 3);
            let EnvironmentValue::Value(value) = entry.value() else {
                panic!("value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"visible");
            environ_free(env);
        }
    }

    #[test]
    fn setting_replaces_value_and_flags() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"NAME".as_ptr(), 1, |formatted| {
                formatted.bytes(b"old")
            });
            environ_set(env, c"NAME".as_ptr(), 0x2345, |formatted| {
                formatted.bytes(b"new-\xfe")
            });

            let entry = find_entry(env, c"NAME".as_ptr()).unwrap();
            assert_eq!(entry.flags(), 0x2345);
            let EnvironmentValue::Value(value) = entry.value() else {
                panic!("replaced value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"new-\xfe");
            environ_free(env);
        }
    }

    #[test]
    fn a_cleared_source_value_formats_as_linux_null() {
        unsafe {
            let env = environ_create();
            set_value(
                env,
                c"PATH".as_ptr(),
                ::core::ptr::null(),
                0 as ::core::ffi::c_int,
            );

            let entry = find_entry(env, c"PATH".as_ptr()).unwrap();
            assert_eq!(entry.flags(), 0);
            assert!(!entry.is_hidden());
            let EnvironmentValue::Value(value) = entry.value() else {
                panic!("NULL %s was stored as cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"(null)");
            environ_free(env);
        }
    }

    #[test]
    fn set_value_passes_flags_through_unchanged() {
        unsafe {
            let env = environ_create();
            set_value(env, c"WIDE".as_ptr(), c"value".as_ptr(), 0x1234);
            set_value(env, c"NEGATIVE".as_ptr(), c"value".as_ptr(), -7);

            assert_eq!(find_entry(env, c"WIDE".as_ptr()).unwrap().flags(), 0x1234);
            assert_eq!(find_entry(env, c"NEGATIVE".as_ptr()).unwrap().flags(), -7);
            environ_free(env);
        }
    }

    #[test]
    fn tmux_and_pane_formats_keep_signed_widths_and_percent() {
        unsafe {
            let env = environ_create();
            let socket = c"/tmp/sock";
            environ_set(env, c"TMUX".as_ptr(), 0, |formatted| {
                formatted.c_str(socket.as_ptr());
                write!(formatted, ",{},{}", -2i64, -1i32);
            });
            environ_set(env, c"TMUX_PANE".as_ptr(), 0, |formatted| {
                write!(formatted, "%{}", u32::MAX);
            });

            let tmux = find_entry(env, c"TMUX".as_ptr()).unwrap();
            let EnvironmentValue::Value(value) = tmux.value() else {
                panic!("TMUX was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"/tmp/sock,-2,-1");

            let pane = find_entry(env, c"TMUX_PANE".as_ptr()).unwrap();
            let EnvironmentValue::Value(value) = pane.value() else {
                panic!("TMUX_PANE was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"%4294967295");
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

        use std::ffi::CStr;

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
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
            prove_fatal(
                "environment-message",
                MESSAGE_SIZE,
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// `try_build_c_string` copies the assembled bytes into a second, independent
        /// NUL-terminated buffer. Failing that reservation is a different allocation
        /// from the ByteWriter that built the value.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal(
                "environment-nul",
                MESSAGE_SIZE + 1,
                "fatal: Cannot allocate memory: xvasprintf",
            );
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
                output.status.code(),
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
                run_root.join(PROCEEDED).is_file(),
                "control child never stored its value",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the environment allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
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
                !run_root.join(PROCEEDED).exists(),
                "{case} stored a value after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the environment allocation directory");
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
                environ_set(env, c"NAME".as_ptr(), 0, |formatted| formatted.bytes(&text));
            }

            let entry = unsafe { find_entry(env, c"NAME".as_ptr()) }.unwrap();
            let EnvironmentValue::Value(value) = entry.value() else {
                panic!("the value was cleared");
            };
            assert_eq!(
                unsafe { CStr::from_ptr(value) }.to_bytes(),
                text,
                "the value did not reach the map",
            );
            std::fs::write(PROCEEDED, b"1")
                .expect("failed to record environment allocation progress");
            unsafe { environ_free(env) };
        }
    }
}
