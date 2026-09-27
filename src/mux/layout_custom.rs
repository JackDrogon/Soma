use std::collections::TryReserveError;
use std::ffi::CStr;
use std::ptr;

use crate::mux::model::LayoutNodeKey;
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__ctype_b_loc, free, memmove, sscanf, strcmp};

pub use crate::format::json::json_node;
use crate::mux::layout::LayoutTree;
pub use crate::mux::window::layout_type;

pub use crate::mux::window::{window, window_pane};

use crate::events::events_fire_window;
use crate::mux::layout::{layout_fix_offsets, layout_fix_panes, layout_print_tree};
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
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::xmalloc::{xasprintf, xcalloc, xmemdup, xreallocarray, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_parse_ctx {
    pub version: i64,
    pub num_active: i32,
    pub tree: *mut LayoutTree,
    pub root: Option<LayoutNodeKey>,
    pub cause: *mut *mut ::core::ffi::c_char,
    pub size: i32,
    pub capacity: i32,
    pub cctxs: *mut layout_parse_cell_ctx,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_parse_cell_ctx {
    pub cell: LayoutNodeKey,
    pub active: i32,
    pub last: i32,
    pub index: i32,
    pub zindex: i32,
}
pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: i32 = 1;
pub const PANE_MAXIMUM: i32 = 10000;
pub const WINDOW_MAXIMUM: i32 = 10000;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1;
pub const LAYOUT_V1_MAX_DEPTH: i32 = 1000;

// `select-layout` parses cell sizes with `%u`, so both additions can wrap.
fn add_parsed_cell_span(total: u32, cell: u32) -> u32 {
    total.wrapping_add(cell.wrapping_add(1))
}
fn layout_parse_index_cmp(a: &layout_parse_cell_ctx, b: &layout_parse_cell_ctx) -> std::cmp::Ordering {
    a.index
        .cmp(&b.index)
}
fn layout_parse_zindex_cmp(a: &layout_parse_cell_ctx, b: &layout_parse_cell_ctx) -> std::cmp::Ordering {
    b.zindex
        .cmp(&a.zindex)
}
fn layout_parse_last_cmp(a: &layout_parse_cell_ctx, b: &layout_parse_cell_ctx) -> std::cmp::Ordering {
    b.last
        .cmp(&a.last)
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
    (*pctx).version = -1 as i64;
    (*pctx).num_active = 0 as i32;
    (*pctx).root = None;
    (*pctx).cause = cause;
    (*pctx).size = 0 as i32;
    (*pctx).capacity = 64 as i32;
    (*pctx).cctxs =
        xcalloc((*pctx).capacity as usize, size_of::<layout_parse_cell_ctx>()) as *mut layout_parse_cell_ctx;
}
unsafe extern "C" fn layout_parse_free_ctx(mut pctx: *mut layout_parse_ctx) {
    if let Some(root) = (*pctx)
        .root
        .take()
    {
        let tree = &mut *(*pctx).tree;
        let mut detached_panes = Vec::new();
        tree.remove_subtree(root, false, &mut detached_panes);
    }
    free((*pctx).cctxs as *mut ::core::ffi::c_void);
    (*pctx).cctxs = ptr::null_mut();
    (*pctx).size = 0 as i32;
    (*pctx).capacity = 0 as i32;
}
unsafe extern "C" fn layout_parse_add_cctx(
    mut pctx: *mut layout_parse_ctx,
    cell: LayoutNodeKey,
    mut active: i32,
    mut last: i32,
    mut index: i32,
    mut zindex: i32,
) {
    let mut cctx: *mut layout_parse_cell_ctx = ptr::null_mut();
    if (*pctx).size >= (*pctx).capacity {
        (*pctx).capacity *= 2 as i32;
        (*pctx).cctxs = xreallocarray(
            (*pctx).cctxs as *mut ::core::ffi::c_void,
            (*pctx).capacity as usize,
            size_of::<layout_parse_cell_ctx>(),
        ) as *mut layout_parse_cell_ctx;
    }
    let c2rust_fresh0 = (*pctx).size;
    (*pctx).size += 1;
    cctx = (*pctx)
        .cctxs
        .offset(c2rust_fresh0 as isize);
    (*cctx).cell = cell;
    (*cctx).active = active;
    (*cctx).last = last;
    (*cctx).index = index;
    (*cctx).zindex = zindex;
}
unsafe fn layout_parse_remove_cctx(mut pctx: *mut layout_parse_ctx, cell: LayoutNodeKey) -> i32 {
    let mut cctx: *mut layout_parse_cell_ctx = ptr::null_mut();
    let mut i: i32 = 0;
    i = 0 as i32;
    while i < (*pctx).size {
        if cell
            == (*(*pctx)
                .cctxs
                .offset(i as isize))
            .cell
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
                size_of::<layout_parse_cell_ctx>(),
            );
            return 0 as i32;
        }
        i += 1;
    }
    return -1 as i32;
}
fn layout_find_bottomright(tree: &LayoutTree, mut cell: LayoutNodeKey) -> LayoutNodeKey {
    while tree.kind(cell) != layout_type::LAYOUT_WINDOWPANE {
        cell = tree
            .last_child(cell)
            .expect("layout node must have a child");
    }
    cell
}

fn remove_candidate_cell(tree: &mut LayoutTree, cell: LayoutNodeKey, root: &mut Option<LayoutNodeKey>) {
    let Some(parent) = tree.parent(cell) else {
        if *root == Some(cell) {
            *root = None;
        }
        tree.remove(cell);
        return;
    };
    if let Some(neighbour) = tree.neighbour(cell) {
        let kind = tree.kind(parent);
        let geometry = tree.geometry(cell);
        let change = if kind == layout_type::LAYOUT_LEFTRIGHT {
            geometry.sx as i32 + 1
        } else {
            geometry.sy as i32 + 1
        };
        let layout_root = (*root).expect("candidate layout root");
        tree.resize_adjust(neighbour, kind, change, layout_root, 0, PANE_MINIMUM as u32);
    }
    tree.detach(cell);
    tree.remove(cell);

    let Some(only_child) = tree.first_child(parent) else {
        return;
    };
    if tree
        .next(only_child)
        .is_some()
    {
        return;
    }
    let grandparent = tree.parent(parent);
    tree.detach(only_child);
    tree.set_parent(only_child, grandparent);
    match grandparent {
        Some(_) => tree.replace(parent, only_child),
        None => *root = Some(only_child),
    }
    tree.remove(parent);
}
/// tmux's v1 layout checksum, over the bytes a C string covered.
fn layout_checksum(layout: &[u8]) -> u16 {
    let mut csum: u16 = 0 as u16;
    for &byte in layout {
        csum = (csum >> 1) + ((csum & 1) << 15);
        // C summed through a signed `char`, so a byte above 0x7f subtracts.
        // Layouts handed to `layout_parse` are arbitrary user input, not ASCII.
        csum = (csum as i32 + byte as i8 as i32) as u16;
    }
    csum
}

/// Wraps a serialized cell tree in its version envelope: the v1 checksum prefix
/// or the v2 JSON object.
fn layout_wrap_body(body: &[u8], flags: i32) -> Result<Vec<u8>, TryReserveError> {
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
pub fn layout_dump(tree: &mut LayoutTree, root: Option<LayoutNodeKey>, flags: i32) -> *mut ::core::ffi::c_char {
    let Some(root) = root else {
        return ptr::null_mut();
    };

    // Step 1: serialize the tree into the body of the requested version.
    let mut appended: AppendResult = Ok(());
    let body = match try_build_bytes(|writer| appended = layout_append(tree, root, writer, flags)) {
        Ok(body) => body,
        // SAFETY: the message is a NUL-terminated literal without conversions.
        Err(_cause) => unsafe { fatal(c"xvasprintf".as_ptr()) },
    };
    if appended.is_err() {
        return ptr::null_mut();
    }

    // Step 2: the envelope and the checksum both saw the body through `%s`, so
    // they stop at its first NUL byte.
    let body = c_string_bytes(&body);

    // Step 3: hand the envelope over as a C string the caller still frees.
    match layout_wrap_body(body, flags) {
        // SAFETY: `out` remains valid for the requested byte count and xmemdup owns the returned copy.
        Ok(out) => unsafe {
            xmemdup(
                out.as_ptr()
                    .cast(),
                out.len(),
            )
        },
        // SAFETY: the message is a NUL-terminated literal without conversions.
        Err(_cause) => unsafe { fatal(c"xvasprintf".as_ptr()) },
    }
}
/// Appends one cell in the JSON (v2) format.
fn layout_append_v2(tree: &LayoutTree, cell: LayoutNodeKey, writer: &mut ByteWriter) -> AppendResult {
    let kind = tree.kind(cell);
    let letter: u8 = match kind {
        layout_type::LAYOUT_TOPBOTTOM => b'v',
        layout_type::LAYOUT_LEFTRIGHT => b'h',
        layout_type::LAYOUT_WINDOWPANE => b'p',
        _ => return Err(UnserializableCell),
    };

    writer.bytes(b"{\"t\":\"");
    writer.bytes(&[letter]);
    let geometry = tree.geometry(cell);
    write!(
        writer,
        "\",\"w\":{},\"h\":{},\"x\":{},\"y\":{}",
        geometry.sx, geometry.sy, geometry.xoff, geometry.yoff
    );

    if kind == layout_type::LAYOUT_WINDOWPANE {
        let pane_pointer = tree.pane(cell);
        if pane_pointer.is_null() {
            return Err(UnserializableCell);
        }
        // SAFETY: a leaf's pane key resolves to its live pane for the duration of this dump.
        let pane = unsafe { &*pane_pointer };
        let mut i: u32 = 0;
        let window_pointer = pane.window();
        // SAFETY: the pane's window remains live while the pane is registered.
        let window = unsafe { &*window_pointer };
        if pane_pointer == window.active() {
            writer.bytes(b",\"a\":true");
        } else if unsafe { window_pane_last_index(pane_pointer, &raw mut i) } == 0 {
            write!(writer, ",\"l\":{i}");
        }
        // SAFETY: the pane remains a member of this live window during the dump.
        if unsafe { window_pane_index(pane_pointer, &raw mut i) } != 0 {
            return Err(UnserializableCell);
        }
        write!(writer, ",\"i\":{i}");
        if tree.is_floating(cell) && unsafe { window_pane_zindex(pane_pointer, &raw mut i) } == 0 {
            write!(writer, ",\"z\":{i}");
        }
        write!(writer, ",\"I\":\"{}\"", pane.id);
    } else {
        writer.bytes(b",\"c\":[");
        let children = tree.children(cell);
        if children.is_empty() {
            return Err(UnserializableCell);
        }
        for (index, &child) in children
            .iter()
            .enumerate()
        {
            layout_append_v2(tree, child, writer)?;
            if index + 1 != children.len() {
                writer.bytes(b",");
            }
        }
        writer.bytes(b"]");
    }

    writer.bytes(b"}");
    Ok(())
}
/// Appends one cell in the version 1 format.
fn layout_append_v1(tree: &LayoutTree, cell: LayoutNodeKey, writer: &mut ByteWriter) -> AppendResult {
    let geometry = tree.geometry(cell);
    write!(writer, "{}x{},{},{}", geometry.sx, geometry.sy, geometry.xoff, geometry.yoff);
    let pane_pointer = tree.pane(cell);
    if !pane_pointer.is_null() {
        // SAFETY: a leaf's pane key resolves to its live pane for the duration of this dump.
        let pane = unsafe { &*pane_pointer };
        write!(
            writer,
            ",{}",
            pane.id
                .get()
        );
    }

    let brackets: &[u8; 2] = match tree.kind(cell) {
        layout_type::LAYOUT_LEFTRIGHT => b"{}",
        layout_type::LAYOUT_TOPBOTTOM => b"[]",
        _ => return Ok(()),
    };
    writer.bytes(&brackets[..1]);
    let children = tree.children(cell);
    for (index, &child) in children
        .iter()
        .enumerate()
    {
        layout_append_v1(tree, child, writer)?;
        if index + 1 != children.len() {
            writer.bytes(b",");
        }
    }
    writer.bytes(&brackets[1..]);
    Ok(())
}
fn layout_custom_copy_layout(tree: &mut LayoutTree, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
    if tree.kind(cell) == layout_type::LAYOUT_WINDOWPANE && tree.is_floating(cell) {
        return None;
    }
    let copy = tree.create(None);
    tree.set_kind(copy, tree.kind(cell));
    tree.set_floating(copy, tree.is_floating(cell));
    tree.set_pane(copy, tree.pane_key(cell));
    tree.set_geometry(copy, tree.geometry(cell));
    match tree.kind(cell) {
        layout_type::LAYOUT_TOPBOTTOM | layout_type::LAYOUT_LEFTRIGHT => {
            let children = tree
                .children(cell)
                .to_vec();
            for child in children {
                if let Some(child_copy) = layout_custom_copy_layout(tree, child) {
                    tree.append(copy, child_copy);
                }
            }
            let Some(only_child) = tree.first_child(copy) else {
                tree.remove(copy);
                return None;
            };
            if tree
                .next(only_child)
                .is_none()
            {
                tree.detach(only_child);
                tree.remove(copy);
                return Some(only_child);
            }
        }
        layout_type::LAYOUT_WINDOWPANE | _ => {}
    }
    Some(copy)
}
fn layout_custom_create_compat(tree: &mut LayoutTree, root: LayoutNodeKey) -> Option<LayoutNodeKey> {
    let compatible = layout_custom_copy_layout(tree, root);
    if let Some(compatible) = compatible {
        if !tree.is_tiled(compatible) {
            return Some(compatible);
        }
        let mut geometry = tree.geometry(compatible);
        geometry.xoff = 0;
        geometry.yoff = 0;
        tree.set_geometry(compatible, geometry);
    }
    compatible
}
fn layout_custom_unlink_panes(tree: &mut LayoutTree, cell: LayoutNodeKey) {
    match tree.kind(cell) {
        layout_type::LAYOUT_WINDOWPANE => {
            tree.set_pane(cell, None);
        }
        layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
            let children = tree
                .children(cell)
                .to_vec();
            for child in children {
                layout_custom_unlink_panes(tree, child);
            }
        }
        _ => {}
    };
}
fn layout_custom_free_compat(tree: &mut LayoutTree, root: LayoutNodeKey) {
    layout_custom_unlink_panes(tree, root);
    let mut detached_panes = Vec::new();
    tree.remove_subtree(root, false, &mut detached_panes);
}
fn layout_append(
    tree: &mut LayoutTree,
    root: LayoutNodeKey,
    writer: &mut ByteWriter,
    flags: i32,
) -> AppendResult {
    if flags & LAYOUT_CUSTOM_OLD_FORMAT == 0 {
        return layout_append_v2(tree, root, writer);
    }
    if !tree.is_tiled(root) && !tree.has_tiled_child(root) {
        return Err(UnserializableCell);
    }
    let Some(compatible) = layout_custom_create_compat(tree, root) else {
        return Err(UnserializableCell);
    };
    let result = layout_append_v1(tree, compatible, writer);
    layout_custom_free_compat(tree, compatible);
    result
}
fn layout_check(tree: &LayoutTree, cell: LayoutNodeKey) -> bool {
    let mut span = 0;
    match tree.kind(cell) {
        layout_type::LAYOUT_LEFTRIGHT => {
            for &child in tree.children(cell) {
                if tree.is_tiled(child) || tree.has_tiled_child(child) {
                    let child_geometry = tree.geometry(child);
                    if child_geometry.sy
                        != tree
                            .geometry(cell)
                            .sy
                        || !layout_check(tree, child)
                    {
                        return false;
                    }
                    span = add_parsed_cell_span(span, child_geometry.sx);
                }
            }
            if span != 0
                && span - 1
                    != tree
                        .geometry(cell)
                        .sx
            {
                return false;
            }
        }
        layout_type::LAYOUT_TOPBOTTOM => {
            for &child in tree.children(cell) {
                if tree.is_tiled(child) || tree.has_tiled_child(child) {
                    let child_geometry = tree.geometry(child);
                    if child_geometry.sx
                        != tree
                            .geometry(cell)
                            .sx
                        || !layout_check(tree, child)
                    {
                        return false;
                    }
                    span = add_parsed_cell_span(span, child_geometry.sy);
                }
            }
            if span != 0
                && span - 1
                    != tree
                        .geometry(cell)
                        .sy
            {
                return false;
            }
        }
        layout_type::LAYOUT_WINDOWPANE | _ => {}
    }
    true
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_parse(
    mut w: *mut window,
    mut input: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> i32 {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut pctx: layout_parse_ctx = layout_parse_ctx {
        version: 0,
        num_active: 0,
        tree: &raw mut (*w).layout,
        root: None,
        cause: ptr::null_mut(),
        size: 0,
        capacity: 0,
        cctxs: ptr::null_mut(),
    };
    let mut sx = 0;
    let mut sy = 0;
    layout_parse_init_ctx(&raw mut pctx, cause);
    if layout_construct(input, &raw mut pctx) != 0 as i32 {
        layout_parse_free_ctx(&raw mut pctx);
        return -1 as i32;
    }
    let with_floating = pctx.version > 1;
    let pane_count = window_count_panes(w, with_floating as i32);
    '_fail: {
        if pane_count == 0 {
            xasprintf(
                cause,
                b"window @%u has no panes\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id
                    .get(),
            );
        } else {
            loop {
                let root = pctx
                    .root
                    .expect("constructed layout root");
                let tree = &mut *pctx.tree;
                let cell_count = tree.count_cells(root, with_floating);
                if pane_count > cell_count {
                    xasprintf(
                        cause,
                        b"have %u panes but need %u\0".as_ptr() as *const ::core::ffi::c_char,
                        pane_count,
                        cell_count,
                    );
                    break '_fail;
                }
                if pane_count == cell_count {
                    break;
                }
                let child = layout_find_bottomright(tree, root);
                if pctx.version > 1 && layout_parse_remove_cctx(&raw mut pctx, child) != 0 {
                    *cause = xstrdup(c"empty/missing layout parse context".as_ptr());
                    break '_fail;
                }
                remove_candidate_cell(tree, child, &mut pctx.root);
            }
            let root = pctx
                .root
                .take()
                .expect("constructed layout root");
            let tree = &mut *pctx.tree;
            match tree.kind(root) {
                layout_type::LAYOUT_LEFTRIGHT => {
                    for &child in tree.children(root) {
                        if tree.is_tiled(child) || tree.has_tiled_child(child) {
                            // A layout string may contain `UINT_MAX` as a cell height.
                            let geometry = tree.geometry(child);
                            sy = geometry
                                .sy
                                .wrapping_add(1);
                            sx = add_parsed_cell_span(sx, geometry.sx);
                        }
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    for &child in tree.children(root) {
                        if tree.is_tiled(child) || tree.has_tiled_child(child) {
                            // A layout string may contain `UINT_MAX` as a cell width.
                            let geometry = tree.geometry(child);
                            sx = geometry
                                .sx
                                .wrapping_add(1);
                            sy = add_parsed_cell_span(sy, geometry.sy);
                        }
                    }
                }
                layout_type::LAYOUT_WINDOWPANE | _ => {}
            }
            let geometry = tree.geometry(root);
            if tree.kind(root) != layout_type::LAYOUT_WINDOWPANE
                && sx != 0
                && sy != 0
                && (geometry.sx != sx || geometry.sy != sy)
            {
                layout_print_tree(tree, root, c"layout_parse".as_ptr(), 0);
                tree.set_dimensions(root, sx - 1, sy - 1);
            }
            if !layout_check(tree, root) {
                *cause =
                    xstrdup(b"size mismatch after applying layout\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                if tree.is_tiled(root) || tree.has_tiled_child(root) {
                    let geometry = tree.geometry(root);
                    window_resize(w, geometry.sx, geometry.sy, -1, -1);
                }
                if pctx.version == 1 {
                    wp = crate::mux::window::window_pane_first(w);
                    while !wp.is_null() {
                        if window_pane_is_floating(wp) != 0 {
                            let pane = &*wp;
                            if let Some(cell) = pane.layout_cell() {
                                tree.detach(cell);
                            }
                        }
                        wp = crate::mux::window::window_pane_next(w, wp);
                    }
                }
                let old_root = (*w)
                    .layout_root()
                    .expect("current layout root");
                let mut detached_panes = Vec::new();
                tree.remove_subtree(old_root, false, &mut detached_panes);
                (*w).set_layout_root(None);
                wp = crate::mux::window::window_pane_first(w);
                while !wp.is_null() {
                    let pane = &mut *wp;
                    if detached_panes.contains(&pane.model_key()) {
                        pane.set_layout_cell(None);
                    }
                    wp = crate::mux::window::window_pane_next(w, wp);
                }
                (*w).set_layout_root(Some(root));
                layout_assign(w, &raw mut pctx);
                layout_fix_offsets(&mut *w);
                layout_fix_panes(&mut *w, None);
                if pctx.version > 1 {
                    layout_parse_apply_ctx(w, &raw mut pctx);
                }
                recalculate_sizes();
                layout_print_tree(tree, root, c"layout_parse".as_ptr(), 0);
                if pctx.version == 1 {
                    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
                }
                layout_parse_free_ctx(&raw mut pctx);
                return 0 as i32;
            }
        }
    }
    if let Some(root) = pctx
        .root
        .take()
    {
        let tree = &mut *pctx.tree;
        let mut detached_panes = Vec::new();
        tree.remove_subtree(root, false, &mut detached_panes);
    }
    layout_parse_free_ctx(&raw mut pctx);
    return -1 as i32;
}
unsafe extern "C" fn layout_assign_from_ctx(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    let mut wp: *mut window_pane = ptr::null_mut();
    // SAFETY: cctxs owns at least size initialized cell contexts.
    let cells = std::slice::from_raw_parts_mut((*pctx).cctxs, (*pctx).size as usize);
    cells.sort_by(layout_parse_index_cmp);
    wp = crate::mux::window::window_pane_first(w);
    for context in cells {
        let pane = &mut *wp;
        (*w).layout
            .make_leaf(context.cell, pane.model_key());
        pane.set_layout_cell(Some(context.cell));
        wp = crate::mux::window::window_pane_next(w, wp);
    }
}
unsafe fn layout_assign_fallback_tiled(
    window_pointer: *mut window,
    pane_pointer: &mut *mut window_pane,
    cell: LayoutNodeKey,
) {
    match (*window_pointer)
        .layout
        .kind(cell)
    {
        layout_type::LAYOUT_WINDOWPANE => {
            while !(*pane_pointer).is_null()
                && (**pane_pointer)
                    .layout_cell()
                    .is_some()
            {
                *pane_pointer = crate::mux::window::window_pane_next(window_pointer, *pane_pointer);
            }
            if (*pane_pointer).is_null() {
                return;
            }
            let pane = &mut **pane_pointer;
            (*window_pointer)
                .layout
                .make_leaf(cell, pane.model_key());
            pane.set_layout_cell(Some(cell));
            *pane_pointer = crate::mux::window::window_pane_next(window_pointer, *pane_pointer);
        }
        layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
            let children = (*window_pointer)
                .layout
                .children(cell)
                .to_vec();
            for child in children {
                layout_assign_fallback_tiled(window_pointer, pane_pointer, child);
            }
        }
        _ => {}
    };
}
unsafe fn layout_assign_fallback(window_pointer: *mut window, mut root: LayoutNodeKey) {
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    layout_assign_fallback_tiled(window_pointer, &mut pane_pointer, root);
    if window_count_panes(window_pointer, 1) > 1
        && (*window_pointer)
            .layout
            .kind(root)
            == layout_type::LAYOUT_WINDOWPANE
    {
        let parent = (*window_pointer)
            .layout
            .create(None);
        (*window_pointer)
            .layout
            .make_node(parent, layout_type::LAYOUT_TOPBOTTOM);
        let geometry = (*window_pointer)
            .layout
            .geometry(root);
        (*window_pointer)
            .layout
            .set_geometry(parent, geometry);
        (*window_pointer)
            .layout
            .prepend(parent, root);
        (*window_pointer).set_layout_root(Some(parent));
        root = parent;
    }
    pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if window_pane_is_floating(pane_pointer) != 0 {
            let pane = &*pane_pointer;
            let cell = pane
                .layout_cell()
                .expect("floating pane must have a layout cell");
            (*window_pointer)
                .layout
                .append(root, cell);
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
}
unsafe extern "C" fn layout_assign(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    if (*pctx).size > 0 as i32 {
        layout_assign_from_ctx(w, pctx);
    } else {
        let root = (*w)
            .layout_root()
            .expect("layout window must have a root");
        layout_assign_fallback(w, root);
    };
}
unsafe extern "C" fn layout_construct_cell(
    tree: *mut LayoutTree,
    parent: Option<LayoutNodeKey>,
    mut layout: *mut *const ::core::ffi::c_char,
) -> Option<LayoutNodeKey> {
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut saved: *const ::core::ffi::c_char = ptr::null();
    if *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
        == 0
    {
        return None;
    }
    if sscanf(
        *layout,
        b"%ux%u,%d,%d\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut sx,
        &raw mut sy,
        &raw mut xoff,
        &raw mut yoff,
    ) != 4 as i32
    {
        return None;
    }
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != 'x' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != ',' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != ',' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 == ',' as i32 {
        saved = *layout;
        *layout = (*layout).offset(1);
        while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
            & C2Rust_Unnamed::_ISdigit.0 as i32 as u16 as i32
            != 0
        {
            *layout = (*layout).offset(1);
        }
        if **layout as i32 == 'x' as i32 {
            *layout = saved;
        }
    }
    let cell = (*tree).create(parent);
    (*tree).set_size(cell, sx, sy, xoff, yoff);
    Some(cell)
}
unsafe extern "C" fn layout_construct_v1(
    tree: *mut LayoutTree,
    parent: Option<LayoutNodeKey>,
    mut layout: *mut *const ::core::ffi::c_char,
    mut depth: u32,
) -> Option<LayoutNodeKey> {
    if depth > LAYOUT_V1_MAX_DEPTH as u32 {
        return None;
    }
    let cell = layout_construct_cell(tree, parent, layout)?;
    '_fail: {
        match **layout as i32 {
            44 | 125 | 93 | 0 => return Some(cell),
            123 => {
                (*tree).set_kind(cell, layout_type::LAYOUT_LEFTRIGHT);
            }
            91 => {
                (*tree).set_kind(cell, layout_type::LAYOUT_TOPBOTTOM);
            }
            _ => {
                break '_fail;
            }
        }
        loop {
            *layout = (*layout).offset(1);
            let Some(child) = layout_construct_v1(tree, Some(cell), layout, depth + 1) else {
                break '_fail;
            };
            (*tree).append(cell, child);
            if **layout as i32 != ',' as i32 {
                break;
            }
        }
        match (*tree).kind(cell) {
            layout_type::LAYOUT_LEFTRIGHT => {
                if **layout as i32 != '}' as i32 {
                    break '_fail;
                }
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                if **layout as i32 != ']' as i32 {
                    break '_fail;
                }
            }
            _ => {
                break '_fail;
            }
        }
        *layout = (*layout).offset(1);
        return Some(cell);
    }
    let mut detached_panes = Vec::new();
    (*tree).remove_subtree(cell, false, &mut detached_panes);
    None
}
unsafe extern "C" fn layout_parse_json(mut jnroot: *mut json_node, mut pctx: *mut layout_parse_ctx) -> i32 {
    let mut jn: *mut json_node = ptr::null_mut();
    let mut object: *mut json_node = ptr::null_mut();
    let mut num: i64 = 0;
    let mut cause: *mut *mut ::core::ffi::c_char = (*pctx).cause;
    if json_get_object(jnroot, &raw mut jn) != 0 as i32 {
        *cause = xstrdup(b"invalid layout json\0".as_ptr() as *const ::core::ffi::c_char);
    } else if json_find_number(jn, b"V\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
        == 0 as i32
    {
        (*pctx).version = num;
        if json_find_object(jn, b"L\0".as_ptr() as *const ::core::ffi::c_char, &raw mut object, cause)
            == 0 as i32
        {
            (*pctx).root = layout_parse_json_layout(object, None, pctx);
            if (*pctx)
                .root
                .is_some()
            {
                json_destroy_node(jnroot);
                return 0 as i32;
            }
        }
    }
    json_destroy_node(jnroot);
    if let Some(root) = (*pctx)
        .root
        .take()
    {
        let tree = &mut *(*pctx).tree;
        let mut detached_panes = Vec::new();
        tree.remove_subtree(root, false, &mut detached_panes);
    }
    return -1 as i32;
}
unsafe extern "C" fn layout_parse_json_layout(
    mut node: *mut json_node,
    parent: Option<LayoutNodeKey>,
    mut pctx: *mut layout_parse_ctx,
) -> Option<LayoutNodeKey> {
    let mut member: *mut json_node = ptr::null_mut();
    let mut array: *mut json_node = ptr::null_mut();
    let tree = &mut *(*pctx).tree;
    let cell = tree.create(parent);
    let mut str: *const ::core::ffi::c_char = ptr::null();
    let mut num: i64 = 0;
    let mut cause: *mut *mut ::core::ffi::c_char = (*pctx).cause;
    let mut boolean: i32 = 0;
    let mut index: i32 = 0;
    let mut zindex: i32 = 0;
    let mut active: i32 = -1 as i32;
    let mut last: i32 = -1 as i32;
    '_fail: {
        if json_find_string(node, b"t\0".as_ptr() as *const ::core::ffi::c_char, &raw mut str, cause) == 0 as i32
        {
            if strcmp(str, b"p\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                tree.set_kind(cell, layout_type::LAYOUT_WINDOWPANE);
            } else if strcmp(str, b"v\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                tree.set_kind(cell, layout_type::LAYOUT_TOPBOTTOM);
            } else if strcmp(str, b"h\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                tree.set_kind(cell, layout_type::LAYOUT_LEFTRIGHT);
            } else {
                xasprintf(cause, b"unknown cell type \"%s\"\0".as_ptr() as *const ::core::ffi::c_char, str);
                break '_fail;
            }
            if json_find_number(node, b"w\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
                == 0 as i32
            {
                if num < PANE_MINIMUM as i64 || num > PANE_MAXIMUM as i64 {
                    xasprintf(cause, b"invalid width %lld\0".as_ptr() as *const ::core::ffi::c_char, num as i64);
                } else {
                    tree.set_width(cell, num as u32);
                    if json_find_number(node, b"h\0".as_ptr() as *const ::core::ffi::c_char, &raw mut num, cause)
                        == 0 as i32
                    {
                        if num < PANE_MINIMUM as i64 || num > PANE_MAXIMUM as i64 {
                            xasprintf(
                                cause,
                                b"invalid height %lld\0".as_ptr() as *const ::core::ffi::c_char,
                                num as i64,
                            );
                        } else {
                            tree.set_height(cell, num as u32);
                            if json_find_number(
                                node,
                                b"x\0".as_ptr() as *const ::core::ffi::c_char,
                                &raw mut num,
                                cause,
                            ) == 0 as i32
                            {
                                if num < -(WINDOW_MAXIMUM as i64) || num > WINDOW_MAXIMUM as i64 {
                                    xasprintf(
                                        cause,
                                        b"invalid x-offset %lld\0".as_ptr() as *const ::core::ffi::c_char,
                                        num as i64,
                                    );
                                } else {
                                    tree.set_xoff(cell, num as i32);
                                    if json_find_number(
                                        node,
                                        b"y\0".as_ptr() as *const ::core::ffi::c_char,
                                        &raw mut num,
                                        cause,
                                    ) == 0 as i32
                                    {
                                        if num < -(WINDOW_MAXIMUM as i64) || num > WINDOW_MAXIMUM as i64 {
                                            xasprintf(
                                                cause,
                                                b"invalid y-offset %lld\0".as_ptr()
                                                    as *const ::core::ffi::c_char,
                                                num as i64,
                                            );
                                        } else {
                                            tree.set_yoff(cell, num as i32);
                                            's_300: {
                                                if tree.kind(cell) == layout_type::LAYOUT_WINDOWPANE {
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
                                                    ) != 0 as i32
                                                    {
                                                        break '_fail;
                                                    } else if num < 0 as i64 || num > INT_MAX as i64 {
                                                        xasprintf(
                                                            cause,
                                                            b"invalid index %lld\0".as_ptr()
                                                                as *const ::core::ffi::c_char,
                                                            num as i64,
                                                        );
                                                        break '_fail;
                                                    } else {
                                                        index = num as i32;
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
                                                            ) != 0 as i32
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
                                                            ) != 0 as i32
                                                            {
                                                                break '_fail;
                                                            } else if num < 0 as i64 || num > INT_MAX as i64 {
                                                                xasprintf(
                                                                    cause,
                                                                    b"invalid last %lld\0".as_ptr()
                                                                        as *const ::core::ffi::c_char,
                                                                    num as i64,
                                                                );
                                                                break '_fail;
                                                            } else {
                                                                last = num as i32;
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
                                                            ) != 0 as i32
                                                            {
                                                                break '_fail;
                                                            } else if num < 0 as i64
                                                                || num > (INT_MAX - 1 as i32) as i64
                                                            {
                                                                xasprintf(
                                                                    cause,
                                                                    b"invalid floating zindex %lld\0".as_ptr()
                                                                        as *const ::core::ffi::c_char,
                                                                    num as i64,
                                                                );
                                                                break '_fail;
                                                            } else {
                                                                zindex = num as i32;
                                                                tree.set_floating(cell, true);
                                                            }
                                                        } else {
                                                            zindex = INT_MAX;
                                                        }
                                                        layout_parse_add_cctx(
                                                            pctx, cell, active, last, index, zindex,
                                                        );
                                                    }
                                                } else if json_find_array(
                                                    node,
                                                    b"c\0".as_ptr() as *const ::core::ffi::c_char,
                                                    &raw mut array,
                                                    cause,
                                                ) != 0 as i32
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
                                                            let Some(child) = layout_parse_json_layout(
                                                                member,
                                                                Some(cell),
                                                                pctx,
                                                            ) else {
                                                                break '_fail;
                                                            };
                                                            tree.append(cell, child);
                                                            member = json_array_next(member);
                                                        }
                                                    }
                                                }
                                            }
                                            return Some(cell);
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
    let mut detached_panes = Vec::new();
    tree.remove_subtree(cell, false, &mut detached_panes);
    None
}
unsafe extern "C" fn layout_construct(
    mut input: *const ::core::ffi::c_char,
    mut pctx: *mut layout_parse_ctx,
) -> i32 {
    let mut json: *mut json_node = ptr::null_mut();
    let mut csum: u16 = 0;
    let mut n: i32 = 0 as i32;
    while *(*__ctype_b_loc()).offset(*input as u8 as i32 as isize) as i32
        & C2Rust_Unnamed::_ISspace.0 as i32 as u16 as i32
        != 0
    {
        input = input.offset(1);
    }
    if *input as i32 != '{' as i32 {
        if sscanf(input, b"%hx,%n\0".as_ptr() as *const ::core::ffi::c_char, &raw mut csum, &raw mut n)
            != 1 as i32
            || n != 5 as i32
        {
            *(*pctx).cause = xstrdup(b"malformed layout header\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        input = input.offset(n as isize);
        if csum != layout_checksum(CStr::from_ptr(input).to_bytes()) {
            *(*pctx).cause = xstrdup(b"invalid layout checksum\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        (*pctx).root = layout_construct_v1((*pctx).tree, None, &raw mut input, 0);
        if (*pctx)
            .root
            .is_none()
        {
            *(*pctx).cause = xstrdup(b"invalid layout\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        if *input as i32 != '\0' as i32 {
            *(*pctx).cause = xstrdup(b"trailing data\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        (*pctx).version = 1 as i64;
    } else {
        json = json_parse(input, (*pctx).cause);
        if json.is_null() {
            return -1 as i32;
        }
        if layout_parse_json(json, pctx) != 0 as i32 {
            return -1 as i32;
        }
        if (*pctx).version != 2 as i64 {
            *(*pctx).cause = xstrdup(b"version mismatch\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        if (*pctx).num_active > 1 as i32 {
            *(*pctx).cause = xstrdup(b"more than one active pane\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        if (*pctx).size == 0 as i32 {
            *(*pctx).cause = xstrdup(b"no panes\0".as_ptr() as *const ::core::ffi::c_char);
            return -1 as i32;
        }
        if layout_parse_ctx_check_indexes(pctx) == 0 {
            return -1 as i32;
        }
    }
    return 0 as i32;
}
unsafe extern "C" fn layout_parse_apply_ctx(mut w: *mut window, mut pctx: *mut layout_parse_ctx) {
    let mut cctx: *mut layout_parse_cell_ctx = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wpnext: *mut window_pane = ptr::null_mut();
    let mut i: i32 = 0;
    wp = crate::mux::window::window_pane_zfirst(w);
    while !wp.is_null() {
        wpnext = crate::mux::window::window_pane_znext(w, wp);
        if window_pane_is_floating(wp) != 0 {
            let key = (*wp).model_key();
            (*w).z_order
                .retain(|pane| *pane != key);
        }
        wp = wpnext;
    }
    // SAFETY: cctxs owns at least size initialized cell contexts.
    let cells = std::slice::from_raw_parts_mut((*pctx).cctxs, (*pctx).size as usize);
    cells.sort_by(layout_parse_zindex_cmp);
    i = 0 as i32;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        wp = (*w)
            .layout
            .pane((*cctx).cell);
        if window_pane_is_floating(wp) != 0 {
            (*w).z_order
                .insert(0, (*wp).model_key());
        }
        i += 1;
    }
    i = 0 as i32;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        if (*cctx).active == 1 as i32 {
            window_set_active_pane(
                w,
                (*w).layout
                    .pane((*cctx).cell),
                1 as i32,
            );
            break;
        } else {
            i += 1;
        }
    }
    while !crate::mux::window::window_pane_last_first(w).is_null() {
        wp = crate::mux::window::window_pane_last_first(w);
        window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    }
    // SAFETY: cctxs owns at least size initialized cell contexts.
    let cells = std::slice::from_raw_parts_mut((*pctx).cctxs, (*pctx).size as usize);
    cells.sort_by(layout_parse_last_cmp);
    i = 0 as i32;
    while i < (*pctx).size {
        cctx = (*pctx)
            .cctxs
            .offset(i as isize);
        wp = (*w)
            .layout
            .pane((*cctx).cell);
        if !((*cctx).last < 0 as i32 || (*cctx).active == 1 as i32) {
            window_pane_stack_push(&raw mut (*w).last_panes, wp);
        }
        i += 1;
    }
}
unsafe extern "C" fn layout_parse_ctx_check_indexes(mut pctx: *mut layout_parse_ctx) -> i32 {
    let mut i: i32 = 0;
    let mut n: i32 = 0;
    // SAFETY: cctxs owns at least size initialized cell contexts.
    let cells = std::slice::from_raw_parts_mut((*pctx).cctxs, (*pctx).size as usize);
    cells.sort_by(layout_parse_index_cmp);
    i = 1 as i32;
    while i < (*pctx).size {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .index
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as i32) as isize))
            .index
        {
            *(*pctx).cause = xstrdup(b"duplicate pane index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as i32;
        }
        i += 1;
    }
    cells.sort_by(layout_parse_zindex_cmp);
    n = 0 as i32;
    while n < (*pctx).size
        && (*(*pctx)
            .cctxs
            .offset(n as isize))
        .zindex
            == INT_MAX
    {
        n += 1;
    }
    i = n + 1 as i32;
    while i < (*pctx).size {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .zindex
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as i32) as isize))
            .zindex
        {
            *(*pctx).cause = xstrdup(b"duplicate pane z-index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as i32;
        }
        i += 1;
    }
    cells.sort_by(layout_parse_last_cmp);
    n = 0 as i32;
    while n < (*pctx).size
        && (*(*pctx)
            .cctxs
            .offset(n as isize))
        .last
            >= 0 as i32
    {
        n += 1;
    }
    i = 1 as i32;
    while i < n {
        if (*(*pctx)
            .cctxs
            .offset(i as isize))
        .last
            == (*(*pctx)
                .cctxs
                .offset((i - 1 as i32) as isize))
            .last
        {
            *(*pctx).cause = xstrdup(b"duplicate last pane index\0".as_ptr() as *const ::core::ffi::c_char);
            return 0 as i32;
        }
        i += 1;
    }
    return 1 as i32;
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
    use std::ffi::CString;

    use super::*;

    /// A cell tree owned by the test, freed as a whole.
    struct TestLayout {
        tree: Box<LayoutTree>,
        root: LayoutNodeKey,
    }

    impl TestLayout {
        /// Builds a node of `r#type` at the given geometry over `children`, each
        /// described as a leaf geometry.
        fn node(r#type: layout_type, geometry: (u32, u32, i32, i32), children: &[(u32, u32, i32, i32)]) -> Self {
            let mut tree = Box::<LayoutTree>::default();
            let root = tree.create(None);
            tree.set_kind(root, r#type);
            set_geometry(&mut tree, root, geometry);
            for &geometry in children {
                let child = tree.create(Some(root));
                set_geometry(&mut tree, child, geometry);
                tree.append(root, child);
            }
            Self {
                tree,
                root,
            }
        }

        fn leaf(geometry: (u32, u32, i32, i32)) -> Self {
            let mut tree = Box::<LayoutTree>::default();
            let root = tree.create(None);
            set_geometry(&mut tree, root, geometry);
            Self {
                tree,
                root,
            }
        }
    }

    impl Drop for TestLayout {
        fn drop(&mut self) {
            let mut detached_panes = Vec::new();
            self.tree
                .remove_subtree(self.root, false, &mut detached_panes);
        }
    }

    fn set_geometry(tree: &mut LayoutTree, cell: LayoutNodeKey, (sx, sy, xoff, yoff): (u32, u32, i32, i32)) {
        tree.set_size(cell, sx, sy, xoff, yoff);
    }

    /// Serializes a tree the way `layout_dump` does, without the envelope.
    fn appended_v1(layout: &TestLayout) -> Vec<u8> {
        let mut appended = Ok(());
        let body = try_build_bytes(|writer| appended = layout_append_v1(&layout.tree, layout.root, writer))
            .expect("layout must fit");
        assert!(appended.is_ok(), "layout must be serializable");
        body
    }

    fn construct_layout(input: &[u8]) -> Result<(TestLayout, i64, i32), String> {
        let input = CString::new(input).expect("layout fixture contains NUL");
        let mut cause = ptr::null_mut();
        let mut tree = Box::<LayoutTree>::default();
        let mut context = layout_parse_ctx {
            version: -1,
            num_active: 0,
            tree: &raw mut *tree,
            root: None,
            cause: &raw mut cause,
            size: 0,
            capacity: 0,
            cctxs: ptr::null_mut(),
        };
        unsafe {
            layout_parse_init_ctx(&raw mut context, &raw mut cause);
            let result = layout_construct(input.as_ptr(), &raw mut context);
            let message = if cause.is_null() {
                String::new()
            } else {
                CStr::from_ptr(cause)
                    .to_string_lossy()
                    .into_owned()
            };
            free(cause.cast());
            if result != 0 {
                layout_parse_free_ctx(&raw mut context);
                return Err(message);
            }
            let layout = TestLayout {
                tree,
                root: context
                    .root
                    .expect("constructed test layout"),
            };
            context.root = None;
            let version = context.version;
            let pane_count = context.size;
            layout_parse_free_ctx(&raw mut context);
            Ok((layout, version, pane_count))
        }
    }

    #[test]
    fn version_one_layout_round_trips_the_cell_tree() {
        let body = b"80x24,0,0{39x24,0,0,40x24,40,0}";
        let serialized = layout_wrap_body(body, LAYOUT_CUSTOM_OLD_FORMAT).unwrap();
        let (layout, version, _) = construct_layout(&serialized).expect("valid v1 layout");
        assert_eq!(version, 1);
        assert_eq!(appended_v1(&layout), body);
        assert_eq!(
            layout
                .tree
                .count_cells(layout.root, false),
            2
        );
    }

    #[test]
    fn version_two_layout_constructs_ordered_panes_and_floating_leaf() {
        let input = br#"{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":80,"h":11,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":80,"h":12,"x":0,"y":12,"i":1,"z":0}]}}"#;
        let (layout, version, panes) = construct_layout(input).expect("valid v2 layout");
        assert_eq!((version, panes), (2, 2));
        assert_eq!(
            layout
                .tree
                .count_cells(layout.root, true),
            2
        );
        assert_eq!(
            layout
                .tree
                .count_cells(layout.root, false),
            1
        );
        let first = layout
            .tree
            .first_child(layout.root)
            .expect("first child");
        let second = layout
            .tree
            .next(first)
            .expect("second child");
        assert_eq!(
            layout
                .tree
                .geometry(first)
                .yoff,
            0
        );
        assert_eq!(
            layout
                .tree
                .geometry(second)
                .yoff,
            12
        );
    }

    #[test]
    fn malformed_layout_discards_only_its_candidate_tree() {
        let body = b"80x24,0,0{39x24,0,0,40x24,40,0}";
        let serialized = layout_wrap_body(body, LAYOUT_CUSTOM_OLD_FORMAT).unwrap();
        let (current, _, _) = construct_layout(&serialized).expect("current layout");
        let invalid = layout_wrap_body(b"80x24,0,0{39x24,0,0,broken}", LAYOUT_CUSTOM_OLD_FORMAT).unwrap();
        assert_eq!(
            construct_layout(&invalid)
                .err()
                .as_deref(),
            Some("invalid layout")
        );
        assert_eq!(appended_v1(&current), body);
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

        let out = layout_wrap_body(body, 0 as i32).expect("envelope must fit");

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
        let _ = try_build_bytes(|writer| appended = layout_append_v2(&layout.tree, layout.root, writer));

        assert!(appended.is_err(), "an empty node has no JSON form");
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
            let appended = layout_append_v1(&layout.tree, layout.root, ls);
            assert!(appended.is_ok(), "the tree itself is still serializable");
        });

        assert!(body.is_err(), "a refused allocation must not produce a body");
    }
}
