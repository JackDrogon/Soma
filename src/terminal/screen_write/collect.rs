use super::*;

/// A text run or clear covering columns `x..x + used` on one collected line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CollectItem {
    pub(super) x: u32,
    pub(super) used: u32,
    pub(super) wrapped: bool,
    pub(super) kind: CollectKind,
    pub(super) cell: Cell,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum CollectKind {
    #[default]
    Text,
    Clear {
        background: Colour,
    },
}

/// One line's reusable text storage and non-overlapping runs in column order.
#[derive(Debug, Default)]
pub struct WriteLine {
    data: Vec<u8>,
    items: Vec<CollectItem>,
}

impl WriteLine {
    pub(super) fn clear(&mut self) {
        self.items
            .clear();
    }

    pub(super) fn items(&self) -> &[CollectItem] {
        &self.items
    }

    pub(super) fn remove(&mut self, index: usize) {
        self.items
            .remove(index);
    }

    pub(super) fn text(&self, columns: Range<usize>) -> &[u8] {
        &self.data[columns]
    }

    pub(super) fn push_byte(&mut self, column: u32, columns: u32, byte: u8) {
        if self
            .data
            .is_empty()
        {
            self.data = vec![0; columns as usize];
        }
        self.data[column as usize] = byte;
    }

    pub(super) fn push(&mut self, item: CollectItem) {
        self.items
            .push(item);
    }

    pub(super) fn insert(&mut self, mut item: CollectItem) -> CollectItem {
        match self.trim(item.x, item.used, &mut item.wrapped) {
            Some(index) => self
                .items
                .insert(index, item),
            None => self
                .items
                .push(item),
        }
        item
    }
}

/// The pending ASCII run and the reusable bytes used after ending a screen borrow.
#[derive(Debug, Default)]
pub(super) struct CollectBuffer {
    pending: CollectItem,
}

impl CollectBuffer {
    pub(super) fn pending_width(&self) -> u32 {
        self.pending
            .used
    }

    pub(super) fn wrap(&mut self) {
        self.pending
            .wrapped = true;
    }

    pub(super) fn push(&mut self, screen: &mut Screen, cell: &Cell) {
        if self
            .pending
            .used
            == 0
        {
            self.pending
                .cell = *cell;
        }
        let column = screen.cursor_x
            + self
                .pending
                .used;
        self.pending
            .used += 1;
        let columns = screen
            .grid()
            .width;
        screen
            .write_line_mut(screen.cursor_y)
            .push_byte(
                column,
                columns,
                cell.character
                    .first_byte(),
            );
    }

    pub(super) fn clear(screen: &mut Screen, y: u32, count: u32) {
        for line in &mut screen.write_list[y as usize..(y + count) as usize] {
            line.clear();
        }
    }

    pub(super) fn scroll(screen: &mut Screen, background: Colour) {
        let (upper, lower) = (screen.scroll_upper as usize, screen.scroll_lower as usize);
        let width = screen
            .grid()
            .width;
        crate::log_debug!(
            "screen_write_collect_scroll: at {},{} (region {}-{})",
            screen.cursor_x,
            screen.cursor_y,
            upper,
            lower
        );
        Self::clear(screen, upper as u32, 1);
        // Rotate the emptied top row to the bottom without losing its byte allocation.
        screen.write_list[upper..=lower].rotate_left(1);
        screen.write_list[lower].push(CollectItem {
            x: 0,
            used: width,
            kind: CollectKind::Clear {
                background,
            },
            ..CollectItem::default()
        });
    }

    pub(super) fn insert_clear(&mut self, screen: &mut Screen, x: u32, width: u32, background: Colour) {
        if width == 0 {
            return;
        }
        self.pending
            .x = x;
        self.pending
            .used = width;
        self.pending
            .kind = CollectKind::Clear {
            background,
        };
        screen
            .write_line_mut(screen.cursor_y)
            .insert(mem::take(&mut self.pending));
    }

    pub(super) fn clear_line(&mut self, screen: &mut Screen, width: u32, background: Colour) {
        let line = screen.write_line_mut(screen.cursor_y);
        line.clear();
        self.pending
            .x = 0;
        self.pending
            .used = width;
        self.pending
            .kind = CollectKind::Clear {
            background,
        };
        line.push(mem::take(&mut self.pending));
    }

    fn insert_clears(&mut self, screen: &mut Screen, x: u32, width: u32) {
        let y = screen.cursor_y;
        let mut start = x;
        let mut background = Colour::Default;
        let end = x + width;
        for column in x..end {
            let cell_background = screen
                .grid()
                .view_cell(column, y)
                .background;
            if column == start {
                background = cell_background;
            } else if cell_background != background {
                crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, column - start);
                self.insert_clear(screen, start, column - start, background);
                start = column;
                background = cell_background;
            }
        }
        let column = end.max(x);
        crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, column - start);
        self.insert_clear(screen, start, column - start, background);
    }

    /// Commits the pending run before the writer moves its cursor and arms its offset deadline.
    pub(super) fn commit(&mut self, screen: &mut Screen) -> Option<u32> {
        if self
            .pending
            .used
            == 0
        {
            return None;
        }
        self.pending
            .x = screen.cursor_x;
        let cursor_x = screen.cursor_x;
        let cursor_y = screen.cursor_y;
        let item = screen
            .write_line_mut(cursor_y)
            .insert(mem::take(&mut self.pending));
        let (blanked_start, blanked_width) = {
            let (grid, line) = screen.grid_and_write_line_mut(cursor_y);
            let text = line.text(item.x as usize..(item.x + item.used) as usize);
            crate::log_debug!(
                "screen_write_collect_end: {} {} (at {},{})",
                item.used,
                LogBytes(text),
                cursor_x,
                cursor_y
            );
            let mut cell = Cell::default();
            let (mut start, mut width) = (0, 0);
            if cursor_x != 0 {
                let mut x = cursor_x;
                while x > 0 {
                    cell = grid.view_cell(x, cursor_y);
                    if !cell
                        .flags
                        .contains(CellFlags::PADDING)
                    {
                        break;
                    }
                    grid.clear_cell_keeping_background(x, cursor_y);
                    crate::log_debug!(
                        "screen_write_collect_end: padding erased (before) at {} (cx {})",
                        x,
                        cursor_x
                    );
                    x -= 1;
                }
                if x != cursor_x {
                    if x == 0 {
                        cell = grid.view_cell(0, cursor_y);
                    }
                    if cell
                        .character
                        .width()
                        > 1
                        || cell
                            .flags
                            .contains(CellFlags::PADDING)
                    {
                        grid.clear_cell_keeping_background(x, cursor_y);
                        crate::log_debug!(
                            "screen_write_collect_end: padding erased (before) at {} (cx {})",
                            x,
                            cursor_x
                        );
                    }
                    start = x;
                    width = cursor_x - x;
                }
            }
            grid.view_set_cells(cursor_x, cursor_y, &item.cell, text);
            (start, width)
        };
        if blanked_width != 0 {
            self.insert_clears(screen, blanked_start, blanked_width);
        }
        Some(cursor_x + item.used)
    }

    pub(super) fn clear_tail(&mut self, screen: &mut Screen) {
        let (cursor_x, cursor_y) = (screen.cursor_x, screen.cursor_y);
        let x = {
            let grid = screen.grid_mut();
            let mut x = cursor_x;
            while x < grid.width {
                let cell = grid.view_cell(x, cursor_y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                grid.clear_cell_keeping_background(x, cursor_y);
                crate::log_debug!("screen_write_collect_end: padding erased (after) at {} (cx {})", x, cursor_x);
                x += 1;
            }
            x
        };
        if x != cursor_x {
            self.insert_clears(screen, cursor_x, x - cursor_x);
        }
    }
}

/// Makes room on line `y` for a new item covering `x..x + used`: runs it
/// covers go, runs it partly covers are cut back, and a run it falls inside
/// is split in two. Returns the index the new item takes to keep the line in
/// column order, or `None` for the end. `wrapped` is set when a removed run
/// started the line as a wrapped continuation.
impl WriteLine {
    fn trim(&mut self, x: u32, used: u32, wrapped: &mut bool) -> Option<usize> {
        let items = &mut self.items;
        let start = x;
        let end = x + used - 1;
        let mut index = 0;
        while index < items.len() {
            let item_start = items[index].x;
            let item_end = item_start + items[index].used - 1;
            let log_overlap = |how: &str| {
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} {}-{} {} {}-{}",
                    &items[index],
                    item_start,
                    item_end,
                    how,
                    start,
                    end
                );
            };

            if item_end < start {
                log_overlap("before");
                index += 1;
            } else if item_start > end {
                log_overlap("after");
                return Some(index);
            } else if item_start >= start && item_end <= end {
                log_overlap("inside");
                let removed = items.remove(index);
                if item_start == 0 && removed.wrapped {
                    *wrapped = true;
                }
            } else if item_start < start && item_end >= start && item_end <= end {
                log_overlap("start");
                items[index].used = start - item_start;
                // The "now" log prints one past the end, as tmux does.
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{}",
                    &items[index],
                    items[index].x,
                    items[index].x + items[index].used + 1
                );
                index += 1;
            } else if item_end > end && item_start >= start && item_start <= end {
                log_overlap("end");
                items[index].x = end + 1;
                items[index].used = item_end - end;
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{}",
                    &items[index],
                    items[index].x,
                    items[index].x + items[index].used + 1
                );
                return Some(index);
            } else {
                log_overlap("under");
                // The part after the new item keeps the run's look but not its
                // wrap, which belongs to the run's first column.
                let tail = CollectItem {
                    x: end + 1,
                    used: item_end - end,
                    wrapped: false,
                    kind: items[index].kind,
                    cell: items[index].cell,
                };
                items[index].used = start - item_start;
                items.insert(index + 1, tail);
                let (head, tail) = (&items[index], &items[index + 1]);
                crate::log_debug!(
                    "screen_write_collect_trim: {:p} now {}-{} ({:p}) and {}-{} ({:p})",
                    head,
                    head.x,
                    head.x + head.used - 1,
                    head,
                    tail.x,
                    tail.x + tail.used - 1,
                    tail
                );
                return Some(index + 1);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    //! The callback writer records each tty command's cursor, region, count,
    //! colours, cell and bytes in order, followed by the final grid. The hash
    //! predates the collect queue's representation change and must not move.

    use super::*;
    use crate::app::server_client::Client;
    use crate::config::options::{OptionDef, OptionScope, OptionStore};
    use crate::mux::session::SessionInit;
    use crate::terminal::colour::AnsiColour;
    use crate::terminal::screen_write::test_support::ScreenOptions;
    use crate::terminal::tty_term::TermCaps;
    use std::cell::RefCell;
    use std::io::Write;

    thread_local! {
        static TRANSCRIPT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    fn record(entry: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) {
        TRANSCRIPT
            .with(|transcript| entry(&mut transcript.borrow_mut()))
            .expect("writing to a Vec cannot fail");
    }

    fn record_cell(out: &mut Vec<u8>, cell: &Cell) -> std::io::Result<()> {
        out.extend_from_slice(
            cell.character
                .as_bytes(),
        );
        write!(
            out,
            "/{:x}/{:x}/{:?}/{:?}",
            cell.attributes
                .bits(),
            cell.flags
                .bits(),
            cell.foreground,
            cell.background
        )
    }

    /// Every initialized context reaches the recording client callback.
    fn record_init(_core: &CoreState, _target: WriterTarget, tty_context: &mut TtyCommandContext) {
        tty_context.set_client = Some(skip_recorded_command);
        tty_context.record_commands(record_command);
    }

    /// Records a command without drawing: the fake client has no terminal.
    fn skip_recorded_command(
        _core: &crate::app::core::CoreState,
        _context: &mut TtyCommandContext,
        _client: crate::mux::model::ClientKey,
    ) -> i32 {
        0
    }

    fn record_command(context: &TtyCommandContext, command: TtyCommand<'_>) {
        record(|out| {
            write!(
                out,
                "cmd at {},{} region {}-{} size {}x{} flags {:x} bg {:?}",
                context
                    .cursor()
                    .x,
                context
                    .cursor()
                    .y,
                context.scroll_upper,
                context.scroll_lower,
                context
                    .size()
                    .width,
                context
                    .size()
                    .height,
                context
                    .flags
                    .bits(),
                context.background()
            )?;
            // Only the cells command carries bytes; the others record a count.
            if let TtyCommand::Cells {
                bytes,
                ..
            } = command
            {
                out.extend_from_slice(b" data ");
                out.extend_from_slice(bytes);
            } else {
                let count = match command {
                    TtyCommand::RedrawLine(count)
                    | TtyCommand::InsertCharacters(count)
                    | TtyCommand::DeleteCharacters(count)
                    | TtyCommand::ClearCharacters(count)
                    | TtyCommand::InsertLines(count)
                    | TtyCommand::DeleteLines(count)
                    | TtyCommand::ScrollUp(count)
                    | TtyCommand::ScrollDown(count) => count,
                    _ => 0,
                };
                write!(out, " n {count}")?;
            }
            if let TtyCommand::Cell(cell)
            | TtyCommand::Cells {
                cell,
                ..
            } = command
            {
                out.extend_from_slice(b" cell ");
                record_cell(out, cell)?;
            }
            out.push(b'\n');
            Ok(())
        });
    }

    /// Keeps a fake client attached for every command offered by the writer.
    struct RecordingClient {
        cleanup: std::sync::Weak<crate::app::core::CoreState>,
        key: crate::mux::model::ClientKey,
    }

    impl RecordingClient {
        fn attach(core: &crate::app::core::CoreState) -> Self {
            let model = core.handle();
            let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
            for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                options.set_default(core, OptionDef::find(name).expect("recording session option"));
            }
            let session = core
                .sessions()
                .create(SessionInit {
                    prefix: None,
                    name: Some(b"recording"),
                    cwd: None,
                    environment: Box::default(),
                    options,
                    termios: None,
                });
            let mut owner = Box::new(Client::empty());
            owner.core_handle = Some(model);
            owner
                .tty
                .term = Some(TermCaps::unregistered_for_test());
            let key = core
                .with_registry_mut(|registry| {
                    owner.set_session(registry.session(session));
                    registry.try_insert_client(owner)
                })
                .unwrap_or_else(|_| panic!("recording client registry is full"));
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .expect("recording client is not registered")
                    .model_key = Some(key);
            });
            Self {
                cleanup: core.cleanup_token(),
                key,
            }
        }
    }

    impl Drop for RecordingClient {
        fn drop(&mut self) {
            let core = self
                .cleanup
                .upgrade()
                .expect("recording core outlives its client");
            assert!(core.with_registry_mut(|registry| registry.detach_client(self.key)));
            assert_eq!(core.with_registry_mut(|registry| registry.unpin_client(self.key)), Ok(0));
            let owner = core
                .with_registry_mut(|registry| registry.remove_client(self.key))
                .expect("recording client owner was not removed");
            drop(owner);
        }
    }

    /// Exercises overlapping runs, wraps, wide cells, edits, region scrolls,
    /// oversized scroll counts and text still pending at finish.
    fn drive(writer: &mut ScreenWriter<'_>) {
        let plain = grid_default_cell;
        let mut red = plain;
        red.foreground = Colour::Basic(AnsiColour::Red);
        let blue = Colour::Basic(AnsiColour::Blue);
        type_ascii(writer, b"hello world", &plain);
        writer.collect_end();
        writer.cursor_move(Some(2), Some(0), false);
        type_ascii(writer, b"XY", &red);
        writer.collect_end();
        writer.cursor_move(Some(0), Some(0), false);
        type_ascii(writer, b"ab", &plain);
        writer.collect_end();
        writer.cursor_move(Some(9), Some(0), false);
        type_ascii(writer, b"Z", &red);
        writer.collect_end();
        writer.cursor_move(Some(7), Some(0), false);
        writer.clear_end_of_line(blue);
        writer.cursor_move(Some(1), Some(0), false);
        writer.clear_start_of_line(Colour::Default);

        writer.cursor_move(Some(6), Some(1), false);
        type_ascii(writer, b"wrapping-run", &plain);
        writer.collect_end();
        writer.nputs(-1, &plain, |out| out.bytes("\u{4e16}a".as_bytes()));

        writer.cursor_move(Some(0), Some(3), false);
        type_ascii(writer, b"line3", &plain);
        writer.collect_end();
        writer.insert_line(1, Colour::Default);
        writer.cursor_move(Some(4), Some(3), false);
        type_ascii(writer, b"mid", &red);
        writer.collect_end();
        writer.insert_character(2, blue);
        writer.delete_character(1, Colour::Default);
        writer.clear_character(2, blue);
        writer.delete_line(1, Colour::Default);

        writer.scroll_region(1, 4);
        writer.cursor_move(Some(0), Some(4), false);
        for text in [&b"one"[..], b"two", b"three"] {
            type_ascii(writer, text, &plain);
            writer.collect_end();
            writer.carriage_return();
            writer.linefeed(false, Colour::Default);
        }
        writer.scroll_up(2, blue);
        type_ascii(writer, b"after", &red);
        writer.collect_end();
        writer.linefeed(false, blue);
        writer.scroll_up(9, Colour::Default);
        type_ascii(writer, b"kept", &plain);
        writer.collect_end();

        writer.scroll_region(0, 5);
        writer.cursor_move(Some(3), Some(5), false);
        type_ascii(writer, b"tail", &red);
        writer.collect_end();
        writer.clear_line(blue);
        writer.cursor_move(Some(2), Some(2), false);
        type_ascii(writer, b"pending", &plain);
    }

    fn type_ascii(writer: &mut ScreenWriter<'_>, text: &[u8], template: &Cell) {
        for &byte in text {
            let mut cell = *template;
            cell.character = Utf8Char::from_byte(byte);
            writer.collect_add(&cell);
        }
    }

    fn fnv1a(bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
                // Wraps like C: FNV-1a multiplies modulo 2^64.
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
    }

    /// Given collected text around a query, when parsed, then the reply precedes all TTY commands.
    #[test]
    fn reply_precedes_collected_output() {
        use crate::terminal::input::test_support::ReplyFixture;
        fn record_reply(bytes: &[u8]) {
            record(|out| {
                out.extend_from_slice(b"reply ");
                for byte in bytes {
                    write!(out, "{byte:02x}")?;
                }
                out.push(b'\n');
                Ok(())
            });
        }
        // Given
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = ReplyFixture::new();
        let _client = RecordingClient::attach(fixture.core());
        TRANSCRIPT.with(|transcript| {
            transcript
                .borrow_mut()
                .clear()
        });
        fixture
            .context
            .record_replies(record_reply);
        // When
        fixture.parse_with_callback(b"A\x1b[6nB", Some(record_init));
        // Then
        TRANSCRIPT.with(|transcript| {
            let transcript = transcript.borrow();
            let mut lines = transcript.split(|&byte| byte == b'\n');
            assert_eq!(lines.next(), Some(b"reply 1b5b313b3252".as_slice()), "reply was overtaken");
            let mut data = Vec::new();
            for line in lines {
                if let Some(start) = line
                    .windows(6)
                    .position(|bytes| bytes == b" data ")
                {
                    let bytes = &line[start + 6..];
                    let end = bytes
                        .windows(6)
                        .position(|bytes| bytes == b" cell ")
                        .unwrap();
                    data.extend_from_slice(&bytes[..end]);
                }
            }
            assert_eq!(data, b"AB", "collected bytes changed");
        });
    }

    /// Given collected edits and scrolls, when committed, then output and screen retain the pinned transcript.
    #[test]
    fn collected_output_and_screen_match_the_recorded_snapshot() {
        const COLUMNS: u32 = 12;
        const ROWS: u32 = 6;
        // Given
        let _options = ScreenOptions::install();
        TRANSCRIPT.with(|transcript| {
            transcript
                .borrow_mut()
                .clear()
        });
        let mut screen = Screen::default();
        screen.init(_options.core(), COLUMNS, ROWS, 0);
        // When
        {
            let _client = RecordingClient::attach(_options.core());
            let mut writer = ScreenWriter::start_callback(
                _options.core(),
                &mut screen,
                Some(record_init),
                WriterTarget::Detached,
            );
            drive(&mut writer);
            writer.finish();
        }
        record(|out| {
            writeln!(
                out,
                "cursor {},{} region {}-{}",
                screen.cursor_x, screen.cursor_y, screen.scroll_upper, screen.scroll_lower
            )?;
            for y in 0..ROWS {
                for x in 0..COLUMNS {
                    let cell = screen
                        .grid()
                        .view_cell(x, y);
                    record_cell(out, &cell)?;
                    out.push(b' ');
                }
                out.push(b'\n');
            }
            Ok(())
        });
        screen.free();
        let transcript = TRANSCRIPT.with(|transcript| transcript.take());
        let commands = transcript
            .split(|&byte| byte == b'\n')
            .filter(|line| line.starts_with(b"cmd"))
            .count();
        // Then
        assert_eq!(
            (commands, fnv1a(&transcript)),
            (27, 12_367_494_760_864_814_140),
            "transcript:\n{}",
            String::from_utf8_lossy(&transcript)
        );
    }
}
