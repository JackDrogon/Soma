use super::*;
use std::ffi::CString;

#[path = "apc.rs"]
mod apc;
#[path = "c0.rs"]
mod c0;
#[path = "clipboard.rs"]
pub(super) mod clipboard;
#[path = "colours.rs"]
pub(super) mod colours;
#[path = "csi.rs"]
mod csi;
#[path = "dcs.rs"]
mod dcs;
#[path = "esc.rs"]
mod esc;
#[path = "modes.rs"]
mod modes;
#[path = "osc.rs"]
pub(super) mod osc;
#[path = "pane.rs"]
pub(super) mod pane;
#[path = "reply.rs"]
pub(super) mod reply;

use apc::ApcDispatch;
use c0::C0Dispatch;
use clipboard::ClipboardRequests;
use colours::*;
use csi::CsiDispatch;
use dcs::DcsDispatch;
use esc::EscDispatch;
use modes::*;
use osc::*;
use reply::ReplyDispatch;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Weak;

/// The registered pane or independently owned screen resources used by a parser.
pub(crate) enum InputOwner {
    Pane(PaneKey),
    Screen {
        palette: Option<Rc<RefCell<ColourPalette>>>,
        client: Option<ClientKey>,
    },
}

impl Default for InputOwner {
    fn default() -> Self {
        Self::Screen {
            palette: None,
            client: None,
        }
    }
}

/// The escape-sequence parser for one pane, popup or copy-mode screen (tmux
/// `struct input_ctx`).
///
/// Everything a sequence needs across reads lives here: the state, the
/// collected intermediates, parameters and string, and an unfinished UTF-8
/// character, so input may be split at any byte. Each collection keeps
/// tmux's bound and marks the sequence for discard rather than growing past it.
///
/// Owned by the role core in a [`Box`], with its lifetime bound to an [`InputParserHandle`].
pub struct InputParser {
    owner: InputOwner,
    writer: WriterState,
    cell: InputCell,
    /// What DECSC saved for DECRC (tmux `old_cell`, `old_cx`, `old_cy` and
    /// `old_mode`).
    saved: SavedCursor,
    /// The OSC, DCS, APC or rename payload (tmux `input_buf`).
    string_buffer: InputStringBuffer,
    input_end: InputTerminator,
    params: InputParams,
    text: TextAssembler,
    /// The byte being handled (tmux `ch`).
    current_byte: u8,
    state: InputState,
    flags: InputFlags,
    queue: ReplyQueue,
    deadline_state: Option<InputDeadlineState>,
    /// Bytes received since the parser was last in the ground state.
    since_ground: Buffer,
}

impl InputParser {
    pub(super) fn window_key(&self, core: &CoreState) -> Option<crate::mux::model::WindowKey> {
        let key = self.pane_key()?;
        core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("input pane is registered");
            pane.window_key()
        })
    }

    pub(super) fn with_palette<R>(
        &mut self,
        core: &CoreState,
        change: impl FnOnce(Option<&mut ColourPalette>) -> R,
    ) -> R {
        match &self.owner {
            InputOwner::Pane(key) => core.with_registry_mut(|registry| {
                let palette = registry
                    .pane_mut(*key)
                    .map(Pane::colour_palette_mut);
                change(palette)
            }),
            InputOwner::Screen {
                palette,
                ..
            } => match palette {
                Some(palette) => change(Some(&mut palette.borrow_mut())),
                None => change(None),
            },
        }
    }

    /// The pane whose options and reply destination apply, if this is a pane parser.
    pub(super) fn pane_key(&self) -> Option<PaneKey> {
        match self.owner {
            InputOwner::Pane(key) => Some(key),
            InputOwner::Screen {
                ..
            } => None,
        }
    }

    pub(super) fn arm_deadline(&self, core: &CoreState, kind: DeadlineKind, at: Instant) {
        let state = self.deadline_state();
        let (order, revision) = match kind {
            DeadlineKind::InputGround => (state.ground_order, &state.ground_revision),
            DeadlineKind::InputRequest => (state.request_order, &state.request_revision),
            _ => unreachable!("non-input deadline routed through input parser"),
        };
        let armed = core.arm(DeadlineOwner::Input(state.owner), kind, order, at);
        revision.set(Some(armed));
    }

    pub(super) fn cancel_deadline(&self, core: &CoreState, kind: DeadlineKind) {
        let state = self.deadline_state();
        core.disarm(DeadlineOwner::Input(state.owner), kind);
        match kind {
            DeadlineKind::InputGround => state
                .ground_revision
                .set(None),
            DeadlineKind::InputRequest => state
                .request_revision
                .set(None),
            _ => unreachable!("non-input deadline routed through input parser"),
        }
    }

    /// A sequence was left unfinished for too long: drop it and go back to ground.
    pub(super) fn ground_timer_expired(&mut self, core: &CoreState) {
        crate::log_debug!(
            "input_ground_timer_callback: {} expired",
            LogBytes(
                self.state
                    .name()
                    .to_bytes()
            ),
        );
        self.reset_sequence(core);
    }

    pub(super) fn reset_sequence(&mut self, core: &CoreState) {
        self.reset_cell();
        self.clear(core);
        self.state = InputState::Ground;
        self.flags = InputFlags::empty();
    }

    /// Takes captured replies in output order, leaving the capture buffer empty.
    pub(crate) fn take_replies(&mut self) -> Vec<u8> {
        self.queue
            .take_captured()
    }

    /// The bytes received since the parser last entered the ground state.
    pub(crate) fn pending(&self) -> &[u8] {
        self.since_ground
            .as_bytes()
    }

    pub(super) fn start_ground_timer(&self, core: &CoreState) {
        self.arm_deadline(core, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
    }

    /// Back to the default cell and ASCII sets; DECRC then restores this at the origin.
    pub(super) fn reset_cell(&mut self) {
        self.cell = InputCell {
            cell: GRID_DEFAULT_CELL,
            ..InputCell::default()
        };
        // The saved mode is not reset, as in tmux.
        self.saved = SavedCursor {
            cell: self.cell,
            cursor_x: 0,
            cursor_y: 0,
            mode: self
                .saved
                .mode,
        };
    }

    /// DECSC.
    pub(super) fn save_state(&mut self, writer: &mut ScreenWriter<'_>) {
        let screen = writer.screen();
        let cursor = screen.cursor();
        self.saved = SavedCursor {
            cell: self.cell,
            cursor_x: cursor.x,
            cursor_y: cursor.y,
            mode: screen.mode(),
        };
    }

    /// DECRC.
    pub(super) fn restore_state(&mut self, writer: &mut ScreenWriter<'_>) {
        let saved = self.saved;
        self.cell = saved.cell;
        if saved
            .mode
            .contains(ScreenMode::ORIGIN)
        {
            writer.mode_set(ScreenMode::ORIGIN);
        } else {
            writer.mode_clear(ScreenMode::ORIGIN);
        }
        writer.cursor_move(Some(saved.cursor_x), Some(saved.cursor_y), false);
    }

    pub(super) fn deadline_state(&self) -> &InputDeadlineState {
        self.deadline_state
            .as_ref()
            .expect("input parser is registered")
    }

    pub(super) fn set_state(&mut self, writer: &mut ScreenWriter<'_>, next: InputState) {
        self.state
            .exit(self, writer);
        self.state = next;
        next.enter(self, writer);
    }

    /// Feeds bytes through the state machine; the writer must be
    /// started on the target screen.
    pub(super) fn parse(&mut self, writer: &mut ScreenWriter<'_>, bytes: &[u8]) {
        // The transition found for the previous byte, reused while the state is
        // unchanged and the next byte falls in the same range.
        let mut previous: Option<(InputState, &'static InputTransition)> = None;
        for &byte in bytes {
            self.current_byte = byte;
            let state = self.state;
            let transition = match previous {
                Some((previous_state, transition)) if previous_state == state && transition.handles(byte) => {
                    transition
                }
                _ => state
                    .transitions()
                    .iter()
                    .find(|transition| transition.handles(byte))
                    .unwrap_or_else(|| crate::fatalx!("no transition from state")),
            };
            previous = Some((state, transition));

            // Printable runs are collected; anything else ends the run first.
            if transition.action != Some(InputAction::Print) {
                writer.collect_end();
            }
            if let Some(action) = transition.action {
                action.run(self, writer);
            }
            if let Some(next) = transition.next {
                self.set_state(writer, next);
            }
            if self.state != InputState::Ground {
                self.since_ground
                    .append(&[byte]);
            }
        }
    }

    /// Forgets the sequence collected so far (entering ESC, CSI and the string states).
    pub(super) fn clear(&mut self, core: &CoreState) {
        self.cancel_deadline(core, DeadlineKind::InputGround);
        self.params
            .clear();
        self.string_buffer
            .clear();
        self.input_end = InputTerminator::INPUT_END_ST;
        self.flags
            .remove(InputFlags::DISCARD);
    }

    /// Entering ground: the sequence is over.
    pub(super) fn ground(&mut self, core: &CoreState) {
        self.cancel_deadline(core, DeadlineKind::InputGround);
        self.since_ground
            .drain(usize::MAX);
        self.string_buffer
            .release();
    }

    pub(super) fn intermediate(&mut self) {
        if !self
            .params
            .collect_intermediate(self.current_byte)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    pub(super) fn parameter(&mut self) {
        if !self
            .params
            .collect_parameter(self.current_byte)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    /// Appends the current byte to the string being collected (tmux `input_input`).
    pub(super) fn input(&mut self, core: &CoreState) {
        let buffer_size = core.input_buffer_size();
        if !self
            .string_buffer
            .push(self.current_byte, buffer_size)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    pub(super) fn end_bel(&mut self) {
        crate::log_debug!("input_end_bel");
        self.input_end = InputTerminator::INPUT_END_BEL;
    }

    /// Entering a DCS, OSC, APC or rename string: `function` names the tmux
    /// handler for the log. An unfinished string times out.
    pub(super) fn enter_string(&mut self, core: &CoreState, function: &str) {
        crate::log_debug!("{function}");
        self.clear(core);
        self.start_ground_timer(core);
        self.flags
            .remove(InputFlags::LAST);
    }
}

bitflags::bitflags! {
    /// tmux `INPUT_*` parser flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct InputFlags: u8 {
        /// The sequence outgrew a bound and is dropped when it ends.
        const DISCARD = 0x1;
        /// The last byte printed a character that `REP` may repeat.
        const LAST = 0x2;
    }
}

/// Stable identity for a request owned by one parser queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct InputRequestId {
    pub(super) owner: InputDeadlineOwner,
    pub(super) sequence: u64,
}

pub(super) struct InputRequest {
    client: Option<ClientKey>,
    request_type: InputRequestKind,
    created_at: u64,
    end: InputTerminator,
    index: i32,
    /// The complete reply an `INPUT_REQUEST_QUEUE` request holds back until the
    /// requests queued before it have been answered.
    ///
    /// Only that type owns a reply. A palette or clipboard request is answered
    /// from `input_request_reply`, whose data belongs to its caller, so it
    /// leaves this empty and nothing here can release the wrong payload.
    ///
    /// [`CString`] holds exactly the bytes `xvasprintf` used to produce.
    reply: Option<CString>,
}

impl InputRequest {
    pub(super) fn new(request_type: InputRequestKind) -> Self {
        Self {
            client: None,
            request_type,
            created_at: get_timer(),
            end: InputTerminator::INPUT_END_ST,
            index: 0,
            reply: None,
        }
    }

    pub(super) fn is_expired(&self, expired_before: u64) -> bool {
        self.created_at < expired_before
    }

    pub(super) fn is_queued(&self) -> bool {
        self.request_type == InputRequestKind::INPUT_REQUEST_QUEUE
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct InputTerminator(u32);
impl InputTerminator {
    pub const INPUT_END_ST: Self = Self(0);
    pub const INPUT_END_BEL: Self = Self(1);

    /// What ends a reply to a string that ended this way.
    pub(super) fn terminator(self) -> &'static [u8] {
        if self == Self::INPUT_END_BEL {
            b"\x07"
        } else {
            b"\x1B\\"
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct InputRequestKind(u32);
impl InputRequestKind {
    pub const INPUT_REQUEST_PALETTE: Self = Self(0);
    pub const INPUT_REQUEST_CLIPBOARD: Self = Self(1);
    pub const INPUT_REQUEST_QUEUE: Self = Self(2);
}
/// The cell printed text takes its attributes from, and the character-set
/// state (tmux `struct input_cell`).
#[derive(Clone, Copy, Default)]
pub(super) struct InputCell {
    pub(super) cell: Cell,
    /// SO switched to G1; SI goes back to G0 (tmux `set`).
    pub(super) shifted_out: bool,
    /// Whether G0 is the DEC line-drawing set (tmux `g0set`).
    pub(super) g0_line_drawing: bool,
    /// Whether G1 is the DEC line-drawing set (tmux `g1set`).
    pub(super) g1_line_drawing: bool,
}

impl InputCell {
    /// Whether the set currently shifted in draws lines.
    #[inline]
    pub(super) fn line_drawing(&self) -> bool {
        if self.shifted_out {
            self.g1_line_drawing
        } else {
            self.g0_line_drawing
        }
    }
}

/// The state DECSC saves and DECRC restores.
#[derive(Clone, Copy, Default)]
pub(super) struct SavedCursor {
    pub(super) cell: InputCell,
    pub(super) cursor_x: u32,
    pub(super) cursor_y: u32,
    pub(super) mode: ScreenMode,
}
/// An ESC sequence tmux acts on (tmux `enum input_esc_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EscCommand {
    /// Fill the screen with `E`.
    Decaln,
    /// Application keypad.
    Deckpam,
    /// Numeric keypad.
    Deckpnm,
    /// Restore the cursor saved by DECSC.
    Decrc,
    /// Save the cursor, its attributes and origin mode.
    Decsc,
    /// Set a tab stop.
    Hts,
    /// Index: line feed.
    Ind,
    /// Next line.
    Nel,
    /// Reverse index.
    Ri,
    /// Full reset.
    Ris,
    /// G0 is ASCII.
    Scsg0Off,
    /// G0 is DEC line drawing.
    Scsg0On,
    /// G1 is ASCII.
    Scsg1Off,
    /// G1 is DEC line drawing.
    Scsg1On,
    /// String terminator with nothing to terminate.
    St,
}

/// A CSI sequence tmux acts on (tmux `enum input_csi_type`), by its VT name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CsiCommand {
    Cbt,
    Cnl,
    Cpl,
    Cub,
    Cud,
    Cuf,
    Cup,
    Cuu,
    Da,
    DaTwo,
    Dch,
    Decscusr,
    Decstbm,
    Dl,
    Dsr,
    DsrPrivate,
    Ech,
    Ed,
    El,
    Hpa,
    Ich,
    Il,
    ModOff,
    ModSet,
    Query,
    QueryPrivate,
    Rcp,
    Rep,
    Rm,
    RmPrivate,
    Scp,
    Sd,
    Sgr,
    Sm,
    SmGraphics,
    SmPrivate,
    Su,
    Tbc,
    Vpa,
    Winops,
    Xda,
}

/// One row of a dispatch table: the final byte and the intermediates
/// collected before it select `command` (tmux `struct input_table_entry`).
pub(super) struct DispatchEntry<Command> {
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
}

pub(super) const fn dispatch<Command>(
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
) -> DispatchEntry<Command> {
    DispatchEntry {
        final_byte,
        intermediates,
        command,
    }
}

/// The command for `final_byte` after `intermediates` (tmux's `bsearch` with
/// `input_table_compare`). The tables are sorted by final byte, then by
/// intermediates in `strcmp` order, which is byte-slice order.
pub(super) fn dispatch_lookup<Command: Copy>(
    table: &[DispatchEntry<Command>],
    final_byte: u8,
    intermediates: &[u8],
) -> Option<Command> {
    table
        .binary_search_by(|entry| {
            entry
                .final_byte
                .cmp(&final_byte)
                .then_with(|| {
                    entry
                        .intermediates
                        .cmp(intermediates)
                })
        })
        .ok()
        .map(|index| table[index].command)
}

pub const INPUT_BUF_DEFAULT_SIZE: usize = 1_048_576;
/// The string buffer's first space, doubled as a string grows.
pub(super) const INPUT_BUF_START: usize = 32;
/// tmux `input_esc_table`, row for row.
pub(super) static ESC_TABLE: [DispatchEntry<EscCommand>; 15] = {
    use EscCommand::*;
    [
        dispatch(b'0', b"(", Scsg0On),
        dispatch(b'0', b")", Scsg1On),
        dispatch(b'7', b"", Decsc),
        dispatch(b'8', b"", Decrc),
        dispatch(b'8', b"#", Decaln),
        dispatch(b'=', b"", Deckpam),
        dispatch(b'>', b"", Deckpnm),
        dispatch(b'B', b"(", Scsg0Off),
        dispatch(b'B', b")", Scsg1Off),
        dispatch(b'D', b"", Ind),
        dispatch(b'E', b"", Nel),
        dispatch(b'H', b"", Hts),
        dispatch(b'M', b"", Ri),
        dispatch(b'\\', b"", St),
        dispatch(b'c', b"", Ris),
    ]
};
/// tmux `input_csi_table`, row for row.
pub(super) static CSI_TABLE: [DispatchEntry<CsiCommand>; 43] = {
    use CsiCommand::*;
    [
        dispatch(b'@', b"", Ich),
        dispatch(b'A', b"", Cuu),
        dispatch(b'B', b"", Cud),
        dispatch(b'C', b"", Cuf),
        dispatch(b'D', b"", Cub),
        dispatch(b'E', b"", Cnl),
        dispatch(b'F', b"", Cpl),
        dispatch(b'G', b"", Hpa),
        dispatch(b'H', b"", Cup),
        dispatch(b'J', b"", Ed),
        dispatch(b'K', b"", El),
        dispatch(b'L', b"", Il),
        dispatch(b'M', b"", Dl),
        dispatch(b'P', b"", Dch),
        dispatch(b'S', b"", Su),
        dispatch(b'S', b"?", SmGraphics),
        dispatch(b'T', b"", Sd),
        dispatch(b'X', b"", Ech),
        dispatch(b'Z', b"", Cbt),
        dispatch(b'`', b"", Hpa),
        dispatch(b'b', b"", Rep),
        dispatch(b'c', b"", Da),
        dispatch(b'c', b">", DaTwo),
        dispatch(b'd', b"", Vpa),
        dispatch(b'f', b"", Cup),
        dispatch(b'g', b"", Tbc),
        dispatch(b'h', b"", Sm),
        dispatch(b'h', b"?", SmPrivate),
        dispatch(b'l', b"", Rm),
        dispatch(b'l', b"?", RmPrivate),
        dispatch(b'm', b"", Sgr),
        dispatch(b'm', b">", ModSet),
        dispatch(b'n', b"", Dsr),
        dispatch(b'n', b">", ModOff),
        dispatch(b'n', b"?", DsrPrivate),
        dispatch(b'p', b"$", Query),
        dispatch(b'p', b"?$", QueryPrivate),
        dispatch(b'q', b" ", Decscusr),
        dispatch(b'q', b">", Xda),
        dispatch(b'r', b"", Decstbm),
        dispatch(b's', b"", Scp),
        dispatch(b't', b"", Winops),
        dispatch(b'u', b"", Rcp),
    ]
};

/// Where the parser is in an escape sequence (tmux's `input_state_*`).
///
/// It is kept between reads, so a sequence split across any number of them
/// continues where the previous read stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InputState {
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
    pub(super) fn name(self) -> &'static CStr {
        match self {
            Self::Ground => c"ground",
            Self::EscEnter => c"esc_enter",
            Self::EscIntermediate => c"esc_intermediate",
            Self::CsiEnter => c"csi_enter",
            Self::CsiParameter => c"csi_parameter",
            Self::CsiIntermediate => c"csi_intermediate",
            Self::CsiIgnore => c"csi_ignore",
            Self::DcsEnter => c"dcs_enter",
            Self::DcsParameter => c"dcs_parameter",
            Self::DcsIntermediate => c"dcs_intermediate",
            Self::DcsHandler => c"dcs_handler",
            Self::DcsEscape => c"dcs_escape",
            Self::DcsIgnore => c"dcs_ignore",
            Self::OscString => c"osc_string",
            Self::ApcString => c"apc_string",
            Self::RenameString => c"rename_string",
            Self::ConsumeSt => c"consume_st",
        }
    }

    /// The byte ranges the state handles, searched in order.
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

    /// Runs the handler for moving into the state (tmux `enter`).
    pub(super) fn enter(self, parser: &mut InputParser, writer: &mut ScreenWriter<'_>) {
        let core = writer.core();
        match self {
            Self::Ground => parser.ground(core),
            Self::EscEnter | Self::CsiEnter => parser.clear(core),
            Self::DcsEnter => parser.enter_string(core, "input_enter_dcs"),
            Self::OscString => parser.enter_string(core, "input_enter_osc"),
            Self::ApcString => parser.enter_string(core, "input_enter_apc"),
            // tmux enters the strings it ignores (SOS, PM) through the rename handler.
            Self::RenameString | Self::ConsumeSt => parser.enter_string(core, "input_enter_rename"),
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

    /// Runs the handler for leaving the state (tmux `exit`); only the string
    /// states act on what they collected.
    pub(super) fn exit(self, parser: &mut InputParser, writer: &mut ScreenWriter<'_>) {
        match self {
            Self::OscString => OscDispatch::new(parser).exit_osc(writer),
            Self::ApcString => ApcDispatch::new(parser).exit_apc(writer),
            Self::RenameString => ApcDispatch::new(parser).exit_rename(writer),
            _ => {}
        }
    }
}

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
    /// Runs the handler. tmux lets a handler return nonzero to stay in the
    /// current state, but none of its handlers does, so the transition always
    /// follows.
    pub(super) fn run(self, parser: &mut InputParser, writer: &mut ScreenWriter<'_>) {
        match self {
            Self::C0Dispatch => C0Dispatch::new(parser).c0_dispatch(writer),
            Self::Print => {
                parser
                    .text
                    .print(&mut parser.cell, writer, parser.current_byte);
                parser
                    .flags
                    .insert(InputFlags::LAST);
            }
            Self::TopBitSet => {
                parser
                    .flags
                    .remove(InputFlags::LAST);
                if parser
                    .text
                    .top_bit_set(
                        &mut parser
                            .cell
                            .cell,
                        writer,
                        parser.current_byte,
                    )
                {
                    parser
                        .flags
                        .insert(InputFlags::LAST);
                }
            }
            Self::Intermediate => parser.intermediate(),
            Self::Parameter => parser.parameter(),
            Self::EscDispatch => EscDispatch::new(parser).esc_dispatch(writer),
            Self::CsiDispatch => CsiDispatch::new(parser).csi_dispatch(writer),
            Self::CollectString => parser.input(writer.core()),
            Self::DcsDispatch => DcsDispatch::new(parser).dcs_dispatch(writer),
            Self::EndBel => parser.end_bel(),
        }
    }
}

/// What a byte in `first..=last` does: run `action`, then move to `next`.
#[derive(Clone, Copy)]
pub(super) struct InputTransition {
    pub(super) first: u8,
    pub(super) last: u8,
    pub(super) action: Option<InputAction>,
    pub(super) next: Option<InputState>,
}

impl InputTransition {
    #[inline]
    pub(super) fn handles(&self, byte: u8) -> bool {
        (self.first..=self.last).contains(&byte)
    }
}

/// tmux's transition tables, row for row; the `-1` row that ended each C
/// table is the end of the slice. Every table covers all 256 bytes.
mod transition_tables {
    use super::InputAction::*;
    use super::InputState::*;
    use super::{InputAction, InputState, InputTransition};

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

pub(super) struct InputDeadlineState {
    cleanup: Weak<CoreState>,
    owner: InputDeadlineOwner,
    ground_order: DeadlineDispatchOrder,
    ground_revision: std::cell::Cell<Option<DeadlineRevision>>,
    request_order: DeadlineDispatchOrder,
    request_revision: std::cell::Cell<Option<DeadlineRevision>>,
}

/// Keeps a role-owned parser registered until its pane, popup or mode releases it.
pub(crate) struct InputParserHandle {
    owner: InputDeadlineOwner,
    cleanup: Weak<CoreState>,
}

impl Drop for InputParserHandle {
    fn drop(&mut self) {
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            core.remove_input_context(self.owner);
        }
    }
}

impl InputParser {
    pub(super) fn request_id(&self, sequence: u64) -> InputRequestId {
        InputRequestId {
            owner: self
                .deadline_state()
                .owner,
            sequence,
        }
    }

    pub(super) fn first_request_id(&self) -> Option<InputRequestId> {
        let sequence = self
            .queue
            .front_sequence()?;
        Some(self.request_id(sequence))
    }

    fn check_request_owner(&self, id: InputRequestId) {
        assert_eq!(
            id.owner,
            self.deadline_state()
                .owner,
            "input request owner changed"
        );
    }

    pub(super) fn request(&self, id: InputRequestId) -> &InputRequest {
        self.check_request_owner(id);
        self.queue
            .request(id.sequence)
    }

    pub(super) fn request_mut(&mut self, id: InputRequestId) -> &mut InputRequest {
        self.check_request_owner(id);
        self.queue
            .request_mut(id.sequence)
    }

    pub(super) fn remove_request(&mut self, core: &CoreState, id: InputRequestId) -> InputRequest {
        self.check_request_owner(id);
        let request = self
            .queue
            .remove(id.sequence);
        if let Some(client_key) = request.client {
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client_key)
                    .expect("input request client missing");
                let client_requests = client.input_requests_mut();
                let index = client_requests
                    .iter()
                    .position(|candidate| *candidate == id)
                    .expect("input request missing from client");
                let _ = client_requests.remove(index);
            });
        }
        request
    }
}

impl InputParserHandle {
    pub(crate) fn owner(&self) -> InputDeadlineOwner {
        self.owner
    }

    /// A parser in the ground state, registered with `core` for its timers.
    pub(crate) fn new(core: &CoreState, owner: InputOwner) -> Self {
        let parser = Box::new(InputParser {
            owner,
            writer: WriterState::default(),
            cell: InputCell::default(),
            saved: SavedCursor::default(),
            string_buffer: InputStringBuffer::default(),
            input_end: InputTerminator::INPUT_END_ST,
            params: InputParams::default(),
            text: TextAssembler::default(),
            current_byte: 0,
            state: InputState::Ground,
            flags: InputFlags::empty(),
            queue: ReplyQueue::default(),
            deadline_state: None,
            since_ground: Buffer::new(),
        });
        let (owner, orders) = core.register_input_context(parser);
        core.with_input_parser(owner, |parser| {
            parser.deadline_state = Some(InputDeadlineState {
                cleanup: core.cleanup_token(),
                owner,
                ground_order: orders[0],
                ground_revision: std::cell::Cell::new(None),
                request_order: orders[1],
                request_revision: std::cell::Cell::new(None),
            });
            parser.reset_sequence(core);
        })
        .expect("new input parser is registered");
        Self {
            owner,
            cleanup: core.cleanup_token(),
        }
    }

    /// Creates a parser whose replies the caller collects instead of writing them to a pane.
    pub(crate) fn new_bytes(core: &CoreState, owner: InputOwner) -> Self {
        let parser = Self::new(core, owner);
        core.with_input_parser(parser.owner(), |parser| {
            parser
                .queue
                .capture()
        })
        .expect("new input parser is registered");
        parser
    }
}

impl Drop for InputParser {
    /// tmux `input_free`: the timers go first so none fires into a parser
    /// being torn down, then the outstanding requests and the pane's
    /// synchronized-output state.
    fn drop(&mut self) {
        // Registration can fail before the parser receives its deadline state.
        let Some(state) = &self.deadline_state else {
            return;
        };
        let Some(core) = state
            .cleanup
            .upgrade()
        else {
            return;
        };
        core.remove_deadline_owner(DeadlineOwner::Input(state.owner));
        while let Some(id) = self.first_request_id() {
            self.remove_request(&core, id);
        }
        if let Some(key) = self.pane_key() {
            screen_write_stop_sync(&core, key);
        }
    }
}

/// Dispatches a current input deadline while exclusively borrowing its registered parser.
pub(crate) fn input_handle_deadline(core: &CoreState, due: DueDeadline) {
    let DeadlineOwner::Input(owner) = due.owner else {
        return;
    };
    let _ = core.with_input_parser(owner, |parser| {
        let state = parser.deadline_state();
        let revision = match due.kind {
            DeadlineKind::InputGround => &state.ground_revision,
            DeadlineKind::InputRequest => &state.request_revision,
            _ => return,
        };
        if revision.get() != Some(due.revision) {
            return;
        }
        revision.set(None);
        match due.kind {
            DeadlineKind::InputGround => parser.ground_timer_expired(core),
            DeadlineKind::InputRequest => ReplyDispatch::new(core, parser).request_timer_expired(),
            _ => unreachable!("non-input deadline dispatched to input parser"),
        }
    });
}

impl InputParser {
    /// Reads a pane option, or its global window default for a paneless parser.
    pub(super) fn option_number(&self, core: &CoreState, name: &[u8]) -> i64 {
        let owner = match self.pane_key() {
            Some(pane) => OptionOwner::Pane(pane),
            None => OptionOwner::GlobalWindow,
        };
        option_number(core, owner, name)
    }

    /// The byte being handled, as C's `%c` logged it.
    #[inline]
    pub(super) fn current_byte_for_log(&self) -> LogBytes<'_> {
        LogBytes(::core::slice::from_ref(&self.current_byte))
    }

    /// Logs that `function` has no handling for the current byte.
    #[cold]
    pub(super) fn log_unknown(&self, function: &str) {
        crate::log_debug!("{function}: unknown '{}'", self.current_byte_for_log());
    }
}

/// `input-buffer-size` changed: the longest string a parser collects from now on.
pub fn input_set_buffer_size(core: &CoreState, buffer_size: usize) {
    let previous = core.input_buffer_size();
    crate::log_debug!("input_set_buffer_size: {previous} -> {buffer_size}");
    core.set_input_buffer_size(buffer_size);
}

#[cfg(test)]
mod tests {
    mod reply_terminators {
        use super::super::*;

        /// Given each string terminator, when a request is created, then replies keep ST and BEL bytes distinct.
        #[test]
        fn requests_default_to_st_and_terminators_keep_terminal_bytes() {
            assert_eq!(InputTerminator::INPUT_END_ST.terminator(), b"\x1B\\");
            assert_eq!(InputTerminator::INPUT_END_BEL.terminator(), b"\x07");
            for kind in [
                InputRequestKind::INPUT_REQUEST_PALETTE,
                InputRequestKind::INPUT_REQUEST_CLIPBOARD,
                InputRequestKind::INPUT_REQUEST_QUEUE,
            ] {
                let request = InputRequest::new(kind);
                assert!(request.request_type == kind);
                assert_eq!(
                    request
                        .end
                        .terminator(),
                    b"\x1B\\"
                );
                assert_eq!(request.is_queued(), kind == InputRequestKind::INPUT_REQUEST_QUEUE);
            }
        }
    }

    mod request_expiry {
        use super::super::*;

        /// Given each request kind at the cutoff, when expiry is queried, then the cutoff is strict and kind stays separate.
        #[test]
        fn cutoff_equality_is_not_expired_and_only_queue_requests_are_queued() {
            // Given
            let kinds = [
                InputRequestKind::INPUT_REQUEST_QUEUE,
                InputRequestKind::INPUT_REQUEST_PALETTE,
                InputRequestKind::INPUT_REQUEST_CLIPBOARD,
            ];
            for kind in kinds {
                let request = InputRequest::new(kind);
                let created_at = request.created_at;
                // When / Then
                let queued = kind == InputRequestKind::INPUT_REQUEST_QUEUE;
                assert!(!request.is_expired(created_at - 1), "before cutoff");
                assert!(!request.is_expired(created_at), "equal cutoff");
                assert!(request.is_expired(created_at + 1), "after cutoff");
                assert_eq!(request.is_queued(), queued, "request kind changed");
            }
        }
    }

    mod dispatch_selection {
        use super::super::*;

        /// Given equal final bytes, when intermediates differ, then dispatch selects only an exact row.
        #[test]
        fn intermediates_distinguish_commands_with_the_same_final_byte() {
            // Given
            let cases = [(b"".as_slice(), Some(CsiCommand::Da)), (b">", Some(CsiCommand::DaTwo)), (b"?", None)];

            for (intermediates, expected) in cases {
                // When
                let command = dispatch_lookup(&CSI_TABLE, b'c', intermediates);

                // Then
                assert_eq!(command, expected, "wrong dispatch for intermediates {intermediates:?}");
            }
        }
    }

    mod parser_snapshot {
        //! What the parser does with a fixed corpus of byte streams, fed whole, one
        //! byte at a time and at other chunk boundaries.
        //!
        //! Every observable result (screen cells, line marks, cursor, modes, palette,
        //! replies, the bytes kept since ground and the state the stream ends in) is
        //! rendered into one transcript whose hash is pinned. The hash was recorded
        //! from the C-shaped `input_ctx` before its representation changed, so
        //! the parser keeps exactly that behaviour, including where over-long
        //! parameters and strings stop being accepted.

        use std::cell::RefCell;
        use std::fmt::Write as _;
        use std::rc::Rc;

        use crate::app::core::CoreState;
        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::OptionDef;
        use crate::terminal::colour::{Colour, ColourPalette};
        use crate::terminal::grid::Cell;
        use crate::terminal::screen::Screen;

        use super::super::{
            INPUT_BUF_DEFAULT_SIZE, InputOwner, InputParser, InputParserHandle, input_parse_screen,
            input_set_buffer_size,
        };

        /// The FNV-1a hash of the transcript the C-shaped parser produced under the UTF-8 `LC_CTYPE` tmux selects.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 12_376_553_167_427_386_749;

        /// Set to a file path to keep the transcript for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_INPUT_SNAPSHOT_TRANSCRIPT";

        struct Case {
            name: &'static str,
            bytes: Vec<u8>,
            /// `input-buffer-size` while the case runs.
            buffer_size: usize,
        }

        fn case(name: &'static str, bytes: &[u8]) -> Case {
            Case {
                name,
                bytes: bytes.to_vec(),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            }
        }

        /// An OSC 4 setting palette entry `index` whose payload is exactly
        /// `length` bytes, padded with leading zeros on the index.
        fn osc4_of_length(index: u8, length: usize) -> Vec<u8> {
            let tail = format!("{index};#0a0b0c");
            let mut payload = b"4;".to_vec();
            payload.resize(length - tail.len(), b'0');
            payload.extend_from_slice(tail.as_bytes());
            assert_eq!(payload.len(), length);
            [&b"\x1b]"[..], &payload, b"\x07"].concat()
        }

        fn corpus() -> Vec<Case> {
            let mut cases = vec![
                case("plain", b"hello world\r\nline two\n\ttab\x08X\r\n"),
                case(
                    "scroll into history",
                    b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\nabcdefghijklmnopqrstuvwxyz0123",
                ),
                case(
                    "utf8",
                    "\u{e9}\u{4e2d}\u{6587}\u{1f600}e\u{301}x\u{200d}y".as_bytes(),
                ),
                case("utf8 wide at margin", "0123456789012345678\u{4e2d}z".as_bytes()),
                case("utf8 invalid", b"a\xffb\xc3(c\xe4\xb8d\xf0\x9f\x98e\x80f\xed\xa0\x80g"),
                case("utf8 truncated at end", b"ok\xf0\x9f\x98"),
                case(
                    "csi cursor",
                    b"\x1b[2;5H*\x1b[A\x1b[3C#\x1b[B\x1b[2D%\x1b[E&\x1b[F'\x1b[4G(\x1b[3d)\x1b[5`+",
                ),
                case(
                    "csi erase and edit",
                    b"abcdefghij\r\nklmnopqrst\x1b[1;4H\x1b[2@\x1b[P\x1b[2X\x1b[2;3H\x1b[K\x1b[1;8H\x1b[1K\x1b[L\x1b[M\x1b[J",
                ),
                case(
                    "csi scroll region and origin",
                    b"\x1b[2;4r\x1b[?6h\x1b[1;1H@\x1b[10;1H!\x1b[?6l\x1b[r\x1b[2S\x1b[T\x1b[5;1H\x1bM\x1bD\x1bE",
                ),
                case("csi repeat", "x\x1b[5b\r\n\u{4e2d}\x1b[3b\r\n\x1b[1mq\x1b[0m\x1b[2b".as_bytes()),
                case("tab stops", b"\x1b[3g\x1b[1;5H\x1bH\x1b[1;1H\ta\x1b[1;5H\x1b[0g\x1b[1;1H\tb\t\tc"),
                case(
                    "private modes",
                    b"\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?25l\x1b[?7l\x1b[?1h\x1b[?12h\x1b[?2031h\x1b[?1004h\x1b[4h",
                ),
                case("alternate screen", b"main\x1b[?1049halt\x1b[2;2Hx\x1b[?1049lback\x1b[?47hA\x1b[?47l"),
                case(
                    "sgr",
                    b"\x1b[1;4;31;42mA\x1b[38;5;196mB\x1b[48;2;1;2;3mC\x1b[4:3mD\x1b[38:2::10:20:30mE\x1b[58:5:9mF\x1b[0mG\x1b[;1;;mH\x1b[2;3;5;7;8;9;53;21mI\x1b[22;23;24;25;27;28;29;55;39;49;59mJ\x1b[91;102mK\x1b[mL",
                ),
                case(
                    "sgr colon edge cases",
                    b"\x1b[4:mA\x1b[4:1:2mB\x1b[38:5mC\x1b[38:2:1:2mD\x1b[48:2:0:1:2:3mE\x1b[1:2:3:4:5:6:7:8:9mF\x1b[38:x:1mG\x1b[38:2:9999999999:1:1mH",
                ),
                case(
                    "sgr numeric edge cases",
                    b"\x1b[2147483647mA\x1b[2147483648mB\x1b[38;5mC\x1b[38;2;1;2mD\x1b[48;5;300mE\x1b[38;2;256;0;0mF",
                ),
                case(
                    "replies",
                    b"\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?6n\x1b[?2004$p\x1b[4$p\x1b[?1049$p\x1b[18t\x1b[19t\x1b[>q\x1b[>0q\x1b[14t\x1b[?996n",
                ),
                case(
                    "extended keys and cursor style",
                    b"\x1b[>4;2m\x1b[>4;1m\x1b[>4n\x1b[>4;0m\x1b[3 q\x1b[0 q\x1b[?12$p\x1b[22;0t\x1b[23;0t",
                ),
                case(
                    "intermediates and private markers",
                    b"\x1b[>1;2c\x1b[=5c\x1b[1;2;3!pA\x1b[ !\"#mB\x1b[?1$pC\x1b[1<2mD\x1b[1 =mE",
                ),
                case(
                    "esc sequences",
                    b"ab\x1b7\x1b[3;3HX\x1b8Y\x1b(0lqkx\x1b(B\x1b)0\x0elqk\x0f\x1b=\x1b>\x1b%G\x1b !\"#0Z",
                ),
                case("decaln and ris", b"\x1b#8\x1b[2;2Hq\x1b[1;31m\x1b]4;1;red\x07\x1bcAfter"),
                case(
                    "osc titles and paths",
                    b"\x1b]0;title\x07\x1b]2;t2\x1b\\\x1b]7;file:///tmp\x07\x1b]abc\x07\x1b]999;x\x07\x1b];x\x07\x1b]0\x07",
                ),
                case(
                    "osc palette",
                    b"\x1b]4;1;red;2;#00ff00\x07\x1b]4;1;?\x07\x1b]4;3;?\x1b\\\x1b]4;256;red\x07\x1b]4;x\x07\x1b]104;2\x07\x1b]4;5;blue\x07\x1b]104\x07\x1b]4;6;#123456\x07",
                ),
                case(
                    "osc colours",
                    b"\x1b]10;#112233\x07\x1b]11;rgb:44/55/66\x1b\\\x1b]10;?\x07\x1b]12;blue\x07\x1b]12;?\x07\x1b]10;bogus\x07\x1b]110\x07\x1b]111;\x07\x1b]112\x07",
                ),
                case(
                    "osc hyperlinks",
                    b"\x1b]8;id=x;http://a\x07link\x1b]8;;\x07plain\x1b]8;;http://b\x1b\\anon\x1b]8;;\x1b\\\x1b]8;id=1:id=2;u\x07bad\x1b]8;nosemicolon\x07",
                ),
                case(
                    "osc clipboard and progress",
                    b"\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07\x1b]52;;\x07\x1b]9;4;1;50\x07\x1b]9;4;3\x07\x1b]9;4;1;101\x07\x1b]9;4\x07",
                ),
                case(
                    "osc 133 marks",
                    b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\x1b]133;C\x07\r\nout\r\n\x1b]133;D;1\x07\x1b]133;P;k=s\x07> \x1b]133;D;x=1\x07\x1b]133;D;300\x07",
                ),
                case(
                    "dcs",
                    b"\x1bP$qm\x1b\\\x1b[2 q\x1bP$q q\x1b\\\x1bPtmux;\x1b\x1b[1m\x1b\\\x1bP1;2|data\x1b\\\x1bP:x\x1b\\\x1bP$q\x00 q\x1b\\\x1bP1;2;3;4$q q\x1b\\z",
                ),
                case(
                    "apc sos pm rename",
                    b"\x1b_apc title\x1b\\\x1bknewname\x1b\\\x1bXsos\x1b\\\x1b^pm\x1b\\\x1b_x\x07y\x1b\\z",
                ),
                case(
                    "c0 controls",
                    b"A\x00B\x01C\x05D\x07E\x0bF\x0cG\x0eH\x0fI\x7fJ\x1cK\x1fL\r\n",
                ),
                case(
                    "can and sub abort",
                    b"\x1b[1;2\x18X\x1b]0;x\x1aY\x1bP$q\x18Z\x1b[?\x1a\x1b(\x18W\x1b\x1b[1mV",
                ),
                case("c1 bytes", b"\x9b1mA\xc2\x9b1mB\x901C\x9d0;t\x9cD"),
                case("escape inside strings", b"\x1b]0;a\x1b[1mB\x1bP$q\x1b[2mC\x1b_x\x1bD\x1b\x1b"),
                case("truncated csi", b"abc\x1b[12"),
                case("truncated osc", b"\x1b]0;unterminated title"),
                case("truncated dcs", b"\x1bP1$qdata"),
                case("truncated escape", b"x\x1b"),
                case("csi ignore", b"\x1b[1;2<3mA\x1b[1 1mB\x1b[1:2:3:4mC\x1b[:mD"),
            ];

            // Parameter lists and parameter bytes at and past their bounds.
            let params = |count: usize| {
                let mut bytes = b"\x1b[".to_vec();
                bytes.extend(std::iter::repeat_n(&b"1;"[..], count - 1).flatten());
                bytes.extend_from_slice(b"4mU\x1b[0m");
                bytes
            };
            cases.push(Case {
                name: "23 parameters",
                bytes: params(23),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            cases.push(Case {
                name: "24 parameters",
                bytes: params(24),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            let digits = |count: usize| {
                let mut bytes = b"\x1b[".to_vec();
                bytes.resize(2 + count - 1, b'0');
                bytes.extend_from_slice(b"1mP\x1b[0m");
                bytes
            };
            for (name, count) in [("63 parameter bytes", 63), ("64 parameter bytes", 64)] {
                cases.push(Case {
                    name,
                    bytes: digits(count),
                    buffer_size: INPUT_BUF_DEFAULT_SIZE,
                });
            }

            // Strings at and past the space `input-buffer-size` allows: the space
            // doubles from 32, so a limit of 100 accepts 63 bytes and one of 20
            // still accepts the 31 the first allocation holds.
            for (name, buffer_size, length) in [
                ("osc at a 100 byte limit", 100, 63),
                ("osc past a 100 byte limit", 100, 64),
                ("osc at a 20 byte limit", 20, 31),
                ("osc past a 20 byte limit", 20, 32),
            ] {
                let mut bytes = osc4_of_length(1, length);
                bytes.extend_from_slice(b"\x1b]4;2;?\x07");
                cases.push(Case {
                    name,
                    bytes,
                    buffer_size,
                });
            }
            let mut long_dcs = b"\x1bP$q q".to_vec();
            long_dcs.resize(long_dcs.len() + 40, b' ');
            long_dcs.extend_from_slice(b"\x1b\\");
            cases.push(Case {
                name: "dcs past a 20 byte limit",
                bytes: long_dcs.clone(),
                buffer_size: 20,
            });
            cases.push(Case {
                name: "dcs within the default limit",
                bytes: long_dcs,
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            // A long string grows the buffer; the next one after ground starts
            // from the initial space again.
            let mut regrow = osc4_of_length(1, 60);
            regrow.extend_from_slice(&osc4_of_length(2, 64));
            cases.push(Case {
                name: "string space after ground",
                bytes: regrow,
                buffer_size: 100,
            });
            cases
        }

        /// How a case's bytes are handed to the parser.
        #[derive(Clone, Copy)]
        enum Split {
            Whole,
            Every(usize),
            /// Chunk lengths from a fixed pseudo-random sequence.
            Seeded(u64),
        }

        impl Split {
            fn label(self) -> String {
                match self {
                    Split::Whole => "whole".to_owned(),
                    Split::Every(size) => format!("every {size}"),
                    Split::Seeded(seed) => format!("seeded {seed}"),
                }
            }

            fn chunks(self, bytes: &[u8]) -> Vec<&[u8]> {
                match self {
                    Split::Whole => vec![bytes],
                    Split::Every(size) => bytes
                        .chunks(size)
                        .collect(),
                    Split::Seeded(mut seed) => {
                        let mut chunks = Vec::new();
                        let mut rest = bytes;
                        while !rest.is_empty() {
                            // Modular LCG step; the multiplier is odd, so it wraps.
                            seed = seed
                                .wrapping_mul(6_364_136_223_846_793_005)
                                .wrapping_add(1_442_695_040_888_963_407);
                            let length = 1 + (seed >> 33) as usize % 9;
                            let (chunk, tail) = rest.split_at(length.min(rest.len()));
                            chunks.push(chunk);
                            rest = tail;
                        }
                        chunks
                    }
                }
            }
        }

        const SPLITS: [Split; 6] = [
            Split::Whole,
            Split::Every(1),
            Split::Every(2),
            Split::Every(7),
            Split::Seeded(1),
            Split::Seeded(0x5eed),
        ];

        fn escaped(bytes: &[u8]) -> String {
            bytes
                .iter()
                .flat_map(|byte| std::ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        /// The state the parser is in, by its tmux name.
        fn state_name(parser: &InputParser) -> String {
            parser
                .state
                .name()
                .to_string_lossy()
                .into_owned()
        }

        fn render_cell(out: &mut String, cell: &Cell) {
            let _ = write!(
                out,
                "[{} a{:x} f{:x} {:?} {:?} {:?} {:?}]",
                escaped(
                    cell.character
                        .as_bytes()
                ),
                cell.attributes
                    .bits(),
                cell.flags
                    .bits(),
                cell.foreground,
                cell.background,
                cell.underline_colour,
                cell.link
                    .map(u32::from),
            );
        }

        fn render_screen(out: &mut String, screen: &mut Screen, palette: &ColourPalette) {
            let cursor = screen.cursor();
            let (upper, lower) = screen.scroll_region();
            let _ = writeln!(
                out,
                "cursor {},{} mode {:#x} style {:?} colour {:?} region {}-{}",
                cursor.x,
                cursor.y,
                screen
                    .mode()
                    .bits(),
                screen.cursor_style(),
                screen.cursor_colour(),
                upper,
                lower,
            );
            let progress = screen.progress_bar();
            let _ = writeln!(
                out,
                "title {} path {:?} progress {} {} tabs {:?}",
                escaped(screen.title()),
                screen.path(),
                progress
                    .state
                    .osc_parameter(),
                progress.progress,
                screen.tab_stops(),
            );
            let _ = writeln!(
                out,
                "palette fg {:?} bg {:?} entries {:?}",
                palette.foreground(),
                palette.background(),
                (0..=255u8)
                    .filter_map(|index| palette
                        .get(Colour::Palette(index))
                        .map(|colour| (index, colour)))
                    .collect::<Vec<_>>(),
            );
            let grid = screen.grid();
            let lines = grid.history_size() + grid.height();
            for y in 0..lines {
                let line = grid.line(y);
                let marks = line.marks();
                let _ = write!(
                    out,
                    "{y:2} f{:x} m{},{},{},{},{} ",
                    line.flags()
                        .bits(),
                    marks.prompt_column,
                    marks.command_column,
                    marks.output_start_column,
                    marks.output_end_column,
                    marks.exit_status,
                );
                for x in 0..grid.width() {
                    let cell = grid.cell(x, y);
                    render_cell(out, &cell);
                }
                out.push('\n');
            }
        }

        /// Runs one case with one split and renders everything it changed.
        fn run(core: &CoreState, case: &Case, split: Split) -> String {
            input_set_buffer_size(core, case.buffer_size);
            let mut screen = Screen::default();
            screen.init(core, 20, 5, 10);
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let handle = InputParserHandle::new_bytes(
                core,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                    client: None,
                },
            );

            let mut out = core
                .with_input_parser(handle.owner(), |parser| {
                    let mut replies = Vec::new();
                    for chunk in split.chunks(&case.bytes) {
                        input_parse_screen(
                            core,
                            parser,
                            &mut screen,
                            None,
                            crate::terminal::screen_write::WriterTarget::Detached,
                            chunk,
                        );
                        replies.extend(parser.take_replies());
                    }
                    let mut out = String::new();
                    let _ = writeln!(
                        out,
                        "state {} pending {} replies {}",
                        state_name(parser),
                        escaped(parser.pending()),
                        escaped(&replies)
                    );
                    out
                })
                .unwrap();
            render_screen(&mut out, &mut screen, &palette.borrow());

            drop(handle);
            screen.free();
            input_set_buffer_size(core, INPUT_BUF_DEFAULT_SIZE);
            out
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        /// The process-wide options the parser reads, set for the corpus.
        fn install_options(core: &CoreState) {
            for (name, value) in
                [(c"extended-keys", None), (c"get-clipboard", None), (c"set-clipboard", Some(2))]
            {
                {
                    let mut global_options = core
                        .global_options()
                        .borrow_mut();
                    let definition = OptionDef::find(name.to_bytes()).expect("input option is in the schema");
                    global_options.set_default(core, definition);
                }
                if let Some(value) = value {
                    let options = core.global_options();
                    options
                        .borrow_mut()
                        .set_number(name.to_bytes(), value);
                }
            }
            for (name, value) in [(c"cursor-style", None), (c"allow-passthrough", Some(1))] {
                {
                    let mut global_window_options = core
                        .global_window_options()
                        .borrow_mut();
                    let definition = OptionDef::find(name.to_bytes()).expect("input option is in the schema");
                    global_window_options.set_default(core, definition);
                }
                if let Some(value) = value {
                    let options = core.global_window_options();
                    options
                        .borrow_mut()
                        .set_number(name.to_bytes(), value);
                }
            }
        }

        #[test]
        fn corpus_transcript_matches_the_c_shaped_parser_for_every_split() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let options = MessageLog::new(1000);
            let core = options.core();
            install_options(core);

            let mut transcript = String::new();
            for case in corpus() {
                let whole = run(core, &case, Split::Whole);
                let _ = write!(transcript, "== {} ==\n{whole}", case.name);
                for split in &SPLITS[1..] {
                    let result = run(core, &case, *split);
                    if result == whole {
                        let _ = writeln!(transcript, "{}: same", split.label());
                    } else {
                        let _ = write!(transcript, "{}: differs\n{result}", split.label());
                    }
                }
            }

            if let Some(path) = std::env::var_os(TRANSCRIPT_ENV) {
                std::fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "parser transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }
    }
    mod deadline_tests {
        use super::super::*;

        /// Given a live parser, when each deadline is rearmed, then its stored revision matches only the new timer.
        #[test]
        fn rearming_stores_the_current_revision() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let context = InputParserHandle::new(&core, InputOwner::default());
            let owner = context.owner();
            let now = Instant::now();
            for kind in [DeadlineKind::InputGround, DeadlineKind::InputRequest] {
                // When
                let (previous, current) = core
                    .with_input_parser(owner, |parser| {
                        let state = parser.deadline_state();
                        let revision = match kind {
                            DeadlineKind::InputGround => &state.ground_revision,
                            DeadlineKind::InputRequest => &state.request_revision,
                            _ => unreachable!(),
                        };
                        parser.arm_deadline(&core, kind, now);
                        let previous = revision
                            .get()
                            .unwrap();
                        parser.arm_deadline(&core, kind, now + Duration::from_secs(1));
                        (
                            previous,
                            revision
                                .get()
                                .unwrap(),
                        )
                    })
                    .unwrap();

                // Then
                assert_ne!(previous, current, "revision unchanged for {kind:?}");
                assert_eq!(core.pop_due(now, core.deadline_revision_cutoff()), None, "old timer remained due");
                let due = core
                    .pop_due(now + Duration::from_secs(1), core.deadline_revision_cutoff())
                    .expect("rearmed parser deadline was not due");
                assert_eq!(due.owner, DeadlineOwner::Input(owner), "wrong parser owner");
                assert_eq!(due.kind, kind, "wrong parser deadline kind");
                assert_eq!(due.revision, current, "stored revision differs from dispatched revision");
            }
        }

        #[test]
        fn parser_deadlines_rearm_cancel_and_drop_immediately() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let context = InputParserHandle::new(&core, InputOwner::default());
            let input_owner = context.owner();
            let owner = DeadlineOwner::Input(input_owner);

            core.with_input_parser(input_owner, |parser| {
                parser.arm_deadline(&core, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
            })
            .unwrap();
            assert_eq!(core.with_input_parser(input_owner, |_| ()), Some(()));
            assert!(core.is_armed(owner, DeadlineKind::InputGround));

            core.with_input_parser(input_owner, |parser| {
                parser.arm_deadline(&core, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(6));
            })
            .unwrap();
            assert!(core.is_armed(owner, DeadlineKind::InputGround));

            core.with_input_parser(input_owner, |parser| {
                parser.cancel_deadline(&core, DeadlineKind::InputGround)
            })
            .unwrap();
            assert!(!core.is_armed(owner, DeadlineKind::InputGround));

            core.with_input_parser(input_owner, |parser| {
                parser.arm_deadline(&core, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
                parser.arm_deadline(
                    &core,
                    DeadlineKind::InputRequest,
                    Instant::now() + Duration::from_micros(100_000),
                );
            })
            .unwrap();
            assert!(core.is_armed(owner, DeadlineKind::InputGround));
            assert!(core.is_armed(owner, DeadlineKind::InputRequest));

            drop(context);
            assert_eq!(core.with_input_parser(input_owner, |_| ()), None);
            assert!(!core.is_armed(owner, DeadlineKind::InputGround));
            assert!(!core.is_armed(owner, DeadlineKind::InputRequest));
            drop(entered);
        }

        #[test]
        fn pane_popup_and_copy_parsers_have_distinct_owners_and_orders() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let pane = InputParserHandle::new(&core, InputOwner::default());
            let popup = InputParserHandle::new(&core, InputOwner::default());
            let copy = InputParserHandle::new(&core, InputOwner::default());
            let orders = |owner| {
                core.with_input_parser(owner, |parser| {
                    let state = parser.deadline_state();
                    (state.ground_order, state.request_order)
                })
                .unwrap()
            };
            let pane_orders = orders(pane.owner());
            let popup_orders = orders(popup.owner());
            let copy_orders = orders(copy.owner());

            assert_ne!(pane.owner(), popup.owner());
            assert_ne!(pane.owner(), copy.owner());
            assert_ne!(popup.owner(), copy.owner());
            assert_ne!(pane_orders.0, popup_orders.0);
            assert_ne!(popup_orders.0, copy_orders.0);
            assert_ne!(pane_orders.1, popup_orders.1);
            assert_ne!(popup_orders.1, copy_orders.1);
            let owners = [pane.owner(), popup.owner(), copy.owner()];
            for owner in owners {
                assert_eq!(core.with_input_parser(owner, |_| ()), Some(()));
            }

            drop(pane);
            drop(popup);
            drop(copy);
            for owner in owners {
                assert_eq!(core.with_input_parser(owner, |_| ()), None);
            }
            drop(entered);
        }

        /// Given an unfinished OSC string, when its deadline expires, then the parser returns to ground.
        #[test]
        fn partial_sequence_timeout_resets_the_live_parser() {
            // Given
            use crate::terminal::input::test_support::ReplyFixture;
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1b]0;partial");
            let core = fixture.core();
            assert_ne!(fixture.with_parser(|_, parser| parser.state), InputState::Ground);
            let owner = DeadlineOwner::Input(
                fixture
                    .context
                    .owner(),
            );
            assert!(core.is_armed(owner, DeadlineKind::InputGround));

            // When
            let due = core
                .pop_due(Instant::now() + Duration::from_secs(6), core.deadline_revision_cutoff())
                .expect("ground deadline was not due");
            input_handle_deadline(core, due);

            // Then
            assert_eq!(fixture.with_parser(|_, parser| parser.state), InputState::Ground);
            assert!(!core.is_armed(owner, DeadlineKind::InputGround), "ground timeout remained armed");
            drop(fixture);
            drop(entered);
        }

        /// Given a parser removed after its deadline was queued, when dispatched, then the stale deadline is ignored.
        #[test]
        fn stale_deadline_cannot_reach_a_freed_parser() {
            // Given
            use crate::terminal::input::test_support::PaneFixture;
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let owner = core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                pane.input_parser_owner()
                    .unwrap()
            });
            core.with_input_parser(owner, |parser| {
                parser.arm_deadline(core, DeadlineKind::InputGround, Instant::now())
            });
            let due = core
                .pop_due(Instant::now() + Duration::from_secs(1), core.deadline_revision_cutoff())
                .expect("ground deadline was not due");
            let context = core.with_registry_mut(|registry| {
                registry
                    .pane_mut(fixture.pane())
                    .unwrap()
                    .take_input_parser()
            });
            drop(context);

            // When
            input_handle_deadline(core, due);

            // Then
            assert_eq!(core.with_input_parser(owner, |_| ()), None);
            assert!(!core.is_armed(DeadlineOwner::Input(owner), DeadlineKind::InputGround));
            drop(fixture);
            drop(entered);
        }
    }
}
