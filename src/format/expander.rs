use super::PrettyTime;
use super::callbacks::{BuiltinCallback, append_fixed_float, format_table_get};
use super::draw::{format_trim_left, format_trim_right, format_width};
use super::quoting::{quote_shell, quote_shell_single, quote_style};
use super::regsub::{self, regsub};
use super::time::{LocalTime, clock_string, relative_time, time_difference};
use super::value::{append_decimal, bool_value, composed_value, seconds_value};
use super::{
    FORMAT_CYCLE_PERIOD, FORMAT_LOOP_LIMIT, FORMAT_MAX_PRECISION, FORMAT_MAX_REPEAT, FORMAT_MAX_REPEAT_SIZE,
    FORMAT_MAX_WIDTH, FORMAT_TIME_LIMIT, FORMAT_TIME_LOOP_CHECK, FormatBorrow, FormatContext, FormatFlags,
    FormatQueueItem, FormatTag, FormatTree, format_skip_bytes, format_true, fuzzy_match, jobs,
};
use crate::client::ClientRegistry;
use crate::config::config_globals::ConfigGlobals;
use crate::config::options::{OptionFlags, OptionOwner, OptionStore};
use crate::emulator::style_links::StyleHyperlinkStore;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::{Colour, ColourEscapeFacts};
use crate::kernel::environment::Environment;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::error::{FormatError, Result};
use crate::kernel::format_marker::has_format;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::log_debug;
use crate::mux::ModelRegistry;
use crate::mux::options::{OptionView, OptionViews};
use crate::mux::session::Session;
use crate::mux::window::{WinLink, Window};
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::command_words::args_escape;
use crate::platform::fnmatch;
use crate::platform::get_timer;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::runtime::{DeadlineKind, DeadlineOwner};
use crate::text::width::WidthTable;
use crate::text::{parse_c_float, strtonum};
use bstr::{BString, ByteSlice};
use std::cmp::Ordering;
use std::time::Duration;
use tokio::time::Instant;

/// One parsed modifier and its already-expanded byte arguments.
/// Mirrors tmux's `struct format_modifier`; owns its name and arguments across recursive calls.
struct FormatModifier {
    name: BString,
    args: Vec<BString>,
}

impl FormatModifier {
    /// The modifier's byte name, without interpreting its contents as UTF-8.
    fn name(&self) -> &[u8] {
        &self.name
    }

    /// Arguments in the order the parser expanded them.
    fn arguments(&self) -> &[BString] {
        &self.args
    }

    /// Returns an argument whose presence was established by the modifier's rule.
    fn argument(&self, index: usize) -> &[u8] {
        &self.args[index]
    }

    /// Applies substitution flags and preserves the input when the regex is invalid.
    fn substitute(&self, text: &[u8], pattern: &[u8], replacement: &[u8]) -> BString {
        let case_insensitive = self
            .args
            .get(2)
            .is_some_and(|flags| flags.contains(&b'i'));
        match regsub(pattern, replacement, text, case_insensitive) {
            Some(value) => value,
            None => BString::from(text),
        }
    }

    /// Applies this modifier's glob, regex or fuzzy rule to raw bytes.
    fn match_value(
        &self,
        widths: &WidthTable,
        links: &StyleHyperlinkStore,
        pattern: &[u8],
        text: &[u8],
    ) -> BString {
        let flags = self
            .args
            .first()
            .map_or(b"".as_slice(), |flags| flags.as_slice());
        if flags.contains(&b'p') {
            return format_match_fuzzy(widths, links, pattern, text, true);
        }
        if flags.contains(&b'z') {
            return format_match_fuzzy(widths, links, pattern, text, false);
        }
        if !flags.contains(&b'r') {
            return bool_value(fnmatch::matches(pattern, text, flags.contains(&b'i')));
        }
        bool_value(regsub::regex_matches(pattern, text, flags.contains(&b'i')))
    }
}

/// Appends an owned modifier, taking its already-expanded arguments in source order.
/// Port of `format_add_modifier()`.
fn format_add_modifier(list: &mut Vec<FormatModifier>, name: &[u8], args: Vec<BString>) {
    list.push(FormatModifier {
        name: BString::from(name),
        args,
    });
}

/// Converts fuzzy highlights into comma-separated cell columns or a numeric boolean.
/// Port of `format_match_fuzzy()`; scanning styles may register hyperlinks in the supplied store.
/// A failed match becomes an empty position list or `0` rather than an error.
fn format_match_fuzzy(
    widths: &WidthTable,
    links: &StyleHyperlinkStore,
    pattern: &[u8],
    text: &[u8],
    positions: bool,
) -> BString {
    let mut buffer = Vec::new();
    let width = format_width(widths, text).max(1);
    let matches = fuzzy_match(widths, links, pattern, text, width, None);
    let Some(matches) = matches else {
        return BString::from(if positions { b"".as_slice() } else { b"0".as_slice() });
    };
    if !positions {
        return BString::from(b"1");
    }
    for i in 0..width {
        if matches[(i >> 3) as usize] & 1 << (i & 0x7) != 0 {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
    }
    buffer.into()
}

/// Borrows one format tree for recursive byte expansion.
/// Owns its limit and calendar snapshot, but resolves values and schedules jobs through the borrowed
/// tree. Child operations copy the state rather than retaining this engine or another tree owner.
pub(crate) struct Expander<'tree, 'core> {
    tree: &'tree mut FormatTree<'core>,
    state: FormatExpandState,
}

/// Recursion controls copied into child expansions without retaining a tree or job owner.
/// Mirrors tmux's `struct format_expand_state`: depth and the millisecond start time bound work,
/// while the Unix-second clock and local calendar are initialized lazily for time substitutions.
#[derive(Clone, Copy)]
pub(super) struct FormatExpandState {
    pub depth: u32,
    pub start_time: u64,
    pub flags: ExpandFlags,
    pub time: i64,
    pub calendar: Option<LocalTime>,
}

bitflags::bitflags! {
    /// Per-recursion controls corresponding to tmux's `FORMAT_EXPAND_*` flags.
    /// Nested operations copy these flags rather than owning another tree.
    #[derive(Clone, Copy)]
    pub(super) struct ExpandFlags: u8 {
        const TIME = 0x1;
        const NO_JOBS = 0x2;
        const NO_CYCLE = 0x4;
    }
}

/// Maps a short hash alias to its format key, or `None` for an ordinary byte.
/// Corresponds to tmux's `format_upper` and `format_lower` tables; style suppression is the caller's job.
fn format_alias(byte: u8) -> Option<&'static [u8]> {
    match byte {
        b'D' => Some(b"pane_id"),
        b'F' => Some(b"window_flags"),
        b'H' => Some(b"host"),
        b'I' => Some(b"window_index"),
        b'P' => Some(b"pane_index"),
        b'S' => Some(b"session_name"),
        b'T' => Some(b"pane_title"),
        b'W' => Some(b"window_name"),
        b'h' => Some(b"host_short"),
        _ => None,
    }
}

impl<'tree, 'core> Expander<'tree, 'core> {
    /// Reuses the parent expansion's limits and flags for a child operation.
    pub(super) fn with_state(tree: &'tree mut FormatTree<'core>, state: FormatExpandState) -> Self {
        Self {
            tree,
            state,
        }
    }

    /// The live evaluation context; the engine retains the exclusive tree borrow.
    pub(super) fn tree(&self) -> &FormatTree<'core> {
        self.tree
    }

    /// Reborrows the context for a child operation without resetting recursive limits.
    pub(super) fn tree_mut(&mut self) -> &mut FormatTree<'core> {
        self.tree
    }

    /// Copies the current depth, clock snapshot and suppression flags for a child expansion.
    pub(super) fn state(&self) -> FormatExpandState {
        self.state
    }

    /// Port of `format_log1()`: emits raw C-string diagnostics and optional verbose queue output.
    /// Does not invoke the builder when logging is disabled; queue indentation uses the current depth.
    pub(super) fn log(&self, from: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let tree = &self.tree;
        if !tree.is_logging() {
            return;
        }
        let message_bytes = build_c_string(build);
        log_debug!("{}: {}", LogBytes::new(from), LogBytes::new(message_bytes.as_bytes()));
        if matches!(tree.context(), FormatContext::Jobs)
            && let Some(item) = tree.queue_item()
            && tree
                .flags()
                .contains(FormatFlags::VERBOSE)
            && let Some(diagnostics) = tree.diagnostics()
        {
            diagnostics(
                item,
                self.state
                    .depth,
                message_bytes.as_bytes(),
            );
        }
    }

    /// Port of `format_check_time()`: checks the shared elapsed-time budget and logs expiration.
    /// With a loop counter, increments it and samples the clock only every `FORMAT_TIME_LOOP_CHECK`
    /// iterations; without one, checks immediately. `false` tells the caller to stop its operation.
    pub(super) fn check_time(&mut self, check: Option<&mut u32>) -> bool {
        if let Some(check) = check {
            *check += 1;
            if *check % FORMAT_TIME_LOOP_CHECK != 0 {
                return true;
            }
        }
        let elapsed = get_timer()
            - self
                .state
                .start_time;
        if elapsed < FORMAT_TIME_LIMIT {
            return true;
        }
        self.log(b"format_check_time", |message| write!(message, "reached time limit ({elapsed})"));
        false
    }

    /// Port of `format_unescape()`: removes hash escapes outside nested format expressions.
    /// Processes the whole supplied byte slice, preserving escapes within expressions; budget
    /// expiration logs a diagnostic and discards the entire output, including any copied prefix.
    pub(super) fn unescape_bytes(&mut self, input: &[u8]) -> BString {
        let mut output = Vec::with_capacity(input.len());
        let mut brackets = 0;
        let mut offset = 0;
        let mut check = 0;
        while offset < input.len() {
            if !self.check_time(Some(&mut check)) {
                return BString::default();
            }
            if input[offset..].starts_with(b"#{") {
                brackets += 1;
            }
            if brackets == 0
                && input[offset] == b'#'
                && input
                    .get(offset + 1)
                    .is_some_and(|byte| b",#{}:".contains(byte))
            {
                offset += 1;
                output.push(input[offset]);
            } else {
                if input[offset] == b'}' {
                    brackets -= 1;
                }
                output.push(input[offset]);
            }
            offset += 1;
        }
        output.into()
    }

    /// Port of `format_strip()`: removes escape hashes outside expressions without consuming the next byte.
    /// Nested format escapes remain intact. Budget expiration logs a diagnostic and returns empty
    /// bytes rather than the already-copied prefix; the caller supplies the byte boundary.
    pub(super) fn strip_bytes(&mut self, input: &[u8]) -> BString {
        let mut output = Vec::with_capacity(input.len());
        let mut brackets = 0;
        let mut offset = 0;
        let mut check = 0;
        while offset < input.len() {
            if !self.check_time(Some(&mut check)) {
                return BString::default();
            }
            if input[offset..].starts_with(b"#{") {
                brackets += 1;
            }
            if input[offset] == b'#'
                && input
                    .get(offset + 1)
                    .is_some_and(|byte| b",#{}:".contains(byte))
            {
                if brackets != 0 {
                    output.push(input[offset]);
                }
            } else {
                if input[offset] == b'}' {
                    brackets -= 1;
                }
                output.push(input[offset]);
            }
            offset += 1;
        }
        output.into()
    }

    /// The non-expanding branch of tmux's `format_choose()`, borrowing both comma-separated alternatives.
    /// Returns `None` if no unescaped, unnested comma exists or delimiter scanning exhausts the budget.
    pub(super) fn choose<'input>(&mut self, text: &'input [u8]) -> Option<(&'input [u8], &'input [u8])> {
        let separator = format_skip_bytes(Some(self), text, 0, b",")?;
        Some((&text[..separator], &text[separator + 1..]))
    }

    /// The expanding branch of tmux's `format_choose()`: expands the left alternative before the right.
    /// Returns `None` only when splitting fails; either expansion may resolve callbacks, schedule jobs
    /// or return empty or partial bytes under its own limits.
    pub(super) fn expand_choice(&mut self, text: &[u8]) -> Option<(BString, BString)> {
        let (left, right) = self.choose(text)?;
        Some((self.expand_bytes(left), self.expand_bytes(right)))
    }

    /// Port of `format_bool_op_n()`: expands comma-separated operands until AND or OR is decided.
    /// Uses tmux's byte truth rule and returns `0` or `1`; skipped operands have no callback or job effects.
    pub(super) fn boolean(&mut self, input: &[u8], and: bool) -> BString {
        let mut result = and;
        let mut remaining = input;
        while result == and {
            let choices = self.choose(remaining);
            let operand = choices.map_or(remaining, |(operand, _)| operand);
            let expanded = self.expand_bytes(operand);
            self.log(b"format_bool_op_n", |message| {
                message.bytes(b"operator ");
                message.bytes(if and { b"&&" } else { b"||" });
                message.bytes(b" has operand: ");
                message.bytes(&expanded);
            });
            result = format_true(&expanded);
            let Some((_, next)) = choices else {
                break;
            };
            remaining = next;
        }
        bool_value(result)
    }

    /// Initializes the state used by tmux's `format_expand()` and `format_expand_time()` entry points.
    /// Starts a fresh millisecond budget and zero depth; wall-clock calendar conversion stays lazy.
    pub(super) fn new(tree: &'tree mut FormatTree<'core>, flags: ExpandFlags) -> Self {
        Self {
            tree,
            state: FormatExpandState {
                depth: 0,
                start_time: get_timer(),
                flags,
                time: 0,
                calendar: None,
            },
        }
    }

    /// Port of `format_expand1()`: time-formats, then scans raw bytes up to the first NUL.
    /// Empty input, exhausted limits or failed time formatting yield empty bytes; malformed tokens and
    /// replacement failures retain the scanned prefix. Values may invoke callbacks or schedule jobs.
    /// Every exit restores the entering depth, and result diagnostics precede normal depth restoration.
    pub(super) fn expand_bytes(&mut self, input: &[u8]) -> BString {
        let input = c_string_bytes(input);
        if input.is_empty() || !self.check_time(None) {
            return BString::default();
        }
        if self
            .state
            .depth
            == FORMAT_LOOP_LIMIT
        {
            self.log(b"format_expand1", |message| {
                write!(message, "reached loop limit ({FORMAT_LOOP_LIMIT})");
            });
            return BString::default();
        }

        self.state
            .depth += 1;
        self.log(b"format_expand1", |message| {
            message.bytes(b"expanding format: ");
            message.bytes(input);
        });

        let flags = self
            .state
            .flags;
        let mut time_expanded = [0u8; 8192];
        let Some(input) = self.expand_time_bytes(input, flags, &mut time_expanded) else {
            // Time-format failure has no result diagnostic, but must release this recursion level.
            self.state
                .depth -= 1;
            return BString::default();
        };
        let buffer = self.scan_tokens(input, flags);

        self.log(b"format_expand1", |message| {
            message.bytes(b"result is: ");
            message.bytes(&buffer);
        });
        self.state
            .depth -= 1;
        buffer.into()
    }

    /// Time-preprocessing stage of tmux's `format_expand1()`, before any token side effects.
    /// Borrows unchanged input when TIME or percent substitutions are absent; otherwise initializes
    /// the shared calendar and writes into the caller's fixed buffer. Logs and returns `None` when
    /// formatting returns zero; the caller retains responsibility for recursion-depth restoration.
    fn expand_time_bytes<'input>(
        &mut self,
        input: &'input [u8],
        flags: ExpandFlags,
        time_expanded: &'input mut [u8; 8192],
    ) -> Option<&'input [u8]> {
        if !flags.contains(ExpandFlags::TIME) || !input.contains(&b'%') {
            return Some(input);
        }
        let format = build_c_string(|message| message.bytes(input));
        if self
            .state
            .time
            == 0
        {
            self.state
                .time = jiff::Timestamp::now().as_second();
            self.state
                .calendar = Some(LocalTime::new(
                self.state
                    .time,
                *self
                    .tree
                    .borrow()
                    .time_locale(),
            ));
        }
        let written = self
            .state
            .calendar
            .as_ref()
            .expect("expansion initialized its calendar")
            .write(time_expanded, &format);
        if written == 0 {
            self.log(b"format_expand1", |message| message.bytes(b"format is too long"));
            return None;
        }
        let expanded = c_string_bytes(time_expanded);
        if self
            .tree
            .is_logging()
            && expanded != input
        {
            self.log(b"format_expand1", |message| {
                message.bytes(b"after time expanded: ");
                message.bytes(expanded);
            });
        }
        Some(expanded)
    }

    /// Token-scanning stage of tmux's `format_expand1()` on already NUL-bounded, time-expanded bytes.
    /// Preserves style hash runs and suppresses short aliases within their closing bracket; explicit
    /// replacements still expand there. Unclosed jobs, missing delimiters or failed replacements stop
    /// the scan with its existing prefix. Job suppression and recursive side effects use the supplied flags.
    fn scan_tokens(&mut self, input: &[u8], flags: ExpandFlags) -> Vec<u8> {
        // Step 1: retain scan position and style boundaries so aliases obey the original byte context.
        let mut buffer = Vec::with_capacity(input.len());
        let mut offset = 0;
        let mut style_end = None;
        // Step 2: consume one token at a time; a failed replacement leaves the accumulated prefix intact.
        while offset < input.len() {
            if input[offset] != b'#' {
                buffer.push(input[offset]);
                offset += 1;
                continue;
            }
            offset += 1;
            if offset == input.len() {
                break;
            }

            let byte = input[offset];
            offset += 1;
            match byte {
                b'(' => {
                    if self
                        .scan_job_token(input, &mut offset, flags, &mut buffer)
                        .is_none()
                    {
                        break;
                    }
                    continue;
                }
                b'{' => {
                    let Some(end) = format_skip_bytes(Some(self), input, offset - 2, b"}") else {
                        break;
                    };
                    let key = &input[offset..end];
                    self.log(b"format_expand1", |message| {
                        message.bytes(b"found #{}: ");
                        message.bytes(key);
                    });
                    if ReplacementExpander::new(self)
                        .replace(key, &mut buffer)
                        .is_err()
                    {
                        break;
                    }
                    offset = end + 1;
                    continue;
                }
                b'[' | b'#' => {
                    if self.scan_style_token(input, byte, &mut offset, &mut style_end, &mut buffer) {
                        continue;
                    }
                }
                b'}' | b',' => {}
                _ => {
                    let alias = if style_end.is_none_or(|end| offset > end) {
                        format_alias(byte)
                    } else {
                        None
                    };
                    let Some(alias) = alias else {
                        buffer.extend_from_slice(&[b'#', byte]);
                        continue;
                    };
                    if self
                        .expand_alias(byte, alias, &mut buffer)
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            }
            self.log(b"format_expand1", |message| {
                message.bytes(b"found #");
                message.bytes(&[byte]);
            });
            buffer.push(byte);
        }

        // Step 3: return even a partial scan; the outer expansion owns result logging and depth restoration.
        buffer
    }

    /// Logs and expands a short alias after the scanner has excluded the style interval.
    /// # Errors
    /// Propagates replacement failure so the outer scan keeps its existing prefix.
    fn expand_alias(&mut self, byte: u8, alias: &[u8], buffer: &mut Vec<u8>) -> Result<()> {
        self.log(b"format_expand1", |message| {
            message.bytes(b"found #");
            message.bytes(&[byte]);
            message.bytes(b": ");
            message.bytes(alias);
        });
        ReplacementExpander::new(self).replace(alias, buffer)
    }

    /// Consumes a balanced job token after `#(`; unclosed parentheses stop the outer scan.
    /// Port of `format_expand1()`'s job branch; suppressed jobs still consume and log their command.
    fn scan_job_token(
        &mut self,
        input: &[u8],
        offset: &mut usize,
        flags: ExpandFlags,
        buffer: &mut Vec<u8>,
    ) -> Option<()> {
        let command_start = *offset;
        let mut brackets = 1;
        while *offset < input.len() && brackets != 0 {
            match input[*offset] {
                b'(' => brackets += 1,
                b')' => brackets -= 1,
                _ => {}
            }
            *offset += 1;
        }
        if brackets != 0 {
            return None;
        }
        let command = &input[command_start..*offset - 1];
        self.log(b"format_expand1", |message| {
            message.bytes(b"found #(): ");
            message.bytes(command);
        });
        if self
            .tree
            .flags()
            .contains(FormatFlags::NO_JOBS)
            || flags.contains(ExpandFlags::NO_JOBS)
        {
            self.log(b"format_expand1", |message| message.bytes(b"#() is disabled"));
            return Some(());
        }
        let output = jobs::JobExpander::new(self).output(command);
        buffer.extend_from_slice(&output);
        Some(())
    }

    /// Preserves style-opening hash runs or consumes paired literal hashes without allocating scratch storage.
    /// Port of `format_expand1()`'s style branch; false leaves a literal `#[` byte for the caller to emit.
    fn scan_style_token(
        &mut self,
        input: &[u8],
        byte: u8,
        offset: &mut usize,
        style_end: &mut Option<usize>,
        buffer: &mut Vec<u8>,
    ) -> bool {
        let mut marker = *offset - usize::from(byte == b'[');
        let mut marker_len = 2 - usize::from(byte == b'[');
        while input.get(marker) == Some(&b'#') {
            marker += 1;
            marker_len += 1;
        }
        if input.get(marker) == Some(&b'[') {
            *style_end = format_skip_bytes(Some(self), input, *offset - 2, b"]");
            self.log(b"format_expand1", |message| write!(message, "found #*{marker_len}["));
            buffer.extend_from_slice(&input[*offset - 2..*offset - 2 + marker_len + 1]);
            *offset = marker + 1;
            return true;
        }
        if byte == b'#' {
            buffer.resize(buffer.len() + marker_len / 2, b'#');
            *offset = marker - marker_len % 2;
            return true;
        }
        false
    }
}

/// Applies one replacement's modifiers using the caller's recursive engine.
/// Borrows rather than owns the tree and its limits; replacement failures leave the caller's output prefix intact.
/// Carries the execution stages of tmux's `format_replace()`.
struct ReplacementExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
    widths: &'core WidthTable,
}

/// One replacement's accumulated flags and selected arguments, borrowed from its modifier list.
/// Mirrors the modifier state in `format_replace()`: flags accumulate, scalar selections use the
/// last applicable modifier, and substitutions retain source order. Only the stripped time format is owned.
struct Replacement<'modifiers> {
    flags: ModifierFlags,
    criteria: SortCriteria,
    limit: i32,
    width: i32,
    marker: Option<&'modifiers [u8]>,
    time_format: Option<BString>,
    loop_flags: &'modifiers [u8],
    cycle_count: u32,
    compare: Option<&'modifiers FormatModifier>,
    search: Option<&'modifiers FormatModifier>,
    expression: Option<&'modifiers FormatModifier>,
    boolean: Option<&'modifiers FormatModifier>,
    substitutions: Vec<&'modifiers FormatModifier>,
}

bitflags::bitflags! {
    /// Parsed transformation and loop rules corresponding to tmux's `FORMAT_*` modifiers.
    /// Flags select processing stages; modifier arguments are stored separately.
    #[derive(Clone, Copy)]
    struct ModifierFlags: u64 {
        const TIME_STRING = 0x1;
        const BASENAME = 0x2;
        const DIRNAME = 0x4;
        const QUOTE_SHELL = 0x8;
        const LITERAL = 0x10;
        const EXPAND = 0x20;
        const EXPAND_TIME = 0x40;
        const SESSIONS = 0x80;
        const WINDOWS = 0x100;
        const PANES = 0x200;
        const PRETTY = 0x400;
        const LENGTH = 0x800;
        const WIDTH = 0x1000;
        const QUOTE_STYLE = 0x2000;
        const WINDOW_NAME = 0x4000;
        const SESSION_NAME = 0x8000;
        const CHARACTER = 0x10000;
        const COLOUR = 0x20000;
        const CLIENTS = 0x40000;
        const NOT = 0x80000;
        const NOT_NOT = 0x100000;
        const REPEAT = 0x200000;
        const QUOTE_ARGUMENTS = 0x400000;
        const RELATIVE = 0x800000;
        const CLIENT_TERMCAP = 0x1000000;
        const CLIENT_TERMFEAT = 0x2000000;
        const CLIENT_ENVIRON = 0x4000000;
        const COLOUR_ESC_FG = 0x8000000;
        const COLOUR_ESC_BG = 0x10000000;
        const QUOTE_SHELL_SINGLE = 0x20000000;
        const OPTIONS = 0x40000000;
        const ENVIRON = 0x80000000;
        const DIFFERENCE = 0x100000000;
        const CYCLE = 0x200000000;
    }
}

impl<'modifiers> Replacement<'modifiers> {
    /// Port of `format_replace()`'s modifier pass over already-expanded arguments.
    /// Logs and applies each modifier in source order; stripping a custom time format uses the caller's budget.
    fn parse(expander: &mut Expander<'_, '_>, list: &'modifiers [FormatModifier]) -> Self {
        let mut replacement = Self {
            flags: ModifierFlags::empty(),
            criteria: SortCriteria::new(SortOrder::SORT_ORDER, 0, &[]),
            limit: 0,
            width: 0,
            marker: None,
            time_format: None,
            loop_flags: b"",
            cycle_count: 1,
            compare: None,
            search: None,
            expression: None,
            boolean: None,
            substitutions: Vec::with_capacity(list.len()),
        };
        for (index, modifier) in list
            .iter()
            .enumerate()
        {
            expander.log(b"format_replace", |message| {
                write!(message, "modifier {index} is ");
                message.bytes(modifier.name());
            });
            for (argument_index, argument) in modifier
                .arguments()
                .iter()
                .enumerate()
            {
                expander.log(b"format_replace", |message| {
                    write!(message, "modifier {index} argument {argument_index}: ");
                    message.bytes(argument);
                });
            }
            replacement.apply_modifier(expander, modifier);
        }
        replacement
    }

    /// Accumulates one modifier without deciding which value-producing stage will win.
    /// Port of the modifier cases in `format_replace()`; invalid argument counts leave prior selections intact.
    fn apply_modifier(&mut self, expander: &mut Expander<'_, '_>, modifier: &'modifiers FormatModifier) {
        // Step 1: retain value producers and their scalar controls before accumulating transformation flags.
        if self.apply_value_modifier(modifier) {
            return;
        }
        let arguments = modifier.arguments();
        let flags = arguments
            .first()
            .map_or(b"".as_slice(), |argument| argument.as_slice());
        // Step 2: accumulate independent transforms; the later value-selection pass decides precedence.
        let bit = match modifier.name() {
            b"!" => ModifierFlags::NOT,
            b"!!" => ModifierFlags::NOT_NOT,
            b"w" => ModifierFlags::WIDTH,
            b"l" => ModifierFlags::LITERAL,
            b"a" => ModifierFlags::CHARACTER,
            b"b" => ModifierFlags::BASENAME,
            b"d" => ModifierFlags::DIRNAME,
            b"n" => ModifierFlags::LENGTH,
            b"c" => {
                if flags.contains(&b'f') {
                    self.flags |= ModifierFlags::COLOUR_ESC_FG;
                }
                if flags.contains(&b'b') {
                    self.flags |= ModifierFlags::COLOUR_ESC_BG;
                }
                ModifierFlags::COLOUR
            }
            b"I" => {
                if flags.contains(&b'f') {
                    self.flags |= ModifierFlags::CLIENT_TERMFEAT;
                }
                if flags.contains(&b'c') {
                    self.flags |= ModifierFlags::CLIENT_TERMCAP;
                }
                if flags.contains(&b'e') {
                    self.flags |= ModifierFlags::CLIENT_ENVIRON;
                }
                ModifierFlags::empty()
            }
            b"t" => {
                self.apply_time_modifier(expander, modifier, flags);
                ModifierFlags::TIME_STRING
            }
            b"q" => Self::quote_modifier_flags(arguments, flags),
            b"E" => ModifierFlags::EXPAND,
            b"T" => ModifierFlags::EXPAND_TIME,
            b"N" => {
                if arguments.is_empty() || flags.contains(&b'w') {
                    ModifierFlags::WINDOW_NAME
                } else if flags.contains(&b's') {
                    ModifierFlags::SESSION_NAME
                } else {
                    ModifierFlags::empty()
                }
            }
            b"S" | b"W" | b"P" | b"L" => self.apply_object_loop_modifier(modifier.name(), flags),
            b"O" | b"V" => {
                if arguments.len() == 1 {
                    self.loop_flags = flags;
                }
                if modifier.name() == b"O" {
                    ModifierFlags::OPTIONS
                } else {
                    ModifierFlags::ENVIRON
                }
            }
            b"R" => ModifierFlags::REPEAT,
            _ => ModifierFlags::empty(),
        };
        self.flags |= bit;
    }

    /// Selects `format_replace()`'s quoting rule: default shell, then single-shell/style/arguments by flag priority.
    fn quote_modifier_flags(arguments: &[BString], flags: &[u8]) -> ModifierFlags {
        if arguments.is_empty() {
            ModifierFlags::QUOTE_SHELL
        } else if flags.contains(&b's') {
            ModifierFlags::QUOTE_SHELL_SINGLE
        } else if flags.contains(&b'e') || flags.contains(&b'h') {
            ModifierFlags::QUOTE_STYLE
        } else if flags.contains(&b'a') {
            ModifierFlags::QUOTE_ARGUMENTS
        } else {
            ModifierFlags::empty()
        }
    }

    /// Records value producers and scalar sizing/cycle arguments from `format_replace()`'s modifier pass.
    /// Returns false only for modifiers belonging to the independent flag pass; invalid arity preserves prior state.
    fn apply_value_modifier(&mut self, modifier: &'modifiers FormatModifier) -> bool {
        let arguments = modifier.arguments();
        let flags = arguments
            .first()
            .map_or(b"".as_slice(), |argument| argument.as_slice());
        match modifier.name() {
            b"m" | b"<" | b">" | b"==" | b"!=" | b">=" | b"<=" => {
                self.compare = Some(modifier);
            }
            b"||" | b"&&" => {
                self.boolean = Some(modifier);
            }
            b"C" => {
                self.search = Some(modifier);
            }
            b"s" => {
                if arguments.len() >= 2 {
                    self.substitutions
                        .push(modifier);
                }
            }
            b"e" => {
                if (1..=3).contains(&arguments.len()) {
                    self.expression = Some(modifier);
                }
            }
            b"=" => {
                if !arguments.is_empty() {
                    self.limit = strtonum(flags, -i64::from(FORMAT_MAX_WIDTH), i64::from(FORMAT_MAX_WIDTH))
                        .unwrap_or_default() as i32;
                    self.marker = arguments
                        .get(1)
                        .map(|marker| marker.as_slice());
                }
            }
            b"p" => {
                if !arguments.is_empty() {
                    self.width = strtonum(flags, -i64::from(FORMAT_MAX_WIDTH), i64::from(FORMAT_MAX_WIDTH))
                        .unwrap_or_default() as i32;
                }
            }
            b"A" => {
                if !arguments.is_empty() {
                    self.cycle_count = strtonum(flags, 1, 100).unwrap_or(1) as u32;
                }
                self.flags |= ModifierFlags::CYCLE;
            }
            _ => return false,
        }
        true
    }

    /// Selects one time mode in pretty, relative, difference, custom-format order for a `t` modifier.
    /// Port of `format_replace()`'s time case; custom stripping runs immediately, not during value lookup.
    fn apply_time_modifier(&mut self, expander: &mut Expander<'_, '_>, modifier: &FormatModifier, flags: &[u8]) {
        if flags.contains(&b'p') {
            self.flags |= ModifierFlags::PRETTY;
        } else if flags.contains(&b'r') {
            self.flags |= ModifierFlags::RELATIVE;
        } else if flags.contains(&b'd') {
            self.flags |= ModifierFlags::DIFFERENCE;
        } else if flags.contains(&b'f')
            && modifier
                .arguments()
                .len()
                >= 2
        {
            self.time_format = Some(expander.strip_bytes(modifier.argument(1)));
        }
    }

    /// Updates the shared sort criteria for an `S`, `W`, `P` or `L` modifier and returns its loop flag.
    /// Port of `format_replace()`'s object-loop cases; the last loop sets criteria even if an earlier loop wins.
    fn apply_object_loop_modifier(&mut self, name: &[u8], flags: &[u8]) -> ModifierFlags {
        let order = match name {
            b"S" => {
                if flags.contains(&b'n') && !flags.contains(&b'i') {
                    SortOrder::SORT_NAME
                } else if flags.contains(&b't') && !flags.contains(&b'i') {
                    SortOrder::SORT_ACTIVITY
                } else {
                    SortOrder::SORT_INDEX
                }
            }
            b"P" => {
                if flags.contains(&b'i') {
                    SortOrder::SORT_INDEX
                } else if flags.contains(&b'z') {
                    SortOrder::SORT_Z
                } else {
                    SortOrder::SORT_CREATION
                }
            }
            _ => {
                if flags.contains(&b'n') && !flags.contains(&b'i') {
                    SortOrder::SORT_NAME
                } else if flags.contains(&b't') && !flags.contains(&b'i') {
                    SortOrder::SORT_ACTIVITY
                } else {
                    SortOrder::SORT_ORDER
                }
            }
        };
        self.criteria
            .set_order(order);
        self.criteria
            .set_reversed(i32::from(flags.contains(&b'r')));
        match name {
            b"S" => ModifierFlags::SESSIONS,
            b"W" => ModifierFlags::WINDOWS,
            b"P" => ModifierFlags::PANES,
            _ => ModifierFlags::CLIENTS,
        }
    }
}

/// Parses modifier arguments in their original expansion order.
struct ModifierParser<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> ModifierParser<'e, 'tree, 'core> {
    /// Borrows the engine so argument expansion retains its limits and effect order.
    fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Parses the modifier prefix and returns the byte offset of its value expression.
    /// Port of `format_build_modifiers()`. Arguments are unescaped and expanded in source order.
    /// If no terminating colon is found, returns an empty list and offset zero; earlier effects remain.
    fn parse(&mut self, input: &[u8]) -> (Vec<FormatModifier>, usize) {
        // Step 1: recognize names before expanding arguments, preserving source-order effects.
        let mut offset = 0;
        let mut list = Vec::new();
        while offset < input.len() && input[offset] != b':' {
            if input[offset] == b';' {
                offset += 1;
            }
            if offset == input.len() {
                break;
            }
            let next_is_end = input
                .get(offset + 1)
                .is_some_and(|byte| matches!(byte, b';' | b':'));
            if b"labdnwETSWPOVL!<>A".contains(&input[offset]) && next_is_end {
                format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
                offset += 1;
            } else if input
                .get(offset..offset + 2)
                .is_some_and(|name| matches!(name, b"||" | b"&&" | b"!!" | b"!=" | b"==" | b"<=" | b">="))
                && input
                    .get(offset + 2)
                    .is_some_and(|byte| matches!(byte, b';' | b':'))
            {
                format_add_modifier(&mut list, &input[offset..offset + 2], Vec::new());
                offset += 2;
            } else if !b"ImCLNPSOVst=pReqWcA".contains(&input[offset]) {
                break;
            } else if next_is_end {
                format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
                offset += 1;
            } else {
                let name = input[offset];
                let Some(args) = self.parse_arguments(input, &mut offset) else {
                    break;
                };
                format_add_modifier(&mut list, &[name], args);
            }
        }
        // Step 2: commit only a colon-terminated prefix; argument effects are not rolled back on failure.
        if input.get(offset) != Some(&b':') {
            return (Vec::new(), 0);
        }
        (list, offset + 1)
    }

    /// Scans one modifier's wrapped or unwrapped arguments after its name, unescaping before expansion.
    /// Port of `format_build_modifiers()`'s argument pass; wrapped partial lists keep their original end offset.
    fn parse_arguments(&mut self, input: &[u8], offset: &mut usize) -> Option<Vec<BString>> {
        let mut args = Vec::new();
        // C sees the terminal NUL here; it is not punctuation, so an unwrapped scan fails normally.
        let delimiter = input
            .get(*offset + 1)
            .copied()
            .unwrap_or(0);
        if !delimiter.is_ascii_punctuation() || delimiter == b'-' {
            let end = format_skip_bytes(Some(self.expander), input, *offset + 1, b":;")?;
            let value = self
                .expander
                .unescape_bytes(&input[*offset + 1..end]);
            args.push(
                self.expander
                    .expand_bytes(&value),
            );
            *offset = end;
            return Some(args);
        }
        *offset += 1;
        loop {
            if input[*offset] == delimiter
                && input
                    .get(*offset + 1)
                    .is_some_and(|byte| matches!(byte, b';' | b':'))
            {
                *offset += 1;
                break;
            }
            let ends = [delimiter, b';', b':'];
            let Some(end) = format_skip_bytes(Some(self.expander), input, *offset + 1, &ends) else {
                break;
            };
            let value = self
                .expander
                .unescape_bytes(&input[*offset + 1..end]);
            args.push(
                self.expander
                    .expand_bytes(&value),
            );
            *offset = end;
            if matches!(input[*offset], b';' | b':') {
                break;
            }
        }
        Some(args)
    }
}

/// Variable lookup and value modifiers over one borrowed tree.
struct FormatLookup<'tree, 'core> {
    tree: &'tree mut FormatTree<'core>,
    options: OptionViews<'core>,
    widths: &'core WidthTable,
    characters: &'core LoggedCharacterTable,
}

impl<'tree, 'core> FormatLookup<'tree, 'core> {
    /// Borrows a tree for lookups that may resolve lazy entries.
    fn new(tree: &'tree mut FormatTree<'core>) -> Self {
        let borrow = tree.borrow();
        Self {
            tree,
            options: borrow
                .clients()
                .options(),
            widths: borrow.widths(),
            characters: borrow.characters(),
        }
    }

    /// Searches the selected pane using the modifier's literal or regex flags.
    /// Returns a one-based matching line, or `0` for a missing pane, invalid pattern or no match.
    fn search(&self, modifier: &FormatModifier, text: &[u8]) -> BString {
        let flags = modifier
            .arguments()
            .first()
            .map_or(b"".as_slice(), |flags| flags.as_slice());
        let found = self
            .tree
            .with_base_screen(|screen| {
                crate::mux::window::Pane::search_visible_line(
                    screen,
                    text,
                    flags.contains(&b'r'),
                    flags.contains(&b'i'),
                )
            })
            .unwrap_or(0);
        composed_value(|message| write!(message, "{found}"))
    }

    /// Port of `format_find()`: resolves options, builtins, caller entries, then environment values.
    /// Option scopes are tried in global, pane, window, global-window, session, global-session order.
    /// Lazy resolution may re-enter the tree; time conversion precedes path and quoting modifiers.
    /// Returns `None` for absent values, unusable timestamps or a future relative timestamp.
    fn find(&mut self, key: &[u8], modifiers: ModifierFlags, time_format: Option<&[u8]>) -> Option<BString> {
        // Step 1: try option scopes in order before builtins, lazy entries or environment fallback.
        let key = c_string_bytes(key);
        let option_value = self.find_option(key);
        let tree = &mut *self.tree;
        let mut seconds = 0;
        let found = if let Some(value) = option_value {
            Some(value)
        } else if let Some(callback) = format_table_get(key).map(|entry| entry.callback) {
            match callback {
                BuiltinCallback::Time(callback) => {
                    seconds = callback(tree).unwrap_or_default();
                    None
                }
                BuiltinCallback::String(callback) => callback(tree),
            }
        } else if tree.has_entry(key) {
            tree.get(key)
        } else {
            let mut value = None;
            if !modifiers.contains(ModifierFlags::TIME_STRING) {
                value = tree
                    .with_session(|session| {
                        session
                            .environ()
                            .find(key)
                            .and_then(|entry| entry.value())
                    })
                    .flatten();
                // Preserve the existing value-missing fallback until its compatibility question is resolved.
                if value.is_none() {
                    let globals = tree
                        .borrow()
                        .globals();
                    let environment = globals
                        .global_environment()
                        .borrow();
                    value = environment
                        .find(key)
                        .and_then(|entry| entry.value());
                }
            }
            Some(value?)
        };
        // Step 2: time rendering is terminal; path and quoting transforms apply only to ordinary values.
        if modifiers.contains(ModifierFlags::TIME_STRING) {
            return self.time_value(seconds, found, modifiers, time_format);
        }
        let mut value = if seconds != 0 { seconds_value(seconds) } else { found? };
        for (flag, is_basename) in [(ModifierFlags::BASENAME, true), (ModifierFlags::DIRNAME, false)] {
            if modifiers.contains(flag) {
                value = BString::from(path_component(&value, is_basename));
            }
        }
        if modifiers.contains(ModifierFlags::QUOTE_SHELL) {
            value = quote_shell(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_SHELL_SINGLE) {
            value = quote_shell_single(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_STYLE) {
            value = quote_style(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_ARGUMENTS) {
            value = args_escape(self.widths, &value).into();
        }
        Some(value)
    }

    /// Port of `format_find()`'s option precedence; each target read ends before querying its option owner.
    fn find_option(&self, key: &[u8]) -> Option<BString> {
        let tree = &*self.tree;
        let characters = self.characters;
        let mut option_value = format_find_option(
            characters,
            self.options
                .at(OptionOwner::Global),
            key,
        );
        if option_value.is_none()
            && let Some(owner) = tree.with_pane(|pane| OptionOwner::Pane(pane.model_key()))
        {
            option_value = format_find_option(
                characters,
                self.options
                    .at(owner),
                key,
            );
        }
        if option_value.is_none()
            && let Some(owner) = tree.with_window(Window::option_owner)
        {
            option_value = format_find_option(
                characters,
                self.options
                    .at(owner),
                key,
            );
        }
        if option_value.is_none() {
            option_value = format_find_option(
                characters,
                self.options
                    .at(OptionOwner::GlobalWindow),
                key,
            );
        }
        if option_value.is_none()
            && let Some(owner) = tree.with_session(Session::option_owner)
        {
            option_value = format_find_option(
                characters,
                self.options
                    .at(owner),
                key,
            );
        }
        if option_value.is_none() {
            option_value = format_find_option(
                characters,
                self.options
                    .at(OptionOwner::GlobalSession),
                key,
            );
        }

        option_value
    }

    /// Port of `format_find()`'s timestamp rendering, with relative/difference/pretty/custom precedence.
    /// Zero or missing seconds yield `None`; ordinary string transforms never run on this branch.
    fn time_value(
        &self,
        mut seconds: i64,
        mut found: Option<BString>,
        modifiers: ModifierFlags,
        time_format: Option<&[u8]>,
    ) -> Option<BString> {
        let tree = &*self.tree;
        if seconds == 0
            && let Some(value) = found.take()
        {
            seconds = strtonum(&value, 0, i64::MAX).unwrap_or_default();
        }
        if seconds == 0 {
            return None;
        }
        let now = jiff::Timestamp::now().as_second();
        if modifiers.contains(ModifierFlags::RELATIVE) {
            return relative_time(seconds, now);
        }
        if modifiers.contains(ModifierFlags::DIFFERENCE) {
            return Some(time_difference(seconds, now));
        }
        if modifiers.contains(ModifierFlags::PRETTY) {
            return Some(
                PrettyTime::new(seconds, false).format(
                    *tree
                        .borrow()
                        .time_locale(),
                ),
            );
        }
        if let Some(format) = time_format {
            let format = build_c_string(|message| message.bytes(format));
            let mut buffer = [0u8; 512];
            LocalTime::new(
                seconds,
                *tree
                    .borrow()
                    .time_locale(),
            )
            .write(&mut buffer, &format);
            return Some(BString::from(c_string_bytes(&buffer)));
        }
        Some(clock_string(seconds))
    }
}

/// Renders an inherited option or array item using format-value spelling.
/// Extracted from `format_find()`'s option lookup; returns `None` when the option name is absent or invalid.
fn format_find_option(
    characters: &LoggedCharacterTable,
    options: OptionView<'_>,
    key: &[u8],
) -> Option<BString> {
    options.find_text(key, false, |found| {
        let (option, array_key) = found?;
        let array_key = array_key
            .as_ref()
            .map(|key| key.as_ref());
        Some(option.to_bytes(characters, array_key, true))
    })
}

// std::path normalizes separators; these byte slices preserve POSIX dirname's special double slash.
/// Borrows a POSIX basename or dirname from NUL-bounded path bytes without filesystem I/O.
/// Empty paths yield `.`, trailing separators are ignored and dirname preserves a root `//`.
fn path_component(path: &[u8], basename: bool) -> &[u8] {
    let path = c_string_bytes(path);
    if path.is_empty() {
        return b".";
    }
    let Some(end) = path
        .iter()
        .rposition(|byte| *byte != b'/')
    else {
        return if !basename && path == b"//" { b"//" } else { b"/" };
    };
    let path = &path[..=end];
    let slash = path
        .iter()
        .rposition(|byte| *byte == b'/');
    if basename {
        return &path[slash.map_or(0, |index| index + 1)..];
    }
    let Some(slash) = slash else {
        return b".";
    };
    let parent = &path[..=slash];
    match parent
        .iter()
        .rposition(|byte| *byte != b'/')
    {
        Some(end) => &parent[..=end],
        None if parent == b"//" => b"//",
        None => b"/",
    }
}

/// Arithmetic modifier evaluation over a borrowed recursive expander.
struct ArithmeticExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

/// Numeric operation selected by the `e` modifier in tmux's `format_replace_expression()`.
/// Comparisons produce numeric booleans; equality and inequality use the upstream tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArithmeticOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulus,
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanEqual,
    LessThan,
    LessThanEqual,
}

impl ArithmeticOperator {
    /// Evaluates already-parsed operands without changing expansion state.
    /// Division and remainder retain floating-point infinity and NaN behavior.
    fn evaluate(self, left: f64, right: f64) -> f64 {
        match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide => left / right,
            Self::Modulus => left % right,
            Self::Equal => f64::from((left - right).abs() < 1e-9),
            Self::NotEqual => f64::from((left - right).abs() > 1e-9),
            Self::GreaterThan => f64::from(left > right),
            Self::GreaterThanEqual => f64::from(left >= right),
            Self::LessThan => f64::from(left < right),
            Self::LessThanEqual => f64::from(left <= right),
        }
    }
}

impl<'e, 'tree, 'core> ArithmeticExpander<'e, 'tree, 'core> {
    /// Borrows the engine for arithmetic operands and diagnostics.
    fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Validates `format_replace_expression()`'s operator and numeric display policy before any operand effects.
    /// The parser has already established one to three arguments; invalid policy logs and returns `None`.
    fn expression_policy(&self, modifier: &FormatModifier) -> Option<(ArithmeticOperator, bool, u32)> {
        let operator = match modifier.argument(0) {
            b"+" => ArithmeticOperator::Add,
            b"-" => ArithmeticOperator::Subtract,
            b"*" => ArithmeticOperator::Multiply,
            b"/" => ArithmeticOperator::Divide,
            b"%" | b"m" => ArithmeticOperator::Modulus,
            b"==" => ArithmeticOperator::Equal,
            b"!=" => ArithmeticOperator::NotEqual,
            b">" => ArithmeticOperator::GreaterThan,
            b"<" => ArithmeticOperator::LessThan,
            b">=" => ArithmeticOperator::GreaterThanEqual,
            b"<=" => ArithmeticOperator::LessThanEqual,
            _ => {
                self.expander
                    .log(b"format_replace_expression", |message| {
                        message.bytes(b"expression has no valid operator: '");
                        message.bytes(modifier.argument(0));
                        message.bytes(b"'");
                    });
                return None;
            }
        };
        let uses_float = modifier
            .arguments()
            .get(1)
            .is_some_and(|flags| flags.contains(&b'f'));
        let mut precision = if uses_float { 2 } else { 0 };
        if let Some(argument) = modifier
            .arguments()
            .get(2)
        {
            precision =
                match strtonum(argument, -i64::from(FORMAT_MAX_PRECISION), i64::from(FORMAT_MAX_PRECISION)) {
                    Ok(precision) => precision as u32,
                    Err(error) => {
                        self.expander
                            .log(b"format_replace_expression", |message| {
                                message.bytes(b"expression precision ");
                                message.bytes(error.as_bytes());
                                message.bytes(b": ");
                                message.bytes(argument);
                            });
                        return None;
                    }
                };
        }
        Some((operator, uses_float, precision))
    }

    /// Expands both operands, evaluates the operator and preserves C's numeric formatting.
    /// Port of `format_replace_expression()`. Operand expansion may resolve callbacks or jobs.
    /// Returns `None` after logging an invalid operator, precision, syntax or numeric operand.
    fn expression(&mut self, modifier: &FormatModifier, input: &[u8]) -> Option<BString> {
        // Step 1: reject an invalid policy before expanding either operand.
        let (operator, uses_float, precision) = self.expression_policy(modifier)?;
        // Step 2: expand both sides before validating numbers, retaining their callback and log order.
        let Some((left, right)) = self
            .expander
            .expand_choice(input)
        else {
            self.expander
                .log(b"format_replace_expression", |message| message.bytes(b"expression syntax error"));
            return None;
        };
        let left = c_string_bytes(&left);
        let right = c_string_bytes(&right);
        let Some(mut left_number) = parse_c_float(left) else {
            self.expander
                .log(b"format_replace_expression", |message| {
                    message.bytes(b"expression left side is invalid: ");
                    message.bytes(left);
                });
            return None;
        };
        let Some(mut right_number) = parse_c_float(right) else {
            self.expander
                .log(b"format_replace_expression", |message| {
                    message.bytes(b"expression right side is invalid: ");
                    message.bytes(right);
                });
            return None;
        };
        if !uses_float {
            left_number = left_number as i64 as f64;
            right_number = right_number as i64 as f64;
        }
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression left side is: ");
                append_fixed_float(message, precision, left_number);
            });
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression right side is: ");
                append_fixed_float(message, precision, right_number);
            });
        // Step 3: apply integer truncation and C-compatible formatting at the same boundaries as upstream.
        let result = operator.evaluate(left_number, right_number);
        let displayed = if uses_float { result } else { result as i64 as f64 };
        let value = composed_value(|message| append_fixed_float(message, precision, displayed));
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression result is ");
                message.bytes(&value);
            });
        Some(value)
    }
}

impl<'e, 'tree, 'core> ReplacementExpander<'e, 'tree, 'core> {
    /// Borrows the engine for one expression's ordered modifier execution.
    fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        let borrow = expander
            .tree()
            .borrow();
        Self {
            expander,
            widths: borrow.widths(),
        }
    }

    /// Port of `format_replace()`'s conditional selection; `expression` must begin with `?`.
    /// Looks up each condition before trying recursive expansion and expands only the selected value.
    /// An unmatched final argument is a fallback; no fallback yields empty bytes. Callbacks may re-enter the tree.
    fn condition(&mut self, expression: &[u8], modifiers: ModifierFlags, time_format: Option<&[u8]>) -> BString {
        // Step 1: split condition/value pairs lazily so unselected values have no expansion effects.
        let mut remaining = &expression[1..];
        loop {
            let Some((condition, rest)) = self
                .expander
                .choose(remaining)
            else {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"no condition matched in '");
                        message.bytes(&expression[1..]);
                        message.bytes(b"'; using last arg");
                    });
                return self
                    .expander
                    .expand_bytes(remaining);
            };
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"condition is: ");
                    message.bytes(condition);
                });
            // Step 2: resolve the condition before scanning its value's separator, preserving budget checks.
            let found = self.condition_value(condition, modifiers, time_format);
            let choices = self
                .expander
                .choose(rest);
            let is_true = format_true(&found);
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"condition '");
                    message.bytes(condition);
                    message.bytes(if is_true { b"' is true" } else { b"' is false" });
                });
            // Step 3: expand only a selected value; otherwise advance to the next pair or empty fallback.
            if is_true {
                return self
                    .expander
                    .expand_bytes(choices.map_or(rest, |(selected, _)| selected));
            }
            let Some((_, next)) = choices else {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"no condition matched in '");
                        message.bytes(&expression[1..]);
                        message.bytes(b"'; using empty string");
                    });
                return BString::default();
            };
            remaining = next;
        }
    }

    /// Resolves a conditional's key before trying recursive expansion, as in `format_replace()`.
    /// An unchanged, unknown condition is false; lookup and expansion diagnostics retain their original order.
    fn condition_value(
        &mut self,
        condition: &[u8],
        modifiers: ModifierFlags,
        time_format: Option<&[u8]>,
    ) -> BString {
        if let Some(found) = FormatLookup::new(
            self.expander
                .tree_mut(),
        )
        .find(condition, modifiers, time_format)
        {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"condition '");
                    message.bytes(condition);
                    message.bytes(b"' found: ");
                    message.bytes(&found);
                });
            return found;
        }
        let expanded = self
            .expander
            .expand_bytes(condition);
        if expanded.as_slice() != condition {
            return expanded;
        }
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"condition '");
                message.bytes(condition);
                message.bytes(b"' not found; assuming false");
            });
        BString::default()
    }

    /// Port of `format_replace()`: selects a value, then re-expands, substitutes, trims, pads and measures it.
    /// Recursive stages may invoke callbacks or jobs. Only a successful value is appended, bounded by its first NUL.
    /// # Errors
    /// Syntax and unavailable loop targets propagate without changing `buffer`'s prefix.
    fn replace(&mut self, key: &[u8], buffer: &mut Vec<u8>) -> Result<()> {
        // Step 1: parse and select a value without touching the caller's output prefix on failure.
        let (list, offset) = ModifierParser::new(self.expander).parse(key);
        let replacement = Replacement::parse(self.expander, &list);
        let flags = replacement.flags;
        let input = &key[offset..];
        let value = match self.replacement_value(input, &replacement) {
            Ok(value) => value,
            Err(error) => {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"failed ");
                        message.bytes(key);
                    });
                return Err(error);
            }
        };
        // Step 2: transform expanded bytes before sizing; substitutions can change both length and width.
        let value = self.expand_value(value, &replacement);
        let mut value = self.size_value(value, &replacement);
        // Step 3: measure the final sized value, append its C-string prefix, then log the committed replacement.
        if flags.contains(ModifierFlags::LENGTH) {
            value = composed_value(|message| write!(message, "{}", value.len()));
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"replacing with length: ");
                    message.bytes(&value);
                });
        }
        if flags.contains(ModifierFlags::WIDTH) {
            let width = format_width(self.widths, &value);
            value = composed_value(|message| write!(message, "{width}"));
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"replacing with width: ");
                    message.bytes(&value);
                });
        }
        buffer.extend_from_slice(c_string_bytes(&value));
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"replaced '");
                message.bytes(key);
                message.bytes(b"' with '");
                message.bytes(&value);
                message.bytes(b"'");
            });
        Ok(())
    }

    /// Runs `format_replace()`'s optional re-expansion before its ordered regex substitutions.
    /// Takes and returns the same value owner unless a selected transformation replaces it.
    fn expand_value(&mut self, mut value: BString, replacement: &Replacement<'_>) -> BString {
        let flags = replacement.flags;
        if flags.contains(ModifierFlags::EXPAND) {
            value = self
                .expander
                .expand_bytes(&value);
        } else if flags.contains(ModifierFlags::EXPAND_TIME) {
            let mut state = self
                .expander
                .state();
            state.flags |= ExpandFlags::TIME;
            value = Expander::with_state(
                self.expander
                    .tree_mut(),
                state,
            )
            .expand_bytes(&value);
        }
        for substitution in &replacement.substitutions {
            let pattern = self
                .expander
                .expand_bytes(substitution.argument(0));
            let replacement = self
                .expander
                .expand_bytes(substitution.argument(1));
            value = substitution.substitute(&value, &pattern, &replacement);
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"substitute '");
                    message.bytes(&pattern);
                    message.bytes(b"' to '");
                    message.bytes(&replacement);
                    message.bytes(b"': ");
                    message.bytes(&value);
                });
        }
        value
    }

    /// Applies `format_replace()`'s column clipping/marker before padding, preserving diagnostic order.
    fn size_value(&self, mut value: BString, replacement: &Replacement<'_>) -> BString {
        if replacement.limit != 0 {
            let trimmed = if replacement.limit > 0 {
                format_trim_left(self.widths, &value, replacement.limit as u32)
            } else {
                format_trim_right(
                    self.widths,
                    &value,
                    replacement
                        .limit
                        .unsigned_abs(),
                )
            };
            let changed = trimmed != value;
            value = trimmed;
            if let Some(marker) = replacement
                .marker
                .filter(|_| changed)
            {
                let mut marked = Vec::with_capacity(value.len() + marker.len());
                if replacement.limit < 0 {
                    marked.extend_from_slice(marker);
                }
                marked.extend_from_slice(&value);
                if replacement.limit > 0 {
                    marked.extend_from_slice(marker);
                }
                value = marked.into();
            }
            self.expander
                .log(b"format_replace", |message| {
                    write!(message, "applied length limit {}: ", replacement.limit);
                    message.bytes(&value);
                });
        }
        if replacement.width != 0 {
            let width = replacement
                .width
                .unsigned_abs();
            let padded = if replacement.width > 0 {
                self.widths
                    .pad(&value, width)
            } else {
                self.widths
                    .rpad(&value, width)
            };
            value = padded.into();
            self.expander
                .log(b"format_replace", |message| {
                    write!(message, "applied padding width {}: ", replacement.width);
                    message.bytes(&value);
                });
        }
        value
    }

    /// Selects the first applicable value stage in `format_replace()`'s fixed priority order.
    /// Flags are cumulative, not exclusive; client subqueries themselves overwrite in capability/feature/environment order.
    /// # Errors
    /// Missing ordinary values become empty bytes; invalid loop targets or operand syntax are errors.
    fn replacement_value(&mut self, input: &[u8], replacement: &Replacement<'_>) -> Result<BString> {
        let flags = replacement.flags;
        // Step 1: terminal client/literal/character/colour stages outrank every loop and expression.
        if let Some(value) = self.direct_value(input, replacement) {
            return Ok(value);
        }
        // Step 2: target loops win before searches or operators, even when several modifiers accumulated.
        if flags.intersects(
            ModifierFlags::SESSIONS
                | ModifierFlags::WINDOWS
                | ModifierFlags::PANES
                | ModifierFlags::CLIENTS
                | ModifierFlags::OPTIONS
                | ModifierFlags::ENVIRON
                | ModifierFlags::WINDOW_NAME
                | ModifierFlags::SESSION_NAME,
        ) {
            return self.loop_value(input, replacement);
        }
        if let Some(search) = replacement.search {
            let expanded = self
                .expander
                .expand_bytes(input);
            return Ok(FormatLookup::new(
                self.expander
                    .tree_mut(),
            )
            .search(search, &expanded));
        }
        if flags.contains(ModifierFlags::REPEAT) {
            return self.repeat_value(input);
        }
        if flags.contains(ModifierFlags::NOT) {
            return Ok(bool_value(!format_true(
                &self
                    .expander
                    .expand_bytes(input),
            )));
        }
        if flags.contains(ModifierFlags::NOT_NOT) {
            return Ok(bool_value(format_true(
                &self
                    .expander
                    .expand_bytes(input),
            )));
        }
        if let Some(boolean) = replacement.boolean {
            return Ok(self
                .expander
                .boolean(input, boolean.name() == b"&&"));
        }
        if let Some(compare) = replacement.compare {
            return self.compare_value(input, compare);
        }
        // Step 3: conditions and arithmetic precede nested expansion, then ordinary key lookup.
        Ok(self.expression_value(input, replacement))
    }

    /// Selects `format_replace()`'s terminal value overrides, returning `None` when none is selected.
    /// Only the winning branch expands input; no lower-priority callbacks or jobs are run.
    fn direct_value(&mut self, input: &[u8], replacement: &Replacement<'_>) -> Option<BString> {
        let flags = replacement.flags;
        if flags.intersects(
            ModifierFlags::CLIENT_TERMCAP | ModifierFlags::CLIENT_TERMFEAT | ModifierFlags::CLIENT_ENVIRON,
        ) {
            return Some(self.client_value(input, flags));
        }
        if flags.contains(ModifierFlags::CYCLE) {
            return Some(LoopExpander::new(self.expander).cycle(input, replacement.cycle_count));
        }
        if flags.contains(ModifierFlags::LITERAL) {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"literal string is '");
                    message.bytes(input);
                    message.bytes(b"'");
                });
            return Some(
                self.expander
                    .unescape_bytes(input),
            );
        }
        if flags.contains(ModifierFlags::CHARACTER) {
            let expanded = self
                .expander
                .expand_bytes(input);
            return Some(match strtonum(&expanded, 32, 126) {
                Ok(character) => BString::from(vec![character as u8]),
                Err(_) => BString::default(),
            });
        }
        if flags.contains(ModifierFlags::COLOUR) {
            return Some(self.colour_value(input, flags));
        }
        None
    }

    /// Expands the first selected target loop/name query in `format_replace()` order.
    /// The caller must establish that a loop/name flag is set.
    /// # Errors
    /// Missing required targets yield `ExpressionInvalid`, without appending any replacement bytes.
    fn loop_value(&mut self, input: &[u8], replacement: &Replacement<'_>) -> Result<BString> {
        let flags = replacement.flags;
        if flags.contains(ModifierFlags::SESSIONS) {
            return LoopExpander::new(self.expander)
                .loop_sessions(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::WINDOWS) {
            return LoopExpander::new(self.expander)
                .loop_windows(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::PANES) {
            return LoopExpander::new(self.expander)
                .loop_panes(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::CLIENTS) {
            return LoopExpander::new(self.expander)
                .loop_clients(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::OPTIONS) {
            return LoopExpander::new(self.expander)
                .loop_options(input, replacement.loop_flags)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::ENVIRON) {
            return LoopExpander::new(self.expander)
                .loop_environ(input, replacement.loop_flags)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::WINDOW_NAME) {
            return LoopExpander::new(self.expander)
                .window_name(input)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        Ok(LoopExpander::new(self.expander).session_name(input))
    }

    /// Port of `format_replace()`'s comparison branch; expands left then right before matching raw bytes.
    /// # Errors
    /// Missing operand separation yields `ExpressionInvalid` before comparison diagnostics.
    fn compare_value(&mut self, input: &[u8], compare: &FormatModifier) -> Result<BString> {
        let (left, right) = self
            .expander
            .expand_choice(input)
            .ok_or(FormatError::ExpressionInvalid)?;
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"compare ");
                message.bytes(compare.name());
                message.bytes(b" left is: ");
                message.bytes(&left);
            });
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"compare ");
                message.bytes(compare.name());
                message.bytes(b" right is: ");
                message.bytes(&right);
            });
        if compare.name() == b"m" {
            return Ok(compare.match_value(
                self.widths,
                self.expander
                    .tree()
                    .style_links(),
                &left,
                &right,
            ));
        }
        let order = left.cmp(&right);
        Ok(bool_value(match compare.name() {
            b"==" => order.is_eq(),
            b"!=" => order.is_ne(),
            b"<" => order.is_lt(),
            b">" => order.is_gt(),
            b"<=" => order.is_le(),
            b">=" => order.is_ge(),
            _ => false,
        }))
    }

    /// Resolves the remaining conditional/arithmetic/nested/key stages of `format_replace()`.
    /// Invalid arithmetic and missing keys yield empty bytes; callbacks run without a registry borrow.
    fn expression_value(&mut self, input: &[u8], replacement: &Replacement<'_>) -> BString {
        let flags = replacement.flags;
        let time_format = replacement
            .time_format
            .as_ref()
            .map(|format| format.as_slice());
        if input.first() == Some(&b'?') {
            return self.condition(input, flags, time_format);
        }
        if let Some(expression) = replacement.expression {
            return ArithmeticExpander::new(self.expander)
                .expression(expression, input)
                .unwrap_or_default();
        }
        if has_format(input) {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"expanding inner format '");
                    message.bytes(input);
                    message.bytes(b"'");
                });
            return self
                .expander
                .expand_bytes(input);
        }
        let value = FormatLookup::new(
            self.expander
                .tree_mut(),
        )
        .find(input, flags, time_format);
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"format '");
                message.bytes(input);
                match &value {
                    Some(value) => {
                        message.bytes(b"' found: ");
                        message.bytes(value);
                    }
                    None => message.bytes(b"' not found"),
                }
            });
        value.unwrap_or_default()
    }

    /// Port of `format_replace()`'s target-client queries, read under one shared registry borrow.
    /// A missing client or terminal description, or an unattached client, yields empty bytes even for environment queries.
    /// Queries are independent: feature overwrites capability, then environment overwrites either result.
    fn client_value(&self, input: &[u8], flags: ModifierFlags) -> BString {
        let tree = self
            .expander
            .tree();
        tree.with_target_client(|client| {
            if !client.has_terminal_description()
                || client
                    .flags()
                    .intersects(ClientFlags::UNATTACHED)
            {
                return BString::default();
            }
            let mut value = BString::default();
            if flags.contains(ModifierFlags::CLIENT_TERMCAP) {
                value = bool_value(client.terminal_has_capability(input));
            }
            if flags.contains(ModifierFlags::CLIENT_TERMFEAT) {
                value = bool_value(client.terminal_feature_present(input));
            }
            if flags.contains(ModifierFlags::CLIENT_ENVIRON) {
                let entry = client
                    .environ()
                    .find(input);
                value = entry
                    .and_then(|entry| entry.value())
                    .unwrap_or_default();
            }
            value
        })
        .unwrap_or_default()
    }

    /// Port of `format_replace()`'s colour stage: expands once, then returns RGB hex or a client-aware SGR.
    /// Background wins over foreground when both are set; `none` resets SGR. Unusable colours yield empty bytes.
    /// Client state is read only after recursive expansion has ended; no terminal output is emitted here.
    fn colour_value(&mut self, input: &[u8], flags: ModifierFlags) -> BString {
        let expanded = self
            .expander
            .expand_bytes(input);
        if flags.intersects(ModifierFlags::COLOUR_ESC_FG | ModifierFlags::COLOUR_ESC_BG) {
            if expanded.eq_ignore_ascii_case(b"none") {
                return BString::from(b"\x1b[0m");
            }
            let Ok(colour) = Colour::try_from(expanded.as_slice()) else {
                return BString::default();
            };
            let background = flags.contains(ModifierFlags::COLOUR_ESC_BG);
            let tree = self
                .expander
                .tree();
            let client = tree.target_client_key();
            let escape = tree
                .borrow()
                .with_clients(|clients| {
                    let facts = match client.and_then(|key| clients.client(key)) {
                        Some(client) => client.colour_escape_facts(colour),
                        None => ColourEscapeFacts {
                            theme_colour: None,
                            rgb: true,
                            colours_256: true,
                        },
                    };
                    colour.to_escape(facts, background)
                });
            return BString::from(escape.unwrap_or_default());
        }
        let rgb = match Colour::try_from(expanded.as_slice()) {
            Ok(colour) => colour.to_rgb(),
            Err(_) => None,
        };
        match rgb {
            Some((red, green, blue)) => {
                composed_value(|message| write!(message, "{red:02x}{green:02x}{blue:02x}"))
            }
            None => BString::default(),
        }
    }

    /// Port of `format_replace()`'s repeat stage, expanding value before count, then allocating once.
    /// Invalid counts or oversized results contribute empty bytes; failed operand separation stops the replacement.
    fn repeat_value(&mut self, input: &[u8]) -> Result<BString> {
        let (value, count) = self
            .expander
            .expand_choice(input)
            .ok_or(FormatError::ExpressionInvalid)?;
        let Ok(count) = strtonum(&count, 1, i64::from(FORMAT_MAX_REPEAT)) else {
            return Ok(BString::default());
        };
        let value = c_string_bytes(&value);
        let count = count as usize;
        if !value.is_empty() && count > FORMAT_MAX_REPEAT_SIZE / value.len() {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"repeat is too long: ");
                    message.bytes(input);
                });
            return Ok(BString::default());
        }
        // The byte cap bounds copying; the final repeat loop no longer samples the clock.
        Ok(value
            .repeat(count)
            .into())
    }
}

/// Expands one format using the queue target and owns the result.
/// Port of `format_single_from_target()`: installs target defaults before expansion, which may
/// resolve callbacks, schedule jobs or log diagnostics, and drops the temporary tree afterwards.
pub fn format_single_from_target(
    borrow: FormatBorrow<'_>,
    item: impl Into<FormatQueueItem>,
    format: &[u8],
) -> BString {
    FormatTree::from_target(borrow, item).expand(format)
}

/// Orders a key snapshot in place, preserving unsorted order or reversing it when explicitly requested.
/// Non-order criteria use the supplied domain comparator; reversing applies to its complete ordering.
fn sort_format_keys<K>(keys: &mut [K], criteria: &SortCriteria, mut compare: impl FnMut(&K, &K) -> Ordering) {
    if criteria.order() == SortOrder::SORT_END {
        return;
    }
    if criteria.order() == SortOrder::SORT_ORDER {
        if criteria.reversed() != 0 {
            keys.reverse();
        }
        return;
    }
    keys.sort_by(|left, right| {
        let order = compare(left, right);
        if criteria.reversed() != 0 {
            order.reverse()
        } else {
            order
        }
    });
}

/// Object and value loops borrow the engine without owning expansion state.
struct LoopExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

/// Owned flattened option row whose text and array metadata survive the source store borrow.
/// Empty arrays still have one row marked both first and last; scalar rows have no array key.
struct FormatLoopOption {
    name: BString,
    value: BString,
    array_key: Option<BString>,
    array_count: u32,
    is_array: bool,
    is_hook: bool,
    is_user: bool,
    is_first_array_item: bool,
    is_last_array_item: bool,
}

impl FormatLoopOption {
    /// Installs the row's option and array fields before the caller adds target and mode defaults.
    /// The legacy array-index field is a byte-key alias, including for named keys.
    fn add_fields(&self, child: &mut FormatTree) {
        child.add(b"option_name", |message| message.bytes(&self.name));
        child.add(b"option_value", |message| message.bytes(&self.value));
        child.add(b"option_is_array", |message| write!(message, "{}", i32::from(self.is_array)));
        let array_key = self
            .array_key
            .as_deref()
            .map_or(b"".as_slice(), |key| key.as_slice());
        child.add(b"option_array_key", |message| message.bytes(array_key));
        // The historical index field is an alias even when the key is not numeric.
        child.add(b"option_array_index", |message| message.bytes(array_key));
        child.add(b"option_array_first", |message| write!(message, "{}", i32::from(self.is_first_array_item)));
        child.add(b"option_array_last", |message| write!(message, "{}", i32::from(self.is_last_array_item)));
        child.add(b"option_array_count", |message| write!(message, "{}", self.array_count));
        child.add(b"option_is_hook", |message| write!(message, "{}", i32::from(self.is_hook)));
        child.add(b"option_is_user", |message| write!(message, "{}", i32::from(self.is_user)));
    }
}

/// Copies directly stored options in name and array-key order into flattened display rows.
/// Renders values while the store is borrowed but does not expand formats or invoke mode defaults.
fn snapshot_option_rows(characters: &LoggedCharacterTable, options: &OptionStore) -> Vec<FormatLoopOption> {
    let mut snapshot = Vec::new();
    for entry in options.entries() {
        let definition = entry.definition();
        let is_array = entry.is_array();
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let array_count = entry
            .array_items()
            .count() as u32;
        if array_count == 0 {
            snapshot.push(FormatLoopOption {
                name: BString::from(entry.name()),
                value: entry.to_bytes(characters, None, false),
                array_key: None,
                array_count,
                is_array,
                is_hook,
                is_user: definition.is_none(),
                is_first_array_item: is_array,
                is_last_array_item: is_array,
            });
        } else {
            for (index, item) in entry
                .array_items()
                .enumerate()
            {
                let key = item.key();
                let key_string = build_c_string(|message| message.bytes(&key));
                snapshot.push(FormatLoopOption {
                    name: BString::from(entry.name()),
                    value: entry.to_bytes(characters, Some(key_string.to_bytes()), false),
                    array_key: Some(key),
                    array_count,
                    is_array,
                    is_hook,
                    is_user: definition.is_none(),
                    is_first_array_item: index == 0,
                    is_last_array_item: index + 1 == array_count as usize,
                });
            }
        }
    }
    snapshot
}

impl<'e, 'tree, 'core> LoopExpander<'e, 'tree, 'core> {
    /// Borrows the recursive engine without allocating another expansion state.
    fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Tests whether the expanded name identifies an existing session.
    fn session_name(&mut self, input: &[u8]) -> BString {
        let name = self
            .expander
            .expand_bytes(input);
        let parent = self
            .expander
            .tree();
        let found = parent
            .borrow()
            .with_registry(|registry| {
                registry
                    .session_key_by_name(&name)
                    .is_some()
            });
        bool_value(found)
    }

    /// Tests whether a window in the target session has the expanded name.
    /// Returns `None` without expansion when no session key exists, or when the session has disappeared.
    fn window_name(&mut self, input: &[u8]) -> Option<BString> {
        let session_key = self
            .expander
            .tree()
            .session_key()?;
        let name = self
            .expander
            .expand_bytes(input);
        let parent = self
            .expander
            .tree();
        let found = parent
            .borrow()
            .with_registry(|registry| {
                let session = registry.session(session_key)?;
                Some(
                    session
                        .windows()
                        .values()
                        .any(|key| {
                            let window = registry
                                .winlink(*key)
                                .and_then(WinLink::window_key);
                            window
                                .and_then(|key| registry.window_storage(key))
                                .is_some_and(|window| window.name() == name.as_bstr())
                        }),
                )
            })?;
        Some(bool_value(found))
    }

    /// Appends a child's expansion using the parent's recursive limits and start time.
    /// Child callbacks and jobs execute after the caller's registry snapshot borrow has ended.
    fn expand_child(&mut self, child: &mut FormatTree, template: &[u8], output: &mut Vec<u8>) {
        let expanded = Expander::with_state(
            child,
            self.expander
                .state(),
        )
        .expand_bytes(template);
        output.extend_from_slice(&expanded);
    }

    /// Port of `format_loop_sessions()`: concatenates templates over a sorted session-key snapshot.
    /// The optional second template selects the target client's active session; stale keys are skipped.
    /// Builds defaults and expands only after registry reads end; an empty snapshot yields empty bytes.
    fn loop_sessions(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        // Snapshot only keys: defaults and recursive expansion may re-enter or change the registry.
        let session_keys = parent
            .borrow()
            .with_registry(|registry| ordered_session_keys(registry, criteria));
        let mut output = Vec::new();
        for (index, &session_key) in session_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            // Re-read metadata after the previous item's callbacks; stale keys are skipped.
            let metadata = parent
                .borrow()
                .with_registry_and_clients(|models, clients| {
                    let session = models.session(session_key)?;
                    let active_session = parent
                        .target_client_key()
                        .and_then(|key| clients.client_session(models, key));
                    Some((
                        session.id(),
                        active_session.is_some_and(|active_session| active_session.id() == session.id()),
                    ))
                });
            let Some((session_id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_sessions", |message| write!(message, "session loop: ${}", session_id.get()));
            let template = if is_active {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            child.add_loop_position(index, session_keys.len());
            child.defaults_by_key(parent.target_client_key(), Some(session_key), None, None);
            self.expand_child(&mut child, template, &mut output);
        }
        Some(output.into())
    }

    /// Port of `format_loop_windows()`: expands the target session's sorted winlinks with active choices.
    /// Neighbour fields follow iteration order without wrapping; callbacks run outside registry borrows.
    /// Returns `None` if the target session is unavailable and skips links removed between iterations.
    fn loop_windows(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        // Step 1: snapshot sorted identities before defaults and expansion can re-enter the registry.
        let session_key = self
            .expander
            .tree()
            .session_key()?;
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        let window_links = parent
            .borrow()
            .with_registry(|registry| ordered_window_links(registry, session_key, criteria))?;
        let mut output = Vec::new();
        // Step 2: refresh each live link's metadata, then construct its child outside registry borrows.
        for (index, &window_link) in window_links
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let metadata = parent
                .borrow()
                .with_registry(|registry| {
                    let link = registry.winlink(window_link)?;
                    let window = registry.window_storage(link.window_key()?)?;
                    Some((
                        link.index(),
                        window.id(),
                        registry
                            .session(session_key)?
                            .current_key(),
                    ))
                });
            let Some((window_index, window_id, active_window_link)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_windows", |message| {
                    write!(message, "window loop: {} @{}", window_index as u32, window_id.get())
                });
            let template = if active_window_link == Some(window_link) {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::Window(window_id));
            child.add_loop_position(index, window_links.len());
            self.add_window_neighbours(&mut child, &window_links, index, active_window_link);
            child.defaults_by_key(parent.target_client_key(), Some(session_key), Some(window_link), None);
            self.expand_child(&mut child, template, &mut output);
        }
        // Step 3: transfer concatenated bytes after every child has released its owner pin.
        Some(output.into())
    }

    /// Installs `format_loop_windows()`'s neighbours in sorted iteration order, without wrapping.
    /// Called before defaults so mode callbacks see the same fields as the original loop.
    fn add_window_neighbours(
        &self,
        child: &mut FormatTree,
        window_links: &[WinLinkKey],
        index: usize,
        active_window_link: Option<WinLinkKey>,
    ) {
        let parent = self
            .expander
            .tree();
        // Neighbours follow the sorted iteration order, not window indices, and never wrap.
        let previous_window_link = if index > 0 { Some(window_links[index - 1]) } else { None };
        let next_window_link = window_links
            .get(index + 1)
            .copied();
        child.add(b"window_after_active", |message| {
            write!(
                message,
                "{}",
                i32::from(previous_window_link.is_some() && previous_window_link == active_window_link)
            )
        });
        child.add(b"window_before_active", |message| {
            write!(
                message,
                "{}",
                i32::from(next_window_link.is_some() && next_window_link == active_window_link)
            )
        });
        if let Some(next) = next_window_link {
            let characters = parent
                .borrow()
                .characters();
            child.add_window_neighbour(characters, next, active_window_link, b"next");
        }
        if let Some(previous) = previous_window_link {
            let characters = parent
                .borrow()
                .characters();
            child.add_window_neighbour(characters, previous, active_window_link, b"prev");
        }
    }

    /// Port of `format_loop_panes()`: expands a sorted pane-key snapshot, choosing an active-pane template.
    /// Child defaults and callbacks run outside registry borrows; removed panes are skipped.
    /// Returns `None` when the target window is unavailable, or empty bytes when its snapshot is empty.
    fn loop_panes(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let window_key = self
            .expander
            .tree()
            .window_key()?;
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        let borrow = parent.borrow();
        let pane_keys = borrow.with_registry_and_screens(|models, screens| {
            ordered_pane_keys(models, window_key, criteria, |left, right| {
                borrow
                    .presentation()
                    .compare_pane_titles(screens, left, right)
            })
        })?;
        let mut output = Vec::new();
        for (index, &pane_key) in pane_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let metadata = parent
                .borrow()
                .with_registry(|registry| {
                    Some((
                        registry
                            .pane(pane_key)?
                            .id(),
                        registry
                            .window_storage(window_key)?
                            .active_key()
                            == Some(pane_key),
                    ))
                });
            let Some((pane_id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_panes", |message| write!(message, "pane loop: %{}", pane_id.get()));
            let template = if is_active {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::Pane(pane_id));
            child.add_loop_position(index, pane_keys.len());
            child.defaults_by_key(
                parent.target_client_key(),
                parent.session_key(),
                parent.winlink_key(),
                Some(pane_key),
            );
            self.expand_child(&mut child, template, &mut output);
        }
        Some(output.into())
    }

    /// Port of `format_loop_clients()`: concatenates expansions for attached clients in snapshot order.
    /// Each child retains that client as its job owner before defaults or callbacks run.
    fn loop_clients(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let parent = self
            .expander
            .tree();
        let client_keys = parent
            .borrow()
            .with_clients(|clients| ordered_client_keys(clients, criteria));
        let mut output = Vec::new();
        for (index, &client_key) in client_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(Some(client_key), FormatTag::None);
            child.add_loop_position(index, client_keys.len());
            child.defaults_by_key(
                Some(client_key),
                parent.session_key(),
                parent.winlink_key(),
                parent.pane_key(),
            );
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    /// Port of `format_loop_options()`: expands owned option rows selected by scope flags.
    /// Arrays flatten to item rows, with one row for an empty array; row fields precede mode defaults.
    /// Missing or unsupported scopes yield empty output, and store borrows end before expansion.
    fn loop_options(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let parent = self
            .expander
            .tree();
        let borrow = parent.borrow();
        let options = snapshot_loop_options(parent, borrow.globals(), borrow.characters(), flags);
        let mut output = Vec::new();
        for (index, option) in options
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_add_option", |message| {
                    message.bytes(b"option loop: ");
                    message.bytes(&option.name);
                });
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            // Positions count flattened rows, including the single row for an empty array.
            child.add_loop_position(index, options.len());
            option.add_fields(&mut child);
            self.apply_parent_defaults(&mut child);
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    /// Port of `format_loop_environ()`: expands an owned session, global or job-client environment snapshot.
    /// Removed and hidden entries remain rows with explicit flags; row fields precede mode defaults.
    /// An unavailable owner or unsupported flag combination produces empty output.
    fn loop_environ(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let parent = self
            .expander
            .tree();
        let snapshot = |environment: &Environment| {
            let entries = environment.entries();
            let mut snapshot = Vec::with_capacity(entries.len());
            for entry in entries {
                snapshot.push((BString::from(entry.name()), entry.value(), entry.is_hidden()));
            }
            snapshot
        };
        let entries = match flags {
            b"" | b"s" => parent.with_session(|session| snapshot(session.environ())),
            b"g" => {
                let globals = parent
                    .borrow()
                    .globals();
                Some(snapshot(
                    &globals
                        .global_environment()
                        .borrow(),
                ))
            }
            // Client environment belongs to the job owner, not the target client.
            b"c" => parent.with_job_client(|client| snapshot(client.environ())),
            _ => None,
        };
        let Some(entries) = entries else {
            return Some(BString::default());
        };
        let mut output = Vec::new();
        for (index, (name, value, is_hidden)) in entries
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_environ", |message| {
                    message.bytes(b"environment loop: ");
                    message.bytes(name);
                });
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            child.add_loop_position(index, entries.len());
            child.add(b"environ_name", |message| message.bytes(name));
            child.add(b"environ_value", |message| {
                if let Some(value) = value {
                    message.bytes(value);
                }
            });
            child.add(b"environ_hidden", |message| write!(message, "{}", i32::from(*is_hidden)));
            child.add(b"environ_removed", |message| write!(message, "{}", i32::from(value.is_none())));
            self.apply_parent_defaults(&mut child);
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    /// Applies parent targets after loop fields exist, allowing mode callbacks to inspect those fields.
    fn apply_parent_defaults(&self, child: &mut FormatTree) {
        let parent = self
            .expander
            .tree();
        // Mode defaults may inspect loop fields, so callers install them before this callback boundary.
        child.defaults_by_key(
            parent.target_client_key(),
            parent.session_key(),
            parent.winlink_key(),
            parent.pane_key(),
        );
    }

    /// Selects a raw comma-delimited status frame from the expansion start time and a nonzero tick count.
    /// Empty frames, non-status trees or suppressed cycles yield empty bytes; multiple frames arm redraw.
    fn cycle(&mut self, frames: &[u8], count: u32) -> BString {
        let state = self
            .expander
            .state();
        if frames.is_empty()
            || !self
                .expander
                .tree()
                .flags()
                .contains(FormatFlags::STATUS)
            || state
                .flags
                .contains(ExpandFlags::NO_CYCLE)
        {
            return BString::default();
        }
        let frame_count = frames
            .iter()
            .filter(|byte| **byte == b',')
            .count()
            + 1;
        let index = (state.start_time / u64::from(count * FORMAT_CYCLE_PERIOD) % frame_count as u64) as usize;
        if frame_count > 1 {
            self.arm_cycle_timer();
        }
        BString::from(
            frames
                .split(|byte| *byte == b',')
                .nth(index)
                .expect("cycle frame index"),
        )
    }

    /// Arms the job client's next animation redraw without postponing an already-armed deadline.
    /// A missing job client is ignored; a registered client must have a cycle deadline order.
    fn arm_cycle_timer(&self) {
        let parent = self
            .expander
            .tree();
        let timer = parent.with_job_client(|client| {
            (
                client
                    .key()
                    .expect("client missing model key"),
                client
                    .format_cycle_deadline_order()
                    .expect("client missing cycle deadline order"),
            )
        });
        let Some((client_key, order)) = timer else { return };
        let deadlines = parent
            .borrow()
            .deadlines();
        let owner = DeadlineOwner::Client(client_key);
        // Repeated status expansions must not postpone an already scheduled redraw.
        if deadlines.is_armed(owner, DeadlineKind::ClientFormatCycle) {
            return;
        }
        deadlines
            .records()
            .borrow_mut()
            .register(
                owner,
                DeadlineKind::ClientFormatCycle,
                order,
                Instant::now() + Duration::from_millis(u64::from(FORMAT_CYCLE_PERIOD)),
            );
    }
}

/// Snapshots sessions in name order, optionally sorting by ID or descending activity with name ties.
/// Requires indexed sessions to remain present for the duration of the shared registry borrow.
fn ordered_session_keys(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<SessionKey> {
    let mut session_keys = Vec::new();
    let mut next_session = registry.first_session_key();
    while let Some(session_key) = next_session {
        let session = registry
            .session(session_key)
            .expect("indexed session");
        session_keys.push(session_key);
        next_session = registry.next_session_key(session.name());
    }
    sort_format_keys(&mut session_keys, criteria, |left, right| {
        let left = registry
            .session(*left)
            .expect("listed session");
        let right = registry
            .session(*right)
            .expect("listed session");
        let primary = match criteria.order() {
            SortOrder::SORT_INDEX => left
                .id()
                .cmp(&right.id()),
            SortOrder::SORT_ACTIVITY => right
                .activity_time()
                .cmp(&left.activity_time()),
            _ => Ordering::Equal,
        };
        primary.then_with(|| {
            left.name()
                .cmp(right.name())
        })
    });
    session_keys
}

/// Snapshots a session's links in index order, then applies the requested activity or index sort.
/// Uses window names for ties; returns `None` for a missing session and assumes listed links are live.
fn ordered_window_links(
    registry: &ModelRegistry,
    session_key: SessionKey,
    criteria: &SortCriteria,
) -> Option<Vec<WinLinkKey>> {
    let mut window_links = registry.session_winlink_keys(session_key)?;
    sort_format_keys(&mut window_links, criteria, |left, right| {
        let left = registry
            .winlink(*left)
            .expect("listed winlink");
        let right = registry
            .winlink(*right)
            .expect("listed winlink");
        let left_window_key = left
            .window_key()
            .expect("linked window");
        let right_window_key = right
            .window_key()
            .expect("linked window");
        let left_window = registry
            .window_storage(left_window_key)
            .expect("linked window");
        let right_window = registry
            .window_storage(right_window_key)
            .expect("linked window");
        let primary = match criteria.order() {
            SortOrder::SORT_ACTIVITY => right_window
                .activity_time()
                .cmp(&left_window.activity_time()),
            SortOrder::SORT_INDEX => left
                .index()
                .cmp(&right.index()),
            _ => Ordering::Equal,
        };
        primary.then_with(|| {
            left_window
                .name()
                .cmp(right_window.name())
        })
    });
    Some(window_links)
}

/// Snapshots index, stacking or ID ranks; the caller supplies borrowed visible-title comparisons.
/// Returns `None` for a missing window; the title comparator must not re-enter models or perform effects.
fn ordered_pane_keys(
    registry: &ModelRegistry,
    window_key: WindowKey,
    criteria: &SortCriteria,
    mut compare_titles: impl FnMut(PaneKey, PaneKey) -> Ordering,
) -> Option<Vec<PaneKey>> {
    let window = registry.window_storage(window_key)?;
    let mut pane_keys = window
        .panes()
        .to_vec();
    let rank = |pane_key| {
        let pane = registry
            .pane(pane_key)
            .expect("listed pane");
        match criteria.order() {
            SortOrder::SORT_INDEX => window
                .pane_index(pane_key, 0)
                .expect("window pane"),
            SortOrder::SORT_Z => pane_loop_zindex(registry, window, pane_key),
            _ => pane
                .id()
                .get(),
        }
    };
    sort_format_keys(&mut pane_keys, criteria, |left, right| {
        rank(*left)
            .cmp(&rank(*right))
            .then_with(|| compare_titles(*left, *right))
    });
    Some(pane_keys)
}

/// Computes the loop's stacking rank, counting floating panes until the target or a non-indexed pane.
/// Unlike the general z-index query, a retained pane outside index order terminates this walk.
fn pane_loop_zindex(registry: &ModelRegistry, window: &Window, pane_key: PaneKey) -> u32 {
    let mut index = 0;
    for candidate in window.z_order_keys() {
        // Respawn can temporarily leave a retained pane stacked but outside the index order.
        // Preserve the loop's stop boundary rather than counting past it as pane_zindex does.
        if !window
            .panes()
            .contains(&candidate)
        {
            break;
        }
        let pane = registry
            .pane(candidate)
            .expect("z-order pane");
        let floating = window.pane_is_floating(pane);
        if candidate == pane_key {
            return index + u32::from(!floating);
        }
        index += u32::from(floating);
    }
    index
}

/// Snapshots only attached clients, optionally sorting descending activity with byte-name ties.
/// Filtering and comparison occur within the caller's shared registry borrow.
fn ordered_client_keys(clients: &ClientRegistry, criteria: &SortCriteria) -> Vec<ClientKey> {
    use crate::kernel::client_flags::ClientFlags;
    let mut client_keys = clients.client_keys();
    client_keys.retain(|key| {
        clients
            .client(*key)
            .is_some_and(|client| {
                let flags = client.flags();
                !flags.intersects(ClientFlags::UNATTACHED) && flags.intersects(ClientFlags::ATTACHED)
            })
    });
    sort_format_keys(&mut client_keys, criteria, |left, right| {
        let left = clients
            .client(*left)
            .expect("listed client");
        let right = clients
            .client(*right)
            .expect("listed client");
        let primary = if criteria.order() == SortOrder::SORT_ACTIVITY {
            right
                .activity_time()
                .cmp(&left.activity_time())
        } else {
            Ordering::Equal
        };
        primary.then_with(|| {
            left.name()
                .cmp(right.name())
        })
    });
    client_keys
}

/// Selects a local or global option source using scope priority server, window, session, pane.
/// An empty flag set means session scope; missing targets or unsupported combinations yield no rows.
/// Copies rows before callers invoke defaults, lazy callbacks or recursive expansion.
fn snapshot_loop_options(
    parent: &FormatTree,
    globals: &ConfigGlobals,
    characters: &LoggedCharacterTable,
    flags: &[u8],
) -> Vec<FormatLoopOption> {
    let flags = if flags.is_empty() { b"s" } else { flags };
    let global = flags.contains(&b'g');
    let snapshot = |options: &OptionStore| snapshot_option_rows(characters, options);

    // Scope flags have priority v > w > s > p, regardless of their input order.
    if flags.contains(&b'v') {
        return snapshot(
            &globals
                .global_options()
                .borrow(),
        );
    }
    if flags.contains(&b'w') {
        return if global {
            snapshot(
                &globals
                    .global_window_options()
                    .borrow(),
            )
        } else {
            parent
                .with_window(|window| snapshot(window.options()))
                .unwrap_or_default()
        };
    }
    // With no recognized scope, g selects global session options; pg still has no source.
    if flags.contains(&b's') || (global && !flags.contains(&b'p')) {
        return if global {
            snapshot(
                &globals
                    .global_session_options()
                    .borrow(),
            )
        } else {
            parent
                .with_session(|session| snapshot(session.options()))
                .unwrap_or_default()
        };
    }
    if flags.contains(&b'p') && !global {
        return parent
            .with_pane(|pane| snapshot(pane.options()))
            .unwrap_or_default();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    mod loop_expander {
        mod value_loops {
            use crate::config::options::OptionDef;
            use crate::format::test_support::tree;
            use crate::kernel::error::bytes::build_bytes;
            use crate::kernel::geometry::Size;
            use crate::mux::session::fixtures::register_session;
            use crate::mux::window::test_support::pane;

            /// Given distinct option stores, when scope flags overlap, then priority and global selection stay fixed.
            #[test]
            fn option_flags_select_scopes_in_priority_order() {
                let core = crate::app::core::test_support::shared_core();
                let session_key = register_session(&core, 0, b"options", 0);
                let pane_key = pane(&core, Size::default());
                let mux = core.mux_borrow();
                let globals = mux.globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@scope", b"server", false);
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@scope", b"global-session", false);
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_string(b"@scope", b"global-window", false);
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session_key)
                        .unwrap();
                    session
                        .options_mut()
                        .set_string(b"@scope", b"session", false);
                    let pane = registry
                        .pane(pane_key)
                        .unwrap();
                    let window_key = pane
                        .window_key()
                        .unwrap();
                    let window = registry
                        .window_mut(window_key)
                        .unwrap();
                    window
                        .options_mut()
                        .set_string(b"@scope", b"window", false);
                    let pane = registry
                        .pane_mut(pane_key)
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"@scope", b"pane", false);
                });
                let mut tree = tree(&core);
                tree.defaults_by_key(None, Some(session_key), None, Some(pane_key));

                for (flags, expected) in [
                    (b"".as_slice(), b"session".as_slice()),
                    (b"s", b"session"),
                    (b"w", b"window"),
                    (b"p", b"pane"),
                    (b"v", b"server"),
                    (b"pswv", b"server"),
                    (b"gvwsp", b"server"),
                    (b"psw", b"window"),
                    (b"gpsw", b"global-window"),
                    (b"ps", b"session"),
                    (b"gps", b"global-session"),
                    (b"sg", b"global-session"),
                    (b"wg", b"global-window"),
                    (b"pg", b""),
                    (b"g", b"global-session"),
                    (b"xg", b"global-session"),
                    (b"x", b""),
                ] {
                    let format = build_bytes(|message| {
                        message.bytes(b"#{O/");
                        message.bytes(flags);
                        message.bytes(b":#{option_value}}");
                    });
                    assert_eq!(
                        tree.expand(&format)
                            .as_slice(),
                        expected,
                        "flags {flags:?}"
                    );
                }
                let mut targetless = crate::format::test_support::tree(&core);
                for format in [b"#{O:x}".as_slice(), b"#{O/s:x}", b"#{O/w:x}", b"#{O/p:x}"] {
                    assert_eq!(targetless.expand(format), b"", "unavailable scope {format:?}");
                }
            }

            /// Given scalar, empty and keyed array options, when looped, then every flattened row retains byte metadata.
            #[test]
            fn option_rows_keep_array_metadata_aliases_and_raw_bytes() {
                let core = crate::app::core::test_support::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                {
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    options.set_string(b"@raw-\xff", b"value-\xfe", false);
                    options.set_default(OptionDef::find(b"after-bind-key").unwrap(), None);
                    let array = options.set_default(OptionDef::find(b"update-environment").unwrap(), None);
                    array.array_clear();
                    array
                        .array_set(b"raw-\xff", b"last-\xfe", false)
                        .unwrap();
                    array
                        .array_set(b"2", b"first", false)
                        .unwrap();
                }
                let mut tree = tree(&core);
                let format = concat!(
                    "#{O/g:#{option_name}=#{option_value}|#{option_is_array}|",
                    "#{option_array_key}=#{option_array_index}|#{option_array_count}|",
                    "#{option_array_first}#{option_array_last}|#{option_is_hook}#{option_is_user}|",
                    "#{loop_index}#{loop_last_flag};}"
                );
                assert_eq!(
                    tree.expand(format.as_bytes()),
                    b"@raw-\xff=value-\xfe|0|=|0|00|01|00;after-bind-key=|1|=|0|11|10|10;\
                  update-environment=first|1|2=2|2|10|00|20;\
                  update-environment=last-\xfe|1|raw-\xff=raw-\xff|2|01|00|31;"
                );
            }

            /// Given hidden and cleared byte variables, when global environment is looped, then neither is filtered out.
            #[test]
            fn environment_keeps_hidden_removed_and_raw_values_and_rejects_invalid_scopes() {
                let core = crate::app::core::test_support::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                {
                    let mut environment = globals
                        .global_environment()
                        .borrow_mut();
                    environment.set(b"RAW-\xff", b"value-\xfe", true);
                    environment.set(b"REMOVED", b"before", true);
                    environment.clear(b"REMOVED");
                    environment.clear(b"UNSET");
                }
                let mut tree = tree(&core);
                assert_eq!(
                    tree.expand(
                        concat!(
                            "#{V/g:#{environ_name}=#{environ_value}|#{environ_hidden}#{environ_removed}|",
                            "#{loop_index}#{loop_last_flag};}"
                        )
                        .as_bytes()
                    ),
                    b"RAW-\xff=value-\xfe|10|00;REMOVED=|11|10;UNSET=|01|21;"
                );
                for format in [b"#{V:x}".as_slice(), b"#{V/s:x}", b"#{V/c:x}", b"#{V/gs:x}", b"#{V/xg:x}"] {
                    assert_eq!(tree.expand(format), b"", "invalid or unavailable scope {format:?}");
                }
            }
        }

        mod object_loops {
            use super::super::super::{BString, pane_loop_zindex};
            use crate::format::test_support::tree;
            use crate::kernel::geometry::Size;
            use crate::mux::session::fixtures::register_session;
            use crate::mux::window::test_support::pane;

            /// Given names unlike index order, when sorted, then neighbours and the active template use that order.
            #[test]
            fn window_neighbours_follow_sorted_order_without_wrapping() {
                let core = crate::app::core::test_support::shared_core();
                let session_key = register_session(&core, 0, b"windows", 0);
                for (index, name) in [(3, b"zeta".as_slice()), (7, b"alpha"), (9, b"middle")] {
                    let pane_key = pane(&core, Size::default());
                    let window_key = core
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            let pane = registry
                                .pane(pane_key)
                                .unwrap();
                            let window_key = pane
                                .window_key()
                                .unwrap();
                            let window = registry
                                .window_mut(window_key)
                                .unwrap();
                            let _ = window.rename(BString::from(name));
                            window_key
                        });
                    let window_link = crate::server::session_links::attach(
                        core.server_borrow(),
                        session_key,
                        window_key,
                        index,
                    )
                    .unwrap();
                    if index == 9 {
                        core.mux_borrow()
                            .with_registry_mut(|registry| {
                                registry
                                    .session_mut(session_key)
                                    .unwrap()
                                    .set_current_key(Some(window_link))
                            });
                    }
                }
                let mut tree = tree(&core);
                tree.defaults_by_key(None, Some(session_key), None, None);
                assert_eq!(
                    tree.expand(
                        concat!(
                            "#{W/n:#{window_index}:#{prev_window_index}:#{next_window_index}:",
                            "#{window_after_active}#{window_before_active};,A#{window_index};}"
                        )
                        .as_bytes()
                    ),
                    b"7::9:01;A9;3:9::10;"
                );
                assert_eq!(
                    tree.expand(
                        concat!(
                            "#{W/nr:#{window_index}:#{prev_window_index}:#{next_window_index}:",
                            "#{window_after_active}#{window_before_active};,A#{window_index};}"
                        )
                        .as_bytes()
                    ),
                    b"3::9:01;A9;7:9::10;"
                );
            }

            /// Given tied tiled panes and one floating pane, when Z-sorted, then tiled ties stay stable both ways.
            #[test]
            fn pane_z_order_preserves_tiled_ties_and_the_respawn_boundary() {
                let core = crate::app::core::test_support::shared_core();
                let first_pane = pane(&core, Size::default());
                let extra_panes = [1, 2, 3].map(|index| (index, pane(&core, Size::default())));
                let mux = core.mux_borrow();
                let window_key = mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane(first_pane)
                        .unwrap();
                    let window_key = pane
                        .window_key()
                        .unwrap();
                    for (index, pane_key) in extra_panes {
                        let pane = registry
                            .pane(pane_key)
                            .unwrap();
                        let original_window_key = pane
                            .window_key()
                            .unwrap();
                        let original_window = registry
                            .window_mut(original_window_key)
                            .unwrap();
                        original_window.remove_pane_order(pane_key);
                        original_window.set_active_key(None);
                        registry
                            .pane_mut(pane_key)
                            .unwrap()
                            .move_to_window(window_key);

                        let window = registry
                            .window_mut(window_key)
                            .unwrap();
                        let z_index = if index == 3 { 0 } else { index };
                        window.insert_pane_at(index, z_index, pane_key);
                        if index == 3 {
                            let cell = window
                                .layout_mut()
                                .create(None);
                            window
                                .layout_mut()
                                .set_floating(cell, true);
                            registry
                                .pane_mut(pane_key)
                                .unwrap()
                                .set_layout_cell(Some(cell));
                        }
                    }
                    window_key
                });
                let mut tree = tree(&core);
                tree.defaults_by_key(None, None, None, Some(first_pane));
                assert_eq!(tree.expand(b"#{P/z:#{pane_id}}"), b"%3%0%1%2");
                assert_eq!(tree.expand(b"#{P/zr:#{pane_id}}"), b"%0%1%2%3");
                assert_eq!(tree.expand(b"#{P/i:#{pane_id}}"), b"%0%1%2%3");

                // Respawn removes the retained pane from index order until the others have been destroyed.
                mux.with_registry_mut(|registry| {
                    assert_eq!(
                        registry
                            .window_mut(window_key)
                            .unwrap()
                            .take_first_pane(),
                        first_pane
                    );
                });
                assert_eq!(tree.expand(b"#{P/z:#{pane_id}}"), b"%3%1%2");
                mux.with_registry(|registry| {
                    let window = registry
                        .window_storage(window_key)
                        .unwrap();
                    let second_pane = window.panes()[0];
                    assert_eq!(pane_loop_zindex(registry, window, second_pane), 1);
                    assert_eq!(
                        crate::mux::window::WindowRegistry::new(registry).pane_zindex(second_pane),
                        Some(2)
                    );
                });
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window_key)
                        .unwrap()
                        .restore_first_pane(first_pane)
                });
            }
        }

        mod cycle_deadlines {
            use crate::app::driver::RoleDriver;
            use crate::format::{FormatFlags, FormatTag, FormatTree};
            use crate::ipc::AcceptedConnection;
            use crate::runtime::{DeadlineKind, DeadlineOwner};
            use crate::server::client_lifecycle::create as create_client;

            /// Given raw cycle frames, when status is expanded repeatedly, then one timer is armed without resetting it.
            #[test]
            fn multiple_frames_arm_one_timer_and_keep_raw_bytes() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let _entered = runtime.enter();
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
                let globals = mux.globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(definition, None);
                let mut driver = RoleDriver::start(owner).unwrap();
                let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
                let client = create_client(
                    core.server_borrow(),
                    AcceptedConnection::new(socket),
                    driver
                        .io_context()
                        .process_io(),
                );
                let owner = DeadlineOwner::Client(client);
                let mut tree = FormatTree::new_no_jobs(
                    core.format_borrow(),
                    Some(client),
                    None,
                    FormatTag::None,
                    FormatFlags::STATUS,
                );

                // When / Then
                assert_eq!(tree.expand(b"#{A:\xff}"), b"\xff");
                assert!(
                    !mux.deadlines()
                        .is_armed(owner, DeadlineKind::ClientFormatCycle),
                    "one frame scheduled a cycle"
                );
                let output = tree.expand(b"#{A:\xff,two}");
                assert!(output == b"\xff" || output == b"two", "unexpected frame {output:?}");
                assert!(
                    mux.deadlines()
                        .is_armed(owner, DeadlineKind::ClientFormatCycle),
                    "multiple frames did not arm a cycle"
                );
                let revision = core.deadline_revision_cutoff();
                tree.expand(b"#{A:\xff,two}");
                assert_eq!(core.deadline_revision_cutoff(), revision, "expanding again reset the timer");
            }
        }

        mod ordering {
            use super::super::super::{SortCriteria, SortOrder, sort_format_keys};

            /// Given keys in source order, when no explicit sort is requested, then reversal only reverses that order.
            #[test]
            fn source_order_and_reverse_do_not_compare_keys() {
                // Given
                for (order, reversed, expected) in [
                    (SortOrder::SORT_ORDER, 0, [3, 1, 2]),
                    (SortOrder::SORT_ORDER, 1, [2, 1, 3]),
                    (SortOrder::SORT_END, 1, [3, 1, 2]),
                ] {
                    let mut keys = [3, 1, 2];
                    let criteria = SortCriteria::new(order, reversed, &[]);
                    // When
                    sort_format_keys(&mut keys, &criteria, |_, _| panic!("source order must not compare"));
                    // Then
                    assert_eq!(keys, expected, "order={:?}, reversed={reversed}", order.name());
                }
            }

            /// Given equal sort ranks, when sorting in either direction, then ties retain their source order.
            #[test]
            fn equal_ranks_keep_source_order_in_both_directions() {
                // Given
                for reversed in [0, 1] {
                    let mut keys = [(2, b'a'), (1, b'b'), (2, b'c'), (1, b'd')];
                    let criteria = SortCriteria::new(SortOrder::SORT_INDEX, reversed, &[]);
                    // When
                    sort_format_keys(&mut keys, &criteria, |left, right| {
                        left.0
                            .cmp(&right.0)
                    });
                    // Then
                    let expected = if reversed == 0 {
                        [(1, b'b'), (1, b'd'), (2, b'a'), (2, b'c')]
                    } else {
                        [(2, b'a'), (2, b'c'), (1, b'b'), (1, b'd')]
                    };
                    assert_eq!(keys, expected, "reversed={reversed}");
                }
            }
        }
    }

    mod format_modifier {
        use super::super::{BString, FormatModifier};

        mod substitution {
            use super::{BString, FormatModifier};

            /// Given substitutions with flags, invalid regex and raw bytes, when applied, then fallback stays exact.
            #[test]
            fn substitution_flags_and_errors_preserve_byte_results() {
                // Given
                let cases = [
                    (
                        b"".as_slice(),
                        b"abc".as_slice(),
                        b"X".as_slice(),
                        b"ABCabc".as_slice(),
                        b"ABCX".as_slice(),
                    ),
                    (b"i", b"abc", b"X", b"ABCabc", b"XX"),
                    (b"", b"[", b"X", b"a\xff", b"a\xff"),
                    (b"", b"z", b"X", b"a\xff", b"a\xff"),
                    (b"", b"(a)", b"\\1\\1", b"a\xff", b"aa\xff"),
                ];

                // When / Then
                for (flags, pattern, replacement, input, expected) in cases {
                    let modifier = FormatModifier {
                        name: BString::from(b"s"),
                        args: vec![BString::from(pattern), BString::from(replacement), BString::from(flags)],
                    };
                    let actual = modifier.substitute(input, pattern, replacement);
                    assert_eq!(
                        actual.as_slice(),
                        expected,
                        "pattern {pattern:?}, flags {flags:?}, input {input:?}"
                    );
                }
            }
        }

        mod regex_matching {
            /// Given regex flags and byte patterns, when matching, then invalid syntax is false and raw bytes survive.
            #[test]
            fn regex_flags_and_invalid_patterns_keep_their_result_bytes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = crate::format::test_support::tree(&core);
                for (input, expected) in [
                    (b"#{m/r:^a.*z$,abz}".as_slice(), b"1".as_slice()),
                    (b"#{m/ri:^abc$,ABC}", b"1"),
                    (b"#{m/r:^abc$,ABC}", b"0"),
                    (b"#{m/r:[,abc}", b"0"),
                    (b"#{m/r:^\xff$,\xff}", b"1"),
                ] {
                    // When
                    let actual = tree.expand(input);
                    // Then
                    assert_eq!(actual.as_slice(), expected, "input {input:?}");
                }
            }
        }

        mod matching_modes {
            /// Given glob and fuzzy modifiers, when expanded, then flags select result bytes and positions.
            #[test]
            fn glob_and_fuzzy_flags_keep_their_result_bytes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = crate::format::test_support::tree(&core);
                for (input, expected) in [
                    (b"#{m:a*,abc}".as_slice(), b"1".as_slice()),
                    (b"#{m:a*,ABC}", b"0"),
                    (b"#{m/i:a*,ABC}", b"1"),
                    (b"#{m:\xff*,\xffa}", b"1"),
                    (b"#{m/z:ac,abc}", b"1"),
                    (b"#{m/z:az,abc}", b"0"),
                    (b"#{m/p:abc,abc}", b"0,1,2"),
                    (b"#{m/p:az,abc}", b""),
                ] {
                    // When
                    let actual = tree.expand(input);
                    // Then
                    assert_eq!(actual.as_slice(), expected, "input {input:?}");
                }
            }
        }
    }

    mod format_lookup {
        use crate::format::test_support::tree;

        mod pane_search {
            use super::tree;
            use crate::emulator::test_support::input::PaneFixture;

            /// Given a pane with multiple lines, when C modifiers search, then the first matching line is one-based.
            #[test]
            fn glob_and_regex_search_preserve_line_numbers_and_case_flags() {
                // Given
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                fixture.parse(b"First\r\nAlpha\r\nabc   ");
                let core = fixture.core();
                let mut tree = tree(core);
                core.mux_borrow()
                    .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));
                for (format, expected) in [
                    (b"#{C:Alpha}".as_slice(), b"2".as_slice()),
                    (b"#{C:alpha}", b"0"),
                    (b"#{C/i:alpha}", b"2"),
                    (b"#{C/r:^Alpha$}", b"2"),
                    (b"#{C/r:^alpha$}", b"0"),
                    (b"#{C/ri:^alpha$}", b"2"),
                    (b"#{C/r:^abc$}", b"3"),
                    (b"#{C/r:x*}", b"1"),
                    (b"#{C/r:[}", b"0"),
                    (b"#{C:missing}", b"0"),
                ] {
                    // When
                    let expanded = tree.expand(format);
                    // Then
                    assert_eq!(expanded.as_slice(), expected, "format {format:?}");
                }
            }
        }

        mod path_bytes {
            use super::tree;

            /// Given POSIX paths, when basename and dirname modifiers run, then slash and raw-byte rules survive.
            #[test]
            fn path_components_preserve_posix_slashes_and_non_utf8() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (path, basename, dirname) in [
                    (b"".as_slice(), b".".as_slice(), b".".as_slice()),
                    (b"a", b"a", b"."),
                    (b"/", b"/", b"/"),
                    (b"//", b"/", b"//"),
                    (b"///", b"/", b"/"),
                    (b"//a", b"a", b"//"),
                    (b"a/b///", b"b", b"a"),
                    (b"/a//b", b"b", b"/a"),
                    (b"a/\xff", b"\xff", b"a"),
                    (b"a/b\0ignored", b"b", b"a"),
                ] {
                    tree.add(b"path", |message| message.bytes(path));
                    // When / Then
                    assert_eq!(
                        tree.expand(b"#{b:path}")
                            .as_slice(),
                        basename,
                        "path {path:?}"
                    );
                    assert_eq!(
                        tree.expand(b"#{d:path}")
                            .as_slice(),
                        dirname,
                        "path {path:?}"
                    );
                }
            }
        }

        mod timestamp_values {
            use super::tree;

            #[test]
            fn extended_times_keep_custom_years_and_literals_but_not_ctime() {
                let Some(zone) = crate::format::test_support::timezone_test(
                    "format::expander::tests::format_lookup::timestamp_values::extended_times_keep_custom_years_and_literals_but_not_ctime",
                    &["UTC", "America/New_York", "Asia/Shanghai"],
                ) else {
                    return;
                };
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                tree.add(b"stamp", |message| message.bytes(b"3093527980800"));
                assert_eq!(tree.expand(b"head[#{t:stamp}][#{t/f/zz:stamp}]tail"), b"head[][zz]tail");
                let expected = if zone == "America/New_York" {
                    b"99999 999 99999 99 52".as_slice()
                } else {
                    b"100000 1000 99999 99 52".as_slice()
                };
                assert_eq!(
                    tree.expand(b"#{t/f/%Y %C %G %g %V:stamp}")
                        .as_slice(),
                    expected,
                    "{zone}"
                );
            }

            #[test]
            fn unconvertible_times_reject_even_literal_custom_formats() {
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                tree.add(b"stamp", |message| write!(message, "{}", i64::MAX));
                for format in
                    [b"head[#{t:stamp}]tail".as_slice(), b"head[#{t/p:stamp}]tail", b"head[#{t/f/zz:stamp}]tail"]
                {
                    assert_eq!(tree.expand(format), b"head[]tail", "{format:?}");
                }
                tree.add(b"stamp", |message| message.bytes(b"1700000000"));
                assert_eq!(tree.expand(b"[#{t/f/zz:stamp}]"), b"[zz]");
                assert_eq!(tree.expand(b"[#{t/p:stamp}]"), b"[Nov23]");
            }

            /// Given timestamp bytes, when a local date modifier runs, then invalid and zero values stay absent.
            #[test]
            fn calendar_lookup_preserves_custom_format_and_missing_time() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (timestamp, expected) in
                    [(b"86400".as_slice(), b"1970".as_slice()), (b"0", b""), (b"bad", b"")]
                {
                    tree.add(b"stamp", |message| message.bytes(timestamp));
                    // When / Then
                    assert_eq!(
                        tree.expand(b"#{t/f/%Y:stamp}")
                            .as_slice(),
                        expected,
                        "timestamp {timestamp:?}"
                    );
                }
            }
        }
    }

    mod arithmetic_expander {
        use crate::format::test_support::tree;

        mod expressions {
            use super::tree;

            /// Given fractional operands, when integer arithmetic is selected, then both operands truncate first.
            #[test]
            fn integer_operands_truncate_before_calculation() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                // When
                let result = tree.expand(b"#{e/+:2.9,3.9}");
                // Then
                assert_eq!(result, b"5", "{result:?}");
            }

            /// Given float division by zero, when expanded, then the signed infinity spelling is preserved.
            #[test]
            fn division_by_zero_keeps_float_infinity() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (input, expected) in [
                    (b"#{e|/|f:1,0}".as_slice(), b"inf".as_slice()),
                    (b"#{e|/|f:-1,0}".as_slice(), b"-inf".as_slice()),
                ] {
                    // When
                    let result = tree.expand(input);
                    // Then
                    assert_eq!(result.as_slice(), expected, "input {input:?}: {result:?}");
                }
            }

            /// Given a halfway float and explicit precision, when formatted, then ties round to even.
            #[test]
            fn float_precision_keeps_rounding_and_trailing_zeroes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (input, expected) in [
                    (b"#{e|+|f|1:1.25,0}".as_slice(), b"1.2".as_slice()),
                    (b"#{e|+|f:1,2}".as_slice(), b"3.00".as_slice()),
                ] {
                    // When
                    let result = tree.expand(input);
                    // Then
                    assert_eq!(result.as_slice(), expected, "input {input:?}: {result:?}");
                }
            }

            /// Given an invalid operand or operator, when expanded, then the expression contributes no bytes.
            #[test]
            fn invalid_expressions_keep_the_surrounding_output() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for input in [b"head#{e/+:no,2}tail".as_slice(), b"head#{e/x:1,2}tail".as_slice()] {
                    // When
                    let result = tree.expand(input);
                    // Then
                    assert_eq!(result, b"headtail", "input {input:?}: {result:?}");
                }
            }

            /// Given C numeric spellings, when operands are read, then hex and empty values stay accepted.
            #[test]
            fn c_numeric_spellings_keep_their_byte_contract() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (input, expected) in [
                    (b"#{e/+:0x1p2,2}".as_slice(), b"6".as_slice()),
                    (b"#{e/+:,2}", b"2"),
                    (b"#{e/+: 2,3}", b"5"),
                    (b"head#{e/+:2 ,3}tail", b"headtail"),
                    (b"head#{e/+:2\xff,3}tail", b"headtail"),
                ] {
                    // When
                    let actual = tree.expand(input);
                    // Then
                    assert_eq!(actual.as_slice(), expected, "input {input:?}: {actual:?}");
                }
            }

            /// Given libc float spellings, when expanded, then special values and parse boundaries stay unchanged.
            #[test]
            fn libc_float_classes_keep_their_output_bytes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (input, expected) in [
                    (b"#{e|+|f:0x1.8p+2,0}".as_slice(), b"6.00".as_slice()),
                    (b"#{e|+|f:\t\n\x0b\x0c\r +2.5,0}", b"2.50"),
                    (b"#{e|+|f:-2.5,0}", b"-2.50"),
                    (b"#{e|+|f:INF,0}", b"inf"),
                    (b"#{e|+|f:-infinity,0}", b"-inf"),
                    (b"#{e|+|f:nan(payload),0}", b"nan"),
                    (b"#{e|+|f:1e9999,0}", b"inf"),
                    (b"#{e|+|f:1e-9999,0}", b"0.00"),
                    (b"#{e|+|f:,0}", b"0.00"),
                    (b"head#{e|+|f: ,0}tail", b"headtail"),
                    (b"head#{e|+|f:2.5suffix,0}tail", b"headtail"),
                    (b"head#{e|+|f:1e+,0}tail", b"headtail"),
                    (b"head#{e|+|f:+,0}tail", b"headtail"),
                    (b"head#{e|+|f:0,2\xff}tail", b"headtail"),
                ] {
                    // When
                    let actual = tree.expand(input);
                    // Then
                    assert_eq!(actual.as_slice(), expected, "input {input:?}: {actual:?}");
                }
            }
        }
    }

    mod replacement_expander {
        use crate::format::test_support::tree;

        mod modifier_sets {
            use super::tree;

            #[test]
            fn repeats_bound_result_bytes_and_preserve_surrounding_output() {
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                for (format, expected) in [
                    ("#{n:#{R:abcdefgh,8192}}", "65536"),
                    ("head#{R:abcdefgh,8193}tail", "headtail"),
                    ("#{n:#{R:#{R:x,256},256}}", "65536"),
                    ("head#{R:#{R:x,256},257}tail", "headtail"),
                    ("head#{R:#{R:abcdefgh,8192}x,1}tail", "headtail"),
                    ("#{n:#{R:中文中,7281}}", "65529"),
                    ("head#{R:中文中,7282}tail", "headtail"),
                    ("#{n:#{R:x,10000}}", "10000"),
                    ("head#{R:x,10001}tail", "headtail"),
                    ("head#{R:,10000}tail", "headtail"),
                    ("head#{R:x}tail", "head"),
                    ("#{m/p:a,#{R:#{R:#{R:a,353},38},90}}", ""),
                ] {
                    assert_eq!(tree.expand(format.as_bytes()), expected.as_bytes(), "{format}");
                }
            }

            /// Given raw entries and combined modifiers, when expanded, then modifier selection and order stay intact.
            #[test]
            fn combined_modifiers_keep_byte_results_and_precedence() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                tree.add(b"path", |message| message.bytes(b"dir/a b"));
                tree.add(b"nested", |message| message.bytes(b"#{path}"));
                tree.add(b"calendar", |message| message.bytes(b"%% #{path}"));
                tree.add(b"style", |message| message.bytes(b"#[]"));
                tree.add(b"wide", |message| message.bytes("界".as_bytes()));
                tree.add(b"raw", |message| message.bytes(b"x\xff"));
                for (format, expected) in [
                    (b"#{b;d:path}".as_slice(), b".".as_slice()),
                    (b"#{b;q:path}", b"a\\ b"),
                    (b"#{b;q/s:path}", b"'a b'"),
                    (b"#{q/e:style}", b"##[]"),
                    (b"#{E:nested}", b"dir/a b"),
                    (b"#{T:calendar}", b"% dir/a b"),
                    (b"#{n:wide}", b"3"),
                    (b"#{w:wide}", b"2"),
                    (b"#{n;w:wide}", b"1"),
                    (b"#{l:path}", b"path"),
                    (b"#{l;a:65}", b"65"),
                    (b"#{a;l:65}", b"65"),
                    (b"#{a:65}", b"A"),
                    (b"#{a;c:65}", b"A"),
                    (b"#{c:#010203}", b"010203"),
                    (b"#{c;R:#010203}", b"010203"),
                    (b"#{c/f:none}", b"\x1b[0m"),
                    (b"#{c/b:none}", b"\x1b[0m"),
                    (b"#{c/fb:red}", b"\x1b[41m"),
                    (b"#{c/f;c/b:red}", b"\x1b[41m"),
                    (b"#{R:x,3}", b"xxx"),
                    (b"#{R:#{raw},2}", b"x\xffx\xff"),
                    (b"#{R;!:x,3}", b"xxx"),
                    (b"#{l;R:x,3}", b"x,3"),
                    (b"head#{R:x}tail", b"head"),
                    (b"head#{R:x,0}tail", b"headtail"),
                    (b"head#{R:x,10001}tail", b"headtail"),
                    (b"#{!:0}", b"1"),
                    (b"#{!!:0}", b"0"),
                    (b"#{!;!!:0}", b"1"),
                    (b"#{=3:path}", b"dir"),
                    (b"#{=5;=3:path}", b"dir"),
                    (b"#{=3;=bad:path}", b"dir/a b"),
                    (b"#{=-3:path}", b"a b"),
                    (b"#{p5;b:path}", b"a b  "),
                ] {
                    // When
                    let result = tree.expand(format);
                    // Then
                    assert_eq!(result.as_slice(), expected, "format {format:?}");
                }
            }

            /// Given a global environment with raw bytes, when the high-bit environment modifier loops, then bytes survive.
            #[test]
            fn environment_loop_keeps_high_bit_modifier_and_raw_values() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_environment()
                    .borrow_mut()
                    .set(b"RAW", b"value-\xff", false);
                let mut tree = tree(&core);
                // When
                let result = tree.expand(b"#{V/g:#{environ_name}=#{environ_value};}");
                // Then
                assert_eq!(result, b"RAW=value-\xff;", "{result:?}");
            }
        }

        mod client_terminal {
            use super::tree;
            use crate::client::test_support::register_test_client_with_flags;
            use crate::kernel::client_flags::ClientFlags;
            use crate::tty::term::TermCaps;

            /// C format.c:1699,6313 queries target features rather than the retained job client, even before STARTED.
            #[test]
            fn feature_queries_keep_target_and_job_clients_separate() {
                use crate::format::{FormatFlags, FormatTag, FormatTree};
                use crate::tty::features::{TerminalFeatures, tty_parse_features};

                let core = crate::app::core::test_support::test_core();
                let job = register_test_client_with_flags(&core, b"job", ClientFlags::UTF8);
                let target = register_test_client_with_flags(&core, b"target", ClientFlags::empty());
                let mut features = TerminalFeatures::empty();
                tty_parse_features(b"RGB", b",", &mut features, None);
                let clients = core.client_borrow();
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(job)
                        .unwrap();
                    client
                        .terminal_mut()
                        .add_terminal_features(b"RGB", b",");
                    let mut term = Box::new(TermCaps::new(b"job", None));
                    term.apply_features(features);
                    client
                        .tty_mut()
                        .install_term(term);
                    let target = clients
                        .client_mut(target)
                        .unwrap();
                    target
                        .terminal_mut()
                        .add_terminal_features(b"extkeys", b",");
                });
                let mut tree = FormatTree::new_no_jobs(
                    core.format_borrow(),
                    Some(job),
                    None,
                    FormatTag::None,
                    FormatFlags::NO_JOBS,
                );
                tree.defaults_by_key(Some(target), None, None, None);
                let format = b"#{client_termfeatures}|#{I/f:RGB}|#{I/f:utf8}";
                assert_eq!(tree.expand(format), b"extkeys||");
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(target)
                        .unwrap()
                        .tty_mut()
                        .install_term(Box::new(TermCaps::new(b"target", None)));
                });
                assert_eq!(tree.expand(format), b"extkeys|0|0");
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(target)
                        .unwrap()
                        .apply_flags(ClientFlags::UNATTACHED, ClientFlags::empty())
                });
                assert_eq!(tree.expand(format), b"extkeys||");
                tree.defaults_by_key(Some(job), None, None, None);
                assert_eq!(tree.expand(format), b"RGB|1|1");
                tree.defaults_by_key(Some(target), None, None, None);
                assert_eq!(tree.expand(format), b"extkeys||");
            }

            #[test]
            fn feature_queries_read_live_terms_flags_and_raw_feature_lists() {
                use crate::tty::features::{TerminalFeatures, tty_parse_features};

                let core = crate::app::core::test_support::test_core();
                let client = register_test_client_with_flags(&core, b"terminal", ClientFlags::empty());
                let clients = core.client_borrow();
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client
                        .terminal_mut()
                        .add_terminal_features(b"RGB,!RGB", b",");
                });
                let mut tree = tree(&core);
                tree.defaults_by_key(Some(client), None, None, None);
                let format = b"#{client_termfeatures}|#{I/f:RGB}|#{I/f:utf8}";
                assert_eq!(tree.expand(format), b"RGB||");

                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .install_term(Box::new(TermCaps::new(b"test", None)));
                });
                assert_eq!(tree.expand(format), b"RGB|0|0");

                let mut features = TerminalFeatures::empty();
                tty_parse_features(b"RGB", b",", &mut features, None);
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client
                        .terminal_mut()
                        .add_terminal_features(b"extkeys", b",");
                    client.mark_utf8();
                    client
                        .tty_mut()
                        .term_mut()
                        .apply_features(features);
                });
                assert_eq!(tree.expand(format), b"extkeys,RGB|1|1");

                clients.with_clients_mut(|clients| {
                    let _ = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .take_term();
                });
                assert_eq!(tree.expand(format), b"extkeys,RGB||");
            }

            /// Given absent, attached and unattached terminal descriptions, when querying a capability,
            /// then only an attached description supplies a value.
            #[test]
            fn capability_queries_require_an_attached_terminal_description() {
                // Given
                for (has_term, flags, expected) in [
                    (false, ClientFlags::empty(), b"|".as_slice()),
                    (true, ClientFlags::empty(), b"1|0"),
                    (true, ClientFlags::UNATTACHED, b"|"),
                ] {
                    let core = crate::app::core::test_support::test_core();
                    let client = register_test_client_with_flags(&core, b"terminal", flags);
                    if has_term {
                        let mut term = Box::new(TermCaps::new(b"test", None));
                        term.apply(b"cup=cursor", false);
                        core.client_borrow()
                            .with_clients_mut(|clients| {
                                clients
                                    .client_mut(client)
                                    .unwrap()
                                    .tty_mut()
                                    .install_term(term)
                            });
                    }
                    let mut tree = tree(&core);
                    tree.defaults_by_key(Some(client), None, None, None);

                    // When / Then
                    assert_eq!(tree.expand(b"#{I/c:cup}|#{I/c:missing}"), expected, "{has_term} {flags:?}");
                    let feature: &[u8] = if has_term && !flags.intersects(ClientFlags::UNATTACHED) {
                        b"0"
                    } else {
                        b""
                    };
                    for format in [b"#{I/cf:cup}".as_slice(), b"#{I/fc:cup}", b"#{I/c;I/f:cup}"] {
                        assert_eq!(tree.expand(format), feature, "{has_term} {flags:?} {format:?}");
                    }
                    for format in [b"#{I/cfe:cup}".as_slice(), b"#{I/ecf:cup}", b"#{I/e;I/c:cup}"] {
                        assert_eq!(tree.expand(format), b"", "{has_term} {flags:?} {format:?}");
                    }
                }
            }
        }

        mod substitution {
            use super::tree;

            /// Given non-UTF-8 input and replacement bytes, when substituting, then every unmatched byte survives.
            #[test]
            fn substitution_preserves_non_utf8_bytes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                tree.add(b"raw", |message| message.bytes(b"a\xfea"));
                // When
                let result = tree.expand(b"#{s/a/\xff/:raw}");
                // Then
                assert_eq!(result, b"\xff\xfe\xff", "{result:?}");
            }

            /// Given two substitutions, when applied, then the second sees the first one's raw byte result.
            #[test]
            fn substitutions_run_in_modifier_order() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                tree.add(b"raw", |message| message.bytes(b"a\xff"));
                // When
                let result = tree.expand(b"#{s/a/b/;s/b/c/:raw}");
                // Then
                assert_eq!(result, b"c\xff", "{result:?}");
            }

            /// Given a malformed replacement and an existing prefix, when expanded, then the prefix is retained.
            #[test]
            fn missing_loop_target_retains_only_the_prefix() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let mut tree = tree(&core);
                // When
                for format in [b"\xff#{W:missing}tail".as_slice(), b"\xff#{P;W:missing}tail"] {
                    let result = tree.expand(format);
                    // Then
                    assert_eq!(result, b"\xff", "{result:?}");
                }
                // Session loops win even when an earlier window modifier would fail for the missing target.
                assert_eq!(tree.expand(b"\xff#{W;S:missing}tail"), b"\xfftail");
            }
        }
    }

    use super::{ExpandFlags, Expander, FORMAT_LOOP_LIMIT, FORMAT_TIME_LIMIT, FormatTree};
    use crate::app::core::test_support::test_core;
    use crate::app::role::server::tests::message::global_options_guard;
    use crate::format::test_support::tree;

    /// C format_log1 prints verbose diagnostics before format_expand1 looks up the live pane mode.
    #[test]
    fn verbose_diagnostics_precede_the_same_expansions_mode_lookup() {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::test_support::{register_test_client_with_session, session};
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::format::{FormatFlags, FormatTag};
        use crate::queue::cmdq_get_command;

        run_role(|| async {
            let owner = test_core();
            let core = owner.shared_state();
            crate::config::test_support::install_non_command_defaults(&core);
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 80, 24);
            let session = session(&core, b"format-output");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            let client = register_test_client_with_session(&core, b"format-output", session);
            let list =
                crate::command::parser::parse(core.command_borrow(), b"set-buffer payload", None).unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
            let mut driver = RoleDriver::start(owner).unwrap();

            for (flags, expected) in
                [(FormatFlags::empty(), b"0:".as_slice()), (FormatFlags::VERBOSE, b"1:view-mode")]
            {
                let mut tree =
                    FormatTree::new_no_jobs(core.format_borrow(), Some(client), item, FormatTag::None, flags);
                tree.set_diagnostics(std::rc::Rc::new(|item, depth, bytes| {
                    CommandQueues::new(core.command_borrow())
                        .item(item)
                        .print_fmt(|message| {
                            message.bytes(b"#");
                            message.bytes_precision(b"          ", depth as i32);
                            message.bytes(bytes);
                        });
                }));
                tree.defaults(Some(client), Some(session), Some(link), Some(pane));
                assert_eq!(tree.expand(b"#{pane_in_mode}:#{pane_mode}"), expected);
            }

            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C cmdq_merge_formats applies the command name before state formats, both overriding caller entries.
    #[test]
    fn queue_state_formats_override_the_command_name_and_existing_entries() {
        use crate::command::test_support::drain_global_queue;
        use crate::format::{FormatFlags, FormatTag};
        use crate::queue::QueueState;
        use crate::queue::cmdq_get_command;
        use std::rc::Rc;

        let core = test_core();
        crate::config::test_support::install_non_command_defaults(&core);
        let state = Rc::new(QueueState::default());
        state.add_format(b"shared", |value| value.bytes(b"state-\xff"));
        let list = crate::command::parser::parse(core.command_borrow(), b"set-buffer payload", None).unwrap();
        let item = core
            .client_borrow()
            .admission()
            .append(None, cmdq_get_command(list, Some(Rc::clone(&state))));
        let mut tree = tree(&core);
        tree.add(b"command", |value| value.bytes(b"caller"));
        tree.add(b"shared", |value| value.bytes(b"caller"));
        tree.add(b"caller_only", |value| value.bytes(b"retained"));

        let merge = |tree: &mut FormatTree| {
            let entries = core
                .client_borrow()
                .queue()
                .with_item(item, crate::queue::QueueItem::format_entries);
            for (key, value) in entries {
                tree.add_owned(&key, value);
            }
        };
        merge(&mut tree);
        assert_eq!(tree.expand(b"#{command}:#{shared}:#{caller_only}"), b"set-buffer:state-\xff:retained");

        state.add_format(b"command", |value| value.bytes(b"state-command"));
        merge(&mut tree);
        assert_eq!(tree.expand(b"#{command}:#{shared}:#{caller_only}"), b"state-command:state-\xff:retained");
        let mut admitted =
            FormatTree::new_no_jobs(core.format_borrow(), None, item, FormatTag::None, FormatFlags::empty());
        assert_eq!(admitted.expand(b"#{command}:#{shared}"), b"state-command:state-\xff");
        drop(admitted);
        drop(tree);
        drain_global_queue(core);
    }

    mod single_expansion {
        use super::FormatTree;

        /// Given a targetless root, when single expansion reads its environment, then raw bytes and NUL limits survive.
        #[test]
        fn targetless_single_expansion_keeps_root_bytes_and_missing_targets() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"RAW", b"value-\xff", false);

            // When
            let expanded = FormatTree::expand_single(
                core.format_borrow(),
                None,
                b"#{RAW}:#{pane_id}:tail\0ignored",
                None,
                None,
                None,
                None,
            );

            // Then
            assert_eq!(expanded, b"value-\xff::tail", "single expansion must preserve byte boundaries");
        }
    }

    mod calendar_expansion {
        use super::tree;

        /// Given escaped percent and raw variable bytes, when time-expanded, then strftime precedes variables.
        #[test]
        fn calendar_expansion_preserves_raw_bytes_and_the_buffer_limit() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            tree.add(b"raw", |message| message.bytes(b"\xfe"));
            // When / Then
            assert_eq!(tree.expand_time(b"%%-\xff-#{raw}"), b"%-\xff-\xfe");
            let mut too_long = vec![b'x'; 8192];
            too_long.extend_from_slice(b"%%");
            assert!(
                tree.expand_time(&too_long)
                    .is_empty(),
                "strftime must retain its fixed output bound"
            );
        }
    }

    /// Given hash tokens, when scanning, then styles, aliases and failures keep exact byte prefixes.
    #[test]
    fn token_scan_preserves_styles_aliases_and_partial_prefixes() {
        let core = test_core();
        let _guard = global_options_guard();
        let mut tree = tree(&core);
        tree.add(b"raw", |message| message.bytes(b"\xfe"));
        let mut expander = Expander::new(&mut tree, ExpandFlags::empty());
        // A targetless #W expands to empty outside styles, but remains literal within a closed style.
        let cases: &[(&[u8], &[u8])] = &[
            (b"#[#W #{raw}]#W", b"#[#W \xfe]"),
            (b"##[#W]#W", b"##[#W]"),
            (b"####[#W]#W", b"####[#W]"),
            (b"#[#W", b"#["),
            (b"#z/#}/#,/##/tail#", b"#z/}/,/#/tail"),
            (b"\xff#{W:missing}tail", b"\xff"),
            (b"\xff#{unfinished", b"\xff"),
            (b"\xff#(unfinished", b"\xff"),
            (b"before#(printf (nested))after", b"beforeafter"),
            (b"#W\0#{raw}", b""),
        ];
        for &(input, expected) in cases {
            assert_eq!(expander.expand_bytes(input), expected, "input={input:?}");
            assert_eq!(
                expander
                    .state
                    .depth,
                0,
                "input={input:?}"
            );
        }
        assert_eq!(
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            0
        );
    }

    #[test]
    fn hash_runs_keep_pairs_and_expand_only_the_unpaired_hash() {
        let core = test_core();
        let mut tree = tree(&core);
        tree.add(b"raw", |message| message.bytes(b"value"));
        for (input, expected) in [
            (b"####".as_slice(), b"##".as_slice()),
            (b"#####", b"##"),
            (b"####W", b"##W"),
            (b"#####W", b"##"),
            (b"####{raw}", b"##{raw}"),
            (b"#####{raw}", b"##value"),
            (b"#####[#W]#W", b"#####[#W]"),
            (b"#####z", b"###z"),
            (b"#####}", b"##}"),
            (b"#####,", b"##,"),
        ] {
            assert_eq!(tree.expand(input), expected, "{input:?}");
        }
        let mut input = vec![b'#'; 65536];
        input.extend_from_slice(b"z");
        let mut expected = vec![b'#'; 32768];
        expected.push(b'z');
        assert_eq!(tree.expand(&input), expected);
    }

    /// Given an entering depth near the limit, when any expansion exits, then that depth is restored.
    #[test]
    fn expansion_stages_restore_depth_on_success_and_failure() {
        let core = test_core();
        let _guard = global_options_guard();
        let mut tree = tree(&core);
        tree.add(b"nested", |message| message.bytes(b"#{E:nested}"));
        let mut expander = Expander::new(&mut tree, ExpandFlags::TIME);
        expander
            .state
            .depth = FORMAT_LOOP_LIMIT - 1;
        for (input, expected) in [
            (b"%%-\xff".as_slice(), b"%-\xff".as_slice()),
            (b"before#{E:nested}after", b"beforeafter"),
            (b"before#{W:missing}after", b"before"),
            (b"before#{unfinished", b"before"),
        ] {
            assert_eq!(expander.expand_bytes(input), expected);
            assert_eq!(
                expander
                    .state
                    .depth,
                FORMAT_LOOP_LIMIT - 1
            );
        }
        let mut too_long = vec![b'x'; 8192];
        too_long.extend_from_slice(b"%%");
        assert!(
            expander
                .expand_bytes(&too_long)
                .is_empty()
        );
        assert_eq!(
            expander
                .state
                .depth,
            FORMAT_LOOP_LIMIT - 1
        );
        expander
            .state
            .depth = FORMAT_LOOP_LIMIT;
        assert!(
            expander
                .expand_bytes(b"%%")
                .is_empty()
        );
        assert_eq!(
            expander
                .state
                .depth,
            FORMAT_LOOP_LIMIT
        );
    }

    #[test]
    fn expansion_methods_keep_raw_bytes_and_c_string_boundaries() {
        let core = crate::app::core::test_support::test_core();
        let _guard = global_options_guard();
        let mut format_tree = tree(&core);
        format_tree.add(b"raw", |message| message.bytes(b"caf\xe9 \xff"));
        assert_eq!(
            format_tree
                .expand(b"")
                .as_slice(),
            b""
        );
        assert_eq!(
            format_tree
                .expand(b"#{raw}")
                .as_slice(),
            b"caf\xe9 \xff"
        );
        assert_eq!(
            format_tree
                .expand(b"#{q:raw}")
                .as_slice(),
            b"caf\xe9\\ \xff"
        );
        assert_eq!(
            format_tree
                .expand(b"#{?raw,yes,no}")
                .as_slice(),
            b"yes"
        );
        assert_eq!(
            format_tree
                .expand(b"head\0#{raw}tail")
                .as_slice(),
            b"head"
        );
        assert_eq!(
            format_tree
                .expand(b"#{missing}")
                .as_slice(),
            b""
        );
        // A key named like a modifier that takes arguments ends the text right after it.
        format_tree.add(b"V", |message| message.bytes(b"#0"));
        assert_eq!(
            format_tree
                .expand(b"#{V} #{w:V}")
                .as_slice(),
            b"#0 2"
        );
        assert_eq!(
            format_tree
                .expand_time(b"")
                .as_slice(),
            b""
        );
        assert_eq!(
            format_tree
                .expand_time(b"\xff")
                .as_slice(),
            b"\xff"
        );
        assert_eq!(
            format_tree
                .expand_time(b"head\0tail")
                .as_slice(),
            b"head"
        );
        assert_eq!(
            format_tree
                .expand_time(b"#{missing}")
                .as_slice(),
            b""
        );
    }

    #[test]
    fn borrowed_expander_keeps_limits_partial_output_and_short_circuiting() {
        let core = crate::app::core::test_support::test_core();
        let _guard = global_options_guard();
        let mut tree = tree(&core);
        tree.add(b"nested", |message| message.bytes(b"#{E:nested}"));
        assert_eq!(tree.expand(b"prefix#{E:nested}suffix"), b"prefixsuffix");
        assert_eq!(tree.expand(b"prefix#{W:missing}suffix"), b"prefix");
        assert_eq!(tree.expand(b"prefix#{unfinished"), b"prefix");
        assert_eq!(tree.expand(b"#{&&:0,#(printf should-not-run)}"), b"0");
        assert_eq!(tree.expand(b"#{||:1,#(printf should-not-run)}"), b"1");
        assert_eq!(
            tree.borrow()
                .with_format_jobs(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            0
        );
        let mut expander = Expander::new(&mut tree, ExpandFlags::empty());
        expander
            .state
            .depth = FORMAT_LOOP_LIMIT;
        assert!(
            expander
                .expand_bytes(b"nonempty")
                .is_empty()
        );
        expander
            .state
            .depth = 0;
        expander
            .state
            .start_time -= FORMAT_TIME_LIMIT;
        assert!(
            expander
                .expand_bytes(b"nonempty")
                .is_empty()
        );
        assert_eq!(
            expander
                .state
                .depth,
            0
        );
    }
}
