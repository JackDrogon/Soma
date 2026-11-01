//! One persistent tmux `input_ctx` parser, its resource ownership and ordered reply/deadline lifecycle.

use core::slice;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::{DeadlineOwner, InputDeadlineOwner};
use soma_deadline::deadline_state::DueDeadline;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::model_key::PaneKey;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::{fatalx, log_debug};
use soma_runtime::buffer::Buffer;
use soma_runtime::deadlines::{DeadlineDispatchOrder, DeadlineRevision};
use tokio::time::{Duration, Instant};

use super::input_cell::InputCell;
use super::input_modes::InputModes;
use super::input_request::{InputRequest, InputRequestId};
use super::input_state::{CsiDispatch, InputAction, InputState, InputTransition};
use super::input_terminator::InputTerminator;
use super::reply_dispatch::ReplyDispatch;
use crate::emulator_state::EmulatorState;
use crate::input::input_string_buffer::InputStringBuffer;
use crate::input::params::InputParams;
use crate::input::reply_queue::ReplyQueue;
use crate::input::sgr::apply_sgr;
use crate::input::text_assembler::TextAssembler;
use crate::input_borrow::InputBorrow;
use crate::input_effects::InputEffects;
use crate::pane_facts::PaneFacts;
use crate::screen::screen::ScreenMode;
use crate::screen_write::screen_writer::{ScreenWriter, WriterState};

/// Selects the registered pane or shared screen resources used by one parser.
/// Pane keys borrow registry identity; screen parsers may share a palette without owning a pane.
pub enum InputOwner {
    /// Uses a registered pane's screens and presentation state.
    Pane(PaneKey),
    /// Parses into a standalone screen without a pane's presentation callbacks.
    Screen {
        /// Optional shared palette for colour changes on the standalone screen.
        palette: Option<Rc<RefCell<ColourPalette>>>,
    },
}

impl Default for InputOwner {
    /// Selects a detached screen without a palette or terminal client.
    fn default() -> Self {
        Self::Screen {
            palette: None,
        }
    }
}

bitflags::bitflags! {
    /// Persistent tmux `INPUT_*` flags for bounded-sequence rejection and REP eligibility.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct InputFlags: u8 {
        /// The sequence outgrew a bound and is dropped when it ends.
        const DISCARD = 0x1;
        /// The last byte printed a character that `REP` may repeat.
        const LAST = 0x2;
    }
}

/// Registration identity and revisions for one parser's ground and request deadlines.
/// Stable orders preserve dispatch ordering; the registration lease owns explicit retirement.
pub(super) struct InputDeadlineState {
    owner: InputDeadlineOwner,
    ground_order: DeadlineDispatchOrder,
    ground_revision: Cell<Option<DeadlineRevision>>,
    request_order: DeadlineDispatchOrder,
    request_revision: Cell<Option<DeadlineRevision>>,
}

impl InputDeadlineState {
    /// Creates the deadline identity and revision slots for one registered parser.
    pub(crate) fn new(
        owner: InputDeadlineOwner,
        ground_order: DeadlineDispatchOrder,
        ground_revision: Cell<Option<DeadlineRevision>>,
        request_order: DeadlineDispatchOrder,
        request_revision: Cell<Option<DeadlineRevision>>,
    ) -> Self {
        Self {
            owner,
            ground_order,
            ground_revision,
            request_order,
            request_revision,
        }
    }
}

/// Owned DECSC snapshot of cell, cursor and mode, mirroring tmux's `old_cell/cx/cy/mode`.
/// DECRC restores only the origin-mode bit alongside the cell and cursor coordinates.
#[derive(Clone, Copy, Default)]
pub(super) struct SavedCursor {
    pub cell: InputCell,
    pub cursor_x: u32,
    pub cursor_y: u32,
    pub mode: ScreenMode,
}

/// A synchronous pane-input boundary that must complete before parsing can continue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suspend {
    /// Requires the server to repair pane layout and refresh facts before resuming the sequence.
    AlternateScreen {
        /// Whether the parser has switched into, rather than out of, the alternate screen.
        on: bool,
    },
}

/// The escape-sequence parser for one pane or copy-mode screen (tmux
/// `struct input_ctx`).
///
/// Everything a sequence needs across reads lives here: the state, the
/// collected intermediates, parameters and string, and an unfinished UTF-8
/// character, so input may be split at any byte. Each collection keeps
/// tmux's bound and marks the sequence for discard rather than growing past it.
///
/// Stored in the emulator registry until its owner releases an [`InputParserHandle`](super::InputParserHandle).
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
    /// Next private-mode parameter and operation, retained across alternate-screen layout repair.
    pending_modes: Option<(usize, bool)>,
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
    /// Creates an unregistered ground-state parser with empty collectors and replies.
    pub(crate) fn new(owner: InputOwner) -> Self {
        Self {
            owner,
            writer: WriterState::default(),
            cell: InputCell::default(),
            saved: SavedCursor::default(),
            string_buffer: InputStringBuffer::default(),
            input_end: InputTerminator::INPUT_END_ST,
            params: InputParams::default(),
            pending_modes: None,
            text: TextAssembler::default(),
            current_byte: 0,
            state: InputState::Ground,
            flags: InputFlags::empty(),
            queue: ReplyQueue::default(),
            deadline_state: None,
            since_ground: Buffer::new(),
        }
    }

    /// Returns the current cell and character-set selection.
    pub(crate) fn cell(&self) -> InputCell {
        self.cell
    }

    /// Mutably borrows the current cell and character-set selection.
    pub(crate) fn cell_mut(&mut self) -> &mut InputCell {
        &mut self.cell
    }

    /// Borrows the collected string without copying its payload.
    pub(crate) fn string_buffer(&self) -> &InputStringBuffer {
        &self.string_buffer
    }

    /// Borrows the current sequence parameters and intermediates.
    pub(crate) fn params(&self) -> &InputParams {
        &self.params
    }

    /// Mutably borrows the sequence parameter collector.
    pub(crate) fn params_mut(&mut self) -> &mut InputParams {
        &mut self.params
    }

    /// Borrows the pending and last complete text characters.
    pub(crate) fn text(&self) -> &TextAssembler {
        &self.text
    }

    /// Returns the persistent parser state.
    pub(crate) fn state(&self) -> InputState {
        self.state
    }

    /// Assigns parser state without running exit or entry handlers.
    pub(crate) fn set_state_without_handlers(&mut self, state: InputState) {
        self.state = state;
    }

    /// Returns sequence-discard and last-character flags.
    pub(super) fn flags(&self) -> InputFlags {
        self.flags
    }

    /// Mutably borrows sequence-discard and last-character flags.
    pub(super) fn flags_mut(&mut self) -> &mut InputFlags {
        &mut self.flags
    }

    /// Replaces sequence-discard and last-character flags.
    pub(super) fn set_flags(&mut self, flags: InputFlags) {
        self.flags = flags;
    }

    /// Borrows the ordered requests and captured replies.
    pub(crate) fn queue(&self) -> &ReplyQueue {
        &self.queue
    }

    /// Mutably borrows the ordered requests and captured replies.
    pub(crate) fn queue_mut(&mut self) -> &mut ReplyQueue {
        &mut self.queue
    }

    /// Replaces the deadline identity installed during parser registration.
    pub(super) fn set_deadline_state(&mut self, state: Option<InputDeadlineState>) {
        self.deadline_state = state;
    }

    /// Prints the current byte with the parser's character-set selection.
    pub(crate) fn print_current_byte(&mut self, writer: &mut ScreenWriter<'_>) {
        self.text
            .print(&mut self.cell, writer, self.current_byte);
    }

    /// Assembles the current high-bit byte, returning whether a character was printed.
    pub(crate) fn top_bit_set_current_byte(&mut self, writer: &mut ScreenWriter<'_>) -> bool {
        self.text
            .top_bit_set(
                &mut self
                    .cell
                    .cell,
                writer,
                self.current_byte,
            )
    }

    /// Ends pending UTF-8 assembly using the parser's current cell.
    pub(crate) fn stop_utf8(&mut self, writer: &mut ScreenWriter<'_>) {
        self.text
            .stop_utf8(
                &mut self
                    .cell
                    .cell,
                writer,
            );
    }

    /// Applies the collected SGR parameters to the parser's current cell.
    pub(crate) fn apply_sgr(&mut self) {
        apply_sgr(
            &mut self
                .cell
                .cell,
            self.params
                .as_slice(),
            GRID_DEFAULT_CELL,
        );
    }

    /// Borrows reusable writer buffers for the next input batch.
    pub(crate) fn writer_mut(&mut self) -> &mut WriterState {
        &mut self.writer
    }

    /// Retains the writer state after a completed input batch.
    pub(crate) fn set_writer(&mut self, writer: WriterState) {
        self.writer = writer;
    }

    /// Returns the terminator selected for replies to the current string.
    pub(crate) fn input_end(&self) -> InputTerminator {
        self.input_end
    }

    /// Retains the next private-mode operation across a synchronous suspension.
    pub(crate) fn set_pending_modes(&mut self, pending_modes: Option<(usize, bool)>) {
        self.pending_modes = pending_modes;
    }

    /// Returns the byte currently being dispatched.
    pub(crate) fn current_byte(&self) -> u8 {
        self.current_byte
    }

    /// Applies one synchronous change while borrowing the owner's palette exclusively.
    /// The closure receives `None` if the pane is gone or a screen has no palette;
    /// it must not re-enter the same registry or palette while that borrow is held.
    pub(super) fn with_palette<R>(
        &mut self,
        input: InputBorrow<'_>,
        change: impl FnOnce(Option<&mut ColourPalette>) -> R,
    ) -> R {
        match &self.owner {
            InputOwner::Pane(key) => {
                let mut records = input
                    .writer()
                    .screens()
                    .borrow_mut();
                change(
                    records
                        .get_mut(*key)
                        .map(|screens| screens.colour_palette_mut()),
                )
            }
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

    /// Rearms a registered parser's ground or request deadline and records its new revision.
    /// The stable dispatch order is retained; non-input deadline kinds are invalid here.
    pub(super) fn arm_deadline(&self, input: InputBorrow<'_>, kind: DeadlineKind, at: Instant) {
        let state = self.deadline_state();
        let (order, revision) = match kind {
            DeadlineKind::InputGround => (state.ground_order, &state.ground_revision),
            DeadlineKind::InputRequest => (state.request_order, &state.request_revision),
            _ => unreachable!("non-input deadline routed through input parser"),
        };
        let records = input
            .writer()
            .deadlines()
            .records();
        let armed = records
            .borrow_mut()
            .register(DeadlineOwner::Input(state.owner), kind, order, at);
        revision.set(Some(armed));
    }

    /// Disarms a registered parser's ground or request deadline before clearing its revision.
    /// Non-input deadline kinds are invalid here.
    pub(super) fn cancel_deadline(&self, input: InputBorrow<'_>, kind: DeadlineKind) {
        let state = self.deadline_state();
        let records = input
            .writer()
            .deadlines()
            .records();
        records
            .borrow_mut()
            .cancel(DeadlineOwner::Input(state.owner), kind);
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

    /// Port of `input_ground_timer_callback()`: logs expiry and resets an unfinished sequence.
    /// Resets cell and parser flags without clearing the screen or queued replies.
    pub(super) fn ground_timer_expired(&mut self, input: InputBorrow<'_>) {
        log_debug!(
            "input_ground_timer_callback: {} expired",
            LogBytes::new(
                self.state
                    .name()
                    .as_bytes()
            ),
        );
        self.reset_sequence(input);
    }

    /// Port of the parser reset in `input_reset()`: resets the cell, clears collectors
    /// and the ground deadline, then returns to ground with empty flags; no screen reset occurs.
    pub(super) fn reset_sequence(&mut self, input: InputBorrow<'_>) {
        self.reset_cell();
        self.clear(input);
        self.state = InputState::Ground;
        self.flags = InputFlags::empty();
    }

    /// The bytes received since the parser last entered the ground state.
    pub fn pending(&self) -> &[u8] {
        self.since_ground
            .as_bytes()
    }

    /// Port of `input_start_ground_timer()`: replaces the unfinished-string deadline with five seconds from now.
    pub(super) fn start_ground_timer(&self, input: InputBorrow<'_>) {
        self.arm_deadline(input, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
    }

    /// Port of `input_reset_cell()`: restores default attributes and ASCII sets and saves
    /// that cell at the origin for DECRC, preserving the previously saved screen mode.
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

    /// Port of `input_save_state()` (DECSC): snapshots the current cell, cursor and screen mode.
    /// The writer must be started on the parser's target screen.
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

    /// Port of `input_restore_state()` (DECRC): restores the cell, then origin mode, then cursor.
    /// The writer must be started; other saved screen-mode bits are not restored.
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

    /// Borrows the deadline identity installed by registration; unregistered parsers are invalid here.
    pub(super) fn deadline_state(&self) -> &InputDeadlineState {
        self.deadline_state
            .as_ref()
            .expect("input parser is registered")
    }

    /// Port of `input_set_state()`: runs the old exit handler before assigning and entering `next`.
    /// The writer must be started; string exits can dispatch terminal and pane effects.
    pub(super) fn set_state(
        &mut self,
        input: InputBorrow<'_>,
        writer: &mut ScreenWriter<'_>,
        next: InputState,
        facts: Option<PaneFacts>,
        effects: &mut InputEffects,
    ) {
        self.state
            .exit(input, self, writer, facts, effects);
        self.state = next;
        next.enter(input, self);
    }

    /// Port of `input_parse()`: consumes bytes in order using a writer started on the target screen.
    /// Ends printable collection before other actions, then runs action, exit and entry handlers
    /// before retaining non-ground bytes. Parser state and unfinished UTF-8 persist across calls.
    /// Model facts are the caller's batch snapshot; effects are only appended, never executed here.
    /// Returns the consumed byte count and any synchronous boundary; pending modes stay in this parser.
    pub(super) fn parse(
        &mut self,
        input: InputBorrow<'_>,
        writer: &mut ScreenWriter<'_>,
        bytes: &[u8],
        facts: Option<PaneFacts>,
        effects: &mut InputEffects,
    ) -> (usize, Option<Suspend>) {
        if let Some((index, enabled)) = self
            .pending_modes
            .take()
        {
            // Layout repair has returned the screen and refreshed this writer's geometry.
            writer.request_redraw();
            if let Some(suspend) = InputModes::new(input, self).set_private_modes(writer, enabled, index) {
                return (0, Some(suspend));
            }
            self.flags
                .remove(InputFlags::LAST);
        }
        // The transition found for the previous byte, reused while the state is
        // unchanged and the next byte falls in the same range.
        let mut previous: Option<(InputState, &'static InputTransition)> = None;
        for (index, &byte) in bytes
            .iter()
            .enumerate()
        {
            // Step 1: select the ordered byte rule, reusing the prior range only in the same state.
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
                    .unwrap_or_else(|| fatalx!("no transition from state")),
            };
            previous = Some((state, transition));

            // Step 2: end printable collection before non-print effects, then run action, exit and entry.
            if transition.action() != Some(InputAction::Print) {
                writer.collect_end();
            }
            match transition.action() {
                // Only CSI mode dispatch can suspend; printable bytes need no suspension check.
                Some(InputAction::CsiDispatch) => {
                    if let Some(suspend) = CsiDispatch::new(input, self, facts, effects).csi_dispatch(writer) {
                        self.set_state(input, writer, InputState::Ground, facts, effects);
                        return (index + 1, Some(suspend));
                    }
                }
                Some(action) => action.run(input, self, writer, facts, effects),
                None => {}
            }
            if let Some(next) = transition.next() {
                self.set_state(input, writer, next, facts, effects);
            }
            // Step 3: retain only non-ground bytes so split sequences remain available across reads.
            if self.state != InputState::Ground {
                self.since_ground
                    .append(&[byte]);
            }
        }
        (bytes.len(), None)
    }

    /// Port of `input_clear()`: cancels the ground deadline and clears raw sequence collectors.
    /// Resets the terminator to ST and clears DISCARD, retaining LAST and the previous split list.
    pub(super) fn clear(&mut self, input: InputBorrow<'_>) {
        self.cancel_deadline(input, DeadlineKind::InputGround);
        self.params
            .clear();
        self.pending_modes = None;
        self.string_buffer
            .clear();
        self.input_end = InputTerminator::INPUT_END_ST;
        self.flags
            .remove(InputFlags::DISCARD);
    }

    /// Port of `input_ground()`: cancels the ground deadline, drains pending bytes and
    /// releases enlarged string storage back to its initial capacity, in that order.
    pub(super) fn ground(&mut self, input: InputBorrow<'_>) {
        self.cancel_deadline(input, DeadlineKind::InputGround);
        self.since_ground
            .drain(usize::MAX);
        self.string_buffer
            .release();
    }

    /// Port of `input_intermediate()`: collects the current byte or marks a full sequence for discard.
    pub(super) fn intermediate(&mut self) {
        if !self
            .params
            .collect_intermediate(self.current_byte)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    /// Port of `input_parameter()`: collects the current byte or marks a full sequence for discard.
    pub(super) fn parameter(&mut self) {
        if !self
            .params
            .collect_parameter(self.current_byte)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    /// Port of `input_input()`: appends the current byte using the role's string-buffer limit.
    /// If the required growth exceeds that limit, leaves the payload unchanged and sets DISCARD.
    pub(super) fn input(&mut self, input: InputBorrow<'_>) {
        let buffer_size = input
            .emulator()
            .input_buffer_size();
        if !self
            .string_buffer
            .push(self.current_byte, buffer_size)
        {
            self.flags
                .insert(InputFlags::DISCARD);
        }
    }

    /// Port of `input_end_bel()`: logs BEL termination and selects BEL for subsequent replies.
    pub(super) fn end_bel(&mut self) {
        log_debug!("input_end_bel");
        self.input_end = InputTerminator::INPUT_END_BEL;
    }

    /// Implements tmux `input_enter_dcs/osc/apc/rename()`: logs `function`, clears the sequence,
    /// arms its ground deadline, then clears LAST. Called before collecting a string payload.
    pub(super) fn enter_string(&mut self, input: InputBorrow<'_>, function: &str) {
        log_debug!("{function}");
        self.clear(input);
        self.start_ground_timer(input);
        self.flags
            .remove(InputFlags::LAST);
    }

    /// Binds a queue sequence to this registered parser's identity; it does not insert a request.
    pub(super) fn request_id(&self, sequence: u64) -> InputRequestId {
        InputRequestId::new(
            self.deadline_state()
                .owner,
            sequence,
        )
    }

    /// Identifies the oldest outstanding request, or `None` when the queue is empty.
    pub(super) fn first_request_id(&self) -> Option<InputRequestId> {
        let sequence = self
            .queue
            .front_sequence()?;
        Some(self.request_id(sequence))
    }

    /// Enforces the internal invariant that a request ID belongs to this registered parser.
    fn check_request_owner(&self, id: InputRequestId) {
        assert_eq!(
            id.owner(),
            self.deadline_state()
                .owner,
            "input request owner changed"
        );
    }

    /// Borrows a live request; the ID must belong to this parser and still exist in its queue.
    pub(super) fn request(&self, id: InputRequestId) -> &InputRequest {
        self.check_request_owner(id);
        self.queue
            .request(id.sequence())
    }

    /// Exclusively borrows a live request; the ID must belong to this parser and remain queued.
    pub(super) fn request_mut(&mut self, id: InputRequestId) -> &mut InputRequest {
        self.check_request_owner(id);
        self.queue
            .request_mut(id.sequence())
    }

    /// Removes a live request from the parser before unlinking its ID from any terminal client.
    /// Mirrors `input_free_request()`'s unlinking; returns ownership without sending its queued reply.
    /// The ID and any linked client entry must exist, and no registry borrow may be held.
    pub(super) fn remove_request(&mut self, input: InputBorrow<'_>, id: InputRequestId) -> InputRequest {
        self.check_request_owner(id);
        let request = self
            .queue
            .remove(id.sequence());
        if let Some(client_key) = request.client() {
            input
                .presentation()
                .unlink_input_request(client_key, id);
        }
        request
    }

    /// The byte being handled, as C's `%c` logged it.
    #[inline]
    pub(super) fn current_byte_for_log(&self) -> LogBytes<'_> {
        LogBytes::new(slice::from_ref(&self.current_byte))
    }

    /// Logs that `function` has no handling for the current byte.
    #[cold]
    pub(super) fn log_unknown(&self, function: &str) {
        log_debug!("{function}: unknown '{}'", self.current_byte_for_log());
    }
}

/// Dispatches a current ground or request deadline while exclusively borrowing its registered parser.
/// Non-input owners/kinds, removed parsers and stale revisions are ignored. Clears the matched
/// revision before resetting a sequence or expiring requests, allowing handlers to rearm it.
///
/// # Panics
/// Panics if a registered parser is already being dispatched or lacks its deadline identity.
pub fn input_handle_deadline(input: InputBorrow<'_>, due: DueDeadline) {
    let DeadlineOwner::Input(owner) = due.owner else {
        return;
    };
    // Step 1: validate and consume the revision before invoking a handler that may rearm it.
    let _ = input
        .emulator()
        .with_input_parser(owner, |parser| {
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
            // Step 2: dispatch outside the registry borrow, retaining the unwind-safe parser lease.
            match due.kind {
                DeadlineKind::InputGround => parser.ground_timer_expired(input),
                DeadlineKind::InputRequest => ReplyDispatch::new(input, parser).request_timer_expired(),
                _ => unreachable!("non-input deadline dispatched to input parser"),
            }
        });
}

/// Port of `input_set_buffer_size()`: logs and updates the role's limit for future string-buffer growth.
/// Existing payloads and allocations are not resized by this option change.
pub fn input_set_buffer_size(emulator: &EmulatorState, buffer_size: usize) {
    let previous = emulator.input_buffer_size();
    log_debug!("input_set_buffer_size: {previous} -> {buffer_size}");
    emulator.set_input_buffer_size(buffer_size);
}

/// Test hooks other crates' tests use as well, so they sit outside `mod tests`; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use super::{InputParser, InputState};
    use crate::test_fixtures::input::ReplyCapture;

    impl ReplyCapture for InputParser {
        fn capture(&mut self) {
            self.queue
                .capture();
        }
        /// Takes captured replies in output order, leaving the test sink empty.
        fn take_replies(&mut self) -> Vec<u8> {
            self.queue
                .take_replies()
        }
    }

    /// Whether the parser is between sequences, as a reset or a completed sequence leaves it.
    pub fn parser_at_ground(parser: &InputParser) -> bool {
        parser.state == InputState::Ground
    }
}

#[cfg(test)]
mod tests {
    /// Reset still reaches the base screen while a mode suppresses pane output.
    #[test]
    fn reset_pane_clears_screen_and_modes() {
        use soma_kernel::geometry::{Point, Size};
        use soma_kernel::model_key::WindowKey;
        use soma_kernel::pane_id::PaneId;
        use soma_runtime::runtime_startup;
        use soma_slots::slot_map::SlotMap;

        use crate::input::parser::input_parser::InputOwner;
        use crate::input::parser::input_parser_handle::InputParserHandle;
        use crate::input::parser::input_state::InputState;
        use crate::input::parser::pane;
        use crate::input_effects::InputEffects;
        use crate::pane_facts::PaneFacts;
        use crate::screen::screen::ScreenMode;
        use crate::test_fixtures::fixture::EmulatorFixture;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = EmulatorFixture::new();
        let key = fixture.register_pane();
        let facts = PaneFacts {
            id: PaneId::new(1),
            position: Point::default(),
            size: Size {
                width: 20,
                height: 5,
            },
            window_size: Size {
                width: 20,
                height: 5,
            },
            window: SlotMap::<WindowKey, ()>::new().insert(()),
            window_pixels: Size::default(),
            scrollbar_visible: false,
            scrollbar_overlay: false,
            mode_active: true,
        };
        let parser = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::Pane(key)));
        let owner = parser.owner();
        fixture
            .screens()
            .with_pane_mut(key, |screens| {
                screens
                    .base_mut()
                    .init(fixture.screen_resources(), 20, 5, 0);
                assert!(
                    screens
                        .install_input_parser(parser)
                        .is_none()
                );
            })
            .unwrap();
        fixture.with_paneless_input(|input| {
            let mut effects = InputEffects::new();
            let bytes = b"\x1b[31mX\x1b[?25l";
            assert_eq!(
                pane::input_parse_buffer(input, key, facts.id, bytes, facts, &mut effects),
                (bytes.len(), None)
            );
            pane::input_reset_pane(input.for_pane(facts), key);
        });

        fixture
            .screens()
            .with_pane(key, |screens| {
                let screen = screens.base();
                assert_eq!(screen.cursor(), Point::default(), "cursor was not reset");
                assert_eq!(
                    screen
                        .grid()
                        .view_cell(0, 0)
                        .character
                        .as_bytes(),
                    b" ",
                    "cell was not cleared"
                );
                assert_eq!(screen.mode(), ScreenMode::CURSOR | ScreenMode::WRAP, "screen modes were not reset");
            })
            .unwrap();
        fixture
            .emulator()
            .with_input_parser(owner, |parser| {
                assert_eq!(parser.state, InputState::Ground, "parser did not return to ground");
            })
            .unwrap();
        let parser = fixture
            .screens()
            .with_pane_mut(key, |screens| screens.take_input_parser())
            .unwrap()
            .unwrap();
        fixture.with_paneless_input(|input| parser.release(input));
    }

    mod sgr_and_replies {
        use soma_kernel::attributes::CellAttributes;
        use soma_kernel::colour::colour::Colour;
        use soma_runtime::runtime_startup::build_current_thread;

        use crate::test_fixtures::input::fixtures::ReplyFixture;

        /// Given split SGR colours and underline styles, when completed, then printed cells retain them and replies drain.
        #[test]
        fn split_sgr_updates_cells_and_replies_are_taken_once() {
            // Given
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1b[38;2;12;34");

            // When
            fixture.parse(b";56;48:5:42;4:3mX\x1b[6n");

            // Then
            let cell = fixture
                .screen()
                .grid()
                .view_cell(0, 0);
            assert_eq!(cell.foreground, Colour::Rgb(12, 34, 56), "split RGB changed");
            assert_eq!(cell.background, Colour::Palette(42), "colon palette changed");
            assert!(
                cell.attributes
                    .contains(CellAttributes::CURLY_UNDERSCORE),
                "underline style changed"
            );
            assert_eq!(fixture.replies(), b"\x1b[1;2R", "cursor reply changed");
            assert!(
                fixture
                    .replies()
                    .is_empty(),
                "reply was not drained"
            );
            fixture.free();
        }
    }

    mod sequence_parsers {
        use std::iter::repeat_n;

        use soma_kernel::colour::colour::Colour;
        use soma_platform::x11_colour::X11ColourExt;
        use soma_runtime::runtime_startup::build_current_thread;

        use crate::screen::progress::ProgressBarState;
        use crate::test_fixtures::input::fixtures::ReplyFixture;

        #[test]
        fn split_osc_prompt_keeps_the_previous_output_end_on_the_same_row() {
            use crate::grid;
            let runtime = build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            for bytes in [b"\x1b]133;C\x07out\x1b]133;D;7\x07".as_slice(), b"\x1b]133;", b"A\x07$ "] {
                fixture.parse(bytes);
            }
            let line = fixture
                .screen()
                .grid()
                .line(0);
            let marks = line.marks();
            assert_eq!(
                (marks.output_start_column, marks.output_end_column, marks.prompt_column, marks.exit_status),
                (0, 3, 3, 7)
            );
            assert!(
                line.flags()
                    .contains(
                        grid::line::LineFlags::START_OUTPUT
                            | grid::line::LineFlags::END_OUTPUT
                            | grid::line::LineFlags::START_PROMPT
                    )
            );
            fixture.free();
        }

        #[test]
        fn hostile_parameters_keep_c_results_without_panicking() {
            let runtime = build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            let cursor = |fixture: &ReplyFixture| {
                let point = fixture
                    .screen()
                    .cursor();
                (point.x, point.y)
            };

            // Counts up to INT_MAX move as far as the screen allows.
            fixture.parse(b"\x1B[12;40H\x1B[2147483647A");
            assert_eq!(cursor(&fixture), (39, 0));
            fixture.parse(b"\x1B[2147483647B\x1B[2147483647C");
            assert_eq!(cursor(&fixture), (79, 23));
            fixture.parse(b"\x1B[2147483647D\x1B[2147483647;2147483647H");
            assert_eq!(cursor(&fixture), (79, 23));
            fixture.parse(b"\x1B[1;40H\x1B[2147483647Z");
            assert_eq!(cursor(&fixture), (0, 0));

            // A number past INT_MAX drops the whole sequence.
            fixture.parse(b"\x1B[5;5H\x1B[2147483648A\x1B[99999999999999999999B");
            assert_eq!(cursor(&fixture), (4, 4));

            // REP stops at the right edge rather than wrapping.
            fixture.parse(b"\x1B[1;1Hx\x1B[2147483647b");
            let character = |fixture: &ReplyFixture, x, y| {
                let cell = fixture
                    .screen()
                    .grid()
                    .cell(x, y);
                cell.character
                    .as_bytes()
                    .to_vec()
            };
            assert_eq!(character(&fixture, 79, 0), b"x");
            assert_eq!(character(&fixture, 0, 1), b" ");

            // A scroll region past the screen is refused.
            fixture.parse(b"\x1B[2147483647;2147483647r");
            assert_eq!(
                fixture
                    .screen()
                    .scroll_region(),
                (0, 23)
            );

            // Extended colours out of range: RGB leaves the colour (and, as
            // in tmux, its components are then read as attributes: 7 is
            // reverse), a palette index resets it.
            fixture.parse(b"\x1B[2;1H\x1B[38;5;1m\x1B[38;2;2147483647;7;7mA");
            fixture.parse(b"\x1B[48;5;2m\x1B[48:5:2147483647mB\x1B[0m");
            let colours = |fixture: &ReplyFixture, x| {
                let cell = fixture
                    .screen()
                    .grid()
                    .cell(x, 1);
                (cell.foreground, cell.background)
            };
            assert_eq!(colours(&fixture, 0), (Colour::Palette(1), Colour::Default));
            assert_eq!(colours(&fixture, 1), (Colour::Palette(1), Colour::Default));

            // Every parameter slot at INT_MAX, for sequences that loop over them.
            let mut full = b"\x1B[".to_vec();
            full.extend(repeat_n(&b"2147483647;"[..], 22).flatten());
            full.extend_from_slice(b"2147483647");
            for final_byte in *b"mthl" {
                let mut sequence = full.clone();
                sequence.push(final_byte);
                fixture.parse(&sequence);
            }
            fixture.parse(b"\x1B[?2147483647$p\x1B[24;80H\x1B[6n");
            assert_eq!(fixture.replies(), b"\x1B[?2147483647;0$y\x1B[24;80R".to_vec());

            // tmux reads the OSC number into a u_int, so 4294967308 is OSC 12.
            fixture.parse(b"\x1B]4294967308;blue\x07");
            assert_eq!(
                fixture
                    .screen()
                    .cursor_colour(),
                Colour::parse_x11(b"blue").expect("blue is an X11 colour")
            );

            // An overlong percentage is malformed; an overlong exit status is 255.
            fixture.parse(b"\x1B]9;4;1;99999999999999999999\x07");
            assert_eq!(
                fixture
                    .screen()
                    .progress_bar()
                    .state,
                ProgressBarState::PROGRESS_BAR_HIDDEN
            );
            fixture.parse(b"\x1B[3;1H\x1B]133;D;99999999999999999999\x07");
            let marks = fixture
                .screen()
                .grid()
                .line(2)
                .marks();
            assert_eq!(marks.exit_status, 255);

            fixture.free();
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
        use std::{ascii, iter};

        use soma_kernel::cell::Cell;
        use soma_kernel::colour::colour::Colour;
        use soma_kernel::colour::colour_palette::ColourPalette;
        use soma_kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;
        use soma_kernel::option_choices::{AllowPassthrough, SetClipboard};

        use crate::emulator_settings::EmulatorSettings;
        use crate::input::parser::input_parser::{InputOwner, InputParser, input_set_buffer_size};
        use crate::input::parser::pane::input_parse_screen;
        use crate::pane_settings::PaneSettings;
        use crate::screen::screen::Screen;
        use crate::screen_write::target::WriterTarget;
        use crate::test_fixtures::fixture::EmulatorFixture;
        use crate::test_fixtures::input::{ReplyCapture, capturing_parser, parser_count};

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
                bytes.extend(iter::repeat_n(&b"1;"[..], count - 1).flatten());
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
                .flat_map(|byte| ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        /// The state the parser is in, by its tmux name.
        fn state_name(parser: &InputParser) -> String {
            parser
                .state
                .name()
                .to_owned()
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
        fn run(fixture: &EmulatorFixture, case: &Case, split: Split) -> String {
            let emulator = fixture.emulator();
            input_set_buffer_size(emulator, case.buffer_size);
            let mut screen = Screen::default();
            screen.init(fixture.screen_resources(), 20, 5, 10);
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let handle = capturing_parser(
                fixture,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                },
            );

            let mut out = emulator
                .with_input_parser(handle.owner(), |parser| {
                    let mut replies = Vec::new();
                    for chunk in split.chunks(&case.bytes) {
                        fixture.with_paneless_input(|input| {
                            input_parse_screen(input, parser, &mut screen, None, WriterTarget::Detached, chunk)
                        });
                        replies.extend(ReplyCapture::take_replies(parser));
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

            fixture.with_paneless_input(|input| handle.release(input));
            assert_eq!(parser_count(emulator), 0);
            screen.free();
            input_set_buffer_size(emulator, INPUT_BUF_DEFAULT_SIZE);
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

        #[test]
        fn corpus_transcript_matches_the_c_shaped_parser_for_every_split() {
            use std::{env, fs};

            use soma_runtime::runtime_startup;

            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let emulator = fixture.emulator();
            let settings = emulator.settings();
            emulator.set_settings(EmulatorSettings {
                set_clipboard: SetClipboard::from(2),
                window_defaults: PaneSettings {
                    allow_passthrough: AllowPassthrough::from(1),
                    ..settings.window_defaults
                },
                ..settings
            });

            let mut transcript = String::new();
            for case in corpus() {
                let whole = run(&fixture, &case, Split::Whole);
                let _ = write!(transcript, "== {} ==\n{whole}", case.name);
                for split in &SPLITS[1..] {
                    let result = run(&fixture, &case, *split);
                    if result == whole {
                        let _ = writeln!(transcript, "{}: same", split.label());
                    } else {
                        let _ = write!(transcript, "{}: differs\n{result}", split.label());
                    }
                }
            }

            if let Some(path) = env::var_os(TRANSCRIPT_ENV) {
                fs::write(path, &transcript).expect("failed to write the transcript");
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
        use crate::input::parser::input_parser_handle::InputParserHandle;
        use crate::test_fixtures::fixture::EmulatorFixture;
        use crate::test_fixtures::input::parser_count;

        /// Given a live parser, when each deadline is rearmed, then its stored revision matches only the new timer.
        #[test]
        fn rearming_stores_the_current_revision() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let context =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let owner = context.owner();
            let now = Instant::now();
            let emulator = fixture.emulator();
            for kind in [DeadlineKind::InputGround, DeadlineKind::InputRequest] {
                // When
                let (previous, current) = emulator
                    .with_input_parser(owner, |parser| {
                        let state = parser.deadline_state();
                        let revision = match kind {
                            DeadlineKind::InputGround => &state.ground_revision,
                            DeadlineKind::InputRequest => &state.request_revision,
                            _ => unreachable!(),
                        };
                        fixture.with_paneless_input(|input| parser.arm_deadline(input, kind, now));
                        let previous = revision
                            .get()
                            .unwrap();
                        fixture.with_paneless_input(|input| {
                            parser.arm_deadline(input, kind, now + Duration::from_secs(1))
                        });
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
                let records = fixture
                    .deadlines()
                    .records();
                let mut deadlines = records.borrow_mut();
                let cutoff = deadlines.revision_cutoff();
                assert_eq!(deadlines.pop_due(now, cutoff), None, "old timer remained due");
                let due = deadlines
                    .pop_due(now + Duration::from_secs(1), cutoff)
                    .expect("rearmed parser deadline was not due");
                assert_eq!(due.owner, DeadlineOwner::Input(owner), "wrong parser owner");
                assert_eq!(due.kind, kind, "wrong parser deadline kind");
                assert_eq!(due.revision, current, "stored revision differs from dispatched revision");
            }
            fixture.with_paneless_input(|input| context.release(input));
            assert_eq!(parser_count(emulator), 0);
        }

        #[test]
        fn parser_deadlines_rearm_cancel_and_release_immediately() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let context =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let input_owner = context.owner();
            let owner = DeadlineOwner::Input(input_owner);
            let emulator = fixture.emulator();
            let deadlines = fixture.deadlines();

            emulator
                .with_input_parser(input_owner, |parser| {
                    fixture.with_paneless_input(|input| {
                        parser.arm_deadline(
                            input,
                            DeadlineKind::InputGround,
                            Instant::now() + Duration::from_secs(5),
                        )
                    });
                })
                .unwrap();
            assert_eq!(emulator.with_input_parser(input_owner, |_| ()), Some(()));
            assert!(deadlines.is_armed(owner, DeadlineKind::InputGround));

            emulator
                .with_input_parser(input_owner, |parser| {
                    fixture.with_paneless_input(|input| {
                        parser.arm_deadline(
                            input,
                            DeadlineKind::InputGround,
                            Instant::now() + Duration::from_secs(6),
                        )
                    });
                })
                .unwrap();
            assert!(deadlines.is_armed(owner, DeadlineKind::InputGround));

            emulator
                .with_input_parser(input_owner, |parser| {
                    fixture.with_paneless_input(|input| parser.cancel_deadline(input, DeadlineKind::InputGround))
                })
                .unwrap();
            assert!(!deadlines.is_armed(owner, DeadlineKind::InputGround));

            emulator
                .with_input_parser(input_owner, |parser| {
                    fixture.with_paneless_input(|input| {
                        parser.arm_deadline(
                            input,
                            DeadlineKind::InputGround,
                            Instant::now() + Duration::from_secs(5),
                        )
                    });
                    fixture.with_paneless_input(|input| {
                        parser.arm_deadline(
                            input,
                            DeadlineKind::InputRequest,
                            Instant::now() + Duration::from_micros(100_000),
                        )
                    });
                })
                .unwrap();
            assert!(deadlines.is_armed(owner, DeadlineKind::InputGround));
            assert!(deadlines.is_armed(owner, DeadlineKind::InputRequest));

            fixture.with_paneless_input(|input| context.release(input));
            assert_eq!(parser_count(emulator), 0);
            assert_eq!(emulator.with_input_parser(input_owner, |_| ()), None);
            assert!(!deadlines.is_armed(owner, DeadlineKind::InputGround));
            assert!(!deadlines.is_armed(owner, DeadlineKind::InputRequest));
            drop(entered);
        }

        #[test]
        fn pane_popup_and_copy_parsers_have_distinct_owners_and_orders() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let pane = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let popup =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let copy = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let emulator = fixture.emulator();
            let orders = |owner| {
                emulator
                    .with_input_parser(owner, |parser| {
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
                assert_eq!(emulator.with_input_parser(owner, |_| ()), Some(()));
            }

            fixture.with_paneless_input(|input| pane.release(input));
            fixture.with_paneless_input(|input| popup.release(input));
            fixture.with_paneless_input(|input| copy.release(input));
            assert_eq!(parser_count(emulator), 0);
            for owner in owners {
                assert_eq!(emulator.with_input_parser(owner, |_| ()), None);
            }
            drop(entered);
        }

        /// Given an unfinished OSC string, when its deadline expires, then the parser returns to ground.
        #[test]
        fn partial_sequence_timeout_resets_the_live_parser() {
            use soma_runtime::runtime_startup;

            // Given
            use crate::test_fixtures::input::fixtures::ReplyFixture;
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\x1b]0;partial");
            let state = fixture.fixture();
            assert_ne!(fixture.with_parser(|_, parser| parser.state), InputState::Ground);
            let owner = DeadlineOwner::Input(
                fixture
                    .context()
                    .owner(),
            );
            assert!(
                state
                    .deadlines()
                    .is_armed(owner, DeadlineKind::InputGround)
            );

            // When
            let due = {
                let records = state
                    .deadlines()
                    .records();
                let mut deadlines = records.borrow_mut();
                let cutoff = deadlines.revision_cutoff();
                deadlines
                    .pop_due(Instant::now() + Duration::from_secs(6), cutoff)
                    .expect("ground deadline was not due")
            };
            state.with_paneless_input(|input| input_handle_deadline(input, due));

            // Then
            assert_eq!(fixture.with_parser(|_, parser| parser.state), InputState::Ground);
            assert!(
                !state
                    .deadlines()
                    .is_armed(owner, DeadlineKind::InputGround),
                "ground timeout remained armed"
            );
            drop(fixture);
            drop(entered);
        }

        /// Given a parser removed after its deadline was queued, when dispatched, then the stale deadline is ignored.
        #[test]
        fn stale_deadline_cannot_reach_a_freed_parser() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let handle =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let owner = handle.owner();
            fixture
                .emulator()
                .with_input_parser(owner, |parser| {
                    fixture.with_paneless_input(|input| {
                        parser.arm_deadline(input, DeadlineKind::InputGround, Instant::now())
                    })
                });
            let cutoff = fixture
                .deadlines()
                .records()
                .borrow()
                .revision_cutoff();
            let due = fixture
                .deadlines()
                .records()
                .borrow_mut()
                .pop_due(Instant::now() + Duration::from_secs(1), cutoff)
                .expect("ground deadline was not due");
            fixture.with_paneless_input(|input| handle.release(input));
            assert_eq!(parser_count(fixture.emulator()), 0);

            // When
            fixture.with_paneless_input(|input| input_handle_deadline(input, due));

            // Then
            assert_eq!(
                fixture
                    .emulator()
                    .with_input_parser(owner, |_| ()),
                None
            );
            assert!(
                !fixture
                    .deadlines()
                    .is_armed(DeadlineOwner::Input(owner), DeadlineKind::InputGround)
            );
            drop(fixture);
            drop(entered);
        }
    }
}
