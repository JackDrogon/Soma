use std::collections::BTreeMap;
use std::fmt;

use crate::app::core::CoreState;
use bstr::BString;

use crate::config::options::{OptionOwner, number as option_number};
use crate::error::{Error, MuxError, Result as LayoutParseResult};
use crate::mux::PaneId;
use crate::mux::model::{LayoutNodeKey, ModelRegistry, PaneKey, WindowKey};
use crate::platform::bytes::{ByteWriter, build_bytes, c_string_bytes};

use crate::format::json::{self, Node};
use crate::mux::layout::LayoutTree;
pub use crate::mux::window::LayoutCellKind;

use crate::mux::layout::{layout_fix_panes, layout_print_tree};
use crate::mux::window::{MAX_PANE_SIZE, MIN_PANE_SIZE, PaneStatus, Window};

use crate::mux::resize::WindowResizes;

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

    fn finish(self) -> CustomLayout {
        CustomLayout {
            version: self.version,
            root: self.root,
            cells: self.cells,
        }
    }
}

/// A parsed candidate in the window-owned arena, separate from the currently applied root.
struct CustomLayout {
    version: i64,
    root: Option<LayoutNodeKey>,
    cells: Vec<LayoutParseCellContext>,
}

impl CustomLayout {
    /// Fits the candidate to the existing pane count without callbacks or replacing the current root.
    fn apply_tree(&mut self, tree: &mut LayoutTree, pane_count: u32) -> LayoutParseResult<LayoutNodeKey> {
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
        let kind = tree.kind(root);
        let (mut width, mut height) = (0, 0);
        match kind {
            LayoutCellKind::LAYOUT_LEFTRIGHT | LayoutCellKind::LAYOUT_TOPBOTTOM => {
                for &child in tree.children(root) {
                    if tree.is_tiled(child) || tree.has_tiled_child(child) {
                        let geometry = tree.geometry(child);
                        // Legacy %u layouts may contain UINT_MAX before size validation.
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
                }
            }
            _ => {}
        }
        let geometry = tree.geometry(root);
        if kind != LayoutCellKind::LAYOUT_WINDOWPANE
            && width != 0
            && height != 0
            && (geometry.sx != width || geometry.sy != height)
        {
            layout_print_tree(None, tree, root, b"layout_parse", 0);
            tree.set_dimensions(root, width - 1, height - 1);
        }
        if !Self::check_sizes(tree, root) {
            return Err(MuxError::LayoutSizeMismatch.into());
        }
        Ok(root)
    }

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

    /// Prunes one candidate leaf and promotes a lone sibling without touching the applied layout.
    fn prune_cell(&mut self, tree: &mut LayoutTree, cell: LayoutNodeKey) -> LayoutParseResult<()> {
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
}

#[derive(Copy, Clone)]
struct LayoutParseCellContext {
    cell: LayoutNodeKey,
    active: Option<bool>,
    last: Option<usize>,
    index: i32,
    zindex: i32,
}
use crate::mux::resize::WINDOW_MAXIMUM;
pub const LAYOUT_V1_MAX_DEPTH: i32 = 1000;

impl CustomLayout {
    fn parse(tree: &mut LayoutTree, input: &[u8]) -> LayoutParseResult<Self> {
        let mut context = LayoutParseContext::new(tree);
        if let Err(error) = context.construct(input) {
            context.discard_candidate();
            return Err(error);
        }
        Ok(context.finish())
    }
}

// `select-layout` parses cell sizes with `%u`, so both additions can wrap.
fn add_parsed_cell_span(total: u32, cell: u32) -> u32 {
    total.wrapping_add(cell.wrapping_add(1))
}
fn by_pane_index(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    a.index
        .cmp(&b.index)
}
fn by_frontmost_z_index(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.zindex
        .cmp(&a.zindex)
}
fn by_recent_pane(a: &LayoutParseCellContext, b: &LayoutParseCellContext) -> std::cmp::Ordering {
    b.last
        .cmp(&a.last)
}
/// A cell that has no serialized form, so the whole dump is abandoned.
///
/// This is the old `-1` return of the append functions; `layout_dump` turns it
/// back into the `NULL` its callers already expect.
#[derive(Debug)]
struct UnserializableCell;

impl fmt::Display for UnserializableCell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("layout cell has no serialized form")
    }
}

impl std::error::Error for UnserializableCell {}

struct LayoutPaneDump {
    id: PaneId,
    active: bool,
    last: Option<usize>,
    index: u32,
    zindex: Option<u32>,
}

fn layout_dump_panes(
    registry: &ModelRegistry,
    window: &Window,
    base_index: u32,
) -> BTreeMap<PaneKey, LayoutPaneDump> {
    let mut panes = BTreeMap::new();
    let mut zindexes = BTreeMap::new();
    let mut floating_index = 0;
    for &key in window.z_order() {
        let pane = registry
            .pane(key)
            .expect("ordered pane must be live");
        if let Some(cell) = pane.layout_cell()
            && window
                .layout()
                .is_floating(cell)
        {
            zindexes.insert(key, floating_index);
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

type AppendResult = Result<(), UnserializableCell>;

/// tmux's v1 layout checksum, over the bytes a C string covered.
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

/// Dumps owned layout bytes, or `None` when the tree has no form in the requested version.
pub(crate) fn layout_dump(
    core: &CoreState,
    window: WindowKey,
    unzoomed: bool,
    old_format: bool,
) -> Option<BString> {
    let base_index = option_number(core, OptionOwner::Window(window), b"pane-base-index") as u32;
    let (root, panes) = core.with_registry(|registry| {
        let window = registry.window(window)?;
        let root = if unzoomed {
            window
                .saved_layout_root()
                .or(window.layout_root())
        } else {
            window.layout_root()
        }?;
        Some((root, layout_dump_panes(registry, window, base_index)))
    })?;

    // The v1 compatibility nodes are built and removed within this borrow, without registry re-entry.
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window)
            .expect("layout window must be live");
        match CustomLayout::dump(window.layout_mut(), root, old_format, &panes) {
            Ok(out) => Some(BString::from(out)),
            Err(_) => None,
        }
    })
}

impl CustomLayout {
    fn dump(
        tree: &mut LayoutTree,
        root: LayoutNodeKey,
        old_format: bool,
        panes: &BTreeMap<PaneKey, LayoutPaneDump>,
    ) -> Result<Vec<u8>, UnserializableCell> {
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
            if tree.is_floating(cell)
                && let Some(zindex) = pane.zindex
            {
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
    fn remove_compatible_layout(tree: &mut LayoutTree, root: LayoutNodeKey) {
        Self::unlink_layout_panes(tree, root);
        let mut detached_panes = Vec::new();
        tree.remove_subtree(root, false, &mut detached_panes);
    }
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
    fn check_sizes(tree: &LayoutTree, cell: LayoutNodeKey) -> bool {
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
                            || !Self::check_sizes(tree, child)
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
                            || !Self::check_sizes(tree, child)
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
            _ => {}
        }
        true
    }
}
/// Applies a custom layout's raw bytes and returns the unchanged select-layout error text on failure.
pub(crate) fn layout_parse(core: &CoreState, window_key: WindowKey, input: &[u8]) -> LayoutParseResult<()> {
    let mut candidate = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        CustomLayout::parse(window.layout_mut(), c_string_bytes(input))
    })?;
    let result = layout_apply_candidate(core, window_key, &mut candidate);
    if result.is_err() {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("layout window must be live");
            candidate.discard(window.layout_mut());
        });
    }
    result
}

fn layout_apply_candidate(
    core: &CoreState,
    window_key: WindowKey,
    candidate: &mut CustomLayout,
) -> LayoutParseResult<()> {
    let with_floating = candidate.version > 1;
    let (pane_count, window_id) = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        (window.count_panes(registry, with_floating) as u32, window.id())
    });
    if pane_count == 0 {
        return Err(MuxError::WindowNoPanes {
            id: window_id.get(),
        }
        .into());
    }

    let (root, geometry) = core.with_registry_mut(|registry| {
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
        Ok::<_, Error>((root, geometry))
    })?;
    if let Some(geometry) = geometry {
        core.windows()
            .resize(
                window_key,
                crate::geometry::Size {
                    width: geometry.sx,
                    height: geometry.sy,
                },
                None,
                None,
            );
    }
    let pane_keys = core.with_registry(|registry| {
        registry
            .window_pane_keys(window_key)
            .expect("layout window must be live")
    });
    core.with_registry_mut(|registry| {
        if candidate.version == 1 {
            for &pane_key in &pane_keys {
                let cell = registry
                    .pane(pane_key)
                    .expect("layout pane must be live")
                    .layout_cell();
                if let Some(cell) = cell {
                    let tree = registry
                        .window_mut(window_key)
                        .expect("layout window must be live")
                        .layout_mut();
                    if tree.is_floating(cell) {
                        tree.detach(cell);
                    }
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
        for &pane_key in &pane_keys {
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
                .zip(&pane_keys)
            {
                registry
                    .window_mut(window_key)
                    .expect("layout window must be live")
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
    });
    layout_fix_panes(core, window_key, None);
    if candidate.version > 1 {
        layout_parse_apply_ctx(core, window_key, candidate);
    }
    WindowResizes::new(core).recalculate_all(false);
    core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        layout_print_tree(Some(registry), window.layout(), root, b"layout_parse", 0);
    });
    if candidate.version == 1 {
        crate::events::Events::new(core).fire(crate::mux::layout::layout_changed(core, window_key));
    }
    Ok(())
}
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
// Assigns v1 leaves in pane order before reattaching floating cells; this is the parser's commit phase.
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
struct LegacyLayoutParser<'a> {
    input: &'a [u8],
    offset: usize,
}

impl LegacyLayoutParser<'_> {
    fn peek(&self) -> Option<u8> {
        self.input
            .get(self.offset)
            .copied()
    }

    fn consume(&mut self, byte: u8) -> Option<()> {
        if self.peek() != Some(byte) {
            return None;
        }
        self.offset += 1;
        Some(())
    }

    fn decimal(&mut self, maximum: u64) -> Option<u64> {
        let start = self.offset;
        let mut value = 0u64;
        while let Some(byte @ b'0'..=b'9') = self.peek() {
            // glibc's scanf saturates at unsigned/signed long before narrowing to u32/i32.
            value = value
                .saturating_mul(10)
                .saturating_add(u64::from(byte - b'0'))
                .min(maximum);
            self.offset += 1;
        }
        if self.offset == start { None } else { Some(value) }
    }

    fn cell(&mut self, tree: &mut LayoutTree, parent: Option<LayoutNodeKey>) -> Option<LayoutNodeKey> {
        let width = self.decimal(u64::MAX)? as u32;
        self.consume(b'x')?;
        let height = self.decimal(u64::MAX)? as u32;
        self.consume(b',')?;
        let x_offset = self.decimal(i64::MAX as u64)? as i32;
        self.consume(b',')?;
        let y_offset = self.decimal(i64::MAX as u64)? as i32;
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
        tree.set_size(cell, width, height, x_offset, y_offset);
        Some(cell)
    }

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

impl LayoutParseContext<'_> {
    fn construct_json(&mut self, root: &Node) -> LayoutParseResult<()> {
        let Some(object) = root.object() else {
            return Err(MuxError::LayoutJsonInvalid.into());
        };
        self.version = object.find_number(b"V")?;
        let layout = object.find_object(b"L")?;
        let layout_root = self.construct_json_cell(layout, None)?;
        self.root = Some(layout_root);
        Ok(())
    }
    fn construct_json_cell(
        &mut self,
        node: &Node,
        parent: Option<LayoutNodeKey>,
    ) -> LayoutParseResult<LayoutNodeKey> {
        let cell = self
            .tree
            .create(parent);
        let result = (|| {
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

            if kind == LayoutCellKind::LAYOUT_WINDOWPANE {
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
                return Ok(());
            }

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
        })();
        if let Err(error) = result {
            let mut detached_panes = Vec::new();
            self.tree
                .remove_subtree(cell, false, &mut detached_panes);
            return Err(error);
        }
        Ok(cell)
    }

    fn construct(&mut self, input: &[u8]) -> LayoutParseResult<()> {
        let input = crate::platform::bytes::c_string_bytes(input);
        let start = input
            .iter()
            .position(|&byte| !crate::platform::is_c_space(byte))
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
}
fn layout_parse_apply_ctx(core: &CoreState, window_key: WindowKey, candidate: &mut CustomLayout) {
    let floating_panes = core.with_registry(|registry| {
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
    });
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("layout window must be live")
            .remove_from_z_order(&floating_panes)
    });
    candidate
        .cells
        .sort_by(by_frontmost_z_index);
    for context in &candidate.cells {
        core.with_registry_mut(|registry| {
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
        });
    }
    if let Some(context) = candidate
        .cells
        .iter()
        .find(|context| context.active == Some(true))
    {
        let pane_key = core.with_registry(|registry| {
            registry
                .window(window_key)
                .expect("layout window must be live")
                .layout()
                .pane_key(context.cell)
                .expect("assigned layout leaf must have a pane")
        });
        core.windows()
            .set_active_pane(window_key, pane_key, true);
    }
    let old_history = core.with_registry_mut(|registry| {
        std::mem::take(
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .last_panes_mut(),
        )
    });
    core.with_registry_mut(|registry| {
        for key in old_history {
            registry
                .pane_mut(key)
                .expect("history pane must be live")
                .remove_flags(crate::mux::window::PaneFlags::VISITED);
        }
    });
    candidate
        .cells
        .sort_by(by_recent_pane);
    for context in &candidate.cells {
        if context
            .last
            .is_some()
            && context.active != Some(true)
        {
            let pane_key = core.with_registry_mut(|registry| {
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
            });
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("history pane must be live")
                    .insert_flags(crate::mux::window::PaneFlags::VISITED);
            });
        }
    }
}
impl LayoutParseContext<'_> {
    fn check_indexes(&mut self) -> LayoutParseResult<()> {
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

    use crate::runtime::slots::GenerationalKey;

    use super::*;
    use crate::error::Message;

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

    mod error_bytes {
        use super::*;

        /// Given a raw unknown cell type, when parsed, then its diagnostic preserves the input bytes.
        #[test]
        fn raw_cell_type_survives() {
            // Given
            let mut tree = LayoutTree::default();

            // When
            let error = CustomLayout::parse(&mut tree, b"{\"V\":2,\"L\":{\"t\":\"bad-\xff\"}}")
                .err()
                .unwrap();

            // Then
            assert_eq!(error.message(), b"unknown cell type \"bad-\xff\"");
        }
    }

    /// Given a registered split, when dumped in both versions, then envelopes and the tree remain unchanged.
    #[test]
    fn dump_envelopes_keep_v1_checksum_and_v2_json() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (window, _, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
        let geometry = core.with_registry(|registry| {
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
        core.with_registry(|registry| {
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

    fn construct_layout(input: &[u8]) -> Result<(TestLayout, i64, i32), String> {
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

    /// Given decimal overflows and checksum syntax, when parsed, then the frozen glibc scanf values remain.
    #[test]
    fn legacy_numbers_and_checksum_headers_match_frozen_glibc_scanf() {
        let numbers = [
            ("0", (0, 0, 0, 0)),
            ("1", (1, 1, 1, 1)),
            ("2147483647", (2_147_483_647, 2_147_483_647, 2_147_483_647, 2_147_483_647)),
            ("2147483648", (2_147_483_648, 2_147_483_648, -2_147_483_648, -2_147_483_648)),
            ("4294967295", (4_294_967_295, 4_294_967_295, -1, -1)),
            ("4294967296", (0, 0, 0, 0)),
            ("9223372036854775807", (4_294_967_295, 4_294_967_295, -1, -1)),
            ("9223372036854775808", (0, 0, -1, -1)),
            ("18446744073709551615", (4_294_967_295, 4_294_967_295, -1, -1)),
            ("18446744073709551616", (4_294_967_295, 4_294_967_295, -1, -1)),
            ("999999999999999999999999999999999999999", (4_294_967_295, 4_294_967_295, -1, -1)),
        ];
        for (number, expected) in numbers {
            let input = format!("{number}x{number},{number},{number}");
            let mut tree = LayoutTree::default();
            let mut parser = LegacyLayoutParser {
                input: input.as_bytes(),
                offset: 0,
            };
            let cell = parser
                .construct(&mut tree, None, 0)
                .unwrap();
            let geometry = tree.geometry(cell);
            assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), expected, "{number}");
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
            let (layout, _, _) = construct_layout(&input).unwrap();
            assert_eq!(appended_v1(&layout), b"80x24,0,0");
        }
        for body in [b"80x24,-1,0".as_slice(), b"80x24,0,+1", b"80x24,0, 1", b"80x24,0,0\xff"] {
            let input = layout_wrap_body(body, true);
            assert_eq!(
                construct_layout(&input)
                    .err()
                    .as_deref(),
                Some("invalid layout")
            );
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
            let mut candidate = CustomLayout::parse(&mut tree, &input).expect("valid layout after truncation");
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
        let mut candidate = CustomLayout::parse(&mut tree, &valid).expect("valid layout after excessive depth");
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
        let serialized = layout_wrap_body(body, true);
        let (current, _, _) = construct_layout(&serialized).expect("current layout");
        let invalid = layout_wrap_body(b"80x24,0,0{39x24,0,0,broken}", true);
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

        /// Given tiled and floating panes, when a layout is applied twice, then stacking and history stay exact.
        #[test]
        fn reapplying_floating_layout_preserves_stacking_and_history() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let first = fixture.pane();
            let window = core.with_registry(|registry| {
                registry
                    .pane(first)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            let second = core
                .panes()
                .add(window, Some(first), 0, Default::default());
            let third = core
                .panes()
                .add(window, Some(second), 0, Default::default());
            let input = br#"{"V":2,"L":{"t":"v","w":20,"h":5,"x":0,"y":0,"c":[{"t":"p","w":20,"h":5,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":8,"h":3,"x":1,"y":1,"i":1,"z":0,"l":1},{"t":"p","w":8,"h":3,"x":2,"y":1,"i":2,"z":1,"l":0}]}}"#;

            for _ in 0..2 {
                // When
                layout_parse(core, window, input).unwrap();

                // Then
                core.with_registry(|registry| {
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
                                .contains(crate::mux::window::PaneFlags::VISITED),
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
}
