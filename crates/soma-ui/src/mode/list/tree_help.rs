use std::iter;

use soma_emulator::writer_borrow::WriterBorrow;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_kernel::border::BoxLines;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::geometry::{Point, Size};
use soma_platform::command_words::template_replace;

use super::tree_draw::TreeDraw;
use super::tree_mode::ModeTreeHelp;
use super::tree_model::TreeModel;
use crate::box_drawing::BoxDrawing;

static MODE_TREE_HELP_START: [&str; 20] = [
    "#[fg=themelightgrey]      Up, k #[#{E:tree-mode-border-style},acs]x#[default] Move cursor up",
    "#[fg=themelightgrey]    Down, j #[#{E:tree-mode-border-style},acs]x#[default] Move cursor down",
    "#[fg=themelightgrey]          g #[#{E:tree-mode-border-style},acs]x#[default] Go to top",
    "#[fg=themelightgrey]          G #[#{E:tree-mode-border-style},acs]x#[default] Go to bottom",
    "#[fg=themelightgrey] PPage, C-b #[#{E:tree-mode-border-style},acs]x#[default] Page up",
    "#[fg=themelightgrey] NPage, C-f #[#{E:tree-mode-border-style},acs]x#[default] Page down",
    "#[fg=themelightgrey]    Left, h #[#{E:tree-mode-border-style},acs]x#[default] Collapse %1",
    "#[fg=themelightgrey]   Right, l #[#{E:tree-mode-border-style},acs]x#[default] Expand %1",
    "#[fg=themelightgrey]        M-- #[#{E:tree-mode-border-style},acs]x#[default] Collapse all %1s",
    "#[fg=themelightgrey]        M-+ #[#{E:tree-mode-border-style},acs]x#[default] Expand all %1s",
    "#[fg=themelightgrey]          t #[#{E:tree-mode-border-style},acs]x#[default] Toggle %1 tag",
    "#[fg=themelightgrey]          T #[#{E:tree-mode-border-style},acs]x#[default] Untag all %1s",
    "#[fg=themelightgrey]        C-t #[#{E:tree-mode-border-style},acs]x#[default] Tag all %1s",
    "#[fg=themelightgrey]        C-s #[#{E:tree-mode-border-style},acs]x#[default] Search forward",
    "#[fg=themelightgrey]          n #[#{E:tree-mode-border-style},acs]x#[default] Repeat search forward",
    "#[fg=themelightgrey]          N #[#{E:tree-mode-border-style},acs]x#[default] Repeat search backward",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Filter %1s",
    "#[fg=themelightgrey]          O #[#{E:tree-mode-border-style},acs]x#[default] Change sort order",
    "#[fg=themelightgrey]          r #[#{E:tree-mode-border-style},acs]x#[default] Reverse sort order",
    "#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle preview",
];
static MODE_TREE_HELP_END: &str =
    "#[fg=themelightgrey]  q, Escape #[#{E:tree-mode-border-style},acs]x#[default] Exit mode";
/// Minimum help text width in terminal cells, excluding the two border columns.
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
            .map(|line| line.as_bytes())
            .chain(
                self.help
                    .lines
                    .iter()
                    .copied(),
            )
            .chain(iter::once(MODE_TREE_HELP_END.as_bytes()));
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
    use soma_config::options::option_owner::OptionOwner;
    use soma_format::format_tree::{FormatFlags, FormatTree};
    use soma_format::jobs::cache_identity::FormatTag;

    use super::super::test_fixtures;
    use super::*;
    use crate::test_fixtures::issued_pane;

    mod rendering {
        use soma_emulator::grid::grid::GridStringFlags;

        use super::*;
        use crate::test_fixtures::ScreenOptions;

        /// Shared help keeps its centered geometry, navigation order and exit row.
        #[test]
        fn shared_help_matches_the_layout_golden() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let tree = test_fixtures::tree();
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 45, 25, 0));
            let mut draw = TreeDraw::new(tree.model());
            tree.draw_help(ui, issued_pane(), OptionOwner::GlobalWindow, &mut draw);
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
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let tree = test_fixtures::tree();
            let screen = tree.screen();
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 20, 2, 0));
            let mut formats = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
            let mut draw = TreeDraw::new(tree.model());
            // When
            let replaced = template_replace(b"Choose %1s", b"pane", 1);
            let expanded = formats.expand(&replaced);
            ui.with_writer(|borrow| {
                TreeHelp::draw_line(
                    borrow,
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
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
