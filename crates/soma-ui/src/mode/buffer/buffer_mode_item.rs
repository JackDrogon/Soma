use bstr::{BStr, BString};
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::geometry::Size;
use soma_kernel::key::key::Key;
use soma_kernel::target::ResolvedTarget;
use soma_platform::text_diagnostics::WidthTableExt;
use soma_text::c_string::c_string_bytes;
use soma_text::vis::VisFlags;
use soma_text::width::width_table::WidthTable;

use crate::mode::list::tree_draw::TreeDraw;
use crate::mode::list::tree_model::literal_matches;
use crate::ui_borrow::UiBorrow;

/// Owned name and creation-order snapshot for a paste-buffer row.
/// Mirrors `struct window_buffer_itemdata`; bytes are looked up by name on each use,
/// while the order identifies the buffer instance for rebuild tags and editor completion.
#[derive(Clone, Debug)]
pub struct BufferModeItem {
    name: BString,
    order: u32,
}

impl BufferModeItem {
    /// Captures a buffer's name and creation order for a tree row.
    pub(crate) fn new(name: BString, order: u32) -> Self {
        Self {
            name,
            order,
        }
    }

    /// Borrows the name used to resolve this row's buffer in the live store.
    pub fn name(&self) -> &BString {
        &self.name
    }

    /// Returns the captured creation order used to tag the tree row.
    pub(crate) fn order(&self) -> u32 {
        self.order
    }

    /// Draws escaped newline-separated buffer bytes, clipped to the preview area.
    /// Port of `window_buffer_draw()`; a name no longer in the store draws nothing.
    pub(super) fn draw(&self, ui: UiBorrow<'_>, draw: &mut TreeDraw<'_>, width: u32, height: u32) {
        let Some(buffer) = ui
            .formats()
            .buffers()
            .get(&self.name)
        else {
            return;
        };
        ui.with_writer(|borrow| {
            draw.write(borrow, |writer| {
                draw_buffer_preview(
                    writer,
                    ui.formats()
                        .widths(),
                    buffer.data(),
                    Size {
                        width,
                        height,
                    },
                );
            })
        });
    }

    /// Matches the C-string name or raw buffer contents; missing buffers never match.
    /// Port of `window_buffer_search()`; an empty search can still match the name.
    pub(super) fn search(&self, ui: UiBorrow<'_>, search: &BStr, ignore_case: bool) -> bool {
        let Some(buffer) = ui
            .formats()
            .buffers()
            .get(&self.name)
        else {
            return false;
        };
        buffer_matches(&self.name, buffer.data(), search, ignore_case)
    }

    /// Expands the row key format with buffer defaults and a zero-based line number.
    /// Port of `window_buffer_get_key()`; returns `NONE` for missing buffers and
    /// `UNKNOWN` for invalid names. Invalid command targets are replaced with empty defaults.
    pub(super) fn key(&self, ui: UiBorrow<'_>, target: &ResolvedTarget, key_format: &BStr, line: u32) -> Key {
        let target = if ui
            .mux()
            .with_registry(|registry| registry.target_is_live(target))
        {
            *target
        } else {
            ResolvedTarget::ZEROED
        };
        let Some(buffer) = ui
            .formats()
            .buffers()
            .get(&self.name)
        else {
            return Key::NONE;
        };
        let mut formats = FormatTree::new_for_keys(
            ui.formats(),
            FormatContext::Jobs,
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        formats.defaults_by_key(None, None, None, None);
        formats.defaults_by_key(None, target.session, target.winlink, target.pane);
        formats.defaults_paste_buffer(&buffer);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(key_format);
        Key::from_name(
            ui.formats()
                .widths(),
            ui.formats()
                .characters(),
            &expanded,
        )
        .unwrap_or(Key::UNKNOWN)
    }
}

/// Writes escaped buffer lines into an offscreen preview using only bytes and rendering inputs.
fn draw_buffer_preview(writer: &mut ScreenWriter<'_>, widths: &WidthTable, data: &[u8], size: Size) {
    let cursor = writer
        .screen()
        .cursor();
    for (row, line) in data
        .split(|byte| *byte == b'\n')
        .take(size.height as usize)
        .enumerate()
    {
        let escaped = widths.strvis(line, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB);
        if escaped.is_empty() {
            continue;
        }
        writer.cursor_move(Some(cursor.x), Some(cursor.y + row as u32), false);
        writer.nputs(size.width as isize, &GRID_DEFAULT_CELL, |out| out.bytes(&escaped));
    }
}

/// Keeps C-string name matching distinct from binary content matching.
fn buffer_matches(name: &[u8], data: &[u8], search: &BStr, ignore_case: bool) -> bool {
    literal_matches(c_string_bytes(name), c_string_bytes(search), ignore_case)
        || window_buffer_find(data, search, ignore_case)
}

/// Searches raw buffer bytes, including embedded NULs, with optional ASCII folding.
/// Port of `window_buffer_find()`; an empty needle never matches buffer contents.
fn window_buffer_find(data: &[u8], find: &[u8], ignore_case: bool) -> bool {
    !find.is_empty() && literal_matches(data, find, ignore_case)
}

#[cfg(test)]
mod tests {
    use super::window_buffer_find;

    mod preview {
        use soma_emulator::grid::grid::GridStringFlags;
        use soma_kernel::cell::GRID_DEFAULT_CELL;
        use soma_kernel::geometry::Size;

        use super::super::draw_buffer_preview;
        use crate::test_fixtures;

        fn render(data: &[u8], width: u32, height: u32) -> Vec<Vec<u8>> {
            let mut rows = Vec::new();
            test_fixtures::render(20, 7, |ui, writer| {
                for row in 0..7 {
                    writer.cursor_move(Some(0), Some(row), false);
                    writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"...................."));
                }
                writer.cursor_move(Some(2), Some(1), false);
                draw_buffer_preview(
                    writer,
                    ui.mux()
                        .widths(),
                    data,
                    Size {
                        width,
                        height,
                    },
                );
                writer.finish();
                rows = (0..7)
                    .map(|row| {
                        writer
                            .screen_mut()
                            .grid()
                            .string_cells(0, row, 20, None, GridStringFlags::empty(), None)
                    })
                    .collect();
            });
            rows
        }

        /// Preview bytes retain C-style escapes, blank lines, UTF-8 and independent row/column clipping.
        /// As in C vis, NUL before 0x01 is `\0`; the 12-column preview clips `\377` after `\3`.
        #[test]
        fn escaped_preview_golden() {
            let rows = render(b"A\tB\0\x01\xff\n\n\xe4\xb8\xadZ\n0123456789abcdef\nnot drawn", 12, 4);
            assert_eq!(
                rows,
                [
                    b"....................".as_slice(),
                    b"..A\\tB\\0\\001\\3......",
                    b"....................",
                    "..中Z...............".as_bytes(),
                    b"..0123456789ab......",
                    b"....................",
                    b"....................",
                ]
            );
        }

        /// Empty lines and zero-height previews leave every existing screen cell untouched.
        #[test]
        fn empty_and_zero_height_previews_keep_the_screen() {
            for rows in [render(b"\n", 12, 4), render(b"not drawn", 12, 0)] {
                assert_eq!(rows, vec![b"....................".to_vec(); 7]);
            }
        }
    }

    mod search {
        use bstr::{BString, ByteSlice};

        use super::super::BufferModeItem;

        /// Given a named buffer, when matching names or binary contents, then C-string names and byte data stay distinct.
        #[test]
        fn name_search_keeps_empty_and_nul_terminated_patterns() {
            use crate::test_fixtures;
            // Given
            let fixture = test_fixtures::UiFixture::new();
            let ui = fixture.borrow();
            let buffers = ui
                .formats()
                .buffers();
            let mutation = buffers
                .prepare_set(
                    0,
                    ui.mux()
                        .widths(),
                    b"x\0Y\xff".to_vec(),
                    Some(b"BUFFER"),
                )
                .unwrap();
            let _ = buffers
                .commit(mutation)
                .unwrap();
            let item = BufferModeItem {
                name: BString::from("BUFFER"),
                order: 0,
            };
            for (pattern, ignore_case, expected) in [
                (b"".as_slice(), false, true),
                (b"buf\0unused", true, true),
                (b"buf", false, false),
                (b"\0Y\xff", false, true),
            ] {
                // When
                let found = item.search(ui, pattern.as_bstr(), ignore_case);
                // Then
                assert_eq!(found, expected, "pattern {pattern:?}, ignore_case {ignore_case}");
            }
        }
    }

    #[test]
    fn searches_binary_data_through_nul_bytes() {
        assert!(window_buffer_find(b"a\0Bc\xff", b"\0Bc", false));
        assert!(window_buffer_find(b"a\0Bc\xff", b"c\xff", false));
    }

    #[test]
    fn case_folding_only_changes_ascii_letters() {
        assert!(window_buffer_find(b"BUFFER\xff", b"buffer\xff", true));
        assert!(!window_buffer_find(b"BUFFER\xff", b"buffer\xff", false));
        assert!(!window_buffer_find(b"BUFFER\xff", b"buffer\xfe", true));
    }

    #[test]
    fn empty_or_longer_needles_do_not_match_buffer_data() {
        assert!(!window_buffer_find(b"buffer", b"", false));
        assert!(!window_buffer_find(b"b", b"buffer", true));
    }
}
