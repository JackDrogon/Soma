use super::*;
use crate::terminal::utf8::Utf8State;

fn format_is_word_separator(utf8: &Utf8State, word_separators: &[u8], cell: &Cell) -> bool {
    let listed = utf8.contains(word_separators, &cell.character);
    listed
        || cell
            .flags
            .contains(CellFlags::TAB)
        || cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                == b' '
}
/// The scratch array the two grid walks below filled cell by cell, and the walk
/// `utf8_tocstr` then made over it.
///
/// C kept whole `Utf8Char` cells and only turned them into bytes at the end,
/// where that second walk stopped at the first cell whose `size` was 0: the
/// terminator slot written past the last cell, but equally a collected cell
/// that carries no bytes of its own. Appending each cell's bytes as it arrives
/// keeps that rule at the step which decides it, and leaves one buffer where C
/// grew two.
struct GridCells {
    bytes: Vec<u8>,
    /// Cells collected, not bytes: C produced a value as soon as one cell had
    /// been appended, including a cell that contributed nothing.
    collected: usize,
    /// Set by the first zero-size cell, which ends `utf8_tocstr`'s walk. Later
    /// cells are still collected, but none of their bytes are visible.
    ended: bool,
}

impl GridCells {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            collected: 0,
            ended: false,
        }
    }

    /// Appends one cell.
    ///
    /// A refused growth still ends the process under `xreallocarray`'s own
    /// diagnostic rather than aborting inside the allocator. The size reported
    /// is this buffer's: the bytes are owned here now, so neither the cell array
    /// nor `utf8_tocstr`'s second buffer is allocated any more.
    fn push(&mut self, data: &Utf8Char) {
        self.collected += 1;
        if self.ended {
            return;
        }
        if data.is_empty() {
            self.ended = true;
            return;
        }

        let appended = data.as_bytes();
        if self
            .bytes
            .try_reserve(appended.len())
            .is_err()
        {
            // `errno` is the refused allocation's, as it was when `reallocarray`
            // returned NULL under C.
            crate::fatal!(
                nix::errno::Errno::ENOMEM,
                "xreallocarray: allocating {} bytes",
                self.bytes
                    .len()
                    + appended.len(),
            );
        }
        self.bytes
            .extend_from_slice(appended);
    }

    /// The collected value, or nothing when the walk reached no cell at all.
    /// That is how C told a missing word or line from an empty one, so a walk
    /// that collected only zero-size cells still has a value.
    ///
    /// The bytes are already owned here. What remains is the terminated copy
    /// `utf8_tocstr` finished with `xreallocarray`, cut at the first NUL the way
    /// a C string reader stops. That failure is not `xvasprintf`: this value was
    /// not composed by a format callback.
    fn into_value(self) -> Option<CString> {
        if self.collected == 0 {
            return None;
        }
        Some(reallocated_value(self.bytes))
    }
}

/// The word at given coordinates: the cells around them that no word separator
/// interrupts, following a wrapped line in either direction.
pub fn format_grid_word(core: &CoreState, grid: &Grid, x: u32, y: u32) -> Option<CString> {
    let word_separators = option_string(core, OptionOwner::GlobalSession, b"word-separators");
    grid_word(grid, &word_separators, x, y)
}

pub(super) fn grid_word(grid: &Grid, word_separators: &[u8], mut x: u32, mut y: u32) -> Option<CString> {
    let utf8 = grid.utf8();
    // Step 1: walk back to the separator in front of the word. Reaching the
    // start of the text instead leaves `found` unset, so the collecting walk
    // starts on the current cell rather than after it.
    let mut found = false;
    loop {
        let cell = grid.cell(x, y);
        if !cell
            .flags
            .contains(CellFlags::PADDING)
            && format_is_word_separator(utf8, word_separators, &cell)
        {
            found = true;
            break;
        }
        if x == 0 {
            if y == 0 {
                break;
            }
            let line = grid.line(y - 1);
            if !line
                .flags
                .contains(LineFlags::WRAPPED)
            {
                break;
            }
            y -= 1;
            x = grid.line_length(y);
            if x == 0 {
                break;
            }
        }
        x -= 1;
    }

    // Step 2: collect forward until the next separator or the end of the
    // wrapped line. Padding cells belong to the character before them, so they
    // are stepped over rather than collected.
    let mut cells = GridCells::new();
    loop {
        if found {
            let end = grid.line_length(y);
            if end == 0 || x == end - 1 {
                if y == grid.history_size + grid.height - 1 {
                    break;
                }
                let line = grid.line(y);
                if !line
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                y += 1;
                x = 0;
            } else {
                x += 1;
            }
        }
        found = true;

        let cell = grid.cell(x, y);
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            continue;
        }
        if format_is_word_separator(utf8, word_separators, &cell) {
            break;
        }
        cells.push(&cell.character);
    }
    cells.into_value()
}

/// The line at the given coordinate, up to its last used cell.
pub fn format_grid_line(grid: &Grid, y: u32) -> Option<CString> {
    let mut cells = GridCells::new();

    let mut x = 0 as u32;
    while x < grid.line_length(y) {
        let gc = grid.cell(x, y);
        if !gc
            .flags
            .contains(CellFlags::PADDING)
        {
            if gc
                .flags
                .contains(CellFlags::TAB)
            {
                // A tab reads back as the tab itself, not as the spacing the
                // cell holds.
                let tab = Utf8Char::from_byte(b'\t');
                cells.push(&tab);
            } else {
                cells.push(&gc.character);
            }
        }
        x += 1;
    }
    cells.into_value()
}

/// The hyperlink at given coordinates, or nothing when the cell carries none.
pub fn format_grid_hyperlink(grid: &Grid, mut x: u32, y: u32, screen: &Screen) -> Option<CString> {
    // A padding cell continues the character to its left, which is the cell
    // that carries the link.
    let gc = loop {
        let gc = grid.cell(x, y);
        if !gc
            .flags
            .contains(CellFlags::PADDING)
        {
            break gc;
        }
        if x == 0 as u32 {
            return None;
        }
        x -= 1;
    };

    let links = screen
        .hyperlinks
        .as_ref()?;
    let hyperlink = links.get(gc.link?)?;
    Some(copied_hyperlink(hyperlink.uri()))
}

/// The URI `xstrdup` used to return.
///
/// A refused copy ends under that diagnostic. [`copied_value`] reports
/// `xvasprintf`, which is the callback helper, not this site.
fn copied_hyperlink(uri: &[u8]) -> CString {
    let mut owned = Vec::new();
    if owned
        .try_reserve_exact(uri.len() + 1)
        .is_err()
    {
        crate::fatal!(nix::errno::Errno::ENOMEM, "xstrdup");
    }
    owned.extend_from_slice(uri);
    owned.push(0);
    CString::from_vec_with_nul(owned).expect("a stored hyperlink contains no NUL")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::test_support::GridFixture;
    use crate::terminal::grid::grid_default_cell;
    use crate::terminal::hyperlinks::Hyperlinks;

    #[test]
    fn a_word_is_the_run_of_cells_around_the_coordinate() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"one two three");
        assert_eq!(grid.word(5, 0), Some(b"two".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"one".to_vec()));
    }

    #[test]
    fn a_word_stops_at_a_separator() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab-cd ef");
        assert_eq!(grid.word(1, 0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(4, 0), Some(b"cd".to_vec()));
    }

    #[test]
    fn a_coordinate_on_a_separator_reads_the_word_after_it() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab-cd");
        assert_eq!(grid.word(2, 0), Some(b"cd".to_vec()));
    }

    #[test]
    fn a_word_on_an_empty_grid_has_no_value() {
        let grid = GridFixture::new(20, 2);
        assert_eq!(grid.word(0, 0), None);
    }

    #[test]
    fn a_word_keeps_wide_and_combining_bytes_once() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
        grid.grid
            .set_padding(1, 0, Colour::Default);
        grid.put(2, 0, "e\u{301}".as_bytes(), 1, CellFlags::empty());
        assert_eq!(
            grid.word(0, 0),
            Some(
                "你e\u{301}"
                    .as_bytes()
                    .to_vec()
            )
        );
        assert_eq!(
            grid.word(1, 0),
            Some(
                "你e\u{301}"
                    .as_bytes()
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_word_follows_a_wrapped_line() {
        let mut grid = GridFixture::new(4, 3);
        grid.write(0, 0, b"abcd");
        grid.wrap(0);
        grid.write(0, 1, b"ef g");
        assert_eq!(grid.word(2, 0), Some(b"abcdef".to_vec()));
        assert_eq!(grid.word(0, 1), Some(b"abcdef".to_vec()));
    }

    #[test]
    fn a_word_does_not_cross_an_unwrapped_line() {
        let mut grid = GridFixture::new(4, 3);
        grid.write(0, 0, b"abcd");
        grid.write(0, 1, b"ef");
        assert_eq!(grid.word(0, 1), Some(b"ef".to_vec()));
    }

    #[test]
    fn a_line_is_read_up_to_its_last_used_cell() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a b c");
        assert_eq!(grid.line(0), Some(b"a b c".to_vec()));
    }

    #[test]
    fn an_empty_line_has_no_value() {
        let grid = GridFixture::new(20, 2);
        assert_eq!(grid.line(0), None);
    }

    #[test]
    fn a_line_skips_padding_cells() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
        grid.grid
            .set_padding(1, 0, Colour::Default);
        grid.put(2, 0, b"x", 1, CellFlags::empty());
        assert_eq!(
            grid.line(0),
            Some(
                "你x"
                    .as_bytes()
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_line_reads_a_tab_cell_as_one_tab() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a");
        let mut cell = grid_default_cell;
        cell.set_tab(4);
        grid.grid
            .set_cell(1, 0, &cell);
        // The columns a tab covers are its padding, as they are on a screen.
        for x in 2..5 {
            grid.grid
                .set_padding(x, 0, Colour::Default);
        }
        grid.write(5, 0, b"b");
        assert_eq!(grid.line(0), Some(b"a\tb".to_vec()));
    }

    #[test]
    fn a_zero_size_cell_ends_the_value_without_removing_it() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab");
        grid.put(2, 0, b"", 2, CellFlags::empty());
        grid.write(3, 0, b"cd");
        assert_eq!(grid.line(0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
    }

    #[test]
    fn a_leading_zero_size_cell_leaves_an_empty_value_rather_than_none() {
        let mut grid = GridFixture::new(20, 2);
        grid.put(0, 0, b"", 2, CellFlags::empty());
        grid.write(1, 0, b"cd");
        assert_eq!(grid.line(0), Some(Vec::new()));
        assert_eq!(grid.word(0, 0), Some(Vec::new()));
    }

    #[test]
    fn a_nul_byte_cell_ends_what_a_reader_sees() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"ab");
        grid.put(2, 0, b"\0", 1, CellFlags::empty());
        grid.write(3, 0, b"cd");
        assert_eq!(grid.line(0), Some(b"ab".to_vec()));
        assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
    }

    fn with_linked_cell(body: impl FnOnce(&mut GridFixture, &Screen)) {
        let mut grid = GridFixture::new(20, 2);
        let mut screen = Screen::default();
        screen.hyperlinks = Some(Hyperlinks::for_core(grid.core()));
        let inner = screen
            .hyperlinks
            .as_ref()
            .expect("the screen has a hyperlink registry")
            .put(b"https://example.invalid/", Some(b"id"));
        let mut cell = grid_default_cell;
        cell.character
            .set_bytes(b"a");
        cell.link = inner;
        grid.grid
            .set_cell(0, 0, &cell);
        body(&mut grid, &screen);
    }

    #[test]
    fn a_hyperlink_is_read_from_the_cell_that_carries_it() {
        with_linked_cell(|grid, screen| {
            let uri = format_grid_hyperlink(&grid.grid, 0, 0, screen);
            assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
        });
    }

    #[test]
    fn a_hyperlink_is_read_through_padding() {
        with_linked_cell(|grid, screen| {
            grid.grid
                .set_padding(1, 0, Colour::Default);
            let uri = format_grid_hyperlink(&grid.grid, 1, 0, screen);
            assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
        });
    }

    #[test]
    fn a_cell_without_a_link_has_no_hyperlink() {
        with_linked_cell(|grid, screen| {
            let uri = format_grid_hyperlink(&grid.grid, 5, 0, screen);
            assert!(uri.is_none(), "an unlinked cell produced a hyperlink");
        });
    }

    #[test]
    fn a_screen_without_hyperlinks_has_no_hyperlink() {
        let mut grid = GridFixture::new(20, 2);
        grid.write(0, 0, b"a");
        let screen = Screen::default();
        let uri = format_grid_hyperlink(&grid.grid, 0, 0, &screen);
        assert!(uri.is_none(), "a screen with no links produced one");
    }

    mod allocation {
        //! Refused reservations keep the grid producer's original fatal diagnostic.
        use super::*;
        use crate::app::log::{log_add_level, log_open};
        use crate::format::test_support::assert_child_started;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        const LINE_CELLS: usize = 2049;
        const FINAL_FAIL_SIZE: usize = LINE_CELLS + 1;
        const URI_LEN: usize = 997;
        const HYPERLINK_FAIL_SIZE: usize = URI_LEN + 1;
        const CHILD_ENV: &str = "SOMA_FORMAT_GRID_ALLOC_FAILURE_CHILD";
        const LINE_CHILD: &str = "format::text::tests::allocation::line_allocation_child";
        const HYPERLINK_CHILD: &str = "format::text::tests::allocation::hyperlink_allocation_child";
        const LOG_PREFIX: &str = "tmux-format-grid-allocation-";
        const PROCEEDED: &str = "proceeded";
        const VALUE: &str = "value";

        #[test]
        fn a_refused_grid_growth_exits_like_fatal() {
            let (fail_size, logical) = line_growth_reservation();
            prove_fatal(
                "format-grid-growth",
                LINE_CHILD,
                fail_size,
                &format!("fatal: Cannot allocate memory: xreallocarray: allocating {logical} bytes"),
            );
        }

        #[test]
        fn a_refused_grid_cstring_exits_like_fatal() {
            prove_fatal(
                "format-grid-cstring",
                LINE_CHILD,
                FINAL_FAIL_SIZE,
                &format!("fatal: Cannot allocate memory: xreallocarray: allocating {FINAL_FAIL_SIZE} bytes"),
            );
        }

        #[test]
        fn a_refused_hyperlink_copy_exits_like_fatal() {
            prove_fatal(
                "format-grid-hyperlink",
                HYPERLINK_CHILD,
                HYPERLINK_FAIL_SIZE,
                "fatal: Cannot allocate memory: xstrdup",
            );
        }

        #[test]
        fn grid_producers_proceed_without_the_injected_failure() {
            prove_proceeds("format-grid-line-proceeds", LINE_CHILD, line_bytes());
            prove_proceeds("format-grid-hyperlink-proceeds", HYPERLINK_CHILD, vec![b'h'; URI_LEN]);
        }

        fn prove_fatal(case: &str, child_test: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);
            let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
            assert_child_started(&output);
            let log = child_log(&run_root, LOG_PREFIX);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}"
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished the producer after a refused allocation"
            );
            assert!(
                !run_root
                    .join(VALUE)
                    .exists(),
                "{case} returned a value after a refused allocation"
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
        }

        fn prove_proceeds(case: &str, child_test: &str, expected: Vec<u8>) {
            let run_root = new_run_root(case);
            let output = run_child(&run_root, CHILD_ENV, child_test, 0, None);
            assert_child_started(&output);
            let log = child_log(&run_root, LOG_PREFIX);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "{case} child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                !log.contains("fatal:"),
                "{case} child reported a fatal without an injected failure:\n{log}"
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "{case} child never finished the producer"
            );
            let value = std::fs::read(run_root.join(VALUE)).expect("failed to read produced value");
            assert_eq!(value, expected, "{case} dropped or rewrote the produced bytes");
            std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
        }

        fn line_growth_reservation() -> (usize, usize) {
            let mut probe = Vec::<u8>::new();
            let mut malloc_size = 0;
            let mut logical = 0;
            for _ in 0..LINE_CELLS {
                let before = probe.capacity();
                probe
                    .try_reserve(1)
                    .expect("probe reserve for the line growth");
                if probe.capacity() != before {
                    malloc_size = probe.capacity();
                    logical = probe.len() + 1;
                }
                probe.push(b'a');
            }
            assert_ne!(
                malloc_size, FINAL_FAIL_SIZE,
                "the growth reservation is the same size as the final copy"
            );
            assert_ne!(
                malloc_size, HYPERLINK_FAIL_SIZE,
                "the growth reservation is the same size as the hyperlink copy"
            );
            (malloc_size, logical)
        }

        fn line_bytes() -> Vec<u8> {
            let mut bytes = vec![b'a'; LINE_CELLS - 1];
            bytes.push(0xff);
            bytes
        }

        #[test]
        fn line_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();
            let mut grid = GridFixture::new(LINE_CELLS as u32, 1);
            for (x, byte) in line_bytes()
                .into_iter()
                .enumerate()
            {
                grid.put(x as u32, 0, &[byte], 1, CellFlags::empty());
            }
            // Keep hyperlink allocations off the reservation under test.
            let links = Hyperlinks::for_core(grid.core());
            arm_interposer();
            let bytes = format_grid_line(&grid.grid, 0)
                .expect("a line of cells has a value")
                .into_bytes();
            assert_eq!(bytes, line_bytes(), "the line producer dropped raw bytes");
            std::fs::write(VALUE, &bytes).expect("failed to record the line value");
            assert_size_zero_sentinel_and_first_nul();
            drop(links);
            std::fs::write(PROCEEDED, b"1").expect("failed to record line progress");
        }

        #[test]
        fn hyperlink_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();
            let mut grid = GridFixture::new(4, 1);
            let mut screen = Screen::default();
            let uri = vec![b'h'; URI_LEN];
            screen.hyperlinks = Some(Hyperlinks::for_core(grid.core()));
            let inner = screen
                .hyperlinks
                .as_ref()
                .expect("the screen has a hyperlink registry")
                .put(&uri, Some(b"id"));
            assert!(inner.is_some(), "the hyperlink registry rejected the URI");
            let mut cell = grid_default_cell;
            cell.character
                .set_bytes(b"a");
            cell.link = inner;
            grid.grid
                .set_cell(0, 0, &cell);
            arm_interposer();
            let bytes = format_grid_hyperlink(&grid.grid, 0, 0, &screen)
                .expect("the linked cell has a hyperlink")
                .into_bytes();
            assert_eq!(bytes, vec![b'h'; URI_LEN], "the hyperlink copy dropped bytes");
            std::fs::write(VALUE, &bytes).expect("failed to record the hyperlink");
            drop(screen);
            std::fs::write(PROCEEDED, b"1").expect("failed to record hyperlink progress");
        }

        fn assert_size_zero_sentinel_and_first_nul() {
            let mut grid = Grid::standalone(8, 1, 0);
            let mut cell = grid_default_cell;
            cell.character = Utf8Char::from_parts(b"", 2);
            grid.set_cell(0, 0, &cell);
            cell.character = Utf8Char::from_parts(b"c", 1);
            grid.set_cell(1, 0, &cell);
            let leading = format_grid_line(&grid, 0);
            assert_eq!(
                leading.map(|value| value.into_bytes()),
                Some(Vec::new()),
                "a leading zero-size cell removed the value"
            );
            let mut grid = Grid::standalone(8, 1, 0);
            for (x, bytes) in [b"a", b"b", b"\0", b"d"]
                .iter()
                .enumerate()
            {
                cell.character = Utf8Char::from_parts(*bytes, 1);
                grid.set_cell(x as u32, 0, &cell);
            }
            let cut = format_grid_line(&grid, 0);
            assert_eq!(
                cut.map(|value| value.into_bytes()),
                Some(b"ab".to_vec()),
                "an embedded NUL did not end what a reader sees"
            );
        }

        fn open_child_log() {
            log_add_level();
            log_open(b"format-grid-allocation");
        }
    }
}
