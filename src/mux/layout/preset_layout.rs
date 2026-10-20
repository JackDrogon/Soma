use crate::kernel::geometry::Size;
use crate::kernel::model_key::{LayoutNodeKey, WindowKey};
use crate::kernel::number::parse_percentage;
use crate::mux::MuxBorrow;
use crate::platform::bytes::c_string_bytes;

use crate::config::options::OptionOwner;
use crate::mux::layout::{LayoutResizeRules, LayoutTree, layout_print_tree};
use crate::mux::options::{OptionView, OptionViews};
pub use crate::mux::window::LayoutCellKind;
use crate::mux::window::MIN_PANE_SIZE;
pub use crate::mux::window::Window;

/// Static mapping from a preset's public byte name to its arrangement policy.
/// Mirrors entries in tmux's `layout_sets`; entries borrow permanent names and own no layout nodes.
#[derive(Copy, Clone)]
struct LayoutSet {
    name: &'static [u8],
    arrange: PresetLayout,
}

/// Copied arrangement policy for a window-owned layout tree.
/// Represents the callbacks in tmux's `layout_sets`; mirrored main layouts change
/// partition order, not pane identity or the order within the secondary partition.
#[derive(Clone, Copy, Debug)]
enum PresetLayout {
    EvenHorizontal,
    EvenVertical,
    MainHorizontal {
        mirrored: bool,
    },
    MainVertical {
        mirrored: bool,
    },
    Tiled,
}

/// The configured spans on either side of a main-layout border.
/// Cell counts exclude the separating border; `main_pane_sizes` resolves options
/// and minimums before the arrangement acquires the window's tree borrow.
#[derive(Clone, Copy)]
struct MainPaneSizes {
    main: u32,
    other: u32,
}
// More tiled panes than window columns can make the border count exceed the width.
/// Computes `layout_set_tiled()`'s equal cell span for a nonzero row/column count.
/// Preserves unsigned border subtraction and clamps to the minimum pane span.
fn tiled_cell_size(window: u32, count: u32) -> u32 {
    let borders = count - 1;
    let size = window.wrapping_sub(borders) / count;
    size.max(MIN_PANE_SIZE)
}

// A cell size from the wrapped border subtraction above can wrap again here.
/// Computes the wrapped total span of nonzero tiled cells including one-cell borders.
/// Mirrors the span arithmetic in `layout_set_tiled()` without applying window limits.
fn cells_span(size: u32, count: u32) -> u32 {
    size.wrapping_add(1)
        .wrapping_mul(count)
        .wrapping_sub(1)
}

/// Resolves a main-layout size option as cells or a percentage of the available span.
/// Mirrors option parsing in `layout_set_main_h()` and `layout_set_main_v()`; invalid or out-of-range
/// values select the supplied fallback, with no layout mutation.
fn layout_option_percentage(value: &[u8], maximum: u32, fallback: u32) -> u32 {
    match parse_percentage(value, 0, maximum as i64, maximum as i64) {
        Ok(value) => value as u32,
        Err(_) => fallback,
    }
}
/// Public preset order shared by name lookup, numeric selection and next/previous cycling.
static LAYOUT_SETS: [LayoutSet; 7] = [
    LayoutSet {
        name: b"even-horizontal",
        arrange: PresetLayout::EvenHorizontal,
    },
    LayoutSet {
        name: b"even-vertical",
        arrange: PresetLayout::EvenVertical,
    },
    LayoutSet {
        name: b"main-horizontal",
        arrange: PresetLayout::MainHorizontal {
            mirrored: false,
        },
    },
    LayoutSet {
        name: b"main-horizontal-mirrored",
        arrange: PresetLayout::MainHorizontal {
            mirrored: true,
        },
    },
    LayoutSet {
        name: b"main-vertical",
        arrange: PresetLayout::MainVertical {
            mirrored: false,
        },
    },
    LayoutSet {
        name: b"main-vertical-mirrored",
        arrange: PresetLayout::MainVertical {
            mirrored: true,
        },
    },
    LayoutSet {
        name: b"tiled",
        arrange: PresetLayout::Tiled,
    },
];
/// Finds an exact preset name or an unambiguous prefix, preserving the C-string input boundary.
/// Port of `layout_set_lookup()`; returns `None` for unknown or ambiguous prefixes,
/// including the empty prefix. Exact names win over longer names sharing that prefix.
pub fn preset_layout_index(name: &[u8]) -> Option<usize> {
    let name = c_string_bytes(name);
    for (index, layout_set) in LAYOUT_SETS
        .iter()
        .enumerate()
    {
        if layout_set.name == name {
            return Some(index);
        }
    }
    let mut matched = None;
    for (index, layout_set) in LAYOUT_SETS
        .iter()
        .enumerate()
    {
        if layout_set
            .name
            .starts_with(name)
        {
            if matched.is_some() {
                return None;
            }
            matched = Some(index);
        }
    }
    matched
}
/// What [`step_layout_set_select`] leaves for its caller to publish.
pub enum PresetSelection {
    /// An empty or at-most-one-tiled-pane window: the clamped preset index is already recorded.
    Recorded(u32),
    /// A rearranged tree whose panes, window size, notice, redraw and history the caller still owes.
    Arranged(ArrangedPreset),
}

/// A preset committed into a window's tree whose pane geometry has not been fixed yet.
/// The caller fixes panes, resizes the window to [`ArrangedPreset::trace_root_size`], notifies and redraws,
/// and only then calls [`ArrangedPreset::record`], matching the order of `layout_set_select()`.
pub struct ArrangedPreset {
    window: WindowKey,
    layout: u32,
    preset: PresetLayout,
    root: LayoutNodeKey,
}

impl ArrangedPreset {
    /// Traces the arranged tree under the preset's C callback label and returns its root size.
    /// # Panics
    /// The window and its arranged root must be live.
    pub fn trace_root_size(&self, input: MuxBorrow<'_>) -> Size {
        let registry = input
            .mux()
            .borrow_registry();
        let window = registry
            .window(self.window)
            .expect("layout window must be live");
        layout_print_tree(
            Some(&registry),
            window.layout(),
            self.root,
            self.preset
                .trace_header(),
            1,
        );
        let geometry = window
            .layout()
            .geometry(self.root);
        Size {
            width: geometry.sx,
            height: geometry.sy,
        }
    }

    /// Records the selected preset as the window's layout history and returns its index.
    /// # Panics
    /// The window must be live.
    pub fn record(self, input: MuxBorrow<'_>) -> u32 {
        input.with_registry_mut(|registry| {
            registry
                .window_mut(self.window)
                .expect("layout window must be live")
                .set_last_layout(Some(self.layout as usize));
        });
        self.layout
    }
}

/// Tree step of `layout_set_select()` for a keyed window: clamps the index and arranges the tree.
/// Out-of-range indexes clamp to the last preset. Empty or at-most-one-tiled-pane windows only record the
/// selection; otherwise pane cells must belong to this window's tree, and the arrangement is committed
/// without resizing panes, notifying or redrawing.
///
/// # Panics
/// Panics if the window or an ordered pane is missing, or pane cells do not belong to its tree.
pub fn step_layout_set_select(input: MuxBorrow<'_>, window_key: WindowKey, mut layout: u32) -> PresetSelection {
    // Step 1: clamp selection and handle empty windows before touching an optional layout root.
    if layout as usize >= LAYOUT_SETS.len() {
        layout = (LAYOUT_SETS.len() - 1) as u32;
    }
    let mux = input.mux();
    let is_empty = {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        if window
            .panes()
            .is_empty()
        {
            window.set_last_layout(Some(layout as usize));
            true
        } else {
            false
        }
    };
    if is_empty {
        return PresetSelection::Recorded(layout);
    }
    let preset = LAYOUT_SETS[layout as usize].arrange;

    // Step 2: trace and snapshot pane cells before deciding whether an arrangement is needed.
    let (cells, tiled_count, size) = preset.capture_cells(input, window_key);
    if tiled_count <= 1 {
        {
            let mut registry = mux
                .registry()
                .borrow_mut();
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .set_last_layout(Some(layout as usize));
        }
        return PresetSelection::Recorded(layout);
    }
    // Step 3: resolve options outside the tree borrow, then commit without resizing panes or callbacks.
    let root = preset.arrange(input, window_key, &cells, tiled_count, size);
    PresetSelection::Arranged(ArrangedPreset {
        window: window_key,
        layout,
        preset,
        root,
    })
}
/// Picks the preset `layout_set_next()` selects from a live window's remembered preset.
/// Unknown history starts at the first preset; the last wraps to the first.
///
/// # Panics
/// Panics if the window is missing.
pub fn next_preset_layout(input: MuxBorrow<'_>, window_key: WindowKey) -> u32 {
    let last_layout = input.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("layout window must be live")
            .last_layout()
    });
    match last_layout {
        None => 0,
        Some(last) => {
            let next = last + 1;
            if next >= LAYOUT_SETS.len() { 0 } else { next as u32 }
        }
    }
}
/// Picks the preset `layout_set_previous()` selects from a live window's remembered preset.
/// Unknown history or the first preset selects the last.
///
/// # Panics
/// Panics if the window is missing.
pub fn previous_preset_layout(input: MuxBorrow<'_>, window_key: WindowKey) -> u32 {
    let last_layout = input.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("layout window must be live")
            .last_layout()
    });
    match last_layout {
        None | Some(0) => (LAYOUT_SETS.len() - 1) as u32,
        Some(last) => (last - 1) as u32,
    }
}

/// Resolves the main/secondary spans shared by `layout_set_main_h()` and `layout_set_main_v()` variants.
/// `available` excludes one border. Reserves the secondary minimum first; a valid
/// nonzero secondary option can enlarge the main span, otherwise the remainder
/// follows the main option. Small windows may require arrangement growth.
fn main_pane_sizes(
    options: OptionView<'_>,
    available: u32,
    main_option: &[u8],
    other_option: &[u8],
    fallback: u32,
) -> MainPaneSizes {
    let mut main = layout_option_percentage(&options.string(main_option), available, fallback);
    if main + MIN_PANE_SIZE >= available {
        main = if available <= MIN_PANE_SIZE * 2 {
            MIN_PANE_SIZE
        } else {
            available - MIN_PANE_SIZE
        };
        return MainPaneSizes {
            main,
            other: MIN_PANE_SIZE,
        };
    }
    let other = layout_option_percentage(&options.string(other_option), available, 0);
    if other == 0 || other > available || available - other < main {
        return MainPaneSizes {
            main,
            other: available - main,
        };
    }
    MainPaneSizes {
        main: available - other,
        other,
    }
}

impl PresetLayout {
    /// Original C callback label for before/after tree traces; both even policies share one callback.
    fn trace_header(self) -> &'static [u8] {
        match self {
            Self::EvenHorizontal | Self::EvenVertical => b"layout_set_even",
            Self::MainHorizontal {
                mirrored: false,
            } => b"layout_set_main_h",
            Self::MainHorizontal {
                mirrored: true,
            } => b"layout_set_main_h_mirrored",
            Self::MainVertical {
                mirrored: false,
            } => b"layout_set_main_v",
            Self::MainVertical {
                mirrored: true,
            } => b"layout_set_main_v_mirrored",
            Self::Tiled => b"layout_set_tiled",
        }
    }

    /// Traces the original tree and snapshots cells in pane order without mutating layout or pane bindings.
    /// The borrow ends before option resolution or tree reconstruction.
    ///
    /// # Panics
    /// Panics if the window, ordered pane, or pane layout cell is missing or belongs to another tree.
    fn capture_cells(self, input: MuxBorrow<'_>, window_key: WindowKey) -> (Vec<LayoutNodeKey>, u32, Size) {
        let registry = input
            .mux()
            .borrow_registry();
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        if let Some(root) = window.layout_root() {
            layout_print_tree(Some(&registry), window.layout(), root, self.trace_header(), 1);
        }
        let cells: Vec<_> = window
            .panes()
            .iter()
            .map(|&key| {
                let pane = registry
                    .pane(key)
                    .expect("layout pane must be live");
                pane.layout_cell()
                    .expect("pane must have a layout cell")
            })
            .collect();
        let tiled_count = cells
            .iter()
            .filter(|&&cell| {
                window
                    .layout()
                    .is_tiled(cell)
            })
            .count() as u32;
        (cells, tiled_count, window.size())
    }

    /// Resolves the selected policy's options, then rebuilds the tree under one exclusive model borrow.
    /// Requires at least two tiled cells from this window; geometry projection and publication follow separately.
    ///
    /// # Panics
    /// Panics if window/cell invariants or required layout options are missing.
    fn arrange(
        self,
        input: MuxBorrow<'_>,
        window_key: WindowKey,
        cells: &[LayoutNodeKey],
        tiled_count: u32,
        size: Size,
    ) -> LayoutNodeKey {
        // Step 1: resolve all option-dependent rules before acquiring the mutable tree.
        let owner = OptionOwner::Window(window_key);
        let rules = LayoutTree::resize_rules(input, window_key);
        let options = OptionViews::new(input.mux(), input.globals()).at(owner);
        let (kind, main_sizes) = match self {
            Self::MainHorizontal {
                ..
            } => (
                LayoutCellKind::LAYOUT_TOPBOTTOM,
                Some(main_pane_sizes(options, size.height - 1, b"main-pane-height", b"other-pane-height", 24)),
            ),
            Self::MainVertical {
                ..
            } => (
                LayoutCellKind::LAYOUT_LEFTRIGHT,
                Some(main_pane_sizes(options, size.width - 1, b"main-pane-width", b"other-pane-width", 80)),
            ),
            Self::EvenHorizontal => (LayoutCellKind::LAYOUT_LEFTRIGHT, None),
            _ => (LayoutCellKind::LAYOUT_TOPBOTTOM, None),
        };
        let max_columns = if matches!(self, Self::Tiled) {
            options.number(b"tiled-layout-max-columns") as u32
        } else {
            0
        };

        // Step 2: mutate only the window-owned tree; effects wait until this borrow has ended.
        let mut registry = input
            .mux()
            .registry()
            .borrow_mut();
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        match self {
            Self::EvenHorizontal | Self::EvenVertical => {
                Self::arrange_even(window, kind, cells, tiled_count, rules)
            }
            Self::MainHorizontal {
                mirrored,
            }
            | Self::MainVertical {
                mirrored,
            } => {
                let sizes = main_sizes.expect("main layout sizes");
                Self::arrange_main(window, (kind, mirrored), sizes, cells, tiled_count, rules)
            }
            Self::Tiled => Self::arrange_tiled(window, cells, tiled_count, max_columns, rules),
        }
    }

    /// Rebuilds `layout_set_even()`'s split in pane order, preserving floating cells.
    /// All cells must belong to the window tree and `tiled_count` must match its
    /// nonzero tiled membership. Grows the root to minimum spans, spreads tiled
    /// children, and fixes offsets; pane resizing and notification remain with the caller.
    ///
    /// # Panics
    /// Panics if cells or existing tree links are invalid for this window.
    fn arrange_even(
        window: &mut Window,
        kind: LayoutCellKind,
        cells: &[LayoutNodeKey],
        tiled_count: u32,
        mut rules: LayoutResizeRules,
    ) -> LayoutNodeKey {
        let minimum = tiled_count * (MIN_PANE_SIZE + 1) - 1;
        let size = window.size();
        let (width, height) = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            (
                size.width
                    .max(minimum),
                size.height,
            )
        } else {
            (
                size.width,
                size.height
                    .max(minimum),
            )
        };
        let root = window.new_arranged_root(kind, width, height);
        rules.root = Some(root);
        let tree = window.layout_mut();
        for &cell in cells {
            tree.append(root, cell);
            if tree.is_tiled(cell) {
                tree.set_dimensions(cell, size.width, size.height);
            }
        }
        tree.spread_cell(root, rules);
        tree.fix_offsets(root);
        root
    }

    /// Rebuilds `layout_set_main_h()` and `layout_set_main_v()` and their mirrored variants.
    /// The first tiled pane is the main pane.
    /// Requires at least two tiled cells belonging to this window and precomputed
    /// spans/rules. Mirrors only the main/secondary partition order, spreads the
    /// remaining tiled panes on the cross axis, preserves floating cells, and fixes
    /// offsets without projecting geometry or emitting layout notifications.
    ///
    /// # Panics
    /// Panics if the two required tiled cells are absent or cell/tree membership is invalid.
    fn arrange_main(
        window: &mut Window,
        orientation: (LayoutCellKind, bool),
        sizes: MainPaneSizes,
        cells: &[LayoutNodeKey],
        tiled_count: u32,
        mut rules: LayoutResizeRules,
    ) -> LayoutNodeKey {
        let (kind, mirrored) = orientation;
        let MainPaneSizes {
            main,
            other,
        } = sizes;
        let other_count = tiled_count - 1;
        let minimum_cross = other_count * (MIN_PANE_SIZE + 1) - 1;
        let vertical = kind == LayoutCellKind::LAYOUT_TOPBOTTOM;
        let size = window.size();
        let cross = if vertical { size.width } else { size.height }.max(minimum_cross);
        let (width, height) = if vertical {
            (cross, main + other + 1)
        } else {
            (main + other + 1, cross)
        };
        let other_kind = if vertical {
            LayoutCellKind::LAYOUT_LEFTRIGHT
        } else {
            LayoutCellKind::LAYOUT_TOPBOTTOM
        };
        let main_cell = *cells
            .iter()
            .find(|&&cell| {
                window
                    .layout()
                    .is_tiled(cell)
            })
            .expect("main layout must have a tiled pane");
        let root = window.new_arranged_root(kind, width, height);
        rules.root = Some(root);
        let tree = window.layout_mut();
        tree.set_partition_size(main_cell, kind, main, cross);
        tree.append(root, main_cell);
        let other_cell = if other_count == 1 {
            let cell = *cells
                .iter()
                .find(|&&cell| cell != main_cell && tree.is_tiled(cell))
                .expect("main layout must have another tiled pane");
            tree.set_partition_size(cell, kind, other, cross);
            cell
        } else {
            let node = tree.create(Some(root));
            tree.make_node(node, other_kind);
            tree.set_partition_size(node, kind, other, cross);
            node
        };
        if mirrored {
            tree.prepend(root, other_cell);
        } else {
            tree.append(root, other_cell);
        }
        if other_count == 1 {
            tree.link_floating_cells(root, cells);
        } else {
            for &cell in cells {
                if cell == main_cell {
                    continue;
                }
                tree.append(other_cell, cell);
                if tree.is_tiled(cell) {
                    tree.set_partition_size(cell, kind, other, MIN_PANE_SIZE);
                }
            }
            tree.spread_cell(other_cell, rules);
        }
        tree.fix_offsets(root);
        root
    }

    /// Rebuilds `layout_set_tiled()` into rows, preserving tiled pane order and floating cells.
    /// Requires a nonzero matching tiled count and cells from this window's tree;
    /// zero `max_columns` means unlimited. Chooses row/column counts, grows minimum
    /// spans, gives unused space to final cells/rows, and fixes offsets. Pane resize
    /// and notification effects are deferred to the selection caller.
    ///
    /// # Panics
    /// Panics if cells/count disagree, leaving an expected row absent, or tree membership is invalid.
    fn arrange_tiled(
        window: &mut Window,
        cells: &[LayoutNodeKey],
        tiled_count: u32,
        max_columns: u32,
        mut rules: LayoutResizeRules,
    ) -> LayoutNodeKey {
        let (mut columns, mut rows) = (1, 1);
        while rows * columns < tiled_count {
            rows += 1;
            if rows * columns < tiled_count && (max_columns == 0 || columns < max_columns) {
                columns += 1;
            }
        }
        let size = window.size();
        let cell_width = tiled_cell_size(size.width, columns);
        let cell_height = tiled_cell_size(size.height, rows);
        let width = cells_span(cell_width, columns).max(size.width);
        let height = cells_span(cell_height, rows).max(size.height);
        let tiled_cells = cells
            .iter()
            .copied()
            .filter(|&cell| {
                window
                    .layout()
                    .is_tiled(cell)
            });
        let tiled: Vec<_> = tiled_cells.collect();
        let root = window.new_arranged_root(LayoutCellKind::LAYOUT_TOPBOTTOM, width, height);
        rules.root = Some(root);
        let tree = window.layout_mut();
        for row_cells in tiled.chunks(columns as usize) {
            if row_cells.len() == 1 {
                let cell = row_cells[0];
                tree.append(root, cell);
                tree.set_size(cell, size.width, cell_height, 0, 0);
                continue;
            }
            let row = tree.create(Some(root));
            tree.make_node(row, LayoutCellKind::LAYOUT_LEFTRIGHT);
            tree.set_size(row, size.width, cell_height, 0, 0);
            tree.append(root, row);
            for &cell in row_cells {
                tree.append(row, cell);
                tree.set_size(cell, cell_width, cell_height, 0, 0);
            }
            let used_width = cells_span(cell_width, row_cells.len() as u32);
            if size.width > used_width {
                let last = *row_cells
                    .last()
                    .expect("nonempty tiled row");
                tree.resize_adjust(
                    last,
                    LayoutCellKind::LAYOUT_LEFTRIGHT,
                    (size.width - used_width) as i32,
                    rules.root,
                    rules.pane_status,
                    rules.horizontal_minimum,
                );
            }
        }
        let used_height = cells_span(cell_height, rows);
        if size.height > used_height {
            let last = tree
                .last_child(root)
                .expect("layout root must have a row");
            tree.resize_adjust(
                last,
                LayoutCellKind::LAYOUT_TOPBOTTOM,
                (size.height - used_height) as i32,
                rules.root,
                rules.pane_status,
                rules.horizontal_minimum,
            );
        }
        tree.link_floating_cells(root, cells);
        tree.fix_offsets(root);
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LayoutCellKind, LayoutNodeKey, LayoutResizeRules, MainPaneSizes, PresetLayout, Size, Window,
        preset_layout_index,
    };
    use crate::mux::window::test_support::window_empty;
    use crate::server::layout_fix::{set_next, set_previous, set_select};

    #[test]
    fn main_size_percentages_keep_fallback_and_available_span_bounds() {
        for (value, expected) in [(&b"50%"[..], 20), (b"0", 0), (b"40", 40), (b"41", 24), (b"invalid", 24)] {
            assert_eq!(super::layout_option_percentage(value, 40, 24), expected);
        }
    }

    #[test]
    fn main_size_clamping_skips_the_secondary_option_read() {
        let core = crate::app::core::test_support::test_core();
        let definition = crate::config::options::OptionDef::find(b"main-pane-height").unwrap();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(definition, None);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"main-pane-height", b"100%", false);
        let options = core.options(crate::config::options::OptionOwner::GlobalWindow);
        // The absent secondary entry must remain unread when the main span exhausts the window.
        for (available, expected) in [(2, 1), (39, 38)] {
            let sizes =
                super::main_pane_sizes(options, available, b"main-pane-height", b"other-pane-height", 24);
            assert_eq!((sizes.main, sizes.other), (expected, 1));
        }
    }

    mod lookup {
        use super::*;

        /// Given exact names and prefixes, when resolved, then only exact or unambiguous names select a preset.
        #[test]
        fn exact_names_win_over_ambiguous_prefixes() {
            // Given
            let cases = [
                (c"main-horizontal", 2),
                (c"main-horizontal-m", 3),
                (c"main-h", -1),
                (c"even-h", 0),
                (c"t", 6),
                (c"", -1),
                (c"missing", -1),
            ];
            // When / Then
            for (name, expected) in cases {
                let expected = if expected < 0 { None } else { Some(expected as usize) };
                assert_eq!(preset_layout_index(name.to_bytes()), expected, "{name:?}");
            }
        }
    }

    fn preset_window(count: u32) -> (Window, Vec<LayoutNodeKey>, LayoutResizeRules) {
        let mut window = window_empty();
        window.set_size(Size {
            width: 120,
            height: 40,
        });
        let root = window
            .layout_mut()
            .create(None);
        window
            .layout_mut()
            .make_node(root, LayoutCellKind::LAYOUT_TOPBOTTOM);
        window
            .layout_mut()
            .set_size(root, 120, 40, 0, 0);
        window.set_layout_root(Some(root));
        let mut cells = Vec::new();
        for _ in 0..count {
            let cell = window
                .layout_mut()
                .create(Some(root));
            window
                .layout_mut()
                .set_size(cell, 10, 10, 0, 0);
            window
                .layout_mut()
                .append(root, cell);
            cells.push(cell);
        }
        (
            window,
            cells,
            LayoutResizeRules {
                root: Some(root),
                pane_status: crate::mux::window::PaneStatus::Off,
                horizontal_minimum: 1,
            },
        )
    }

    #[test]
    fn even_and_tiled_arrangements_keep_rounding_and_last_row_expansion() {
        let (mut window, cells, rules) = preset_window(5);
        PresetLayout::arrange_even(&mut window, LayoutCellKind::LAYOUT_LEFTRIGHT, &cells, 5, rules);
        let first = window
            .layout()
            .geometry(cells[0]);
        let last = window
            .layout()
            .geometry(cells[4]);
        assert_eq!((first.sx, last.sx, last.xoff), (24, 23, 97));

        let (mut window, cells, rules) = preset_window(5);
        PresetLayout::arrange_tiled(&mut window, &cells, 5, 0, rules);
        let first = window
            .layout()
            .geometry(cells[0]);
        let second = window
            .layout()
            .geometry(cells[1]);
        let last = window
            .layout()
            .geometry(cells[4]);
        assert_eq!((first.sx, first.sy, second.sx, second.xoff), (59, 12, 60, 60));
        assert_eq!((last.sx, last.sy, last.xoff, last.yoff), (120, 14, 0, 26));

        let (mut window, cells, rules) = preset_window(5);
        PresetLayout::arrange_tiled(&mut window, &cells, 5, 1, rules);
        let last = window
            .layout()
            .geometry(cells[4]);
        assert_eq!((last.sx, last.sy, last.yoff), (120, 8, 32));
    }

    #[test]
    fn main_arrangements_mirror_only_the_main_partition_and_preserve_floating_cells() {
        for kind in [LayoutCellKind::LAYOUT_TOPBOTTOM, LayoutCellKind::LAYOUT_LEFTRIGHT] {
            for mirrored in [false, true] {
                let (mut window, mut cells, rules) = preset_window(2);
                let floating = window
                    .layout_mut()
                    .create(rules.root);
                window
                    .layout_mut()
                    .set_size(floating, 6, 7, 9, 10);
                window
                    .layout_mut()
                    .set_floating(floating, true);
                window
                    .layout_mut()
                    .append(
                        rules
                            .root
                            .unwrap(),
                        floating,
                    );
                cells.insert(0, floating);
                let root = PresetLayout::arrange_main(
                    &mut window,
                    (kind, mirrored),
                    MainPaneSizes {
                        main: 24,
                        other: 15,
                    },
                    &cells,
                    2,
                    rules,
                );
                let children = window
                    .layout()
                    .children(root);
                assert_eq!(children[usize::from(mirrored)], cells[1]);
                assert_eq!(children[2], floating);
                let geometry = window
                    .layout()
                    .geometry(floating);
                assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (6, 7, 9, 10));
            }
        }
    }

    #[test]
    fn predefined_layouts_ignore_a_rootless_empty_window() {
        let core = crate::app::core::test_support::test_core();
        let key = core
            .mux_borrow()
            .with_registry_mut(|registry| registry.insert_window(Box::new(window_empty())));
        for layout in 0..7 {
            set_select(core.server_borrow(), key, layout);
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|registry| registry
                        .window(key)
                        .unwrap()
                        .layout_root()),
                None
            );
        }
    }

    mod layout_history {
        use super::*;

        /// Given an empty window, when cycling layouts, then unknown history and both wrap edges are preserved.
        #[test]
        fn empty_windows_remember_clamped_and_cycled_layouts() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let key = mux.with_registry_mut(|registry| {
                let mut window = window_empty();
                window.set_last_layout(None);
                registry
                    .window_registry_mut()
                    .create_window(Box::new(window))
            });
            assert_eq!(
                mux.with_registry(|registry| registry
                    .window(key)
                    .unwrap()
                    .last_layout()),
                None
            );

            // When / Then
            assert_eq!(set_previous(core.server_borrow(), key), 6, "unknown previous starts at the last preset");
            assert_eq!(set_next(core.server_borrow(), key), 0, "next wraps to the first preset");
            assert_eq!(set_previous(core.server_borrow(), key), 6, "previous wraps to the last preset");
            assert_eq!(set_select(core.server_borrow(), key, u32::MAX), 6, "invalid indexes clamp");
            assert_eq!(
                mux.with_registry(|registry| registry
                    .window(key)
                    .unwrap()
                    .last_layout()),
                Some(6)
            );
        }
    }

    mod arrangements {
        use super::*;

        /// Given one to five panes, when evenly arranged, then earlier panes receive rounding remainders.
        #[test]
        fn even_presets_keep_each_panes_geometry() {
            // Given
            let horizontal: &[&[(u32, i32)]] = &[
                &[(120, 0)],
                &[(60, 0), (59, 61)],
                &[(40, 0), (39, 41), (39, 81)],
                &[(30, 0), (29, 31), (29, 61), (29, 91)],
                &[(24, 0), (23, 25), (23, 49), (23, 73), (23, 97)],
            ];
            let vertical: &[&[(u32, i32)]] = &[
                &[(40, 0)],
                &[(20, 0), (19, 21)],
                &[(13, 0), (13, 14), (12, 28)],
                &[(10, 0), (9, 11), (9, 21), (9, 31)],
                &[(8, 0), (7, 9), (7, 17), (7, 25), (7, 33)],
            ];
            for (kind, cases) in
                [(LayoutCellKind::LAYOUT_LEFTRIGHT, horizontal), (LayoutCellKind::LAYOUT_TOPBOTTOM, vertical)]
            {
                for (index, expected) in cases
                    .iter()
                    .enumerate()
                {
                    let count = index as u32 + 1;
                    let (mut window, cells, rules) = preset_window(count);
                    // When
                    PresetLayout::arrange_even(&mut window, kind, &cells, count, rules);
                    // Then
                    for (&cell, &(span, offset)) in cells
                        .iter()
                        .zip(*expected)
                    {
                        let geometry = window
                            .layout()
                            .geometry(cell);
                        let actual = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                            (geometry.sx, geometry.xoff, geometry.sy, geometry.yoff)
                        } else {
                            (geometry.sy, geometry.yoff, geometry.sx, geometry.xoff)
                        };
                        let cross = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                            40
                        } else {
                            120
                        };
                        assert_eq!(actual, (span, offset, cross, 0), "count {count}, cell {cell:?}");
                    }
                }
            }
        }

        /// Given one to five panes, when tiled, then the last row and its last pane absorb unused space.
        #[test]
        fn tiled_presets_keep_each_panes_geometry() {
            // Given
            let cases: &[&[(u32, u32, i32, i32)]] = &[
                &[(120, 40, 0, 0)],
                &[(120, 19, 0, 0), (120, 20, 0, 20)],
                &[(59, 19, 0, 0), (60, 19, 60, 0), (120, 20, 0, 20)],
                &[(59, 19, 0, 0), (60, 19, 60, 0), (59, 20, 0, 20), (60, 20, 60, 20)],
                &[(59, 12, 0, 0), (60, 12, 60, 0), (59, 12, 0, 13), (60, 12, 60, 13), (120, 14, 0, 26)],
            ];
            for (index, expected) in cases
                .iter()
                .enumerate()
            {
                let count = index as u32 + 1;
                let (mut window, cells, rules) = preset_window(count);
                // When
                PresetLayout::arrange_tiled(&mut window, &cells, count, 0, rules);
                // Then
                for (&cell, &expected) in cells
                    .iter()
                    .zip(*expected)
                {
                    let geometry = window
                        .layout()
                        .geometry(cell);
                    let actual = (geometry.sx, geometry.sy, geometry.xoff, geometry.yoff);
                    assert_eq!(actual, expected, "count {count}, cell {cell:?}");
                }
            }
        }

        /// Given two to five panes, when main or mirrored-main is selected, then only partition order changes.
        #[test]
        fn main_presets_keep_each_panes_geometry() {
            // Given: select-layout leaves a single pane unchanged, before reaching this arrangement.
            let horizontal: &[&[(u32, i32)]] = &[
                &[(120, 0)],
                &[(60, 0), (59, 61)],
                &[(40, 0), (39, 41), (39, 81)],
                &[(30, 0), (29, 31), (29, 61), (29, 91)],
            ];
            let vertical: &[&[(u32, i32)]] = &[
                &[(40, 0)],
                &[(20, 0), (19, 21)],
                &[(13, 0), (13, 14), (12, 28)],
                &[(10, 0), (9, 11), (9, 21), (9, 31)],
            ];
            for (kind, cases, main, other) in [
                (LayoutCellKind::LAYOUT_TOPBOTTOM, horizontal, 24, 15),
                (LayoutCellKind::LAYOUT_LEFTRIGHT, vertical, 80, 39),
            ] {
                for mirrored in [false, true] {
                    for (index, expected) in cases
                        .iter()
                        .enumerate()
                    {
                        let count = index as u32 + 2;
                        let (mut window, cells, rules) = preset_window(count);
                        // When
                        PresetLayout::arrange_main(
                            &mut window,
                            (kind, mirrored),
                            MainPaneSizes {
                                main,
                                other,
                            },
                            &cells,
                            count,
                            rules,
                        );
                        // Then
                        for (index, &cell) in cells
                            .iter()
                            .enumerate()
                        {
                            let geometry = window
                                .layout()
                                .geometry(cell);
                            let actual = if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                                (geometry.sy, geometry.yoff, geometry.sx, geometry.xoff)
                            } else {
                                (geometry.sx, geometry.xoff, geometry.sy, geometry.yoff)
                            };
                            let expected = if index == 0 {
                                (
                                    main,
                                    if mirrored { other as i32 + 1 } else { 0 },
                                    if kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
                                        120
                                    } else {
                                        40
                                    },
                                    0,
                                )
                            } else {
                                let (cross, offset) = expected[index - 1];
                                (other, if mirrored { 0 } else { main as i32 + 1 }, cross, offset)
                            };
                            assert_eq!(actual, expected, "count {count}, mirrored {mirrored}, cell {cell:?}");
                        }
                    }
                }
            }
        }
    }
}
