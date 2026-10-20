use crate::kernel::border::PaneBorderLines;
use crate::kernel::geometry::Rect;
use crate::kernel::model_key::PaneKey;
use crate::mux::MuxBorrow;
use crate::mux::window::ScrollbarPosition;
use crate::mux::window::appearance::pane_border_lines;
use smallvec::{SmallVec, smallvec};

/// Non-owning visible cell span matching tmux's `struct visible_range`.
/// `px` is the first terminal column and `nx` is its cell count; zero counts are allowed.
#[derive(Copy, Clone)]
pub struct VisibleRange {
    pub px: u32,
    pub nx: u32,
}

/// Whether `position_x` lies in any nonempty visible range.
pub fn window_position_is_visible(ranges: &[VisibleRange], position_x: u32) -> bool {
    ranges
        .iter()
        .any(|range| range.nx != 0 && position_x >= range.px && position_x < range.px + range.nx)
}

/// Subtracts a half-open covered span, retaining left/right fragments in column order.
fn remove_visible_columns(ranges: &mut SmallVec<[VisibleRange; 2]>, position_x: i32, width: u32) {
    if width == 0 {
        return;
    }
    let right = position_x + width as i32;
    let mut index = 0;
    while index < ranges.len() {
        let range = &mut ranges[index];
        let start = range.px as i32;
        let end = start + range.nx as i32;
        if range.nx == 0 || right <= start || position_x >= end {
            index += 1;
            continue;
        }
        if position_x <= start {
            range.px = right.min(end) as u32;
            range.nx = (end - range.px as i32) as u32;
        } else {
            range.nx = (position_x - start) as u32;
            if right < end {
                ranges.insert(
                    index + 1,
                    VisibleRange {
                        px: right as u32,
                        nx: (end - right) as u32,
                    },
                );
            }
        }
        index += 1;
    }
}

/// Returns the unobscured parts of a window span in window coordinates.
pub fn window_visible_ranges(
    target: Option<(MuxBorrow<'_>, PaneKey)>,
    menu_area: Option<Rect>,
    mut position_x: i32,
    position_y: i32,
    mut width: u32,
) -> SmallVec<[VisibleRange; 2]> {
    if position_y < 0 || width == 0 {
        return SmallVec::new();
    }
    if position_x < 0 {
        // A negative pane offset clips the visible range from the left.
        let clipped_width = (-position_x) as u32;
        if clipped_width >= width {
            return SmallVec::new();
        }
        width -= clipped_width;
        position_x = 0;
    }
    let Some((input, base_pane)) = target else {
        return smallvec![VisibleRange {
            px: position_x as u32,
            nx: width,
        }];
    };
    let (window_key, window_width, window_height, mut z_index, active_hides) = {
        let registry = input
            .mux()
            .borrow_registry();
        let pane = registry
            .pane(base_pane)
            .expect("visible pane must be registered");
        let key = pane
            .window_key()
            .expect("visible pane must have a window");
        let window = registry
            .window_storage(key)
            .expect("visible window must be registered");
        let size = window.size();
        (
            key,
            size.width,
            size.height,
            window
                .z_order_keys()
                .count(),
            window
                .active_key()
                .is_some_and(|active| {
                    let pane = registry
                        .pane(active)
                        .expect("active pane must be registered");
                    pane.scrollbar_mode()
                        .hides
                }),
        )
    };
    if position_y as u32 >= window_height || position_x as u32 >= window_width {
        return SmallVec::new();
    }
    // `position_x` was clamped to `[0, sx)`.
    if position_x as u32 + width > window_width {
        width = window_width - position_x as u32;
    }
    let mut ranges = smallvec![VisibleRange {
        px: position_x as u32,
        nx: width,
    }];
    // A window menu is above every pane, including floating panes.
    if let Some(Rect {
        origin,
        size,
    }) = menu_area
        && position_y as u32 >= origin.y
        && (position_y as u32 - origin.y) < size.height
    {
        remove_visible_columns(&mut ranges, origin.x as i32, size.width);
    }
    let mut found_base_pane = false;
    while z_index != 0 {
        z_index -= 1;
        let (pane_key, geometry, floating, visible, scrollbar_position, scrollbar_width) = {
            let registry = input
                .mux()
                .borrow_registry();
            let window = registry
                .window_storage(window_key)
                .expect("visible window must be registered");
            let key = window.z_order()[z_index];
            let pane = registry
                .pane(key)
                .expect("visible pane must be registered");
            let reserves_scrollbar = pane.reserves_scrollbar(
                window,
                active_hides,
                input
                    .screens()
                    .is_alternate(key),
            );
            let scrollbar_position = if reserves_scrollbar {
                window
                    .scrollbar()
                    .1
            } else {
                ScrollbarPosition::Right
            };
            let scrollbar_width = if reserves_scrollbar {
                pane.scrollbar_style()
                    .scrollbar_width()
                    + pane
                        .scrollbar_style()
                        .scrollbar_pad()
            } else {
                0
            };
            (
                key,
                (pane.position(), pane.size()),
                pane.is_floating(window.layout()),
                pane.is_visible(window),
                scrollbar_position,
                scrollbar_width,
            )
        };
        if pane_key == base_pane {
            found_base_pane = true;
        } else {
            let (position, size) = geometry;
            let (pane_x, pane_y) = (position.x, position.y);
            let (pane_width, pane_height) = (size.width, size.height);
            let borderless = floating
                && pane_border_lines(input.mux(), input.globals(), pane_key) == PaneBorderLines::PANE_LINES_NONE;
            let (top_border, bottom_border) = if borderless {
                (pane_y, pane_y + pane_height as i32 - 1)
            } else {
                let top_border = if pane_y > 0 { pane_y - 1 } else { 0 };
                (top_border, pane_y + pane_height as i32)
            };
            if found_base_pane
                && visible
                && position_y >= top_border
                && position_y <= bottom_border
                && (floating || (position_y != top_border && position_y != bottom_border))
            {
                let (mut left_border, mut right_border) = if borderless {
                    (pane_x, pane_x + pane_width as i32 - 1)
                } else if scrollbar_position == ScrollbarPosition::Left {
                    ((pane_x - 1 - scrollbar_width).max(0), pane_x + pane_width as i32)
                } else {
                    ((pane_x - 1).max(0), pane_x + pane_width as i32 + scrollbar_width)
                };
                left_border = left_border.max(0);
                if right_border < 0 {
                    continue;
                }
                if (borderless && right_border >= window_width as i32)
                    || (!borderless && right_border > window_width as i32)
                {
                    // Entering this block requires `position_x < sx`, so `sx >= 1`.
                    right_border = (window_width - 1) as i32;
                }
                if left_border <= right_border {
                    remove_visible_columns(&mut ranges, left_border, (right_border - left_border + 1) as u32);
                }
            }
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::test_support::input::PaneFixture;

    #[test]
    fn removing_covered_columns_splits_trims_and_empties_ranges() {
        for (start, width, expected) in [
            (3, 0, vec![(2, 8)]),
            (0, 2, vec![(2, 8)]),
            (10, 3, vec![(2, 8)]),
            (0, 5, vec![(5, 5)]),
            (7, 5, vec![(2, 5)]),
            (4, 2, vec![(2, 2), (6, 4)]),
            (0, 20, vec![(10, 0)]),
        ] {
            let mut ranges = smallvec![VisibleRange {
                px: 2,
                nx: 8,
            }];
            remove_visible_columns(&mut ranges, start, width);
            let spans: Vec<_> = ranges
                .iter()
                .map(|range| (range.px, range.nx))
                .collect();
            assert_eq!(spans, expected, "covered={start}+{width}");
        }
        let mut ranges = smallvec![
            VisibleRange {
                px: 0,
                nx: 4,
            },
            VisibleRange {
                px: 6,
                nx: 4,
            },
        ];
        remove_visible_columns(&mut ranges, 2, 6);
        let spans: Vec<_> = ranges
            .iter()
            .map(|range| (range.px, range.nx))
            .collect();
        assert_eq!(spans, [(0, 2), (8, 2)]);
    }

    fn display_menu(fixture: &PaneFixture) {
        use crate::kernel::border::BoxLines;
        use crate::kernel::geometry::Point;
        use crate::server::window_menu::display_menu as menu_display;
        use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

        let core = fixture.core();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        menu_display(
            core.server_borrow(),
            Menu::new(
                core.mux_borrow()
                    .widths(),
                b"menu",
            ),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point {
                    x: 6,
                    y: 1,
                },
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn visible_ranges_exclude_menu_columns_only_on_covered_rows() {
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        display_menu(&fixture);
        let input = core.mux_borrow();
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let menu_area = core
            .ui_borrow()
            .with_window_ui(window, |ui| ui.menu_area())
            .flatten();

        for row in 0..5 {
            let ranges = window_visible_ranges(Some((input, fixture.pane())), menu_area, 0, row, 20);
            let spans: Vec<_> = ranges
                .iter()
                .map(|range| (range.px, range.nx))
                .collect();
            if (1..3).contains(&row) {
                assert_eq!(spans, [(0, 6), (14, 6)]);
            } else {
                assert_eq!(spans, [(0, 20)]);
            }
        }
    }

    #[test]
    fn borrowed_input_reads_latest_menu_and_border_policy() {
        use crate::kernel::geometry::{Point, Size};
        use crate::mux::spawn::SpawnFlags;
        use crate::server::layout_fix::resize_pane;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let input = core.mux_borrow();
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let spans = |row| {
            let menu_area = core
                .ui_borrow()
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten();
            window_visible_ranges(Some((input, fixture.pane())), menu_area, 0, row, 20)
                .iter()
                .map(|range| (range.px, range.nx))
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(1), [(0, 20)]);
        display_menu(&fixture);
        assert_eq!(spans(1), [(0, 6), (14, 6)]);
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        crate::ui::overlay::menu::take_menu(core.ui_borrow(), window);
        assert_eq!(spans(1), [(0, 20)]);

        let floating =
            crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, SpawnFlags::FLOATING);
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            let cell = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .set_floating(cell, true);
            let pane = registry
                .pane_mut(floating)
                .unwrap();
            pane.set_layout_cell(Some(cell));
            pane.set_position(Point {
                x: 3,
                y: 3,
            });
        });
        resize_pane(
            core.server_borrow(),
            floating,
            Size {
                width: 4,
                height: 1,
            },
        );
        for (lines, expected) in [
            (PaneBorderLines::PANE_LINES_SINGLE, [(0, 2), (8, 12)]),
            (PaneBorderLines::PANE_LINES_NONE, [(0, 3), (7, 13)]),
            (PaneBorderLines::PANE_LINES_SINGLE, [(0, 2), (8, 12)]),
        ] {
            input.with_registry_mut(|registry| {
                registry
                    .pane_mut(floating)
                    .unwrap()
                    .options_mut()
                    .set_number(b"pane-border-lines", lines.choice());
            });
            assert_eq!(spans(3), expected);
        }
    }

    #[test]
    fn caller_owns_clipped_ranges_without_a_pane() {
        let ranges = window_visible_ranges(None, None, -2, 0, 5);
        assert_eq!(ranges.len(), 1);
        assert_eq!((ranges[0].px, ranges[0].nx), (0, 3));

        assert!(window_visible_ranges(None, None, -5, 0, 5).is_empty());
        assert!(window_visible_ranges(None, None, 0, -1, 5).is_empty());
        assert!(window_visible_ranges(None, None, 0, 0, 0).is_empty());
    }
}
