//! What a payload keeps, what it replaces, and what it releases.
//!
//! The reference-counted variants are driven against objects that carry only
//! the fields the payload reads, so a count can be observed without standing up
//! a session tree. Their counts start above zero: reaching zero is the owning
//! module's business, not the payload's.

use std::ffi::{CStr, CString};
use std::mem::{ManuallyDrop, MaybeUninit};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::mux::{PaneId, SessionId};

use super::*;

/// Objects the payload paths can read without constructing the rest of one.
/// Only the fields those paths touch are written, and the box is leaked so Drop
/// never runs on the uninitialised remainder.
fn test_session(id: u_int, name: &'static CStr, references: c_int) -> *mut session {
    let mut storage = Box::new(MaybeUninit::<session>::uninit());
    let s = storage.as_mut_ptr().cast::<session>();
    unsafe {
        (&raw mut (*s).id).write(SessionId::new(id));
        (&raw mut (*s).name).write(name.as_ptr().cast_mut());
        (&raw mut (*s).references).write(references);
    }
    let _ = ManuallyDrop::new(storage);
    s
}

fn test_pane(id: u_int, references: c_int) -> *mut window_pane {
    let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
    let wp = storage.as_mut_ptr().cast::<window_pane>();
    unsafe {
        (&raw mut (*wp).id).write(PaneId::new(id));
        (&raw mut (*wp).references).write(references);
    }
    let _ = ManuallyDrop::new(storage);
    wp
}

fn test_client(name: &'static CStr, references: c_int) -> *mut client {
    let mut storage = Box::new(MaybeUninit::<client>::uninit());
    let c = storage.as_mut_ptr().cast::<client>();
    unsafe {
        (&raw mut (*c).name).write(name.as_ptr().cast_mut());
        (&raw mut (*c).references).write(references);
    }
    let _ = ManuallyDrop::new(storage);
    c
}

/// What a named item prints as. The payload hands the value over, so it is
/// released by going out of scope here rather than by a free the caller owes.
unsafe fn printed_bytes(ep: *mut event_payload, name: *const c_char) -> Vec<u8> {
    event_payload_print(ep, name)
        .expect("the payload has an item under this name")
        .into_bytes()
}

unsafe fn visited(ep: *mut event_payload) -> Vec<(CString, Vec<u8>)> {
    let mut items = Vec::new();
    event_payload_visit_public(ep, |name, value| {
        items.push((name.to_owned(), value.to_vec()));
    });
    items
}

#[test]
fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
    unsafe {
        let ep = event_payload_create();
        let raw = [0xff_u8, b'=', 0];

        event_payload_set_uint(ep, c"z".as_ptr(), u_int::MAX);
        event_payload_set_string(ep, c"raw".as_ptr(), |value| value.bytes(&raw));
        event_payload_set_time(ep, c"middle".as_ptr(), time_t::MIN);
        event_payload_set_string(ep, c"empty".as_ptr(), |_| {});
        event_payload_set_int(ep, c"a".as_ptr(), c_int::MIN);
        event_payload_set_pointer(ep, c"pointer".as_ptr(), 0x1234_usize as *mut c_void, None);
        event_payload_set_pointer(ep, c"null".as_ptr(), NULL, None);

        assert_eq!(printed_bytes(ep, c"raw".as_ptr()), &raw[..2]);
        assert_eq!(printed_bytes(ep, c"empty".as_ptr()), b"");
        assert!(
            event_payload_print(ep, c"absent".as_ptr()).is_none(),
            "a missing item must stay distinguishable from one that prints as nothing"
        );
        assert_eq!(
            printed_bytes(ep, c"middle".as_ptr()),
            time_t::MIN.to_string().as_bytes()
        );
        assert_eq!(
            printed_bytes(ep, c"a".as_ptr()),
            c_int::MIN.to_string().as_bytes()
        );
        assert_eq!(
            printed_bytes(ep, c"z".as_ptr()),
            u_int::MAX.to_string().as_bytes()
        );
        assert_eq!(printed_bytes(ep, c"pointer".as_ptr()), b"0x1234");
        assert_eq!(printed_bytes(ep, c"null".as_ptr()), b"(nil)");

        let names: Vec<CString> = visited(ep).into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                c"a".to_owned(),
                c"empty".to_owned(),
                c"middle".to_owned(),
                c"null".to_owned(),
                c"pointer".to_owned(),
                c"raw".to_owned(),
                c"z".to_owned(),
            ]
        );

        let mut expected_log = Vec::new();
        expected_log.extend_from_slice(b"a=");
        expected_log.extend_from_slice(c_int::MIN.to_string().as_bytes());
        expected_log.extend_from_slice(b", empty=, middle=");
        expected_log.extend_from_slice(time_t::MIN.to_string().as_bytes());
        expected_log.extend_from_slice(b", null=(nil), pointer=0x1234, raw=");
        expected_log.extend_from_slice(&raw[..2]);
        expected_log.extend_from_slice(b", z=");
        expected_log.extend_from_slice(u_int::MAX.to_string().as_bytes());
        assert_eq!(payload_log_bytes(ep), expected_log);

        event_payload_free(ep);
    }
}

/// The names a payload sorts by are raw bytes, which `strcmp` ordered as
/// unsigned. A name is also kept whole: an item is found by every byte of it,
/// not by a prefix.
#[test]
fn payload_orders_and_finds_names_by_raw_unsigned_bytes() {
    unsafe {
        let ep = event_payload_create();

        for (index, name) in [c"\x7f", c"\xff", c"\x01", c"name", c"name_long"]
            .into_iter()
            .enumerate()
        {
            event_payload_set_int(ep, name.as_ptr(), index as c_int);
        }

        let names: Vec<CString> = visited(ep).into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                c"\x01".to_owned(),
                c"name".to_owned(),
                c"name_long".to_owned(),
                c"\x7f".to_owned(),
                c"\xff".to_owned(),
            ],
            "names were not ordered as unsigned bytes"
        );

        let mut value: c_int = -1;
        assert_eq!(
            event_payload_get_int(ep, c"name".as_ptr(), &raw mut value),
            0
        );
        assert_eq!(value, 3);
        assert_eq!(
            event_payload_get_int(ep, c"name_long".as_ptr(), &raw mut value),
            0
        );
        assert_eq!(value, 4);
        assert_eq!(
            event_payload_get_int(ep, c"nam".as_ptr(), &raw mut value),
            -1,
            "a prefix of a name must not find that name"
        );

        event_payload_free(ep);
    }
}

/// A string value ends at its first NUL, which is where `xvasprintf`'s result
/// ended. Everything that reads it back sees the same cut.
#[test]
fn payload_string_values_end_at_their_first_nul() {
    unsafe {
        let ep = event_payload_create();
        event_payload_set_string(ep, c"text".as_ptr(), |value| {
            value.bytes(b"kept\0dropped");
        });

        assert_eq!(
            CStr::from_ptr(event_payload_get_string(ep, c"text".as_ptr())).to_bytes(),
            b"kept",
        );
        assert_eq!(printed_bytes(ep, c"text".as_ptr()), b"kept");
        assert_eq!(payload_log_bytes(ep), b"text=kept");
        assert_eq!(visited(ep), [(c"text".to_owned(), b"kept".to_vec())]);

        event_payload_free(ep);
    }
}

/// Items whose name starts with `_` belong to the dispatcher, so a consumer
/// walking the payload never sees them -- but naming one still finds it.
#[test]
fn payload_hides_internal_items_from_a_walk_but_not_from_a_lookup() {
    unsafe {
        let ep = event_payload_create();
        let owner = 0x2000_usize as *mut c_void;

        event_payload_set_pointer(ep, c"_cmdq_item".as_ptr(), owner, None);
        event_payload_set_int(ep, c"shown".as_ptr(), 7);

        assert_eq!(visited(ep), [(c"shown".to_owned(), b"7".to_vec())]);
        assert_eq!(event_payload_get_pointer(ep, c"_cmdq_item".as_ptr()), owner);

        event_payload_free(ep);
    }
}

static REPLACED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

fn count_replaced_pointer_free(_: *mut c_void) {
    REPLACED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
}

/// Replacing an item under a name it already has leaves one value behind and
/// releases the one it displaced, once, for every variant that owns something.
#[test]
fn payload_replacement_keeps_one_value_and_releases_the_displaced_one() {
    unsafe {
        let ep = event_payload_create();
        let old_session = test_session(1, c"old-session", 5);
        let new_session = test_session(2, c"new-session", 5);
        let old_pane = test_pane(3, 5);
        let new_pane = test_pane(4, 5);
        let old_client = test_client(c"old-client", 5);
        let new_client = test_client(c"new-client", 5);

        event_payload_set_string(ep, c"value".as_ptr(), |value| value.bytes(b"first"));
        event_payload_set_session(ep, c"session".as_ptr(), old_session);
        event_payload_set_pane(ep, c"pane".as_ptr(), old_pane);
        event_payload_set_client(ep, c"client".as_ptr(), old_client);
        event_payload_set_pointer(
            ep,
            c"pointer".as_ptr(),
            0x10_usize as *mut c_void,
            Some(count_replaced_pointer_free),
        );

        // Replacing a string with a scalar also proves a name keeps whatever
        // variant was stored last, not the variant it was created with.
        event_payload_set_int(ep, c"value".as_ptr(), 9);
        event_payload_set_session(ep, c"session".as_ptr(), new_session);
        event_payload_set_pane(ep, c"pane".as_ptr(), new_pane);
        event_payload_set_client(ep, c"client".as_ptr(), new_client);
        event_payload_set_pointer(ep, c"pointer".as_ptr(), 0x20_usize as *mut c_void, None);

        assert_eq!(
            REPLACED_POINTER_FREES.load(Ordering::Relaxed),
            1,
            "the displaced pointer was not released exactly once"
        );
        assert!(event_payload_get_string(ep, c"value".as_ptr()).is_null());
        let mut number: c_int = 0;
        assert_eq!(
            event_payload_get_int(ep, c"value".as_ptr(), &raw mut number),
            0
        );
        assert_eq!(number, 9);
        assert_eq!(
            event_payload_get_session(ep, c"session".as_ptr()),
            new_session
        );
        assert_eq!(event_payload_get_pane(ep, c"pane".as_ptr()), new_pane);
        assert_eq!(event_payload_get_client(ep, c"client".as_ptr()), new_client);
        assert_eq!(
            event_payload_get_pointer(ep, c"pointer".as_ptr()),
            0x20_usize as *mut c_void
        );

        assert_eq!(
            (*old_session).references,
            5,
            "displaced session kept a reference"
        );
        assert_eq!((*old_pane).references, 5, "displaced pane kept a reference");
        assert_eq!(
            (*old_client).references,
            5,
            "displaced client kept a reference"
        );
        assert_eq!((*new_session).references, 6);
        assert_eq!((*new_pane).references, 6);
        assert_eq!((*new_client).references, 6);

        // The replaced payload still prints one item per name.
        assert_eq!(
            visited(ep),
            [
                (c"client".to_owned(), b"new-client".to_vec()),
                (c"pane".to_owned(), b"%4".to_vec()),
                (c"pointer".to_owned(), b"0x20".to_vec()),
                (c"session".to_owned(), b"$2".to_vec()),
                (c"value".to_owned(), b"9".to_vec()),
            ]
        );

        event_payload_free(ep);
        assert_eq!(REPLACED_POINTER_FREES.load(Ordering::Relaxed), 1);
        assert_eq!((*new_session).references, 5);
        assert_eq!((*new_pane).references, 5);
        assert_eq!((*new_client).references, 5);
    }
}

static FREED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

fn count_freed_pointer_free(_: *mut c_void) {
    FREED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
}

/// Freeing a payload releases every reference it took, once each, and runs a
/// pointer's callback once.
#[test]
fn freeing_a_payload_releases_every_reference_exactly_once() {
    unsafe {
        let ep = event_payload_create();
        let s = test_session(11, c"session", 4);
        let wp = test_pane(12, 4);
        let c = test_client(c"client", 4);

        event_payload_set_session(ep, c"session".as_ptr(), s);
        event_payload_set_pane(ep, c"pane".as_ptr(), wp);
        event_payload_set_client(ep, c"client".as_ptr(), c);
        event_payload_set_pointer(
            ep,
            c"pointer".as_ptr(),
            0x30_usize as *mut c_void,
            Some(count_freed_pointer_free),
        );
        assert_eq!(
            ((*s).references, (*wp).references, (*c).references),
            (5, 5, 5)
        );

        event_payload_free(ep);

        assert_eq!(
            ((*s).references, (*wp).references, (*c).references),
            (4, 4, 4)
        );
        assert_eq!(FREED_POINTER_FREES.load(Ordering::Relaxed), 1);
    }
}
