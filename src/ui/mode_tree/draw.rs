use super::*;
use crate::geometry::{Point, Size};
use crate::terminal::screen_write::WriterState;
use crate::ui::prompt::PromptDrawing;

/// Drawing borrows the facade, never its RefCell across mode callbacks.
pub(crate) struct TreeDraw<'a> {
    tree: &'a ModeTree,
    screen: Rc<RefCell<Option<Box<Screen>>>>,
    writer: WriterState,
}

impl<'a> TreeDraw<'a> {
    pub(super) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
            screen: tree.screen(),
            writer: WriterState::default(),
        }
    }

    /// Keeps pending runs between frames, but lends the screen only to leaf writes.
    pub(crate) fn write<R>(&mut self, core: &CoreState, write: impl FnOnce(&mut ScreenWriter<'_>) -> R) -> R {
        let mut screen = self
            .screen
            .borrow_mut();
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        let mut writer = ScreenWriter::resume(core, screen, mem::take(&mut self.writer));
        let result = write(&mut writer);
        self.writer = writer.into_state();
        result
    }

    pub(crate) fn cursor(&self) -> Point {
        self.tree
            .with_screen(Screen::cursor)
    }

    pub(crate) fn size(&self) -> Size {
        self.tree
            .with_screen(|screen| {
                let grid = screen.grid();
                Size {
                    width: grid.width(),
                    height: grid.height(),
                }
            })
    }

    fn finish(&mut self, core: &CoreState) {
        self.write(core, |writer| writer.finish());
    }

    /// Draws rows, preview and overlays without holding tree state across callbacks.
    pub(crate) fn draw(&mut self, core: &CoreState, pane_key: PaneKey, owner: OptionOwner) {
        let tree = self.tree;
        let state = tree
            .0
            .borrow();
        let items = &state.items;
        let lines = items.lines();
        if lines.is_empty() || state.width == 0 || state.height == 0 {
            return;
        }
        let (width, height) = (state.width, state.height);
        let cursor = &state.cursor;
        let (offset, current) = (cursor.offset(), cursor.current());
        let row_count = lines.len();
        let mut alignments = vec![0; items.max_depth() as usize + 1];
        let mut key_width = 0;
        for line in lines {
            let item = state.item(line.item);
            if item.key != Key::NONE {
                key_width = key_width.max(item.keylen + 3);
            }
            if item.align != Align::Default {
                let name = &item.name;
                let alignment = &mut alignments[line.depth as usize];
                *alignment = (*alignment).max(name.len());
            }
        }
        drop(state);
        let mut selected_cell = GRID_DEFAULT_CELL;
        selected_cell.apply_style(core.options(owner), b"tree-mode-selection-style", None);
        let mut border_cell = GRID_DEFAULT_CELL;
        border_cell.apply_style(core.options(owner), b"tree-mode-border-style", None);

        self.write(core, |writer| writer.clear_screen(Colour::Default));
        let mut formats = FormatTree::new_with_defaults(core, None, None, None, None, Some(pane_key));
        let end = row_count.min((offset + height) as usize);
        let mut text = Vec::new();
        for row in offset as usize..end {
            let selected = row as u32 == current;
            let (tagged, detail) = {
                let state = tree
                    .0
                    .borrow();
                let line = state.line(row as u32);
                let item = state.item(line.item);
                let key_text = &item.keystr;
                let key = if item.key != Key::NONE {
                    key_text.as_slice()
                } else {
                    b""
                };
                formats.add(b"mode_tree_key", |out| out.bytes(key));
                formats.add(b"mode_tree_key_width", |out| write!(out, "{key_width}"));
                formats.add(b"mode_tree_selected", |out| write!(out, "{}", i32::from(selected)));
                let parent_last = match (line.depth, item.parent) {
                    (0, _) | (_, None) => false,
                    (_, Some(parent)) => {
                        let parent = state.item(parent);
                        state
                            .line(parent.line)
                            .last
                            != 0
                    }
                };
                let repeat = line
                    .depth
                    .saturating_sub(1);
                formats.add(b"mode_tree_repeat", |out| write!(out, "{repeat}"));
                formats.add(b"mode_tree_branch", |out| write!(out, "{}", i32::from(line.depth != 0)));
                formats.add(b"mode_tree_parent_last", |out| write!(out, "{}", i32::from(parent_last)));
                let children = &item.children;
                let has_children = i32::from(!children.is_empty());
                formats.add(b"mode_tree_has_children", |out| write!(out, "{has_children}"));
                formats.add(b"mode_tree_last", |out| write!(out, "{}", line.last));
                formats.add(b"mode_tree_expanded", |out| write!(out, "{}", u8::from(item.expanded)));
                formats.add(b"mode_tree_flat", |out| write!(out, "{}", line.flat));
                let name = &item.name;
                let detail = item
                    .text
                    .clone();
                text.clear();
                if item.align != Align::Default {
                    text.resize(alignments[line.depth as usize] - name.len(), b' ');
                }
                text.extend_from_slice(name);
                if item.tagged {
                    text.push(b'*');
                }
                if detail.is_some() {
                    text.extend_from_slice(b"#[fg=themelightgrey]: #[default]");
                }
                (item.tagged, detail)
            };
            let prefix = formats.expand(MODE_TREE_PREFIX_FORMAT.to_bytes());
            let prefix_width = format_width(core.utf8(), &prefix).min(width);
            let remaining = width - prefix_width;
            let used = prefix_width + format_width(core.utf8(), &text).min(remaining);
            let y = row as u32 - offset;
            let mut cell = if selected { selected_cell } else { GRID_DEFAULT_CELL };
            if tagged {
                cell.foreground = Colour::Theme(ThemeColour::Cyan);
            }
            self.write(core, |writer| {
                writer.cursor_move(Some(0), Some(y), false);
                writer.clear_end_of_line(if selected { cell.background } else { Colour::Default });
                let prefix_cell = if selected { cell } else { GRID_DEFAULT_CELL };
                format_draw(writer, &prefix_cell, prefix_width, &prefix, None, selected);
                if remaining == 0 {
                    return;
                }
                writer.cursor_move(Some(prefix_width), Some(y), false);
                format_draw(writer, &cell, remaining, &text, None, selected);
                if let Some(detail) = detail
                    && used < width
                {
                    writer.cursor_move(Some(used), Some(y), false);
                    format_draw(writer, &cell, width - used, &detail, None, selected);
                }
            });
        }

        let screen_height = self
            .size()
            .height;
        let preview_rows = screen_height.wrapping_sub(height);
        // Big preview can reserve more list rows than fit in a tiny pane, as in C.
        if screen_height > 4 && height >= 2 && preview_rows > 4 && width > 4 {
            let preview = {
                let state = tree
                    .0
                    .borrow();
                if state.preview == ModeTreePreviewMode::Off {
                    None
                } else {
                    let selected = state
                        .cursor
                        .current();
                    let line = state.line(selected);
                    let mut item = state.item(line.item);
                    if item.draw_as_parent {
                        item = state.item(
                            item.parent
                                .expect("preview child has no parent"),
                        );
                    }
                    let name = &item.name;
                    let mut title = Vec::with_capacity(name.len() + 48);
                    title.push(b' ');
                    title.extend_from_slice(name);
                    let sort = &state.sort_crit;
                    if !sort
                        .order_seq
                        .is_empty()
                    {
                        title.extend_from_slice(b" (sort: ");
                        let order_name = sort
                            .order
                            .name()
                            .expect("tree sort order");
                        title.extend_from_slice(order_name.to_bytes());
                        if sort.reversed != 0 {
                            title.extend_from_slice(b", reversed");
                        }
                        title.push(b')');
                        if let Some(view) = &state.view_name {
                            title.extend_from_slice(b" (view: ");
                            title.extend_from_slice(view);
                            title.push(b')');
                        }
                    }
                    let search = &state.search;
                    let filter: &[u8] = if search.no_matches() { b"no matches" } else { b"active" };
                    Some((
                        title,
                        search
                            .filter()
                            .is_some(),
                        filter,
                        item.itemdata
                            .clone(),
                    ))
                }
            };
            if let Some((title, filtered, filter, item)) = preview {
                self.write(core, |writer| {
                    writer.cursor_move(Some(0), Some(height), false);
                    writer.draw_box(width, preview_rows, BoxLines::BOX_LINES_DEFAULT, Some(&border_cell), None);
                    if (width - 2) as usize >= title.len() {
                        writer.cursor_move(Some(1), Some(height), false);
                        writer.puts(&border_cell, |out| out.bytes(&title));
                        if filtered && (width - 2) as usize >= title.len() + 10 + filter.len() + 2 {
                            writer.puts(&border_cell, |out| {
                                out.bytes(b" (filter: ");
                                out.bytes(filter);
                                out.bytes(b") ");
                            });
                        } else {
                            writer.puts(&border_cell, |out| out.bytes(b" "));
                        }
                    }
                    writer.cursor_move(Some(2), Some(height + 1), false);
                });
                tree.with_mode(core, |context, callbacks| {
                    (callbacks.draw)(context, tree, item, self, width - 4, preview_rows - 2)
                });
            }
        }
        if tree
            .0
            .borrow()
            .help
            != 0
        {
            TreeHelp::new(tree).draw_help(core, pane_key, owner, self);
        }
        let (prompt, top, cursor_y) = {
            let state = tree
                .0
                .borrow();
            let cursor = &state.cursor;
            (
                state
                    .prompt
                    .clone(),
                state.prompt_top != 0,
                cursor.current() - cursor.offset(),
            )
        };
        if let Some(prompt) = prompt {
            let prompt = prompt
                .borrow()
                .drawing(core.utf8());
            let cursor_x = self.draw_prompt(core, &prompt, top);
            if let Some(cursor_x) = cursor_x {
                tree.0
                    .borrow_mut()
                    .prompt_cx = cursor_x;
            }
        } else {
            self.write(core, |writer| {
                writer
                    .screen_mut()
                    .remove_mode(ScreenMode::CURSOR);
                writer.cursor_move(Some(0), Some(cursor_y), false);
            });
        }
        self.finish(core);
    }

    fn draw_prompt(&mut self, core: &CoreState, prompt: &PromptDrawing<'_>, top: bool) -> Option<u32> {
        let size = self.size();
        let (width, height) = (size.width, size.height);
        if width == 0 || height == 0 {
            return None;
        }
        let row = if top { 0 } else { height - 1 };
        let mut layout = PromptDrawContext {
            cursor_x: 0,
            area_x: 0,
            area_width: width,
            prompt_line: row,
        };
        self.write(core, |writer| {
            writer
                .screen_mut()
                .insert_mode(ScreenMode::CURSOR)
        });
        let prepared = prompt.prepare(core, &layout);
        self.write(core, |writer| {
            prompt.draw_prepared(writer, &mut layout, prepared);
            writer.cursor_move(Some(layout.cursor_x), Some(row), false);
        });
        Some(layout.cursor_x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::Cell;

    /// Given one screen, when two frames write pending text, then each frame releases it without losing the run.
    #[test]
    fn writes_release_the_screen_between_frames() {
        // Given
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_time();
        let runtime = builder
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
        let core = options.core();
        let tree = test_support::tree();
        let screen = tree.screen();
        tree.with_screen_mut(|screen| screen.init(core, 10, 2, 0));
        let mut draw = TreeDraw::new(&tree);

        // When / Then
        draw.write(core, |writer| writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"ab")));
        assert!(
            screen
                .try_borrow_mut()
                .is_ok(),
            "a completed frame still owns the screen"
        );
        draw.write(core, |writer| writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"c")));
        draw.finish(core);

        // Then
        let screen = screen.borrow();
        let screen = screen
            .as_deref()
            .unwrap();
        for (column, byte) in b"abc"
            .iter()
            .enumerate()
        {
            assert_eq!(
                screen
                    .grid()
                    .cell(column as u32, 0)
                    .character
                    .as_bytes(),
                &[*byte]
            );
        }
        assert_eq!(
            screen.cursor(),
            Point {
                x: 3,
                y: 0
            }
        );
    }

    mod rendering {
        use super::*;
        use crate::runtime::slots::GenerationalKey;

        /// Given an empty or zero-sized viewport, when drawn, then existing screen content is untouched.
        #[test]
        fn empty_and_zero_sized_views_keep_the_screen() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            for (has_row, width, height) in [(false, 8, 2), (true, 0, 2), (true, 8, 0)] {
                let tree = test_support::tree();
                if has_row {
                    let row = tree.add(None, TreeItem::None, 1, b"row", None, true);
                    tree.build_lines(core, &[row], 0);
                }
                {
                    let mut state = tree
                        .0
                        .borrow_mut();
                    state.width = width;
                    state.height = height;
                    state
                        .screen
                        .borrow_mut()
                        .as_deref_mut()
                        .unwrap()
                        .init(core, 8, 2, 0);
                    state
                        .screen
                        .borrow_mut()
                        .as_deref_mut()
                        .unwrap()
                        .grid_mut()
                        .set_cell(
                            0,
                            0,
                            &Cell {
                                character: crate::terminal::utf8::Utf8Char::from_byte(b'x'),
                                ..Cell::default()
                            },
                        );
                }

                // When
                TreeDraw::new(&tree).draw(core, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);

                // Then
                let state = tree
                    .0
                    .borrow();
                let screen = state
                    .screen
                    .borrow();
                let screen = screen
                    .as_deref()
                    .unwrap();
                let cell = screen
                    .grid()
                    .cell(0, 0);
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    b"x",
                    "row={has_row}, size={width}x{height}"
                );
            }
        }

        /// Given a tagged row with detail text, when drawn, then both the marker and detail survive rendering.
        #[test]
        fn tagged_rows_keep_their_marker_and_detail() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            {
                let mut options = core
                    .global_window_options()
                    .borrow_mut();
                for name in [b"tree-mode-selection-style".as_slice(), b"tree-mode-border-style"] {
                    options.set_default(core, crate::config::options::OptionDef::find(name).unwrap());
                }
            }
            let tree = test_support::tree();
            let row = tree.add(None, TreeItem::None, 1, b"alpha", Some(b"detail"), true);
            tree.build_lines(core, &[row], 0);
            {
                let mut state = tree
                    .0
                    .borrow_mut();
                state.width = 30;
                state.height = 3;
                state
                    .screen
                    .borrow_mut()
                    .as_deref_mut()
                    .unwrap()
                    .init(core, 30, 3, 0);
                state
                    .item_mut(row)
                    .tagged = true;
            }
            // When
            TreeDraw::new(&tree).draw(core, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);
            // Then
            let state = tree
                .0
                .borrow_mut();
            let mut screen = state
                .screen
                .borrow_mut();
            let screen = screen
                .as_deref_mut()
                .unwrap();
            let bytes = screen
                .grid()
                .string_cells(0, 0, 30, None, crate::terminal::grid::GridStringFlags::empty(), None);
            assert!(
                bytes
                    .windows(6)
                    .any(|text| text == b"alpha*"),
                "row bytes: {bytes:?}"
            );
            assert!(
                bytes
                    .windows(6)
                    .any(|text| text == b"detail"),
                "row bytes: {bytes:?}"
            );
            assert!(
                !screen
                    .mode()
                    .contains(ScreenMode::CURSOR),
                "the list hides the terminal cursor"
            );
            screen.free();
        }
    }
}
