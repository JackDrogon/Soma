use super::tree_model::TreeModel;
use super::{ModeTreeHelp, TreeDraw};
use crate::emulator::writer_borrow::WriterBorrow;
use crate::format::FormatDrawInputs;
use crate::format::box_drawing::BoxDrawing;
use crate::format::format_draw;
use crate::kernel::border::BoxLines;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::geometry::{Point, Size};
use crate::platform::command_words::template_replace;
use std::ffi::CStr;

static MODE_TREE_HELP_START: [&CStr; 20] = [
    c"#[fg=themelightgrey]      Up, k #[#{E:tree-mode-border-style},acs]x#[default] Move cursor up",
    c"#[fg=themelightgrey]    Down, j #[#{E:tree-mode-border-style},acs]x#[default] Move cursor down",
    c"#[fg=themelightgrey]          g #[#{E:tree-mode-border-style},acs]x#[default] Go to top",
    c"#[fg=themelightgrey]          G #[#{E:tree-mode-border-style},acs]x#[default] Go to bottom",
    c"#[fg=themelightgrey] PPage, C-b #[#{E:tree-mode-border-style},acs]x#[default] Page up",
    c"#[fg=themelightgrey] NPage, C-f #[#{E:tree-mode-border-style},acs]x#[default] Page down",
    c"#[fg=themelightgrey]    Left, h #[#{E:tree-mode-border-style},acs]x#[default] Collapse %1",
    c"#[fg=themelightgrey]   Right, l #[#{E:tree-mode-border-style},acs]x#[default] Expand %1",
    c"#[fg=themelightgrey]        M-- #[#{E:tree-mode-border-style},acs]x#[default] Collapse all %1s",
    c"#[fg=themelightgrey]        M-+ #[#{E:tree-mode-border-style},acs]x#[default] Expand all %1s",
    c"#[fg=themelightgrey]          t #[#{E:tree-mode-border-style},acs]x#[default] Toggle %1 tag",
    c"#[fg=themelightgrey]          T #[#{E:tree-mode-border-style},acs]x#[default] Untag all %1s",
    c"#[fg=themelightgrey]        C-t #[#{E:tree-mode-border-style},acs]x#[default] Tag all %1s",
    c"#[fg=themelightgrey]        C-s #[#{E:tree-mode-border-style},acs]x#[default] Search forward",
    c"#[fg=themelightgrey]          n #[#{E:tree-mode-border-style},acs]x#[default] Repeat search forward",
    c"#[fg=themelightgrey]          N #[#{E:tree-mode-border-style},acs]x#[default] Repeat search backward",
    c"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Filter %1s",
    c"#[fg=themelightgrey]          O #[#{E:tree-mode-border-style},acs]x#[default] Change sort order",
    c"#[fg=themelightgrey]          r #[#{E:tree-mode-border-style},acs]x#[default] Reverse sort order",
    c"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle preview",
];
static MODE_TREE_HELP_END: &CStr =
    c"#[fg=themelightgrey]  q, Escape #[#{E:tree-mode-border-style},acs]x#[default] Exit mode";
pub const MODE_TREE_HELP_DEFAULT_WIDTH: u32 = 39;
/// The help overlay and its mode-specific additions.
/// Borrows the tree without retaining a state borrow across format callbacks;
/// carries the help-drawing responsibilities of tmux's `struct mode_tree_data`.
pub struct TreeHelp<'a> {
    tree: &'a TreeModel,
}

/// Centered help geometry and mode-specific text, resolved after the help request returns.
pub(super) struct TreeHelpLayout {
    help: ModeTreeHelp,
    origin: Point,
    size: Size,
}

impl<'a> TreeHelp<'a> {
    /// Creates a help view whose lifetime is limited to the borrowed presentation model.
    pub fn new(tree: &'a TreeModel) -> Self {
        Self {
            tree,
        }
    }
    /// Clears and draws one expanded, clipped help row after format preparation has ended.
    fn draw_line(
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        draw: &mut TreeDraw<'_>,
        line: &[u8],
        position: Point,
        width: u32,
    ) {
        draw.write(writer, |writer| {
            writer.cursor_move(Some(position.x), Some(position.y), false);
            writer.clear_character(width, GRID_DEFAULT_CELL.background);
            writer.cursor_move(Some(position.x), Some(position.y), false);
            format_draw(inputs, writer, &GRID_DEFAULT_CELL, width, line, None, false);
        });
    }
    /// Measures current screen geometry after the caller has resolved mode help.
    /// Missing mode help uses shared navigation; a box that cannot fit is omitted.
    pub(super) fn prepare_layout(&self, help: Option<ModeTreeHelp>) -> Option<TreeHelpLayout> {
        let help = help.unwrap_or(ModeTreeHelp {
            width: MODE_TREE_HELP_DEFAULT_WIDTH,
            item: b"item",
            lines: &[],
        });
        let width = help
            .width
            .max(MODE_TREE_HELP_DEFAULT_WIDTH);
        let box_w = width + 2;
        let mode_rows = help
            .lines
            .len();
        let box_h = (MODE_TREE_HELP_START.len() + mode_rows + 1) as u32 + 2;
        let size = self
            .tree
            .with_screen(|screen| {
                let grid = screen.grid();
                Size {
                    width: grid.width(),
                    height: grid.height(),
                }
            });
        let (sx, sy) = (size.width, size.height);
        if sx < box_w || sy < box_h {
            return None;
        }
        let x = (sx - box_w) / 2;
        let y = (sy - box_h) / 2;
        Some(TreeHelpLayout {
            help,
            origin: Point {
                x,
                y,
            },
            size: Size {
                width: box_w,
                height: box_h,
            },
        })
    }

    /// Enables help; the caller performs the redraw in its own behaviour phase.
    pub fn display_help(&self) {
        self.tree
            .borrow_mut()
            .set_help(1);
    }
}

impl TreeHelpLayout {
    /// Draws the measured border using a style prepared only after the help box fits.
    pub(super) fn draw_border(
        &self,
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        draw: &mut TreeDraw<'_>,
        cell: &Cell,
    ) {
        let Point {
            x,
            y,
        } = self.origin;
        draw.write(writer, |writer| {
            writer.cursor_move(Some(x), Some(y), false);
            BoxDrawing::draw_box(
                inputs,
                writer,
                self.size
                    .width,
                self.size
                    .height,
                BoxLines::BOX_LINES_DEFAULT,
                Some(cell),
                None,
            );
        });
    }

    /// Shared keys, mode-specific keys and the exit hint, with noun substitution but no expansion.
    pub(super) fn lines(&self) -> impl Iterator<Item = (Point, Vec<u8>)> + '_ {
        let lines = MODE_TREE_HELP_START
            .iter()
            .map(|line| line.to_bytes())
            .chain(
                self.help
                    .lines
                    .iter()
                    .copied(),
            )
            .chain(std::iter::once(MODE_TREE_HELP_END.to_bytes()));
        (self
            .origin
            .y
            + 1..)
            .zip(lines)
            .map(|(y, line)| {
                (
                    Point {
                        x: self
                            .origin
                            .x
                            + 1,
                        y,
                    },
                    template_replace(
                        line,
                        self.help
                            .item,
                        1,
                    ),
                )
            })
    }

    /// Writes one expanded help line within this box's interior.
    pub(super) fn draw_line(
        &self,
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        draw: &mut TreeDraw<'_>,
        line: &[u8],
        position: Point,
    ) {
        TreeHelp::draw_line(
            writer,
            inputs,
            draw,
            line,
            position,
            self.size
                .width
                - 2,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support;
    use super::*;
    use crate::config::options::OptionOwner;
    use crate::format::{FormatFlags, FormatTag, FormatTree};
    use crate::kernel::model_key::PaneKey;

    mod rendering {
        use super::*;
        use crate::emulator::grid::GridStringFlags;
        use crate::emulator::test_support::screen_write::ScreenOptions;
        use crate::kernel::slots::GenerationalKey;

        /// Shared help keeps its centered geometry, navigation order and exit row.
        #[test]
        fn shared_help_matches_the_layout_golden() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let tree = test_support::tree();
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 45, 25, 0));
            let mut draw = TreeDraw::new(tree.model());
            tree.draw_help(ui, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow, &mut draw);
            ui.with_writer(|borrow| draw.write(borrow, |writer| writer.finish()));
            let expected: &[&[u8]] = &[
                b"      Up, k x Move cursor up",
                b"    Down, j x Move cursor down",
                b"          g x Go to top",
                b"          G x Go to bottom",
                b" PPage, C-b x Page up",
                b" NPage, C-f x Page down",
                b"    Left, h x Collapse item",
                b"   Right, l x Expand item",
                b"        M-- x Collapse all items",
                b"        M-+ x Expand all items",
                b"          t x Toggle item tag",
                b"          T x Untag all items",
                b"        C-t x Tag all items",
                b"        C-s x Search forward",
                b"          n x Repeat search forward",
                b"          N x Repeat search backward",
                b"          f x Filter items",
                b"          O x Change sort order",
                b"          r x Reverse sort order",
                b"          v x Toggle preview",
                b"  q, Escape x Exit mode",
            ];
            tree.with_screen_mut(|screen| {
                for (row, expected) in expected
                    .iter()
                    .enumerate()
                {
                    let actual = screen
                        .grid()
                        .string_cells(3, row as u32 + 2, 39, None, GridStringFlags::empty(), None);
                    assert_eq!(actual.trim_ascii_end(), *expected, "help row {row}");
                }
                screen.free();
            });
        }

        /// Given a help template and a mode noun, when drawn, then substitution and clipping preserve bytes.
        #[test]
        fn help_lines_substitute_the_mode_noun_before_clipping() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let tree = test_support::tree();
            let screen = tree.screen();
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 20, 2, 0));
            let mut formats =
                FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
            let mut draw = TreeDraw::new(tree.model());
            // When
            let replaced = template_replace(b"Choose %1s", b"pane", 1);
            let expanded = formats.expand(&replaced);
            ui.with_writer(|borrow| {
                TreeHelp::draw_line(
                    borrow,
                    &FormatDrawInputs {
                        style_links: core
                            .format_borrow()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    &mut draw,
                    &expanded,
                    Point {
                        x: 2,
                        y: 1,
                    },
                    10,
                )
            });
            ui.with_writer(|borrow| draw.write(borrow, |writer| writer.finish()));
            // Then
            let mut screen = screen.borrow_mut();
            let screen = screen
                .as_deref_mut()
                .unwrap();
            let bytes = screen
                .grid()
                .string_cells(2, 1, 10, None, GridStringFlags::empty(), None);
            assert_eq!(bytes, b"Choose pan", "help text must be substituted before clipping");
            screen.free();
        }
    }
}
