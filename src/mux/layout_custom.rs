use std::collections::TryReserveError;
use std::ffi::CStr;

use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__ctype_b_loc, free, memmove, qsort, sscanf, strcmp};

pub use crate::format::json::json_node;
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::layout_cells;
pub use crate::mux::window::layout_type;
pub use crate::mux::window::{window, window_pane};

use crate::events::events_fire_window;
use crate::mux::layout::{
    layout_cell_has_tiled_child, layout_cell_is_tiled, layout_count_cells, layout_create_cell,
    layout_destroy_cell, layout_fix_offsets, layout_fix_panes, layout_free_cell, layout_make_leaf,
    layout_print_cell, layout_replace_with_node, layout_set_size,
};
use crate::mux::window::{
    window_count_panes, window_pane_index, window_pane_is_floating, window_pane_last_index,
    window_pane_stack_push, window_pane_stack_remove, window_pane_zindex, window_resize, window_set_active_pane,
};

use crate::app::log::fatal;
use crate::format::json::{
    json_array_first, json_array_next, json_destroy_node, json_find, json_find_array, json_find_boolean,
    json_find_number, json_find_object, json_find_string, json_get_object, json_parse,
};
use crate::mux::resize::recalculate_sizes;
pub use crate::platform::libc_bindings::{CTypeMask as C2Rust_Unnamed, int64_t, size_t, u_char, u_int, u_short};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmemdup, xreallocarray, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_parse_ctx {
    pub version: int64_t,
    pub num_active: ::core::ffi::c_int,
    pub root: *mut layout_cell,
    pub cause: *mut *mut ::core::ffi::c_char,
    pub size: ::core::ffi::c_int,
    pub capacity: ::core::ffi::c_int,
    pub cctxs: *mut layout_parse_cell_ctx,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_parse_cell_ctx {
    pub lc: *mut layout_cell,
    pub active: ::core::ffi::c_int,
    pub last: ::core::ffi::c_int,
    pub index: ::core::ffi::c_int,
    pub zindex: ::core::ffi::c_int,
}
pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const LAYOUT_CUSTOM_OLD_FORMAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const LAYOUT_V1_MAX_DEPTH: ::core::ffi::c_int = 1000 as ::core::ffi::c_int;
unsafe extern "C" fn layout_parse_index_cmp(
    mut a: *const ::core::ffi::c_void,
    mut b: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut cca: *const layout_parse_cell_ctx = a as *const layout_parse_cell_ctx;
    let mut ccb: *const layout_parse_cell_ctx = b as *const layout_parse_cell_ctx;
    let mut retval: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*cca).index < (*ccb).index {
        retval = -1 as ::core::ffi::c_int;
    }
    if (*cca).index > (*ccb).index {
        retval = 1 as ::core::ffi::c_int;
    }
    return retval;
}
unsafe extern "C" fn layout_parse_zindex_cmp(
    mut a: *const ::core::ffi::c_void,
    mut b: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut cca: *const layout_parse_cell_ctx = a as *const layout_parse_cell_ctx;
    let mut ccb: *const layout_parse_cell_ctx = b as *const layout_parse_cell_ctx;
    let mut retval: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*cca).zindex > (*ccb).zindex {
        retval = -1 as ::core::ffi::c_int;
    }
    if (*cca).zindex < (*ccb).zindex {
        retval = 1 as ::core::ffi::c_int;
    }
    return retval;
}
unsafe extern "C" fn layout_parse_last_cmp(
    mut a: *const ::core::ffi::c_void,
    mut b: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut cca: *const layout_parse_cell_ctx = a as *const layout_parse_cell_ctx;
    let mut ccb: *const layout_parse_cell_ctx = b as *const layout_parse_cell_ctx;
    let mut retval: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*cca).last > (*ccb).last {
        retval = -1 as ::core::ffi::c_int;
    }
    if (*cca).last < (*ccb).last {
        retval = 1 as ::core::ffi::c_int;
    }
    return retval;
}
/// A cell that has no serialized form, so the whole dump is abandoned.
///
/// This is the old `-1` return of the append functions; `layout_dump` turns it
/// back into the `NULL` its callers already expect.
struct UnserializableCell;

type AppendResult = Result<(), UnserializableCell>;

unsafe extern "C" fn layout_parse_init_ctx(
    mut pctx: *mut layout_parse_ctx,
    mut cause: *mut *mut ::core::ffi::c_char,
) {
    (*pctx).version = -1 as int64_t;
    (*pctx).num_active = 0 as ::core::ffi::c_int;
    (*pctx).root = ::core::ptr::null_mut::<layout_cell>();
    (*pctx).cause = cause;
    (*pctx).size = 0 as ::core::ffi::c_int;
    (*pctx).capacity = 64 as ::core::ffi::c_int;
    (*pctx).cctxs = xcalloc((*pctx).capacity as size_t, ::core::mem::size_of::<layout_parse_cell_ctx>())
        as *mut layout_parse_cell_ctx;
}
unsafe extern "C" fn layout_parse_free_ctx(mut pctx: *mut layout_parse_ctx) {
    layout_free_cell((*pctx).root, 0 as ::core::ffi::c_int);
    (*pctx).root = ::core::ptr::null_mut::<layout_cell>();
    free((*pctx).cctxs as *mut ::core::ffi::c_void);
    (*pctx).cctxs = ::core::ptr::null_mut::<layout_parse_cell_ctx>();
    (*pctx).size = 0 as ::core::ffi::c_int;
    (*pctx).capacity = 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn layout_parse_add_cctx(
    mut pctx: *mut layout_parse_ctx,
    mut lc: *mut layout_cell,
    mut active: ::core::ffi::c_int,
    mut last: ::core::ffi::c_int,
    mut index: ::core::ffi::c_int,
    mut zindex: ::core::ffi::c_int,
) {
    let mut cctx: *mut layout_parse_cell_ctx = ::core::ptr::null_mut::<layout_parse_cell_ctx>();
    if (*pctx).size >= (*pctx).capacity {
        (*pctx).capacity *= 2 as ::core::ffi::c_int;
        (*pctx).cctxs = xreallocarray(
            (*pctx).cctxs as *mut ::core::ffi::c_void,
            (*pctx).capacity as size_t,
            ::core::mem::size_of::<layout_parse_cell_ctx>(),
        ) as *mut layout_parse_cell_ctx;
    }
    let c2rust_fresh0 = (*pctx).size;
    (*pctx).size += 1;
    cctx = (*pctx)
        .cctxs
        .offset(c2rust_fresh0 as isize);
    (*cctx).lc = lc;
    (*cctx).active = active;
    (*cctx).last = last;
    (*cctx).index = index;
    (*cctx).zindex = zindex;
}
unsafe extern "C" fn layout_parse_remove_cctx(
    mut pctx: *mut layout_parse_ctx,
    mut lc: *mut layout_cell,
) -> ::core::ffi::c_int {
    let mut cctx: *mut layout_parse_cell_ctx = ::core::ptr::null_mut::<layout_parse_cell_ctx>();
    let mut i: ::core::ffi::c_int = 0;
    i = 0 as ::core::ffi::c_int;
    while i < (*pctx).size {
        if lc
            == (*(*pctx)
                .cctxs
                .offset(i as isize))
            .lc
        {
            (*pctx).size -= 1;
            cctx = (*pctx)
                .cctxs
                .offset((*pctx).size as isize);
            memmove(
                (*pctx)
                    .cctxs
                    .offset(i as isize) as *mut ::core::ffi::c_void,
                cctx as *const ::core::ffi::c_void,
                ::core::mem::size_of::<layout_parse_cell_ctx>(),
            );
            return 0 as ::core::ffi::c_int;
        }
        i += 1;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn layout_find_bottomright(mut lc: *mut layout_cell) -> *mut layout_cell {
    if (*lc)
        .r#type
        .0
        == layout_type::LAYOUT_WINDOWPANE.0
    {
        return lc;
    }
    lc = *(*((*lc)
        .cells
        .tqh_last as *mut layout_cells))
        .tqh_last as *mut layout_cell;
    return layout_find_bottomright(lc);
}
/// tmux's v1 layout checksum, over the bytes a C string covered.
fn layout_checksum(layout: &[u8]) -> u_short {
    let mut csum: u_short = 0 as u_short;
    for &byte in layout {
        csum = (csum >> 1) + ((csum & 1) << 15);
        // C summed through a signed `char`, so a byte above 0x7f subtracts.
        // Layouts handed to `layout_parse` are arbitrary user input, not ASCII.
        csum = (csum as ::core::ffi::c_int + byte as i8 as ::core::ffi::c_int) as u_short;
    }
    csum
}

/// Wraps a serialized cell tree in its version envelope: the v1 checksum prefix
/// or the v2 JSON object.
fn layout_wrap_body(body: &[u8], flags: ::core::ffi::c_int) -> Result<Vec<u8>, TryReserveError> {
    try_build_bytes(|out| {
        if flags & LAYOUT_CUSTOM_OLD_FORMAT != 0 {
            write!(out, "{:04x},", layout_checksum(body));
            out.bytes(body);
        } else {
            out.bytes(b"{\"V\":2,\"L\":");
            out.bytes(body);
            out.bytes(b"}");
        }
    })
}

/// Dumps a layout as a string owned by the caller, or `NULL` if the tree has no
/// form in the requested version.
///
/// The returned pointer keeps the old contract: it comes from the C allocator
/// and the caller releases it with `free`.
///
/// A refused allocation is fatal, as it was when this built the string through
/// `xmalloc`/`xvasprintf`: there is no half-dumped layout worth returning, and
/// `NULL` here already means something else. The failure is reported from the
/// same sink under the same name so the line stays comparable with the fixed C
/// tmux.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_dump(
    _w: *mut window,
    lcroot: *mut layout_cell,
    flags: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    if lcroot.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }

    // Step 1: serialize the tree into the body of the requested version.
    let mut appended: AppendResult = Ok(());
    let body = match try_build_bytes(|ls| appended = layout_append(lcroot, ls, flags)) {
        Ok(body) => body,
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    };
    if appended.is_err() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }

    // Step 2: the envelope and the checksum both saw the body through `%s`, so
    // they stop at its first NUL byte.
    let body = c_string_bytes(&body);

    // Step 3: hand the envelope over as a C string the caller still frees.
    match layout_wrap_body(body, flags) {
        Ok(out) => xmemdup(
            out.as_ptr()
                .cast(),
            out.len(),
        ),
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    }
}
/// Appends one cell in the JSON (v2) format.
unsafe fn layout_append_v2(lc: *mut layout_cell, ls: &mut ByteWriter) -> AppendResult {
    if lc.is_null() {
        return Err(UnserializableCell);
    }
    let r#type = (*lc).r#type;
    let letter: u8 = match r#type {
        layout_type::LAYOUT_TOPBOTTOM => b'v',
        layout_type::LAYOUT_LEFTRIGHT => b'h',
        layout_type::LAYOUT_WINDOWPANE => b'p',
        _ => return Err(UnserializableCell),
    };

    ls.bytes(b"{\"t\":\"");
    ls.bytes(&[letter]);
    write!(
        ls,
        "\",\"w\":{},\"h\":{},\"x\":{},\"y\":{}",
        (*lc)
            .g
            .sx,
        (*lc)
            .g
            .sy,
        (*lc)
            .g
            .xoff,
        (*lc)
            .g
            .yoff
    );

    if r#type.0 == layout_type::LAYOUT_WINDOWPANE.0 {
        let wp = (*lc).wp;
        if wp.is_null() {
            return Err(UnserializableCell);
        }
        let mut i: u_int = 0;
        if wp == (*(*wp).window).active {
            ls.bytes(b",\"a\":true");
        } else if window_pane_last_index(wp, &raw mut i) == 0 as ::core::ffi::c_int {
            write!(ls, ",\"l\":{i}");
        }
        if window_pane_index(wp, &raw mut i) != 0 as ::core::ffi::c_int {
            return Err(UnserializableCell);
        }
        write!(ls, ",\"i\":{i}");
        if (*lc).flags & LAYOUT_CELL_FLOATING != 0
            && window_pane_zindex(wp, &raw mut i) == 0 as ::core::ffi::c_int
        {
            write!(ls, ",\"z\":{i}");
        }
        write!(ls, ",\"I\":\"{}\"", (*wp).id);
    } else {
        ls.bytes(b",\"c\":[");
        let mut lcchild = (*lc)
            .cells
            .tqh_first as *mut layout_cell;
        // A node without children has no v2 form; the array would be empty.
        if lcchild.is_null() {
            return Err(UnserializableCell);
        }
        while !lcchild.is_null() {
            layout_append_v2(lcchild, ls)?;
            lcchild = (*lcchild)
                .entry
                .tqe_next;
            if !lcchild.is_null() {
                ls.bytes(b",");
            }
        }
        ls.bytes(b"]");
    }

    ls.bytes(b"}");
    Ok(())
}
/// Appends one cell in the version 1 format.
unsafe fn layout_append_v1(lc: *mut layout_cell, ls: &mut ByteWriter) -> AppendResult {
    if lc.is_null() {
        return Err(UnserializableCell);
    }
    write!(
        ls,
        "{}x{},{},{}",
        (*lc)
            .g
            .sx,
        (*lc)
            .g
            .sy,
        (*lc)
            .g
            .xoff,
        (*lc)
            .g
            .yoff
    );
    if !(*lc)
        .wp
        .is_null()
    {
        write!(
            ls,
            ",{}",
            (*(*lc).wp)
                .id
                .get()
        );
    }

    let brackets: &[u8; 2] = match (*lc).r#type {
        layout_type::LAYOUT_LEFTRIGHT => b"{}",
        layout_type::LAYOUT_TOPBOTTOM => b"[]",
        // A pane is a leaf: it has just been written in full.
        _ => return Ok(()),
    };
    ls.bytes(&brackets[..1]);
    // Only the compat tree reaches here, and `layout_custom_copy_layout` drops
    // any node left with fewer than two children, so the list is never empty.
    let mut lcchild = (*lc)
        .cells
        .tqh_first as *mut layout_cell;
    while !lcchild.is_null() {
        layout_append_v1(lcchild, ls)?;
        lcchild = (*lcchild)
            .entry
            .tqe_next;
        if !lcchild.is_null() {
            ls.bytes(b",");
        }
    }
    ls.bytes(&brackets[1..]);
    Ok(())
}
unsafe extern "C" fn layout_custom_copy_layout(mut lc: *mut layout_cell) -> *mut layout_cell {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcnewchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lconly: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcnew: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    if (*lc)
        .r#type
        .0
        == layout_type::LAYOUT_WINDOWPANE.0
        && (*lc).flags & LAYOUT_CELL_FLOATING != 0
    {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    lcnew = layout_create_cell(::core::ptr::null_mut::<layout_cell>());
    (*lcnew).r#type = (*lc).r#type;
    (*lcnew).flags = (*lc).flags;
    if (*lc)
        .r#type
        .0
        == layout_type::LAYOUT_WINDOWPANE.0
    {
        (*lcnew).wp = (*lc).wp;
    }
    layout_set_size(
        lcnew,
        (*lc)
            .g
            .sx,
        (*lc)
            .g
            .sy,
        (*lc)
            .g
            .xoff,
        (*lc)
            .g
            .yoff,
    );
    match (*lc).r#type {
        layout_type::LAYOUT_TOPBOTTOM | layout_type::LAYOUT_LEFTRIGHT => {
            lcchild = (*lc)
                .cells
                .tqh_first as *mut layout_cell;
            while !lcchild.is_null() {
                lcnewchild = layout_custom_copy_layout(lcchild);
                if !lcnewchild.is_null() {
                    (*lcnewchild)
                        .entry
                        .tqe_next = ::core::ptr::null_mut::<layout_cell>();
                    (*lcnewchild)
                        .entry
                        .tqe_prev = (*lcnew)
                        .cells
                        .tqh_last as *mut *mut layout_cell;
                    *(*lcnew)
                        .cells
                        .tqh_last = lcnewchild as *mut layout_cell;
                    (*lcnew)
                        .cells
                        .tqh_last = &raw mut (*lcnewchild)
                        .entry
                        .tqe_next as *mut *mut layout_cell;
                    (*lcnewchild).parent = lcnew;
                }
                lcchild = (*lcchild)
                    .entry
                    .tqe_next;
            }
            lconly = (*lcnew)
                .cells
                .tqh_first as *mut layout_cell;
            if lconly.is_null() {
                layout_free_cell(lcnew, 0 as ::core::ffi::c_int);
                return ::core::ptr::null_mut::<layout_cell>();
            }
            if (*lconly)
                .entry
                .tqe_next
                .is_null()
            {
                if !(*lconly)
                    .entry
                    .tqe_next
                    .is_null()
                {
                    (*(*lconly)
                        .entry
                        .tqe_next)
                        .entry
                        .tqe_prev = (*lconly)
                        .entry
                        .tqe_prev;
                } else {
                    (*lcnew)
                        .cells
                        .tqh_last = (*lconly)
                        .entry
                        .tqe_prev as *mut *mut layout_cell;
                }
                *(*lconly)
                    .entry
                    .tqe_prev = (*lconly)
                    .entry
                    .tqe_next;
                (*lconly).parent = ::core::ptr::null_mut::<layout_cell>();
                layout_free_cell(lcnew, 0 as ::core::ffi::c_int);
                return lconly;
            }
        }
        layout_type::LAYOUT_WINDOWPANE | _ => {}
    }
    return lcnew;
}
unsafe extern "C" fn layout_custom_create_compat(mut lcroot: *mut layout_cell) -> *mut layout_cell {
    let mut lccompat: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    lccompat = layout_custom_copy_layout(lcroot);
    if !lccompat.is_null() && layout_cell_is_tiled(lccompat) != 0 {
        (*lccompat)
            .g
            .xoff = 0 as ::core::ffi::c_int;
        (*lccompat)
            .g
            .yoff = 0 as ::core::ffi::c_int;
    }
    return lccompat;
}
unsafe extern "C" fn layout_custom_unlink_panes(mut lc: *mut layout_cell) {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    match (*lc).r#type {
        layout_type::LAYOUT_WINDOWPANE => {
            (*lc).wp = ::core::ptr::null_mut::<window_pane>();
        }
        layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
            lcchild = (*lc)
                .cells
                .tqh_first as *mut layout_cell;
            while !lcchild.is_null() {
                layout_custom_unlink_panes(lcchild);
                lcchild = (*lcchild)
                    .entry
                    .tqe_next;
            }
        }
        _ => {}
    };
}
unsafe extern "C" fn layout_custom_free_compat(mut lcroot: *mut layout_cell) {
    if lcroot.is_null() {
        return;
    }
    layout_custom_unlink_panes(lcroot);
    layout_free_cell(lcroot, 0 as ::core::ffi::c_int);
}
unsafe fn layout_append(
    lcroot: *mut layout_cell,
    ls: &mut ByteWriter,
    flags: ::core::ffi::c_int,
) -> AppendResult {
    if flags & LAYOUT_CUSTOM_OLD_FORMAT == 0 {
        return layout_append_v2(lcroot, ls);
    }
    // The v1 format can only describe a tiled layout, and only after the tree
    // has been reshaped into one it can express.
    if layout_cell_is_tiled(lcroot) == 0 && layout_cell_has_tiled_child(lcroot) == 0 {
        return Err(UnserializableCell);
    }
    let lccompat = layout_custom_create_compat(lcroot);
    let result = layout_append_v1(lccompat, ls);
    layout_custom_free_compat(lccompat);
    result
}
unsafe extern "C" fn layout_check(mut lc: *mut layout_cell) -> ::core::ffi::c_int {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut n: u_int = 0 as u_int;
    match (*lc).r#type {
        layout_type::LAYOUT_LEFTRIGHT => {
            lcchild = (*lc)
                .cells
                .tqh_first as *mut layout_cell;
            while !lcchild.is_null() {
                if !(layout_cell_is_tiled(lcchild) == 0 && layout_cell_has_tiled_child(lcchild) == 0) {
                    if (*lcchild)
                        .g
                        .sy
                        != (*lc)
                            .g
                            .sy
                    {
                        return 0 as ::core::ffi::c_int;
                    }
                    if layout_check(lcchild) == 0 {
                        return 0 as ::core::ffi::c_int;
                    }
                    n = n.wrapping_add(
                        (*lcchild)
                            .g
                            .sx
                            .wrapping_add(1 as u_int),
                    );
                }
                lcchild = (*lcchild)
                    .entry
                    .tqe_next;
            }
            if n != 0 as u_int
                && n.wrapping_sub(1 as u_int)
                    != (*lc)
                        .g
                        .sx
            {
                return 0 as ::core::ffi::c_int;
            }
        }
        layout_type::LAYOUT_TOPBOTTOM => {
            lcchild = (*lc)
                .cells
                .tqh_first as *mut layout_cell;
            while !lcchild.is_null() {
                if !(layout_cell_is_tiled(lcchild) == 0 && layout_cell_has_tiled_child(lcchild) == 0) {
                    if (*lcchild)
                        .g
                        .sx
                        != (*lc)
                            .g
                            .sx
                    {
                        return 0 as ::core::ffi::c_int;
                    }
                    if layout_check(lcchild) == 0 {
                        return 0 as ::core::ffi::c_int;
                    }
                    n = n.wrapping_add(
                        (*lcchild)
                            .g
                            .sy
                            .wrapping_add(1 as u_int),
                    );
                }
                lcchild = (*lcchild)
                    .entry
                    .tqe_next;
            }
            if n != 0 as u_int
                && n.wrapping_sub(1 as u_int)
                    != (*lc)
                        .g
                        .sy
            {
                return 0 as ::core::ffi::c_int;
            }
        }
        layout_type::LAYOUT_WINDOWPANE | _ => {}
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_parse(
    mut w: *mut window,
    mut input: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut pctx: layout_parse_ctx = layout_parse_ctx {
        version: 0,
        num_active: 0,
        root: ::core::ptr::null_mut::<layout_cell>(),
        cause: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        size: 0,
        capacity: 0,
        cctxs: ::core::ptr::null_mut::<layout_parse_cell_ctx>(),
    };
    let mut npanes: u_int = 0;
    let mut ncells: u_int = 0;
    let mut sx: u_int = 0 as u_int;
    let mut sy: u_int = 0 as u_int;
    let mut with_floating: ::core::ffi::c_int = 0;
    layout_parse_init_ctx(&raw mut pctx, cause);
    if layout_construct(input, &raw mut pctx) != 0 as ::core::ffi::c_int {
        layout_parse_free_ctx(&raw mut pctx);
        return -1 as ::core::ffi::c_int;
    }
    with_floating = (pctx.version > 1 as int64_t) as ::core::ffi::c_int;
    npanes = window_count_panes(w, with_floating);
    '_fail: {
        if npanes == 0 as u_int {
            xasprintf(
                cause,
                b"window @%u has no panes\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id
                    .get(),
            );
        } else {
            loop {
                ncells = layout_count_cells(pctx.root, with_floating);
                if npanes > ncells {
                    xasprintf(
                        cause,
                        b"have %u panes but need %u\0".as_ptr() as *const ::core::ffi::c_char,
                        npanes,
                        ncells,
                    );
                    break '_fail;
                } else {
                    if npanes == ncells {
                        break;
                    }
                    lcchild = layout_find_bottomright(pctx.root);
                    if pctx.version > 1 as int64_t
                        && layout_parse_remove_cctx(&raw mut pctx, lcchild) != 0 as ::core::ffi::c_int
                    {
                        *cause = xstrdup(
                            b"empty/missing layout parse context\0".as_ptr() as *const ::core::ffi::c_char
                        );
                        break '_fail;
                    } else {
                        layout_destroy_cell(::core::ptr::null_mut::<window>(), lcchild, &raw mut pctx.root);
                    }
                }
            }
            lc = pctx.root;
            pctx.root = ::core::ptr::null_mut::<layout_cell>();
            match (*lc).r#type {
                layout_type::LAYOUT_LEFTRIGHT => {
                    lcchild = (*lc)
                        .cells
                        .tqh_first as *mut layout_cell;
                    while !lcchild.is_null() {
                        if layout_cell_is_tiled(lcchild) != 0 || layout_cell_has_tiled_child(lcchild) != 0 {
                            sy = (*lcchild)
                                .g
                                .sy
                                .wrapping_add(1 as u_int);
                            sx = sx.wrapping_add(
                                (*lcchild)
                                    .g
                                    .sx
                                    .wrapping_add(1 as u_int),
                            );
                        }
                        lcchild = (*lcchild)
                            .entry
                            .tqe_next;
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    lcchild = (*lc)
                        .cells
                        .tqh_first as *mut layout_cell;
                    while !lcchild.is_null() {
                        if layout_cell_is_tiled(lcchild) != 0 || layout_cell_has_tiled_child(lcchild) != 0 {
                            sx = (*lcchild)
                                .g
                                .sx
                                .wrapping_add(1 as u_int);
                            sy = sy.wrapping_add(
                                (*lcchild)
                                    .g
                                    .sy
                                    .wrapping_add(1 as u_int),
                            );
                        }
                        lcchild = (*lcchild)
                            .entry
                            .tqe_next;
                    }
                }
                layout_type::LAYOUT_WINDOWPANE | _ => {}
            }
            if (*lc)
                .r#type
                .0
                != layout_type::LAYOUT_WINDOWPANE.0
                && sx != 0 as u_int
                && sy != 0 as u_int
                && ((*lc)
                    .g
                    .sx
                    != sx
                    || (*lc)
                        .g
                        .sy
                        != sy)
            {
                layout_print_cell(lc, b"layout_parse\0".as_ptr() as *const ::core::ffi::c_char, 0 as u_int);
                (*lc)
                    .g
                    .sx = sx.wrapping_sub(1 as u_int);
                (*lc)
                    .g
                    .sy = sy.wrapping_sub(1 as u_int);
            }
            if layout_check(lc) == 0 {
                *cause =
                    xstrdup(b"size mismatch after applying layout\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                if layout_cell_is_tiled(lc) != 0 || layout_cell_has_tiled_child(lc) != 0 {
                    window_resize(
                        w,
                        (*lc)
                            .g
                            .sx,
                        (*lc)
                            .g
                            .sy,
                        -1 as ::core::ffi::c_int,
                        -1 as ::core::ffi::c_int,
                    );
                }
                if pctx.version == 1 as int64_t {
                    wp = (*w)
                        .panes
                        .tqh_first;
                    while !wp.is_null() {
                        if window_pane_is_floating(wp) != 0 {
                            lcchild = (*wp).layout_cell as *mut layout_cell;
                            if !(*lcchild)
                                .entry
                                .tqe_next
                                .is_null()
                            {
                                (*(*lcchild)
                                    .entry
                                    .tqe_next)
                                    .entry
                                    .tqe_prev = (*lcchild)
                                    .entry
                                    .tqe_prev;
                            } else {
                                (*(*lcchild).parent)
                                    .cells
                                    .tqh_last = (*lcchild)
                                    .entry
                                    .tqe_prev
                                    as *mut *mut layout_cell;
                            }
                            *(*lcchild)
                                .entry
                                .tqe_prev = (*lcchild)
                                .entry
                                .tqe_next;
                            (*lcchild).parent = ::core::ptr::null_mut::<layout_cell>();
                        }
                        wp = (*wp)
                            .entry
                            .tqe_next;
                    }
                }
                layout_free_cell((*w).layout_root, 0 as ::core::ffi::c_int);
                (*w).layout_root = lc as *mut layout_cell;
                layout_assign(w, &raw mut pctx);
                layout_fix_offsets(w);
                layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
                if pctx.version > 1 as int64_t {
                    layout_parse_apply_ctx(w, &raw mut pctx);
                }
                recalculate_sizes();
                layout_print_cell(lc, b"layout_parse\0".as_ptr() as *const ::core::ffi::c_char, 0 as u_int);
                if pctx.version == 1 as int64_t {
                    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
                }
                layout_parse_free_ctx(&raw mut pctx);
                return 0 as ::core::ffi::c_int;
            }
        }
    }
    layout_free_cell(lc, 0 as ::core::ffi::c_int);
    layout_parse_free_ctx(&raw mut pctx);
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn layout_assign_from_ctx(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: ::core::ffi::c_int = 0;
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_index_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    wp = (*w)
        .panes
        .tqh_first;
    i = 0 as ::core::ffi::c_int;
    while i < (*pctx).size {
        lc = (*(*pctx)
            .cctxs
            .offset(i as isize))
        .lc;
        layout_make_leaf(lc, wp);
        wp = (*wp)
            .entry
            .tqe_next;
        i += 1;
    }
}
unsafe extern "C" fn layout_assign_fallback_tiled(mut wp: *mut *mut window_pane, mut lc: *mut layout_cell) {
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    if lc.is_null() {
        return;
    }
    match (*lc).r#type {
        layout_type::LAYOUT_WINDOWPANE => {
            while !(*wp).is_null()
                && !(**wp)
                    .layout_cell
                    .is_null()
            {
                *wp = (**wp)
                    .entry
                    .tqe_next;
            }
            if (*wp).is_null() {
                return;
            }
            layout_make_leaf(lc, *wp);
            *wp = (**wp)
                .entry
                .tqe_next;
            return;
        }
        layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
            lcchild = (*lc)
                .cells
                .tqh_first as *mut layout_cell;
            while !lcchild.is_null() {
                layout_assign_fallback_tiled(wp, lcchild);
                lcchild = (*lcchild)
                    .entry
                    .tqe_next;
            }
            return;
        }
        _ => {}
    };
}
unsafe extern "C" fn layout_assign_fallback(mut w: *mut window, mut lcroot: *mut layout_cell) {
    let mut wp: *mut window_pane = (*w)
        .panes
        .tqh_first;
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    layout_assign_fallback_tiled(&raw mut wp, lcroot);
    if window_count_panes(w, 1 as ::core::ffi::c_int) > 1 as u_int
        && (*lcroot)
            .r#type
            .0
            == layout_type::LAYOUT_WINDOWPANE.0
    {
        lcroot = layout_replace_with_node(w, lcroot, layout_type::LAYOUT_TOPBOTTOM);
    }
    wp = (*w)
        .panes
        .tqh_first;
    while !wp.is_null() {
        if window_pane_is_floating(wp) != 0 {
            lc = (*wp).layout_cell as *mut layout_cell;
            (*lc).parent = lcroot;
            (*lc)
                .entry
                .tqe_next = ::core::ptr::null_mut::<layout_cell>();
            (*lc)
                .entry
                .tqe_prev = (*lcroot)
                .cells
                .tqh_last as *mut *mut layout_cell;
            *(*lcroot)
                .cells
                .tqh_last = lc as *mut layout_cell;
            (*lcroot)
                .cells
                .tqh_last = &raw mut (*lc)
                .entry
                .tqe_next as *mut *mut layout_cell;
        }
        wp = (*wp)
            .entry
            .tqe_next;
    }
}
unsafe extern "C" fn layout_assign(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    if (*pctx).size > 0 as ::core::ffi::c_int {
        layout_assign_from_ctx(w, pctx);
    } else {
        layout_assign_fallback(w, (*w).layout_root);
    };
}
unsafe extern "C" fn layout_construct_cell(
    mut lcparent: *mut layout_cell,
    mut layout: *mut *const ::core::ffi::c_char,
) -> *mut layout_cell {
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut saved: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        == 0
    {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    if sscanf(
        *layout,
        b"%ux%u,%d,%d\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut sx,
        &raw mut sy,
        &raw mut xoff,
        &raw mut yoff,
    ) != 4 as ::core::ffi::c_int
    {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    while *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as ::core::ffi::c_int != 'x' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as ::core::ffi::c_int != ',' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as ::core::ffi::c_int != ',' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as ::core::ffi::c_int == ',' as ::core::ffi::c_int {
        saved = *layout;
        *layout = (*layout).offset(1);
        while *(*__ctype_b_loc()).offset(**layout as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
            != 0
        {
            *layout = (*layout).offset(1);
        }
        if **layout as ::core::ffi::c_int == 'x' as ::core::ffi::c_int {
            *layout = saved;
        }
    }
    lc = layout_create_cell(lcparent);
    (*lc)
        .g
        .sx = sx;
    (*lc)
        .g
        .sy = sy;
    (*lc)
        .g
        .xoff = xoff;
    (*lc)
        .g
        .yoff = yoff;
    return lc;
}
unsafe extern "C" fn layout_construct_v1(
    mut lcparent: *mut layout_cell,
    mut layout: *mut *const ::core::ffi::c_char,
    mut depth: u_int,
) -> *mut layout_cell {
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    if depth > LAYOUT_V1_MAX_DEPTH as u_int {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    lc = layout_construct_cell(lcparent, layout);
    if lc.is_null() {
        return ::core::ptr::null_mut::<layout_cell>();
    }
    '_fail: {
        match **layout as ::core::ffi::c_int {
            44 | 125 | 93 | 0 => return lc,
            123 => {
                (*lc).r#type = layout_type::LAYOUT_LEFTRIGHT;
            }
            91 => {
                (*lc).r#type = layout_type::LAYOUT_TOPBOTTOM;
            }
            _ => {
                break '_fail;
            }
        }
        loop {
            *layout = (*layout).offset(1);
            lcchild = layout_construct_v1(lc, layout, depth.wrapping_add(1 as u_int));
            if lcchild.is_null() {
                break '_fail;
            }
            (*lcchild)
                .entry
                .tqe_next = ::core::ptr::null_mut::<layout_cell>();
            (*lcchild)
                .entry
                .tqe_prev = (*lc)
                .cells
                .tqh_last as *mut *mut layout_cell;
            *(*lc)
                .cells
                .tqh_last = lcchild as *mut layout_cell;
            (*lc)
                .cells
                .tqh_last = &raw mut (*lcchild)
                .entry
                .tqe_next as *mut *mut layout_cell;
            if **layout as ::core::ffi::c_int != ',' as ::core::ffi::c_int {
                break;
            }
        }
        match (*lc).r#type {
            layout_type::LAYOUT_LEFTRIGHT => {
                if **layout as ::core::ffi::c_int != '}' as ::core::ffi::c_int {
                    break '_fail;
                }
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                if **layout as ::core::ffi::c_int != ']' as ::core::ffi::c_int {
                    break '_fail;
                }
            }
            _ => {
                break '_fail;
            }
        }
        *layout = (*layout).offset(1);
        return lc;
    }
    layout_free_cell(lc, 0 as ::core::ffi::c_int);
    return ::core::ptr::null_mut::<layout_cell>();
}
unsafe extern "C" fn layout_parse_json(
    mut jnroot: *mut json_node,
    mut pctx: *mut layout_parse_ctx,
) -> ::core::ffi::c_int {
    let mut jn: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut object: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut num: int64_t = 0;
    let mut cause: *mut *mut ::core::ffi::c_char = (*pctx).cause;
    if json_get_object(jnroot, &raw mut jn) != 0 as ::core::ffi::c_int {
        *cause = xstrdup(b"invalid layout json\0".as_ptr() as *const ::core::ffi::c_char);
    } else if json_find_number(jn, b"V\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
        == 0 as ::core::ffi::c_int
    {
        (*pctx).version = num;
        if json_find_object(jn, b"L\0".as_ptr() as *const ::core::ffi::c_char, &raw mut object, cause)
            == 0 as ::core::ffi::c_int
        {
            (*pctx).root = layout_parse_json_layout(object, ::core::ptr::null_mut::<layout_cell>(), pctx);
            if !(*pctx)
                .root
                .is_null()
            {
                json_destroy_node(jnroot);
                return 0 as ::core::ffi::c_int;
            }
        }
    }
    json_destroy_node(jnroot);
    if !(*pctx)
        .root
        .is_null()
    {
        layout_free_cell((*pctx).root, 0 as ::core::ffi::c_int);
    }
    (*pctx).root = ::core::ptr::null_mut::<layout_cell>();
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn layout_parse_json_layout(
    mut node: *mut json_node,
    mut lcparent: *mut layout_cell,
    mut pctx: *mut layout_parse_ctx,
) -> *mut layout_cell {
    let mut member: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut array: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut lc: *mut layout_cell = layout_create_cell(lcparent);
    let mut lcchild: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut str: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut num: int64_t = 0;
    let mut cause: *mut *mut ::core::ffi::c_char = (*pctx).cause;
    let mut boolean: ::core::ffi::c_int = 0;
    let mut index: ::core::ffi::c_int = 0;
    let mut zindex: ::core::ffi::c_int = 0;
    let mut active: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut last: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    '_fail: {
        if json_find_string(node, b"t\0".as_ptr() as *const ::core::ffi::c_char, &raw mut str, cause)
            == 0 as ::core::ffi::c_int
        {
            if strcmp(str, b"p\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                (*lc).r#type = layout_type::LAYOUT_WINDOWPANE;
            } else if strcmp(str, b"v\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                (*lc).r#type = layout_type::LAYOUT_TOPBOTTOM;
            } else if strcmp(str, b"h\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                (*lc).r#type = layout_type::LAYOUT_LEFTRIGHT;
            } else {
                xasprintf(cause, b"unknown cell type \"%s\"\0".as_ptr() as *const ::core::ffi::c_char, str);
                break '_fail;
            }
            if json_find_number(node, b"w\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
                == 0 as ::core::ffi::c_int
            {
                if num < PANE_MINIMUM as int64_t || num > PANE_MAXIMUM as int64_t {
                    xasprintf(
                        cause,
                        b"invalid width %lld\0".as_ptr() as *const ::core::ffi::c_char,
                        num as ::core::ffi::c_longlong,
                    );
                } else {
                    (*lc)
                        .g
                        .sx = num as u_int;
                    if json_find_number(node, b"h\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
                        == 0 as ::core::ffi::c_int
                    {
                        if num < PANE_MINIMUM as int64_t || num > PANE_MAXIMUM as int64_t {
                            xasprintf(
                                cause,
                                b"invalid height %lld\0".as_ptr() as *const ::core::ffi::c_char,
                                num as ::core::ffi::c_longlong,
                            );
                        } else {
                            (*lc)
                                .g
                                .sy = num as u_int;
                            if json_find_number(
                                node,
                                b"x\0".as_ptr() as *const ::core::ffi::c_char,
                                &raw mut num,
                                cause,
                            ) == 0 as ::core::ffi::c_int
                            {
                                if num < -(WINDOW_MAXIMUM as int64_t) || num > WINDOW_MAXIMUM as int64_t {
                                    xasprintf(
                                        cause,
                                        b"invalid x-offset %lld\0".as_ptr() as *const ::core::ffi::c_char,
                                        num as ::core::ffi::c_longlong,
                                    );
                                } else {
                                    (*lc)
                                        .g
                                        .xoff = num as ::core::ffi::c_int;
                                    if json_find_number(
                                        node,
                                        b"y\0".as_ptr() as *const ::core::ffi::c_char,
                                        &raw mut num,
                                        cause,
                                    ) == 0 as ::core::ffi::c_int
                                    {
                                        if num < -(WINDOW_MAXIMUM as int64_t) || num > WINDOW_MAXIMUM as int64_t
                                        {
                                            xasprintf(
                                                cause,
                                                b"invalid y-offset %lld\0".as_ptr()
                                                    as *const ::core::ffi::c_char,
                                                num as ::core::ffi::c_longlong,
                                            );
                                        } else {
                                            (*lc)
                                                .g
                                                .yoff = num as ::core::ffi::c_int;
                                            's_300: {
                                                if (*lc)
                                                    .r#type
                                                    .0
                                                    == layout_type::LAYOUT_WINDOWPANE.0
                                                {
                                                    if !json_find(
                                                        node,
                                                        b"c\0".as_ptr() as *const ::core::ffi::c_char,
                                                    )
                                                    .is_null()
                                                    {
                                                        *cause =
                                                            xstrdup(b"panes cannot have children\0".as_ptr()
                                                                as *const ::core::ffi::c_char);
                                                        break '_fail;
                                                    } else if json_find_number(
                                                        node,
                                                        b"i\0".as_ptr() as *const ::core::ffi::c_char,
                                                        &raw mut num,
                                                        cause,
                                                    ) != 0 as ::core::ffi::c_int
                                                    {
                                                        break '_fail;
                                                    } else if num < 0 as int64_t || num > INT_MAX as int64_t {
                                                        xasprintf(
                                                            cause,
                                                            b"invalid index %lld\0".as_ptr()
                                                                as *const ::core::ffi::c_char,
                                                            num as ::core::ffi::c_longlong,
                                                        );
                                                        break '_fail;
                                                    } else {
                                                        index = num as ::core::ffi::c_int;
                                                        if !json_find(
                                                            node,
                                                            b"a\0".as_ptr() as *const ::core::ffi::c_char,
                                                        )
                                                        .is_null()
                                                        {
                                                            if json_find_boolean(
                                                                node,
                                                                b"a\0".as_ptr() as *const ::core::ffi::c_char,
                                                                &raw mut boolean,
                                                                cause,
                                                            ) != 0 as ::core::ffi::c_int
                                                            {
                                                                break '_fail;
                                                            } else {
                                                                active = boolean;
                                                                if active != 0 {
                                                                    (*pctx).num_active += 1;
                                                                }
                                                            }
                                                        } else if !json_find(
                                                            node,
                                                            b"l\0".as_ptr() as *const ::core::ffi::c_char,
                                                        )
                                                        .is_null()
                                                        {
                                                            if json_find_number(
                                                                node,
                                                                b"l\0".as_ptr() as *const ::core::ffi::c_char,
                                                                &raw mut num,
                                                                cause,
                                                            ) != 0 as ::core::ffi::c_int
                                                            {
                                                                break '_fail;
                                                            } else if num < 0 as int64_t
                                                                || num > INT_MAX as int64_t
                                                            {
                                                                xasprintf(
                                                                    cause,
                                                                    b"invalid last %lld\0".as_ptr()
                                                                        as *const ::core::ffi::c_char,
                                                                    num as ::core::ffi::c_longlong,
                                                                );
                                                                break '_fail;
                                                            } else {
                                                                last = num as ::core::ffi::c_int;
                                                            }
                                                        }
                                                        if !json_find(
                                                            node,
                                                            b"z\0".as_ptr() as *const ::core::ffi::c_char,
                                                        )
                                                        .is_null()
                                                        {
                                                            if json_find_number(
                                                                node,
                                                                b"z\0".as_ptr() as *const ::core::ffi::c_char,
                                                                &raw mut num,
                                                                cause,
                                                            ) != 0 as ::core::ffi::c_int
                                                            {
                                                                break '_fail;
                                                            } else if num < 0 as int64_t
                                                                || num
                                                                    > (INT_MAX - 1 as ::core::ffi::c_int)
                                                                        as int64_t
                                                            {
                                                                xasprintf(
                                                                    cause,
                                                                    b"invalid floating zindex %lld\0".as_ptr()
                                                                        as *const ::core::ffi::c_char,
                                                                    num as ::core::ffi::c_longlong,
                                                                );
                                                                break '_fail;
                                                            } else {
                                                                zindex = num as ::core::ffi::c_int;
                                                                (*lc).flags |= LAYOUT_CELL_FLOATING;
                                                            }
                                                        } else {
                                                            zindex = INT_MAX;
                                                        }
                                                        layout_parse_add_cctx(
                                                            pctx, lc, active, last, index, zindex,
                                                        );
                                                    }
                                                } else if json_find_array(
                                                    node,
                                                    b"c\0".as_ptr() as *const ::core::ffi::c_char,
                                                    &raw mut array,
                                                    cause,
                                                ) != 0 as ::core::ffi::c_int
                                                {
                                                    break '_fail;
                                                } else {
                                                    member = json_array_first(array);
                                                    if member.is_null() || json_array_next(member).is_null() {
                                                        *cause = xstrdup(
                                                            b"nodes must have more than one child\0".as_ptr()
                                                                as *const ::core::ffi::c_char,
                                                        );
                                                        break '_fail;
                                                    } else {
                                                        loop {
                                                            if member.is_null() {
                                                                break 's_300;
                                                            }
                                                            lcchild = layout_parse_json_layout(member, lc, pctx);
                                                            if lcchild.is_null() {
                                                                break '_fail;
                                                            }
                                                            (*lcchild)
                                                                .entry
                                                                .tqe_next =
                                                                ::core::ptr::null_mut::<layout_cell>();
                                                            (*lcchild)
                                                                .entry
                                                                .tqe_prev = (*lc)
                                                                .cells
                                                                .tqh_last
                                                                as *mut *mut layout_cell;
                                                            *(*lc)
                                                                .cells
                                                                .tqh_last = lcchild as *mut layout_cell;
                                                            (*lc)
                                                                .cells
                                                                .tqh_last = &raw mut (*lcchild)
                                                                .entry
                                                                .tqe_next
                                                                as *mut *mut layout_cell;
                                                            member = json_array_next(member);
                                                        }
                                                    }
                                                }
                                            }
                                            return lc;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    layout_free_cell(lc, 0 as ::core::ffi::c_int);
    return ::core::ptr::null_mut::<layout_cell>();
}
unsafe extern "C" fn layout_construct(
    mut input: *const ::core::ffi::c_char,
    mut pctx: *mut layout_parse_ctx,
) -> ::core::ffi::c_int {
    let mut json: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut csum: u_short = 0;
    let mut n: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    while *(*__ctype_b_loc()).offset(*input as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISspace.0 as ::core::ffi::c_int as ::core::ffi::c_ushort as ::core::ffi::c_int
        != 0
    {
        input = input.offset(1);
    }
    if *input as ::core::ffi::c_int != '{' as ::core::ffi::c_int {
        if sscanf(input, b"%hx,%n\0".as_ptr() as *const ::core::ffi::c_char, &raw mut csum, &raw mut n)
            != 1 as ::core::ffi::c_int
            || n != 5 as ::core::ffi::c_int
        {
            *(*pctx).cause = xstrdup(b"malformed layout header\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        input = input.offset(n as isize);
        if csum != layout_checksum(CStr::from_ptr(input).to_bytes()) {
            *(*pctx).cause = xstrdup(b"invalid layout checksum\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        (*pctx).root = layout_construct_v1(::core::ptr::null_mut::<layout_cell>(), &raw mut input, 0 as u_int);
        if (*pctx)
            .root
            .is_null()
        {
            *(*pctx).cause = xstrdup(b"invalid layout\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        if *input as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            *(*pctx).cause = xstrdup(b"trailing data\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        (*pctx).version = 1 as int64_t;
    } else {
        json = json_parse(input, (*pctx).cause);
        if json.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        if layout_parse_json(json, pctx) != 0 as ::core::ffi::c_int {
            return -1 as ::core::ffi::c_int;
        }
        if (*pctx).version != 2 as int64_t {
            *(*pctx).cause = xstrdup(b"version mismatch\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        if (*pctx).num_active > 1 as ::core::ffi::c_int {
            *(*pctx).cause = xstrdup(b"more than one active pane\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        if (*pctx).size == 0 as ::core::ffi::c_int {
            *(*pctx).cause = xstrdup(b"no panes\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as ::core::ffi::c_int;
        }
        if layout_parse_ctx_check_indexes(pctx) == 0 {
            return -1 as ::core::ffi::c_int;
        }
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn layout_parse_apply_ctx(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    let mut cctx: *mut layout_parse_cell_ctx = ::core::ptr::null_mut::<layout_parse_cell_ctx>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wpnext: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: ::core::ffi::c_int = 0;
    wp = (*w)
        .z_index
        .tqh_first;
    while !wp.is_null() {
        wpnext = (*wp)
            .zentry
            .tqe_next;
        if window_pane_is_floating(wp) != 0 {
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = (*wp)
                    .zentry
                    .tqe_prev;
            } else {
                (*w).z_index
                    .tqh_last = (*wp)
                    .zentry
                    .tqe_prev;
            }
            *(*wp)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_next;
        }
        wp = wpnext;
    }
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_zindex_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    i = 0 as ::core::ffi::c_int;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        wp = (*(*cctx).lc).wp;
        if window_pane_is_floating(wp) != 0 {
            (*wp)
                .zentry
                .tqe_next = (*w)
                .z_index
                .tqh_first;
            if !(*wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*w)
                    .z_index
                    .tqh_first)
                    .zentry
                    .tqe_prev = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            } else {
                (*w).z_index
                    .tqh_last = &raw mut (*wp)
                    .zentry
                    .tqe_next;
            }
            (*w).z_index
                .tqh_first = wp;
            (*wp)
                .zentry
                .tqe_prev = &raw mut (*w)
                .z_index
                .tqh_first;
        }
        i += 1;
    }
    i = 0 as ::core::ffi::c_int;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        if (*cctx).active == 1 as ::core::ffi::c_int {
            window_set_active_pane(w, (*(*cctx).lc).wp, 1 as ::core::ffi::c_int);
            break;
        } else {
            i += 1;
        }
    }
    while !(*w)
        .last_panes
        .tqh_first
        .is_null()
    {
        wp = (*w)
            .last_panes
            .tqh_first;
        window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    }
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_last_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    i = 0 as ::core::ffi::c_int;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        wp = (*(*cctx).lc).wp;
        if !((*cctx).last < 0 as ::core::ffi::c_int || (*cctx).active == 1 as ::core::ffi::c_int) {
            window_pane_stack_push(&raw mut (*w).last_panes, wp);
        }
        i += 1;
    }
}
unsafe extern "C" fn layout_parse_ctx_check_indexes(mut pctx: *mut layout_parse_ctx) -> ::core::ffi::c_int {
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_index_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    i = 1 as ::core::ffi::c_int;
    while i < (*pctx).size {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .index
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as ::core::ffi::c_int) as isize))
            .index
        {
            *(*pctx).cause = xstrdup(b"duplicate pane index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_int;
        }
        i += 1;
    }
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_zindex_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    n = 0 as ::core::ffi::c_int;
    while n < (*pctx).size
        && (*(*pctx)
            .cctxs
            .offset(n as isize))
        .zindex
            == INT_MAX
    {
        n += 1;
    }
    i = n + 1 as ::core::ffi::c_int;
    while i < (*pctx).size {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .zindex
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as ::core::ffi::c_int) as isize))
            .zindex
        {
            *(*pctx).cause = xstrdup(b"duplicate pane z-index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_int;
        }
        i += 1;
    }
    qsort(
        (*pctx).cctxs as *mut ::core::ffi::c_void,
        (*pctx).size as size_t,
        ::core::mem::size_of::<layout_parse_cell_ctx>(),
        Some(
            layout_parse_last_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    n = 0 as ::core::ffi::c_int;
    while n < (*pctx).size
        && (*(*pctx)
            .cctxs
            .offset(n as isize))
        .last
            >= 0 as ::core::ffi::c_int
    {
        n += 1;
    }
    i = 1 as ::core::ffi::c_int;
    while i < n {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .last
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as ::core::ffi::c_int) as isize))
            .last
        {
            *(*pctx).cause = xstrdup(b"duplicate last pane index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as ::core::ffi::c_int;
        }
        i += 1;
    }
    return 1 as ::core::ffi::c_int;
}

#[cfg(test)]
mod tests {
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
                Self {
                    root,
                }
            }
        }

        fn leaf(geometry: (u_int, u_int, i32, i32)) -> Self {
            unsafe {
                let root = layout_create_cell(::core::ptr::null_mut::<layout_cell>());
                set_geometry(root, geometry);
                Self {
                    root,
                }
            }
        }
    }

    impl Drop for TestLayout {
        fn drop(&mut self) {
            unsafe { layout_free_cell(self.root, 0 as ::core::ffi::c_int) };
        }
    }

    unsafe fn set_geometry(lc: *mut layout_cell, (sx, sy, xoff, yoff): (u_int, u_int, i32, i32)) {
        (*lc)
            .g
            .sx = sx;
        (*lc)
            .g
            .sy = sy;
        (*lc)
            .g
            .xoff = xoff;
        (*lc)
            .g
            .yoff = yoff;
    }

    /// TAILQ_INSERT_TAIL, spelled out because the list is still the C one.
    unsafe fn append_child(parent: *mut layout_cell, lc: *mut layout_cell) {
        (*lc)
            .entry
            .tqe_next = ::core::ptr::null_mut::<layout_cell>();
        (*lc)
            .entry
            .tqe_prev = (*parent)
            .cells
            .tqh_last;
        *(*parent)
            .cells
            .tqh_last = lc;
        (*parent)
            .cells
            .tqh_last = &raw mut (*lc)
            .entry
            .tqe_next;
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

        assert_eq!(out, br#"{"V":2,"L":{"t":"p","w":80,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%3"}}"#);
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
        assert_eq!(appended_v1(&topbottom), b"200x200,0,0[200x100,0,0,200x99,0,101]");

        let leftright = TestLayout::node(
            layout_type::LAYOUT_LEFTRIGHT,
            (237, 67, 0, 0),
            &[(156, 67, 0, 0), (80, 67, 157, 0)],
        );
        assert_eq!(appended_v1(&leftright), b"237x67,0,0{156x67,0,0,80x67,157,0}");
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

        assert!(body.is_err(), "a refused allocation must not produce a body");
    }
}
