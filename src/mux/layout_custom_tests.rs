//! Byte-level checks for the layout serializer in [`crate::mux::layout_custom`].
//!
//! The serializer stopped building its string through the C allocator and
//! `xvasprintf`, so the questions worth asking are whether it still emits the
//! same bytes, still computes the same checksum, and still refuses to hand out a
//! half-written layout.
//!
//! The v1 fixtures below are layout strings printed in the fixed tmux manual, so
//! the checksum and the envelope are compared against real upstream output
//! rather than against a second copy of this implementation.

use crate::platform::bytes::try_build_bytes;

use super::*;

/// A cell tree owned by the test, freed as a whole.
struct TestLayout {
    root: *mut layout_cell,
}

impl TestLayout {
    /// Builds a node of `r#type` at the given geometry over `children`, each
    /// described as a leaf geometry.
    fn node(
        r#type: layout_type,
        geometry: (u_int, u_int, i32, i32),
        children: &[(u_int, u_int, i32, i32)],
    ) -> Self {
        unsafe {
            let root = layout_create_cell(::core::ptr::null_mut::<layout_cell>());
            (*root).r#type = r#type;
            set_geometry(root, geometry);
            for &child in children {
                let lc = layout_create_cell(root);
                set_geometry(lc, child);
                append_child(root, lc);
            }
            Self { root }
        }
    }

    fn leaf(geometry: (u_int, u_int, i32, i32)) -> Self {
        unsafe {
            let root = layout_create_cell(::core::ptr::null_mut::<layout_cell>());
            set_geometry(root, geometry);
            Self { root }
        }
    }
}

impl Drop for TestLayout {
    fn drop(&mut self) {
        unsafe { layout_free_cell(self.root, 0 as ::core::ffi::c_int) };
    }
}

unsafe fn set_geometry(lc: *mut layout_cell, (sx, sy, xoff, yoff): (u_int, u_int, i32, i32)) {
    (*lc).g.sx = sx;
    (*lc).g.sy = sy;
    (*lc).g.xoff = xoff;
    (*lc).g.yoff = yoff;
}

/// TAILQ_INSERT_TAIL, spelled out because the list is still the C one.
unsafe fn append_child(parent: *mut layout_cell, lc: *mut layout_cell) {
    (*lc).entry.tqe_next = ::core::ptr::null_mut::<layout_cell>();
    (*lc).entry.tqe_prev = (*parent).cells.tqh_last;
    *(*parent).cells.tqh_last = lc;
    (*parent).cells.tqh_last = &raw mut (*lc).entry.tqe_next;
}

/// Serializes a tree the way `layout_dump` does, without the envelope.
fn appended_v1(layout: &TestLayout) -> Vec<u8> {
    let mut appended = Ok(());
    let body = try_build_bytes(|ls| appended = unsafe { layout_append_v1(layout.root, ls) })
        .expect("layout must fit");
    assert!(appended.is_ok(), "layout must be serializable");
    body
}

#[test]
fn checksum_matches_the_manual_layouts() {
    // Each fixture is one documented layout string: the four hex digits are the
    // checksum of everything after the comma.
    for (checksum, body) in [
        (0xdcbdu16, b"200x200,0,0[200x100,0,0,2,200x99,0,101,4]".as_slice()),
        (0xf5ab, b"200x200,0,0[200x50,0,0,0,200x149,0,51,3]"),
        (
            0x4ada,
            b"237x79,0,0[237x67,0,0{156x67,0,0,5,80x67,157,0[80x27,157,0,19,80x22,157,28,20,80x16,157,51,21]},237x11,0,68,22]",
        ),
    ] {
        assert_eq!(layout_checksum(body), checksum, "{body:?}");
    }
}

#[test]
fn checksum_reads_bytes_as_signed_chars() {
    // A layout string reaching `layout_parse` is arbitrary user input. C summed
    // it through a signed `char`, so 0xe9 subtracts 23 rather than adding 233.
    assert_eq!(layout_checksum(b"\xe9"), 0xffe9);
    assert_eq!(layout_checksum(b"\x7f"), 0x007f);
    assert_eq!(layout_checksum(b""), 0);
}

#[test]
fn old_format_envelope_matches_the_manual_layouts() {
    let body = b"200x200,0,0[200x100,0,0,2,200x99,0,101,4]".as_slice();

    let out = layout_wrap_body(body, LAYOUT_CUSTOM_OLD_FORMAT).expect("envelope must fit");

    assert_eq!(out, b"dcbd,200x200,0,0[200x100,0,0,2,200x99,0,101,4]");
}

#[test]
fn old_format_envelope_pads_the_checksum_to_four_digits() {
    // "\x01" sums to 1, which the old `%04hx` printed with leading zeroes.
    let out = layout_wrap_body(b"\x01", LAYOUT_CUSTOM_OLD_FORMAT).expect("envelope must fit");

    assert_eq!(out, b"0001,\x01");
}

#[test]
fn json_envelope_wraps_the_body_unchanged() {
    let body = br#"{"t":"p","w":80,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%3"}"#.as_slice();

    let out = layout_wrap_body(body, 0 as ::core::ffi::c_int).expect("envelope must fit");

    assert_eq!(
        out,
        br#"{"V":2,"L":{"t":"p","w":80,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%3"}}"#
    );
}

#[test]
fn old_format_writes_a_leaf_without_a_pane_id() {
    let layout = TestLayout::leaf((80, 24, 0, 0));

    assert_eq!(appended_v1(&layout), b"80x24,0,0");
}

#[test]
fn old_format_separates_children_without_a_trailing_comma() {
    let topbottom = TestLayout::node(
        layout_type::LAYOUT_TOPBOTTOM,
        (200, 200, 0, 0),
        &[(200, 100, 0, 0), (200, 99, 0, 101)],
    );
    assert_eq!(
        appended_v1(&topbottom),
        b"200x200,0,0[200x100,0,0,200x99,0,101]"
    );

    let leftright = TestLayout::node(
        layout_type::LAYOUT_LEFTRIGHT,
        (237, 67, 0, 0),
        &[(156, 67, 0, 0), (80, 67, 157, 0)],
    );
    assert_eq!(
        appended_v1(&leftright),
        b"237x67,0,0{156x67,0,0,80x67,157,0}"
    );
}

#[test]
fn old_format_keeps_negative_offsets() {
    // Offsets are a signed `int` in the cell and were printed with `%d`.
    let layout = TestLayout::leaf((80, 24, -1, -2));

    assert_eq!(appended_v1(&layout), b"80x24,-1,-2");
}

#[test]
fn json_format_refuses_a_node_without_children() {
    let layout = TestLayout::node(layout_type::LAYOUT_TOPBOTTOM, (200, 200, 0, 0), &[]);

    let mut appended = Ok(());
    let _ = try_build_bytes(|ls| appended = unsafe { layout_append_v2(layout.root, ls) });

    assert!(appended.is_err(), "an empty node has no JSON form");
}

#[test]
fn both_formats_refuse_a_missing_cell() {
    let mut v1 = Ok(());
    let mut v2 = Ok(());
    let _ = try_build_bytes(|ls| {
        v1 = unsafe { layout_append_v1(::core::ptr::null_mut::<layout_cell>(), ls) };
        v2 = unsafe { layout_append_v2(::core::ptr::null_mut::<layout_cell>(), ls) };
    });

    assert!(v1.is_err());
    assert!(v2.is_err());
}

#[test]
fn a_refused_allocation_abandons_the_whole_layout() {
    let layout = TestLayout::node(
        layout_type::LAYOUT_TOPBOTTOM,
        (200, 200, 0, 0),
        &[(200, 100, 0, 0), (200, 99, 0, 101)],
    );

    // `layout_dump` treats this as fatal, so what has to hold here is that no
    // truncated layout survives the failure to be dumped or checksummed.
    let body = try_build_bytes(|ls| {
        ls.fail_allocation_for_test();
        let appended = unsafe { layout_append_v1(layout.root, ls) };
        assert!(appended.is_ok(), "the tree itself is still serializable");
    });

    assert!(
        body.is_err(),
        "a refused allocation must not produce a body"
    );
}
