//! What the three grid producers extract, as raw bytes, out of a real grid.
//!
//! [`super::format_grid_word`], [`super::format_grid_line`] and
//! [`super::format_grid_hyperlink`] used to hand out a C allocation the caller
//! freed; they now return the value itself. The extraction rules are the
//! user-visible contract of the fixed C baseline, so they are compared here as
//! the bytes a reader of the format value sees: word separators, padding,
//! tab cells, wrapped lines, the difference between an absent value and an
//! empty one, and the two ways a cell ends the value early.
//!
//! `format_grid_word` reads `word-separators` from the process-global session
//! options, so every case takes the canonical
//! [`crate::app::server::server_message_tests::global_options_guard`].

use std::sync::MutexGuard;

use crate::app::server::server_message_tests::global_options_guard;
use crate::app::tmux::global_s_options;
use crate::config::options::{options_create, options_default, options_free, options_search};
use crate::terminal::grid::{
    GRID_LINE_WRAPPED, grid_create, grid_default_cell, grid_destroy, grid_set_cell,
    grid_set_padding, grid_set_tab,
};
use crate::terminal::hyperlinks::{hyperlinks_free, hyperlinks_init, hyperlinks_put};

use super::*;

/// A grid, plus the session options the word producer reads its separators
/// from. Both are process-global, so the guard is held for the whole case.
struct GridFixture {
    gd: *mut grid,
    _options: MutexGuard<'static, ()>,
}

impl GridFixture {
    fn new(sx: u_int, sy: u_int) -> Self {
        let guard = global_options_guard();
        unsafe {
            assert!(
                global_s_options.is_null(),
                "another test left session options behind",
            );
            global_s_options = options_create(::core::ptr::null_mut());
            let entry = options_search(c"word-separators".as_ptr());
            assert!(!entry.is_null(), "word-separators is not a known option");
            assert!(
                !options_default(global_s_options, entry).is_null(),
                "word-separators has no default",
            );
            Self {
                gd: grid_create(sx, sy, 0 as u_int),
                _options: guard,
            }
        }
    }

    /// Writes `text`'s bytes one per cell, as a run of plain single-width
    /// characters.
    fn write(&self, x: u_int, y: u_int, text: &[u8]) {
        for (offset, byte) in text.iter().enumerate() {
            self.put(x + offset as u_int, y, &[*byte], 1, 0);
        }
    }

    /// Writes one cell holding `bytes` as one character of `width` columns.
    fn put(&self, x: u_int, y: u_int, bytes: &[u8], width: u_char, flags: ::core::ffi::c_int) {
        unsafe {
            let mut gc = grid_default_cell;
            gc.data.data[..bytes.len()].copy_from_slice(bytes);
            gc.data.have = bytes.len() as u_char;
            gc.data.size = gc.data.have;
            gc.data.width = width;
            gc.flags = (gc.flags as ::core::ffi::c_int | flags) as u_char;
            grid_set_cell(self.gd, x, y, &raw const gc);
        }
    }

    fn wrap(&self, y: u_int) {
        unsafe {
            let gl = grid_get_line(self.gd, y);
            (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_WRAPPED) as u16;
        }
    }

    fn word(&self, x: u_int, y: u_int) -> Option<Vec<u8>> {
        unsafe { format_grid_word(self.gd, x, y).map(|value| value.into_bytes()) }
    }

    fn line(&self, y: u_int) -> Option<Vec<u8>> {
        unsafe { format_grid_line(self.gd, y).map(|value| value.into_bytes()) }
    }
}

impl Drop for GridFixture {
    fn drop(&mut self) {
        unsafe {
            grid_destroy(self.gd);
            options_free(global_s_options);
            global_s_options = ::core::ptr::null_mut();
        }
    }
}

// -- words -----------------------------------------------------------------

#[test]
fn a_word_is_the_run_of_cells_around_the_coordinate() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"one two three");

    assert_eq!(grid.word(5, 0), Some(b"two".to_vec()));
    assert_eq!(grid.word(0, 0), Some(b"one".to_vec()));
}

/// The separators are `word-separators`' own default set, plus the space and
/// tab `format_is_word_separator` adds.
#[test]
fn a_word_stops_at_a_separator() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"ab-cd ef");

    assert_eq!(grid.word(1, 0), Some(b"ab".to_vec()));
    assert_eq!(grid.word(4, 0), Some(b"cd".to_vec()));
}

/// Starting on a separator, C walked forward to the word behind it rather than
/// reporting nothing.
#[test]
fn a_coordinate_on_a_separator_reads_the_word_after_it() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"ab-cd");

    assert_eq!(grid.word(2, 0), Some(b"cd".to_vec()));
}

#[test]
fn a_word_on_an_empty_grid_has_no_value() {
    let grid = GridFixture::new(20, 2);

    assert_eq!(grid.word(0, 0), None);
}

/// A wide character owns the padding cell behind it: the bytes are collected
/// once, from the cell that holds them.
#[test]
fn a_word_keeps_wide_and_combining_bytes_once() {
    let grid = GridFixture::new(20, 2);
    grid.put(0, 0, "你".as_bytes(), 2, 0);
    unsafe { grid_set_padding(grid.gd, 1, 0, 8) };
    grid.put(2, 0, "e\u{301}".as_bytes(), 1, 0);

    assert_eq!(grid.word(0, 0), Some("你e\u{301}".as_bytes().to_vec()));
    assert_eq!(grid.word(1, 0), Some("你e\u{301}".as_bytes().to_vec()));
}

/// A word runs through a wrapped line in both directions, which is why the
/// coordinate in the middle of it reports the whole word.
#[test]
fn a_word_follows_a_wrapped_line() {
    let grid = GridFixture::new(4, 3);
    grid.write(0, 0, b"abcd");
    grid.wrap(0);
    grid.write(0, 1, b"ef g");

    assert_eq!(grid.word(2, 0), Some(b"abcdef".to_vec()));
    assert_eq!(grid.word(0, 1), Some(b"abcdef".to_vec()));
}

#[test]
fn a_word_does_not_cross_an_unwrapped_line() {
    let grid = GridFixture::new(4, 3);
    grid.write(0, 0, b"abcd");
    grid.write(0, 1, b"ef");

    assert_eq!(grid.word(0, 1), Some(b"ef".to_vec()));
}

// -- lines -----------------------------------------------------------------

#[test]
fn a_line_is_read_up_to_its_last_used_cell() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"a b c");

    assert_eq!(grid.line(0), Some(b"a b c".to_vec()));
}

/// C returned nothing at all for a line with no cells, which keeps the key
/// absent rather than empty.
#[test]
fn an_empty_line_has_no_value() {
    let grid = GridFixture::new(20, 2);

    assert_eq!(grid.line(0), None);
}

#[test]
fn a_line_skips_padding_cells() {
    let grid = GridFixture::new(20, 2);
    grid.put(0, 0, "你".as_bytes(), 2, 0);
    unsafe { grid_set_padding(grid.gd, 1, 0, 8) };
    grid.put(2, 0, b"x", 1, 0);

    assert_eq!(grid.line(0), Some("你x".as_bytes().to_vec()));
}

/// A tab cell holds the spaces it covers, but the line reads back the tab
/// itself, whatever its width.
#[test]
fn a_line_reads_a_tab_cell_as_one_tab() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"a");
    unsafe {
        let mut gc = grid_default_cell;
        grid_set_tab(&raw mut gc, 4);
        grid_set_cell(grid.gd, 1, 0, &raw const gc);
        // The columns a tab covers are its padding, as they are on a screen.
        for x in 2..5 {
            grid_set_padding(grid.gd, x, 0, 8);
        }
    }
    grid.write(5, 0, b"b");

    assert_eq!(grid.line(0), Some(b"a\tb".to_vec()));
}

// -- the two ways a cell ends the value -------------------------------------

/// `utf8_tocstr` walked the collected cells until one had size 0, so such a
/// cell ends the value. The value is still present: cells were collected.
#[test]
fn a_zero_size_cell_ends_the_value_without_removing_it() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"ab");
    grid.put(2, 0, b"", 2, 0);
    grid.write(3, 0, b"cd");

    assert_eq!(grid.line(0), Some(b"ab".to_vec()));
    assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
}

#[test]
fn a_leading_zero_size_cell_leaves_an_empty_value_rather_than_none() {
    let grid = GridFixture::new(20, 2);
    grid.put(0, 0, b"", 2, 0);
    grid.write(1, 0, b"cd");

    assert_eq!(grid.line(0), Some(Vec::new()));
    assert_eq!(grid.word(0, 0), Some(Vec::new()));
}

/// A NUL byte is a cell's own content, not a terminator for the walk, but
/// every reader of the value is a C string reader and stops there.
#[test]
fn a_nul_byte_cell_ends_what_a_reader_sees() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"ab");
    grid.put(2, 0, b"\0", 1, 0);
    grid.write(3, 0, b"cd");

    assert_eq!(grid.line(0), Some(b"ab".to_vec()));
    assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
}

// -- hyperlinks -------------------------------------------------------------

/// A screen holding one link, and the cell at the origin carrying it.
fn with_linked_cell(body: impl FnOnce(&GridFixture, *mut screen)) {
    let grid = GridFixture::new(20, 2);
    unsafe {
        let mut s: screen = ::core::mem::zeroed();
        s.hyperlinks = hyperlinks_init();

        let inner = hyperlinks_put(
            s.hyperlinks,
            c"https://example.invalid/".as_ptr(),
            c"id".as_ptr(),
        );
        let mut gc = grid_default_cell;
        gc.data.data[0] = b'a';
        gc.link = inner;
        grid_set_cell(grid.gd, 0, 0, &raw const gc);

        body(&grid, &raw mut s);
        hyperlinks_free(s.hyperlinks);
    }
}

#[test]
fn a_hyperlink_is_read_from_the_cell_that_carries_it() {
    with_linked_cell(|grid, s| {
        let uri = unsafe { format_grid_hyperlink(grid.gd, 0, 0, s) };
        assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
    });
}

/// Padding belongs to the character to its left, so the link is found there.
#[test]
fn a_hyperlink_is_read_through_padding() {
    with_linked_cell(|grid, s| {
        unsafe { grid_set_padding(grid.gd, 1, 0, 8) };
        let uri = unsafe { format_grid_hyperlink(grid.gd, 1, 0, s) };
        assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
    });
}

#[test]
fn a_cell_without_a_link_has_no_hyperlink() {
    with_linked_cell(|grid, s| {
        let uri = unsafe { format_grid_hyperlink(grid.gd, 5, 0, s) };
        assert!(uri.is_none(), "an unlinked cell produced a hyperlink");
    });
}

#[test]
fn a_screen_without_hyperlinks_has_no_hyperlink() {
    let grid = GridFixture::new(20, 2);
    grid.write(0, 0, b"a");
    unsafe {
        let mut s: screen = ::core::mem::zeroed();
        let uri = format_grid_hyperlink(grid.gd, 0, 0, &raw mut s);
        assert!(uri.is_none(), "a screen with no links produced one");
    }
}
