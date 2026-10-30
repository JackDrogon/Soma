use super::tree_model::TreeModel;
use super::{ModeTreePreviewMode, TreeItem};
use crate::emulator::screen::{Screen, ScreenMode};
use crate::emulator::screen_write::ScreenWriter;
use crate::emulator::screen_write::WriterState;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::format::FormatDrawInputs;
use crate::format::box_drawing::BoxDrawing;
use crate::format::{FormatTree, draw::format_width, format_draw};
use crate::kernel::border::BoxLines;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::{Colour, ThemeColour};
use crate::kernel::geometry::{Point, Size};
use crate::kernel::key::Key;
use crate::kernel::style::Align;
use crate::ui::prompt::PromptDrawContext;
use bstr::BString;
use std::cell::RefCell;
use std::mem;
use std::rc::Rc;

pub const MODE_TREE_PREFIX_FORMAT: &str = "#[fg=themelightgrey]#[bg=default]#[noacs]#{p/#{mode_tree_key_width}:#{?#{!=:#{mode_tree_key},},(#{mode_tree_key}),}}#{R:#{?mode_tree_parent_last,    ,#[acs]x#[fg=themelightgrey]#[bg=default]#[noacs]   },#{mode_tree_repeat}}#{?mode_tree_branch,#[acs]#{?mode_tree_last,mq,tq}+#[fg=themelightgrey]#[bg=default]#[noacs] ,}#{?mode_tree_has_children,#{?mode_tree_expanded,#[fg=themered]-#[fg=themelightgrey]#[bg=default]#[noacs] ,#[fg=themegreen]+#[fg=themelightgrey]#[bg=default]#[noacs] },#{?mode_tree_flat,,  }}";

/// A frame's viewport and column widths, measured before styles are resolved.
///
/// Owns the alignment table used by `mode_tree_draw`, but no row snapshots: each row
/// must still be read immediately before expansion, which may re-enter the mode.
pub(super) struct TreeDrawLayout {
    width: u32,
    height: u32,
    offset: u32,
    current: u32,
    row_count: usize,
    /// Maximum name length in bytes at each tree depth, matching tmux's alignment.
    alignments: Vec<usize>,
    key_width: usize,
}

impl TreeDrawLayout {
    /// Returns the measured list viewport width.
    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// Returns the measured list viewport height.
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// Visible indices only; row values must be sampled when each index is reached.
    pub(super) fn rows(&self) -> std::ops::Range<u32> {
        self.offset..(self.row_count as u32).min(self.offset + self.height)
    }
}

/// One row sampled and expanded before the caller prepares its drawing resources.
pub(super) struct TreeDrawRow<'a> {
    row: u32,
    prefix: BString,
    text: &'a [u8],
    tagged: bool,
    detail: Option<BString>,
}

/// Selected payload and available preview size, returned after the border lease ends.
pub(super) struct PreviewRequest {
    pub item: TreeItem,
    pub size: Size,
}

/// Borrows a presentation model and retains pending screen writes between leaf operations.
///
/// Implements `mode_tree_draw` without keeping tree or screen borrows across mode
/// callbacks. The shared screen stays owned by the tree; only writer state is retained.
pub struct TreeDraw<'a> {
    tree: &'a TreeModel,
    screen: Rc<RefCell<Option<Box<Screen>>>>,
    writer: WriterState,
}

impl<'a> TreeDraw<'a> {
    /// Shares the tree's screen with an empty writer state, without clearing or initializing it.
    pub(super) fn new(tree: &'a TreeModel) -> Self {
        Self {
            tree,
            screen: tree.screen(),
            writer: WriterState::default(),
        }
    }

    /// Lends the screen for a leaf write and retains pending runs after the lease ends.
    ///
    /// The closure must not reborrow the mode screen or invoke mode callbacks. Its
    /// result is returned after recovering writer state and releasing the screen borrow.
    pub(crate) fn write<R>(
        &mut self,
        writer: WriterBorrow<'_>,
        write: impl FnOnce(&mut ScreenWriter<'_>) -> R,
    ) -> R {
        let mut screen = self
            .screen
            .borrow_mut();
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        let mut writer = ScreenWriter::resume(writer, screen, mem::take(&mut self.writer));
        let result = write(&mut writer);
        self.writer = writer.into_state();
        result
    }

    /// Reads the mode screen's cursor without flushing pending runs.
    pub(crate) fn cursor(&self) -> Point {
        self.tree
            .with_screen(Screen::cursor)
    }

    /// Reads the full mode screen size, including any rows reserved for the preview.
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

    /// Flushes pending runs after all frame layers have drawn, then releases the screen lease.
    pub(super) fn finish(&mut self, writer: WriterBorrow<'_>) {
        self.write(writer, |writer| writer.finish());
    }

    /// Prepares the viewport and widths from one presentation borrow, before style resolution.
    ///
    /// Returns `None` for an empty list or zero-sized viewport without touching the
    /// screen. This is the preparation phase of `mode_tree_draw`; the tree borrow ends
    /// before style lookup, and rows are not snapshotted here.
    pub(super) fn prepare_layout(&self) -> Option<TreeDrawLayout> {
        let tree = self.tree;
        let state = tree.borrow();
        let items = state.items();
        let lines = items.lines();
        if lines.is_empty() || state.width() == 0 || state.height() == 0 {
            return None;
        }
        let (width, height) = (state.width(), state.height());
        let cursor = state.cursor();
        let (offset, current) = (cursor.offset(), cursor.current());
        let row_count = lines.len();
        let mut alignments = vec![0; items.max_depth() as usize + 1];
        let mut key_width = 0;
        for line in lines {
            let item = state.item(line.item);
            if item.key() != Key::NONE {
                key_width = key_width.max(item.keylen() + 3);
            }
            if item.align() != Align::Default {
                let name = item.name();
                let alignment = &mut alignments[line.depth as usize];
                *alignment = (*alignment).max(name.len());
            }
        }
        Some(TreeDrawLayout {
            width,
            height,
            offset,
            current,
            row_count,
            alignments,
            key_width,
        })
    }

    /// Snapshots one row's prefix defaults and owned detail immediately before format expansion.
    /// Row-preparation phase of `mode_tree_draw()`; reuses the frame text buffer without extra allocation.
    ///
    /// # Panics
    /// Panics if the measured visible row or its depth alignment is no longer present.
    pub(super) fn row_contents<'t>(
        &self,
        formats: &mut FormatTree<'_>,
        row: u32,
        layout: &TreeDrawLayout,
        text: &'t mut Vec<u8>,
    ) -> TreeDrawRow<'t> {
        let state = self
            .tree
            .borrow();
        let line = state.line(row);
        let item = state.item(line.item);
        let key_text = item.keystr();
        let key = if item.key() != Key::NONE {
            key_text.as_slice()
        } else {
            b""
        };
        formats.add(b"mode_tree_key", |out| out.bytes(key));
        let key_width = layout.key_width;
        let selected = row == layout.current;
        formats.add(b"mode_tree_key_width", |out| write!(out, "{key_width}"));
        formats.add(b"mode_tree_selected", |out| write!(out, "{}", i32::from(selected)));
        let parent_last = match (line.depth, item.parent()) {
            (0, _) | (_, None) => false,
            (_, Some(parent)) => {
                let parent = state.item(parent);
                state
                    .line(parent.line())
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
        let children = item.children();
        let has_children = i32::from(!children.is_empty());
        formats.add(b"mode_tree_has_children", |out| write!(out, "{has_children}"));
        formats.add(b"mode_tree_last", |out| write!(out, "{}", line.last));
        formats.add(b"mode_tree_expanded", |out| write!(out, "{}", u8::from(item.expanded())));
        formats.add(b"mode_tree_flat", |out| write!(out, "{}", line.flat));
        let name = item.name();
        let detail = item
            .text()
            .clone();
        text.clear();
        if item.align() != Align::Default {
            text.resize(layout.alignments[line.depth as usize] - name.len(), b' ');
        }
        text.extend_from_slice(name);
        if item.tagged() {
            text.push(b'*');
        }
        if detail.is_some() {
            text.extend_from_slice(b"#[fg=themelightgrey]: #[default]");
        }
        let tagged = item.tagged();
        drop(state);
        let prefix = formats.expand(MODE_TREE_PREFIX_FORMAT.as_bytes());
        TreeDrawRow {
            row,
            prefix,
            text,
            tagged,
            detail,
        }
    }

    /// Writes one expanded row of `mode_tree_draw()` before the next row is read.
    /// Prefix, name and optional detail share the original clipping and selected/tagged style precedence.
    pub(super) fn draw_row(
        &mut self,
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        layout: &TreeDrawLayout,
        selected_cell: Cell,
        contents: TreeDrawRow<'_>,
    ) {
        let TreeDrawRow {
            row,
            prefix,
            text,
            tagged,
            detail,
        } = contents;
        let width = layout.width;
        let selected = row == layout.current;
        let widths = &inputs
            .screen_resources
            .widths;
        let prefix_width = format_width(widths, &prefix).min(width);
        let remaining = width - prefix_width;
        let used = prefix_width + format_width(widths, text).min(remaining);
        let y = row - layout.offset;
        let mut cell = if selected { selected_cell } else { GRID_DEFAULT_CELL };
        if tagged {
            cell.foreground = Colour::Theme(ThemeColour::Cyan);
        }
        self.write(writer, |writer| {
            writer.cursor_move(Some(0), Some(y), false);
            writer.clear_end_of_line(if selected { cell.background } else { Colour::Default });
            let prefix_cell = if selected { cell } else { GRID_DEFAULT_CELL };
            format_draw(inputs, writer, &prefix_cell, prefix_width, &prefix, None, selected);
            if remaining == 0 {
                return;
            }
            writer.cursor_move(Some(prefix_width), Some(y), false);
            format_draw(inputs, writer, &cell, remaining, text, None, selected);
            if let Some(detail) = detail
                && used < width
            {
                writer.cursor_move(Some(used), Some(y), false);
                format_draw(inputs, writer, &cell, width - used, &detail, None, selected);
            }
        });
    }

    /// Draws the selected item's preview border and title, then returns its rendering request.
    ///
    /// Extracted from `mode_tree_draw`. Disabled previews or insufficient space do
    /// nothing. The selected item is read after row expansion; its snapshot outlives
    /// the tree borrow, and the border writer lease ends before the callback can re-enter.
    pub(super) fn draw_preview(
        &mut self,
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        width: u32,
        height: u32,
        border_cell: &Cell,
    ) -> Option<PreviewRequest> {
        // Step 1: reject geometry before reading the selected item's live preview state.
        let tree = self.tree;
        let screen_height = self
            .size()
            .height;
        let preview_rows = screen_height.wrapping_sub(height);
        // Big preview can reserve more list rows than fit in a tiny pane, as in C.
        if screen_height <= 4 || height < 2 || preview_rows <= 4 || width <= 4 {
            return None;
        }
        let (title, filtered, filter, item) = {
            let state = tree.borrow();
            if state.preview() == ModeTreePreviewMode::Off {
                return None;
            }
            let selected = state
                .cursor()
                .current();
            let line = state.line(selected);
            let mut item = state.item(line.item);
            if item.draw_as_parent() {
                item = state.item(
                    item.parent()
                        .expect("preview child has no parent"),
                );
            }
            let title = Self::preview_title(&state, item.name());
            let search = state.search();
            let filter: &[u8] = if search.no_matches() { b"no matches" } else { b"active" };
            (
                title,
                search
                    .filter()
                    .is_some(),
                filter,
                item.itemdata()
                    .clone(),
            )
        };
        // Step 2: write border/title with no mode callback inside the screen lease.
        self.write(writer, |writer| {
            writer.cursor_move(Some(0), Some(height), false);
            BoxDrawing::draw_box(
                inputs,
                writer,
                width,
                preview_rows,
                BoxLines::BOX_LINES_DEFAULT,
                Some(border_cell),
                None,
            );
            if (width - 2) as usize >= title.len() {
                writer.cursor_move(Some(1), Some(height), false);
                writer.puts(border_cell, |out| out.bytes(&title));
                if filtered && (width - 2) as usize >= title.len() + 10 + filter.len() + 2 {
                    writer.puts(border_cell, |out| {
                        out.bytes(b" (filter: ");
                        out.bytes(filter);
                        out.bytes(b") ");
                    });
                } else {
                    writer.puts(border_cell, |out| out.bytes(b" "));
                }
            }
            writer.cursor_move(Some(2), Some(height + 1), false);
        });
        Some(PreviewRequest {
            item,
            size: Size {
                width: width - 4,
                height: preview_rows - 2,
            },
        })
    }

    /// Builds the preview title from the selected row and current sort/view policy under one state borrow.
    /// Title phase of `mode_tree_draw()`; preserves the existing allocation and byte order.
    ///
    /// # Panics
    /// Panics if an enabled sort sequence has no named current order.
    fn preview_title(state: &super::tree_model::ModeTreeState, name: &[u8]) -> Vec<u8> {
        let mut title = Vec::with_capacity(name.len() + 48);
        title.push(b' ');
        title.extend_from_slice(name);
        let sort = state.sort_crit();
        if !sort
            .order_seq()
            .is_empty()
        {
            title.extend_from_slice(b" (sort: ");
            let order_name = sort
                .order()
                .name()
                .expect("tree sort order");
            title.extend_from_slice(order_name.as_bytes());
            if sort.reversed() != 0 {
                title.extend_from_slice(b", reversed");
            }
            title.push(b')');
            if let Some(view) = state.view_name() {
                title.extend_from_slice(b" (view: ");
                title.extend_from_slice(view);
                title.push(b')');
            }
        }
        title
    }

    /// Enables the prompt cursor and returns its area before prompt format preparation.
    ///
    /// Port of `mode_tree_draw_prompt`. Returns `None` for a zero-sized screen;
    /// the caller prepares and writes prompt text only after this screen lease ends.
    pub(super) fn prepare_prompt(&mut self, writer: WriterBorrow<'_>, top: bool) -> Option<PromptDrawContext> {
        let size = self.size();
        let (width, height) = (size.width, size.height);
        if width == 0 || height == 0 {
            return None;
        }
        let row = if top { 0 } else { height - 1 };
        let layout = PromptDrawContext {
            cursor_x: 0,
            area_x: 0,
            area_width: width,
            prompt_line: row,
        };
        self.write(writer, |writer| {
            writer
                .screen_mut()
                .insert_mode(ScreenMode::CURSOR)
        });
        Some(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ObjectTag, TreeItem, test_support};
    use super::*;
    use crate::config::options::OptionOwner;
    use crate::emulator::test_support::grid::set_cell;
    use crate::emulator::test_support::screen_write::collect_add;
    use crate::kernel::cell::Cell;
    use crate::kernel::model_key::PaneKey;
    use crate::text::utf8::Utf8Char;
    use crate::ui::test_support::ScreenOptions;

    /// Given one screen, when two writes collect text, then leases end without committing until finish.
    #[test]
    fn writes_release_the_screen_between_frames() {
        // Given
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_time();
        let runtime = builder
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = ScreenOptions::install();
        let fixture = options.ui();
        let ui = fixture.borrow();
        let tree = test_support::tree();
        let screen = tree.screen();
        tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 10, 2, 0));
        let mut draw = TreeDraw::new(tree.model());

        // When / Then
        ui.with_writer(|borrow| {
            draw.write(borrow, |writer| {
                for byte in b"ab" {
                    collect_add(
                        writer,
                        &Cell {
                            character: Utf8Char::from_byte(*byte),
                            ..GRID_DEFAULT_CELL
                        },
                    );
                }
            })
        });
        assert!(
            screen
                .try_borrow_mut()
                .is_ok(),
            "a completed frame still owns the screen"
        );
        ui.with_writer(|borrow| {
            draw.write(borrow, |writer| {
                collect_add(
                    writer,
                    &Cell {
                        character: Utf8Char::from_byte(b'c'),
                        ..GRID_DEFAULT_CELL
                    },
                );
            })
        });
        assert_eq!(draw.cursor(), Point::default(), "writes committed the pending run before finish");
        tree.with_screen(|screen| {
            let first = screen
                .grid()
                .cell(0, 0);
            assert_eq!(
                first
                    .character
                    .as_bytes(),
                b" ",
                "pending text reached the grid before finish"
            );
        });
        ui.with_writer(|borrow| draw.finish(borrow));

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
        use crate::emulator::grid::GridStringFlags;

        /// Row sampling preserves an already-read row and observes changes to the next row.
        #[test]
        fn rows_are_sampled_only_when_the_controller_reaches_them() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let tree = test_support::tree();
            let first = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"first", None, true);
            let second = tree.add(None, TreeItem::None, ObjectTag::Value(2), b"second", None, true);
            tree.build_lines(ui, &[first, second], 0);
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 30, 2, 0));
            tree.model()
                .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
            let mut draw = TreeDraw::new(tree.model());
            let layout = draw
                .prepare_layout()
                .unwrap();
            let mut formats = FormatTree::new_with_defaults(ui.formats(), None, None, None, None, None);
            let inputs = FormatDrawInputs {
                style_links: ui
                    .formats()
                    .style_links(),
                screen_resources: ui.screen_resources(),
            };
            let mut text = Vec::new();
            let row = draw.row_contents(&mut formats, 0, &layout, &mut text);
            {
                let mut state = tree
                    .model()
                    .borrow_mut();
                state
                    .item_mut(first)
                    .set_name(BString::from("changed-first"));
                state
                    .item_mut(second)
                    .set_name(BString::from("changed-second"));
            }
            ui.with_writer(|borrow| draw.draw_row(borrow, &inputs, &layout, GRID_DEFAULT_CELL, row));
            let row = draw.row_contents(&mut formats, 1, &layout, &mut text);
            ui.with_writer(|borrow| draw.draw_row(borrow, &inputs, &layout, GRID_DEFAULT_CELL, row));
            ui.with_writer(|borrow| draw.finish(borrow));
            tree.with_screen_mut(|screen| {
                let rows = [0, 1].map(|row| {
                    screen
                        .grid()
                        .string_cells(0, row, 30, None, GridStringFlags::empty(), None)
                });
                assert_eq!(rows[0].trim_ascii_end(), b"(0) first");
                assert_eq!(rows[1].trim_ascii_end(), b"(1) changed-second");
                screen.free();
            });
        }

        /// Preview enables help, help changes geometry and prompt, and each later phase sees those changes.
        #[test]
        fn preview_then_help_then_prompt_read_live_state() {
            use crate::ui::mode::list::ModeTreeHelp;
            use crate::ui::prompt::{Prompt, options::PromptOptions};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::ui::test_support::PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mode = crate::ui::mode::test_support::install_mode_screen(ui, fixture.pane(), Screen::default());
            let mut tree = test_support::tree();
            let row = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"row", None, true);
            tree.build_lines(ui, &[row], 0);
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 45, 25, 0));
            tree.model()
                .cycle_preview();
            tree.model()
                .cycle_preview();
            tree.model()
                .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
            tree.model()
                .mode()
                .set(Some(mode));
            tree.callbacks_mut()
                .draw = |_, tree, _, _, _, _| {
                assert!(
                    tree.screen()
                        .try_borrow_mut()
                        .is_ok()
                );
                tree.set_view_name(b"preview finished");
                tree.model()
                    .borrow_mut()
                    .set_help(1);
            };
            tree.callbacks_mut()
                .help = |context, tree| {
                {
                    let state = tree
                        .model()
                        .borrow();
                    let name = state
                        .view_name()
                        .as_ref()
                        .unwrap();
                    assert_eq!(name.as_slice(), b"preview finished");
                }
                tree.with_screen_mut(|screen| screen.resize(49, 27, false));
                tree.model()
                    .borrow_mut()
                    .set_prompt_top(1);
                let prompt = Prompt::new(
                    context
                        .ui()
                        .prompt(),
                    PromptOptions {
                        prompt: BString::from("live> "),
                        input: BString::from("ok"),
                        message_format: Some(BString::from("#{message}")),
                        continuation: Some(crate::ui::test_support::inert_prompt_continuation()),
                        ..PromptOptions::default()
                    },
                );
                tree.interaction()
                    .borrow_mut()
                    .set_prompt(Some(Rc::new(RefCell::new(*prompt))));
                Some(ModeTreeHelp {
                    width: 39,
                    item: b"pane",
                    lines: &[b"mode-specific"],
                })
            };
            tree.draw_frame(ui, fixture.pane(), OptionOwner::GlobalWindow);
            tree.with_screen_mut(|screen| {
                let help = screen
                    .grid()
                    .string_cells(5, 22, 39, None, GridStringFlags::empty(), None);
                assert_eq!(help.trim_ascii_end(), b"mode-specific");
                let prompt = screen
                    .grid()
                    .string_cells(0, 0, 8, None, GridStringFlags::empty(), None);
                assert_eq!(prompt, b"live> ok");
                assert!(
                    screen
                        .mode()
                        .contains(ScreenMode::CURSOR)
                );
                assert_eq!(
                    screen.cursor(),
                    Point {
                        x: 8,
                        y: 0
                    }
                );
                screen.free();
            });
            assert_eq!(
                tree.model()
                    .borrow()
                    .prompt_cx(),
                8
            );
        }

        /// Given a live preview, when its callback runs, then border leases have ended and leaf writes can resume.
        #[test]
        fn preview_callbacks_run_after_the_border_screen_lease_ends() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::ui::test_support::PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let mode = crate::ui::mode::test_support::install_mode_screen(ui, fixture.pane(), Screen::default());
            let mut tree = test_support::tree();
            let row = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"row", None, true);
            tree.build_lines(ui, &[row], 0);
            tree.with_screen_mut(|screen| screen.init(ui.screen_resources(), 30, 10, 0));
            tree.model()
                .cycle_preview();
            tree.model()
                .cycle_preview();
            tree.model()
                .mode()
                .set(Some(mode));
            tree.callbacks_mut()
                .draw = |context, tree, _, draw, width, height| {
                let screen = tree.screen();
                assert!(
                    screen
                        .try_borrow_mut()
                        .is_ok(),
                    "preview retained the border screen lease"
                );
                assert!(
                    tree.model()
                        .state()
                        .try_borrow_mut()
                        .is_ok(),
                    "preview retained the tree state borrow"
                );
                assert_eq!((width, height), (26, 6));
                tree.set_view_name(b"preview callback");
                draw.write(
                    context
                        .input()
                        .writer(),
                    |writer| {
                        writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"preview"));
                    },
                );
            };
            let mut draw = TreeDraw::new(tree.model());

            // When
            let request = ui
                .with_writer(|borrow| {
                    draw.draw_preview(
                        borrow,
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        30,
                        2,
                        &GRID_DEFAULT_CELL,
                    )
                })
                .unwrap();
            tree.with_mode(ui, |context, callbacks| {
                (callbacks.draw)(
                    context,
                    &tree,
                    request.item,
                    &mut draw,
                    request
                        .size
                        .width,
                    request
                        .size
                        .height,
                )
            });
            ui.with_writer(|borrow| draw.finish(borrow));

            // Then
            let view_name = tree
                .model()
                .borrow()
                .view_name()
                .clone()
                .unwrap();
            assert_eq!(view_name.as_slice(), b"preview callback");
            let preview = tree.with_screen_mut(|screen| {
                screen
                    .grid()
                    .string_cells(2, 3, 7, None, GridStringFlags::empty(), None)
            });
            assert_eq!(preview, b"preview");
        }

        /// Given an empty or zero-sized viewport, when drawn, then existing screen content is untouched.
        #[test]
        fn empty_and_zero_sized_views_keep_the_screen() {
            // Given
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            for (has_row, width, height) in [(false, 8, 2), (true, 0, 2), (true, 8, 0)] {
                let tree = test_support::tree();
                if has_row {
                    let row = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"row", None, true);
                    tree.build_lines(ui, &[row], 0);
                }
                {
                    let mut state = tree
                        .model()
                        .borrow_mut();
                    state.set_width(width);
                    state.set_height(height);
                    state
                        .screen()
                        .borrow_mut()
                        .as_deref_mut()
                        .unwrap()
                        .init(ui.screen_resources(), 8, 2, 0);
                    set_cell(
                        state
                            .screen()
                            .borrow_mut()
                            .as_deref_mut()
                            .unwrap()
                            .grid_mut(),
                        0,
                        0,
                        &Cell {
                            character: Utf8Char::from_byte(b'x'),
                            ..Cell::default()
                        },
                    );
                }

                // When
                tree.draw_frame(ui, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);

                // Then
                let state = tree
                    .model()
                    .borrow();
                let screen = state
                    .screen()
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
        /// As in C grid_string_cells, empty flags omit unused cells cleared to the default background.
        #[test]
        fn tagged_rows_keep_their_marker_and_detail() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            {
                let globals = ui
                    .mux()
                    .globals();
                let mut options = globals
                    .global_window_options()
                    .borrow_mut();
                for name in [b"tree-mode-selection-style".as_slice(), b"tree-mode-border-style"] {
                    options.set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
                }
            }
            let tree = test_support::tree();
            let row = tree.add(None, TreeItem::None, ObjectTag::Value(1), b"alpha", Some(b"detail"), true);
            tree.build_lines(ui, &[row], 0);
            {
                let state = tree
                    .model()
                    .borrow_mut();
                state
                    .screen()
                    .borrow_mut()
                    .as_deref_mut()
                    .unwrap()
                    .init(ui.screen_resources(), 30, 3, 0);
            }
            tree.model()
                .prepare_rebuilt_geometry(&mut ObjectTag::Value(0));
            super::super::super::mode_tree::TreeKeys::new(&tree).tag_visible_rows(true);
            // When
            tree.draw_frame(ui, PaneKey::from_parts(1, 1).unwrap(), OptionOwner::GlobalWindow);
            // Then
            let state = tree
                .model()
                .borrow_mut();
            let mut screen = state
                .screen()
                .borrow_mut();
            let screen = screen
                .as_deref_mut()
                .unwrap();
            let bytes = screen
                .grid()
                .string_cells(0, 0, 30, None, GridStringFlags::empty(), None);
            assert_eq!(bytes, b"(0) alpha*: detail", "row layout golden");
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
