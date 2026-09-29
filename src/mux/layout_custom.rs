use std::collections::TryReserveError;
use std::ffi::{CStr, c_char};
use std::ptr;

use bstr::BString;

use crate::mux::model::LayoutNodeKey;
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__ctype_b_loc, sscanf};

use crate::format::json::{self, Node};
use crate::mux::layout::LayoutTree;
pub use crate::mux::window::LayoutCellKind;

pub use crate::mux::window::{Pane, Window};

use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::layout::{layout_fix_offsets, layout_fix_panes, layout_print_tree};
use crate::mux::window::{
    window_count_panes, window_pane_index, window_pane_is_floating, window_pane_last_index,
    window_pane_stack_push, window_pane_stack_remove, window_pane_zindex, window_resize, window_set_active_pane,
};

use crate::mux::resize::recalculate_sizes;
use crate::platform::libc_bindings::CTypeMask;
use crate::platform::xmalloc::xmemdup;

struct LayoutParseContext<'a> {
    version: i64,
    num_active: i32,
    tree: &'a mut LayoutTree,
    root: Option<LayoutNodeKey>,
    cells: Vec<LayoutParseCellContext>,
}

impl<'a> LayoutParseContext<'a> {
    fn new(tree: &'a mut LayoutTree) -> Self {
        Self {
            version: -1,
            num_active: 0,
            tree,
            root: None,
            cells: Vec::with_capacity(64),
        }
    }

    fn discard_candidate(&mut self) {
        if let Some(root) = self
            .root
            .take()
        {
            let mut detached_panes = Vec::new();
            self.tree
                .remove_subtree(root, false, &mut detached_panes);
        }
        self.cells
            .clear();
    }

    fn finish(self) -> LayoutCandidate {
        LayoutCandidate {
            version: self.version,
            root: self.root,
            cells: self.cells,
        }
    }
}

struct LayoutCandidate {
    version: i64,
    root: Option<LayoutNodeKey>,
    cells: Vec<LayoutParseCellContext>,
}

impl LayoutCandidate {
    fn discard(&mut self, tree: &mut LayoutTree) {
        if let Some(root) = self
            .root
            .take()
        {
            let mut detached_panes = Vec::new();
            tree.remove_subtree(root, false, &mut detached_panes);
        }
        self.cells
            .clear();
    }
}

#[derive(Copy, Clone)]
struct LayoutParseCellContext {
    cell: LayoutNodeKey,
    active: i32,
    last: i32,
    index: i32,
    zindex: i32,
}
pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: i32 = 1;
pub const PANE_MAXIMUM: i32 = 10000;
pub const WINDOW_MAXIMUM: i32 = 10000;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1;
pub const LAYOUT_V1_MAX_DEPTH: i32 = 1000;

type LayoutParseResult<T> = Result<T, BString>;

fn build_parse_error(build: impl FnOnce(&mut ByteWriter)) -> BString {
    match try_build_bytes(build) {
        Ok(error) => BString::from(error),
        Err(_) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
    }
}

fn json_string(node: &Node, key: &[u8]) -> LayoutParseResult<BString> {
    node.find_string(key)
        .map(BString::from)
}

fn json_number(node: &Node, key: &[u8]) -> LayoutParseResult<i64> {
    node.find_number(key)
}

fn json_boolean(node: &Node, key: &[u8]) -> LayoutParseResult<i32> {
    node.find_boolean(key)
        .map(i32::from)
}

fn json_object<'a>(node: &'a Node, key: &[u8]) -> LayoutParseResult<&'a Node> {
    node.find_object(key)
}

fn json_array<'a>(node: &'a Node, key: &[u8]) -> LayoutParseResult<&'a [Node]> {
    node.find_array(key)
}

// `select-layout` parses cell sizes with `%u`, so both additions can wrap.
fn add_parsed_cell_span(total: u32, cell: u32) -> u32 {
    total.wrapping_add(cell.wrapping_add(1))
}
fn layout_parse_index_cmp(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    a.index
        .cmp(&b.index)
}
fn layout_parse_zindex_cmp(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.zindex
        .cmp(&a.zindex)
}
fn layout_parse_last_cmp(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.last
        .cmp(&a.last)
}
/// A cell that has no serialized form, so the whole dump is abandoned.
///
/// This is the old `-1` return of the append functions; `layout_dump` turns it
/// back into the `NULL` its callers already expect.
struct UnserializableCell;

type AppendResult = Result<(), UnserializableCell>;

fn layout_parse_add_cctx(
    context: &mut LayoutParseContext<'_>,
    cell: LayoutNodeKey,
    mut active: i32,
    mut last: i32,
    mut index: i32,
    mut zindex: i32,
) {
    context
        .cells
        .push(LayoutParseCellContext {
            cell,
            active,
            last,
            index,
            zindex,
        });
}
fn layout_parse_remove_cctx(context: &mut LayoutCandidate, cell: LayoutNodeKey) -> bool {
    if let Some(index) = context
        .cells
        .iter()
        .position(|context| context.cell == cell)
    {
        context
            .cells
            .swap_remove(index);
        return true;
    }
    false
}
fn layout_find_bottomright(tree: &LayoutTree, mut cell: LayoutNodeKey) -> LayoutNodeKey {
    while tree.kind(cell) != LayoutCellKind::LAYOUT_WINDOWPANE {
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
        let change = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            geometry.sx as i32 + 1
        } else {
            geometry.sy as i32 + 1
        };
        let layout_root = (*root).expect("candidate layout root");
        tree.resize_adjust(neighbour, kind, change, Some(layout_root), 0, PANE_MINIMUM as u32);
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

fn remove_layout_root(tree: &mut LayoutTree, root: Option<LayoutNodeKey>) -> Vec<crate::mux::model::PaneKey> {
    let mut detached_panes = Vec::new();
    if let Some(root) = root {
        tree.remove_subtree(root, false, &mut detached_panes);
    }
    detached_panes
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
        Err(_cause) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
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
        Err(_cause) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
    }
}
/// Appends one cell in the JSON (v2) format.
fn layout_append_v2(tree: &LayoutTree, cell: LayoutNodeKey, writer: &mut ByteWriter) -> AppendResult {
    let kind = tree.kind(cell);
    let letter: u8 = match kind {
        LayoutCellKind::LAYOUT_TOPBOTTOM => b'v',
        LayoutCellKind::LAYOUT_LEFTRIGHT => b'h',
        LayoutCellKind::LAYOUT_WINDOWPANE => b'p',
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

    if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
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
        LayoutCellKind::LAYOUT_LEFTRIGHT => b"{}",
        LayoutCellKind::LAYOUT_TOPBOTTOM => b"[]",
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
    if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE && tree.is_floating(cell) {
        return None;
    }
    let copy = tree.create(None);
    tree.set_kind(copy, tree.kind(cell));
    tree.set_floating(copy, tree.is_floating(cell));
    tree.set_pane(copy, tree.pane_key(cell));
    tree.set_geometry(copy, tree.geometry(cell));
    match tree.kind(cell) {
        LayoutCellKind::LAYOUT_TOPBOTTOM | LayoutCellKind::LAYOUT_LEFTRIGHT => {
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
        LayoutCellKind::LAYOUT_WINDOWPANE | _ => {}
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
        LayoutCellKind::LAYOUT_WINDOWPANE => {
            tree.set_pane(cell, None);
        }
        LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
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
        LayoutCellKind::LAYOUT_LEFTRIGHT => {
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
        LayoutCellKind::LAYOUT_TOPBOTTOM => {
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
        LayoutCellKind::LAYOUT_WINDOWPANE | _ => {}
    }
    true
}
pub unsafe fn layout_parse(w: *mut Window, input: *const c_char, cause: *mut *mut c_char) -> i32 {
    let result = (|| {
        let mut context = LayoutParseContext::new(&mut (*w).layout);
        if let Err(error) = layout_construct(input, &mut context) {
            context.discard_candidate();
            return Err(error);
        }
        let mut candidate = context.finish();
        let result = layout_apply_candidate(w, &mut candidate);
        if result.is_err() {
            candidate.discard(&mut (*w).layout);
        }
        result
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            *cause = xmemdup(
                error
                    .as_ptr()
                    .cast(),
                error.len(),
            );
            -1
        }
    }
}

unsafe fn layout_apply_candidate(w: *mut Window, candidate: &mut LayoutCandidate) -> LayoutParseResult<()> {
    let with_floating = candidate.version > 1;
    let pane_count = window_count_panes(w, with_floating as i32);
    if pane_count == 0 {
        return Err(build_parse_error(|error| {
            write!(
                error,
                "window @{} has no panes",
                (*w).id
                    .get()
            );
        }));
    }

    loop {
        let root = candidate
            .root
            .expect("constructed layout root");
        let cell_count = (*w)
            .layout
            .count_cells(root, with_floating);
        if pane_count > cell_count {
            return Err(build_parse_error(|error| {
                write!(error, "have {pane_count} panes but need {cell_count}");
            }));
        }
        if pane_count == cell_count {
            break;
        }
        let child = layout_find_bottomright(&(*w).layout, root);
        if candidate.version > 1 && !layout_parse_remove_cctx(candidate, child) {
            return Err(BString::from("empty/missing layout parse context"));
        }
        remove_candidate_cell(&mut (*w).layout, child, &mut candidate.root);
    }

    let root = candidate
        .root
        .expect("constructed layout root");
    let mut sx = 0;
    let mut sy = 0;
    match (*w)
        .layout
        .kind(root)
    {
        LayoutCellKind::LAYOUT_LEFTRIGHT => {
            for &child in (*w)
                .layout
                .children(root)
            {
                if (*w)
                    .layout
                    .is_tiled(child)
                    || (*w)
                        .layout
                        .has_tiled_child(child)
                {
                    // A layout string may contain `UINT_MAX` as a cell height.
                    let geometry = (*w)
                        .layout
                        .geometry(child);
                    sy = geometry
                        .sy
                        .wrapping_add(1);
                    sx = add_parsed_cell_span(sx, geometry.sx);
                }
            }
        }
        LayoutCellKind::LAYOUT_TOPBOTTOM => {
            for &child in (*w)
                .layout
                .children(root)
            {
                if (*w)
                    .layout
                    .is_tiled(child)
                    || (*w)
                        .layout
                        .has_tiled_child(child)
                {
                    // A layout string may contain `UINT_MAX` as a cell width.
                    let geometry = (*w)
                        .layout
                        .geometry(child);
                    sx = geometry
                        .sx
                        .wrapping_add(1);
                    sy = add_parsed_cell_span(sy, geometry.sy);
                }
            }
        }
        LayoutCellKind::LAYOUT_WINDOWPANE | _ => {}
    }

    let geometry = (*w)
        .layout
        .geometry(root);
    if (*w)
        .layout
        .kind(root)
        != LayoutCellKind::LAYOUT_WINDOWPANE
        && sx != 0
        && sy != 0
        && (geometry.sx != sx || geometry.sy != sy)
    {
        layout_print_tree(&(*w).layout, root, c"layout_parse".as_ptr(), 0);
        (*w).layout
            .set_dimensions(root, sx - 1, sy - 1);
    }
    if !layout_check(&(*w).layout, root) {
        return Err(BString::from("size mismatch after applying layout"));
    }
    if (*w)
        .layout
        .is_tiled(root)
        || (*w)
            .layout
            .has_tiled_child(root)
    {
        let geometry = (*w)
            .layout
            .geometry(root);
        window_resize(w, geometry.sx, geometry.sy, -1, -1);
    }
    if candidate.version == 1 {
        let mut pane_pointer = crate::mux::window::window_pane_first(w);
        while !pane_pointer.is_null() {
            if window_pane_is_floating(pane_pointer) != 0 {
                let pane = &*pane_pointer;
                if let Some(cell) = pane.layout_cell() {
                    (*w).layout
                        .detach(cell);
                }
            }
            pane_pointer = crate::mux::window::window_pane_next(w, pane_pointer);
        }
    }

    let detached_panes = remove_layout_root(&mut (*w).layout, (*w).layout_root());
    (*w).set_layout_root(None);
    let mut pane_pointer = crate::mux::window::window_pane_first(w);
    while !pane_pointer.is_null() {
        let pane = &mut *pane_pointer;
        if detached_panes.contains(&pane.model_key()) {
            pane.set_layout_cell(None);
        }
        pane_pointer = crate::mux::window::window_pane_next(w, pane_pointer);
    }
    candidate.root = None;
    (*w).set_layout_root(Some(root));
    if candidate
        .cells
        .is_empty()
    {
        layout_assign_fallback(w, root);
    } else {
        candidate
            .cells
            .sort_by(layout_parse_index_cmp);
        let mut pane_pointer = crate::mux::window::window_pane_first(w);
        for cell_context in &candidate.cells {
            let pane = &mut *pane_pointer;
            (*w).layout
                .make_leaf(cell_context.cell, pane.model_key());
            pane.set_layout_cell(Some(cell_context.cell));
            pane_pointer = crate::mux::window::window_pane_next(w, pane_pointer);
        }
    }
    layout_fix_offsets(&mut *w);
    layout_fix_panes(&mut *w, None);
    if candidate.version > 1 {
        layout_parse_apply_ctx(w, candidate);
    }
    recalculate_sizes();
    layout_print_tree(&(*w).layout, root, c"layout_parse".as_ptr(), 0);
    if candidate.version == 1 {
        events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    }
    Ok(())
}
unsafe fn layout_assign_fallback_tiled(
    window_pointer: *mut Window,
    pane_pointer: &mut *mut Pane,
    cell: LayoutNodeKey,
) {
    match (*window_pointer)
        .layout
        .kind(cell)
    {
        LayoutCellKind::LAYOUT_WINDOWPANE => {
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
        LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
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
unsafe fn layout_assign_fallback(window_pointer: *mut Window, mut root: LayoutNodeKey) {
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    layout_assign_fallback_tiled(window_pointer, &mut pane_pointer, root);
    if window_count_panes(window_pointer, 1) > 1
        && (*window_pointer)
            .layout
            .kind(root)
            == LayoutCellKind::LAYOUT_WINDOWPANE
    {
        let parent = (*window_pointer)
            .layout
            .create(None);
        (*window_pointer)
            .layout
            .make_node(parent, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
unsafe fn layout_construct_cell(
    tree: &mut LayoutTree,
    parent: Option<LayoutNodeKey>,
    mut layout: *mut *const ::core::ffi::c_char,
) -> Option<LayoutNodeKey> {
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut saved: *const ::core::ffi::c_char = ptr::null();
    if *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & CTypeMask::_ISdigit.0 as i32 as u16 as i32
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
        & CTypeMask::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != 'x' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & CTypeMask::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != ',' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & CTypeMask::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 != ',' as i32 {
        return None;
    }
    *layout = (*layout).offset(1);
    while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
        & CTypeMask::_ISdigit.0 as i32 as u16 as i32
        != 0
    {
        *layout = (*layout).offset(1);
    }
    if **layout as i32 == ',' as i32 {
        saved = *layout;
        *layout = (*layout).offset(1);
        while *(*__ctype_b_loc()).offset(**layout as u8 as i32 as isize) as i32
            & CTypeMask::_ISdigit.0 as i32 as u16 as i32
            != 0
        {
            *layout = (*layout).offset(1);
        }
        if **layout as i32 == 'x' as i32 {
            *layout = saved;
        }
    }
    let cell = tree.create(parent);
    tree.set_size(cell, sx, sy, xoff, yoff);
    Some(cell)
}
unsafe fn layout_construct_v1(
    tree: &mut LayoutTree,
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
                tree.set_kind(cell, LayoutCellKind::LAYOUT_LEFTRIGHT);
            }
            91 => {
                tree.set_kind(cell, LayoutCellKind::LAYOUT_TOPBOTTOM);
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
            tree.append(cell, child);
            if **layout as i32 != ',' as i32 {
                break;
            }
        }
        match tree.kind(cell) {
            LayoutCellKind::LAYOUT_LEFTRIGHT => {
                if **layout as i32 != '}' as i32 {
                    break '_fail;
                }
            }
            LayoutCellKind::LAYOUT_TOPBOTTOM => {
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
    tree.remove_subtree(cell, false, &mut detached_panes);
    None
}
unsafe fn layout_parse_json(root: &Node, context: &mut LayoutParseContext<'_>) -> LayoutParseResult<()> {
    let Some(object) = root.object() else {
        return Err(BString::from("invalid layout json"));
    };
    context.version = json_number(object, b"V")?;
    let layout = json_object(object, b"L")?;
    let layout_root = layout_parse_json_layout(layout, None, context)?;
    context.root = Some(layout_root);
    Ok(())
}
unsafe fn layout_parse_json_layout(
    node: &Node,
    parent: Option<LayoutNodeKey>,
    context: &mut LayoutParseContext<'_>,
) -> LayoutParseResult<LayoutNodeKey> {
    let cell = context
        .tree
        .create(parent);
    let result = (|| {
        let cell_type = json_string(node, b"t")?;
        let kind = match cell_type.as_slice() {
            b"p" => LayoutCellKind::LAYOUT_WINDOWPANE,
            b"v" => LayoutCellKind::LAYOUT_TOPBOTTOM,
            b"h" => LayoutCellKind::LAYOUT_LEFTRIGHT,
            _ => {
                return Err(build_parse_error(|error| {
                    error.bytes(b"unknown cell type \"");
                    error.bytes(&cell_type);
                    error.bytes(b"\"");
                }));
            }
        };
        context
            .tree
            .set_kind(cell, kind);

        let width = json_number(node, b"w")?;
        if width < PANE_MINIMUM as i64 || width > PANE_MAXIMUM as i64 {
            return Err(build_parse_error(|error| write!(error, "invalid width {width}")));
        }
        context
            .tree
            .set_width(cell, width as u32);

        let height = json_number(node, b"h")?;
        if height < PANE_MINIMUM as i64 || height > PANE_MAXIMUM as i64 {
            return Err(build_parse_error(|error| write!(error, "invalid height {height}")));
        }
        context
            .tree
            .set_height(cell, height as u32);

        let x_offset = json_number(node, b"x")?;
        if x_offset < -(WINDOW_MAXIMUM as i64) || x_offset > WINDOW_MAXIMUM as i64 {
            return Err(build_parse_error(|error| write!(error, "invalid x-offset {x_offset}")));
        }
        context
            .tree
            .set_xoff(cell, x_offset as i32);

        let y_offset = json_number(node, b"y")?;
        if y_offset < -(WINDOW_MAXIMUM as i64) || y_offset > WINDOW_MAXIMUM as i64 {
            return Err(build_parse_error(|error| write!(error, "invalid y-offset {y_offset}")));
        }
        context
            .tree
            .set_yoff(cell, y_offset as i32);

        if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
            if node
                .find(b"c")
                .is_some()
            {
                return Err(BString::from("panes cannot have children"));
            }
            let index = json_number(node, b"i")?;
            if index < 0 || index > INT_MAX as i64 {
                return Err(build_parse_error(|error| write!(error, "invalid index {index}")));
            }

            let mut active = -1;
            let mut last = -1;
            if node
                .find(b"a")
                .is_some()
            {
                active = json_boolean(node, b"a")?;
                if active != 0 {
                    context.num_active += 1;
                }
            } else if node
                .find(b"l")
                .is_some()
            {
                let last_index = json_number(node, b"l")?;
                if last_index < 0 || last_index > INT_MAX as i64 {
                    return Err(build_parse_error(|error| write!(error, "invalid last {last_index}")));
                }
                last = last_index as i32;
            }

            let zindex = if node
                .find(b"z")
                .is_some()
            {
                let zindex = json_number(node, b"z")?;
                if zindex < 0 || zindex > (INT_MAX - 1) as i64 {
                    return Err(build_parse_error(|error| {
                        write!(error, "invalid floating zindex {zindex}");
                    }));
                }
                context
                    .tree
                    .set_floating(cell, true);
                zindex as i32
            } else {
                INT_MAX
            };
            layout_parse_add_cctx(context, cell, active, last, index as i32, zindex);
            return Ok(());
        }

        let members = json_array(node, b"c")?;
        if members.len() < 2 {
            return Err(BString::from("nodes must have more than one child"));
        }
        for member in members {
            let child = layout_parse_json_layout(member, Some(cell), context)?;
            context
                .tree
                .append(cell, child);
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut detached_panes = Vec::new();
        context
            .tree
            .remove_subtree(cell, false, &mut detached_panes);
        return Err(error);
    }
    Ok(cell)
}

unsafe fn layout_construct(
    mut input: *const c_char,
    context: &mut LayoutParseContext<'_>,
) -> LayoutParseResult<()> {
    let mut csum: u16 = 0;
    let mut n = 0;
    while *(*__ctype_b_loc()).offset(*input as u8 as i32 as isize) as i32
        & CTypeMask::_ISspace.0 as i32 as u16 as i32
        != 0
    {
        input = input.offset(1);
    }
    let input_bytes = CStr::from_ptr(input).to_bytes();
    if *input as i32 != '{' as i32 {
        if sscanf(input, b"%hx,%n\0".as_ptr() as *const ::core::ffi::c_char, &raw mut csum, &raw mut n)
            != 1 as i32
            || n != 5 as i32
        {
            return Err(BString::from("malformed layout header"));
        }
        input = input.offset(n as isize);
        if csum != layout_checksum(&input_bytes[n as usize..]) {
            return Err(BString::from("invalid layout checksum"));
        }
        context.root = layout_construct_v1(context.tree, None, &raw mut input, 0);
        if context
            .root
            .is_none()
        {
            return Err(BString::from("invalid layout"));
        }
        if *input as i32 != '\0' as i32 {
            return Err(BString::from("trailing data"));
        }
        context.version = 1;
    } else {
        let json = json::parse(input_bytes)?;
        layout_parse_json(&json, context)?;
        if context.version != 2 {
            return Err(BString::from("version mismatch"));
        }
        if context.num_active > 1 {
            return Err(BString::from("more than one active pane"));
        }
        if context
            .cells
            .is_empty()
        {
            return Err(BString::from("no panes"));
        }
        layout_parse_ctx_check_indexes(context)?;
    }
    Ok(())
}
unsafe fn layout_parse_apply_ctx(w: *mut Window, candidate: &mut LayoutCandidate) {
    let mut pane_pointer = crate::mux::window::window_pane_zfirst(w);
    while !pane_pointer.is_null() {
        let next_pane = crate::mux::window::window_pane_znext(w, pane_pointer);
        if window_pane_is_floating(pane_pointer) != 0 {
            let key = (*pane_pointer).model_key();
            (*w).z_order
                .retain(|pane| *pane != key);
        }
        pane_pointer = next_pane;
    }
    candidate
        .cells
        .sort_by(layout_parse_zindex_cmp);
    for context in &candidate.cells {
        let pane_pointer = (*w)
            .layout
            .pane(context.cell);
        if window_pane_is_floating(pane_pointer) != 0 {
            (*w).z_order
                .insert(0, (*pane_pointer).model_key());
        }
    }
    if let Some(context) = candidate
        .cells
        .iter()
        .find(|context| context.active == 1)
    {
        let pane_pointer = (*w)
            .layout
            .pane(context.cell);
        window_set_active_pane(w, pane_pointer, 1);
    }
    while !crate::mux::window::window_pane_last_first(w).is_null() {
        let pane_pointer = crate::mux::window::window_pane_last_first(w);
        window_pane_stack_remove(&raw mut (*w).last_panes, pane_pointer);
    }
    candidate
        .cells
        .sort_by(layout_parse_last_cmp);
    for context in &candidate.cells {
        if context.last >= 0 && context.active != 1 {
            let pane_pointer = (*w)
                .layout
                .pane(context.cell);
            window_pane_stack_push(&raw mut (*w).last_panes, pane_pointer);
        }
    }
}
fn layout_parse_ctx_check_indexes(context: &mut LayoutParseContext<'_>) -> LayoutParseResult<()> {
    context
        .cells
        .sort_by(layout_parse_index_cmp);
    if context
        .cells
        .windows(2)
        .any(|pair| pair[0].index == pair[1].index)
    {
        return Err(BString::from("duplicate pane index"));
    }
    context
        .cells
        .sort_by(layout_parse_zindex_cmp);
    let first_floating = context
        .cells
        .partition_point(|context| context.zindex == INT_MAX);
    if context.cells[first_floating..]
        .windows(2)
        .any(|pair| pair[0].zindex == pair[1].zindex)
    {
        return Err(BString::from("duplicate pane z-index"));
    }
    context
        .cells
        .sort_by(layout_parse_last_cmp);
    let visited_count = context
        .cells
        .partition_point(|context| context.last >= 0);
    if context.cells[..visited_count]
        .windows(2)
        .any(|pair| pair[0].last == pair[1].last)
    {
        return Err(BString::from("duplicate last pane index"));
    }
    Ok(())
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
        fn node(
            r#type: LayoutCellKind,
            geometry: (u32, u32, i32, i32),
            children: &[(u32, u32, i32, i32)],
        ) -> Self {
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
        let mut tree = Box::<LayoutTree>::default();
        let mut context = LayoutParseContext::new(&mut tree);
        unsafe {
            if let Err(error) = layout_construct(input.as_ptr(), &mut context) {
                context.discard_candidate();
                return Err(String::from_utf8_lossy(&error).into_owned());
            }
            let mut candidate = context.finish();
            let layout = TestLayout {
                tree,
                root: candidate
                    .root
                    .take()
                    .expect("constructed test layout"),
            };
            let version = candidate.version;
            let pane_count = candidate
                .cells
                .len() as i32;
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
    fn parse_errors_keep_select_layout_messages() {
        for (input, expected) in [
            (br#"{"L":{}}"#.as_slice(), "key \"V\" not found"),
            (br#"{"V":"2","L":{}}"#, "key \"V\" expected a number"),
            (
                br#"{"V":2,"L":{"t":"q","w":1,"h":1,"x":0,"y":0}}"#,
                "unknown cell type \"q\"",
            ),
            (
                br#"{"V":2,"L":{"t":"p","w":0,"h":1,"x":0,"y":0,"i":0}}"#,
                "invalid width 0",
            ),
            (
                br#"{"V":2,"L":{"t":"p","w":1,"h":1,"x":0,"y":0,"c":[],"i":0}}"#,
                "panes cannot have children",
            ),
            (
                br#"{"V":2,"L":{"t":"v","w":1,"h":1,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0}]}}"#,
                "nodes must have more than one child",
            ),
            (
                br#"{"V":2,"L":{"t":"v","w":1,"h":3,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":1,"h":1,"x":0,"y":2,"a":true,"i":1}]}}"#,
                "more than one active pane",
            ),
            (
                br#"{"V":2,"L":{"t":"v","w":1,"h":3,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0},{"t":"p","w":1,"h":1,"x":0,"y":2,"i":0}]}}"#,
                "duplicate pane index",
            ),
        ] {
            let Err(actual) = construct_layout(input) else {
                panic!("invalid layout unexpectedly parsed");
            };
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn removing_a_missing_current_layout_is_a_noop() {
        let mut tree = LayoutTree::default();

        assert!(remove_layout_root(&mut tree, None).is_empty());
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
            LayoutCellKind::LAYOUT_TOPBOTTOM,
            (200, 200, 0, 0),
            &[(200, 100, 0, 0), (200, 99, 0, 101)],
        );
        assert_eq!(appended_v1(&topbottom), b"200x200,0,0[200x100,0,0,200x99,0,101]");

        let leftright = TestLayout::node(
            LayoutCellKind::LAYOUT_LEFTRIGHT,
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
        let layout = TestLayout::node(LayoutCellKind::LAYOUT_TOPBOTTOM, (200, 200, 0, 0), &[]);

        let mut appended = Ok(());
        let _ = try_build_bytes(|writer| appended = layout_append_v2(&layout.tree, layout.root, writer));

        assert!(appended.is_err(), "an empty node has no JSON form");
    }

    #[test]
    fn a_refused_allocation_abandons_the_whole_layout() {
        let layout = TestLayout::node(
            LayoutCellKind::LAYOUT_TOPBOTTOM,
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
