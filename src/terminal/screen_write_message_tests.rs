//! What the message writers put on a screen, cell by cell.
//!
//! These writers used to walk a `char *` that `xvasprintf` had just produced.
//! They now walk an assembled byte message instead, so the rules that decided
//! what reaches a cell are checked here against real grid cells rather than
//! against the shape of the call: where the message ends, which bytes count as
//! a column, how a column bound truncates, and what the writers carry along in
//! the cell they were given.
//!
//! Allocation failure is not driven here. It is the shared
//! `try_build_bytes`-then-`fatal` policy already proven at process level by the
//! existing interposer tests.

use crate::app::server::server_message_tests::MessageLog;
use crate::app::tmux::global_options;
use crate::config::options::{options_default, options_search};
use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
use crate::terminal::grid::{GRID_FLAG_PADDING, grid_cell};
use crate::terminal::grid_view::grid_view_get_cell;
use crate::terminal::screen::{screen, screen_free, screen_init};

use super::{
    GRID_ATTR_CHARSET, screen_write_ctx, screen_write_cursormove, screen_write_nputs,
    screen_write_nputs_bytes, screen_write_puts, screen_write_start, screen_write_stop,
    screen_write_strlen, screen_write_text,
};

/// A three-byte character two columns wide.
const WIDE: &[u8] = "世".as_bytes();
/// A combining acute accent, which takes no column of its own.
const COMBINING_ACUTE: &[u8] = "\u{301}".as_bytes();

/// The default cell every caller of these writers starts from. This is the C
/// static itself, so the writers see exactly what production hands them.
fn default_cell() -> *const grid_cell {
    &raw const super::grid_default_cell
}

/// Picks the same UTF-8 `LC_CTYPE` the real entry point does.
///
/// Character width comes from `mbtowc` and `wcwidth`, so without this every
/// multi-byte character decodes as an error and is dropped before it reaches a
/// cell. The exclusive fixture below is what keeps this from racing other tests.
unsafe fn select_utf8_ctype() {
    let chosen = unsafe { setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()) };
    if !chosen.is_null() {
        return;
    }
    assert!(
        !unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null(),
        "no UTF-8 LC_CTYPE is available, so character width cannot be observed",
    );
}

/// Exclusive use of the process-wide options creating a screen reads.
///
/// `screen_init` asks `global_options` for `extended-keys`, so there is no
/// screen without it. The set itself belongs to the shared message-log fixture,
/// which is what keeps every test needing process-wide options from installing
/// a second copy.
struct ScreenOptions {
    _log: MessageLog,
}

impl ScreenOptions {
    unsafe fn install() -> Self {
        let log = unsafe { MessageLog::new(1000, 0) };
        unsafe { select_utf8_ctype() };
        unsafe {
            let entry = options_search(c"extended-keys".as_ptr());
            assert!(!entry.is_null(), "extended-keys is not a known option");
            assert!(!options_default(global_options, entry).is_null());
        }
        Self { _log: log }
    }
}

/// Runs one write against a fresh `sx` by `sy` screen and returns its cells.
unsafe fn render(
    sx: u32,
    sy: u32,
    write: impl FnOnce(*mut screen_write_ctx),
) -> Vec<Vec<grid_cell>> {
    let _options = unsafe { ScreenOptions::install() };

    let mut screen: screen = unsafe { core::mem::zeroed() };
    unsafe { screen_init(&mut screen, sx, sy, 0) };

    let mut ctx: screen_write_ctx = unsafe { core::mem::zeroed() };
    unsafe { screen_write_start(&mut ctx, &mut screen) };
    write(&mut ctx);
    unsafe { screen_write_stop(&mut ctx) };

    let rows = (0..sy)
        .map(|y| {
            (0..sx)
                .map(|x| {
                    let mut cell: grid_cell = unsafe { core::mem::zeroed() };
                    unsafe { grid_view_get_cell(screen.grid, x, y, &mut cell) };
                    cell
                })
                .collect()
        })
        .collect();

    unsafe { screen_free(&mut screen) };
    rows
}

/// The bytes one row holds, with the trailing blanks a fresh screen starts with
/// removed. Padding cells behind a wide character contribute nothing, which is
/// how the row reads back as the text that was written.
fn row_bytes(row: &[grid_cell]) -> Vec<u8> {
    let mut text: Vec<u8> = row
        .iter()
        .filter(|cell| cell.flags as i32 & GRID_FLAG_PADDING == 0)
        .flat_map(|cell| cell.data.data[..usize::from(cell.data.size)].to_vec())
        .collect();
    while text.last() == Some(&b' ') {
        text.pop();
    }
    text
}

/// The cells of one row that actually hold a character.
fn occupied(row: &[grid_cell]) -> Vec<&grid_cell> {
    row.iter()
        .filter(|cell| {
            cell.flags as i32 & GRID_FLAG_PADDING == 0
                && cell.data.data[..usize::from(cell.data.size)] != *b" "
        })
        .collect()
}

#[test]
fn strlen_counts_columns_rather_than_bytes() {
    // A tab counts as one column even though nothing is drawn for it, and a
    // wide character counts as the two it occupies.
    let width = unsafe {
        screen_write_strlen(|out| {
            out.bytes(b"ab\tc");
            out.bytes(WIDE);
        })
    };
    assert_eq!(width, 6);
}

#[test]
fn strlen_ignores_what_the_writers_never_draw() {
    // Control bytes, the charset toggle and a newline all take no column.
    let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\x01\n\x7fb")) };
    assert_eq!(width, 2);
}

#[test]
fn strlen_ends_the_message_at_its_first_nul() {
    let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\0cdef")) };
    assert_eq!(width, 2);
}

#[test]
fn strlen_drops_a_character_that_runs_past_the_end_of_the_message() {
    // The leader promises three bytes but only two are there, so the rest of
    // the message goes with it.
    let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\xe4\xb8")) };
    assert_eq!(width, 2);
}

#[test]
fn strlen_skips_an_undecodable_character_and_keeps_walking() {
    // `\xc3` opens a two-byte character whose continuation byte is invalid.
    // Both bytes are dropped; the text after them still counts.
    let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\xc3(b")) };
    assert_eq!(width, 2);
}

#[test]
fn nputs_writes_the_message_through_the_cell_it_was_given() {
    let mut base = unsafe { super::grid_default_cell };
    base.fg = 2;
    base.attr = 0x10;

    let rows = unsafe {
        render(10, 2, |ctx| {
            screen_write_nputs(ctx, -1, &raw const base, |out| out.bytes(b"hi"))
        })
    };

    assert_eq!(row_bytes(&rows[0]), b"hi");
    for cell in occupied(&rows[0]) {
        assert_eq!(
            cell.fg, 2,
            "the base cell's colour did not reach the screen"
        );
        assert_eq!(cell.attr, 0x10, "the base cell's attributes were dropped");
    }
}

#[test]
fn nputs_without_a_positive_bound_writes_the_whole_message() {
    // `window_copy_add` passes 0 and the `puts` family passes -1; neither is a
    // bound.
    for maxlen in [-1, 0] {
        let rows = unsafe {
            render(10, 1, |ctx| {
                screen_write_nputs(ctx, maxlen, default_cell(), |out| out.bytes(b"abcdef"))
            })
        };
        assert_eq!(row_bytes(&rows[0]), b"abcdef", "maxlen {maxlen} truncated");
    }
}

#[test]
fn nputs_stops_before_a_byte_that_would_cross_the_bound() {
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_nputs(ctx, 3, default_cell(), |out| out.bytes(b"abcdef"))
        })
    };
    assert_eq!(row_bytes(&rows[0]), b"abc");
}

#[test]
fn nputs_pads_rather_than_split_a_wide_character_at_the_bound() {
    // Two columns are used and one is left, but the next character needs two,
    // so the last column is blanked instead of half-drawn.
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_nputs(ctx, 3, default_cell(), |out| {
                out.bytes(b"ab");
                out.bytes(WIDE);
                out.bytes(b"c");
            })
        })
    };

    assert_eq!(row_bytes(&rows[0]), b"ab");
    assert_eq!(
        rows[0][2].data.data[..usize::from(rows[0][2].data.size)],
        *b" ",
        "the refused character left something other than a blank",
    );
}

#[test]
fn nputs_newline_starts_the_next_line_at_column_zero() {
    let rows = unsafe {
        render(10, 3, |ctx| {
            screen_write_cursormove(ctx, 4, 0, 0);
            screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"ab\ncd"))
        })
    };

    assert_eq!(row_bytes(&rows[0]), b"    ab");
    assert_eq!(row_bytes(&rows[1]), b"cd");
}

#[test]
fn nputs_charset_toggle_applies_to_everything_after_it() {
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"a\x01b\x01c"))
        })
    };

    assert_eq!(
        row_bytes(&rows[0]),
        b"abc",
        "the toggle itself took a column"
    );
    let charset: Vec<bool> = occupied(&rows[0])
        .iter()
        .map(|cell| cell.attr as i32 & GRID_ATTR_CHARSET != 0)
        .collect();
    assert_eq!(charset, [false, true, false]);
}

#[test]
fn nputs_keeps_a_combining_character_with_the_one_it_follows() {
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_nputs(ctx, -1, default_cell(), |out| {
                out.bytes(b"e");
                out.bytes(COMBINING_ACUTE);
            })
        })
    };

    let written = occupied(&rows[0]);
    assert_eq!(written.len(), 1, "the accent took a cell of its own");
    assert_eq!(
        written[0].data.data[..usize::from(written[0].data.size)],
        *b"e\xcc\x81",
    );
}

#[test]
fn nputs_bytes_ends_the_message_at_its_first_nul() {
    // `window_copy_add` hands its assembled line straight to this entry, and
    // the C string `xvasprintf` produced ended here too.
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_nputs_bytes(ctx, 0, default_cell(), b"ab\0cd")
        })
    };
    assert_eq!(row_bytes(&rows[0]), b"ab");
}

#[test]
fn text_wraps_at_a_space_and_reports_that_it_all_fitted() {
    // Four lines are offered for three lines of text: landing on the last line
    // with nothing more to come is itself a failure, so the room has to be
    // there for the caller to be told everything fitted.
    let mut fitted = 0;
    let rows = unsafe {
        render(10, 4, |ctx| {
            fitted = screen_write_text(ctx, 0, 6, 4, 0, default_cell(), |out| {
                out.bytes(b"one two three")
            });
        })
    };

    assert_eq!(fitted, 1);
    assert_eq!(row_bytes(&rows[0]), b"one");
    assert_eq!(row_bytes(&rows[1]), b"two");
    assert_eq!(row_bytes(&rows[2]), b"three");
}

#[test]
fn text_reports_the_part_that_did_not_fit() {
    let mut fitted = 1;
    let rows = unsafe {
        render(10, 3, |ctx| {
            fitted = screen_write_text(ctx, 0, 6, 1, 0, default_cell(), |out| {
                out.bytes(b"one two three")
            });
        })
    };

    assert_eq!(fitted, 0, "a message that was cut short reported success");
    assert_eq!(row_bytes(&rows[0]), b"one");
}

#[test]
fn text_breaks_on_a_newline_in_the_message() {
    let rows = unsafe {
        render(10, 2, |ctx| {
            screen_write_text(ctx, 0, 10, 2, 0, default_cell(), |out| out.bytes(b"ab\ncd"));
        })
    };

    assert_eq!(row_bytes(&rows[0]), b"ab");
    assert_eq!(row_bytes(&rows[1]), b"cd");
}

#[test]
fn puts_writes_a_message_that_needs_no_bound() {
    let rows = unsafe {
        render(10, 1, |ctx| {
            screen_write_puts(ctx, default_cell(), |out| {
                out.bytes(b"ab");
                out.bytes(WIDE);
            })
        })
    };

    assert_eq!(row_bytes(&rows[0]), b"ab\xe4\xb8\x96");
    assert_eq!(
        unsafe {
            screen_write_strlen(|out| {
                out.bytes(b"ab");
                out.bytes(WIDE);
            })
        },
        4,
        "what was written and what was measured disagree",
    );
}
