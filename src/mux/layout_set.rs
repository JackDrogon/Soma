use crate::app::core::CoreState;
use crate::mux::model::{LayoutNodeKey, WindowKey};
use crate::platform::bytes::c_string_bytes;

use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::mux::layout::{LayoutResizeRules, layout_changed, layout_fix_panes, layout_print_tree};
pub use crate::mux::window::LayoutCellKind;
use crate::mux::window::MIN_PANE_SIZE;
pub use crate::mux::window::Window;

use crate::events::Events;

use crate::command::arguments::parse_percentage;
#[derive(Copy, Clone)]
struct LayoutSet {
    name: &'static [u8],
    arrange: PresetLayout,
}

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
#[derive(Clone, Copy)]
struct MainPaneSizes {
    main: u32,
    other: u32,
}
// More tiled panes than window columns can make the border count exceed the width.
fn tiled_cell_size(window: u32, count: u32) -> u32 {
    let borders = count - 1;
    let size = window.wrapping_sub(borders) / count;
    size.max(MIN_PANE_SIZE)
}

// A cell size from the wrapped border subtraction above can wrap again here.
fn cells_span(size: u32, count: u32) -> u32 {
    size.wrapping_add(1)
        .wrapping_mul(count)
        .wrapping_sub(1)
}

fn layout_option_percentage(
    core: &CoreState,
    owner: OptionOwner,
    name: &[u8],
    maximum: u32,
    fallback: u32,
) -> u32 {
    let value = option_string(core, owner, name);
    match parse_percentage(&value, 0, maximum as i64, maximum as i64) {
        Ok(value) => value as u32,
        Err(_) => fallback,
    }
}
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
pub(crate) fn preset_layout_index(name: &[u8]) -> Option<usize> {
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
pub fn layout_set_select(core: &CoreState, window_key: WindowKey, mut layout: u32) -> u32 {
    if layout as usize >= LAYOUT_SETS.len() {
        layout = (LAYOUT_SETS.len() - 1) as u32;
    }
    let is_empty = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        if window
            .panes()
            .is_empty()
        {
            window.set_last_layout(Some(layout as usize));
            return true;
        }
        false
    });
    if is_empty {
        return layout;
    }
    let preset = LAYOUT_SETS[layout as usize].arrange;
    let header = match preset {
        PresetLayout::EvenHorizontal | PresetLayout::EvenVertical => c"layout_set_even",
        PresetLayout::MainHorizontal {
            mirrored: false,
        } => c"layout_set_main_h",
        PresetLayout::MainHorizontal {
            mirrored: true,
        } => c"layout_set_main_h_mirrored",
        PresetLayout::MainVertical {
            mirrored: false,
        } => c"layout_set_main_v",
        PresetLayout::MainVertical {
            mirrored: true,
        } => c"layout_set_main_v_mirrored",
        PresetLayout::Tiled => c"layout_set_tiled",
    };
    let (cells, tiled_count, width, height) = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        if let Some(root) = window.layout_root() {
            layout_print_tree(Some(registry), window.layout(), root, header.to_bytes(), 1);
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
        let size = window.size();
        (cells, tiled_count, size.width, size.height)
    });
    if tiled_count <= 1 {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("layout window must be live")
                .set_last_layout(Some(layout as usize))
        });
        return layout;
    }
    let owner = OptionOwner::Window(window_key);
    let rules = LayoutResizeRules::for_window_key(core, window_key);
    let (kind, main_sizes) = match preset {
        PresetLayout::MainHorizontal {
            ..
        } => (
            LayoutCellKind::LAYOUT_TOPBOTTOM,
            Some(main_pane_sizes(core, owner, height - 1, b"main-pane-height", b"other-pane-height", 24)),
        ),
        PresetLayout::MainVertical {
            ..
        } => (
            LayoutCellKind::LAYOUT_LEFTRIGHT,
            Some(main_pane_sizes(core, owner, width - 1, b"main-pane-width", b"other-pane-width", 80)),
        ),
        PresetLayout::EvenHorizontal => (LayoutCellKind::LAYOUT_LEFTRIGHT, None),
        _ => (LayoutCellKind::LAYOUT_TOPBOTTOM, None),
    };
    let max_columns = if matches!(preset, PresetLayout::Tiled) {
        option_number(core, owner, b"tiled-layout-max-columns") as u32
    } else {
        0
    };

    // Commit the arrangement without registry access, pane resizing or callbacks.
    let root = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("layout window must be live");
        match preset {
            PresetLayout::EvenHorizontal | PresetLayout::EvenVertical => {
                PresetLayout::arrange_even(core, window, kind, &cells, tiled_count, rules)
            }
            PresetLayout::MainHorizontal {
                mirrored,
            }
            | PresetLayout::MainVertical {
                mirrored,
            } => {
                let sizes = main_sizes.expect("main layout sizes");
                PresetLayout::arrange_main(core, window, (kind, mirrored), sizes, &cells, tiled_count, rules)
            }
            PresetLayout::Tiled => {
                PresetLayout::arrange_tiled(core, window, &cells, tiled_count, max_columns, rules)
            }
        }
    });

    // Keep the upstream order: pane geometry, debug trace, window size, notification, redraw.
    layout_fix_panes(core, window_key, None);
    let geometry = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("layout window must be live");
        layout_print_tree(Some(registry), window.layout(), root, header.to_bytes(), 1);
        window
            .layout()
            .geometry(root)
    });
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
    Events::new(core).fire(layout_changed(core, window_key));
    crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("layout window must be live")
            .set_last_layout(Some(layout as usize))
    });
    layout
}
pub fn layout_set_next(core: &CoreState, window_key: WindowKey) -> u32 {
    let last_layout = core.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("layout window must be live")
            .last_layout()
    });
    let layout = match last_layout {
        None => 0,
        Some(last) => {
            let next = last + 1;
            if next >= LAYOUT_SETS.len() { 0 } else { next as u32 }
        }
    };
    layout_set_select(core, window_key, layout)
}
pub fn layout_set_previous(core: &CoreState, window_key: WindowKey) -> u32 {
    let last_layout = core.with_registry(|registry| {
        registry
            .window(window_key)
            .expect("layout window must be live")
            .last_layout()
    });
    let layout = match last_layout {
        None | Some(0) => (LAYOUT_SETS.len() - 1) as u32,
        Some(last) => (last - 1) as u32,
    };
    layout_set_select(core, window_key, layout)
}

fn main_pane_sizes(
    core: &CoreState,
    owner: OptionOwner,
    available: u32,
    main_option: &[u8],
    other_option: &[u8],
    fallback: u32,
) -> MainPaneSizes {
    let mut main = layout_option_percentage(core, owner, main_option, available, fallback);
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
    let other = layout_option_percentage(core, owner, other_option, available, 0);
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
    fn arrange_even(
        core: &CoreState,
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
        let root = window.new_arranged_root(core, kind, width, height);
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

    fn arrange_main(
        core: &CoreState,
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
        let root = window.new_arranged_root(core, kind, width, height);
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

    fn arrange_tiled(
        core: &CoreState,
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
        let root = window.new_arranged_root(core, LayoutCellKind::LAYOUT_TOPBOTTOM, width, height);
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
    use {super::*, crate::mux::window::test_support::window_empty};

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
        window.set_size(crate::geometry::Size {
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
        PresetLayout::arrange_even(
            &crate::app::core::test_support::test_core(),
            &mut window,
            LayoutCellKind::LAYOUT_LEFTRIGHT,
            &cells,
            5,
            rules,
        );
        let first = window
            .layout()
            .geometry(cells[0]);
        let last = window
            .layout()
            .geometry(cells[4]);
        assert_eq!((first.sx, last.sx, last.xoff), (24, 23, 97));

        let (mut window, cells, rules) = preset_window(5);
        PresetLayout::arrange_tiled(
            &crate::app::core::test_support::test_core(),
            &mut window,
            &cells,
            5,
            0,
            rules,
        );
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
        PresetLayout::arrange_tiled(
            &crate::app::core::test_support::test_core(),
            &mut window,
            &cells,
            5,
            1,
            rules,
        );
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
                    &crate::app::core::test_support::test_core(),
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
        let key = core.with_registry_mut(|registry| registry.insert_window(Box::new(window_empty())));
        for layout in 0..7 {
            layout_set_select(&core, key, layout);
            assert_eq!(
                core.with_registry(|registry| registry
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
            let key = core.with_registry_mut(|registry| {
                let mut window = window_empty();
                window.set_last_layout(None);
                registry
                    .window_registry_mut()
                    .create_window(Box::new(window))
            });
            assert_eq!(
                core.with_registry(|registry| registry
                    .window(key)
                    .unwrap()
                    .last_layout()),
                None
            );

            // When / Then
            assert_eq!(layout_set_previous(&core, key), 6, "unknown previous starts at the last preset");
            assert_eq!(layout_set_next(&core, key), 0, "next wraps to the first preset");
            assert_eq!(layout_set_previous(&core, key), 6, "previous wraps to the last preset");
            assert_eq!(layout_set_select(&core, key, u32::MAX), 6, "invalid indexes clamp");
            assert_eq!(
                core.with_registry(|registry| registry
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
                    PresetLayout::arrange_even(
                        &crate::app::core::test_support::test_core(),
                        &mut window,
                        kind,
                        &cells,
                        count,
                        rules,
                    );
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
                PresetLayout::arrange_tiled(
                    &crate::app::core::test_support::test_core(),
                    &mut window,
                    &cells,
                    count,
                    0,
                    rules,
                );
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
                            &crate::app::core::test_support::test_core(),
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
