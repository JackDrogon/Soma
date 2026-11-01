use soma_kernel::attributes::CellAttributes;
use soma_kernel::cell::{CLEARED_CELL, Cell, CellFlags, DEFAULT_CELL, GRID_DEFAULT_CELL, flag_names};
use soma_kernel::colour::colour::Colour;
use soma_kernel::link::LinkId;
use soma_kernel::packed_char::PackedUtf8Char;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::utf8::utf8_char::Utf8Char;

use super::history_clock::HistoryClock;
use super::packed_cell::{PackedCell, colour_needs_extended_cell, packed_colour, unpacked_colour};

/// One grid line (tmux `struct grid_line`): its stored cells, the extended
/// cells they refer to, and per-line state.
/// Extended indexes are local to this line. The used count retains tmux's `u16`
/// truncation; reflow replaces consumed rows with an empty `DEAD` sentinel.
#[derive(Default)]
pub struct Line {
    /// One entry per stored column; the length is tmux's `cellsize`.
    cells: Vec<PackedCell>,
    /// Cells too wide for a [`PackedCell`], found by
    /// [`PackedCell::extended_index`]; the length is tmux's `extdsize`.
    extended: Vec<ExtendedCell>,
    /// Columns up to the last one written (tmux `cellused`).
    used: u16,
    /// Seconds since role startup plus one; zero means no recorded history time.
    time: u32,
    marks: Osc133Marks,
    flags: LineFlags,
}

impl Clone for Line {
    fn clone(&self) -> Self {
        Self {
            cells: self
                .cells
                .clone(),
            extended: self
                .extended
                .clone(),
            used: self.used,
            time: self.time,
            marks: self.marks,
            flags: self.flags,
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.cells
            .clone_from(&source.cells);
        self.extended
            .clone_from(&source.extended);
        self.used = source.used;
        self.time = source.time;
        self.marks = source.marks;
        self.flags = source.flags;
    }
}
bitflags::bitflags! {
    /// Per-line state (tmux `GRID_LINE_*`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct LineFlags: u16 {
        /// The line continues onto the next.
        const WRAPPED = 0x1;
        /// A cell on the line is stored in extended entries.
        const EXTENDED = 0x2;
        /// Emptied by reflow; skipped when joining lines.
        const DEAD = 0x4;
        /// Contains a primary shell-prompt mark at the recorded prompt column.
        const START_PROMPT = 0x8;
        /// Contains a continuation-prompt mark at the recorded prompt column.
        const SECOND_PROMPT = 0x10;
        /// Contains the OSC 133 start of command input at the recorded command column.
        const START_COMMAND = 0x20;
        /// Contains the OSC 133 start of command output at the recorded output-start column.
        const START_OUTPUT = 0x40;
        /// Contains the OSC 133 end of command output and its exit status.
        const END_OUTPUT = 0x80;
        /// A cell on the line has a hyperlink.
        const HYPERLINK = 0x100;
    }
}
impl LineFlags {
    /// Shell-integration marks (tmux `GRID_LINE_OSC133_FLAGS`).
    pub const OSC133: Self = Self::START_PROMPT
        .union(Self::SECOND_PROMPT)
        .union(Self::START_COMMAND)
        .union(Self::START_OUTPUT)
        .union(Self::END_OUTPUT);

    /// Formats row-state flags in capture-debug order, or `NONE` when empty.
    /// Port of `grid_line_flags_string()`.
    pub fn names(self) -> String {
        flag_names(
            LINE_FLAG_NAMES
                .iter()
                .copied(),
            |flag| self.contains(flag),
        )
    }
}
/// A line's OSC 133 shell-integration marks: the columns where the prompt,
/// command and output start and end, and the command's exit status.
/// Mirrors the mark fields of `struct grid_line`; the corresponding [`LineFlags`]
/// determine which positions are meaningful, so zero can also be a valid column.
#[derive(Copy, Clone, Default)]
pub struct Osc133Marks {
    /// Zero-based cell column of the primary or continuation prompt mark.
    pub prompt_column: u16,
    /// Zero-based cell column where shell command input starts.
    pub command_column: u16,
    /// Zero-based cell column where command output starts.
    pub output_start_column: u16,
    /// Zero-based cell column where command output ends.
    pub output_end_column: u16,
    /// Command result associated with the end-output mark, in the range 0 through 255.
    pub exit_status: u8,
}
/// A cell kept whole because it does not fit a [`PackedCell`] (tmux
/// `struct grid_extd_entry`).
/// Owned by one line and addressed through that line's packed indexes; character
/// identities refer to the grid's shared registry, except tabs which store width.
#[derive(Copy, Clone, Default)]
pub(crate) struct ExtendedCell {
    /// The character as a `PackedUtf8Char`, or the width of a tab cell.
    character: PackedUtf8Char,
    attributes: CellAttributes,
    flags: CellFlags,
    foreground: Colour,
    background: Colour,
    underline_colour: Colour,
    link: Option<LinkId>,
}

impl ExtendedCell {
    /// Replaces the packed character identity or tab width in this extended entry.
    pub(crate) fn set_character(&mut self, character: PackedUtf8Char) {
        self.character = character;
    }
}

impl Line {
    /// Borrows packed column storage without changing its allocation.
    pub(crate) fn cells(&self) -> &Vec<PackedCell> {
        &self.cells
    }

    /// Borrows packed column storage for grid growth and column updates.
    pub(crate) fn cells_mut(&mut self) -> &mut Vec<PackedCell> {
        &mut self.cells
    }

    /// The stored history timestamp relative to role startup, or zero when unstamped.
    pub(crate) fn time(&self) -> u32 {
        self.time
    }

    /// Replaces the stored relative history timestamp without recomputing it from a clock.
    pub(crate) fn set_stored_time(&mut self, time: u32) {
        self.time = time;
    }

    /// Per-line state, including wrapping and shell-integration markers.
    pub fn flags(&self) -> LineFlags {
        self.flags
    }

    /// Replaces line-state flags while retaining cell storage and shell marks.
    pub(crate) fn set_flags(&mut self, flags: LineFlags) {
        self.flags = flags;
    }

    /// The columns and exit status associated with shell-integration markers.
    pub fn marks(&self) -> Osc133Marks {
        self.marks
    }

    /// Replaces shell-integration positions and status without changing line flags.
    pub(crate) fn set_marks(&mut self, marks: Osc133Marks) {
        self.marks = marks;
    }

    /// Columns up to the last one written (tmux `cellused`).
    #[inline]
    pub fn used_cell_count(&self) -> u32 {
        u32::from(self.used)
    }
    /// Columns stored, written or not (tmux `cellsize`).
    #[inline]
    pub fn stored_cell_count(&self) -> u32 {
        self.cells
            .len() as u32
    }
    /// Cells kept whole in extended storage (tmux `extdsize`).
    #[inline]
    pub fn extended_cell_count(&self) -> u32 {
        self.extended
            .len() as u32
    }
    /// The stored cell at column `x`, which must be below
    /// [`Self::stored_cell_count`].
    #[inline]
    pub fn packed_cell(&self, x: u32) -> &PackedCell {
        &self.cells[x as usize]
    }

    /// Whether column `x` already holds `cell`, using the packed-cell fast
    /// path so the terminal can skip drawing it again.
    pub(crate) fn holds_cell(&self, x: u32, cell: &Cell) -> bool {
        if x >= self.stored_cell_count() {
            return cell == &GRID_DEFAULT_CELL;
        }
        let stored = self.packed_cell(x);
        // The packed entry holds the low byte of the C colour encoding.
        stored
            .flags()
            .bits()
            & CellFlags::EXTENDED.bits()
            == 0
            && cell
                .flags
                .bits()
                == stored
                    .flags()
                    .bits()
            && cell
                .attributes
                .bits()
                == stored.attributes() as u16
            && i32::from(cell.foreground) == stored.foreground() as i32
            && i32::from(cell.background) == stored.background() as i32
            && cell
                .character
                .width()
                == 1
            && cell
                .character
                .len()
                == 1
            && *stored.character()
                == cell
                    .character
                    .first_byte()
    }
    /// The character of an extended `cell` as a `PackedUtf8Char`, or its width for a
    /// tab cell.
    /// Requires an extended entry belonging to this line with a valid index.
    #[inline]
    pub fn extended_character(&self, cell: &PackedCell) -> PackedUtf8Char {
        self.extended[cell.extended_index()].character
    }
    /// The cell at column `x`: the default cell past the stored columns.
    /// Uses this line's character registry to unpack extended identities; an invalid
    /// extended index also yields the default cell. Port of `grid_get_cell1()`.
    pub(crate) fn cell_at(&self, characters: &LoggedCharacterTable, x: u32) -> Cell {
        if x >= self.stored_cell_count() {
            return DEFAULT_CELL;
        }
        let entry = self.cells[x as usize];
        if !entry.is_extended() {
            let flags = entry.flags();
            return Cell {
                character: Utf8Char::from_byte(*entry.character()),
                attributes: CellAttributes::from_bits_retain(u16::from(entry.attributes())),
                flags: flags.difference(CellFlags::FOREGROUND_256 | CellFlags::BACKGROUND_256),
                foreground: unpacked_colour(entry.foreground(), flags.contains(CellFlags::FOREGROUND_256)),
                background: unpacked_colour(entry.background(), flags.contains(CellFlags::BACKGROUND_256)),
                underline_colour: Colour::Default,
                link: None,
            };
        }
        let Some(extended) = self
            .extended
            .get(entry.extended_index())
        else {
            return DEFAULT_CELL;
        };
        let mut cell = Cell {
            character: Utf8Char::EMPTY,
            attributes: extended.attributes,
            flags: extended.flags,
            foreground: extended.foreground,
            background: extended.background,
            underline_colour: extended.underline_colour,
            link: extended.link,
        };
        if cell
            .flags
            .contains(CellFlags::TAB)
        {
            cell.set_tab(extended.character);
        } else {
            cell.character = characters.unpack(extended.character);
        }
        cell
    }
    /// When this line was last written to the bottom of history, or zero if it
    /// never was.
    /// Returns epoch seconds using the role's start time. Port of `grid_line_time()`.
    pub fn time_seconds(&self, start_time_seconds: i64) -> i64 {
        if self.time == 0 {
            return 0;
        }
        start_time_seconds + i64::from(self.time) - 1
    }

    /// Adds markers without discarding unrelated line state.
    pub fn insert_flags(&mut self, flags: LineFlags) {
        self.flags
            .insert(flags);
    }
    /// Removes only the requested markers, retaining all other line state.
    pub fn remove_flags(&mut self, flags: LineFlags) {
        self.flags
            .remove(flags);
    }
    /// Restore shell-integration metadata after a line clear replaces its storage.
    pub(crate) fn restore_shell_marks(&mut self, flags: LineFlags, marks: Osc133Marks) {
        self.flags
            .insert(flags);
        self.marks = marks;
    }
    /// A new prompt may share a row with the preceding output's end marker.
    pub(crate) fn start_prompt(&mut self, column: u16) {
        self.marks
            .prompt_column = column;
        self.flags
            .insert(LineFlags::START_PROMPT);
    }
    /// A continuation prompt changes its column without clearing other marks.
    pub(crate) fn mark_prompt(&mut self, column: u16, secondary: bool) {
        self.flags
            .insert(if secondary {
                LineFlags::SECOND_PROMPT
            } else {
                LineFlags::START_PROMPT
            });
        self.marks
            .prompt_column = column;
    }
    /// Records the OSC 133 command-start column without clearing other marks.
    pub(crate) fn start_command(&mut self, column: u16) {
        self.flags
            .insert(LineFlags::START_COMMAND);
        self.marks
            .command_column = column;
    }
    /// Records the OSC 133 output-start column without clearing other marks.
    pub(crate) fn start_output(&mut self, column: u16) {
        self.flags
            .insert(LineFlags::START_OUTPUT);
        self.marks
            .output_start_column = column;
    }
    /// Records the OSC 133 output-end column and exit status, retaining earlier marks.
    pub(crate) fn end_output(&mut self, column: u16, status: u8) {
        self.flags
            .insert(LineFlags::END_OUTPUT);
        self.marks
            .output_end_column = column;
        self.marks
            .exit_status = status;
    }

    /// Stores `cell` whole in the extended cell of column `x`, which gets one
    /// if it has none, and returns it for the caller to adjust.
    /// Requires a stored column and its character registry; updates extended/link
    /// line flags and terminates on an invalid existing index, as tmux does.
    /// Port of `grid_extended_cell()`.
    pub(super) fn store_extended_cell(
        &mut self,
        characters: &LoggedCharacterTable,
        x: usize,
        cell: &Cell,
    ) -> &mut ExtendedCell {
        let flags = cell
            .flags
            .difference(CellFlags::CLEARED);
        let link = cell.link;
        if !self.cells[x].is_extended() {
            self.new_extended_cell(x, flags);
        } else if self.cells[x].extended_index()
            >= self
                .extended
                .len()
        {
            soma_platform::fatalx!("offset too big");
        }
        self.flags
            .insert(LineFlags::EXTENDED);
        if link.is_some() {
            self.flags
                .insert(LineFlags::HYPERLINK);
        }
        let character = if cell
            .flags
            .contains(CellFlags::TAB)
        {
            PackedUtf8Char::from(
                cell.character
                    .width(),
            )
        } else {
            characters
                .pack_or_blank(&cell.character)
                .1
        };
        let index = self.cells[x].extended_index();
        let extended = &mut self.extended[index];
        *extended = ExtendedCell {
            character,
            attributes: cell.attributes,
            flags,
            foreground: cell.foreground,
            background: cell.background,
            underline_colour: cell.underline_colour,
            link,
        };
        extended
    }
    /// Clears column `x` to a space in `background`. The column keeps its
    /// extended cell for reuse unless it was `moved`: then another column now
    /// refers to that cell.
    /// Requires a stored column and its character registry. Port of `grid_clear_cell()`.
    pub(super) fn clear_cell(
        &mut self,
        characters: &LoggedCharacterTable,
        x: usize,
        background: Colour,
        moved: bool,
    ) {
        let old_index = self.cells[x].extended_index();
        let had_extended = self.cells[x].is_extended();
        self.cells[x] = PackedCell::CLEARED;
        if !moved
            && had_extended
            && old_index
                < self
                    .extended
                    .len()
        {
            self.cells[x]
                .flags_mut()
                .insert(CellFlags::EXTENDED);
            self.cells[x].set_extended_index(old_index);
            let extended = self.store_extended_cell(characters, x, &CLEARED_CELL);
            if background != Colour::Default {
                extended.background = background;
            }
        } else if background != Colour::Default {
            if colour_needs_extended_cell(background) {
                self.new_extended_cell(x, self.cells[x].flags());
                self.store_extended_cell(characters, x, &CLEARED_CELL)
                    .background = background;
            } else {
                let (byte, is_palette) = packed_colour(background);
                let entry = &mut self.cells[x];
                if is_palette {
                    entry
                        .flags_mut()
                        .insert(CellFlags::BACKGROUND_256);
                }
                entry.payload_mut()[PackedCell::BACKGROUND] = byte;
            }
        }
    }
    /// Counts columns up to `end` as used.
    pub(super) fn extend_used(&mut self, end: u32) {
        if end > self.used_cell_count() {
            self.used = truncated_used_count(end);
        }
    }
    /// Stamps the line with the current time: seconds since the server
    /// started, plus one so that zero can mean no time.
    /// Port of `grid_line_set_time()`; uses the supplied role's clock facts.
    pub(super) fn set_time(&mut self, clock: HistoryClock) {
        let (now, started) = (clock.current_time, clock.start_time_seconds);
        self.time = if now == 0 { 0 } else { (now - started + 1) as u32 };
    }
    /// Drops unreferenced extended cells before this line enters history, keeping column order.
    /// Rewrites packed indexes to the replacement storage. Port of `grid_compact_line()`.
    pub(super) fn compact_extended_cells(&mut self) {
        if self
            .extended
            .is_empty()
        {
            return;
        }
        let mut compacted = Vec::new();
        for entry in &mut self.cells {
            if entry.is_extended() {
                compacted.push(self.extended[entry.extended_index()]);
                entry.set_extended_index(compacted.len() - 1);
            }
        }
        self.extended = compacted;
    }
    /// Keeps only the first `count` columns, all counted as used, as reflow
    /// does when it moves the rest of a line elsewhere.
    pub(super) fn truncate_to_used(&mut self, count: u32) {
        self.used = truncated_used_count(count);
        self.cells
            .truncate(usize::from(self.used));
    }
    /// Transfer markers within a consumed reflow segment and shift the remaining source columns.
    /// The last segment also receives markers at or beyond its cell end, including an empty output end.
    pub(super) fn move_shell_marks_to(&mut self, target: &mut Line, target_column: u32, count: u32, last: bool) {
        let source = &mut self.marks;
        let destination = &mut target.marks;
        for (flags, source_column, destination_column) in [
            (
                LineFlags::START_PROMPT | LineFlags::SECOND_PROMPT,
                &mut source.prompt_column,
                &mut destination.prompt_column,
            ),
            (LineFlags::START_COMMAND, &mut source.command_column, &mut destination.command_column),
            (LineFlags::START_OUTPUT, &mut source.output_start_column, &mut destination.output_start_column),
            (LineFlags::END_OUTPUT, &mut source.output_end_column, &mut destination.output_end_column),
        ] {
            let flags = self
                .flags
                .intersection(flags);
            if flags.is_empty() {
                continue;
            }
            if !last && u32::from(*source_column) >= count {
                *source_column -= count as u16;
                continue;
            }
            // OSC 133 columns retain their u16 representation during reflow, as when first recorded.
            *destination_column = (target_column + u32::from(*source_column)) as u16;
            target
                .flags
                .insert(flags);
            self.flags
                .remove(flags);
            *source_column = 0;
            if flags == LineFlags::END_OUTPUT {
                destination.exit_status = source.exit_status;
                source.exit_status = 0;
            }
        }
    }
    /// Empties a consumed source slot, including its metadata, leaving only the
    /// `DEAD` marker so the reflow scan skips it. Port of `grid_reflow_dead()`.
    pub(super) fn retire_reflow_line(&mut self) {
        *self = Line {
            flags: LineFlags::DEAD,
            ..Line::default()
        };
    }

    /// Gives column `x` a new extended cell for the caller to fill.
    /// Requires a stored column, appends a slot and updates its packed index/flags.
    /// Port of `grid_get_extended_cell()`.
    fn new_extended_cell(&mut self, x: usize, flags: CellFlags) {
        self.extended
            .push(ExtendedCell::default());
        let entry = &mut self.cells[x];
        entry.set_extended_index(
            self.extended
                .len()
                - 1,
        );
        entry.set_flags(flags.union(CellFlags::EXTENDED));
    }
}
/// tmux's cellused is a u16 and discards the high bits.
fn truncated_used_count(count: u32) -> u16 {
    count as u16
}
const LINE_FLAG_NAMES: [(LineFlags, &str); 9] = [
    (LineFlags::WRAPPED, "WRAPPED"),
    (LineFlags::EXTENDED, "EXTENDED"),
    (LineFlags::DEAD, "DEAD"),
    (LineFlags::START_PROMPT, "START_PROMPT"),
    (LineFlags::SECOND_PROMPT, "SECOND_PROMPT"),
    (LineFlags::START_COMMAND, "START_COMMAND"),
    (LineFlags::START_OUTPUT, "START_OUTPUT"),
    (LineFlags::END_OUTPUT, "END_OUTPUT"),
    (LineFlags::HYPERLINK, "HYPERLINK"),
];

#[cfg(test)]
mod tests {
    use super::{Colour, GRID_DEFAULT_CELL, LineFlags, LinkId};
    use crate::test_fixtures::grid::standalone_grid;

    /// tmux keeps its -1 whole in an extended entry.
    #[test]
    fn unset_is_kept_whole_in_an_extended_entry() {
        let mut cell = GRID_DEFAULT_CELL;
        cell.foreground = Colour::Unset;
        cell.background = Colour::Unset;
        cell.underline_colour = Colour::Unset;
        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, &cell);
        let entry = grid
            .line(0)
            .extended[0];
        let read = grid.cell(0, 0);
        assert_eq!(
            (entry.foreground, entry.background, entry.underline_colour),
            (Colour::Unset, Colour::Unset, Colour::Unset)
        );
        assert_eq!(
            (read.foreground, read.background, read.underline_colour),
            (Colour::Unset, Colour::Unset, Colour::Unset)
        );
    }

    #[test]
    fn a_cell_link_survives_extended_storage() {
        let mut cell = GRID_DEFAULT_CELL;
        cell.link = LinkId::try_from(7).ok();

        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, &cell);
        let line = grid
            .line(0)
            .clone();
        let read = grid.cell(0, 0);
        let stored_link = line.extended[0].link;
        let line_flags = line.flags();
        assert_eq!(read.link, cell.link);
        // The extended entry holds the link and the line is marked linked.
        assert_eq!(stored_link, cell.link);
        assert!(line_flags.contains(LineFlags::HYPERLINK));

        // A cell without a link stays packed and reads back without one.
        let mut grid = standalone_grid(4, 1, 0);
        grid.set_cell(0, 0, &GRID_DEFAULT_CELL);
        let read = grid.cell(0, 0);
        let extended = grid
            .line(0)
            .extended_cell_count()
            != 0;
        assert_eq!((read.link, extended), (None, false));
    }

    mod line_metadata {
        use super::super::{Line, LineFlags};

        #[test]
        fn line_time_keeps_zero_and_ignores_later_current_time() {
            use crate::grid::history_clock::HistoryClock;

            let mut line = Line::default();
            let clock = HistoryClock {
                current_time: 120,
                start_time_seconds: 100,
            };
            assert_eq!(line.time_seconds(clock.start_time_seconds), 0);
            line.set_time(clock);
            assert_eq!(line.time_seconds(clock.start_time_seconds), 120);
            let later = HistoryClock {
                current_time: 900,
                ..clock
            };
            assert_eq!(line.time_seconds(later.start_time_seconds), 120);
        }

        /// Given a new line, when its metadata is read, then all flags, marks and time are zero.
        #[test]
        fn default_metadata_is_empty() {
            // Given / When
            let line = Line::default();

            // Then
            assert_eq!(line.flags, LineFlags::empty());
            assert_eq!(line.time, 0);
            assert_eq!(
                line.marks
                    .prompt_column,
                0
            );
            assert_eq!(
                line.marks
                    .command_column,
                0
            );
            assert_eq!(
                line.marks
                    .output_start_column,
                0
            );
            assert_eq!(
                line.marks
                    .output_end_column,
                0
            );
            assert_eq!(
                line.marks
                    .exit_status,
                0
            );
        }
    }
}
