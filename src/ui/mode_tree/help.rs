use super::*;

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
pub(super) struct TreeHelp<'a> {
    tree: &'a ModeTree,
}

impl<'a> TreeHelp<'a> {
    pub(super) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }
    fn draw_line(
        core: &CoreState,
        draw: &mut TreeDraw<'_>,
        tree: &mut FormatTree,
        line: &[u8],
        item: &[u8],
        position: crate::geometry::Point,
        width: u32,
    ) {
        let replaced = template_replace(line, item, 1);
        let expanded = tree.expand(&replaced);
        draw.write(core, |writer| {
            writer.cursor_move(Some(position.x), Some(position.y), false);
            writer.clear_character(width, GRID_DEFAULT_CELL.background);
            writer.cursor_move(Some(position.x), Some(position.y), false);
            format_draw(writer, &GRID_DEFAULT_CELL, width, &expanded, None, false);
        });
    }
    pub(super) fn draw_help(
        &self,
        core: &CoreState,
        pane_key: PaneKey,
        owner: OptionOwner,
        draw: &mut TreeDraw<'_>,
    ) {
        let help = self
            .tree
            .with_mode(core, |context, callbacks| (callbacks.help)(context, self.tree))
            .flatten()
            .unwrap_or(ModeTreeHelp {
                width: MODE_TREE_HELP_DEFAULT_WIDTH,
                item: b"item",
                lines: &[],
            });
        let width = help
            .width
            .max(MODE_TREE_HELP_DEFAULT_WIDTH);
        let box_w = width + 2;
        let box_h = (MODE_TREE_HELP_START.len()
            + help
                .lines
                .len()
            + 1) as u32
            + 2;
        let size = draw.size();
        let (sx, sy) = (size.width, size.height);
        if sx < box_w || sy < box_h {
            return;
        }
        let x = (sx - box_w) / 2;
        let y = (sy - box_h) / 2;
        let mut box_gc = GRID_DEFAULT_CELL;
        box_gc.apply_style(core.options(owner), b"tree-mode-border-style", None);
        let mut tree = FormatTree::new_with_defaults(core, None, None, None, None, Some(pane_key));
        draw.write(core, |writer| {
            writer.cursor_move(Some(x), Some(y), false);
            writer.draw_box(box_w, box_h, BoxLines::BOX_LINES_DEFAULT, Some(&box_gc), None);
        });
        let mut y = y + 1;
        let x = x + 1;
        for help_line in MODE_TREE_HELP_START {
            Self::draw_line(
                core,
                draw,
                &mut tree,
                help_line.to_bytes(),
                help.item,
                crate::geometry::Point {
                    x,
                    y,
                },
                width,
            );
            y += 1;
        }
        for help_line in help.lines {
            Self::draw_line(
                core,
                draw,
                &mut tree,
                help_line,
                help.item,
                crate::geometry::Point {
                    x,
                    y,
                },
                width,
            );
            y += 1;
        }
        Self::draw_line(
            core,
            draw,
            &mut tree,
            MODE_TREE_HELP_END.to_bytes(),
            help.item,
            crate::geometry::Point {
                x,
                y,
            },
            width,
        );
    }
    pub(super) fn display_help(&self, core: &CoreState) {
        self.tree
            .0
            .borrow_mut()
            .help = 1;
        self.tree
            .draw(core);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{FormatFlags, FormatTag};

    mod rendering {
        use super::*;

        /// Given a help template and a mode noun, when drawn, then substitution and clipping preserve bytes.
        #[test]
        fn help_lines_substitute_the_mode_noun_before_clipping() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let tree = test_support::tree();
            let screen = tree.screen();
            tree.with_screen_mut(|screen| screen.init(core, 20, 2, 0));
            let mut formats = FormatTree::new(core, None, None, FormatTag::None, FormatFlags::empty());
            let mut draw = TreeDraw::new(&tree);
            // When
            TreeHelp::draw_line(
                core,
                &mut draw,
                &mut formats,
                b"Choose %1s",
                b"pane",
                crate::geometry::Point {
                    x: 2,
                    y: 1,
                },
                10,
            );
            draw.write(core, |writer| writer.finish());
            // Then
            let mut screen = screen.borrow_mut();
            let screen = screen
                .as_deref_mut()
                .unwrap();
            let bytes = screen
                .grid()
                .string_cells(2, 1, 10, None, crate::terminal::grid::GridStringFlags::empty(), None);
            assert_eq!(bytes, b"Choose pan", "help text must be substituted before clipping");
            screen.free();
        }
    }
}
