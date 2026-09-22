use super::*;
use crate::environment::{
    ENVIRON_HIDDEN, environ_clear, environ_create, environ_free, environ_set, environ_unset,
    find_entry, snapshot,
};
use std::ffi::{CStr, CString};

/// Environment items in customize mode carry the flags observed when the tree was
/// built, so the tests drive the real helper with a real item instead of poking the
/// environment map directly.
unsafe fn environment_item(
    env: *mut environ,
    name: &CStr,
    saved_flags: ::core::ffi::c_int,
) -> window_customize_itemdata {
    window_customize_itemdata {
        data: ::core::ptr::null_mut(),
        r#type: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
        option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
        scope: window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
        table: ::core::ptr::null_mut(),
        key: 0 as key_code,
        oo: ::core::ptr::null_mut(),
        environ: env,
        environ_flags: saved_flags,
        name: name.as_ptr().cast_mut(),
        array_key: ::core::ptr::null_mut(),
    }
}

unsafe fn edited_entry(
    env: *mut environ,
    name: &CStr,
    saved_flags: ::core::ffi::c_int,
    typed: &[u8],
) -> (Option<Vec<u8>>, ::core::ffi::c_int) {
    let mut item = environment_item(env, name, saved_flags);
    let typed = CString::new(typed).expect("typed value carries no NUL");
    window_customize_set_environment_value(&raw mut item, typed.as_ptr());

    let entry = find_entry(env, name.as_ptr()).expect("the edit must leave an entry behind");
    let value = match entry.value() {
        EnvironmentValue::Cleared => None,
        EnvironmentValue::Value(value) => Some(CStr::from_ptr(value).to_bytes().to_vec()),
    };
    (value, entry.flags())
}

#[test]
fn a_live_entry_keeps_every_flag_bit_across_an_edit() {
    unsafe {
        let env = environ_create();
        environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
            formatted.bytes(b"old")
        });

        let (value, flags) = edited_entry(env, c"NAME", 0, b"new-\xfe");
        assert_eq!(value.as_deref(), Some(&b"new-\xfe"[..]));
        assert_eq!(flags, 0x1234);
        environ_free(env);
    }
}

#[test]
fn a_live_entry_outranks_the_stale_flags_saved_on_the_item() {
    unsafe {
        let env = environ_create();
        environ_set(env, c"NAME".as_ptr(), 0x1235, |formatted| {
            formatted.bytes(b"live")
        });

        let (value, flags) = edited_entry(env, c"NAME", 0x1234, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert_eq!(flags, 0x1235);
        environ_free(env);
    }
}

#[test]
fn a_missing_entry_falls_back_to_the_flags_saved_on_the_item() {
    unsafe {
        let env = environ_create();

        let (value, flags) = edited_entry(env, c"NAME", 0x1235, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert_eq!(flags, 0x1235);
        environ_free(env);
    }
}

#[test]
fn negative_saved_flags_are_not_collapsed_to_hidden() {
    unsafe {
        let env = environ_create();

        let (_, flags) = edited_entry(env, c"NAME", -7, b"typed");
        assert_eq!(flags, -7);
        environ_free(env);
    }
}

#[test]
fn flags_snapshotted_for_the_tree_survive_a_later_edit() {
    unsafe {
        let env = environ_create();
        environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
            formatted.bytes(b"old")
        });

        // The tree records the flags seen at build time; the entry can be gone by
        // the time the prompt callback runs, which is exactly the fallback path.
        let built = snapshot(env)
            .into_iter()
            .find(|entry| CStr::from_ptr(entry.name()) == c"NAME")
            .expect("the built tree saw the entry");
        let saved_flags = built.flags();
        environ_unset(env, c"NAME".as_ptr());

        let (value, flags) = edited_entry(env, c"NAME", saved_flags, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert_eq!(flags, 0x1234);
        environ_free(env);
    }
}

#[test]
fn a_cleared_live_entry_keeps_its_flags_when_given_a_value() {
    unsafe {
        let env = environ_create();
        environ_set(env, c"NAME".as_ptr(), 0x1234, |formatted| {
            formatted.bytes(b"old")
        });
        environ_clear(env, c"NAME".as_ptr());

        let (value, flags) = edited_entry(env, c"NAME", 0, b"typed");
        assert_eq!(value.as_deref(), Some(&b"typed"[..]));
        assert_eq!(flags, 0x1234);
        environ_free(env);
    }
}

#[test]
fn hidden_entries_stay_hidden_across_an_edit() {
    unsafe {
        let env = environ_create();
        environ_set(env, c"NAME".as_ptr(), ENVIRON_HIDDEN, |formatted| {
            formatted.bytes(b"old")
        });

        let (_, flags) = edited_entry(env, c"NAME", 0, b"typed");
        assert_eq!(flags, ENVIRON_HIDDEN);
        environ_free(env);
    }
}
