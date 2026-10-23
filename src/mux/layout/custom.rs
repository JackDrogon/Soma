//! Custom layout candidates, window commits and v1/v2 dumps from tmux's `layout-custom.c`.
//!
//! Parsing builds an unbound candidate beside the live tree. Fitting first prunes excess leaves,
//! then repairs historical root sizes and checks tiled partitions: child spans plus one separator
//! between neighbours must fill the parent, and cross-axis dimensions must agree. Floating-only
//! branches do not participate in this size check. Only after validation may the candidate replace
//! the live root; pane geometry, v2 stacking/selection/history and notifications follow in that order.

use std::collections::BTreeMap;
use std::fmt;

use bstr::BString;

use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::kernel::error::{MuxError, Result};
use crate::kernel::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::mux::ModelRegistry;
use crate::mux::layout::LayoutTree;
use crate::mux::mux_state::MuxState;
pub use crate::mux::window::LayoutCellKind;
use crate::platform::json::{self, Node};
use crate::text::c_string_bytes;

use crate::mux::layout::layout_print_tree;
use crate::mux::window::{
    LayoutGeometry, MAX_PANE_SIZE, MIN_PANE_SIZE, PaneFlags, PaneStatus, WINDOW_MAXIMUM, Window,
};

use crate::text::is_c_space;

pub const LAYOUT_V1_MAX_DEPTH: i32 = 1000;

/// A parsed candidate in the window-owned arena, separate from the currently applied root.
///
/// Owns the responsibility to discard its unbound subtree until commit transfers the root to the
/// window. Carries the root and leaf metadata of tmux's `struct layout_parse_ctx`, but no arena borrow.
pub struct CustomLayout {
    version: i64,
    root: Option<LayoutNodeKey>,
    cells: Vec<LayoutParseCellContext>,
}

/// Uncommitted parsing state borrowing a window's arena without binding any live panes.
///
/// Mirrors `struct layout_parse_ctx`: only its candidate root and leaf metadata are owned here;
/// the applied root is untouched. Construction failures must be discarded before releasing the borrow.
struct LayoutParseContext<'a> {
    version: i64,
    num_active: i32,
    tree: &'a mut LayoutTree,
    root: Option<LayoutNodeKey>,
    cells: Vec<LayoutParseCellContext>,
}

/// Borrowed v1 byte cursor, advancing only over the syntax consumed by the fixed tmux parser.
///
/// Ports the `const char **layout` cursor used by `layout_construct_cell()` and `layout_construct_v1()`;
/// geometry scans at most five digits per field, while traversal accepts only unsigned digits.
struct LegacyLayoutParser<'a> {
    input: &'a [u8],
    offset: usize,
}

impl CustomLayout {
    /// Returns the parsed layout format version.
    pub fn version(&self) -> i64 {
        self.version
    }

    /// Borrows candidate metadata for the ordered z-index and history application steps.
    pub fn cells_mut(&mut self) -> &mut Vec<LayoutParseCellContext> {
        &mut self.cells
    }

    /// Fits the candidate to the existing pane count without callbacks or replacing the current root.
    /// Port of the validation phase of `layout_parse()`; requires a constructed root in this arena.
    /// Prunes bottom-right leaves, repairs legacy root dimensions, then checks sizes in that order;
    /// pane-count, missing metadata or size errors leave candidate disposal to the caller.
    /// # Errors
    /// Returns pane-count, missing-context or tiled-size mismatch errors without committing a root.
    /// # Panics
    /// The candidate must have a live root and consistent child links in the supplied arena.
    fn apply_tree(&mut self, tree: &mut LayoutTree, pane_count: u32) -> Result<LayoutNodeKey> {
        // Step 1: prune in bottom-right order until every existing pane has exactly one candidate leaf.
        let with_floating = self.version > 1;
        loop {
            let root = self
                .root
                .expect("constructed layout root");
            let cell_count = tree.count_cells(root, with_floating);
            if pane_count > cell_count {
                return Err(MuxError::LayoutPaneCount {
                    have: pane_count,
                    need: cell_count,
                }
                .into());
            }
            if pane_count == cell_count {
                break;
            }
            let child = tree.bottom_right_leaf(root);
            self.prune_cell(tree, child)?;
        }

        let root = self
            .root
            .expect("constructed layout root");
        // Step 2: repair historical root dimensions before checking the remaining tiled partitions.
        Self::repair_root_size(tree, root);
        // Step 3: reject inconsistent child sizes while candidate ownership still permits cleanup.
        if !Self::check_sizes(tree, root) {
            return Err(MuxError::LayoutSizeMismatch.into());
        }
        Ok(root)
    }

    /// Recomputes a split root from its tiled children, retaining the legacy repair and logging rule.
    /// Root-repair phase of `layout_parse()`; the last tiled child's cross span wins, leaving later
    /// validation to detect disagreement. The sums include a trailing separator, removed at commit;
    /// even a correctly sized root may therefore be logged, as in C. Floating-only roots are unchanged.
    /// # Panics
    /// The root and its children must be live in the candidate's arena.
    fn repair_root_size(tree: &mut LayoutTree, root: LayoutNodeKey) {
        let kind = tree.kind(root);
        if kind != LayoutCellKind::LAYOUT_LEFTRIGHT && kind != LayoutCellKind::LAYOUT_TOPBOTTOM {
            return;
        }
        let (mut width, mut height) = (0, 0);
        for &child in tree.children(root) {
            if !tree.is_tiled(child) && !tree.has_tiled_child(child) {
                continue;
            }
            let geometry = tree.geometry(child);
            if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                height = geometry
                    .sy
                    .wrapping_add(1);
                width = add_parsed_cell_span(width, geometry.sx);
            } else {
                width = geometry
                    .sx
                    .wrapping_add(1);
                height = add_parsed_cell_span(height, geometry.sy);
            }
        }
        let geometry = tree.geometry(root);
        if width != 0 && height != 0 && (geometry.sx != width || geometry.sy != height) {
            layout_print_tree(None, tree, root, b"layout_parse", 0);
            tree.set_dimensions(root, width - 1, height - 1);
        }
    }

    /// Removes this candidate's subtree from its arena, then clears its metadata without touching panes.
    /// Port of the candidate cleanup in `layout_parse_free_ctx()`; also accepts an already transferred root.
    pub fn discard(&mut self, tree: &mut LayoutTree) {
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

    /// Prunes one candidate leaf and promotes a lone sibling without touching the applied layout.
    /// Port of the pruning loop in `layout_parse()`; requires a candidate cell in the supplied arena.
    /// For v2, missing leaf metadata fails before tree mutation; otherwise removes metadata, expands
    /// the neighbour, removes the leaf and promotes its lone sibling in that order.
    fn prune_cell(&mut self, tree: &mut LayoutTree, cell: LayoutNodeKey) -> Result<()> {
        if self.version > 1 {
            let Some(index) = self
                .cells
                .iter()
                .position(|context| context.cell == cell)
            else {
                return Err(MuxError::LayoutParseContextMissing.into());
            };
            self.cells
                .swap_remove(index);
        }
        let Some(parent) = tree.parent(cell) else {
            if self.root == Some(cell) {
                self.root = None;
            }
            tree.remove(cell);
            return Ok(());
        };
        if let Some(neighbour) = tree.neighbour(cell) {
            let kind = tree.kind(parent);
            let geometry = tree.geometry(cell);
            let change = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                geometry.sx as i32 + 1
            } else {
                geometry.sy as i32 + 1
            };
            tree.resize_adjust(neighbour, kind, change, self.root, PaneStatus::Off, MIN_PANE_SIZE);
        }
        tree.detach(cell);
        tree.remove(cell);

        let Some(only_child) = tree.first_child(parent) else {
            return Ok(());
        };
        if tree
            .next(only_child)
            .is_some()
        {
            return Ok(());
        }
        let grandparent = tree.parent(parent);
        tree.detach(only_child);
        tree.set_parent(only_child, grandparent);
        match grandparent {
            Some(_) => tree.replace(parent, only_child),
            None => self.root = Some(only_child),
        }
        tree.remove(parent);
        Ok(())
    }

    /// Constructs an unbound candidate in the supplied arena, discarding only that candidate on error.
    /// Port of the construction phase of `layout_parse()`; parsing never commits a window or calls back.
    pub fn parse(tree: &mut LayoutTree, input: &[u8]) -> Result<Self> {
        let mut context = LayoutParseContext::new(tree);
        if let Err(error) = context.construct(input) {
            context.discard_candidate();
            return Err(error);
        }
        Ok(context.finish())
    }

    /// Serializes a live tree with its pane snapshot, rejecting incomplete cells instead of partial output.
    /// Port of `layout_dump()`; temporary v1 compatibility nodes are cleaned before errors propagate.
    fn dump(
        tree: &mut LayoutTree,
        root: LayoutNodeKey,
        old_format: bool,
        panes: &BTreeMap<PaneKey, LayoutPaneDump>,
    ) -> std::result::Result<Vec<u8>, UnserializableCell> {
        // Serialize only complete cells; neither this phase nor compatibility cleanup re-enters the registry.
        let mut appended: AppendResult = Ok(());
        let body = build_bytes(|writer| appended = Self::append_layout(tree, root, writer, old_format, panes));
        appended?;

        // Step 2: the envelope and the checksum both saw the body through `%s`, so
        // they stop at its first NUL byte.
        let body = c_string_bytes(&body);

        Ok(layout_wrap_body(body, old_format))
    }
    /// Appends one cell in the JSON (v2) format.
    /// Port of `layout_append_v2()`; writes children in tree order and preserves raw pane IDs.
    /// Missing pane metadata, an unknown kind or an empty node returns an error after possible partial writes.
    fn append_v2(
        tree: &LayoutTree,
        cell: LayoutNodeKey,
        writer: &mut ByteWriter,
        panes: &BTreeMap<PaneKey, LayoutPaneDump>,
    ) -> AppendResult {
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
            let key = tree
                .pane_key(cell)
                .ok_or(UnserializableCell)?;
            let pane = panes
                .get(&key)
                .ok_or(UnserializableCell)?;
            if pane.active {
                writer.bytes(b",\"a\":true");
            } else if let Some(last) = pane.last {
                write!(writer, ",\"l\":{last}");
            }
            write!(writer, ",\"i\":{}", pane.index);
            if tree.is_floating(cell) {
                let zindex = pane
                    .zindex
                    .ok_or(UnserializableCell)?;
                write!(writer, ",\"z\":{zindex}");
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
                Self::append_v2(tree, child, writer, panes)?;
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
    /// Port of `layout_append_v1()`; accepts a compatibility tree and writes children in tree order.
    /// Recursion propagates append errors; pane IDs are omitted when absent from the snapshot.
    fn append_v1(
        tree: &LayoutTree,
        cell: LayoutNodeKey,
        writer: &mut ByteWriter,
        panes: &BTreeMap<PaneKey, LayoutPaneDump>,
    ) -> AppendResult {
        let geometry = tree.geometry(cell);
        write!(writer, "{}x{},{},{}", geometry.sx, geometry.sy, geometry.xoff, geometry.yoff);
        if let Some(pane) = tree
            .pane_key(cell)
            .and_then(|key| panes.get(&key))
        {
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
            Self::append_v1(tree, child, writer, panes)?;
            if index + 1 != children.len() {
                writer.bytes(b",");
            }
        }
        writer.bytes(&brackets[1..]);
        Ok(())
    }
    /// Copies just the tiled subtree into the same arena, retaining pane keys only for serialization.
    /// Port of `layout_custom_copy_layout()`; omits floating leaves and collapses single-child copies.
    /// Returns `None` when no tiled leaf survives and removes empty temporary nodes before returning.
    fn copy_tiled_layout(tree: &mut LayoutTree, cell: LayoutNodeKey) -> Option<LayoutNodeKey> {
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
                    if let Some(child_copy) = Self::copy_tiled_layout(tree, child) {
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
            _ => {}
        }
        Some(copy)
    }
    /// Creates the v1 tiled copy and resets a tiled root's offsets to zero, or returns `None` if absent.
    /// Port of `layout_custom_create_compat()`; the caller owns removal of the temporary subtree.
    fn compatible_layout(tree: &mut LayoutTree, root: LayoutNodeKey) -> Option<LayoutNodeKey> {
        let compatible = Self::copy_tiled_layout(tree, root);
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
    /// Clears temporary compatibility leaf bindings without changing any live pane's layout cell.
    /// Port of `layout_custom_unlink_panes()`; visits children in tree order before subtree removal.
    fn unlink_layout_panes(tree: &mut LayoutTree, cell: LayoutNodeKey) {
        match tree.kind(cell) {
            LayoutCellKind::LAYOUT_WINDOWPANE => {
                tree.set_pane(cell, None);
            }
            LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
                let children = tree
                    .children(cell)
                    .to_vec();
                for child in children {
                    Self::unlink_layout_panes(tree, child);
                }
            }
            _ => {}
        };
    }
    /// Unlinks pane bindings before freeing the temporary compatibility subtree in its owning arena.
    /// Port of `layout_custom_free_compat()`; live pane bindings and applied roots remain unchanged.
    fn remove_compatible_layout(tree: &mut LayoutTree, root: LayoutNodeKey) {
        Self::unlink_layout_panes(tree, root);
        let mut detached_panes = Vec::new();
        tree.remove_subtree(root, false, &mut detached_panes);
    }
    /// Dispatches serialization by version, removing the v1 compatibility tree even on append failure.
    /// Port of `layout_append()`; floating-only v1 trees and incomplete cells return an error.
    fn append_layout(
        tree: &mut LayoutTree,
        root: LayoutNodeKey,
        writer: &mut ByteWriter,
        old_format: bool,
        panes: &BTreeMap<PaneKey, LayoutPaneDump>,
    ) -> AppendResult {
        if !old_format {
            return Self::append_v2(tree, root, writer, panes);
        }
        if !tree.is_tiled(root) && !tree.has_tiled_child(root) {
            return Err(UnserializableCell);
        }
        let Some(compatible) = Self::compatible_layout(tree, root) else {
            return Err(UnserializableCell);
        };
        let result = Self::append_v1(tree, compatible, writer, panes);
        Self::remove_compatible_layout(tree, compatible);
        result
    }
    /// Checks tiled child dimensions and separator spans recursively without inspecting floating-only branches.
    /// Port of `layout_check()`; accepts a candidate in this arena and returns false on any tiled mismatch.
    /// Child split spans sum to the parent after removing the final separator; every cross span must
    /// equal the parent's. A zero sum retains the C acceptance rule, including unsigned parsed-size wrap.
    /// # Panics
    /// The cell and its descendants must be live and acyclic in the supplied arena.
    fn check_sizes(tree: &LayoutTree, cell: LayoutNodeKey) -> bool {
        // Step 1: choose the split/cross axes; leaves and unknown kinds have no partition to check.
        let horizontal = match tree.kind(cell) {
            LayoutCellKind::LAYOUT_LEFTRIGHT => true,
            LayoutCellKind::LAYOUT_TOPBOTTOM => false,
            _ => return true,
        };
        let geometry = tree.geometry(cell);
        let (parent_span, parent_cross) = if horizontal {
            (geometry.sx, geometry.sy)
        } else {
            (geometry.sy, geometry.sx)
        };
        // Step 2: validate each tiled subtree before adding its span and separator in stored order.
        let mut span = 0;
        for &child in tree.children(cell) {
            if !tree.is_tiled(child) && !tree.has_tiled_child(child) {
                continue;
            }
            let child_geometry = tree.geometry(child);
            let (child_span, child_cross) = if horizontal {
                (child_geometry.sx, child_geometry.sy)
            } else {
                (child_geometry.sy, child_geometry.sx)
            };
            if child_cross != parent_cross || !Self::check_sizes(tree, child) {
                return false;
            }
            span = add_parsed_cell_span(span, child_span);
        }
        // Step 3: exclude the trailing separator; a floating-only partition has no tiled size constraint.
        span == 0 || span - 1 == parent_span
    }
}
/// Candidate leaf identity and v2 selection/ordering metadata, mirroring `struct layout_parse_cell_ctx`.
/// The cell belongs to the candidate arena; indexes are validated before live panes are assigned.
#[derive(Copy, Clone)]
pub struct LayoutParseCellContext {
    cell: LayoutNodeKey,
    active: Option<bool>,
    last: Option<usize>,
    index: i32,
    /// `i32::MAX` means no floating z-index; valid floating indexes are strictly smaller.
    zindex: i32,
}

/// Accumulates a parsed cell and its separator with C unsigned arithmetic.
/// `select-layout` parses cell sizes with `%u`, so both additions can wrap before size validation.
fn add_parsed_cell_span(total: u32, cell: u32) -> u32 {
    total.wrapping_add(cell.wrapping_add(1))
}
/// Orders candidate leaves by pane index for validation and assignment; port of `layout_parse_index_cmp()`.
fn by_pane_index(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    a.index
        .cmp(&b.index)
}
/// Sorts descending z-index with nonfloating sentinels first; port of `layout_parse_zindex_cmp()`.
fn by_frontmost_z_index(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.zindex
        .cmp(&a.zindex)
}
/// Sorts descending history index with unvisited leaves last; port of `layout_parse_last_cmp()`.
fn by_recent_pane(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.last
        .cmp(&a.last)
}
/// A cell that has no serialized form, so the whole dump is abandoned.
///
/// This is the old `-1` return of the append functions; `layout_dump` turns it
/// into `None` for v2 or the empty checksum envelope for v1.
#[derive(Debug)]
struct UnserializableCell;

impl fmt::Display for UnserializableCell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("layout cell has no serialized form")
    }
}

impl std::error::Error for UnserializableCell {}

/// Owned pane metadata snapshot used while serializing a window's tree without registry re-entry.
/// Mirrors the pane attributes read by `layout_append_v2()`; keys must refer to this window's panes.
struct LayoutPaneDump {
    id: PaneId,
    active: bool,
    last: Option<usize>,
    index: u32,
    zindex: Option<u32>,
}

/// Snapshots live panes' public IDs, selection/history and indexes before the arena mutation borrow.
/// Ports the pane lookups of `layout_append_v2()`; requires a window whose ordered pane keys are live.
fn layout_dump_panes(
    registry: &ModelRegistry,
    window: &Window,
    base_index: u32,
    saved: bool,
) -> BTreeMap<PaneKey, LayoutPaneDump> {
    let mut panes = BTreeMap::new();
    let mut zindexes = BTreeMap::new();
    let mut floating_index = 0;
    // A zoomed float is moved behind the other floats in the live z-order, but
    // its saved cell must still be dumped at the front of the unzoomed layout.
    let zoomed_float = window
        .active_key()
        .filter(|&key| {
            let pane = registry
                .pane(key)
                .expect("active pane must be live");
            saved
                && pane
                    .flags()
                    .contains(PaneFlags::ZOOMED)
                && pane
                    .saved_layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout()
                            .is_floating(cell)
                    })
        });
    if let Some(key) = zoomed_float {
        zindexes.insert(key, 0);
        floating_index = 1;
    }
    for &key in window.z_order() {
        let pane = registry
            .pane(key)
            .expect("ordered pane must be live");
        let cell = if saved {
            pane.saved_layout_cell()
        } else {
            pane.layout_cell()
        };
        if let Some(cell) = cell
            && window
                .layout()
                .is_floating(cell)
        {
            if zoomed_float != Some(key) {
                zindexes.insert(key, floating_index);
            }
            floating_index += 1;
        }
    }
    for (index, &key) in window
        .panes()
        .iter()
        .enumerate()
    {
        let pane = registry
            .pane(key)
            .expect("indexed pane must be live");
        panes.insert(
            key,
            LayoutPaneDump {
                id: pane.id(),
                active: window.active_key() == Some(key),
                last: window
                    .last_panes()
                    .iter()
                    .position(|&last| last == key),
                index: base_index + index as u32,
                zindex: zindexes
                    .get(&key)
                    .copied(),
            },
        );
    }
    panes
}

/// Serialization status: an incomplete cell abandons the entire dump rather than returning partial bytes.
type AppendResult = std::result::Result<(), UnserializableCell>;

/// Port of `layout_checksum()`, summing the supplied C-string body with signed-char wrapping arithmetic.
/// The caller truncates at NUL; no arena or pane state is touched.
fn layout_checksum(layout: &[u8]) -> u16 {
    let mut checksum = 0u16;
    for &byte in layout {
        checksum = (checksum >> 1) + ((checksum & 1) << 15);
        // C summed through a signed `char`, so a byte above 0x7f subtracts.
        // Layouts handed to `layout_parse` are arbitrary user input, not ASCII.
        checksum = (checksum as i32 + byte as i8 as i32) as u16;
    }
    checksum
}

/// Wraps a serialized cell tree in its version envelope: the v1 checksum prefix
/// or the v2 JSON object.
/// Ports the output construction of `layout_dump()`; the body must already be truncated at NUL.
fn layout_wrap_body(body: &[u8], old_format: bool) -> Vec<u8> {
    build_bytes(|out| {
        if old_format {
            write!(out, "{:04x},", layout_checksum(body));
            out.bytes(body);
        } else {
            out.bytes(b"{\"V\":2,\"L\":");
            out.bytes(body);
            out.bytes(b"}");
        }
    })
}

/// Dumps owned layout bytes, using `0000,` for a missing or unserializable v1 root and `None` for v2.
/// Port of `layout_dump()`; snapshots live pane metadata before serializing under a short mutable borrow.
/// A missing window returns `None`; v1 compatibility nodes are removed before that borrow ends.
pub fn layout_dump(
    mux: &MuxState,
    base_index: u32,
    window: WindowKey,
    unzoomed: bool,
    old_format: bool,
) -> Option<BString> {
    let (root, panes) = {
        let registry = mux.borrow_registry();
        let window = registry.window(window)?;
        let root = if unzoomed {
            window
                .saved_layout_root()
                .or(window.layout_root())
        } else {
            window.layout_root()
        };
        let saved = unzoomed
            && window
                .saved_layout_root()
                .is_some();
        (root, layout_dump_panes(&registry, window, base_index, saved))
    };

    // The v1 compatibility nodes are built and removed within this borrow, without registry re-entry.
    let dumped = root.and_then(|root| {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        match CustomLayout::dump(window.layout_mut(), root, old_format, &panes) {
            Ok(out) => Some(BString::from(out)),
            Err(_) => None,
        }
    });
    match dumped {
        Some(out) => Some(out),
        None if old_format => Some(BString::from("0000,")),
        None => None,
    }
}

/// Fits an unbound candidate to the live pane count and captures any tiled root extent for window resize.
/// Validation phase of `layout_parse()`; only the candidate tree may change, and no callbacks run here.
/// # Errors
/// Rejects a window without applicable panes, too few leaves, missing metadata or inconsistent sizes.
/// # Panics
/// The window and constructed candidate must be live in the same window-owned arena.
pub fn validate_candidate(
    mux: &MuxState,
    window_key: WindowKey,
    candidate: &mut CustomLayout,
) -> Result<(LayoutNodeKey, Option<LayoutGeometry>)> {
    let with_floating = candidate.version > 1;
    let (pane_count, window_id) = {
        let registry = mux.borrow_registry();
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        (window.count_panes(&registry, with_floating) as u32, window.id())
    };
    if pane_count == 0 {
        return Err(MuxError::WindowNoPanes {
            id: window_id.get(),
        }
        .into());
    }
    let mut registry = mux
        .registry()
        .borrow_mut();
    let window = registry
        .window_mut(window_key)
        .expect("layout window must be live");
    let tree = window.layout_mut();
    let root = candidate.apply_tree(tree, pane_count)?;
    let geometry = if tree.is_tiled(root) || tree.has_tiled_child(root) {
        Some(tree.geometry(root))
    } else {
        None
    };
    Ok((root, geometry))
}

/// Commits the root/leaf bindings from `layout_parse()` without callbacks or additional borrows.
/// Candidate ownership transfers only after old cells are detached; v1 floating cells survive old-root removal.
/// # Panics
/// The validated window, pane keys and candidate nodes must belong to this registry's layout tree.
pub fn commit_candidate_root(
    registry: &mut ModelRegistry,
    window_key: WindowKey,
    candidate: &mut CustomLayout,
    root: LayoutNodeKey,
    pane_keys: &[PaneKey],
) {
    if candidate.version == 1 {
        for &pane_key in pane_keys {
            let cell = registry
                .pane(pane_key)
                .expect("layout pane must be live")
                .layout_cell();
            let Some(cell) = cell else { continue };
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            let tree = window.layout_mut();
            if tree.is_floating(cell) {
                tree.detach(cell);
            }
        }
    }
    let window = registry
        .window_mut(window_key)
        .expect("layout window must be live");
    let old_root = window.layout_root();
    let detached_panes = window
        .layout_mut()
        .remove_root(old_root);
    window.set_layout_root(None);
    for &pane_key in pane_keys {
        if detached_panes.contains(&pane_key) {
            registry
                .pane_mut(pane_key)
                .expect("layout pane must be live")
                .set_layout_cell(None);
        }
    }
    candidate.root = None;
    registry
        .window_mut(window_key)
        .expect("layout window must be live")
        .set_layout_root(Some(root));
    if candidate
        .cells
        .is_empty()
    {
        assign_fallback_panes(registry, window_key, root);
    } else {
        candidate
            .cells
            .sort_by(by_pane_index);
        for (cell_context, &pane_key) in candidate
            .cells
            .iter()
            .zip(pane_keys)
        {
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            window
                .layout_mut()
                .make_leaf(cell_context.cell, pane_key);
            registry
                .pane_mut(pane_key)
                .expect("layout pane must be live")
                .set_layout_cell(Some(cell_context.cell));
        }
    }
    registry
        .window_mut(window_key)
        .expect("layout window must be live")
        .fix_layout_offsets();
}
/// Assigns v1 tiled leaves from the remaining live pane iterator, skipping panes already bound to floating cells.
/// Port of `layout_assign_fallback_tiled()`; requires the window's temporarily extracted tree and binds both sides.
fn layout_assign_fallback_tiled(
    registry: &mut ModelRegistry,
    tree: &mut LayoutTree,
    panes: &mut impl Iterator<Item = PaneKey>,
    cell: LayoutNodeKey,
) {
    match tree.kind(cell) {
        LayoutCellKind::LAYOUT_WINDOWPANE => {
            let Some(pane_key) = panes.find(|&key| {
                registry
                    .pane(key)
                    .expect("layout pane must be live")
                    .layout_cell()
                    .is_none()
            }) else {
                return;
            };
            let pane = registry
                .pane_mut(pane_key)
                .expect("layout pane must be live");
            tree.make_leaf(cell, pane_key);
            pane.set_layout_cell(Some(cell));
        }
        LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
            let children = tree
                .children(cell)
                .to_vec();
            for child in children {
                layout_assign_fallback_tiled(registry, tree, panes, child);
            }
        }
        _ => {}
    };
}
/// Assigns v1 leaves in pane order before reattaching floating cells, restoring the tree before returning.
/// Port of `layout_assign_fallback()`; requires a live window after root commit and updates its root if wrapped.
fn assign_fallback_panes(registry: &mut ModelRegistry, window_key: WindowKey, mut root: LayoutNodeKey) {
    let (mut tree, pane_keys) = {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        (
            std::mem::take(window.layout_mut()),
            window
                .pane_keys()
                .collect::<Vec<_>>(),
        )
    };
    let mut unassigned = pane_keys
        .iter()
        .copied();
    layout_assign_fallback_tiled(registry, &mut tree, &mut unassigned, root);
    if pane_keys.len() > 1 && tree.kind(root) == LayoutCellKind::LAYOUT_WINDOWPANE {
        let parent = tree.create(None);
        tree.make_node(parent, LayoutCellKind::LAYOUT_TOPBOTTOM);
        tree.set_geometry(parent, tree.geometry(root));
        tree.prepend(parent, root);
        root = parent;
    }
    for pane_key in pane_keys {
        let pane = registry
            .pane(pane_key)
            .expect("layout pane must be live");
        if let Some(cell) = pane.layout_cell()
            && tree.is_floating(cell)
        {
            tree.append(root, cell);
        }
    }
    let window = registry
        .window_mut(window_key)
        .expect("layout window must be live");
    *window.layout_mut() = tree;
    window.set_layout_root(Some(root));
}
/// Returns the marked active pane from assigned v2 leaves, preserving the preceding z-sort's tie order.
/// Selection lookup of `layout_parse_apply_ctx()`; the caller selects it after this model borrow ends.
/// # Panics
/// The marked candidate leaf must be assigned to a live pane in the window.
pub fn candidate_active_pane(
    mux: &MuxState,
    window_key: WindowKey,
    candidate: &CustomLayout,
) -> Option<PaneKey> {
    let context = candidate
        .cells
        .iter()
        .find(|context| context.active == Some(true))?;
    let registry = mux.borrow_registry();
    let window = registry
        .window(window_key)
        .expect("layout window must be live");
    let pane = window
        .layout()
        .pane_key(context.cell)
        .expect("assigned layout leaf must have a pane");
    Some(pane)
}

/// Removes live floats from stacking order and reinserts candidate floats from back to front.
/// Z-index phase of `layout_parse_apply_ctx()`; stable descending sorting plus head insertion keeps
/// lower indexes frontmost and preserves the existing tie rule. Model borrow boundaries are unchanged.
/// # Panics
/// The window, z-order panes and assigned candidate cells must all be live in this arena.
pub fn apply_candidate_z_order(mux: &MuxState, window_key: WindowKey, cells: &mut [LayoutParseCellContext]) {
    let floating_panes = {
        let registry = mux.borrow_registry();
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        window
            .z_order_keys()
            .filter(|&key| {
                let pane = registry
                    .pane(key)
                    .expect("z-order pane must be live");
                pane.is_floating(window.layout())
            })
            .collect::<Vec<_>>()
    };
    {
        let mut registry = mux
            .registry()
            .borrow_mut();
        registry
            .window_mut(window_key)
            .expect("layout window must be live")
            .remove_from_z_order(&floating_panes);
    }
    cells.sort_by(by_frontmost_z_index);
    for context in cells {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        if window
            .layout()
            .is_floating(context.cell)
        {
            let pane_key = window
                .layout()
                .pane_key(context.cell)
                .expect("assigned layout leaf must have a pane");
            window.push_z_first(pane_key);
        }
    }
}

/// Clears old visited flags and reconstructs last-pane history, excluding the candidate's active leaf.
/// History phase of `layout_parse_apply_ctx()`; stable descending sort plus head insertion restores
/// ascending history indexes, committing each history entry before marking its pane visited.
/// # Panics
/// Old history panes and assigned candidate leaves must remain live in the window.
pub fn apply_candidate_history(mux: &MuxState, window_key: WindowKey, cells: &mut [LayoutParseCellContext]) {
    let old_history = {
        let mut registry = mux
            .registry()
            .borrow_mut();
        std::mem::take(
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .last_panes_mut(),
        )
    };
    {
        let mut registry = mux
            .registry()
            .borrow_mut();
        for key in old_history {
            registry
                .pane_mut(key)
                .expect("history pane must be live")
                .remove_flags(PaneFlags::VISITED);
        }
    }
    cells.sort_by(by_recent_pane);
    for context in cells {
        if context
            .last
            .is_none()
            || context.active == Some(true)
        {
            continue;
        }
        let pane_key = {
            let mut registry = mux
                .registry()
                .borrow_mut();
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            let pane_key = window
                .layout()
                .pane_key(context.cell)
                .expect("assigned layout leaf must have a pane");
            window
                .last_panes_mut()
                .insert(0, pane_key);
            pane_key
        };
        {
            let mut registry = mux
                .registry()
                .borrow_mut();
            registry
                .pane_mut(pane_key)
                .expect("history pane must be live")
                .insert_flags(PaneFlags::VISITED);
        }
    }
}

impl<'a> LayoutParseContext<'a> {
    /// Starts a candidate in the supplied arena; no root or live pane binding is changed.
    /// Port of `layout_parse_init_ctx()`.
    fn new(tree: &'a mut LayoutTree) -> Self {
        Self {
            version: -1,
            num_active: 0,
            tree,
            root: None,
            cells: Vec::with_capacity(64),
        }
    }

    /// Removes the candidate root, if constructed, then clears its leaf metadata.
    /// Port of `layout_parse_free_ctx()`; unrelated arena roots and panes remain untouched.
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

    /// Transfers a successfully constructed candidate to the commit layer and ends the arena borrow.
    fn finish(self) -> CustomLayout {
        CustomLayout {
            version: self.version,
            root: self.root,
            cells: self.cells,
        }
    }

    /// Sniffs and constructs a NUL-terminated v1 or v2 layout without committing it.
    ///
    /// Port of `layout_construct()`. Checks header/checksum before v1 syntax, and v2 cells before
    /// version, active-count and duplicate indexes. On failure the caller must discard the candidate.
    fn construct(&mut self, input: &[u8]) -> Result<()> {
        let input = c_string_bytes(input);
        let start = input
            .iter()
            .position(|&byte| !is_c_space(byte))
            .unwrap_or(input.len());
        let input = &input[start..];
        if input.first() != Some(&b'{') {
            let checksum = parse_checksum_header(input).ok_or(MuxError::LayoutHeaderMalformed)?;
            let input = &input[5..];
            if checksum != layout_checksum(input) {
                return Err(MuxError::LayoutChecksumInvalid.into());
            }
            let mut parser = LegacyLayoutParser {
                input,
                offset: 0,
            };
            self.root = parser.construct(self.tree, None, 0);
            if self
                .root
                .is_none()
            {
                return Err(MuxError::LayoutInvalid.into());
            }
            if parser.offset != input.len() {
                return Err(MuxError::LayoutTrailingData.into());
            }
            self.version = 1;
        } else {
            let json = json::parse(input)?;
            self.construct_json(&json)?;
            if self.version != 2 {
                return Err(MuxError::LayoutVersionMismatch.into());
            }
            if self.num_active > 1 {
                return Err(MuxError::LayoutMultipleActivePanes.into());
            }
            if self
                .cells
                .is_empty()
            {
                return Err(MuxError::LayoutNoPanes.into());
            }
            self.check_indexes()?;
        }
        Ok(())
    }

    /// Reads the v2 envelope in version-then-root order, installing the root only on success.
    /// Port of `layout_parse_json()`; missing/wrongly typed fields retain JSON diagnostics.
    fn construct_json(&mut self, root: &Node) -> Result<()> {
        let Some(object) = root.object() else {
            return Err(MuxError::LayoutJsonInvalid.into());
        };
        self.version = object.find_number(b"V")?;
        let layout = object.find_object(b"L")?;
        let layout_root = self.construct_json_cell(layout, None)?;
        self.root = Some(layout_root);
        Ok(())
    }

    /// Builds an unbound v2 subtree, validating geometry before leaf metadata or child traversal.
    ///
    /// Port of `layout_parse_json_layout()`. Every cell-level failure removes that subtree before
    /// propagating the first error; the outer parse cleanup clears any accumulated leaf metadata.
    fn construct_json_cell(&mut self, node: &Node, parent: Option<LayoutNodeKey>) -> Result<LayoutNodeKey> {
        let cell = self
            .tree
            .create(parent);
        // Keep fallible stages inside the closure so `?` cannot bypass subtree cleanup.
        let result = (|| {
            let kind = self.construct_json_geometry(node, cell)?;
            match kind {
                LayoutCellKind::LAYOUT_WINDOWPANE => self.construct_json_leaf(node, cell),
                _ => {
                    let members = node.find_array(b"c")?;
                    if members.len() < 2 {
                        return Err(MuxError::LayoutNodeChildren.into());
                    }
                    for member in members {
                        let child = self.construct_json_cell(member, Some(cell))?;
                        self.tree
                            .append(cell, child);
                    }
                    Ok(())
                }
            }
        })();
        if let Err(error) = result {
            let mut detached_panes = Vec::new();
            self.tree
                .remove_subtree(cell, false, &mut detached_panes);
            return Err(error);
        }
        Ok(cell)
    }

    /// Commits cell type and geometry one field at a time in `t/w/h/x/y` diagnostic order.
    /// Part of `layout_parse_json_layout()`; range/type errors leave cleanup to the caller.
    fn construct_json_geometry(&mut self, node: &Node, cell: LayoutNodeKey) -> Result<LayoutCellKind> {
        let cell_type = node.find_string(b"t")?;
        let kind = match cell_type {
            b"p" => LayoutCellKind::LAYOUT_WINDOWPANE,
            b"v" => LayoutCellKind::LAYOUT_TOPBOTTOM,
            b"h" => LayoutCellKind::LAYOUT_LEFTRIGHT,
            _ => {
                return Err(MuxError::LayoutCellTypeUnknown {
                    cell_type: BString::from(cell_type),
                }
                .into());
            }
        };
        self.tree
            .set_kind(cell, kind);

        let width = node.find_number(b"w")?;
        if width < i64::from(MIN_PANE_SIZE) || width > i64::from(MAX_PANE_SIZE) {
            return Err(MuxError::LayoutCellWidthOutOfRange {
                width,
            }
            .into());
        }
        self.tree
            .set_width(cell, width as u32);

        let height = node.find_number(b"h")?;
        if height < i64::from(MIN_PANE_SIZE) || height > i64::from(MAX_PANE_SIZE) {
            return Err(MuxError::LayoutCellHeightOutOfRange {
                height,
            }
            .into());
        }
        self.tree
            .set_height(cell, height as u32);

        let x_offset = node.find_number(b"x")?;
        if x_offset < -(WINDOW_MAXIMUM as i64) || x_offset > WINDOW_MAXIMUM as i64 {
            return Err(MuxError::LayoutCellXOffsetOutOfRange {
                offset: x_offset,
            }
            .into());
        }
        self.tree
            .set_xoff(cell, x_offset as i32);

        let y_offset = node.find_number(b"y")?;
        if y_offset < -(WINDOW_MAXIMUM as i64) || y_offset > WINDOW_MAXIMUM as i64 {
            return Err(MuxError::LayoutCellYOffsetOutOfRange {
                offset: y_offset,
            }
            .into());
        }
        self.tree
            .set_yoff(cell, y_offset as i32);
        Ok(kind)
    }

    /// Records an unbound leaf's pane index, selection/history and optional floating z-index.
    ///
    /// Part of `layout_parse_json_layout()`: `I` is ignored, `a` suppresses `l` even when false,
    /// and the active count changes before z-index validation. Metadata is appended only on success.
    fn construct_json_leaf(&mut self, node: &Node, cell: LayoutNodeKey) -> Result<()> {
        if node
            .find(b"c")
            .is_some()
        {
            return Err(MuxError::LayoutPaneChildren.into());
        }
        let index = node.find_number(b"i")?;
        if index < 0 || index > i64::from(i32::MAX) {
            return Err(MuxError::LayoutPaneIndexOutOfRange {
                index,
            }
            .into());
        }

        let mut active = None;
        let mut last = None;
        if node
            .find(b"a")
            .is_some()
        {
            active = Some(node.find_boolean(b"a")?);
            if active == Some(true) {
                self.num_active += 1;
            }
        } else if node
            .find(b"l")
            .is_some()
        {
            let last_index = node.find_number(b"l")?;
            if last_index < 0 || last_index > i64::from(i32::MAX) {
                return Err(MuxError::LayoutLastPaneIndexOutOfRange {
                    index: last_index,
                }
                .into());
            }
            last = Some(last_index as usize);
        }

        let zindex = if node
            .find(b"z")
            .is_some()
        {
            let zindex = node.find_number(b"z")?;
            if zindex < 0 || zindex > i64::from(i32::MAX - 1) {
                return Err(MuxError::LayoutFloatingZIndexOutOfRange {
                    index: zindex,
                }
                .into());
            }
            self.tree
                .set_floating(cell, true);
            zindex as i32
        } else {
            i32::MAX
        };
        self.cells
            .push(LayoutParseCellContext {
                cell,
                active,
                last,
                index: index as i32,
                zindex,
            });
        Ok(())
    }

    /// Rejects duplicate pane, floating z-, then history indexes, preserving that error priority.
    /// Port of `layout_parse_ctx_check_indexes()`; leaves metadata sorted by recent-pane order.
    fn check_indexes(&mut self) -> Result<()> {
        self.cells
            .sort_by(by_pane_index);
        if self
            .cells
            .windows(2)
            .any(|pair| pair[0].index == pair[1].index)
        {
            return Err(MuxError::LayoutPaneIndexDuplicate.into());
        }
        self.cells
            .sort_by(by_frontmost_z_index);
        let first_floating = self
            .cells
            .partition_point(|context| context.zindex == i32::MAX);
        if self.cells[first_floating..]
            .windows(2)
            .any(|pair| pair[0].zindex == pair[1].zindex)
        {
            return Err(MuxError::LayoutPaneZIndexDuplicate.into());
        }
        self.cells
            .sort_by(by_recent_pane);
        let visited_count = self
            .cells
            .partition_point(|context| {
                context
                    .last
                    .is_some()
            });
        if self.cells[..visited_count]
            .windows(2)
            .any(|pair| pair[0].last == pair[1].last)
        {
            return Err(MuxError::LayoutLastPaneIndexDuplicate.into());
        }
        Ok(())
    }
}

impl LegacyLayoutParser<'_> {
    fn peek(&self) -> Option<u8> {
        self.input
            .get(self.offset)
            .copied()
    }

    /// Advances over the expected delimiter, or leaves the cursor unchanged on mismatch/end of input.
    fn consume(&mut self, byte: u8) -> Option<()> {
        if self.peek() != Some(byte) {
            return None;
        }
        self.offset += 1;
        Some(())
    }

    /// Consumes at most five decimal digits, matching the geometry scanf field widths.
    fn decimal(&mut self) -> Option<u32> {
        let start = self.offset;
        let mut value = 0;
        while self.offset - start < 5 {
            let Some(byte @ b'0'..=b'9') = self.peek() else { break };
            value = value * 10 + u32::from(byte - b'0');
            self.offset += 1;
        }
        if self.offset == start { None } else { Some(value) }
    }

    /// Parses geometry and skips an optional pane ID, allocating only after geometry succeeds.
    /// Port of `layout_construct_cell()`; `None` may leave the cursor advanced but creates no cell.
    fn cell(&mut self, tree: &mut LayoutTree, parent: Option<LayoutNodeKey>) -> Option<LayoutNodeKey> {
        let width = self.decimal()?;
        self.consume(b'x')?;
        let height = self.decimal()?;
        self.consume(b',')?;
        let x_offset = self.decimal()?;
        self.consume(b',')?;
        let y_offset = self.decimal()?;
        if !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&width)
            || !(MIN_PANE_SIZE..=MAX_PANE_SIZE).contains(&height)
            || x_offset > WINDOW_MAXIMUM
            || y_offset > WINDOW_MAXIMUM
        {
            return None;
        }
        // scanf only reads five y-offset digits; C's subsequent cursor walk skips
        // all of them, including any remaining digits in this final field.
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
        if self.peek() == Some(b',') {
            let saved = self.offset;
            self.offset += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.offset += 1;
            }
            // An x after the digits identifies the next cell, not an optional pane ID.
            if self.peek() == Some(b'x') {
                self.offset = saved;
            }
        }
        let cell = tree.create(parent);
        tree.set_size(cell, width, height, x_offset as i32, y_offset as i32);
        Some(cell)
    }

    /// Builds a v1 subtree in source child order, rejecting malformed delimiters and excessive depth.
    /// Port of `layout_construct_v1()`; every failure removes the partially allocated subtree.
    fn construct(
        &mut self,
        tree: &mut LayoutTree,
        parent: Option<LayoutNodeKey>,
        depth: u32,
    ) -> Option<LayoutNodeKey> {
        if depth > LAYOUT_V1_MAX_DEPTH as u32 {
            return None;
        }
        let cell = self.cell(tree, parent)?;
        let result = (|| {
            let (kind, closing) = match self.peek() {
                Some(b',' | b'}' | b']') | None => return Some(cell),
                Some(b'{') => (LayoutCellKind::LAYOUT_LEFTRIGHT, b'}'),
                Some(b'[') => (LayoutCellKind::LAYOUT_TOPBOTTOM, b']'),
                _ => return None,
            };
            tree.set_kind(cell, kind);
            loop {
                self.offset += 1;
                let child = self.construct(tree, Some(cell), depth + 1)?;
                tree.append(cell, child);
                if self.peek() != Some(b',') {
                    break;
                }
            }
            self.consume(closing)?;
            Some(cell)
        })();
        if result.is_none() {
            let mut detached_panes = Vec::new();
            tree.remove_subtree(cell, false, &mut detached_panes);
        }
        result
    }
}

/// Parses exactly the five bytes consumed by tmux's `%hx,%n` header scan.
/// Port of the header check in `layout_construct()`; signs and `0x` prefixes are accepted,
/// and malformed or incomplete headers return `None` without inspecting the body.
fn parse_checksum_header(input: &[u8]) -> Option<u16> {
    let header = input.get(..5)?;
    if header[4] != b',' {
        return None;
    }
    let mut digits = &header[..4];
    let negative = digits[0] == b'-';
    if matches!(digits[0], b'+' | b'-') {
        digits = &digits[1..];
    }
    if digits.starts_with(b"0x") || digits.starts_with(b"0X") {
        digits = &digits[2..];
    }
    if digits.is_empty() {
        return None;
    }
    let mut checksum = 0u16;
    for &byte in digits {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        checksum = checksum * 16 + u16::from(digit);
    }
    Some(if negative { checksum.wrapping_neg() } else { checksum })
}

#[cfg(test)]
mod tests {
    //! Byte-level checks for the layout serializer in [`crate::mux::layout::custom`].
    //!
    //! The serializer stopped building its string through the C allocator and
    //! `xvasprintf`, so the questions worth asking are whether it still emits the
    //! same bytes, still computes the same checksum, and still refuses to hand out a
    //! half-written layout.
    //!
    //! The v1 fixtures below are layout strings printed in the fixed tmux manual, so
    //! the checksum and the envelope are compared against real upstream output
    //! rather than against a second copy of this implementation.

    use crate::app::core::test_support::test_core;
    use crate::events::{Events, probe};
    use crate::mux::layout::test_support::split_window;
    use crate::mux::window::Windows;

    use super::*;

    /// Supplies the same inherited option read before the production dump snapshots model metadata.
    fn layout_dump(
        core: &crate::app::core::CoreState,
        window: WindowKey,
        unzoomed: bool,
        old_format: bool,
    ) -> Option<BString> {
        let base = core
            .options(crate::config::options::OptionOwner::Window(window))
            .number(b"pane-base-index") as u32;
        super::layout_dump(
            core.mux_borrow()
                .mux(),
            base,
            window,
            unzoomed,
            old_format,
        )
    }

    #[test]
    fn custom_layout_effect_callbacks_can_borrow_committed_models() {
        use std::cell::Cell;
        use std::rc::Rc;

        let core = test_core();
        crate::command::test_support::initialize_options(&core);
        let (window, left, right) = split_window(&core, 81, 24);
        let legacy = layout_wrap_body(b"81x24,0,0{40x24,0,0,40x24,41,0}", true);
        let modern = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1,"a":true}]}}"#;

        for (input, event, active) in [
            (legacy.as_slice(), b"window-layout-changed".as_slice(), left),
            (modern.as_slice(), b"window-pane-changed".as_slice(), right),
        ] {
            let calls = Rc::new(Cell::new(0));
            let observed = Rc::clone(&calls);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                event,
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let state = mux.mux();
                    let registry = state
                        .registry()
                        .try_borrow_mut()
                        .expect("custom layout effects must run without a model borrow");
                    let owner = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(owner.active_key(), Some(active));
                    for pane in [left, right] {
                        let cell = registry
                            .pane(pane)
                            .unwrap()
                            .layout_cell()
                            .unwrap();
                        assert_eq!(
                            owner
                                .layout()
                                .pane_key(cell),
                            Some(pane)
                        );
                    }
                    observed.set(observed.get() + 1);
                }),
            );

            crate::server::custom_layout::apply_custom_layout(core.server_borrow(), window, input).unwrap();

            assert_eq!(calls.get(), 1);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    #[test]
    fn legacy_dump_uses_empty_checksum_for_missing_or_floating_only_roots() {
        let core = test_core();
        let (window, left, right) = split_window(&core, 81, 24);
        core.mux_borrow()
            .with_registry_mut(|registry| {
                for key in [left, right] {
                    let cell = registry
                        .pane(key)
                        .unwrap()
                        .layout_cell()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .layout_mut()
                        .set_floating(cell, true);
                }
            });
        assert_eq!(layout_dump(&core, window, false, true), Some(BString::from("0000,")));
        assert!(layout_dump(&core, window, false, false).is_some());
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_layout_root(None)
            });
        assert_eq!(layout_dump(&core, window, false, true), Some(BString::from("0000,")));
        assert_eq!(layout_dump(&core, window, false, false), None);
    }

    #[test]
    fn zoomed_dumps_keep_saved_floating_z_indexes() {
        let input = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1},{"t":"p","w":20,"h":6,"x":2,"y":3,"i":2,"z":1},{"t":"p","w":30,"h":8,"x":4,"y":5,"i":3,"z":0}]}}"#;
        for over_zoom in [[false, false], [true, true], [true, false]] {
            let core = test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let server = core.server_borrow();
            let focus = crate::config::options::OptionDef::find(b"focus-events").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(focus, None);
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"status").unwrap(), None);
            let (window, left, right) = split_window(&core, 81, 24);
            let first = crate::server::pane_create::add_pane(server, window, Some(right), 0, Default::default());
            let second =
                crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
            crate::server::custom_layout::apply_custom_layout(server, window, input).unwrap();
            mux.with_registry_mut(|registry| {
                for (key, over_zoom) in [first, second]
                    .into_iter()
                    .zip(over_zoom)
                {
                    if over_zoom {
                        registry
                            .pane_mut(key)
                            .unwrap()
                            .insert_flags(PaneFlags::FLOATOVERZOOM);
                    }
                }
            });
            for zoomed in [left, first, second] {
                Windows::new(mux).redraw_active_switch(window, zoomed);
                crate::server::pane_selection::set_active_pane(server, window, zoomed, true);
                let before = layout_dump(&core, window, true, false).unwrap();
                let legacy = layout_dump(&core, window, true, true).unwrap();
                assert!(crate::server::window_zoom::zoom(server, zoomed));
                assert_eq!(
                    layout_dump(&core, window, true, false),
                    Some(before.clone()),
                    "{over_zoom:?}, {zoomed:?}"
                );
                assert_eq!(layout_dump(&core, window, true, true), Some(legacy));
                assert_ne!(layout_dump(&core, window, false, false), Some(before.clone()));
                mux.with_registry(|registry| {
                    assert!(
                        registry
                            .pane(zoomed)
                            .unwrap()
                            .flags()
                            .contains(PaneFlags::ZOOMED)
                    )
                });
                assert!(crate::server::window_zoom::unzoom(server, window, false));
                assert_eq!(layout_dump(&core, window, true, false), Some(before));
            }
        }
    }

    #[test]
    fn legacy_geometry_rejects_out_of_range_and_overlong_fields() {
        for body in [
            "0x24,0,0",
            "80x0,0,0",
            "10001x24,0,0",
            "80x10001,0,0",
            "80x24,10001,0",
            "80x24,0,10001",
            "000080x24,0,0",
            "80x000024,0,0",
            "80x24,000000,0",
            "4294967296x24,0,0",
            "80x24,4294967296,0",
            "80x24,0,999999999999999999999",
            "80x24,0,0{20x24,0,0,39999999999999999999999999999x24,21,0}",
        ] {
            let mut tree = LayoutTree::default();
            let error = CustomLayout::parse(&mut tree, &layout_wrap_body(body.as_bytes(), true))
                .err()
                .unwrap();
            assert_eq!(error.to_string(), "invalid layout", "{body}");
            let mut valid = CustomLayout::parse(&mut tree, &layout_wrap_body(b"80x24,0,0", true)).unwrap();
            valid.discard(&mut tree);
        }
    }

    mod layout_parse_context {
        use std::collections::BTreeMap;

        use crate::kernel::error::Message;
        use crate::kernel::slots::Key;

        use super::super::{
            CustomLayout, LayoutParseContext, LayoutTree, LegacyLayoutParser, parse_checksum_header,
        };
        use super::super::{LAYOUT_V1_MAX_DEPTH, layout_wrap_body};

        /// Given a raw unknown cell type, when parsed, then its diagnostic preserves the input bytes.
        #[test]
        fn raw_cell_type_survives() {
            let mut tree = LayoutTree::default();
            let error = CustomLayout::parse(&mut tree, b"{\"V\":2,\"L\":{\"t\":\"bad-\xff\"}}")
                .err()
                .unwrap();
            assert_eq!(error.message(), b"unknown cell type \"bad-\xff\"");
        }

        /// Geometry fields are bounded, while the legacy checksum keeps its scanf prefix syntax.
        #[test]
        fn legacy_numbers_and_checksum_headers_match_frozen_glibc_scanf() {
            for (input, expected) in [
                ("1x1,0,0", (1, 1, 0, 0)),
                ("10000x10000,10000,10000", (10000, 10000, 10000, 10000)),
                ("00080x00024,00000,00000", (80, 24, 0, 0)),
                ("80x24,0,100000", (80, 24, 0, 10000)),
                ("80x24,0,000001", (80, 24, 0, 0)),
            ] {
                let mut tree = LayoutTree::default();
                let mut parser = LegacyLayoutParser {
                    input: input.as_bytes(),
                    offset: 0,
                };
                let cell = parser
                    .construct(&mut tree, None, 0)
                    .unwrap();
                let geometry = tree.geometry(cell);
                assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), expected, "{input}");
            }
            for (header, expected) in [
                ("0000,", Some(0)),
                ("FFFF,", Some(65_535)),
                ("-123,", Some(65_245)),
                ("+abc,", Some(2_748)),
                ("0x12,", Some(18)),
                ("0X12,", Some(18)),
                ("-0xf,", Some(65_521)),
                ("+0XF,", Some(15)),
                ("123,", None),
                ("12345,", None),
                ("12  ,", None),
                ("zzzz,", None),
                ("0x  ,", None),
                ("", None),
                ("abcd", None),
            ] {
                assert_eq!(parse_checksum_header(header.as_bytes()), expected, "{header}");
            }
        }

        #[test]
        fn legacy_parser_preserves_empty_ids_and_rejects_signed_offsets() {
            for body in [b"80x24,0,0,".as_slice(), b"80x24,0,0,123"] {
                let input = layout_wrap_body(body, true);
                let mut tree = LayoutTree::default();
                let candidate = CustomLayout::parse(&mut tree, &input).unwrap();
                let root = candidate
                    .root
                    .unwrap();
                assert_eq!(
                    CustomLayout::dump(&mut tree, root, true, &BTreeMap::new()).unwrap(),
                    layout_wrap_body(b"80x24,0,0", true)
                );
            }
            for body in [b"80x24,-1,0".as_slice(), b"80x24,0,+1", b"80x24,0, 1", b"80x24,0,0\xff"] {
                let input = layout_wrap_body(body, true);
                let mut tree = LayoutTree::default();
                let error = CustomLayout::parse(&mut tree, &input)
                    .err()
                    .unwrap();
                assert_eq!(error.to_string(), "invalid layout");
            }
        }

        #[test]
        fn truncated_candidates_and_excessive_depth_leave_the_parser_reusable() {
            let input = layout_wrap_body(b"80x24,0,0{39x24,0,0,40x24,40,0}", true);
            for end in 0..input.len() {
                let mut tree = LayoutTree::default();
                if let Ok(mut candidate) = CustomLayout::parse(&mut tree, &input[..end]) {
                    candidate.discard(&mut tree);
                }
                let mut candidate =
                    CustomLayout::parse(&mut tree, &input).expect("valid layout after truncation");
                assert_eq!(
                    tree.children(
                        candidate
                            .root
                            .unwrap()
                    )
                    .len(),
                    2,
                    "prefix length {end}"
                );
                candidate.discard(&mut tree);
            }
            let mut body = b"1x1,0,0{".repeat(LAYOUT_V1_MAX_DEPTH as usize + 1);
            body.extend_from_slice(b"1x1,0,0");
            body.extend(std::iter::repeat_n(b'}', LAYOUT_V1_MAX_DEPTH as usize + 1));
            let input = layout_wrap_body(&body, true);
            let mut tree = LayoutTree::default();
            assert!(CustomLayout::parse(&mut tree, &input).is_err());
            let valid = layout_wrap_body(b"1x1,0,0", true);
            let mut candidate =
                CustomLayout::parse(&mut tree, &valid).expect("valid layout after excessive depth");
            assert_eq!(
                tree.geometry(
                    candidate
                        .root
                        .unwrap()
                )
                .sx,
                1
            );
            candidate.discard(&mut tree);
        }

        #[test]
        fn version_two_layout_constructs_ordered_panes_and_floating_leaf() {
            let input = br#"{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":80,"h":11,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":80,"h":12,"x":0,"y":12,"i":1,"z":0}]}}"#;
            let mut tree = LayoutTree::default();
            let candidate = CustomLayout::parse(&mut tree, input).expect("valid v2 layout");
            let root = candidate
                .root
                .unwrap();
            assert_eq!(
                (
                    candidate.version,
                    candidate
                        .cells
                        .len()
                ),
                (2, 2)
            );
            assert_eq!(tree.count_cells(root, true), 2);
            assert_eq!(tree.count_cells(root, false), 1);
            let first = tree
                .first_child(root)
                .expect("first child");
            let second = tree
                .next(first)
                .expect("second child");
            assert_eq!(
                tree.geometry(first)
                    .yoff,
                0
            );
            assert_eq!(
                tree.geometry(second)
                    .yoff,
                12
            );
        }

        #[test]
        fn malformed_layout_discards_only_its_candidate_tree() {
            let body = b"80x24,0,0{39x24,0,0,40x24,40,0}";
            let serialized = layout_wrap_body(body, true);
            let mut tree = LayoutTree::default();
            let current = CustomLayout::parse(&mut tree, &serialized).expect("current layout");
            let invalid = layout_wrap_body(b"80x24,0,0{39x24,0,0,broken}", true);
            let error = CustomLayout::parse(&mut tree, &invalid)
                .err()
                .unwrap();
            assert_eq!(error.to_string(), "invalid layout");
            let root = current
                .root
                .unwrap();
            let dumped = CustomLayout::dump(&mut tree, root, true, &BTreeMap::new()).unwrap();
            assert_eq!(dumped, serialized);
        }

        #[test]
        fn parse_errors_keep_select_layout_messages() {
            for (input, expected) in [
                (br#"{"L":{}}"#.as_slice(), "key \"V\" not found"),
                (br#"{"V":"2","L":{}}"#, "key \"V\" expected a number"),
                (br#"{"V":2,"L":{"t":"q","w":1,"h":1,"x":0,"y":0}}"#, "unknown cell type \"q\""),
                (br#"{"V":2,"L":{"t":"p","w":0,"h":1,"x":0,"y":0,"i":0}}"#, "invalid width 0"),
                (br#"{"V":2,"L":{"t":"p","w":1,"h":1,"x":0,"y":0,"c":[],"i":0}}"#, "panes cannot have children"),
                (br#"{"V":2,"L":{"t":"v","w":1,"h":1,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0}]}}"#, "nodes must have more than one child"),
                (br#"{"V":2,"L":{"t":"v","w":1,"h":3,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":1,"h":1,"x":0,"y":2,"a":true,"i":1}]}}"#, "more than one active pane"),
                (br#"{"V":2,"L":{"t":"v","w":1,"h":3,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0},{"t":"p","w":1,"h":1,"x":0,"y":2,"i":0}]}}"#, "duplicate pane index"),
            ] {
                let mut tree = LayoutTree::default();
                let Some(actual) = CustomLayout::parse(&mut tree, input).err() else {
                    panic!("invalid layout unexpectedly parsed");
                };
                assert_eq!(actual.to_string(), expected);
            }
        }

        #[test]
        fn json_cell_errors_keep_field_priority_and_remove_partial_subtrees() {
            let cases = [
                (br#"{"t":"q","w":0}"#.as_slice(), "unknown cell type \"q\""),
                (br#"{"t":"p","w":0,"h":0}"#, "invalid width 0"),
                (br#"{"t":"p","w":1,"h":0,"x":999999}"#, "invalid height 0"),
                (br#"{"t":"p","w":1,"h":1,"x":999999,"y":999999}"#, "invalid x-offset 999999"),
                (br#"{"t":"p","w":1,"h":1,"x":0,"y":999999,"c":[]}"#, "invalid y-offset 999999"),
                (br#"{"t":"p","w":1,"h":1,"x":0,"y":0,"c":[],"i":-1}"#, "panes cannot have children"),
                (br#"{"t":"p","w":1,"h":1,"x":0,"y":0,"i":-1,"a":"bad"}"#, "invalid index -1"),
                (br#"{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0,"a":"bad","z":-1}"#, "key \"a\" expected a boolean"),
                (br#"{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0,"l":-1,"z":-1}"#, "invalid last -1"),
                (br#"{"t":"v","w":1,"h":3,"x":0,"y":0,"c":[{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0},{"t":"p","w":0}]}"#, "invalid width 0"),
            ];
            for (input, expected) in cases {
                let mut tree = LayoutTree::default();
                let applied = tree.create(None);
                tree.set_size(applied, 80, 24, 0, 0);
                let node = super::super::json::parse(input).unwrap();
                let mut context = LayoutParseContext::new(&mut tree);
                let error = context
                    .construct_json_cell(&node, None)
                    .unwrap_err();
                assert_eq!(error.to_string(), expected);
                context.discard_candidate();
                let geometry = context
                    .tree
                    .geometry(applied);
                assert_eq!(geometry.sx, 80);
                for slot in applied
                    .data()
                    .slot()
                    + 1
                    ..=applied
                        .data()
                        .slot()
                        + 3
                {
                    let next = context
                        .tree
                        .create(None);
                    assert_eq!(
                        next.data()
                            .slot(),
                        slot,
                        "all candidate slots must be reusable"
                    );
                }
            }
        }

        #[test]
        fn active_field_suppresses_history_and_precedes_floating_validation() {
            for active in [false, true] {
                let input = format!(
                    "{{\"V\":2,\"L\":{{\"t\":\"p\",\"w\":1,\"h\":1,\"x\":0,\"y\":0,\"i\":0,\"a\":{active},\"l\":-1,\"z\":0}}}}"
                );
                let mut tree = LayoutTree::default();
                let candidate = CustomLayout::parse(&mut tree, input.as_bytes()).unwrap();
                assert_eq!(candidate.cells[0].active, Some(active));
                assert_eq!(candidate.cells[0].last, None);
                let root = candidate
                    .root
                    .unwrap();
                assert!(tree.is_floating(root));
            }
            let node = super::super::json::parse(br#"{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0,"a":true,"z":-1}"#)
                .unwrap();
            let mut tree = LayoutTree::default();
            let mut context = LayoutParseContext::new(&mut tree);
            let error = context
                .construct_json_cell(&node, None)
                .unwrap_err();
            assert_eq!(error.to_string(), "invalid floating zindex -1");
            assert_eq!(context.num_active, 1);
            assert!(
                context
                    .cells
                    .is_empty()
            );
            context.discard_candidate();
        }
    }

    mod candidate_pruning {
        use super::*;

        /// Given two candidate leaves, when fitted to one pane, then the bottom-right leaf and its parent go away.
        #[test]
        fn pruning_promotes_and_expands_the_surviving_leaf() {
            // Given
            let input = layout_wrap_body(b"81x24,0,0{40x24,0,0,40x24,41,0}", true);
            let mut tree = LayoutTree::default();
            let mut candidate = CustomLayout::parse(&mut tree, &input).unwrap();
            let old_root = candidate
                .root
                .unwrap();
            let first = tree
                .first_child(old_root)
                .unwrap();

            // When
            let root = candidate
                .apply_tree(&mut tree, 1)
                .unwrap();

            // Then
            assert_eq!(root, first);
            assert_eq!(tree.parent(root), None);
            assert_eq!(tree.count_cells(root, true), 1);
            let geometry = tree.geometry(root);
            assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (81, 24, 0, 0));
        }
    }

    /// Given a registered split, when dumped in both versions, then envelopes and the tree remain unchanged.
    #[test]
    fn dump_envelopes_keep_v1_checksum_and_v2_json() {
        // Given
        let core = test_core();
        let (window, _, _) = split_window(&core, 81, 24);
        let geometry = core
            .mux_borrow()
            .with_registry(|registry| {
                registry
                    .window(window)
                    .unwrap()
                    .size()
            });

        // When
        let old = layout_dump(&core, window, false, true);
        let json = layout_dump(&core, window, false, false);

        // Then
        assert_eq!(old, Some(BString::from("0105,81x24,0,0{40x24,0,0,3,40x24,41,0,7}")));
        assert_eq!(json, Some(BString::from(
            br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%3"},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1,"I":"%7"}]}}"#,
        )));
        core.mux_borrow()
            .with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .size(),
                    geometry
                )
            });
    }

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
        let body = build_bytes(|writer| {
            appended = CustomLayout::append_v1(&layout.tree, layout.root, writer, &BTreeMap::new())
        });
        assert!(appended.is_ok(), "layout must be serializable");
        body
    }

    fn construct_layout(input: &[u8]) -> std::result::Result<(TestLayout, i64, i32), String> {
        let mut tree = Box::<LayoutTree>::default();
        let mut candidate = CustomLayout::parse(&mut tree, input).map_err(|error| error.to_string())?;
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

    #[test]
    fn version_two_dump_uses_snapshot_indexes_and_pane_ids() {
        let mut tree = LayoutTree::default();
        let root = tree.create(None);
        let key = PaneKey::from_parts(1, 1).unwrap();
        tree.make_leaf(root, key);
        tree.set_size(root, 80, 24, -1, 2);
        tree.set_floating(root, true);
        let panes = BTreeMap::from([(
            key,
            LayoutPaneDump {
                id: PaneId::new(3),
                active: false,
                last: Some(2),
                index: 7,
                zindex: Some(1),
            },
        )]);
        assert_eq!(
            CustomLayout::dump(&mut tree, root, false, &panes).unwrap(),
            br#"{"V":2,"L":{"t":"p","w":80,"h":24,"x":-1,"y":2,"l":2,"i":7,"z":1,"I":"%3"}}"#
        );
    }

    #[test]
    fn version_one_layout_round_trips_the_cell_tree() {
        let body = b"80x24,0,0{39x24,0,0,40x24,40,0}";
        let serialized = layout_wrap_body(body, true);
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
    fn removing_a_missing_current_layout_is_a_noop() {
        let mut tree = LayoutTree::default();

        assert!(
            tree.remove_root(None)
                .is_empty()
        );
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

        let out = layout_wrap_body(body, true);

        assert_eq!(out, b"dcbd,200x200,0,0[200x100,0,0,2,200x99,0,101,4]");
    }

    #[test]
    fn old_format_envelope_pads_the_checksum_to_four_digits() {
        // "\x01" sums to 1, which the old `%04hx` printed with leading zeroes.
        let out = layout_wrap_body(b"\x01", true);

        assert_eq!(out, b"0001,\x01");
    }

    #[test]
    fn json_envelope_wraps_the_body_unchanged() {
        let body = br#"{"t":"p","w":80,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%3"}"#.as_slice();

        let out = layout_wrap_body(body, false);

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
        let _ = build_bytes(|writer| {
            appended = CustomLayout::append_v2(&layout.tree, layout.root, writer, &BTreeMap::new())
        });

        assert!(appended.is_err(), "an empty node has no JSON form");
    }

    mod round_trips {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;

        /// Given tiled and floating panes, when a layout is applied twice, then stacking and history stay exact.
        #[test]
        fn reapplying_floating_layout_preserves_stacking_and_history() {
            // Given
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let server = core.server_borrow();
            let first = fixture.pane();
            let window = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(first)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let second =
                crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
            let third =
                crate::server::pane_create::add_pane(server, window, Some(second), 0, Default::default());
            let input = br#"{"V":2,"L":{"t":"v","w":20,"h":5,"x":0,"y":0,"c":[{"t":"p","w":20,"h":5,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":8,"h":3,"x":1,"y":1,"i":1,"z":0,"l":1},{"t":"p","w":8,"h":3,"x":2,"y":1,"i":2,"z":1,"l":0}]}}"#;

            for _ in 0..2 {
                // When
                crate::server::custom_layout::apply_custom_layout(server, window, input).unwrap();

                // Then
                core.mux_borrow()
                    .with_registry(|registry| {
                        let state = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(state.panes(), [first, second, third]);
                        assert_eq!(state.z_order(), [second, third, first]);
                        assert_eq!(state.last_panes(), [third, second]);
                        assert_eq!(state.active_key(), Some(first));
                        for key in [second, third] {
                            assert!(
                                registry
                                    .pane(key)
                                    .unwrap()
                                    .flags()
                                    .contains(PaneFlags::VISITED),
                                "layout history lost visited pane {key:?}"
                            );
                        }
                    });
            }
        }

        /// Given nested horizontal and vertical splits, when parsed and dumped, then body and checksum stay exact.
        #[test]
        fn nested_splits_keep_their_checksum_envelope() {
            // Given
            let body = b"120x40,0,0{59x40,0,0,60x40,60,0[60x19,60,0,60x20,60,20]}";
            let input = layout_wrap_body(body, true);
            // When
            let (mut layout, version, _) = construct_layout(&input).unwrap();
            let dumped = CustomLayout::dump(&mut layout.tree, layout.root, true, &BTreeMap::new()).unwrap();
            // Then
            assert_eq!(version, 1);
            assert_eq!(
                layout
                    .tree
                    .count_cells(layout.root, true),
                3
            );
            assert_eq!(dumped, input, "layout bytes {dumped:?}");
            assert_eq!(appended_v1(&layout), body);
            assert_eq!(input[4], b',');
            assert!(
                input[..4]
                    .iter()
                    .all(u8::is_ascii_hexdigit),
                "checksum {:?}",
                &input[..4]
            );
        }

        /// Given bad checksum, truncation or mismatched delimiters, when parsed, then errors keep their exact text.
        #[test]
        fn bad_input_keeps_select_layout_errors() {
            // Given
            let cases = [
                (b"0000,80x24,0,0".to_vec(), "invalid layout checksum"),
                (layout_wrap_body(b"80x24,0,0{39x24,0,0,40x24,40,0]", true), "invalid layout"),
                (layout_wrap_body(b"80x24,0,0{39x24,0,0,", true), "invalid layout"),
            ];
            for (input, expected) in cases {
                // When
                let error = construct_layout(&input)
                    .err()
                    .expect("bad layout must fail");
                // Then
                assert_eq!(error, expected, "input {input:?}");
            }
        }
    }

    mod resize_notices {
        use super::*;
        use crate::events::probe;
        use crate::kernel::model_key::PaneKey;
        use crate::mux::test_support::{TestMode, test_mode_free};
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;
        use crate::ui::mode::state::ModeState;
        use crate::ui::mode::{ModeCtx, WindowModeEntry};
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Records the resize width as the mode prefix, so notices can see whether the callback already ran.
        fn record_resize(context: &mut ModeCtx<'_>, (width, _): (u32, u32)) {
            context.set_prefix(width);
        }

        static RESIZING_MODE: ModeFixture = {
            let mut mode =
                ModeFixture::new(&RESIZING_MODE, "resizing", WindowPanesFlags::empty(), test_mode_free);
            mode.set_resize(Some(record_resize));
            mode
        };

        /// One observed notice: its name, payload pane, live pane widths in stored order and the mode prefix.
        type Observation = (&'static str, Option<PaneKey>, Vec<u32>, u32);

        fn observe(
            server: crate::server::ServerBorrow<'_>,
            panes: &[PaneKey],
            mode_pane: PaneKey,
        ) -> (Vec<u32>, u32) {
            let widths = server
                .mux()
                .with_registry(|registry| {
                    panes
                        .iter()
                        .map(|&key| {
                            registry
                                .pane(key)
                                .unwrap()
                                .size()
                                .width
                        })
                        .collect()
                });
            let prefix = crate::ui::mode::Modes::new(server.ui())
                .with_current(mode_pane, |context| context.prefix())
                .unwrap();
            (widths, prefix)
        }

        /// C `layout_fix_panes()` notifies inside its loop: each `pane-resized` follows that pane's mode
        /// resize, sees later panes at their old size, and every notice precedes `window-layout-changed`.
        #[test]
        fn pane_resized_fires_per_pane_in_stored_order_before_layout_changed() {
            // Given
            let core = test_core();
            let server = core.server_borrow();
            crate::command::test_support::initialize_options(&core);
            let (window, left, right) = split_window(&core, 81, 24);
            let third = crate::server::pane_create::add_pane(server, window, Some(right), 0, Default::default());
            let panes = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .unwrap()
                        .panes()
                        .to_vec()
                });
            assert_eq!(panes, [left, right, third]);
            let instance = core
                .ui_borrow()
                .new_mode_instance();
            let entry = core
                .mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(right)
                        .unwrap();
                    let mut entry = WindowModeEntry::new(pane, None, RESIZING_MODE.descriptor(), instance);
                    let (state, _) = ModeState::new(TestMode::new(Some(Box::default())), false);
                    entry.install_state(state);
                    entry.finish_initialization();
                    entry
                });
            core.ui_borrow()
                .with_pane_ui_mut(right, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            let (before, prefix) = observe(server, &panes, right);
            let trace = Rc::new(RefCell::new(Vec::<Observation>::new()));
            for (event, label) in [
                (b"pane-resized".as_slice(), "pane-resized"),
                (b"window-layout-changed", "window-layout-changed"),
            ] {
                let trace = Rc::clone(&trace);
                let panes = panes.clone();
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |context| {
                        let (widths, prefix) = observe(context.server(), &panes, right);
                        let pane = context
                            .data()
                            .pane_key(b"pane");
                        trace
                            .borrow_mut()
                            .push((label, pane, widths, prefix));
                    }),
                );
            }
            let input = layout_wrap_body(b"81x24,0,0{26x24,0,0,27x24,27,0,26x24,55,0}", true);

            // When
            crate::server::custom_layout::apply_custom_layout(server, window, &input).unwrap();

            // Then
            assert_eq!(before[..2], [40, 40]);
            assert_ne!(before[2], 26);
            let expected: Vec<Observation> = vec![
                ("pane-resized", Some(left), vec![26, 40, before[2]], prefix),
                ("pane-resized", Some(right), vec![26, 27, before[2]], 27),
                ("pane-resized", Some(third), vec![26, 27, 26], 27),
                ("window-layout-changed", None, vec![26, 27, 26], 27),
            ];
            assert_eq!(*trace.borrow(), expected);
        }
    }
}
