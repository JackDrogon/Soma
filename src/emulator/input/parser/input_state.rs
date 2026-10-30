//! Persistent terminal-parser states, byte actions and ordered transitions from tmux `input.c`.

use super::InputParser;
use super::InputTerminator;
use super::clipboard_requests::ClipboardRequests;
use super::colour_requests::{ColourRequests, reset_cursor_colour};
use super::input_modes::{DecMode, InputModes, ModeState};
use super::input_parser::{InputFlags, Suspend};
use super::reply_dispatch::ReplyDispatch;
use super::sequence::{CSI_TABLE, CsiCommand, ESC_TABLE, EscCommand, dispatch_lookup};
use crate::emulator::input::{CursorStyle, ProgressBarState};
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::input_effects::{InputEffect, InputEffects};
use crate::emulator::input_notifications::{InputCommandFacts, InputNotice, PaneCommandNotification};
use crate::emulator::pane_facts::PaneFacts;
use crate::emulator::screen::{ScreenMode, screen_set_cursor_style};
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::Colour;
use crate::kernel::getversion;
use crate::kernel::invalidation::Invalidation;
use crate::kernel::model_key::PaneKey;
use crate::kernel::option_choices::{AllowPassthrough, ExtendedKeys};
use crate::log_debug;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::process::PaneProcess;
use crate::text::utf8::Utf8Char;
use crate::text::{c_string_bytes, strtonum};
use bstr::BString;
use std::time::{SystemTime, UNIX_EPOCH};

/// The handler a transition runs on the current byte (tmux's `handler`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InputAction {
    C0Dispatch,
    Print,
    TopBitSet,
    Intermediate,
    Parameter,
    EscDispatch,
    CsiDispatch,
    /// Appends the byte to the string being collected (tmux `input_input`).
    CollectString,
    DcsDispatch,
    EndBel,
}

impl InputAction {
    /// Runs the current-byte handler before a transition changes state, using a started writer.
    /// May collect bytes, change parser flags, write cells or dispatch terminal effects and replies.
    /// tmux permits a nonzero return to stay in the current state, but no handler does so.
    pub(super) fn run(
        self,
        input: InputBorrow<'_>,
        parser: &mut InputParser,
        writer: &mut ScreenWriter<'_>,
        facts: Option<PaneFacts>,
        effects: &mut InputEffects,
    ) {
        match self {
            Self::C0Dispatch => C0Dispatch::new(parser, facts, effects).c0_dispatch(writer),
            Self::Print => {
                parser.print_current_byte(writer);
                parser
                    .flags_mut()
                    .insert(InputFlags::LAST);
            }
            Self::TopBitSet => {
                parser
                    .flags_mut()
                    .remove(InputFlags::LAST);
                if parser.top_bit_set_current_byte(writer) {
                    parser
                        .flags_mut()
                        .insert(InputFlags::LAST);
                }
            }
            Self::Intermediate => parser.intermediate(),
            Self::Parameter => parser.parameter(),
            Self::EscDispatch => EscDispatch::new(input, parser).esc_dispatch(writer),
            Self::CsiDispatch => unreachable!("CSI dispatch is the parser's suspension boundary"),
            Self::CollectString => parser.input(input),
            Self::DcsDispatch => DcsDispatch::new(input, parser).dcs_dispatch(writer),
            Self::EndBel => parser.end_bel(),
        }
    }
}

/// One immutable byte-range rule from tmux `struct input_transition`.
/// A byte in `first..=last` runs `action`, then moves to `next`; `None` skips that step.
#[derive(Clone, Copy)]
pub(super) struct InputTransition {
    first: u8,
    last: u8,
    action: Option<InputAction>,
    next: Option<InputState>,
}

impl InputTransition {
    /// Returns the action to run before entering the next state.
    pub(crate) fn action(&self) -> Option<InputAction> {
        self.action
    }

    /// Returns the state entered after this transition's action.
    pub(crate) fn next(&self) -> Option<InputState> {
        self.next
    }

    /// Whether the current byte falls in this rule's inclusive range; transition order resolves overlap.
    #[inline]
    pub(super) fn handles(&self, byte: u8) -> bool {
        (self.first..=self.last).contains(&byte)
    }
}

/// Where the parser is in an escape sequence (tmux's `input_state_*`).
///
/// It is kept between reads, so a sequence split across any number of them
/// continues where the previous read stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputState {
    Ground,
    EscEnter,
    EscIntermediate,
    CsiEnter,
    CsiParameter,
    CsiIntermediate,
    CsiIgnore,
    DcsEnter,
    DcsParameter,
    DcsIntermediate,
    DcsHandler,
    DcsEscape,
    DcsIgnore,
    OscString,
    ApcString,
    RenameString,
    ConsumeSt,
}

impl InputState {
    /// tmux's name for the state, as the debug log shows it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::EscEnter => "esc_enter",
            Self::EscIntermediate => "esc_intermediate",
            Self::CsiEnter => "csi_enter",
            Self::CsiParameter => "csi_parameter",
            Self::CsiIntermediate => "csi_intermediate",
            Self::CsiIgnore => "csi_ignore",
            Self::DcsEnter => "dcs_enter",
            Self::DcsParameter => "dcs_parameter",
            Self::DcsIntermediate => "dcs_intermediate",
            Self::DcsHandler => "dcs_handler",
            Self::DcsEscape => "dcs_escape",
            Self::DcsIgnore => "dcs_ignore",
            Self::OscString => "osc_string",
            Self::ApcString => "apc_string",
            Self::RenameString => "rename_string",
            Self::ConsumeSt => "consume_st",
        }
    }

    /// Borrows the state's static byte ranges in tmux's search order; all 256 bytes are covered.
    pub(super) fn transitions(self) -> &'static [InputTransition] {
        use transition_tables as table;
        match self {
            Self::Ground => &table::GROUND,
            Self::EscEnter => &table::ESC_ENTER,
            Self::EscIntermediate => &table::ESC_INTERMEDIATE,
            Self::CsiEnter => &table::CSI_ENTER,
            Self::CsiParameter => &table::CSI_PARAMETER,
            Self::CsiIntermediate => &table::CSI_INTERMEDIATE,
            Self::CsiIgnore => &table::CSI_IGNORE,
            Self::DcsEnter => &table::DCS_ENTER,
            Self::DcsParameter => &table::DCS_PARAMETER,
            Self::DcsIntermediate => &table::DCS_INTERMEDIATE,
            Self::DcsHandler => &table::DCS_HANDLER,
            Self::DcsEscape => &table::DCS_ESCAPE,
            Self::DcsIgnore => &table::DCS_IGNORE,
            Self::OscString => &table::OSC_STRING,
            Self::ApcString | Self::RenameString => &table::STRING,
            Self::ConsumeSt => &table::CONSUME_ST,
        }
    }

    /// Runs tmux's state `enter` handler after the previous state exits.
    /// Ground releases pending input and string capacity; sequence entry clears collectors,
    /// and string entry also arms the unfinished-string deadline. The writer must be started.
    pub(super) fn enter(self, input: InputBorrow<'_>, parser: &mut InputParser) {
        match self {
            Self::Ground => parser.ground(input),
            Self::EscEnter | Self::CsiEnter => parser.clear(input),
            Self::DcsEnter => parser.enter_string(input, "input_enter_dcs"),
            Self::OscString => parser.enter_string(input, "input_enter_osc"),
            Self::ApcString => parser.enter_string(input, "input_enter_apc"),
            // tmux enters the strings it ignores (SOS, PM) through the rename handler.
            Self::RenameString | Self::ConsumeSt => parser.enter_string(input, "input_enter_rename"),
            Self::EscIntermediate
            | Self::CsiParameter
            | Self::CsiIntermediate
            | Self::CsiIgnore
            | Self::DcsParameter
            | Self::DcsIntermediate
            | Self::DcsHandler
            | Self::DcsEscape
            | Self::DcsIgnore => {}
        }
    }

    /// Runs tmux's state `exit` handler before the next state is assigned.
    /// Only OSC, APC and rename dispatch their collected payload; their handlers may update
    /// the screen, send replies or append effects to the caller's ordered batch.
    pub(super) fn exit(
        self,
        input: InputBorrow<'_>,
        parser: &mut InputParser,
        writer: &mut ScreenWriter<'_>,
        facts: Option<PaneFacts>,
        effects: &mut InputEffects,
    ) {
        match self {
            Self::OscString => OscDispatch::new(input, parser, facts, effects).exit_osc(writer),
            Self::ApcString => ApcDispatch::new(input, parser, facts, effects).exit_apc(writer),
            Self::RenameString => ApcDispatch::new(input, parser, facts, effects).exit_rename(writer),
            _ => {}
        }
    }
}

/// OSC command execution, including titles, hyperlinks and shell integration.
struct OscDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
    facts: Option<PaneFacts>,
    effects: &'a mut InputEffects,
}

impl<'a> OscDispatch<'a> {
    /// Borrows the collected OSC and reply destination until synchronous dispatch completes.
    fn new(
        input: InputBorrow<'a>,
        parser: &'a mut InputParser,
        facts: Option<PaneFacts>,
        effects: &'a mut InputEffects,
    ) -> Self {
        Self {
            input,
            parser,
            facts,
            effects,
        }
    }

    /// The end of an OSC string: `Ps;Pt`, dispatched on the number.
    /// Port of `input_exit_osc()`; copies the payload before handlers may mutate the parser.
    fn exit_osc(&mut self, writer: &mut ScreenWriter<'_>) {
        // Step 1: reject discarded/non-numeric strings before logging or running command effects.
        if self
            .parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        // The handlers below reach back into the parser, so they work on a copy.
        let payload = BString::from(
            self.parser
                .string_buffer()
                .text_bytes(),
        );
        let bytes = payload.as_slice();
        if !bytes
            .first()
            .is_some_and(u8::is_ascii_digit)
        {
            return;
        }
        let end = if self
            .parser
            .input_end()
            == InputTerminator::INPUT_END_ST
        {
            "ST"
        } else {
            "BEL"
        };
        crate::log_debug!("input_exit_osc: \"{}\" (end {end})", LogBytes::new(bytes));

        // Step 2: decode the selector with C's wrapping arithmetic and validate its separator.
        let digits = bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        // Wraps like C: OSC numbers accumulate in a u32, so 4294967300 selects OSC 4.
        let option = bytes[..digits]
            .iter()
            .fold(0u32, |option, &digit| {
                option
                    .wrapping_mul(10)
                    .wrapping_add(u32::from(digit - b'0'))
            });
        let argument_start = match bytes.get(digits) {
            None => digits,
            Some(b';') => digits + 1,
            Some(_) => return,
        };
        let argument = &bytes[argument_start..];
        // Step 3: dispatch the payload, preserving each handler's writer-release boundary.
        match option {
            0 | 2 => self.set_title(writer, argument),
            4 => ColourRequests::new(self.input, self.parser).osc_4(writer, argument),
            7 => self.set_path(writer, argument),
            8 => self.osc_8(writer, argument),
            9 => self.osc_9(writer, argument),
            10 => ColourRequests::new(self.input, self.parser).osc_10(writer, argument),
            11 => ColourRequests::new(self.input, self.parser).osc_11(writer, argument),
            12 => ColourRequests::new(self.input, self.parser).osc_12(writer, argument),
            52 => {
                let input = self.input;
                writer.released(|| ClipboardRequests::new(input, self.parser).osc_52(argument, self.effects));
            }
            104 => ColourRequests::new(self.input, self.parser).osc_104(writer, argument),
            110 => ColourRequests::new(self.input, self.parser).osc_110(writer, argument),
            111 => ColourRequests::new(self.input, self.parser).osc_111(writer, argument),
            112 => reset_cursor_colour(writer, argument),
            133 => self.osc_133(writer, argument),
            _ => crate::log_debug!("input_exit_osc: unknown '{option}'"),
        }
    }

    /// Applies OSC 7's accepted path before recording border and status damage for batch-end execution.
    /// Port of the path case in `input_exit_osc()`; detached parsers leave the screen path unchanged.
    ///
    /// # Panics
    /// Panics if a pane parser's window is no longer registered.
    fn set_path(&mut self, writer: &mut ScreenWriter<'_>, path: &[u8]) {
        if self
            .parser
            .pane_key()
            .is_none()
            || !writer
                .screen_mut()
                .set_path(path, true)
        {
            return;
        }
        let facts = self
            .facts
            .expect("OSC pane window key");
        self.effects
            .invalidate_window(facts.window);
    }

    /// OSC 0 or 2 and APC: sets the pane title if `allow-set-title` is on.
    fn set_title(&mut self, writer: &mut ScreenWriter<'_>, title: &[u8]) {
        if let Some(pane) = self
            .parser
            .pane_key()
            && self
                .input
                .pane_settings(Some(pane))
                .allow_set_title
            && writer
                .screen_mut()
                .set_title(title, true)
        {
            self.effects
                .push(InputEffect::Notice(InputNotice::TitleChanged {
                    pane,
                    title: title.into(),
                }));
            let facts = self
                .facts
                .expect("titled pane window key");
            self.effects
                .invalidate_window(facts.window);
        }
    }

    /// OSC 8: starts or ends the hyperlink printed text carries.
    fn osc_8(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let cell = &mut self
            .parser
            .cell_mut()
            .cell;
        let (id, uri) = match parse_osc_8(payload) {
            None => {
                crate::log_debug!("bad OSC 8 {}", LogBytes::new(payload));
                return;
            }
            Some(HyperlinkRequest::End) => {
                cell.link = None;
                return;
            }
            Some(HyperlinkRequest::Start {
                id,
                uri,
            }) => (id, uri),
        };
        let screen = writer.screen();
        let hyperlinks = screen
            .hyperlinks()
            .expect("a live screen has a hyperlink registry");
        cell.link = hyperlinks.put(uri, id);
        // tmux logs "no link" as 0.
        let logged_link = cell
            .link
            .map_or(0, u32::from);
        match id {
            None => crate::log_debug!("hyperlink (anonymous) {} = {logged_link}", LogBytes::new(uri)),
            Some(id) => {
                crate::log_debug!("hyperlink (id={}) {} = {logged_link}", LogBytes::new(id), LogBytes::new(uri),)
            }
        }
    }

    /// OSC 9;4: the progress bar.
    fn osc_9(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let (state, progress) = match parse_osc_9(payload) {
            ProgressRequest::Set(state, progress) => (state, progress),
            ProgressRequest::Ignored => return,
            ProgressRequest::Malformed => {
                crate::log_debug!("bad OSC 9;4 {}", LogBytes::new(payload));
                return;
            }
        };
        writer
            .screen_mut()
            .set_progress_bar(state, progress);
        if let Some(facts) = self.facts {
            self.effects
                .invalidate_window(facts.window);
        }
    }

    /// OSC 133: shell integration marks on the cursor line (A prompt, B
    /// command, C output, D finished) and the events they fire.
    /// Port of `input_osc_133()`; start marks precede notice sampling, while the end mark follows it.
    ///
    /// # Panics
    /// Panics if a pane parser has lost its registered process or command state.
    fn osc_133(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        // Step 1: capture the absolute grid row and C's 16-bit column before committing lifecycle state.
        let pane = self
            .parser
            .pane_key();
        let screen = writer.screen();
        let cursor = screen.cursor();
        let line_index = cursor.y
            + screen
                .grid()
                .history_size();
        let line_exists = {
            let grid = screen.grid();
            line_index < grid.history_size() + grid.height()
        };
        // Marks keep the column in 16 bits, as tmux does.
        let column = cursor.x as u16;
        // Step 2: commit the selected mark and lifecycle event in their protocol-specific order.
        match payload.first() {
            Some(b'A' | b'N') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_prompt(column);
                }
                if let Some(pane) = pane {
                    self.mark_prompt(pane);
                }
            }
            Some(b'P') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.mark_prompt(column, osc_133_is_secondary_prompt(payload));
                }
            }
            Some(b'B' | b'I') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_command(column);
                }
            }
            Some(b'C') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_output(column);
                }
                if let Some(pane) = pane {
                    self.start_command(pane);
                }
            }
            Some(b'D') => {
                let status = osc_133_exit_status(payload);
                if let Some(pane) = pane {
                    self.finish_command(pane, status);
                }
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.end_output(column, status);
                }
            }
            _ => {}
        }
    }

    /// Commits prompt timing after its grid mark, then records the shell-prompt notice.
    /// Port of the A/N cases in `input_osc_133()`; the notice executes at the batch boundary.
    ///
    /// # Panics
    /// Panics if the pane parser's process state is no longer registered.
    fn mark_prompt(&mut self, pane: PaneKey) {
        let now = wall_clock_seconds();
        let input = self.input;
        input
            .with_pane_process_mut(pane, |record| {
                record
                    .process_mut()
                    .mark_prompt(now)
            })
            .expect("prompt pane process is registered");
        self.effects
            .push(InputEffect::Notice(InputNotice::ShellPrompt(pane)));
    }

    /// Starts pane command timing after the output mark, then samples its notice facts immediately.
    /// Port of the C case in `input_osc_133()`; command state stays synchronous within the batch.
    fn start_command(&mut self, pane: PaneKey) {
        let now = wall_clock_seconds();
        let input = self.input;
        let facts = self
            .facts
            .expect("command pane facts are sampled");
        input
            .with_pane_process_mut(pane, |record| {
                let process = record.process_mut();
                process.start_command(now);
                record_command_event(self.effects, pane, facts, PaneCommandNotification::Started, process);
            })
            .expect("command pane process is registered");
    }

    /// Completes command timing and samples notice facts before the caller installs the output-end mark.
    /// Port of the D case in `input_osc_133()`; execution later must not reread command state.
    fn finish_command(&mut self, pane: PaneKey, exit_code: u8) {
        let now = wall_clock_seconds();
        let input = self.input;
        let facts = self
            .facts
            .expect("command pane facts are sampled");
        input
            .with_pane_process_mut(pane, |record| {
                let process = record.process_mut();
                process.finish_command(now, exit_code);
                record_command_event(self.effects, pane, facts, PaneCommandNotification::Finished, process);
            })
            .expect("command pane process is registered");
    }
}

/// What an OSC 8 payload (`params;uri`) asks of the current hyperlink.
#[derive(Debug, PartialEq, Eq)]
enum HyperlinkRequest<'a> {
    /// An empty URI ends the link.
    End,
    /// Starts a link, named by the `id=` parameter if there is one.
    Start {
        id: Option<&'a [u8]>,
        uri: &'a [u8],
    },
}

/// Reads an OSC 8 payload; none without the `;` or with a second `id=`.
/// Parameters are `:`-separated, and an `id=` with nothing after it is
/// ignored.
fn parse_osc_8(payload: &[u8]) -> Option<HyperlinkRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (parameters, uri) = (&payload[..separator], &payload[separator + 1..]);
    let mut id = None;
    for parameter in parameters.split(|&byte| byte == b':') {
        if parameter.len() > 3 && parameter.starts_with(b"id=") {
            if id.is_some() {
                return None;
            }
            id = Some(&parameter[3..]);
        }
    }
    Some(if uri.is_empty() {
        HyperlinkRequest::End
    } else {
        HyperlinkRequest::Start {
            id,
            uri,
        }
    })
}

/// What an OSC 9 payload asks of the progress bar.
#[derive(Debug, PartialEq, Eq)]
enum ProgressRequest {
    /// Not ConEmu's `9;4`, or nothing after it.
    Ignored,
    Malformed,
    /// A state with its percentage, -1 when it gave none.
    Set(ProgressBarState, i32),
}

/// Reads an OSC 9 payload: `4;state[;percentage]`, state 0 to 4 and the
/// percentage at most 100.
fn parse_osc_9(payload: &[u8]) -> ProgressRequest {
    let Some(rest) = payload.strip_prefix(b"4") else {
        return ProgressRequest::Ignored;
    };
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Ignored;
    }
    let Some(rest) = rest.strip_prefix(b";") else {
        return ProgressRequest::Ignored;
    };
    let Some((&state, rest)) = rest
        .split_first()
        .filter(|(state, _)| state.is_ascii_digit())
    else {
        return ProgressRequest::Malformed;
    };
    let Ok(state) = ProgressBarState::try_from(u32::from(state - b'0')) else {
        return ProgressRequest::Malformed;
    };
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Set(state, -1);
    }
    let Some(percentage) = rest.strip_prefix(b";") else {
        return ProgressRequest::Malformed;
    };
    let digits = percentage
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let mut progress: i32 = 0;
    // tmux checks before each digit, so the value stays small.
    for &digit in &percentage[..digits] {
        if progress > 100 {
            return ProgressRequest::Malformed;
        }
        progress = progress * 10 + i32::from(digit - b'0');
    }
    if digits != percentage.len() || progress > 100 {
        return ProgressRequest::Malformed;
    }
    ProgressRequest::Set(state, progress)
}

/// The exit status an OSC 133;D mark (`D;status[;key=value...]`) carries: 0
/// when there is none or the first field is a `key=value`, 255 when it is
/// not a number up to 255.
fn osc_133_exit_status(payload: &[u8]) -> u8 {
    let Some(rest) = payload
        .get(1..)
        .and_then(|rest| rest.strip_prefix(b";"))
    else {
        return 0;
    };
    let field = rest
        .split(|&byte| byte == b';')
        .next()
        .unwrap_or_default();
    if field.is_empty() || field.contains(&b'=') {
        return 0;
    }
    match strtonum(field, 0, 255) {
        Ok(status) => status as u8,
        Err(_) => 255,
    }
}

/// Whether an OSC 133;P mark has `k=s`, a secondary (continuation) prompt.
/// tmux only looks at the first `;k=s`.
fn osc_133_is_secondary_prompt(payload: &[u8]) -> bool {
    const KIND: &[u8] = b";k=s";
    payload
        .windows(KIND.len())
        .position(|window| window == KIND)
        .is_some_and(|start| matches!(payload.get(start + KIND.len()), None | Some(b';')))
}

/// Records OSC 133 state immediately after its process commit; execution must not read later command state.
/// Port of `input_fire_command_event()`; target resolution and payload construction belong to the executor.
fn record_command_event(
    effects: &mut InputEffects,
    pane: PaneKey,
    pane_facts: PaneFacts,
    kind: PaneCommandNotification,
    process: &PaneProcess,
) {
    let facts = InputCommandFacts {
        pane,
        window: pane_facts.window,
        running: process.command_running(),
        start_time: process.command_start_time(),
        end_time: process.command_end_time(),
        status: process.command_status(),
    };
    effects.push(InputEffect::Notice(InputNotice::Command {
        kind,
        facts,
        now: wall_clock_seconds(),
    }));
}

/// Whole Unix seconds, with pre-epoch samples rounded down like time(2).
fn wall_clock_seconds() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs() as i64,
        Err(before_epoch) => {
            let elapsed = before_epoch.duration();
            -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
        }
    }
}

/// C0 control bytes over the parser's character-set state and target screen.
struct C0Dispatch<'a> {
    parser: &'a mut InputParser,
    facts: Option<PaneFacts>,
    effects: &'a mut InputEffects,
}

impl<'a> C0Dispatch<'a> {
    /// Borrows character-set and pane-effect state for the current C0 byte on a started writer.
    fn new(parser: &'a mut InputParser, facts: Option<PaneFacts>, effects: &'a mut InputEffects) -> Self {
        Self {
            parser,
            facts,
            effects,
        }
    }

    /// Ends pending UTF-8 assembly, then applies the current C0 byte to the screen or charset.
    /// Port of `input_c0_dispatch()`; BEL records its notice before the bell alert.
    /// Clears the last-character flag even for an unknown control byte.
    fn c0_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        self.parser
            .stop_utf8(writer);
        crate::log_debug!(
            "input_c0_dispatch: '{}'",
            self.parser
                .current_byte_for_log()
        );
        match self
            .parser
            .current_byte()
        {
            // NUL
            0x00 => {}
            // BEL
            0x07 => {
                if let Some(key) = self
                    .parser
                    .pane_key()
                {
                    self.effects
                        .push(InputEffect::Notice(InputNotice::Bell(key)));
                    let facts = self
                        .facts
                        .expect("bell pane has a window");
                    self.effects
                        .push(InputEffect::QueueBell(facts.window));
                }
            }
            // BS
            0x08 => writer.backspace(),
            // HT
            0x09 => input_horizontal_tab(writer),
            // LF, VT, FF
            0x0a..=0x0c => {
                writer.linefeed(
                    false,
                    self.parser
                        .cell()
                        .cell
                        .background,
                );
                if writer
                    .screen()
                    .mode()
                    .contains(ScreenMode::CRLF)
                {
                    writer.carriage_return();
                }
            }
            // CR
            0x0d => writer.carriage_return(),
            // SO
            0x0e => {
                self.parser
                    .cell_mut()
                    .shifted_out = true
            }
            // SI
            0x0f => {
                self.parser
                    .cell_mut()
                    .shifted_out = false
            }
            _ => self
                .parser
                .log_unknown("input_c0_dispatch"),
        }
        self.parser
            .flags_mut()
            .remove(InputFlags::LAST);
    }
}

/// Moves to the next tab stop. Over blank cells that all look alike, the
/// run becomes one tab cell instead, so it is copied as a tab.
fn input_horizontal_tab(writer: &mut ScreenWriter<'_>) {
    let screen = writer.screen_mut();
    let last_column = screen
        .grid()
        .width()
        - 1;
    let start = screen.cursor_x();
    if start >= last_column {
        return;
    }
    let line = screen.cursor_y()
        + screen
            .grid()
            .history_size();
    let (column, has_content, mut cell) = {
        let grid = screen.grid();
        let first = grid.cell(start, line);
        let mut column = start;
        let mut has_content = false;
        loop {
            if !has_content {
                let cell = grid.cell(column, line);
                has_content = cell
                    .character
                    .len()
                    != 1
                    || cell
                        .character
                        .first_byte()
                        != b' '
                    || !cell.looks_like(&first);
            }
            column += 1;
            if screen
                .tab_stops()
                .contains(column)
                || column >= last_column
            {
                break;
            }
        }
        (column, has_content, first)
    };

    // tmux compares against the size of a cell's character bytes.
    let width = column - start;
    if has_content || width as usize > Utf8Char::CAPACITY {
        screen.set_cursor_x(column);
    } else {
        cell.set_tab(width);
        writer.collect_add(&cell);
    }
}

/// ESC commands over the parser's current and saved character state.
struct EscDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> EscDispatch<'a> {
    /// Borrows current/saved parser state for one completed ESC command on its started writer.
    fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// Applies the completed ESC command to screen modes, cursor, palette or charset state.
    /// Port of `input_esc_dispatch()`; discarded or unmatched sequences leave the last-character
    /// flag intact, while matched commands clear it after their effects, including reset redraws.
    fn esc_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        // Step 1: reject discarded or unknown sequences without consuming the repeatable character.
        if self
            .parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        crate::log_debug!(
            "input_esc_dispatch: '{}', {}",
            self.parser
                .current_byte_for_log(),
            LogBytes::new(
                self.parser
                    .params()
                    .intermediates()
            ),
        );
        let Some(command) = dispatch_lookup(
            &ESC_TABLE,
            self.parser
                .current_byte(),
            self.parser
                .params()
                .intermediates(),
        ) else {
            self.parser
                .log_unknown("input_esc_dispatch");
            return;
        };
        // Step 2: apply the matched command before clearing LAST, including reset redraw effects.
        let background = self
            .parser
            .cell()
            .cell
            .background;
        match command {
            EscCommand::Ris => self.reset_terminal(writer),
            EscCommand::Ind => writer.linefeed(false, background),
            EscCommand::Nel => {
                writer.carriage_return();
                writer.linefeed(false, background);
            }
            EscCommand::Hts => {
                let screen = writer.screen_mut();
                let column = screen.cursor_x();
                screen
                    .tab_stops_mut()
                    .set(column);
            }
            EscCommand::Ri => writer.reverse_index(background),
            EscCommand::Deckpam => writer.mode_set(ScreenMode::KEYPAD),
            EscCommand::Deckpnm => writer.mode_clear(ScreenMode::KEYPAD),
            EscCommand::Decsc => self
                .parser
                .save_state(writer),
            EscCommand::Decrc => self
                .parser
                .restore_state(writer),
            EscCommand::Decaln => writer.alignment_test(),
            EscCommand::Scsg0On | EscCommand::Scsg0Off => {
                self.parser
                    .cell_mut()
                    .g0_line_drawing = command == EscCommand::Scsg0On;
            }
            EscCommand::Scsg1On | EscCommand::Scsg1Off => {
                self.parser
                    .cell_mut()
                    .g1_line_drawing = command == EscCommand::Scsg1On;
            }
            EscCommand::St => {}
        }
        // Step 3: only a matched command consumes the character eligible for REP.
        self.parser
            .flags_mut()
            .remove(InputFlags::LAST);
    }

    /// Resets palette, parser cell and screen before requesting a full redraw, in that order.
    /// Port of the RIS case in `input_esc_dispatch()`; forced extended keys survive screen reset.
    fn reset_terminal(&mut self, writer: &mut ScreenWriter<'_>) {
        self.parser
            .with_palette(self.input, |palette| {
                if let Some(palette) = palette {
                    palette.reset();
                }
            });
        self.parser
            .reset_cell();
        let extended_keys = self
            .input
            .emulator()
            .settings()
            .extended_keys
            == ExtendedKeys::Always;
        writer.reset(extended_keys);
        writer.full_redraw();
    }
}

/// Borrows one persistent parser to execute the CSI cases of tmux `input_csi_dispatch()`.
/// The view owns no state; matched commands finish before the entry clears the last-character flag.
pub(super) struct CsiDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
    facts: Option<PaneFacts>,
    effects: &'a mut InputEffects,
}

impl<'a> CsiDispatch<'a> {
    /// Borrows collected sequence and cell state for synchronous dispatch on the parser's writer.
    pub(super) fn new(
        input: InputBorrow<'a>,
        parser: &'a mut InputParser,
        facts: Option<PaneFacts>,
        effects: &'a mut InputEffects,
    ) -> Self {
        Self {
            input,
            parser,
            facts,
            effects,
        }
    }

    /// Port of `input_csi_dispatch()`: rejects discarded, unsplittable or unknown sequences,
    /// then executes a matched command on the started writer and clears LAST after all effects.
    /// A matched command with rejected parameters still clears LAST; pre-dispatch rejection does not.
    pub(super) fn csi_dispatch(&mut self, writer: &mut ScreenWriter<'_>) -> Option<Suspend> {
        // Step 1: validate and resolve the sequence before borrowing cell state or running effects.
        let command = self.command()?;

        // Step 2: finish the selected command, or leave LAST intact until its suspended modes resume.
        if let Some(suspend) = self.execute_command(writer, command) {
            return Some(suspend);
        }

        // Step 3: consume LAST after every matched command, even when its parameters were rejected.
        self.parser
            .flags_mut()
            .remove(InputFlags::LAST);
        None
    }

    /// Executes one resolved CSI command; rejected parameters stay local to their case.
    /// Returns a mode suspension before the entry consumes LAST or advances to later input.
    fn execute_command(&mut self, writer: &mut ScreenWriter<'_>, command: CsiCommand) -> Option<Suspend> {
        let parser = &mut *self.parser;
        let params = parser.params();
        let background = parser
            .cell()
            .cell
            .background;
        // Most sequences move or edit by the count in their first parameter.
        let count = params.count();
        match command {
            CsiCommand::Cbt => self.backward_tab(writer),
            CsiCommand::Cub => Self::apply_counted(writer, count, ScreenWriter::cursor_left),
            CsiCommand::Cud => Self::apply_counted(writer, count, ScreenWriter::cursor_down),
            CsiCommand::Cuf => Self::apply_counted(writer, count, ScreenWriter::cursor_right),
            CsiCommand::Cuu => Self::apply_counted(writer, count, ScreenWriter::cursor_up),
            CsiCommand::Cnl => Self::apply_counted(writer, count, |writer, count| {
                writer.carriage_return();
                writer.cursor_down(count);
            }),
            CsiCommand::Cpl => Self::apply_counted(writer, count, |writer, count| {
                writer.carriage_return();
                writer.cursor_up(count);
            }),
            CsiCommand::Cup => self.cursor_position(writer),
            CsiCommand::Hpa => {
                if let Some(column) = params.get(0, 1, Some(1)) {
                    writer.cursor_move(Some(column - 1), None, true);
                }
            }
            CsiCommand::Vpa => {
                if let Some(row) = params.get(0, 1, Some(1)) {
                    writer.cursor_move(None, Some(row - 1), true);
                }
            }
            CsiCommand::ModSet => InputModes::new(self.input, self.parser).csi_dispatch_modset(writer),
            CsiCommand::ModOff => self.disable_extended_keys(writer),
            CsiCommand::Winops => self.csi_dispatch_winops(writer),
            CsiCommand::Da => self.device_attributes(b"\x1B[?1;2c"),
            CsiCommand::DaTwo => self.device_attributes(b"\x1B[>84;0;0c"),
            CsiCommand::Ech => Self::edit_counted(writer, count, background, ScreenWriter::clear_character),
            CsiCommand::Dch => Self::edit_counted(writer, count, background, ScreenWriter::delete_character),
            CsiCommand::Ich => Self::edit_counted(writer, count, background, ScreenWriter::insert_character),
            CsiCommand::Dl => Self::edit_counted(writer, count, background, ScreenWriter::delete_line),
            CsiCommand::Il => Self::edit_counted(writer, count, background, ScreenWriter::insert_line),
            CsiCommand::Su => Self::edit_counted(writer, count, background, ScreenWriter::scroll_up),
            CsiCommand::Sd => Self::edit_counted(writer, count, background, ScreenWriter::scroll_down),
            CsiCommand::Decstbm => self.set_scroll_region(writer),
            CsiCommand::DsrPrivate => {
                if params.get(0, 0, Some(0)) == Some(996) {
                    ReplyDispatch::new(self.input, self.parser).report_current_theme(writer);
                }
            }
            CsiCommand::Query => self.report_mode(writer, false),
            CsiCommand::QueryPrivate => self.report_mode(writer, true),
            CsiCommand::Dsr => self.device_status(writer),
            CsiCommand::Ed => self.erase_display(writer, background),
            CsiCommand::El => self.erase_line(writer, background),
            CsiCommand::Rep => self.repeat(writer),
            CsiCommand::Rcp => parser.restore_state(writer),
            CsiCommand::Scp => parser.save_state(writer),
            CsiCommand::Sgr => parser.apply_sgr(),
            CsiCommand::Rm => InputModes::new(self.input, self.parser).set_ansi_modes(writer, false),
            CsiCommand::RmPrivate => {
                return InputModes::new(self.input, self.parser).set_private_modes(writer, false, 0);
            }
            CsiCommand::Sm => InputModes::new(self.input, self.parser).set_ansi_modes(writer, true),
            CsiCommand::SmPrivate => {
                return InputModes::new(self.input, self.parser).set_private_modes(writer, true, 0);
            }
            // XTSMGRAPHICS: tmux has no graphics to report on.
            CsiCommand::SmGraphics => {}
            CsiCommand::Tbc => self.clear_tab_stops(writer),
            CsiCommand::Decscusr => self.set_cursor_style(writer),
            CsiCommand::Xda => self.extended_device_attributes(),
        }
        None
    }

    /// Applies a counted screen operation only when the first parameter has a numeric count.
    /// Sub-parameters reject the whole operation, including any carriage return before movement.
    fn apply_counted<'screen>(
        writer: &mut ScreenWriter<'screen>,
        count: Option<u32>,
        operation: impl FnOnce(&mut ScreenWriter<'screen>, u32),
    ) {
        if let Some(count) = count {
            operation(writer, count);
        }
    }

    /// Supplies the current background to a counted erase, insertion, deletion or scroll operation.
    fn edit_counted<'screen>(
        writer: &mut ScreenWriter<'screen>,
        count: Option<u32>,
        background: Colour,
        operation: impl FnOnce(&mut ScreenWriter<'screen>, u32, Colour),
    ) {
        Self::apply_counted(writer, count, |writer, count| operation(writer, count, background));
    }

    /// Resolves only accepted CSI sequences, preserving rejection's LAST flag and diagnostic order.
    fn command(&mut self) -> Option<CsiCommand> {
        let parser = &mut *self.parser;
        if parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            return None;
        }
        let params = parser.params();
        log_debug!(
            "input_csi_dispatch: '{}' \"{}\" \"{}\"",
            parser.current_byte_for_log(),
            LogBytes::new(params.intermediates()),
            LogBytes::new(params.bytes()),
        );
        if !parser
            .params_mut()
            .split()
        {
            return None;
        }
        let command = dispatch_lookup(
            &CSI_TABLE,
            parser.current_byte(),
            parser
                .params()
                .intermediates(),
        );
        if command.is_none() {
            parser.log_unknown("input_csi_dispatch");
        }
        command
    }

    /// CUP case of `input_csi_dispatch()`: moves to one-based, origin-relative coordinates.
    /// Missing or zero fields default to one; sub-parameters leave the cursor unchanged.
    fn cursor_position(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        let row = params.get(0, 1, Some(1));
        let column = params.get(1, 1, Some(1));
        if let (Some(row), Some(column)) = (row, column) {
            writer.cursor_move(Some(column - 1), Some(row - 1), true);
        }
    }

    /// MODOFF case of `input_csi_dispatch()`: clears extended-key modes for parameter four,
    /// then restores mode one if the global option forces it; other parameters do nothing.
    fn disable_extended_keys(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        if params.get(0, 0, Some(0)) != Some(4) {
            return;
        }
        writer.mode_clear(ScreenMode::EXTENDED_KEY_MODES);
        if self
            .input
            .emulator()
            .settings()
            .extended_keys
            == ExtendedKeys::Always
        {
            writer.mode_set(ScreenMode::EXTENDED_KEYS);
        }
    }

    /// DA/DA_TWO cases of `input_csi_dispatch()`: queues the command-specific bytes for zero.
    /// Sub-parameters produce no reply or diagnostic; other numeric values log an unknown command.
    fn device_attributes(&mut self, bytes: &[u8]) {
        let params = self
            .parser
            .params();
        match params.get(0, 0, Some(0)) {
            None => {}
            Some(0) => ReplyDispatch::new(self.input, self.parser).reply(true, |reply| reply.bytes(bytes)),
            _ => self
                .parser
                .log_unknown("input_csi_dispatch"),
        }
    }

    /// DECSTBM case of `input_csi_dispatch()`: sets one-based bounds on the started writer.
    /// Defaults span the screen; either sub-parameter rejects the update without changing the region.
    fn set_scroll_region(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        let top = params.get(0, 1, Some(1));
        let grid = writer
            .screen()
            .grid();
        let bottom = params.get(1, 1, Some(grid.height()));
        if let (Some(top), Some(bottom)) = (top, bottom) {
            writer.scroll_region(top - 1, bottom - 1);
        }
    }

    /// QUERY/QUERY_PRIVATE cases of `input_csi_dispatch()`: queues a DECRQM answer for a
    /// positive numeric mode, resolving private state before queuing. Zero and sub-parameters do nothing.
    fn report_mode(&mut self, writer: &mut ScreenWriter<'_>, private: bool) {
        let params = self
            .parser
            .params();
        let Some(mode) = params
            .get(0, 0, Some(0))
            .filter(|&mode| mode > 0)
        else {
            return;
        };
        let state = if private {
            InputModes::new(self.input, self.parser).private_mode_state(writer, DecMode::from(mode))
        } else if mode == 4 {
            ModeState::from(
                writer
                    .screen()
                    .mode()
                    .contains(ScreenMode::INSERT),
            )
        } else {
            ModeState::Unknown
        };
        let prefix = if private { "?" } else { "" };
        ReplyDispatch::new(self.input, self.parser)
            .reply(true, |reply| write!(reply, "\x1B[{prefix}{mode};{}$y", state as u8));
    }

    /// DSR case of `input_csi_dispatch()`: queues status or one-based cursor coordinates.
    /// Sub-parameters are ignored; unsupported numeric requests log an unknown command.
    fn device_status(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        match params.get(0, 0, Some(0)) {
            None => {}
            Some(5) => ReplyDispatch::new(self.input, self.parser).reply(true, |reply| reply.bytes(b"\x1B[0n")),
            Some(6) => {
                let cursor = writer
                    .screen()
                    .cursor();
                let row = cursor.y + 1;
                let column = cursor.x + 1;
                ReplyDispatch::new(self.input, self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[{row};{column}R"));
            }
            _ => self
                .parser
                .log_unknown("input_csi_dispatch"),
        }
    }

    /// ED case of `input_csi_dispatch()`: erases the selected display range with the current
    /// background, or clears history for `3;0`. Sub-parameters do nothing; unknown modes are logged.
    fn erase_display(&mut self, writer: &mut ScreenWriter<'_>, background: Colour) {
        let params = self
            .parser
            .params();
        match params.get(0, 0, Some(0)) {
            None => {}
            Some(0) => writer.clear_end_of_screen(background),
            Some(1) => writer.clear_start_of_screen(background),
            Some(2) => writer.clear_screen(background),
            Some(3) => {
                if params.get(1, 0, Some(0)) == Some(0) {
                    writer.clear_history();
                }
            }
            _ => self
                .parser
                .log_unknown("input_csi_dispatch"),
        }
    }

    /// EL case of `input_csi_dispatch()`: erases the selected line range with the current
    /// background. Sub-parameters leave it unchanged; unknown numeric modes are logged.
    fn erase_line(&mut self, writer: &mut ScreenWriter<'_>, background: Colour) {
        let params = self
            .parser
            .params();
        match params.get(0, 0, Some(0)) {
            None => {}
            Some(0) => writer.clear_end_of_line(background),
            Some(1) => writer.clear_start_of_line(background),
            Some(2) => writer.clear_line(background),
            _ => self
                .parser
                .log_unknown("input_csi_dispatch"),
        }
    }

    /// TBC case of `input_csi_dispatch()`: clears the current stop or all stops on the screen.
    /// Sub-parameters do nothing; unsupported numeric requests log an unknown command.
    fn clear_tab_stops(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        match params.get(0, 0, Some(0)) {
            None => {}
            Some(0) => {
                let screen = writer.screen_mut();
                let column = screen.cursor_x();
                screen
                    .tab_stops_mut()
                    .clear(column);
            }
            Some(3) => writer
                .screen_mut()
                .tab_stops_mut()
                .clear_all(),
            _ => self
                .parser
                .log_unknown("input_csi_dispatch"),
        }
    }

    /// DECSCUSR case of `input_csi_dispatch()`: applies cursor shape and blinking without
    /// changing other modes, then clears the explicit blinking override for zero. Sub-parameters do nothing.
    fn set_cursor_style(&mut self, writer: &mut ScreenWriter<'_>) {
        let params = self
            .parser
            .params();
        let Some(style) = params.get(0, 0, Some(0)) else {
            return;
        };
        let screen = writer.screen_mut();
        let mut cursor_style = screen.cursor_style();
        let mut mode = screen.mode();
        screen_set_cursor_style(style, &mut cursor_style, &mut mode);
        screen.set_cursor_style(cursor_style);
        if mode.contains(ScreenMode::CURSOR_BLINKING) {
            screen.insert_mode(ScreenMode::CURSOR_BLINKING);
        } else {
            screen.remove_mode(ScreenMode::CURSOR_BLINKING);
        }
        if style == 0 {
            writer.mode_clear(ScreenMode::CURSOR_BLINKING_SET);
        }
    }

    /// XDA case of `input_csi_dispatch()`: queues tmux's version reply for zero or a missing
    /// parameter, preserving prefix, version and terminator order. Other values produce no reply.
    fn extended_device_attributes(&mut self) {
        let params = self
            .parser
            .params();
        if params.get(0, 0, Some(0)) == Some(0) {
            ReplyDispatch::new(self.input, self.parser).reply(true, |reply| {
                reply.bytes(b"\x1BP>|tmux ");
                reply.bytes(getversion());
                reply.bytes(b"\x1B\\");
            });
        }
    }

    /// CBT case of `input_csi_dispatch()`: moves back by the numeric count of tab stops,
    /// clamping to the screen width. Sub-parameters leave the cursor unchanged; LAST is left to the entry.
    fn backward_tab(&mut self, writer: &mut ScreenWriter<'_>) {
        let screen = writer.screen_mut();
        let grid = screen.grid();
        let last_column = grid.width() - 1;
        let mut column = screen
            .cursor_x()
            .min(last_column);
        let Some(count) = self
            .parser
            .params()
            .count()
        else {
            return;
        };
        for _ in 0..count {
            if column == 0 {
                break;
            }
            column -= 1;
            while column > 0
                && !screen
                    .tab_stops()
                    .contains(column)
            {
                column -= 1;
            }
        }
        screen.set_cursor_x(column);
    }

    /// REP case of `input_csi_dispatch()`: collects the last character up to the right edge.
    /// Does nothing without LAST or a numeric count; updates the cell's charset and character before
    /// collecting copies on the started writer, leaving LAST cleanup to the entry.
    fn repeat(&mut self, writer: &mut ScreenWriter<'_>) {
        let Some(count) = self
            .parser
            .params()
            .count()
        else {
            return;
        };
        let screen = writer.screen();
        // A pane narrowed in the alternate screen keeps its old cursor column; C's
        // int remainder is then negative and nothing is repeated.
        let grid = screen.grid();
        let count = count.min(
            grid.width()
                .saturating_sub(screen.cursor_x()),
        );
        if !self
            .parser
            .flags()
            .contains(InputFlags::LAST)
        {
            return;
        }
        let line_drawing = self
            .parser
            .cell()
            .line_drawing();
        self.parser
            .cell_mut()
            .cell
            .attributes
            .set(CellAttributes::CHARSET, line_drawing);
        let last = self
            .parser
            .text()
            .last();
        self.parser
            .cell_mut()
            .cell
            .character
            .copy_from(&last);
        for _ in 0..count {
            writer.collect_add(
                &self
                    .parser
                    .cell()
                    .cell,
            );
        }
    }

    /// Port of `input_csi_dispatch_winops()`: runs window operations in parameter order,
    /// skipping arguments of ignored moves/resizes and stopping at a missing or nonnumeric field.
    /// Geometry replies stay ordered; title pop records notification and redraw effects for batch end.
    /// The parser's pane/window must remain registered; LAST cleanup belongs to the calling entry.
    ///
    /// # Panics
    /// Panics if a title-stack pane loses its registration during synchronous dispatch.
    fn csi_dispatch_winops(&mut self, writer: &mut ScreenWriter<'_>) {
        // Step 1: read live grid geometry; stable model pixels were sampled before this parse batch.
        let input = self.input;
        let window = self
            .facts
            .map(|facts| (facts.window, facts.window_pixels));
        let grid = writer
            .screen()
            .grid();
        let (width, height) = (grid.width(), grid.height());
        // Cells and pixels per cell both come from 16-bit terminal sizes, so
        // their products fit a u32.

        // Step 2: consume each operation and its arguments in order, stopping at the first missing field.
        let mut index = 0;
        while let Some(operation) = self
            .parser
            .params()
            .get(index, 0, None)
        {
            match operation {
                1 | 2 | 5 | 6 | 7 | 11 | 13 | 20 | 21 | 24 => {}
                3 | 4 | 8 | 9 | 10 => {
                    // Moves and resizes take two arguments, maximizing one.
                    let arguments = if matches!(operation, 9 | 10) { 1 } else { 2 };
                    let Some(last_argument) = self.skip_window_arguments(index, arguments) else {
                        return;
                    };
                    index = last_argument;
                }
                14 | 15 if window.is_some() => {
                    let (_, pixels) = window.expect("window query has a window");
                    let (pixel_height, pixel_width) = (height * pixels.height, width * pixels.width);
                    let report = if operation == 14 { 4 } else { 5 };
                    ReplyDispatch::new(input, self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[{report};{pixel_height};{pixel_width}t");
                    });
                }
                16 if window.is_some() => {
                    let (_, pixels) = window.expect("window query has a window");
                    let (xpixel, ypixel) = (pixels.width, pixels.height);
                    ReplyDispatch::new(input, self.parser).reply(true, |reply| {
                        write!(reply, "\x1B[6;{ypixel};{xpixel}t");
                    });
                }
                14..=16 => {}
                18 => ReplyDispatch::new(input, self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[8;{height};{width}t")),
                19 => ReplyDispatch::new(input, self.parser)
                    .reply(true, |reply| write!(reply, "\x1B[9;{height};{width}t")),
                22 | 23 => {
                    index += 1;
                    let Some(target) = self
                        .parser
                        .params()
                        .get(index, 0, None)
                    else {
                        return;
                    };
                    match (operation, target) {
                        (22, 0 | 2) => writer
                            .screen_mut()
                            .push_title(),
                        (23, 0 | 2) => self.pop_title(writer, window.map(|(key, _)| key)),
                        _ => (),
                    }
                }
                _ => self
                    .parser
                    .log_unknown("input_csi_dispatch_winops"),
            }
            index += 1;
        }
    }

    /// Advances over arguments of ignored window moves/resizes without treating them as new operations.
    /// Port of operations 3/4/8/9/10 in `input_csi_dispatch_winops()`; `None` stops the whole sequence
    /// when an argument is missing or nonnumeric, otherwise the caller resumes after the returned index.
    fn skip_window_arguments(&self, mut index: usize, count: usize) -> Option<usize> {
        for _ in 0..count {
            index += 1;
            self.parser
                .params()
                .get(index, 0, None)?;
        }
        Some(index)
    }

    /// Restores a stacked title before notifying and redrawing its pane's window.
    /// Port of operation 23 in `input_csi_dispatch_winops()`; copies the restored title at this sequence.
    ///
    /// # Panics
    /// Panics if a window-backed parser has lost its pane identity.
    fn pop_title(&mut self, writer: &mut ScreenWriter<'_>, window: Option<crate::kernel::model_key::WindowKey>) {
        writer
            .screen_mut()
            .pop_title();
        let Some(window) = window else {
            return;
        };
        let title = writer
            .screen()
            .title()
            .to_vec();
        let pane = self
            .parser
            .pane_key()
            .expect("title stack pane is registered");
        self.effects
            .push(InputEffect::Notice(InputNotice::TitleChanged {
                pane,
                title: title.into(),
            }));
        self.effects
            .push(InputEffect::Invalidate(Invalidation::Window {
                window,
                flags: ClientFlags::REDRAW_BORDERS,
            }));
        self.effects
            .push(InputEffect::Invalidate(Invalidation::StatusWindow(window)));
    }
}

/// DCS cursor-style requests and terminal passthrough.
struct DcsDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> DcsDispatch<'a> {
    /// Borrows DCS bytes and destination policy for synchronous dispatch on a started writer.
    fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// DECRQSS: only the cursor style (`$q q`) is answered; anything else is
    /// reported as invalid.
    fn handle_decrqss(&mut self, writer: &mut ScreenWriter<'_>) {
        let request = self
            .parser
            .string_buffer()
            .as_bytes();
        if request.len() < 3 || request[1] != b' ' || request[2] != b'q' {
            ReplyDispatch::new(self.input, self.parser).reply(true, |reply| reply.bytes(b"\x1BP0$r\x1B\\"));
            return;
        }

        // The DECSCUSR number: the screen's style if an application set one,
        // otherwise the `cursor-style` option.
        let screen = writer.screen();
        let blinking = screen
            .mode()
            .contains(ScreenMode::CURSOR_BLINKING);
        let style = match screen.cursor_style() {
            CursorStyle::Block => {
                if blinking {
                    1
                } else {
                    2
                }
            }
            CursorStyle::Underline => {
                if blinking {
                    3
                } else {
                    4
                }
            }
            CursorStyle::Bar => {
                if blinking {
                    5
                } else {
                    6
                }
            }
            CursorStyle::Default => {
                self.input
                    .pane_settings(
                        self.parser
                            .pane_key(),
                    )
                    .cursor_style as i32
            }
        };
        let mode = screen
            .mode()
            .bits();
        // C's `%#x` prints zero without the prefix.
        let mode_prefix = if mode == 0 { "" } else { "0x" };
        crate::log_debug!(
            "input_handle_decrqss: DECRQSS cursor -> Ps={style} (cstyle={} mode={mode_prefix}{mode:x})",
            screen.cursor_style() as i32,
        );
        ReplyDispatch::new(self.input, self.parser)
            .reply(true, |reply| write!(reply, "\x1BP1$r q{style} q\x1B\\"));
    }

    /// The end of a DCS string: DECRQSS, or passthrough to the outer terminal
    /// when `allow-passthrough` permits.
    fn dcs_dispatch(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            crate::log_debug!(
                "input_dcs_dispatch: {} bytes (discard)",
                self.parser
                    .string_buffer()
                    .len()
            );
            return;
        }
        if self
            .parser
            .params()
            .intermediates()
            == b"$"
            && self
                .parser
                .string_buffer()
                .as_bytes()
                .first()
                == Some(&b'q')
        {
            self.handle_decrqss(writer);
            return;
        }
        let allow_passthrough = self
            .input
            .pane_settings(
                self.parser
                    .pane_key(),
            )
            .allow_passthrough;
        if allow_passthrough == AllowPassthrough::Off {
            return;
        }
        let payload = self
            .parser
            .string_buffer()
            .as_bytes();
        crate::log_debug!("input_dcs_dispatch: \"{}\"", LogBytes::new(c_string_bytes(payload)));
        if let Some(passthrough) = payload.strip_prefix(b"tmux;") {
            // C narrows the passthrough length to u32 before sending it to the terminals.
            let length = passthrough.len() as u32 as usize;
            writer.raw_string(&passthrough[..length], allow_passthrough == AllowPassthrough::All);
        }
    }
}

/// APC titles and the terminal's legacy rename strings.
struct ApcDispatch<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
    facts: Option<PaneFacts>,
    effects: &'a mut InputEffects,
}

impl<'a> ApcDispatch<'a> {
    /// Borrows a completed title/rename string until its owned effects have been recorded.
    fn new(
        input: InputBorrow<'a>,
        parser: &'a mut InputParser,
        facts: Option<PaneFacts>,
        effects: &'a mut InputEffects,
    ) -> Self {
        Self {
            input,
            parser,
            facts,
            effects,
        }
    }

    /// Applies a completed APC string as a title through the OSC title policy, unless discarded.
    /// Port of `input_exit_apc()`; title notifications and redraws follow the title setter's rules.
    fn exit_apc(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        let title = BString::from(
            self.parser
                .string_buffer()
                .text_bytes(),
        );
        crate::log_debug!("input_exit_apc: \"{}\"", LogBytes::new(&title));
        OscDispatch::new(self.input, self.parser, self.facts, self.effects).set_title(writer, &title);
    }

    /// The end of a rename string (`ESC k name ST`): names the window if
    /// `allow-rename` is on; an empty name gives it back to `automatic-rename`.
    fn exit_rename(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .pane_key()
            .is_none()
        {
            return;
        };
        if self
            .parser
            .flags()
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        if !self
            .input
            .pane_settings(
                self.parser
                    .pane_key(),
            )
            .allow_rename
        {
            return;
        }
        let name = BString::from(
            self.parser
                .string_buffer()
                .text_bytes(),
        );
        crate::log_debug!("input_exit_rename: \"{}\"", LogBytes::new(&name));
        let grid = writer
            .screen()
            .grid();
        if !grid
            .widths()
            .is_valid(&name)
        {
            return;
        }
        let facts = self
            .facts
            .expect("rename pane has a window");
        self.effects
            .push(InputEffect::Rename {
                window: facts.window,
                name,
            });
    }
}

/// tmux's transition tables, row for row; the `-1` row that ended each C
/// table is the end of the slice. Every table covers all 256 bytes.
mod transition_tables {
    use super::InputAction::{
        C0Dispatch, CollectString, CsiDispatch, DcsDispatch, EndBel, EscDispatch, Intermediate, Parameter,
        Print, TopBitSet,
    };
    use super::InputState::{
        ApcString, ConsumeSt, CsiEnter, CsiIgnore, CsiIntermediate, CsiParameter, DcsEnter, DcsEscape,
        DcsHandler, DcsIgnore, DcsIntermediate, DcsParameter, EscEnter, EscIntermediate, Ground, OscString,
        RenameString,
    };
    use super::{InputAction, InputState, InputTransition};

    /// Constructs a static rule with an inclusive range; action precedes any state change.
    const fn row(first: u8, last: u8, action: Option<InputAction>, next: Option<InputState>) -> InputTransition {
        InputTransition {
            first,
            last,
            action,
            next,
        }
    }

    // tmux `INPUT_STATE_ANYWHERE`: CAN and SUB abort the sequence and ESC
    // starts a new one. Every table except the DCS passthrough ones starts
    // with these.
    const CANCEL: InputTransition = row(0x18, 0x18, Some(C0Dispatch), Some(Ground));
    const SUBSTITUTE: InputTransition = row(0x1a, 0x1a, Some(C0Dispatch), Some(Ground));
    const ESCAPE: InputTransition = row(0x1b, 0x1b, None, Some(EscEnter));

    pub(super) static GROUND: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x7e, Some(Print), None),
        row(0x7f, 0x7f, None, None),
        row(0x80, 0xff, Some(TopBitSet), None),
    ];

    pub(super) static ESC_ENTER: [InputTransition; 22] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(EscIntermediate)),
        row(0x30, 0x4f, Some(EscDispatch), Some(Ground)),
        row(0x50, 0x50, None, Some(DcsEnter)),
        row(0x51, 0x57, Some(EscDispatch), Some(Ground)),
        row(0x58, 0x58, None, Some(ConsumeSt)),
        row(0x59, 0x59, Some(EscDispatch), Some(Ground)),
        row(0x5a, 0x5a, Some(EscDispatch), Some(Ground)),
        row(0x5b, 0x5b, None, Some(CsiEnter)),
        row(0x5c, 0x5c, Some(EscDispatch), Some(Ground)),
        row(0x5d, 0x5d, None, Some(OscString)),
        row(0x5e, 0x5e, None, Some(ConsumeSt)),
        row(0x5f, 0x5f, None, Some(ApcString)),
        row(0x60, 0x6a, Some(EscDispatch), Some(Ground)),
        row(0x6b, 0x6b, None, Some(RenameString)),
        row(0x6c, 0x7e, Some(EscDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static ESC_INTERMEDIATE: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x7e, Some(EscDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_ENTER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(CsiIntermediate)),
        row(0x30, 0x39, Some(Parameter), Some(CsiParameter)),
        row(0x3a, 0x3a, Some(Parameter), Some(CsiParameter)),
        row(0x3b, 0x3b, Some(Parameter), Some(CsiParameter)),
        row(0x3c, 0x3f, Some(Intermediate), Some(CsiParameter)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_PARAMETER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(CsiIntermediate)),
        row(0x30, 0x39, Some(Parameter), None),
        row(0x3a, 0x3a, Some(Parameter), None),
        row(0x3b, 0x3b, Some(Parameter), None),
        row(0x3c, 0x3f, None, Some(CsiIgnore)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_INTERMEDIATE: [InputTransition; 10] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x3f, None, Some(CsiIgnore)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_IGNORE: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x3f, None, None),
        row(0x40, 0x7e, None, Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_ENTER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), Some(DcsIntermediate)),
        row(0x30, 0x39, Some(Parameter), Some(DcsParameter)),
        row(0x3a, 0x3a, None, Some(DcsIgnore)),
        row(0x3b, 0x3b, Some(Parameter), Some(DcsParameter)),
        row(0x3c, 0x3f, Some(Intermediate), Some(DcsParameter)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_PARAMETER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), Some(DcsIntermediate)),
        row(0x30, 0x39, Some(Parameter), None),
        row(0x3a, 0x3a, None, Some(DcsIgnore)),
        row(0x3b, 0x3b, Some(Parameter), None),
        row(0x3c, 0x3f, None, Some(DcsIgnore)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_INTERMEDIATE: [InputTransition; 10] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x3f, None, Some(DcsIgnore)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    // The DCS body is passed through whole, so only ESC is special in it.
    pub(super) static DCS_HANDLER: [InputTransition; 3] = [
        row(0x00, 0x1a, Some(CollectString), None),
        row(0x1b, 0x1b, None, Some(DcsEscape)),
        row(0x1c, 0xff, Some(CollectString), None),
    ];

    pub(super) static DCS_ESCAPE: [InputTransition; 3] = [
        row(0x00, 0x5b, Some(CollectString), Some(DcsHandler)),
        row(0x5c, 0x5c, Some(DcsDispatch), Some(Ground)),
        row(0x5d, 0xff, Some(CollectString), Some(DcsHandler)),
    ];

    pub(super) static DCS_IGNORE: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, None, None),
    ];

    pub(super) static OSC_STRING: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x06, None, None),
        row(0x07, 0x07, Some(EndBel), Some(Ground)),
        row(0x08, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, Some(CollectString), None),
    ];

    /// APC and rename strings: tmux's two tables are identical.
    pub(super) static STRING: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, Some(CollectString), None),
    ];

    pub(super) static CONSUME_ST: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, None, None),
    ];
}

#[cfg(test)]
mod tests {
    mod osc_dispatch {
        use super::super::{
            HyperlinkRequest, ProgressRequest, osc_133_exit_status, osc_133_is_secondary_prompt, parse_osc_8,
            parse_osc_9,
        };
        use crate::emulator::test_support::input::PaneFixture;

        mod frozen_corpus {
            use super::*;
            use crate::emulator::test_support::input::{CorpusDigest, each_concatenation, each_string};

            /// Given hyperlink parameters, when parsed, then duplicate IDs and empty URIs retain the C results.
            #[test]
            fn osc_8_keeps_frozen_c_results() {
                use HyperlinkRequest::{End, Start};

                // Given
                let cases: &[(&[u8], Option<HyperlinkRequest<'_>>)] = &[
                    (b"", None),
                    (b"id=a", None),
                    (b";", Some(End)),
                    (
                        b";u",
                        Some(Start {
                            id: None,
                            uri: b"u",
                        }),
                    ),
                    (
                        b"id=;u",
                        Some(Start {
                            id: None,
                            uri: b"u",
                        }),
                    ),
                    (
                        b"id=a;u",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"u",
                        }),
                    ),
                    (b"id=a;", Some(End)),
                    (
                        b"id=bc;u;v",
                        Some(Start {
                            id: Some(b"bc"),
                            uri: b"u;v",
                        }),
                    ),
                    (
                        b"k:id=a;u",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"u",
                        }),
                    ),
                    (
                        b":id=a::k;u",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"u",
                        }),
                    ),
                    (b"id=a:id=bc;u", None),
                    (b"id=a:id=a;", None),
                    (
                        b"id=:id=a;u",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"u",
                        }),
                    ),
                    (
                        b"id=a:id=;u",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"u",
                        }),
                    ),
                    (
                        b"id=:id=;u",
                        Some(Start {
                            id: None,
                            uri: b"u",
                        }),
                    ),
                    (
                        b"kid=a;u",
                        Some(Start {
                            id: None,
                            uri: b"u",
                        }),
                    ),
                    (
                        b"id=a;id=bc",
                        Some(Start {
                            id: Some(b"a"),
                            uri: b"id=bc",
                        }),
                    ),
                    (
                        b"k;u:v",
                        Some(Start {
                            id: None,
                            uri: b"u:v",
                        }),
                    ),
                ];
                for (payload, expected) in cases {
                    // When / Then
                    assert_eq!(&parse_osc_8(payload), expected, "{payload:?}");
                }

                let tokens: [&[u8]; 7] = [b"id=", b"id=a", b"id=bc", b"k", b":", b";", b"u"];
                let mut digest = CorpusDigest::new();
                each_concatenation(&tokens, 7, &mut |payload| {
                    let output = parse_osc_8(payload).map(|request| match request {
                        HyperlinkRequest::End => None,
                        HyperlinkRequest::Start {
                            id,
                            uri,
                        } => Some((id, uri)),
                    });
                    digest.record(output);
                });
                digest.assert_frozen(960_800, 0x143f_1a83_feab_00ad);
            }

            /// Given progress payloads, when parsed, then absent, malformed and bounded percentages retain C results.
            #[test]
            fn osc_9_keeps_frozen_c_results() {
                use crate::emulator::screen::ProgressBarState as State;
                use ProgressRequest::{Ignored, Malformed, Set};

                // Given
                let cases: &[(&[u8], ProgressRequest)] = &[
                    (b"", Ignored),
                    (b"x", Ignored),
                    (b"4", Ignored),
                    (b"4;", Ignored),
                    (b"40", Ignored),
                    (b"4x1", Ignored),
                    (b"4;;", Malformed),
                    (b"4;x", Malformed),
                    (b"4;5", Malformed),
                    (b"4;0", Set(State::PROGRESS_BAR_HIDDEN, -1)),
                    (b"4;1;", Set(State::PROGRESS_BAR_NORMAL, -1)),
                    (b"4;4", Set(State::PROGRESS_BAR_PAUSED, -1)),
                    (b"4;10", Malformed),
                    (b"4;1;0", Set(State::PROGRESS_BAR_NORMAL, 0)),
                    (b"4;1;100", Set(State::PROGRESS_BAR_NORMAL, 100)),
                    (b"4;1;101", Malformed),
                    (b"4;4;99999999999999999999", Malformed),
                    (b"4;1;0100", Set(State::PROGRESS_BAR_NORMAL, 100)),
                    (b"4;1;00000", Set(State::PROGRESS_BAR_NORMAL, 0)),
                    (b"4;1;-1", Malformed),
                    (b"4;1;+1", Malformed),
                    (b"4;1;1x", Malformed),
                ];
                for (payload, expected) in cases {
                    // When / Then
                    assert_eq!(&parse_osc_9(payload), expected, "{payload:?}");
                }

                let mut digest = CorpusDigest::new();
                let mut record = |payload: &[u8]| {
                    // Keep the frozen numeric transcript independent of the Rust state representation.
                    match parse_osc_9(payload) {
                        Set(state, progress) => {
                            digest.record(format_args!("Set({}, {progress})", state.osc_parameter()))
                        }
                        request => digest.record(request),
                    }
                };
                each_string(b"4;0159x", 7, &mut record);
                for payload in [&b"4;1;100"[..], b"4;1;101", b"4;4;99999999999999999999", b"4;1;0100"] {
                    record(payload);
                }
                digest.assert_frozen(960_804, 0xd7cf_80de_9112_c472);
            }

            /// Given shell-integration fields, when parsed, then exit status and first prompt-kind match C results.
            #[test]
            fn osc_133_keeps_frozen_c_results() {
                // Given: invalid numeric fields differ from absent or key=value fields.
                let exit_cases: &[(&[u8], i32)] = &[
                    (b"D", 0),
                    (b"D;", 0),
                    (b"Dx1", 0),
                    (b"D;;1", 0),
                    (b"D;=1", 0),
                    (b"D;x=1", 0),
                    (b"D;0", 0),
                    (b"D;255", 255),
                    (b"D;256", 255),
                    (b"D;99999999999999999999", 255),
                    (b"D; +7;x=1", 7),
                    (b"D;-0", 0),
                    (b"D;-1", 255),
                    (b"D;1x", 255),
                    (b"D;1 ", 255),
                    (b"D;x", 255),
                    (b"D;1;2", 1),
                    (b"D;01", 1),
                ];
                for &(payload, expected) in exit_cases {
                    // When / Then
                    assert_eq!(i32::from(osc_133_exit_status(payload)), expected, "{payload:?}");
                }
                let prompt_cases: &[(&[u8], bool)] = &[
                    (b"P", false),
                    (b"Pk=s", false),
                    (b"P;k=s", true),
                    (b"P;k=s;", true),
                    (b"P;k=sx", false),
                    (b"P;k=sx;k=s", false),
                    (b"P;k=s;k=sx", true),
                    (b"P;k=x;k=s", true),
                    (b"P;x;k=s;x", true),
                    (b"P;k=S", false),
                    (b"P;k=", false),
                    (b"P;;k=s", true),
                    (b"P;k=s=", false),
                    (b"P;k=s:", false),
                ];
                for &(payload, expected) in prompt_cases {
                    assert_eq!(osc_133_is_secondary_prompt(payload), expected, "{payload:?}");
                }

                let mut exit_digest = CorpusDigest::new();
                each_string(b";=0125x ", 6, &mut |rest| {
                    let payload = [b"D", rest].concat();
                    exit_digest.record(osc_133_exit_status(&payload));
                });
                for payload in [&b"D;256"[..], b"D;99999999999999999999", b"D; +7;x=1", b"D;-0"] {
                    exit_digest.record(osc_133_exit_status(payload));
                }
                let mut prompt_digest = CorpusDigest::new();
                each_string(b";k=sx", 8, &mut |rest| {
                    let payload = [b"P", rest].concat();
                    prompt_digest.record(osc_133_is_secondary_prompt(&payload));
                });
                exit_digest.assert_frozen(299_597, 0x9741_c45f_7be6_58fa);
                prompt_digest.assert_frozen(488_281, 0x50e2_5f5b_2300_2144);
            }
        }

        mod screen_state {
            use crate::emulator::test_support::input::ReplyFixture;
            use crate::runtime::build_current_thread;

            /// Given either OSC terminator, when progress states arrive split, then unknown states leave the bar intact.
            #[test]
            fn progress_states_keep_percentages_and_ignore_unknown_numbers() {
                use crate::emulator::screen::ProgressBarState as State;

                let runtime = build_current_thread().unwrap();
                let _entered = runtime.enter();
                for end in [b"\x07".as_slice(), b"\x1B\\"] {
                    let mut fixture = ReplyFixture::new();
                    for (payload, state, percentage) in [
                        ("1;37", State::PROGRESS_BAR_NORMAL, 37),
                        ("2;81", State::PROGRESS_BAR_ERROR, 81),
                        ("3;99", State::PROGRESS_BAR_INDETERMINATE, 81),
                        ("4", State::PROGRESS_BAR_PAUSED, 81),
                        ("0;12", State::PROGRESS_BAR_HIDDEN, 12),
                        ("1;100", State::PROGRESS_BAR_NORMAL, 100),
                        ("5;40", State::PROGRESS_BAR_NORMAL, 100),
                        ("4294967295;40", State::PROGRESS_BAR_NORMAL, 100),
                        ("-1;40", State::PROGRESS_BAR_NORMAL, 100),
                        ("1;101", State::PROGRESS_BAR_NORMAL, 100),
                    ] {
                        for byte in format!("\x1B]9;4;{payload}")
                            .bytes()
                            .chain(
                                end.iter()
                                    .copied(),
                            )
                        {
                            fixture.parse(&[byte]);
                        }
                        let progress = fixture
                            .screen()
                            .progress_bar();
                        assert!(progress.state == state, "state for {payload}");
                        assert_eq!(progress.progress, percentage, "percentage for {payload}");
                    }
                    fixture.free();
                }
            }
        }

        mod exit_status {
            use super::*;

            /// Given absent, keyed and numeric completion fields, when decoded, then missing means zero and invalid means 255.
            #[test]
            fn completion_fields_keep_default_and_byte_limits() {
                // Given
                for (payload, status) in [
                    (b"D".as_slice(), 0),
                    (b"D;", 0),
                    (b"D;key=value", 0),
                    (b"D;0", 0),
                    (b"D;42;key=value", 42),
                    (b"D;255", 255),
                    (b"D;256", 255),
                    (b"D;-1", 255),
                    (b"D;no", 255),
                ] {
                    // When / Then
                    assert_eq!(osc_133_exit_status(payload), status, "{payload:?}");
                }
            }
        }

        mod shell_integration {
            use super::*;

            /// Given a finished command, when output starts again, then its end time and status are reset.
            #[test]
            fn starting_again_forgets_the_previous_result() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("test runtime");
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                fixture.parse(b"\x1b]133;C\x07\x1b]133;D;42\x07");
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_and_pane_process(|_, processes| {
                        let process = processes
                            .get(fixture.pane())
                            .unwrap()
                            .process();
                        assert_eq!(process.command_status(), Some(42), "finished status");
                        assert!(process.command_end_time() > 0, "finished timestamp");
                        assert!(!process.command_running(), "finished flag");
                    });

                // When
                fixture.parse(b"\x1b]133;C\x07");

                // Then
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_and_pane_process(|_, processes| {
                        let process = processes
                            .get(fixture.pane())
                            .unwrap()
                            .process();
                        assert!(process.command_start_time() > 0, "started timestamp");
                        assert_eq!(process.command_end_time(), 0, "previous end time");
                        assert_eq!(process.command_status(), None, "previous status");
                        assert!(process.command_running(), "running flag");
                    });
            }

            /// Given a running command, when an invalid status arrives, then it finishes with status 255.
            #[test]
            fn malformed_exit_status_finishes_the_command() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("test runtime");
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                fixture.parse(b"\x1b]133;C\x07");

                // When
                fixture.parse(b"\x1b]133;D;256\x07");

                // Then
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_and_pane_process(|_, processes| {
                        let process = processes
                            .get(fixture.pane())
                            .unwrap()
                            .process();
                        assert_eq!(process.command_status(), Some(255), "malformed status");
                        assert!(process.command_end_time() > 0, "finished timestamp");
                        assert!(!process.command_running(), "finished flag");
                    });
            }

            /// Given a new pane, when a prompt mark arrives, then only its prompt timestamp changes.
            #[test]
            fn prompt_mark_does_not_start_a_command() {
                // Given
                let runtime = crate::runtime::build_current_thread().expect("test runtime");
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);

                // When
                fixture.parse(b"\x1b]133;A\x07");

                // Then
                fixture
                    .core()
                    .mux_borrow()
                    .with_registry_and_pane_process(|_, processes| {
                        let process = processes
                            .get(fixture.pane())
                            .unwrap()
                            .process();
                        assert!(process.last_prompt_time() > 0, "prompt timestamp");
                        assert_eq!(process.command_start_time(), 0, "command timestamp");
                        assert!(!process.command_running(), "command flag");
                    });
            }
        }
    }

    mod csi_dispatch {
        mod last_character {
            use super::super::super::InputFlags;
            use crate::emulator::test_support::input::ReplyFixture;
            use crate::runtime::build_current_thread;

            /// Given LAST, when a matched CSI rejects its parameters, then it still consumes LAST without replying.
            #[test]
            fn parameter_rejected_commands_still_clear_last() {
                // Given
                let runtime = build_current_thread().unwrap();
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                for sequence in [
                    b"\x1B[1:2;1H".as_slice(),
                    b"\x1B[1;2:3H",
                    b"\x1B[3:4;10r",
                    b"\x1B[3;4:5r",
                    b"\x1B[1:2J",
                    b"\x1B[3;1:2J",
                    b"\x1B[1:2K",
                    b"\x1B[1:2$p",
                    b"\x1B[?1:2$p",
                    b"\x1B[0$p",
                    b"\x1B[?0$p",
                    b"\x1B[5:6n",
                    b"\x1B[?996:1n",
                    b"\x1B[1:2 q",
                    b"\x1B[1:2c",
                    b"\x1B[>1:2c",
                    b"\x1B[>1:2q",
                    b"\x1B[>4:5n",
                    b"\x1B[1:2g",
                    b"\x1B[22;1:2t",
                ] {
                    fixture.parse(b"A");
                    fixture.with_parser(|_, parser| {
                        assert!(
                            parser
                                .flags()
                                .contains(InputFlags::LAST)
                        )
                    });
                    // When
                    fixture.parse(sequence);
                    // Then
                    fixture.with_parser(|_, parser| {
                        assert!(
                            !parser
                                .flags()
                                .contains(InputFlags::LAST),
                            "{sequence:?} retained LAST"
                        );
                    });
                    assert!(
                        fixture
                            .replies()
                            .is_empty(),
                        "{sequence:?} replied to rejected parameters"
                    );
                }
                fixture.free();
            }

            /// Given LAST, when CSI splitting or lookup fails, then LAST survives and REP can still use it.
            #[test]
            fn split_and_lookup_failures_preserve_last() {
                // Given
                let runtime = build_current_thread().unwrap();
                let _entered = runtime.enter();
                for sequence in
                    [b"\x1B[2147483648H".as_slice(), b"\x1B[;;;;;;;;;;;;;;;;;;;;;;;H", b"\x1B[?1H", b"\x1B[1 p"]
                {
                    let mut fixture = ReplyFixture::new();
                    fixture.parse(b"A");
                    // When
                    fixture.parse(sequence);
                    // Then
                    fixture.with_parser(|_, parser| {
                        assert!(
                            parser
                                .flags()
                                .contains(InputFlags::LAST),
                            "{sequence:?} consumed LAST"
                        );
                    });
                    assert!(
                        fixture
                            .replies()
                            .is_empty(),
                        "{sequence:?} replied without dispatch"
                    );
                    fixture.parse(b"\x1B[b");
                    assert_eq!(
                        fixture
                            .screen()
                            .cursor_x(),
                        2,
                        "{sequence:?} lost the character for REP"
                    );
                    fixture.free();
                }
            }
        }

        mod screen_state {
            use crate::emulator::screen::{CursorStyle, ScreenMode};
            use crate::emulator::test_support::input::ReplyFixture;
            use crate::kernel::geometry::Point;
            use crate::runtime::build_current_thread;

            /// Given custom tab stops, when moving and clearing them, then both directions use the remaining stops.
            #[test]
            fn tabs_follow_set_and_clear_sequences() {
                // Given
                let runtime = build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                fixture.parse(b"\x1B[3g\x1B[1;5H\x1BH\x1B[1;10H\x1BH\x1B[H");

                // When / Then
                for (bytes, column) in [
                    (b"\t".as_slice(), 4),
                    (b"\t", 9),
                    (b"\x1B[Z", 4),
                    (b"\x1B[Z", 0),
                    (b"\x1B[1;5H\x1B[0g\x1B[H\t", 9),
                    (b"\x1B[3g\x1B[H\t", 79),
                    (b"\x1B[Z", 0),
                ] {
                    fixture.parse(bytes);
                    assert_eq!(
                        fixture
                            .screen()
                            .cursor(),
                        Point {
                            x: column,
                            y: 0
                        },
                        "{bytes:?}"
                    );
                }
                assert!(
                    !fixture
                        .screen()
                        .tab_stops()
                        .contains(4),
                    "cleared stop survived"
                );
                assert!(
                    !fixture
                        .screen()
                        .tab_stops()
                        .contains(9),
                    "clear-all left a stop"
                );
                fixture.free();
            }

            /// Given an explicit blinking override, when DECSCUSR changes shape, then only blinking changes and zero clears the override.
            #[test]
            fn cursor_styles_preserve_other_modes_and_default_clears_override() {
                // Given
                let runtime = build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                fixture.parse(b"\x1B[4h\x1B[?12h");

                // When / Then
                for (number, shape, blinking) in [
                    (1, CursorStyle::Block, true),
                    (2, CursorStyle::Block, false),
                    (3, CursorStyle::Underline, true),
                    (4, CursorStyle::Underline, false),
                    (5, CursorStyle::Bar, true),
                    (6, CursorStyle::Bar, false),
                    (7, CursorStyle::Bar, false),
                    (0, CursorStyle::Default, false),
                ] {
                    fixture.parse(format!("\x1B[{number} ").as_bytes());
                    fixture.parse(b"q");
                    let screen = fixture.screen();
                    assert_eq!(screen.cursor_style(), shape, "style {number}");
                    assert_eq!(
                        screen
                            .mode()
                            .contains(ScreenMode::CURSOR_BLINKING),
                        blinking,
                        "style {number}"
                    );
                    assert_eq!(
                        screen
                            .mode()
                            .contains(ScreenMode::CURSOR_BLINKING_SET),
                        number != 0,
                        "style {number}"
                    );
                    assert!(
                        screen
                            .mode()
                            .contains(ScreenMode::INSERT),
                        "style {number} cleared insert mode"
                    );
                }
                fixture.free();
            }
        }

        mod parameters {
            use crate::emulator::test_support::input::ReplyFixture;
            use crate::kernel::geometry::Point;

            /// Given a moved cursor, when CUP receives missing, zero, large or colon fields, then tmux's defaults apply.
            #[test]
            fn cursor_parameters_keep_defaults_limits_and_invalid_fields() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                for (sequence, point) in [
                    (
                        b"\x1b[H".as_slice(),
                        Point {
                            x: 0,
                            y: 0,
                        },
                    ),
                    (
                        b"\x1b[0;0H",
                        Point {
                            x: 0,
                            y: 0,
                        },
                    ),
                    (
                        b"\x1b[;7H",
                        Point {
                            x: 6,
                            y: 0,
                        },
                    ),
                    (
                        b"\x1b[2147483647;2147483647H",
                        Point {
                            x: 79,
                            y: 23,
                        },
                    ),
                    (
                        b"\x1b[2147483648;1H",
                        Point {
                            x: 8,
                            y: 3,
                        },
                    ),
                    (
                        b"\x1b[1:2;1H",
                        Point {
                            x: 8,
                            y: 3,
                        },
                    ),
                    (
                        b"\x1b[1;2:3H",
                        Point {
                            x: 8,
                            y: 3,
                        },
                    ),
                    (
                        b"\x1b[0G",
                        Point {
                            x: 0,
                            y: 3,
                        },
                    ),
                    (
                        b"\x1b[0d",
                        Point {
                            x: 8,
                            y: 0,
                        },
                    ),
                    (
                        b"\x1b[0C",
                        Point {
                            x: 9,
                            y: 3,
                        },
                    ),
                    (
                        b"\x1b[1:2C",
                        Point {
                            x: 8,
                            y: 3,
                        },
                    ),
                ] {
                    fixture.parse(b"\x1b[4;9H");
                    // When
                    fixture.parse(sequence);
                    // Then
                    assert_eq!(
                        fixture
                            .screen()
                            .cursor(),
                        point,
                        "{sequence:?}"
                    );
                }
                fixture.free();
            }

            /// Given a scroll region, when bounds are missing, zero or invalid, then defaults reset and invalid fields do not.
            #[test]
            fn scroll_region_parameters_keep_defaults_and_reject_sub_parameters() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                for (sequence, region) in [
                    (b"\x1b[r".as_slice(), (0, 23)),
                    (b"\x1b[0;r", (0, 23)),
                    (b"\x1b[3;0r", (2, 9)),
                    (b"\x1b[3;2147483647r", (2, 23)),
                    (b"\x1b[3:4;10r", (2, 9)),
                    (b"\x1b[3;4:5r", (2, 9)),
                ] {
                    fixture.parse(b"\x1b[3;10r");
                    // When
                    fixture.parse(sequence);
                    // Then
                    assert_eq!(
                        fixture
                            .screen()
                            .scroll_region(),
                        region,
                        "{sequence:?}"
                    );
                }
                fixture.free();
            }

            /// Given window and device queries, when an argument is invalid or missing, then only complete queries reply.
            #[test]
            fn query_parameters_keep_reply_bytes_and_stop_at_missing_arguments() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                for (sequence, reply) in [
                    (b"\x1b[c".as_slice(), b"\x1b[?1;2c".as_slice()),
                    (b"\x1b[0c", b"\x1b[?1;2c"),
                    (b"\x1b[1:2c", b""),
                    (b"\x1b[>c", b"\x1b[>84;0;0c"),
                    (b"\x1b[6n", b"\x1b[1;1R"),
                    (b"\x1b[5:6n", b""),
                    (b"\x1b[18t", b"\x1b[8;24;80t"),
                    (b"\x1b[3;;18t", b""),
                    (b"\x1b[3;0;0;18t", b"\x1b[8;24;80t"),
                    (b"\x1b[22;0;18t", b"\x1b[8;24;80t"),
                    (b"\x1b[23;2;18t", b"\x1b[8;24;80t"),
                    (b"\x1b[22;1:2;18t", b""),
                ] {
                    // When
                    fixture.parse(sequence);
                    // Then
                    assert_eq!(fixture.replies(), reply, "{sequence:?}");
                }
                fixture.free();
            }
        }
    }

    mod esc_dispatch {
        mod screen_state {
            use crate::emulator::screen::ScreenMode;
            use crate::emulator::test_support::input::ReplyFixture;
            use crate::kernel::geometry::Point;
            use crate::runtime::build_current_thread;

            /// Given a cursor saved inside an origin-relative region, when restored, then both its point and origin mode return.
            #[test]
            fn saved_cursor_restores_origin_and_absolute_reply_coordinates() {
                // Given
                let runtime = build_current_thread().expect("failed to build test runtime");
                let _entered = runtime.enter();
                let mut fixture = ReplyFixture::new();
                fixture.parse(b"\x1B[3;10r\x1B[?6h\x1B[2;5H\x1B7");

                // When
                fixture.parse(b"\x1B[?6l\x1B[H\x1B8\x1B[6n");

                // Then
                assert_eq!(
                    fixture
                        .screen()
                        .cursor(),
                    Point {
                        x: 4,
                        y: 3
                    },
                    "saved point was not restored"
                );
                assert_eq!(
                    fixture
                        .screen()
                        .scroll_region(),
                    (2, 9),
                    "restore changed the scroll region"
                );
                assert!(
                    fixture
                        .screen()
                        .mode()
                        .contains(ScreenMode::ORIGIN),
                    "origin mode was not restored"
                );
                assert_eq!(fixture.replies(), b"\x1B[4;5R", "DSR coordinates changed");
                fixture.free();
            }
        }
    }
}
