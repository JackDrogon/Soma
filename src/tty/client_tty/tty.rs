//! Client terminal owner and synchronous output, ported from tmux `tty.c` and `tty-draw.c`.

use super::colour_writer::ColourWriter;
use super::colours::{
    ColourCapabilities, select_background, select_foreground, select_underline, write_colours,
};
use super::tty_client::{COLOUR_QUERIES, TTY_REQUEST_LIMIT, tty_restore_plan};
use super::tty_command::TtyCommandExecutor;
use super::tty_cursor::{UNKNOWN_ROW, clipped_pane_margins, try_relative_motion};
use super::tty_native::TtyNativeLifecycle;
use super::tty_output::{TtyOutput, is_printable};
use super::tty_viewport::TtyViewport;
use super::{TtyEffects, TtyOutputCommand, TtyOutputContext};
use crate::emulator::drawing_context::DrawingFacts;
use crate::emulator::drawing_source::DrawingSource;
use crate::emulator::grid::LineFlags;
use crate::emulator::screen::{CursorStyle, Hyperlinks, ProgressBar, ScreenMode};
use crate::emulator::screen_output::{CellStyle, DrawingFlags, ScreenAppearance};
use crate::kernel::RootId;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::{AnsiColour, Colour};
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::identity::ResourceId;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::mouse_button;
use crate::kernel::theme::ClientTheme;
use crate::platform::log::LogBytes;
#[cfg(soma_internal_resource_probe)]
use crate::runtime::census::ResourceCensus;
use crate::runtime::deadline_state::DeadlineState;
use crate::runtime::flow::{ResourceEpoch, TransportProgress};
use crate::runtime::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, QuiesceIntent};
use crate::text::utf8::Utf8Char;
use crate::tty::TtyCode;
use crate::tty::acs::{AcsDrawing, tty_acs_get, tty_acs_reverse_get};
use crate::tty::driver::{RestorePlan, TtyOutputSender};
use crate::tty::keys::KeyTrie;
use crate::tty::term::{TermCaps, TermFlags};
use crate::tty::terminfo::tparm::{Param, Variables};
use crate::{fatalx, log_debug};
use rustix::termios::{Termios, tcgetattr};
use std::io::{self, IsTerminal};
use std::os::fd::BorrowedFd;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// An installed drag action, dispatched by the client outside terminal/model borrows.
/// Carries no target snapshot; command/mode handlers retain their live target resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragAction {
    JoinMove,
    ResizeFloating,
    ResizeTiled,
    SplitResize,
    CopyUpdate,
    CopyRelease,
}

bitflags::bitflags! {
    /// A client terminal's state (tmux `TTY_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyFlags: u32 {
        /// Keep the cursor hidden whatever the screen asks for.
        const NO_CURSOR = 0x1;
        /// Do not redraw: something (a message, a menu) holds the terminal.
        const FREEZE = 0x2;
        /// A partial key sequence is waiting for its escape timer.
        const KEY_TIMER = 0x4;
        /// Output that must not be discarded (a clipboard set, a raw string)
        /// is queued: skip the blocking check until the backlog drains.
        const NO_BLOCK = 0x8;
        const STARTED = 0x10;
        const OPENED = 0x20;
        /// An OSC 52 clipboard query is waiting for its reply.
        const OSC52_QUERY = 0x40;
        /// Too much output is pending: discard until the terminal catches up.
        const BLOCK = 0x80;
        /// The primary device attributes (DA) reply has arrived.
        const HAVE_DA = 0x100;
        /// The extended device attributes (XDA) reply has arrived.
        const HAVE_XDA = 0x200;
        /// A synchronized update is open on the terminal.
        const SYNCING = 0x400;
        /// The secondary device attributes (DA2) reply has arrived.
        const HAVE_DA2 = 0x800;
        /// A window size query is waiting for its reply.
        const WINSIZE_QUERY = 0x1000;
        /// Waiting for the terminal's foreground colour report.
        const WAIT_FOREGROUND = 0x2000;
        /// Waiting for the terminal's background colour report.
        const WAIT_BACKGROUND = 0x4000;
        /// The terminal is inside a bracketed paste.
        const BRACKET_PASTE = 0x8000;
        /// The synchronized output mode (DECRQM 2026) reply has arrived.
        const HAVE_SYNC = 0x10000;
        /// Every reply to the startup requests has arrived.
        const ALL_REQUESTS = Self::HAVE_DA.bits()
            | Self::HAVE_DA2.bits()
            | Self::HAVE_XDA.bits()
            | Self::HAVE_SYNC.bits();
    }
}

/// Gesture state owned by one terminal, corresponding to tmux's `tty.mouse_drag_*` fields.
/// The first motion fixes the origin; update/release handlers live until explicitly cleared.
#[derive(Default)]
struct TtyMouseDrag {
    button: Option<u32>,
    origin: Point,
    started_on_status: bool,
    scrolling: bool,
    slider_grab: Option<i32>,
    last_pane: Option<u32>,
    update: Option<DragAction>,
    release: Option<DragAction>,
}

/// Run/flush state local to one line draw, mirroring tmux `enum tty_draw_line_state`.
/// Empty runs clear their shared background; Done still flushes pending bytes before terminating.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawState {
    First,
    Flush,
    New1,
    New2,
    Empty,
    Same,
    Done,
}

impl DrawState {
    /// Uses tmux's stable state labels in draw-transition diagnostics without changing run state.
    fn name(self) -> &'static str {
        match self {
            Self::First => "FIRST",
            Self::Flush => "FLUSH",
            Self::New1 => "NEW1",
            Self::New2 => "NEW2",
            Self::Empty => "EMPTY",
            Self::Same => "SAME",
            Self::Done => "DONE",
        }
    }
}

/// Clipped source/destination range for one line draw; leading wide-character padding may advance it.
/// Coordinates/counts are cells, and `stored_end` is the exclusive stored source-column bound.
struct LineDrawArea {
    source: Point,
    destination: Point,
    count: u32,
    stored_end: u32,
}

/// Pending byte run and state-machine cursor for `tty_draw_line()`'s hot emission loop.
/// Owns the same single reusable byte buffer as the C-port loop; it is dropped before cursor policy is restored.
struct LineDrawRun {
    index: u32,
    start: u32,
    pending: Vec<u8>,
    pending_width: u32,
    current: DrawState,
    last: Cell,
    /// Automatic wrapping is available only until the first emitted or cleared run.
    wrapped: bool,
}

/// The attributes already emitted, and the last requested cell used to skip repeated work.
pub(crate) struct TtyAttributes {
    current: Cell,
    last: Cell,
}

impl TtyAttributes {
    /// Initializes the pre-start cache to zeroed cells; terminal startup must invalidate it
    /// before treating either cached cell as the terminal's default drawing attributes.
    pub(super) fn new() -> Self {
        // Construction precedes invalidation: these are not default drawing cells yet.
        Self {
            current: Cell::ZEROED,
            last: Cell::ZEROED,
        }
    }

    /// Attributes believed to be active on the outer terminal, not the last requested cell.
    pub(super) fn current(&self) -> &Cell {
        &self.current
    }

    /// Borrows the emitted-attribute cache for a synchronous output transition.
    pub(super) fn current_mut(&mut self) -> &mut Cell {
        &mut self.current
    }

    /// Last fully resolved requested cell, used to skip repeated attribute selection.
    pub(super) fn last(&self) -> &Cell {
        &self.last
    }

    /// Commits a resolved cell only after its attribute and hyperlink output has completed.
    pub(super) fn remember(&mut self, cell: Cell) {
        self.last = cell;
    }

    /// Resets both caches to the default cell during terminal startup or output invalidation.
    pub(super) fn invalidate(&mut self) {
        self.current = GRID_DEFAULT_CELL;
        self.last = GRID_DEFAULT_CELL;
    }
}

/// Colour output to a live tty, borrowed for the duration of one cell's output.
struct TtyColourWriter<'a, 'out> {
    tty: &'a mut Tty,
    out: &'a mut TtyOutputContext<'out>,
}

impl<'a, 'out> TtyColourWriter<'a, 'out> {
    /// Borrows the terminal cache and output accounting for one synchronous colour transition.
    fn new(tty: &'a mut Tty, out: &'a mut TtyOutputContext<'out>) -> Self {
        Self {
            tty,
            out,
        }
    }
}

impl ColourWriter for TtyColourWriter<'_, '_> {
    fn current(&mut self) -> &mut Cell {
        self.tty
            .attributes
            .current_mut()
    }

    fn reset(&mut self) {
        self.tty
            .reset_output(self.out);
    }

    /// Queues a literal SGR parameter through the terminal's normal output accounting.
    fn sgr(&mut self, parameter: u32) {
        let sequence = format!("\x1b[{parameter}m");
        self.tty
            .put_bytes(self.out, sequence.as_bytes());
    }

    fn code(&mut self, code: TtyCode) {
        self.tty
            .put_code(self.out, code);
    }

    fn code_number(&mut self, code: TtyCode, number: i32) {
        self.tty
            .put_code_i(self.out, code, number);
    }

    fn code_rgb(&mut self, code: TtyCode, red: u8, green: u8, blue: u8) {
        self.tty
            .put_code_iii(self.out, code, red.into(), green.into(), blue.into());
    }
}

/// Dispatch ranks retained across disarm and terminal epoch changes.
#[derive(Default)]
struct TtyDeadlines {
    orders: Option<[DeadlineDispatchOrder; 4]>,
}

/// Maps a TTY-owned deadline kind to its stable dispatch-rank slot.
/// Non-TTY kinds are an internal caller error, not an additional timer family.
fn deadline_order_index(kind: DeadlineKind) -> usize {
    match kind {
        DeadlineKind::TtyKey => 0,
        DeadlineKind::TtyStart => 1,
        DeadlineKind::TtyClipboard => 2,
        DeadlineKind::TtyBlock => 3,
        _ => unreachable!("non-TTY deadline used by TTY owner"),
    }
}

impl TtyDeadlines {
    /// Returns one rank allocated once and retained across disarm and epoch changes.
    /// The TTY client and its role-local deadline state must still be alive, and this call
    /// must not overlap another access to the role's deadline table.
    fn order(&mut self, deadlines: &DeadlineState, kind: DeadlineKind) -> DeadlineDispatchOrder {
        let orders = if let Some(orders) = self.orders {
            orders
        } else {
            let orders = [(); 4].map(|()| deadlines.new_deadline_order());
            self.orders = Some(orders);
            orders
        };
        orders[deadline_order_index(kind)]
    }
}

/// Inclusive terminal scroll-region and horizontal-margin bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TtyRegion {
    pub upper: u32,
    pub lower: u32,
    pub left: u32,
    pub right: u32,
}

/// Cursor appearance and region state last sent to the outer terminal.
pub(crate) struct TtyCursor {
    row: Option<u32>,
    style: CursorStyle,
    colour: Colour,
    region: TtyRegion,
}

impl TtyCursor {
    /// Initializes a pre-start cache with an unknown row and unset colour, without emitting bytes.
    /// Region bounds must be invalidated when terminal state is no longer known.
    pub(super) fn new() -> Self {
        Self {
            row: None,
            style: CursorStyle::Default,
            colour: Colour::Unset,
            region: TtyRegion::default(),
        }
    }

    /// Known zero-based outer-terminal row, or `None` when cursor positioning must be re-established.
    pub(super) fn row(&self) -> Option<u32> {
        self.row
    }

    /// Records an emitted/reported zero-based row, or marks it unknown; emits no cursor movement.
    pub(super) fn set_row(&mut self, row: Option<u32>) {
        self.row = row;
    }

    /// Cursor shape last selected for the outer terminal, independently of blinking mode bits.
    pub(super) fn style(&self) -> CursorStyle {
        self.style
    }

    /// Cached outer-terminal cursor colour; `Unset` means no explicit colour has been selected.
    pub(super) fn colour(&self) -> Colour {
        self.colour
    }

    /// Records the selected cursor shape after its capability output, without emitting bytes.
    pub(super) fn set_style(&mut self, style: CursorStyle) {
        self.style = style;
    }

    /// Records the selected cursor colour after output, without changing visibility or shape.
    pub(super) fn set_colour(&mut self, colour: Colour) {
        self.colour = colour;
    }

    /// Cached inclusive scroll/margin bounds; `u32::MAX` marks an invalidated bound.
    pub(super) fn region(&self) -> TtyRegion {
        self.region
    }

    /// Records inclusive vertical bounds already selected by the terminal owner; emits no bytes.
    pub(super) fn set_region(&mut self, upper: u32, lower: u32) {
        self.region
            .upper = upper;
        self.region
            .lower = lower;
    }

    /// Records inclusive horizontal margins already selected by the terminal owner; emits no bytes.
    pub(super) fn set_margins(&mut self, left: u32, right: u32) {
        self.region
            .left = left;
        self.region
            .right = right;
    }

    /// Marks every cached bound unknown using tmux's `UINT_MAX` sentinel so the next setup is emitted.
    pub(super) fn invalidate_region(&mut self) {
        self.region = TtyRegion {
            upper: u32::MAX,
            lower: u32::MAX,
            left: u32::MAX,
            right: u32::MAX,
        };
    }
}

/// One client's native resource identity, transport channels/progress and pending lifecycle requests.
/// Owns no terminal fd directly; epochs reject stale events and restoration completes before final close.
#[derive(Default)]
pub struct TtyNative {
    resource: Option<ResourceId>,
    source: Option<ResourceEpoch>,
    lifecycle: TtyNativeLifecycle,
    output: Option<TtyOutputSender>,
    cancel: Option<watch::Sender<bool>>,
    progress: Option<Rc<TransportProgress>>,
    requested_start: bool,
    requested_stop: Option<QuiesceIntent>,
    key_expired: bool,
    restore_plan: Option<RestorePlan>,
    notify_closed: bool,
    pending_lock: Option<Vec<u8>>,
}

impl TtyNative {
    /// Returns the native transport's current lifecycle state.
    pub(crate) fn lifecycle(&self) -> TtyNativeLifecycle {
        self.lifecycle
    }

    /// Records a lifecycle transition without performing transport work.
    pub(crate) fn set_lifecycle(&mut self, lifecycle: TtyNativeLifecycle) {
        self.lifecycle = lifecycle;
    }

    /// Replaces the event epoch after native task admission.
    pub(crate) fn set_source(&mut self, source: Option<ResourceEpoch>) {
        self.source = source;
    }

    /// Reports whether startup is pending for the next driver turn.
    pub(crate) fn requested_start(&self) -> bool {
        self.requested_start
    }

    /// Records whether the driver still needs to start the transport.
    pub(crate) fn set_requested_start(&mut self, requested_start: bool) {
        self.requested_start = requested_start;
    }

    /// Replaces the pending stop intent without executing it.
    pub(crate) fn set_requested_stop(&mut self, requested_stop: Option<QuiesceIntent>) {
        self.requested_stop = requested_stop;
    }

    /// Installs or clears the active transport's cancellation sender.
    pub(crate) fn set_cancel(&mut self, cancel: Option<watch::Sender<bool>>) {
        self.cancel = cancel;
    }

    /// Transfers the cancellation sender, leaving no sender installed.
    pub(crate) fn take_cancel(&mut self) -> Option<watch::Sender<bool>> {
        self.cancel
            .take()
    }

    /// Transfers the active output sender, leaving output disconnected.
    pub(crate) fn take_output(&mut self) -> Option<TtyOutputSender> {
        self.output
            .take()
    }

    /// Transfers pending restoration work to the driver once.
    pub(crate) fn take_restore_plan(&mut self) -> Option<RestorePlan> {
        self.restore_plan
            .take()
    }

    /// Transfers the close-notification obligation and clears it.
    pub(crate) fn take_notify_closed(&mut self) -> bool {
        std::mem::take(&mut self.notify_closed)
    }

    /// Borrows the active transport sender, or `None` before startup or after retirement.
    pub(super) fn output(&self) -> Option<&TtyOutputSender> {
        self.output
            .as_ref()
    }

    /// Installs the driver's sender and matching shared progress owner without starting a task.
    pub(in crate::tty) fn connect_output(&mut self, output: TtyOutputSender, progress: Rc<TransportProgress>) {
        self.output = Some(output);
        self.progress = Some(progress);
    }

    /// Defers terminal startup until the next driver turn; repeated requests coalesce.
    pub(super) fn request_start(&mut self) {
        self.requested_start = true;
    }

    /// Whether teardown has retained terminal restoration work for the driver.
    pub(super) fn has_restore_plan(&self) -> bool {
        self.restore_plan
            .is_some()
    }

    /// Replaces the owned restoration snapshot at the caller's existing stop/close transition.
    pub(super) fn prepare_restore(&mut self, plan: Option<RestorePlan>) {
        self.restore_plan = plan;
    }

    /// Requests final close, retaining any earlier request to notify the peer when it completes.
    pub(super) fn request_close(&mut self, notify_peer: bool) {
        self.requested_stop = Some(QuiesceIntent::Close);
        self.notify_closed |= notify_peer;
    }

    /// Records a newly registered resource epoch and shared write accounting in the idle state.
    /// Transport startup remains deferred to the role driver; no task or output channel is created here.
    pub fn register(&mut self, source: ResourceEpoch, progress: Rc<TransportProgress>) {
        self.resource = Some(source.resource());
        self.source = Some(source);
        self.progress = Some(progress);
        self.lifecycle = TtyNativeLifecycle::Idle;
    }

    /// Current native event identity, or `None` before registration; epochs reject stale events.
    pub fn source(&self) -> Option<ResourceEpoch> {
        self.source
    }

    /// Registered terminal resource identity, independent of whether its current transport is active.
    pub fn resource(&self) -> Option<ResourceId> {
        self.resource
    }

    /// Pending suspend/close request for the next driver turn, or `None` when none is requested.
    pub fn stop_intent(&self) -> Option<QuiesceIntent> {
        self.requested_stop
    }

    /// Whether final driver cleanup has completed, rather than merely been requested.
    pub fn is_closed(&self) -> bool {
        self.lifecycle == TtyNativeLifecycle::Closed
    }

    /// Captures the current TTY resource/epoch for timer ownership, or `None` before registration.
    pub fn deadline_owner(&self) -> Option<DeadlineOwner> {
        Some(DeadlineOwner::Tty {
            resource: self.resource?,
            epoch: self
                .source?
                .epoch(),
        })
    }

    /// Records escape-timer expiry for the next synchronous key-decoding pass.
    pub fn set_key_expired(&mut self, expired: bool) {
        self.key_expired = expired;
    }

    /// Whether the pending key prefix may now fall back to an ordinary Escape/meta key.
    pub(crate) fn key_expired(&self) -> bool {
        self.key_expired
    }

    /// Owns the lock command until terminal suspension completes, replacing any pending command.
    pub fn defer_lock(&mut self, command: Vec<u8>) {
        self.pending_lock = Some(command);
    }

    /// Transfers the deferred lock command once; subsequent calls return `None` until another is queued.
    pub fn take_lock_command(&mut self) -> Option<Vec<u8>> {
        self.pending_lock
            .take()
    }

    /// Captures restoration work before requesting suspension so the driver restores before handoff.
    pub(super) fn request_suspend(&mut self, plan: Option<RestorePlan>) {
        self.prepare_restore(plan);
        self.requested_stop = Some(QuiesceIntent::Suspend);
    }

    /// Borrows transport write accounting, absent until native resource registration supplies it.
    pub(super) fn progress(&self) -> Option<&TransportProgress> {
        self.progress
            .as_deref()
    }

    /// Retires submitted unwritten bytes in shared accounting and returns their discard count.
    /// Without transport progress there is nothing to retire; terminal-owned backlog is separate.
    pub(super) fn discard_submitted(&self) -> usize {
        self.progress()
            .map_or(0, |progress| {
                progress
                    .discard_submitted()
                    .bytes
            })
    }

    /// Reports submitted outstanding payload and deferred lock-command storage for resource probes.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn census(&self, census: &mut ResourceCensus) {
        if let Some(progress) = &self.progress {
            census.add_unbacked_payload(progress.outstanding());
        }
        if let Some(pending) = &self.pending_lock {
            census.add_payload(pending.len(), pending.capacity());
        }
    }
}

/// One client's terminal state and owned input/output resources, mirroring tmux `struct tty`.
/// Capability and drawing caches belong to this owner; output requires an installed terminal
/// description. Native transport is retired and restored by the driver before final cleanup.
pub struct Tty {
    model: Option<RootId>,
    client_key: Option<ClientKey>,
    /// Floored Unix seconds of the last accepted device/colour query batch; initially zero.
    last_requests: i64,
    /// Command completion may precede the asynchronous startup output.
    pending_requests: bool,
    /// The outer terminal's size in cells.
    width: u32,
    height: u32,
    xpixel: u32,
    ypixel: u32,
    /// Where the outer terminal's cursor is known to be; `None` when unknown.
    cursor_x: Option<u32>,
    cursor: TtyCursor,
    /// The window is bigger than the terminal, so only the offset area below is drawn.
    window_bigger: bool,
    offset_x: u32,
    offset_y: u32,
    offset_width: u32,
    offset_height: u32,
    /// The modes the outer terminal was last put in.
    mode: ScreenMode,
    /// The outer terminal's own foreground and background, once it reports them.
    fg: Option<Colour>,
    bg: Option<Colour>,
    output: TtyOutput,
    capability_buffer: Vec<u8>,
    sync_offset: usize,
    deadlines: TtyDeadlines,
    tio: Option<Termios>,
    attributes: TtyAttributes,
    flags: TtyFlags,
    /// Present while the tty is open; dropping it also removes its registry entry.
    term: Option<Box<TermCaps>>,
    mouse_last_x: u32,
    mouse_last_y: u32,
    mouse_last_b: u32,
    mouse_drag: TtyMouseDrag,
    /// Built by `tty_keys_build` when the tty opens; emptied when it closes.
    key_trie: Box<KeyTrie>,
    input: Vec<u8>,
    native: Box<TtyNative>,
}

impl Tty {
    /// Draws a cell unless it is padding, covered, or would scroll a terminal without automatic margins.
    /// Port of `tty_cell()`. Requires an installed terminal; maps the codeset and emits attributes
    /// before character bytes, updating cursor and visible-range caches through the output context.
    pub(super) fn cell_output(&mut self, out: &mut TtyOutputContext<'_>, cell: &Cell, style: CellStyle<'_>) {
        if self
            .term()
            .flags()
            .contains(TermFlags::NO_AM)
            && self
                .cursor
                .row()
                .is_some()
            && self
                .cursor
                .row()
                == self.last_row()
            && self
                .cursor_x
                .is_some()
            && self.cursor_x == self.last_column()
        {
            return;
        }
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            return;
        }
        let cell = self.check_codeset_for(cell, out.flags());
        self.attributes_output(out, &cell, style);
        let character = &cell.character;
        if character.len() == 1 {
            if is_printable(character.first_byte()) {
                self.put_byte(out, character.first_byte());
            }
            return;
        }
        self.put_text(out, character.as_bytes(), u32::from(character.width()));
    }

    /// Applies pane defaults, palette and terminal capabilities before emitting changed cell attributes.
    /// Port of `tty_attributes()`. Requires an installed terminal; removed attributes reset before
    /// colours, added attributes and hyperlinks. Colour emission may itself reset the current cache.
    ///
    /// # Panics
    /// Requires installed terminal capabilities when a changed cell reaches capability selection.
    pub(super) fn attributes_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        cell: &Cell,
        style: CellStyle<'_>,
    ) {
        // Step 1: resolve requested colours before comparing the last-cell cache; unchanged cells emit nothing.
        let mut drawn = self.resolve_cell_colours(out, cell, style);
        let palette = style.palette();
        let last_cell = self
            .attributes
            .last();
        if drawn.attributes == last_cell.attributes
            && drawn.foreground == last_cell.foreground
            && drawn.background == last_cell.background
            && drawn.underline_colour == last_cell.underline_colour
            && drawn.link == last_cell.link
        {
            return;
        }

        // Step 2: adapt capabilities and reset removals before colour output, which may also reset attributes.
        // Without setab, reverse video stands in for a background colour.
        if !self
            .term()
            .has(TtyCode::TTYC_SETAB)
        {
            if drawn
                .attributes
                .contains(CellAttributes::REVERSE)
            {
                if drawn.foreground != Colour::Basic(AnsiColour::White)
                    && !drawn
                        .foreground
                        .is_default_or_terminal()
                {
                    drawn
                        .attributes
                        .remove(CellAttributes::REVERSE);
                }
            } else if drawn.background != Colour::Basic(AnsiColour::Black)
                && !drawn
                    .background
                    .is_default_or_terminal()
            {
                drawn
                    .attributes
                    .insert(CellAttributes::REVERSE);
            }
        }
        let capabilities = ColourCapabilities::of(self.term());
        let theme_colours = Some(out.theme_colours());
        select_foreground(&mut drawn, palette, theme_colours, &capabilities);
        select_background(&mut drawn, palette, theme_colours, &capabilities);
        select_underline(&mut drawn, palette, theme_colours, &capabilities);
        // tmux resets for an underline colour of 0 (black) as well as for removed attributes.
        let current = self
            .attributes
            .current();
        if !current
            .attributes
            .difference(drawn.attributes)
            .is_empty()
            || current.underline_colour != drawn.underline_colour
                && drawn.underline_colour == Colour::Basic(AnsiColour::Black)
        {
            self.reset_output(out);
        }
        write_colours(&mut TtyColourWriter::new(self, out), &drawn, &capabilities);
        // Step 3: compute additions after colour resets, then emit attributes/link before remembering the cell.
        let added = drawn
            .attributes
            .difference(
                self.attributes
                    .current()
                    .attributes,
            );
        self.attributes
            .current_mut()
            .attributes = drawn.attributes;
        self.emit_added_attributes(out, added);
        self.hyperlink(out, cell, style.hyperlinks());
        self.attributes
            .remember(drawn);
    }

    /// Colour-resolution phase of `tty_attributes()`, without allocation, output or cache mutation.
    /// Resolves pane defaults/palette, then theme references and dimming in the original order.
    fn resolve_cell_colours(&self, out: &TtyOutputContext<'_>, cell: &Cell, style: CellStyle<'_>) -> Cell {
        let defaults = style.defaults();
        let palette = style.palette();
        let mut drawn = *cell;
        if !cell
            .flags
            .contains(CellFlags::NO_PALETTE)
        {
            if drawn.foreground == Colour::Default {
                drawn.foreground = defaults.foreground;
            }
            if drawn.background == Colour::Default {
                drawn.background = defaults.background;
            }
            if let Some(palette) = palette {
                if let Some(colour) = palette.get(drawn.foreground) {
                    drawn.foreground = colour;
                }
                if let Some(colour) = palette.get(drawn.background) {
                    drawn.background = colour;
                }
            }
        }
        drawn.foreground = out.map_theme_colour(drawn.foreground);
        drawn.background = out.map_theme_colour(drawn.background);
        drawn.underline_colour = out.map_theme_colour(drawn.underline_colour);
        if style.dim() != 0 {
            drawn.foreground = self.dim_default_colour_for(drawn.foreground, true, out.theme());
            drawn.background = self.dim_default_colour_for(drawn.background, false, out.theme());
            drawn.foreground = drawn
                .foreground
                .dimmed(style.dim());
            drawn.background = drawn
                .background
                .dimmed(style.dim());
        }
        drawn
    }

    /// Attribute-addition phase of `tty_attributes()` after colour output has settled the current cache.
    /// Preserves capability emission order, including screen italics fallback and ACS policy.
    ///
    /// # Panics
    /// Requires installed terminal capabilities whenever an attribute needs capability lookup.
    fn emit_added_attributes(&mut self, out: &mut TtyOutputContext<'_>, added: CellAttributes) {
        if added.contains(CellAttributes::BRIGHT) {
            self.put_code(out, TtyCode::TTYC_BOLD);
        }
        if added.contains(CellAttributes::DIM) {
            self.put_code(out, TtyCode::TTYC_DIM);
        }
        if added.contains(CellAttributes::ITALICS) {
            // screen's sitm means standout rather than italics.
            let code = if self
                .term()
                .has(TtyCode::TTYC_SITM)
                && !out.default_terminal_is_screen()
            {
                TtyCode::TTYC_SITM
            } else {
                TtyCode::TTYC_SMSO
            };
            self.put_code(out, code);
        }
        if added.intersects(CellAttributes::ALL_UNDERSCORES) {
            if added.contains(CellAttributes::UNDERSCORE) {
                self.put_code(out, TtyCode::TTYC_SMUL);
            } else if added.contains(CellAttributes::DOUBLE_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 2);
            } else if added.contains(CellAttributes::CURLY_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 3);
            } else if added.contains(CellAttributes::DOTTED_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 4);
            } else if added.contains(CellAttributes::DASHED_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 5);
            }
        }
        if added.contains(CellAttributes::BLINK) {
            self.put_code(out, TtyCode::TTYC_BLINK);
        }
        if added.contains(CellAttributes::REVERSE) {
            if self
                .term()
                .has(TtyCode::TTYC_REV)
            {
                self.put_code(out, TtyCode::TTYC_REV);
            } else if self
                .term()
                .has(TtyCode::TTYC_SMSO)
            {
                self.put_code(out, TtyCode::TTYC_SMSO);
            }
        }
        if added.contains(CellAttributes::HIDDEN) {
            self.put_code(out, TtyCode::TTYC_INVIS);
        }
        if added.contains(CellAttributes::STRIKETHROUGH) {
            self.put_code(out, TtyCode::TTYC_SMXX);
        }
        if added.contains(CellAttributes::OVERLINE) {
            self.put_code(out, TtyCode::TTYC_SMOL);
        }
        if added.contains(CellAttributes::CHARSET)
            && self
                .term()
                .needs_acs(out.flags())
        {
            self.put_code(out, TtyCode::TTYC_SMACS);
        }
    }

    /// Sends a selection through OSC 52 only after the terminal has started.
    /// Port of `tty_set_selection()`. Requires clipboard capability; accepted output is Base64 encoded
    /// and protected from backlog blocking. Returns the accumulated effects even when nothing is sent.
    pub(super) fn set_selection(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        clip: &[u8],
        data: &[u8],
    ) -> TtyEffects {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
            || !self
                .term()
                .has(TtyCode::TTYC_MS)
        {
            return out.effects();
        }
        let mut encoded = vec![
            0_u8;
            4 * data
                .len()
                .div_ceil(3)
                + 1
        ];
        let length =
            crate::platform::base64::b64_ntop(data, &mut encoded).expect("base64 buffer is sized for the input");
        self.flags |= TtyFlags::NO_BLOCK;
        self.put_code_ss(out, TtyCode::TTYC_MS, clip, &encoded[..length]);
        out.effects()
    }

    /// Updates cursor appearance before applying the rest of the terminal modes.
    /// Port of `tty_update_cursor()`. Resolves screen defaults, emits changed colour/style/visibility,
    /// and returns effective mode bits including default blinking; mouse mode is left to the caller.
    ///
    /// # Panics
    /// Changed visible cursor styles require installed terminal capabilities.
    fn update_cursor(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        mode: ScreenMode,
        screen: Option<ScreenAppearance>,
    ) -> ScreenMode {
        // Step 1: colour changes precede visibility, even when a hidden cursor short-circuits style output.
        let mut cursor_mode = mode;
        if let Some(screen) = screen {
            let colour = if screen.cursor_colour == Colour::Unset {
                screen.default_cursor_colour
            } else {
                screen.cursor_colour
            };
            self.force_cursor_colour_output(out, colour);
        }
        if !cursor_mode.contains(ScreenMode::CURSOR) {
            if self
                .mode
                .contains(ScreenMode::CURSOR)
            {
                self.put_code(out, TtyCode::TTYC_CIVIS);
            }
            return cursor_mode;
        }

        // Step 2: a default style supplies blinking only when the screen has not explicitly set it.
        let style = match screen {
            None => self
                .cursor
                .style(),
            Some(screen) if screen.cursor_style != CursorStyle::Default => screen.cursor_style,
            Some(screen) => {
                if !cursor_mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
                    cursor_mode.set(
                        ScreenMode::CURSOR_BLINKING,
                        screen
                            .default_mode
                            .contains(ScreenMode::CURSOR_BLINKING),
                    );
                }
                screen.default_cursor_style
            }
        };
        let changed = cursor_mode ^ self.mode;
        if !changed.intersects(ScreenMode::CURSOR_MODES)
            && style
                == self
                    .cursor
                    .style()
        {
            return cursor_mode;
        }

        // Step 3: emit only changed visibility/shape, preserving capability fallback and cache timing.
        self.emit_cursor_style(out, style, cursor_mode);
        cursor_mode
    }

    /// Cursor-style emission phase of `tty_update_cursor()` after effective blinking/defaults are resolved.
    /// Normal visibility precedes shape/fallback output, and the shape cache is updated last.
    ///
    /// # Panics
    /// Requires installed terminal capabilities.
    fn emit_cursor_style(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        style: CursorStyle,
        cursor_mode: ScreenMode,
    ) {
        self.put_code(out, TtyCode::TTYC_CNORM);
        let blinking = cursor_mode.contains(ScreenMode::CURSOR_BLINKING);
        let has_reset_style = self
            .term()
            .has(TtyCode::TTYC_SE);
        let has_set_style = self
            .term()
            .has(TtyCode::TTYC_SS);
        // DECSCUSR shapes: each style is blinking N or steady N + 1.
        let shape = match style {
            CursorStyle::Default => {
                if self
                    .cursor
                    .style()
                    != CursorStyle::Default
                {
                    if has_reset_style {
                        self.put_code(out, TtyCode::TTYC_SE);
                    } else {
                        self.put_code_i(out, TtyCode::TTYC_SS, 0);
                    }
                }
                if cursor_mode.intersects(ScreenMode::CURSOR_BLINKING | ScreenMode::CURSOR_VERY_VISIBLE) {
                    self.put_code(out, TtyCode::TTYC_CVVIS);
                }
                None
            }
            CursorStyle::Block => Some(1),
            CursorStyle::Underline => Some(3),
            CursorStyle::Bar => Some(5),
        };
        if let Some(blinking_shape) = shape {
            if has_set_style {
                let shape = if blinking { blinking_shape } else { blinking_shape + 1 };
                self.put_code_i(out, TtyCode::TTYC_SS, shape);
            } else if blinking {
                self.put_code(out, TtyCode::TTYC_CVVIS);
            }
        }
        self.cursor
            .set_style(style);
    }

    /// Emits changed cursor and mouse modes, retaining the effective blinking state.
    /// Port of `tty_update_mode()`. NO_CURSOR masks screen visibility; changed mouse modes are cleared
    /// before enabling the requested set, then the effective mode is cached.
    fn update_mode_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        mut mode: ScreenMode,
        screen: Option<ScreenAppearance>,
    ) {
        if self
            .flags
            .contains(TtyFlags::NO_CURSOR)
        {
            mode.remove(ScreenMode::CURSOR);
        }
        let blinking = self
            .update_cursor(out, mode, screen)
            .contains(ScreenMode::CURSOR_BLINKING);
        mode.set(ScreenMode::CURSOR_BLINKING, blinking);
        let changed = mode ^ self.mode;
        if !changed.is_empty() {
            crate::log_debug!("{}: current mode {}", LogBytes::new(out.name()), self.mode);
            crate::log_debug!("{}: setting mode {mode}", LogBytes::new(out.name()));
        }
        if changed.intersects(ScreenMode::ALL_MOUSE_MODES)
            && self
                .term()
                .has(TtyCode::TTYC_KMOUS)
        {
            self.put_bytes(out, b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l");
            if mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
                self.put_bytes(out, b"\x1B[?1006h");
            }
            if mode.contains(ScreenMode::MOUSE_ALL) {
                self.put_bytes(out, b"\x1B[?1000h\x1B[?1002h\x1B[?1003h");
            } else if mode.contains(ScreenMode::MOUSE_BUTTON) {
                self.put_bytes(out, b"\x1B[?1000h\x1B[?1002h");
            } else if mode.contains(ScreenMode::MOUSE_STANDARD) {
                self.put_bytes(out, b"\x1B[?1000h");
            }
        }
        self.mode = mode;
    }

    /// Sets a pane's scroll region only when both bounds have visible terminal coordinates.
    /// Port of `tty_region_pane()`; unmappable bounds leave output and region caches unchanged.
    pub(super) fn region_pane_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        upper: u32,
        lower: u32,
    ) {
        if let (Some(upper), Some(lower)) = (context.terminal_y(upper), context.terminal_y(lower)) {
            self.region_output(out, upper, lower);
        }
    }

    /// Sets a pane's horizontal margins after clipping its signed offset.
    /// Port of `tty_margin_pane()`; capability support and cache invalidation are handled by margin output.
    pub(super) fn margin_pane_output(&mut self, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) {
        let (left, right) = clipped_pane_margins(context);
        self.margin_output(out, left, right);
    }

    /// Preserves pending automatic wrapping rather than emitting an unnecessary cursor move.
    /// Port of `tty_cursor_pane_unless_wrap()`; moves explicitly when the cached cursor cannot wrap there.
    pub(super) fn cursor_pane_unless_wrap_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        position: Point,
    ) {
        if !self.will_wrap(context, position) {
            self.cursor_pane_output(out, context, position);
            return;
        }
        crate::log_debug!(
            "tty_cursor_pane_unless_wrap: will wrap at {:?},{:?}",
            self.cursor_x,
            self.cursor
                .row()
        );
    }

    /// Moves to a pane position only when it maps to nonnegative terminal coordinates.
    /// Port of `tty_cursor_pane()`; unmappable coordinates leave the cursor and output unchanged.
    pub(super) fn cursor_pane_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        position: Point,
    ) {
        if let (Some(x), Some(y)) = (context.terminal_x(position.x), context.terminal_y(position.y)) {
            self.cursor_output(out, x, y);
        }
    }

    /// Erases a terminal line with a capability when possible, otherwise draws uncovered spaces.
    /// Port of `tty_clear_line()`. Requires the caller's erase attributes to be active; EL, EL1 and ECH
    /// are tried in that order only without a content overlay or emulated BCE. Zero width is a no-op.
    fn clear_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        defaults: &Cell,
        py: u32,
        px: u32,
        nx: u32,
        bg: Colour,
    ) {
        crate::log_debug!("tty_clear_line: {}, {nx} at {px},{py}", LogBytes::new(out.name()));
        if nx == 0 {
            return;
        }
        let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
            let term = self.term();
            (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
        };
        if !self.fake_bce(defaults, bg) {
            if (px >= self.width || nx >= self.width - px) && has_clear_to_end {
                self.cursor_output(out, px, py);
                self.put_code(out, TtyCode::TTYC_EL);
                return;
            }
            if px == 0 && has_clear_to_start {
                self.cursor_output(out, nx - 1, py);
                self.put_code(out, TtyCode::TTYC_EL1);
                return;
            }
            if has_clear_characters {
                self.cursor_output(out, px, py);
                self.put_code_i(out, TtyCode::TTYC_ECH, nx as i32);
                return;
            }
        }
        self.cursor_output(out, px, py);
        self.repeat_space(out, nx);
    }

    /// Clears the visible portion of a target line, preserving overlay clipping at every output boundary.
    /// Port of `tty_clear_pane_line()`; invisible spans are ignored and nested range checks are reloaded.
    pub(super) fn clear_pane_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        py: u32,
        px: u32,
        nx: u32,
        bg: Colour,
    ) {
        crate::log_debug!("tty_clear_pane_line: {}, {nx} at {px},{py}", LogBytes::new(out.name()));
        let Some((columns, row)) = context.clamp_line(px, py, nx) else {
            return;
        };
        self.clear_line(out, context.defaults(), row, columns.start, columns.length, bg);
    }

    /// Clears a terminal rectangle with the cheapest sequence it supports, or line by line.
    /// Port of `tty_clear_area()`. Clips to terminal bounds; with genuine BCE and no content overlay,
    /// prefers ED, DECFRA, then scrolling. Requires active erase attributes; empty/offscreen areas do nothing.
    fn clear_area(&mut self, out: &mut TtyOutputContext<'_>, context: &DrawingFacts, area: Rect, bg: Colour) {
        let Point {
            x: px,
            y: py,
        } = area.origin;
        let Size {
            width: mut nx,
            height: mut ny,
        } = area.size;
        let defaults = context.defaults();
        crate::log_debug!("tty_clear_area: {}, {nx},{ny} at {px},{py}", LogBytes::new(out.name()));
        if nx == 0 || ny == 0 || px >= self.width || py >= self.height {
            return;
        }
        let right = px + nx.min(self.width - px);
        let bottom = py + ny.min(self.height - py);
        nx = right - px;
        ny = bottom - py;
        let (has_clear_to_end, has_rectfill, has_margins, has_region, has_scroll) = {
            let term = self.term();
            let flags = term.flags();
            (
                term.has(TtyCode::TTYC_ED),
                flags.contains(TermFlags::DECFRA),
                flags.contains(TermFlags::DECSLRM),
                term.has(TtyCode::TTYC_CSR),
                term.has(TtyCode::TTYC_INDN),
            )
        };
        if !self.fake_bce(defaults, bg) {
            // Prefer erasing to the terminal's end, then a background-filled rectangle, then scrolling.
            if px == 0 && right >= self.width && bottom >= self.height && has_clear_to_end {
                self.cursor_output(out, 0, py);
                self.put_code(out, TtyCode::TTYC_ED);
                return;
            }
            if has_rectfill && !bg.is_default_or_terminal() {
                let sequence = format!("\x1B[32;{};{};{bottom};{right}$x", py + 1, px + 1);
                self.put_bytes(out, sequence.as_bytes());
                return;
            }
            let full_width = px == 0 && right >= self.width;
            let with_margins = nx > 2 && has_margins;
            if ny > 2 && (full_width || with_margins) && has_region && has_scroll {
                self.region_output(out, py, bottom - 1);
                if full_width {
                    self.margin_off_output(out);
                } else {
                    self.margin_output(out, px, right - 1);
                }
                self.put_code_i(out, TtyCode::TTYC_INDN, ny as i32);
                return;
            }
        }
        for y in py..bottom {
            self.clear_line(out, defaults, y, px, nx, bg);
        }
    }

    /// Clears the part of a target rectangle that shows on the terminal.
    /// Port of `tty_clear_pane_area()`; invisible areas do not mutate output, margins or cursor state.
    pub(super) fn clear_pane_area(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &DrawingFacts,
        area: Rect,
        bg: Colour,
    ) {
        let Some((columns, rows)) = context.clamp_area(
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        ) else {
            return;
        };
        let area = Rect {
            origin: Point {
                x: columns.start,
                y: rows.start,
            },
            size: Size {
                width: columns.length,
                height: rows.length,
            },
        };
        self.clear_area(out, context, area, bg);
    }

    /// Draws one target row through the terminal's viewport and current overlay ranges.
    /// Port of `tty_draw_pane()`. Requires the row and its wrap predecessor in the drawing snapshot;
    /// reloads overlay ranges after each nested draw rather than retaining a range-table borrow.
    pub(super) fn draw_pane(&mut self, out: &mut TtyOutputContext<'_>, context: &DrawingFacts, py: u32) {
        let width = context
            .size()
            .width;
        crate::log_debug!("tty_draw_pane: {} {py}", LogBytes::new(out.name()));
        if !context
            .flags()
            .contains(DrawingFlags::WINDOW_BIGGER)
        {
            let (Some(x), Some(y)) = (context.terminal_x(0), context.terminal_y(py)) else {
                return;
            };
            self.draw_line(
                out,
                context.drawing_screen(),
                Point {
                    x: 0,
                    y: py,
                },
                width,
                Point {
                    x,
                    y,
                },
                Some(context.cell_style()),
            );
            return;
        }
        let Some((columns, row)) = context.clamp_line(0, py, width) else {
            return;
        };
        self.draw_line(
            out,
            context.drawing_screen(),
            Point {
                x: columns.skip,
                y: py,
            },
            columns.length,
            Point {
                x: columns.start,
                y: row,
            },
            Some(context.cell_style()),
        );
    }

    /// Clears an already-clipped blank run with the current attributes, preserving pending wrap.
    /// Port of `tty_draw_line_clear()`. Unwrapped runs of at least ten cells without an overlay
    /// use genuine BCE with EL, then EL1, then ECH; all other runs write spaces in place.
    fn draw_clear(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        position: Point,
        count: u32,
        defaults: &Cell,
        background: Colour,
        wrapped: bool,
    ) {
        let Point {
            x,
            y,
        } = position;
        if count == 0 {
            return;
        }
        let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
            let term = self.term();
            (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
        };
        if !wrapped && count >= 10 && !self.fake_bce(defaults, background) {
            let width = self
                .size()
                .width;
            if (x >= width || count >= width - x) && has_clear_to_end {
                self.cursor_output(out, x, y);
                self.put_code(out, TtyCode::TTYC_EL);
                return;
            }
            if x == 0 && has_clear_to_start {
                self.cursor_output(out, x + count - 1, y);
                self.put_code(out, TtyCode::TTYC_EL1);
                return;
            }
            if has_clear_characters {
                self.cursor_output(out, x, y);
                self.put_code_i(out, TtyCode::TTYC_ECH, count as i32);
                return;
            }
        }
        if x != 0 || !wrapped {
            self.cursor_output(out, x, y);
        }
        match count {
            1 => self.put_byte(out, b' '),
            2 => self.put_text(out, b"  ", 2),
            _ => self.repeat_space(out, count),
        }
    }

    /// Draws a screen line by collecting alike cells into runs and clearing blank runs.
    /// Port of `tty_draw_line()`. Requires captured source rows and an installed terminal;
    /// destination width is clipped. Restores NO_CURSOR and mode even after leading padding
    /// ends the draw; attribute emission, selection and wrap decisions retain their run order.
    pub(super) fn draw_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        screen: &dyn DrawingSource,
        source: Point,
        mut count: u32,
        destination: Point,
        style: Option<CellStyle<'_>>,
    ) {
        let Point {
            x: px,
            y: py,
        } = source;
        let Point {
            x: atx,
            y: aty,
        } = destination;
        let style = style.unwrap_or_else(|| CellStyle::default().with_hyperlinks(screen.hyperlinks()));
        let defaults = style.defaults();
        log_debug!("tty_draw_line: px={px} py={py} nx={count} atx={atx} aty={aty}");

        // Step 1: clip to the terminal and to the cells the line stores.
        let width = self
            .size()
            .width;
        if atx >= width {
            return;
        }
        if count >= width - atx {
            count = width - atx;
        }
        if count == 0 {
            return;
        }
        let end = screen
            .width()
            .min(screen.stored_cell_count(py));
        log_debug!(
            "tty_draw_line: drawing {px}-{},{py} (end {end}) at {atx},{aty}; defaults: fg={}, bg={}",
            px + count,
            i32::from(defaults.foreground),
            i32::from(defaults.background)
        );
        let saved_no_cursor = self.flags() & TtyFlags::NO_CURSOR;
        self.insert_flags(TtyFlags::NO_CURSOR);
        self.update_mode_output(out, self.mode(), screen.mode());
        self.region_off_output(out);
        self.margin_off_output(out);
        let mut last = GRID_DEFAULT_CELL;
        last.background = defaults.background;
        self.default_attributes(out, Colour::Default, style);

        let mut area = LineDrawArea {
            source,
            destination,
            count,
            stored_end: end,
        };
        // Step 2: leading padding belongs to a wide character left of the range; clear its background first.
        if self.clear_line_padding(out, screen, &mut area, &last, style) {
            // Step 3: retain automatic wrap only for the first run, then flush runs in source-cell order.
            let wrapped = self.line_is_wrapped(screen, &area, width);
            self.draw_line_runs(out, screen, &area, style, last, wrapped);
        }
        // Step 4: every draw exit restores cursor policy after pending runs and padding clears finish.
        self.remove_flags(TtyFlags::NO_CURSOR);
        self.insert_flags(saved_no_cursor);
        self.update_mode_output(out, self.mode(), screen.mode());
    }

    /// Leading-padding phase of `tty_draw_line()`, preserving background ownership and selection lookup order.
    /// Advances the clipped range after clearing; false means the original padding-only exit was reached.
    fn clear_line_padding(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        screen: &dyn DrawingSource,
        area: &mut LineDrawArea,
        last: &Cell,
        style: CellStyle<'_>,
    ) -> bool {
        let Point {
            x: px,
            y: py,
        } = area.source;
        let mut padding = 0;
        for x in px..px + area.count {
            let cell = screen.cell(x, py);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            padding += 1;
        }
        if padding == 0 {
            return true;
        }
        let mut owner = None;
        for x in (0..=px).rev() {
            let cell = screen.cell(x, py);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                owner = Some(cell);
                break;
            }
        }
        let defaults = style.defaults();
        let background = match owner {
            None => defaults.background,
            Some(owner) => {
                if owner
                    .flags
                    .contains(CellFlags::SELECTED)
                    && let Some(selected) = screen.selected_cell(&owner)
                {
                    selected.background
                } else {
                    owner.background
                }
            }
        };
        self.execute_output(out, TtyOutputCommand::Attributes(last, style));
        log_debug!("tty_draw_line: clearing {padding} padding cells");
        self.draw_clear(out, area.destination, padding, defaults, background, false);
        if padding == area.stored_end {
            return false;
        }
        area.destination
            .x += padding;
        area.source
            .x += padding;
        area.count -= padding;
        true
    }

    /// Automatic-wrap eligibility phase of `tty_draw_line()` after leading padding has been cleared.
    /// The outer cursor must be on the immediately preceding row and the source line must have wrapped.
    fn line_is_wrapped(&self, screen: &dyn DrawingSource, area: &LineDrawArea, width: u32) -> bool {
        if area
            .source
            .y
            == 0
            || area
                .destination
                .x
                != 0
            || !self
                .cursor_column()
                .is_none_or(|x| x >= width)
            || !self
                .cursor
                .row()
                .is_some_and(|row| {
                    row != UNKNOWN_ROW
                        && row + 1
                            == area
                                .destination
                                .y
                })
            || area.count != width
        {
            return false;
        }
        screen
            .line_flags(
                area.source
                    .y
                    - 1,
            )
            .contains(LineFlags::WRAPPED)
    }

    /// Run-composition phase of `tty_draw_line()` with the original single byte-buffer allocation.
    /// Logs each transition before flushing, then appends/advances; Done flushes the previous run before exit.
    fn draw_line_runs(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        screen: &dyn DrawingSource,
        area: &LineDrawArea,
        style: CellStyle<'_>,
        last: Cell,
        wrapped: bool,
    ) {
        let mut run = LineDrawRun {
            index: 0,
            start: 0,
            pending: Vec::with_capacity(LINE_BUFFER_SIZE),
            pending_width: 0,
            current: DrawState::First,
            last,
            wrapped,
        };
        loop {
            let (next_state, empty, drawn) = self.next_line_cell(out, screen, area, &run);
            log_debug!(
                "tty_draw_line: cell {} empty {empty}, bg {}; state: current {}, next {}",
                area.source
                    .x
                    + run.index,
                // C printed the colour with %u.
                i32::from(drawn.background) as u32,
                run.current
                    .name(),
                next_state.name()
            );
            self.flush_line_run(out, area, style, &mut run, next_state);
            let character = &drawn.character;
            if next_state != DrawState::Empty {
                run.pending
                    .extend_from_slice(character.as_bytes());
                run.pending_width += u32::from(character.width());
            }
            if next_state == DrawState::Done {
                break;
            }
            run.current = next_state;
            run.last = drawn;
            run.index += if empty != 0 {
                empty
            } else {
                u32::from(character.width())
            };
        }
    }

    /// Cell-selection/state-choice phase of `tty_draw_line()`, without output, allocation or cache mutation.
    /// Cleared/background cells bypass codeset/selection work; equal runs also compare underline colour.
    ///
    /// # Panics
    /// A run beyond the clipped width is an internal draw-state error; valid runs retain a bounded byte buffer.
    fn next_line_cell(
        &self,
        out: &TtyOutputContext<'_>,
        screen: &dyn DrawingSource,
        area: &LineDrawArea,
        run: &LineDrawRun,
    ) -> (DrawState, u32, Cell) {
        let index = run.index;
        if index == area.count {
            return (DrawState::Done, 0, GRID_DEFAULT_CELL);
        }
        if index > area.count {
            fatalx!("position {index} > width {}", area.count);
        }
        let px = area
            .source
            .x;
        let (empty, drawn) = if px >= area.stored_end || index >= area.stored_end - px {
            (area.count - index, GRID_DEFAULT_CELL)
        } else {
            let cell = screen.cell(
                px + index,
                area.source
                    .y,
            );
            let empty = clearable_cells(&cell, &run.last, area.count - index);
            let drawn = if empty != 0 {
                cell
            } else {
                let shown = self.check_codeset_for(&cell, out.flags());
                if shown
                    .flags
                    .contains(CellFlags::SELECTED)
                    && let Some(selected) = screen.selected_cell(&shown)
                {
                    selected
                } else {
                    shown
                }
            };
            (empty, drawn)
        };
        let next_state = if empty != 0 {
            DrawState::Empty
        } else if run.current == DrawState::First {
            DrawState::Same
        } else if drawn.looks_like(&run.last)
            && drawn.underline_colour
                == run
                    .last
                    .underline_colour
        {
            if drawn
                .character
                .len()
                > LINE_BUFFER_SIZE
                    - run
                        .pending
                        .len()
            {
                DrawState::Flush
            } else {
                DrawState::Same
            }
        } else if run.current == DrawState::New1 {
            DrawState::New2
        } else {
            DrawState::New1
        };
        (next_state, empty, drawn)
    }

    /// Transition-flush phase of `tty_draw_line()`, using the previous run's attributes and background.
    /// Keeps ACS byte emission and wrap suppression unchanged; resetting a run reuses its existing buffer.
    fn flush_line_run(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        area: &LineDrawArea,
        style: CellStyle<'_>,
        run: &mut LineDrawRun,
        next_state: DrawState,
    ) {
        if next_state == run.current {
            return;
        }
        if run.current == DrawState::Empty {
            self.execute_output(out, TtyOutputCommand::Attributes(&run.last, style));
            self.draw_clear(
                out,
                Point {
                    x: area
                        .destination
                        .x
                        + run.start,
                    y: area
                        .destination
                        .y,
                },
                run.index - run.start,
                style.defaults(),
                run.last
                    .background,
                run.wrapped,
            );
            run.wrapped = false;
        } else if next_state != DrawState::Same
            && !run
                .pending
                .is_empty()
        {
            self.execute_output(out, TtyOutputCommand::Attributes(&run.last, style));
            let run_x = area
                .destination
                .x
                + run.index
                - run.pending_width;
            if run_x != 0 || !run.wrapped {
                self.cursor_output(
                    out,
                    run_x,
                    area.destination
                        .y,
                );
            }
            if !run
                .last
                .attributes
                .contains(CellAttributes::CHARSET)
            {
                self.put_text(out, &run.pending, run.pending_width);
            } else {
                for &byte in &run.pending {
                    self.put_byte(out, byte);
                }
            }
            run.pending
                .clear();
            run.pending_width = 0;
            run.wrapped = false;
        }
        run.start = run.index;
    }

    /// Resolves an ACS character without retaining a borrow of the terminal description.
    /// Returns the terminal mapping when ACS is needed, otherwise a Unicode drawing if one exists.
    /// Ports the selection performed by `tty_acs_get()`; unknown characters return `None`.
    pub(crate) fn acs_drawing(&self, flags: ClientFlags, character: u8) -> Option<AcsDrawing> {
        if self
            .term()
            .needs_acs(flags)
        {
            return self
                .term()
                .acs_mapping(character)
                .map(AcsDrawing::Terminal);
        }
        tty_acs_get(character)
    }

    /// Redraws a small scroll region line by line; obscured or large regions use the target redraw.
    /// Port of `tty_redraw_region()`; affected rows are recorded as an effect, not invoked under
    /// the output borrow. Incremental drawing requires all rows of the region to have been captured.
    pub(in crate::tty) fn redraw_region(&mut self, out: &mut TtyOutputContext<'_>, context: &DrawingFacts) {
        let name = LogBytes::new(out.name());
        let large = context.scroll_lower() < context.scroll_upper()
            || context.scroll_lower() - context.scroll_upper()
                >= context
                    .size()
                    .height
                    / 2;
        if large
            || context
                .flags()
                .contains(DrawingFlags::PANE_OBSCURED)
        {
            crate::log_debug!("tty_redraw_region: {name} large region redraw", name = name);
            out.redraw_target(context.scroll_upper(), context.scroll_lower() - context.scroll_upper() + 1);
            return;
        }
        crate::log_debug!(
            "tty_redraw_region: {name} small region redraw ({}-{})",
            context.scroll_upper(),
            context.scroll_lower(),
            name = name,
        );
        for row in context.scroll_upper()..=context.scroll_lower() {
            self.draw_pane(out, context, row);
        }
    }

    /// Switches OSC 8 hyperlinks only when the requested link and known screen links require it.
    /// Port of `tty_hyperlink()`. Commits the requested link before lookup; no registry means no bytes,
    /// while a missing/unknown link in a supplied registry emits a close sequence.
    pub(in crate::tty) fn hyperlink(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        cell: &Cell,
        hyperlinks: Option<&Hyperlinks>,
    ) {
        if cell.link
            == self
                .attributes
                .current()
                .link
        {
            return;
        }
        self.attributes
            .current_mut()
            .link = cell.link;
        let Some(hyperlinks) = hyperlinks else { return };
        let hyperlink = cell
            .link
            .and_then(|link| hyperlinks.get(link));
        let (external_id, uri) = match hyperlink.as_deref() {
            None => (b"".as_slice(), b"".as_slice()),
            Some(hyperlink) => (hyperlink.external_id(), hyperlink.uri()),
        };
        let expanded = self
            .term()
            .string_ss(out.tparm_variables(), TtyCode::TTYC_HLS, external_id, uri);
        self.put_bytes(out, &expanded);
    }

    /// Changes cursor colour only when its resolved RGB value differs from the cache.
    /// Port of `tty_force_cursor_colour()`; theme mapping precedes RGB conversion and non-RGB resets.
    pub(in crate::tty) fn force_cursor_colour_output(&mut self, out: &mut TtyOutputContext<'_>, colour: Colour) {
        let rgb = out
            .map_theme_colour(colour)
            .to_rgb();
        let colour = rgb.map_or(Colour::Unset, |(r, g, b)| Colour::Rgb(r, g, b));
        if colour
            == self
                .cursor
                .colour()
        {
            return;
        }
        // Colours without an RGB value reset the terminal's cursor colour.
        if let Some((r, g, b)) = rgb {
            let spec = format!("rgb:{r:02x}/{g:02x}/{b:02x}");
            self.put_code_s(out, TtyCode::TTYC_CS, spec.as_bytes());
        } else {
            self.put_code(out, TtyCode::TTYC_CR);
        }
        self.cursor
            .set_colour(colour);
    }

    /// Resets emitted attributes and hyperlinks, then remembers the default cell.
    /// Port of `tty_reset()`. Closes a cached link, exits ACS if needed, then emits SGR0 before
    /// clearing the current cache; an already-default current cell emits nothing.
    pub(in crate::tty) fn reset_output(&mut self, out: &mut TtyOutputContext<'_>) {
        let cell = *self
            .attributes
            .current();
        if cell != GRID_DEFAULT_CELL || cell.underline_colour != GRID_DEFAULT_CELL.underline_colour {
            if cell
                .link
                .is_some()
            {
                self.put_code_ss(out, TtyCode::TTYC_HLS, b"", b"");
            }
            if cell
                .attributes
                .contains(CellAttributes::CHARSET)
                && self
                    .term()
                    .needs_acs(out.flags())
            {
                self.put_code(out, TtyCode::TTYC_RMACS);
            }
            self.put_code(out, TtyCode::TTYC_SGR0);
            *self
                .attributes
                .current_mut() = GRID_DEFAULT_CELL;
        }
        self.attributes
            .remember(GRID_DEFAULT_CELL);
    }

    /// Invalidates all drawing caches before restoring the started terminal's known state.
    /// Port of `tty_invalidate()`; unstarted terminals only update caches. Started terminals reset
    /// attributes, cursor mode, cursor position, scroll region and margins in that order.
    pub(in crate::tty) fn invalidate_output(&mut self, out: &mut TtyOutputContext<'_>) {
        self.attributes
            .invalidate();
        self.cursor_x = None;
        self.cursor
            .set_row(None);
        self.cursor
            .invalidate_region();
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.mode = ScreenMode::CURSOR;
            return;
        }
        if self
            .term()
            .flags()
            .contains(TermFlags::DECSLRM)
        {
            self.put_code(out, TtyCode::TTYC_ENMG);
        }
        self.put_code(out, TtyCode::TTYC_SGR0);
        self.mode = ScreenMode::ALL_MODES;
        self.update_mode_output(out, ScreenMode::CURSOR, None);
        self.cursor_output(out, 0, 0);
        self.region_off_output(out);
        self.margin_off_output(out);
    }

    /// Restores the scroll region to the terminal's full height.
    /// Port of `tty_region_off()`; zero-height terminals have no region to restore.
    pub(super) fn region_off_output(&mut self, out: &mut TtyOutputContext<'_>) {
        if let Some(last_row) = self.last_row() {
            self.region_output(out, 0, last_row);
        }
    }

    /// Updates the scroll-region cache and output together when the terminal supports it.
    /// Port of `tty_region()`; unchanged/unsupported bounds emit nothing. Repositions a cursor past
    /// the right edge before CSR, then forgets its position because CSR invalidates it.
    pub(in crate::tty) fn region_output(&mut self, out: &mut TtyOutputContext<'_>, upper: u32, lower: u32) {
        let region = self
            .cursor
            .region();
        if region.lower == lower && region.upper == upper {
            return;
        }
        if !self
            .term()
            .has(TtyCode::TTYC_CSR)
        {
            return;
        }
        self.cursor
            .set_region(upper, lower);
        // Setting a region may wrap a cursor past the last column; bring it back first.
        if self
            .cursor_x
            .is_none_or(|x| x >= self.width)
        {
            self.cursor_output(
                out,
                0,
                self.cursor
                    .row()
                    .unwrap_or(0),
            );
        }
        self.put_code_ii(out, TtyCode::TTYC_CSR, upper as i32, lower as i32);
        self.cursor_x = None;
        self.cursor
            .set_row(None);
    }

    /// Restores horizontal margins to the terminal's full width.
    /// Port of `tty_margin_off()`; zero-width terminals have no margins to restore.
    pub(in crate::tty) fn margin_off_output(&mut self, out: &mut TtyOutputContext<'_>) {
        if let Some(last_column) = self.last_column() {
            self.margin_output(out, 0, last_column);
        }
    }

    /// Updates horizontal margins and forgets the cursor position they invalidate.
    /// Port of `tty_margin()`; requires DECSLRM support. Re-emits the vertical region before changed
    /// margins, using the clear-margins capability only for the full terminal width.
    pub(in crate::tty) fn margin_output(&mut self, out: &mut TtyOutputContext<'_>, left: u32, right: u32) {
        if !self
            .term()
            .flags()
            .contains(TermFlags::DECSLRM)
        {
            return;
        }
        let region = self
            .cursor
            .region();
        if region.left == left && region.right == right {
            return;
        }
        self.put_code_ii(out, TtyCode::TTYC_CSR, region.upper as i32, region.lower as i32);
        self.cursor
            .set_margins(left, right);
        if left == 0 && Some(right) == self.last_column() {
            self.put_code(out, TtyCode::TTYC_CLMG);
        } else {
            self.put_code_ii(out, TtyCode::TTYC_CMG, left as i32, right as i32);
        }
        self.cursor_x = None;
        self.cursor
            .set_row(None);
    }

    /// Moves the cached terminal cursor, choosing a short relative sequence when possible.
    /// Port of `tty_cursor()`; blocked, unchanged or zero-width terminals emit nothing. The automatic
    /// margin position is preserved, other columns are clamped, and movement precedes the cache update.
    pub(in crate::tty) fn cursor_output(&mut self, out: &mut TtyOutputContext<'_>, mut column: u32, row: u32) {
        if self
            .flags
            .contains(TtyFlags::BLOCK)
        {
            return;
        }
        let (old_column, old_row) = (
            self.cursor_x,
            self.cursor
                .row(),
        );
        // The automatic-margin space is a valid cached position, not an instruction to move.
        if Some(column) == old_column && Some(row) == old_row && column == self.width {
            return;
        }
        let Some(last_column) = self.last_column() else { return };
        if column > last_column {
            crate::log_debug!("tty_cursor: x too big {column} > {last_column}");
            column = last_column;
        }
        if Some(column) == old_column && Some(row) == old_row {
            return;
        }
        // C compares an unknown row as UINT_MAX; its next relative row is therefore zero.
        let relative_row = old_row.unwrap_or(UNKNOWN_ROW);
        if !matches!(old_column, Some(x) if x <= last_column
            && try_relative_motion(self, out, x, relative_row, column, row))
        {
            self.put_code_ii(out, TtyCode::TTYC_CUP, row as i32, column as i32);
        }
        self.cursor_x = Some(column);
        self.cursor
            .set_row(Some(row));
    }

    /// Queues bytes or counts them as discarded, preserving the output log boundary.
    /// Port of `tty_add()`; accepted bytes update client accounting before logging, blocked bytes do neither.
    pub(in crate::tty) fn add(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
        out.add(
            &mut self.output,
            self.flags
                .contains(TtyFlags::BLOCK),
            bytes,
        );
    }

    /// Resumes output once the blocked terminal has discarded less than its redraw budget.
    /// Port of `tty_timer_callback()`; records redraw/discard effects before unblocking/invalidation
    /// or resetting discarded bytes and requesting another block deadline.
    fn block_timer_expired(&mut self, out: &mut TtyOutputContext<'_>) {
        let discarded = self
            .output
            .discarded();
        crate::log_debug!("{}: {} discarded", LogBytes::new(out.name()), discarded);
        out.redraw();
        out.discard(discarded);
        // CSI 8 t supplies unbounded u32 dimensions; C computes the budget modulo u32.
        let limit = self
            .width
            .wrapping_mul(self.height)
            / 8
            + 1;
        if discarded < limit as usize {
            self.flags
                .remove(TtyFlags::BLOCK);
            self.invalidate_output(out);
            return;
        }
        self.output
            .reset_discarded();
        out.rearm_block();
    }

    /// Blocks a terminal whose pending output reaches its size-based redraw budget.
    /// Port of `tty_block_maybe()`. Returns whether output is blocked; first blockage discards submitted
    /// and queued bytes and requests a deadline, while NO_BLOCK exempts a nonempty backlog.
    fn block_maybe(&mut self, out: &mut TtyOutputContext<'_>) -> bool {
        let size = self.output_len();
        if size == 0 {
            self.flags
                .remove(TtyFlags::NO_BLOCK);
        } else if self
            .flags
            .contains(TtyFlags::NO_BLOCK)
        {
            return false;
        }
        // CSI 8 t supplies unbounded u32 dimensions; C computes the budget modulo u32.
        let limit = self
            .width
            .wrapping_mul(self.height)
            .wrapping_mul(8)
            .wrapping_add(1);
        if size < limit as usize {
            return false;
        }
        if self
            .flags
            .contains(TtyFlags::BLOCK)
        {
            return true;
        }
        self.flags
            .insert(TtyFlags::BLOCK);
        crate::log_debug!("{}: can't keep up, {size} discarded", LogBytes::new(out.name()));
        let submitted = self
            .native
            .discard_submitted();
        let owner = self
            .output
            .clear();
        out.discard(submitted + owner);
        self.output
            .reset_discarded();
        out.rearm_block();
        true
    }

    /// Starts synchronized output once, unless this terminal is blocked.
    /// Port of `tty_sync_start()`; marks SYNCING even without capability bytes and returns accumulated effects.
    pub(in crate::tty) fn sync_start(&mut self, out: &mut TtyOutputContext<'_>) -> TtyEffects {
        if self
            .flags
            .intersects(TtyFlags::BLOCK | TtyFlags::SYNCING)
        {
            return out.effects();
        }
        self.flags
            .insert(TtyFlags::SYNCING);
        self.sync_offset = self.output_len();
        if self
            .term()
            .has(TtyCode::TTYC_SYNC)
        {
            crate::log_debug!("{} sync start", LogBytes::new(out.name()));
            self.put_code_i(out, TtyCode::TTYC_SYNC, 1);
        }
        out.effects()
    }

    /// Ends synchronized output once, unless this terminal is blocked.
    /// Port of `tty_sync_end()`; clears SYNCING before capability output and returns accumulated effects.
    fn sync_end(&mut self, out: &mut TtyOutputContext<'_>) -> TtyEffects {
        if self
            .flags
            .contains(TtyFlags::BLOCK)
            || !self
                .flags
                .contains(TtyFlags::SYNCING)
        {
            return out.effects();
        }
        self.flags
            .remove(TtyFlags::SYNCING);
        if self
            .term()
            .has(TtyCode::TTYC_SYNC)
        {
            crate::log_debug!("{} sync end", LogBytes::new(out.name()));
            self.put_code_i(out, TtyCode::TTYC_SYNC, 2);
        }
        out.effects()
    }

    /// Uses the repeat capability when available, otherwise emits its single-step equivalent.
    /// Port of `tty_emulate_repeat()`; the caller supplies terminal-valid counts and capability pairings.
    pub(in crate::tty) fn emulate_repeat(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        code: TtyCode,
        single: TtyCode,
        count: u32,
    ) {
        if self
            .term()
            .has(code)
        {
            self.put_code_i(out, code, count as i32);
        } else {
            for _ in 0..count {
                self.put_code(out, single);
            }
        }
    }

    /// Executes a synchronous output command with projected client fields, without registry re-entry.
    /// Caches, queued bytes, counters and deferred effects may change. Returns 0 for ordinary commands,
    /// or a 0/1 result for backlog blockage, accepted repeat requests and accepted clipboard queries.
    pub fn execute_output(&mut self, out: &mut TtyOutputContext<'_>, command: TtyOutputCommand<'_>) -> i32 {
        match command {
            TtyOutputCommand::Bytes(bytes) => self.put_bytes(out, bytes),
            TtyOutputCommand::Code(code) => self.put_code(out, code),
            TtyOutputCommand::CodeStrings(code, a, b) => self.put_code_ss(out, code, a, b),
            TtyOutputCommand::Status(code, bytes) => self.put_status_string(out, code, bytes),
            TtyOutputCommand::Progress(&ProgressBar {
                state,
                progress,
            }) => {
                if self
                    .term()
                    .has(TtyCode::TTYC_SPB)
                {
                    self.put_code_ii(out, TtyCode::TTYC_SPB, state.osc_parameter(), progress);
                }
            }
            TtyOutputCommand::Block => return i32::from(self.block_maybe(out)),
            TtyOutputCommand::BlockExpired => self.block_timer_expired(out),
            TtyOutputCommand::Mode(mode, screen) => self.update_mode_output(out, mode, screen),
            TtyOutputCommand::Reset => self.reset_output(out),
            TtyOutputCommand::Invalidate => self.invalidate_output(out),
            TtyOutputCommand::RegionOff => self.region_off_output(out),
            TtyOutputCommand::MarginOff => self.margin_off_output(out),
            TtyOutputCommand::Cursor(x, y) => self.cursor_output(out, x, y),
            TtyOutputCommand::Attributes(cell, style) => self.attributes_output(out, cell, style),
            TtyOutputCommand::Cell(cell, style) => self.cell_output(out, cell, style),
            TtyOutputCommand::Command(command, context) => {
                TtyCommandExecutor::execute(command, self, out, context.facts());
            }
            TtyOutputCommand::SyncStart => {
                self.sync_start(out);
            }
            TtyOutputCommand::SyncEnd => {
                self.sync_end(out);
            }
            TtyOutputCommand::Selection(clip, data) => {
                self.set_selection(out, clip, data);
            }
            TtyOutputCommand::DrawLine {
                screen,
                source,
                count,
                destination,
                style,
            } => {
                self.draw_line(out, screen, source, count, destination, style);
            }
            TtyOutputCommand::SendRequests(now) => self.send_requests(out, now),
            TtyOutputCommand::RepeatRequests(now, force) => {
                return i32::from(self.repeat_requests(out, now, force));
            }
            TtyOutputCommand::ClipboardQuery => return i32::from(self.clipboard_query(out)),
            TtyOutputCommand::Start(clear_on_attach) => self.start_output(out, clear_on_attach),
            TtyOutputCommand::Features {
                extended_keys,
                focus_events,
            } => self.feature_output(out, extended_keys, focus_events),
            TtyOutputCommand::Resize {
                size,
                cell_pixels,
                queryable,
            } => self.resize_output(out, size, cell_pixels, queryable),
        }
        0
    }

    /// Arms a requested block deadline after the output-context borrow ends.
    /// Requires a registered native epoch; redraw effects are handled by the client dispatcher.
    pub fn apply_output_effects(&mut self, deadlines: &DeadlineState, effects: TtyEffects) {
        if let Some(deadline) = effects.block_deadline {
            let owner = self
                .native
                .deadline_owner()
                .expect("TTY deadline operation before resource registration");
            let order = self
                .deadlines
                .order(deadlines, DeadlineKind::TtyBlock);
            deadlines.arm(owner, DeadlineKind::TtyBlock, order, deadline);
        }
    }

    /// Emits a default cell with the requested erase background under the caller's pane style.
    /// Port of `tty_default_attributes()`; palette/theme/dim resolution and cache updates use normal attributes.
    pub(crate) fn default_attributes(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        background: Colour,
        style: CellStyle<'_>,
    ) {
        let cell = Cell {
            background,
            ..GRID_DEFAULT_CELL
        };
        self.attributes_output(out, &cell, style);
    }

    /// Queues a nonempty byte slice under the block policy, preserving embedded NUL bytes.
    /// Port of the byte-output role of `tty_puts()`; unlike character output, this does not advance the cursor.
    pub(crate) fn put_bytes(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.add(out, bytes);
        }
    }

    /// Queues a nonempty capability directly from the installed terminal description without copying it.
    /// Port of `tty_putcode()`; output accounting/logging use the same block policy as raw bytes.
    pub(crate) fn put_code(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode) {
        let bytes = self
            .term
            .as_deref()
            .expect("opened tty has no terminal description")
            .string(code)
            .to_bytes();
        if !bytes.is_empty() {
            out.add(
                &mut self.output,
                self.flags
                    .contains(TtyFlags::BLOCK),
                bytes,
            );
        }
    }

    /// Expands and queues an integer capability only for a nonnegative parameter.
    /// Port of `tty_putcode_i()`; expansion uses role-owned tparm variables, not cursor advancement.
    pub(crate) fn put_code_i(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32) {
        if a >= 0 {
            self.put_capability(out, code, &[Param::Number(a)]);
        }
    }

    /// Expands and queues a two-integer capability unless either parameter is negative.
    /// Port of `tty_putcode_ii()`; expansion may update role-owned tparm variables.
    pub(crate) fn put_code_ii(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32, b: i32) {
        if a >= 0 && b >= 0 {
            self.put_capability(out, code, &[Param::Number(a), Param::Number(b)]);
        }
    }

    /// Expands and queues a three-integer capability only when all parameters are nonnegative.
    /// Port of `tty_putcode_iii()`; expansion may update role-owned tparm variables.
    pub(crate) fn put_code_iii(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        code: TtyCode,
        a: i32,
        b: i32,
        c: i32,
    ) {
        if a >= 0 && b >= 0 && c >= 0 {
            self.put_capability(out, code, &[Param::Number(a), Param::Number(b), Param::Number(c)]);
        }
    }

    /// Expands and queues a string capability using the caller's borrowed byte payload.
    /// Port of `tty_putcode_s()`; tparm expansion follows C string truncation and variable semantics.
    pub(crate) fn put_code_s(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, bytes: &[u8]) {
        self.put_capability(out, code, &[Param::String(bytes)]);
    }

    /// Expands and queues a two-string capability using borrowed payloads for this synchronous call.
    /// Port of `tty_putcode_ss()`; tparm expansion follows C string truncation and variable semantics.
    pub(crate) fn put_code_ss(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: &[u8], b: &[u8]) {
        self.put_capability(out, code, &[Param::String(a), Param::String(b)]);
    }

    /// Expands a capability into reusable storage before queuing bytes with normal output accounting.
    /// Shared expansion phase of the `tty_putcode*()` ports; borrows parameters only for this call.
    ///
    /// # Panics
    /// Panics if terminal capabilities have not been installed.
    fn put_capability(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, params: &[Param<'_>]) {
        let mut expanded = std::mem::take(&mut self.capability_buffer);
        self.term()
            .expand_into(out.tparm_variables(), code, params, &mut expanded);
        self.put_bytes(out, &expanded);
        self.capability_buffer = expanded;
    }

    /// Frames title/path bytes only when both the opening capability and FSL terminator exist.
    /// Ports the shared output sequence of `tty_set_title()` and `tty_set_path()`; otherwise emits nothing.
    fn put_status_string(&mut self, out: &mut TtyOutputContext<'_>, start: TtyCode, bytes: &[u8]) {
        if self
            .term()
            .has(start)
            && self
                .term()
                .has(TtyCode::TTYC_FSL)
        {
            self.put_code(out, start);
            self.put_bytes(out, bytes);
            self.put_code(out, TtyCode::TTYC_FSL);
        }
    }

    /// Writes spaces in bounded chunks, advancing the cursor once per emitted chunk.
    /// Port of `tty_repeat_space()`; zero count emits nothing and requires no temporary allocation.
    pub(crate) fn repeat_space(&mut self, out: &mut TtyOutputContext<'_>, count: u32) {
        const SPACES: [u8; 500] = [b' '; 500];
        let mut remaining = count as usize;
        while remaining > SPACES.len() {
            self.put_text(out, &SPACES, SPACES.len() as u32);
            remaining -= SPACES.len();
        }
        if remaining != 0 {
            self.put_text(out, &SPACES[..remaining], remaining as u32);
        }
    }

    /// Writes one byte, applying active ACS and advancing/wrapping only for printable characters.
    /// Port of `tty_putc()`; suppresses the last cell on NO_AM terminals, and forces the cached
    /// post-wrap position on those terminals. Control bytes do not advance the cursor.
    pub(crate) fn put_byte(&mut self, out: &mut TtyOutputContext<'_>, byte: u8) {
        let no_am = self
            .term()
            .flags()
            .contains(TermFlags::NO_AM);
        if no_am && is_printable(byte) && self.cursor.row().is_some()
            && self.cursor.row() == self.last_row()
            // A CSI size reply may put the cursor at u32::MAX.
            && self.cursor_x.is_some_and(|x| x.wrapping_add(1) >= self.width)
        {
            return;
        }
        let drawing = if self
            .attributes
            .current()
            .attributes
            .contains(CellAttributes::CHARSET)
        {
            self.acs_drawing(out.flags(), byte)
        } else {
            None
        };
        match drawing {
            Some(drawing) => self.add(out, drawing.as_ref()),
            None => self.add(out, &[byte]),
        }
        if !is_printable(byte) {
            return;
        }
        if self
            .cursor_x
            .is_none_or(|x| x >= self.width)
        {
            self.cursor_x = Some(1);
            if self
                .cursor
                .row()
                != Some(
                    self.cursor
                        .region()
                        .lower,
                )
            {
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
            if no_am {
                self.put_code_ii(
                    out,
                    TtyCode::TTYC_CUP,
                    self.cursor
                        .row()
                        .unwrap_or(0) as i32,
                    1,
                );
            }
        } else {
            self.cursor_x = self
                .cursor_x
                .map(|x| x + 1);
        }
    }

    /// Queues text with its separately supplied display width and advances the cached cursor.
    /// Port of `tty_putn()`. NO_AM terminals truncate bytes at the last row's right edge, but
    /// advancement still uses the requested width; the caller supplies correctly encoded bytes.
    pub(crate) fn put_text(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8], width: u32) {
        let mut length = bytes.len();
        if self
            .term()
            .flags()
            .contains(TermFlags::NO_AM)
            && self
                .cursor
                .row()
                .is_some()
            && self
                .cursor
                .row()
                == self.last_row()
            && self
                .cursor_x
                .is_some_and(|x| (x as u64) + length as u64 >= u64::from(self.width))
        {
            length = self
                .width
                .saturating_sub(
                    self.cursor_x
                        .unwrap_or(0),
                )
                .saturating_sub(1) as usize;
        }
        self.add(out, &bytes[..length]);
        self.advance_cursor(width);
    }

    /// Creates an unopened 80x24 terminal with unknown cursor/colours and zeroed pre-start attributes.
    /// Mirrors the initialization role of `tty_init()` without a descriptor; identity, saved settings
    /// and capabilities are installed separately, and startup invalidates the drawing caches.
    pub(crate) fn new() -> Self {
        Self {
            model: None,
            client_key: None,
            last_requests: 0,
            pending_requests: false,
            width: 80,
            height: 24,
            xpixel: 0,
            ypixel: 0,
            cursor_x: None,
            cursor: TtyCursor::new(),
            window_bigger: false,
            offset_x: 0,
            offset_y: 0,
            offset_width: 0,
            offset_height: 0,
            mode: ScreenMode::empty(),
            fg: None,
            bg: None,
            output: TtyOutput::default(),
            capability_buffer: Vec::new(),
            sync_offset: 0,
            deadlines: TtyDeadlines::default(),
            tio: None,
            attributes: TtyAttributes::new(),
            flags: TtyFlags::empty(),
            term: None,
            mouse_last_x: 0,
            mouse_last_y: 0,
            mouse_last_b: 0,
            mouse_drag: TtyMouseDrag {
                slider_grab: Some(0),
                ..TtyMouseDrag::default()
            },
            key_trie: Box::default(),
            input: Vec::new(),
            native: Box::default(),
        }
    }

    /// Reports this terminal's undecoded input, transport payload, and queued output.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut ResourceCensus) {
        census.add_payload(
            self.input
                .len(),
            self.input
                .capacity(),
        );
        self.native
            .census(census);
        self.output
            .census(census);
    }

    /// Counts queued and submitted-but-unwritten bytes, including native transport progress.
    pub fn output_len(&self) -> usize {
        let native = &self.native;
        self.output
            .len(native.progress())
    }

    /// Current-frame bytes can be redrawn together with damage without waiting for transport drain.
    pub fn output_before_sync(&self) -> usize {
        let pending = self.output_len();
        if self
            .flags
            .contains(TtyFlags::SYNCING)
        {
            pending.min(self.sync_offset)
        } else {
            pending
        }
    }

    /// Hands queued chunks to the native sender, retaining bytes the channel cannot accept.
    /// Submission accounts outstanding progress but does not synchronously write a descriptor.
    pub fn submit_output(&mut self) {
        let native = &self.native;
        self.output
            .submit(native.output(), native.progress());
    }

    /// Borrows capabilities when installed, including during optional restoration planning.
    pub(crate) fn optional_term(&self) -> Option<&TermCaps> {
        self.term
            .as_deref()
    }

    /// Borrows installed capabilities; callers must have completed terminal identification/opening.
    pub fn term(&self) -> &TermCaps {
        self.term
            .as_deref()
            .expect("opened tty has no terminal description")
    }

    /// Requests startup on the next transport-driver turn.
    pub fn request_start(&mut self) {
        self.native
            .request_start();
    }

    /// Records the outer terminal's reported cell and pixel dimensions without clamping them.
    pub fn set_size(&mut self, size: Size, cell_pixels: Size) {
        self.width = size.width;
        self.height = size.height;
        self.xpixel = cell_pixels.width;
        self.ypixel = cell_pixels.height;
    }

    /// Mutably borrows installed capabilities; callers must have completed terminal opening.
    pub fn term_mut(&mut self) -> &mut TermCaps {
        self.term
            .as_deref_mut()
            .expect("opened tty has no terminal description")
    }

    /// Whether the tty is open, i.e. has its terminal description.
    pub fn has_term(&self) -> bool {
        self.term
            .is_some()
    }

    /// Installs capabilities and returns the old owner for explicit release after the terminal borrow ends.
    pub fn install_term(&mut self, term: Box<TermCaps>) -> Option<Box<TermCaps>> {
        self.term
            .replace(term)
    }

    /// Transfers capabilities for teardown; the terminal has no description until another is installed.
    pub fn take_term(&mut self) -> Option<Box<TermCaps>> {
        self.term
            .take()
    }

    /// Terminal lifecycle, query and output-policy bits at the current synchronous operation point.
    pub fn flags(&self) -> TtyFlags {
        self.flags
    }

    /// Records terminal state bits without emitting output or running driver transitions.
    pub fn insert_flags(&mut self, flags: TtyFlags) {
        self.flags
            .insert(flags);
    }

    /// Clears terminal state bits without emitting output or cancelling deadlines implicitly.
    pub fn remove_flags(&mut self, flags: TtyFlags) {
        self.flags
            .remove(flags);
    }

    /// The outer terminal's size in cells.
    pub fn size(&self) -> Size {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    /// Records whether the window extends beyond the terminal viewport.
    pub(crate) fn set_window_bigger(&mut self, window_bigger: bool) {
        self.window_bigger = window_bigger;
    }

    /// Records the viewport's horizontal window offset.
    pub(crate) fn set_offset_x(&mut self, offset_x: u32) {
        self.offset_x = offset_x;
    }

    /// Records the viewport's vertical window offset.
    pub(crate) fn set_offset_y(&mut self, offset_y: u32) {
        self.offset_y = offset_y;
    }

    /// Records the visible viewport width in cells.
    pub(crate) fn set_offset_width(&mut self, offset_width: u32) {
        self.offset_width = offset_width;
    }

    /// Records the visible viewport height in cells.
    pub(crate) fn set_offset_height(&mut self, offset_height: u32) {
        self.offset_height = offset_height;
    }

    /// The size of one cell in pixels, zero when the terminal has not reported it.
    pub fn cell_pixels(&self) -> Size {
        Size {
            width: self.xpixel,
            height: self.ypixel,
        }
    }

    /// Modes last committed to the outer terminal, including effective cursor blinking state.
    pub fn mode(&self) -> ScreenMode {
        self.mode
    }

    /// The outer terminal's reported default colours.
    pub fn reported_colours(&self) -> (Option<Colour>, Option<Colour>) {
        (self.fg, self.bg)
    }

    /// Commits a colour reply snapshot, returning whether the background changed for theme detection.
    pub fn record_colours(
        &mut self,
        flags: TtyFlags,
        foreground: Option<Colour>,
        background: Option<Colour>,
    ) -> bool {
        let changed = self.bg != background;
        (self.flags, self.fg, self.bg) = (flags, foreground, background);
        changed
    }

    /// Borrows the independent decoder state together, without moving input out during dispatch.
    pub fn key_decoder_parts(&mut self) -> (&KeyTrie, &mut TtyFlags, Option<&Termios>, &mut Vec<u8>) {
        (
            &self.key_trie,
            &mut self.flags,
            self.tio
                .as_ref(),
            &mut self.input,
        )
    }

    /// The terminal's saved modes, including the configured erase character.
    pub fn saved_termios(&self) -> Option<&Termios> {
        self.tio
            .as_ref()
    }

    /// The bytes still awaiting key decoding.
    pub(crate) fn input(&self) -> &[u8] {
        &self.input
    }

    /// Replaces the key table prepared from terminal capabilities and user keys.
    pub fn replace_key_trie(&mut self, trie: KeyTrie) {
        *self.key_trie = trie;
    }

    /// The most recent mouse report, used to recognize legacy motion and release reports.
    pub(crate) fn last_mouse(&self) -> (u32, u32, u32) {
        (self.mouse_last_x, self.mouse_last_y, self.mouse_last_b)
    }

    /// Commits the position and button decoded from a mouse report.
    pub fn record_mouse(&mut self, x: u32, y: u32, button: u32) {
        (self.mouse_last_x, self.mouse_last_y, self.mouse_last_b) = (x, y, button);
    }

    /// Borrows the cached outer-terminal cursor appearance and region.
    pub(crate) fn cursor(&self) -> &TtyCursor {
        &self.cursor
    }

    /// Mutably borrows the cached outer-terminal cursor appearance and region.
    pub(crate) fn cursor_mut(&mut self) -> &mut TtyCursor {
        &mut self.cursor
    }

    /// The cached outer-terminal cursor column, unknown until an explicit position is written.
    pub(crate) fn cursor_column(&self) -> Option<u32> {
        self.cursor_x
    }

    /// Records the known cursor column, or clears it when positioning becomes unknown.
    pub(crate) fn set_cursor_x(&mut self, cursor_x: Option<u32>) {
        self.cursor_x = cursor_x;
    }

    /// Appends bytes read from the terminal to the undecoded key input.
    pub fn feed_input(&mut self, bytes: &[u8]) {
        self.input
            .extend_from_slice(bytes);
    }

    /// Borrows native transport identity and pending lifecycle requests without owning its descriptor.
    pub fn native(&self) -> &TtyNative {
        &self.native
    }

    /// Exclusively borrows native lifecycle state for synchronous driver/request updates.
    pub fn native_mut(&mut self) -> &mut TtyNative {
        &mut self.native
    }

    /// Whether a mouse button is held down over the client.
    pub fn is_dragging(&self) -> bool {
        self.mouse_drag
            .button
            .is_some()
    }

    /// The held button plus one, zero when no drag is in progress (logged as C's `mouse_drag_flag`).
    pub fn drag_button(&self) -> i32 {
        self.mouse_drag
            .button
            .map_or(0, |button| button as i32 + 1)
    }

    /// Status-origin drags keep screen coordinates instead of window coordinates.
    pub fn drag_started_on_status(&self) -> bool {
        self.mouse_drag
            .started_on_status
    }

    /// Records the first motion's hit-test result; the next drag resets it before hit testing.
    pub fn set_drag_started_on_status(&mut self, started_on_status: bool) {
        self.mouse_drag
            .started_on_status = started_on_status;
    }

    /// Records a drag event: the first one of a drag fixes its origin.
    pub fn note_drag(&mut self, button: u32, at: Point) {
        if !self.is_dragging() {
            self.mouse_drag
                .origin = at;
        }
        self.mouse_drag
            .button = Some(button & mouse_button::BUTTON_MASK);
    }

    /// Ends the drag and forgets its handlers, pane and scrollbar grab.
    pub fn end_drag(&mut self) {
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .release = None;
        self.mouse_drag
            .button = None;
        self.mouse_drag
            .scrolling = false;
        self.mouse_drag
            .slider_grab = None;
        self.mouse_drag
            .last_pane = None;
    }

    /// A drag on `pane` loses its pane, update handler and scrolling state when the pane goes away.
    /// The release handler, origin and saved grab remain until the drag ends; other panes are ignored.
    pub fn forget_mouse_pane(&mut self, pane: u32) {
        if self.last_mouse_pane() != Some(pane) {
            return;
        }
        self.mouse_drag
            .last_pane = None;
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .scrolling = false;
    }

    /// Whether the drag is scrolling a pane through its scrollbar slider.
    pub fn is_slider_scrolling(&self) -> bool {
        self.mouse_drag
            .scrolling
    }

    /// Starts scrolling through the slider, keeping the grab row of a scroll already in progress.
    pub fn grab_slider(&mut self, grab: i32) {
        if self
            .mouse_drag
            .scrolling
        {
            return;
        }
        self.mouse_drag
            .scrolling = true;
        self.mouse_drag
            .slider_grab = Some(grab);
    }

    /// Installed motion action, or `None`; callers dispatch it outside terminal/model borrows.
    pub fn drag_update(&self) -> Option<DragAction> {
        self.mouse_drag
            .update
    }

    /// Installed release action retained until drag end, even if its original pane disappears.
    pub fn drag_release(&self) -> Option<DragAction> {
        self.mouse_drag
            .release
    }

    /// Installs or clears the handler a command or mode gives the rest of a drag.
    pub fn set_drag_update(&mut self, update: Option<DragAction>) {
        self.mouse_drag
            .update = update;
    }

    /// Installs or clears the remaining drag's release action without dispatching it inline.
    pub fn set_drag_release(&mut self, release: Option<DragAction>) {
        self.mouse_drag
            .release = release;
    }

    /// Where the current drag started.
    pub fn drag_origin(&self) -> Point {
        self.mouse_drag
            .origin
    }

    /// The public ID of the pane the current drag started on.
    pub fn last_mouse_pane(&self) -> Option<u32> {
        self.mouse_drag
            .last_pane
    }

    /// Records a drag's pane ID only when C's signed mouse-last-pane field can represent it.
    /// High-bit IDs clear the association, matching the upstream absent-pane sentinel.
    pub fn set_last_mouse_pane(&mut self, pane: u32) {
        // C stores this ID in a signed int, so high-bit IDs read back as its absent-pane sentinel.
        self.mouse_drag
            .last_pane = (pane <= i32::MAX as u32).then_some(pane);
    }

    /// The slider row the pointer grabbed when a scrollbar drag began, `-1` before one.
    pub fn slider_grab(&self) -> i32 {
        self.mouse_drag
            .slider_grab
            .unwrap_or(-1)
    }

    /// Binds the terminal to its owning role and registered client without retaining the root.
    pub fn set_client_identity(&mut self, model: RootId, client_key: ClientKey) {
        self.model = Some(model);
        self.client_key = Some(client_key);
    }

    /// Zero-based rightmost terminal column, or `None` for a reported zero-width terminal.
    pub(in crate::tty) fn last_column(&self) -> Option<u32> {
        self.width
            .checked_sub(1)
    }

    /// Zero-based bottom terminal row, or `None` for a reported zero-height terminal.
    pub(in crate::tty) fn last_row(&self) -> Option<u32> {
        self.height
            .checked_sub(1)
    }

    /// Tests the upstream `tty_full_width` condition for using full-line operations or automatic wrap.
    /// The target must begin at terminal column zero and span at least the terminal width.
    pub(in crate::tty) fn full_width(&self, context: &DrawingFacts) -> bool {
        context
            .terminal_offset()
            .x
            == 0
            && context
                .size()
                .width
                >= self.width
    }

    /// Resets the drawing state and saves the descriptor's terminal settings,
    /// failing with `ENOTTY` when it is not a terminal.
    /// Port of `tty_init()`; borrows rather than owns the fd and propagates `tcgetattr` errors.
    pub fn initialize_from_fd(&mut self, fd: BorrowedFd<'_>) -> io::Result<()> {
        if !fd.is_terminal() {
            return Err(rustix::io::Errno::NOTTY.into());
        }
        self.cursor
            .set_style(CursorStyle::Default);
        self.cursor
            .set_colour(Colour::Unset);
        self.bg = None;
        self.fg = None;
        self.mouse_drag
            .last_pane = None;
        self.tio = Some(tcgetattr(fd)?);
        Ok(())
    }

    /// Removes the current epoch's deadlines synchronously; an unregistered terminal has none.
    pub fn retire_deadlines(&self, deadlines: &DeadlineState) {
        if let Some(owner) = self
            .native
            .deadline_owner()
        {
            deadlines.remove_owner(owner);
        }
    }

    /// Clears started/block state and its timers before requesting native suspension.
    /// Port of `tty_stop_tty()`: an unstarted terminal is left alone, and the escape timer keeps running so a
    /// buffered partial key still expires on its own (`tty_close` deletes it). Restoration and transport
    /// retirement are deferred to the driver, using a snapshot of current restore policy.
    pub fn stop(
        &mut self,
        deadlines: &DeadlineState,
        variables: &Variables,
        clear_on_attach: bool,
        client_flags: ClientFlags,
    ) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return;
        }
        self.flags
            .remove(TtyFlags::STARTED | TtyFlags::BLOCK);
        for kind in [DeadlineKind::TtyStart, DeadlineKind::TtyClipboard, DeadlineKind::TtyBlock] {
            self.cancel_deadline(deadlines, kind);
        }
        let restore_plan = tty_restore_plan(variables, self, clear_on_attach, client_flags);
        self.native
            .request_suspend(restore_plan);
    }

    /// Promotes suspension to closure, preserving an existing restore plan and recording peer notification.
    /// Port of the close intent in `tty_close()`; closed terminals are unchanged, and an unstarted
    /// terminal without a plan captures one before requesting native closure.
    pub fn request_close(
        &mut self,
        deadlines: &DeadlineState,
        variables: &Variables,
        clear_on_attach: bool,
        client_flags: ClientFlags,
        notify_peer: bool,
    ) {
        self.pending_requests = false;
        if self
            .native
            .is_closed()
        {
            return;
        }
        // C `tty_close` stops the terminal and then deletes the escape timer as well.
        self.retire_deadlines(deadlines);
        if self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.stop(deadlines, variables, clear_on_attach, client_flags);
        } else if !self
            .native
            .has_restore_plan()
        {
            let plan = tty_restore_plan(variables, self, clear_on_attach, client_flags);
            self.native
                .prepare_restore(plan);
        }
        self.native
            .request_close(notify_peer);
    }

    /// Whether command completion is waiting for startup output before sending terminal requests.
    pub fn pending_requests(&self) -> bool {
        self.pending_requests
    }

    /// Records whether terminal queries remain pending after startup.
    pub(crate) fn set_pending_requests(&mut self, pending_requests: bool) {
        self.pending_requests = pending_requests;
    }

    /// Takes the pending-query flag before fallible native startup preparation.
    pub(crate) fn take_pending_requests(&mut self) -> bool {
        std::mem::take(&mut self.pending_requests)
    }

    /// Wall-clock seconds recorded by the last accepted device or colour query batch.
    pub(crate) fn last_requests(&self) -> i64 {
        self.last_requests
    }

    /// Sends missing DA, DA2, XDA and sync queries in order, then colour queries on VT100-like terminals.
    /// Port of `tty_send_requests()`; started terminals record `now` and query flags, while other
    /// terminal kinds mark device requests complete without bytes. Startup defers requests until Start is applied.
    pub(in crate::tty) fn send_requests(&mut self, out: &mut TtyOutputContext<'_>, now: i64) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            if self
                .native
                .requested_start
                && self
                    .flags
                    .contains(TtyFlags::OPENED)
                && self
                    .native
                    .requested_stop
                    != Some(QuiesceIntent::Close)
                && !self
                    .native
                    .is_closed()
            {
                self.pending_requests = true;
            }
            return;
        }
        self.pending_requests = false;
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::VT100_LIKE) {
            for (received, query) in [
                (TtyFlags::HAVE_DA, b"\x1b[c".as_slice()),
                (TtyFlags::HAVE_DA2, b"\x1b[>c"),
                (TtyFlags::HAVE_XDA, b"\x1b[>q"),
                (TtyFlags::HAVE_SYNC, b"\x1b[?2026$p"),
            ] {
                if !self
                    .flags
                    .contains(received)
                {
                    self.put_bytes(out, query);
                }
            }
            self.put_bytes(out, COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        } else {
            self.flags
                .insert(TtyFlags::ALL_REQUESTS);
        }
        self.last_requests = now;
    }

    /// Queues startup controls before marking STARTED, invalidating caches and clearing drag handlers.
    /// Ports the output portion of `tty_start_tty()`; clear-on-attach chooses alternate-screen entry
    /// versus scrolling existing contents away. Requires installed capabilities and projected client flags.
    fn start_output(&mut self, out: &mut TtyOutputContext<'_>, clear_on_attach: bool) {
        if clear_on_attach {
            self.put_code(out, TtyCode::TTYC_SMCUP);
            self.put_code(out, TtyCode::TTYC_CLEAR);
        } else if let Some(last_row) = self.last_row() {
            // The outer terminal can report u32::MAX rows in a size reply.
            let scrolled_rows = self
                .height
                .wrapping_add(1);
            self.put_code_ii(out, TtyCode::TTYC_CSR, 0, last_row as i32);
            self.put_code_ii(out, TtyCode::TTYC_CUP, 0, last_row as i32);
            if self
                .term()
                .has(TtyCode::TTYC_INDN)
            {
                self.put_code_i(out, TtyCode::TTYC_INDN, scrolled_rows as i32);
            } else if self
                .term()
                .has(TtyCode::TTYC_IND)
            {
                for _ in 0..scrolled_rows {
                    self.put_code(out, TtyCode::TTYC_IND);
                }
            } else {
                self.put_code(out, TtyCode::TTYC_CLEAR);
            }
        } else {
            self.put_code(out, TtyCode::TTYC_CLEAR);
        }
        self.put_code(out, TtyCode::TTYC_SMKX);
        if self
            .term()
            .needs_acs(out.flags())
        {
            crate::log_debug!("{}: using capabilities for ACS", LogBytes::new(out.name()));
            self.put_code(out, TtyCode::TTYC_ENACS);
        } else {
            crate::log_debug!("{}: using UTF-8 for ACS", LogBytes::new(out.name()));
        }
        self.put_code(out, TtyCode::TTYC_CNORM);
        if self
            .term()
            .has(TtyCode::TTYC_KMOUS)
        {
            self.put_bytes(out, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            self.put_bytes(out, b"\x1b[?1006l\x1b[?1005l");
        }
        if self
            .term()
            .has(TtyCode::TTYC_ENBP)
        {
            self.put_code(out, TtyCode::TTYC_ENBP);
        }
        if self
            .term()
            .flags()
            .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[?2031h\x1b[?996n");
        }
        crate::log_debug!("{}: start timer started", LogBytes::new(out.name()));
        self.flags
            .insert(TtyFlags::STARTED);
        self.invalidate_output(out);
        if self
            .cursor
            .colour()
            != Colour::Unset
        {
            self.force_cursor_colour_output(out, Colour::Unset);
        }
        self.mouse_drag
            .button = None;
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .release = None;
    }

    /// Enables supported margins, configured input modes and VT100 client controls, then invalidates drawing.
    /// Ports the output portion of `tty_update_features()`; records redraw for application after output ends.
    fn feature_output(&mut self, out: &mut TtyOutputContext<'_>, extended_keys: bool, focus_events: bool) {
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::DECSLRM) {
            self.put_code(out, TtyCode::TTYC_ENMG);
        }
        if extended_keys {
            self.put_code(out, TtyCode::TTYC_ENEKS);
        }
        if focus_events {
            self.put_code(out, TtyCode::TTYC_ENFCS);
        }
        self.put_code(out, TtyCode::TTYC_ENESC);
        out.redraw();
        self.invalidate_output(out);
    }

    /// Queues a missing pixel-size query before storing dimensions and invalidating drawing state.
    /// Ports the output portion of `tty_resize()`; only an opened, queryable VT100-like terminal with
    /// unknown cell pixels and no outstanding size query sends bytes. Dimensions are not clamped here.
    fn resize_output(&mut self, out: &mut TtyOutputContext<'_>, size: Size, cell_pixels: Size, queryable: bool) {
        if queryable
            && (cell_pixels.width == 0 || cell_pixels.height == 0)
            && self
                .flags
                .contains(TtyFlags::OPENED)
            && !self
                .flags
                .contains(TtyFlags::WINSIZE_QUERY)
            && self
                .term()
                .flags()
                .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[18t\x1b[14t");
            self.flags
                .insert(TtyFlags::WINSIZE_QUERY);
        }
        crate::log_debug!(
            "tty_resize: {} now {}x{} ({}x{})",
            LogBytes::new(out.name()),
            size.width,
            size.height,
            cell_pixels.width,
            cell_pixels.height
        );
        self.set_size(size, cell_pixels);
        self.invalidate_output(out);
    }

    /// Accepts colour-query repetition only when started and forced or more than thirty seconds elapsed.
    /// Port of `tty_repeat_requests()`; accepted repeats update the clock, set colour waits on VT100-like
    /// terminals and return true so the caller rearms startup expiry. Rejected repeats leave state unchanged.
    pub(in crate::tty) fn repeat_requests(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        now: i64,
        force: bool,
    ) -> bool {
        // A backward wall-clock step keeps C's unsigned elapsed-seconds comparison.
        let seconds = (now - self.last_requests()) as u32;
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return false;
        }
        if !force && seconds <= TTY_REQUEST_LIMIT {
            crate::log_debug!("{}: not repeating requests ({seconds} seconds)", LogBytes::new(out.name()));
            return false;
        }
        crate::log_debug!(
            "{}: {}repeating requests ({seconds} seconds)",
            LogBytes::new(out.name()),
            if force { "(force) " } else { "" }
        );
        self.last_requests = now;
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::VT100_LIKE) {
            self.put_bytes(out, COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        }
        crate::log_debug!("{}: start timer started", LogBytes::new(out.name()));
        true
    }

    /// Queues an OSC 52 query once while started, marking it outstanding before returning true.
    /// Port of `tty_clipboard_query()`; false means unstarted/already waiting, with no output or state change.
    /// The caller arms expiry for accepted queries after the output borrow ends.
    pub(in crate::tty) fn clipboard_query(&mut self, out: &mut TtyOutputContext<'_>) -> bool {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
            || self
                .flags
                .contains(TtyFlags::OSC52_QUERY)
        {
            return false;
        }
        self.put_code_ss(out, TtyCode::TTYC_MS, b"", b"?");
        self.flags
            .insert(TtyFlags::OSC52_QUERY);
        true
    }

    /// Moves the timers still armed under the previous transport epoch to the current one, unchanged.
    /// Deadline owners carry the epoch, but a C terminal's timers belong to the terminal and survive stop/start;
    /// after `stop` only the escape timer can still be armed.
    pub(crate) fn carry_deadlines(&self, deadlines: &DeadlineState, previous: Option<DeadlineOwner>) {
        let (Some(previous), Some(current)) = (
            previous,
            self.native
                .deadline_owner(),
        ) else {
            return;
        };
        if previous == current {
            return;
        }
        for kind in
            [DeadlineKind::TtyKey, DeadlineKind::TtyStart, DeadlineKind::TtyClipboard, DeadlineKind::TtyBlock]
        {
            deadlines.transfer(previous, current, kind);
        }
    }

    /// Disarms one deadline without retiring the other deadlines of this terminal epoch.
    pub fn cancel_deadline(&self, deadlines: &DeadlineState, kind: DeadlineKind) {
        let owner = self
            .native
            .deadline_owner()
            .expect("TTY deadline operation before resource registration");
        deadlines.disarm(owner, kind);
    }

    /// Arms/replaces one deadline for the registered terminal epoch using its retained dispatch order.
    /// Requires a registered native resource; the due instant is sampled now plus the caller's delay.
    pub fn arm_deadline(&mut self, deadlines: &DeadlineState, kind: DeadlineKind, delay: Duration) {
        let owner = self
            .native
            .deadline_owner()
            .expect("TTY deadline operation before resource registration");
        let order = self
            .deadlines
            .order(deadlines, kind);
        deadlines.arm(owner, kind, order, Instant::now() + delay);
    }

    /// Retires deadlines and transfers capabilities for release before keys, flags and buffers are cleared.
    pub fn take_close_term(&mut self, deadlines: &DeadlineState) -> Option<Box<TermCaps>> {
        self.pending_requests = false;
        self.retire_deadlines(deadlines);
        if self
            .flags
            .contains(TtyFlags::OPENED)
        {
            return self.take_term();
        }
        None
    }

    /// Clears keys, open state and buffers after the caller has explicitly released closing capabilities.
    /// Ports final cleanup from `tty_close()`/`tty_free()`; unopened terminals still clear their buffers.
    pub fn finish_close(&mut self) {
        if self
            .flags
            .contains(TtyFlags::OPENED)
        {
            *self.key_trie = KeyTrie::default();
            self.flags &= !TtyFlags::OPENED;
        }
        self.input
            .clear();
        self.output
            .clear();
    }
    /// Whether erase capabilities would lose an explicit requested or pane-default background.
    /// Port of `tty_fake_bce()`; true requires drawing spaces because the terminal lacks genuine BCE.
    pub(crate) fn fake_bce(&self, cell: &Cell, background: Colour) -> bool {
        !self
            .term()
            .flag(TtyCode::TTYC_BCE)
            && (!background.is_default_or_terminal()
                || !cell
                    .background
                    .is_default_or_terminal())
    }

    /// Identifies non-ASCII, non-tab cells eligible for non-UTF-8 terminal replacement.
    /// Ports the initial guards of `tty_check_codeset()`; tabs and single bytes below DEL are unchanged.
    fn needs_codeset(cell: &Cell) -> bool {
        !(cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                < 0x7f)
            && !cell
                .flags
                .contains(CellFlags::TAB)
    }

    /// Copies a cell for output, replacing unsupported UTF-8 with ACS or width-preserving underscores.
    /// Port of `tty_check_codeset()`; ASCII/tab cells and UTF-8 clients retain the original cell,
    /// and ACS replacement sets CHARSET without mutating the caller's cell.
    pub(crate) fn check_codeset_for(&self, cell: &Cell, flags: ClientFlags) -> Cell {
        if !Self::needs_codeset(cell) || flags.intersects(ClientFlags::UTF8) {
            return *cell;
        }
        let mut drawn = *cell;
        if let Some(acs) = tty_acs_reverse_get(&cell.character) {
            drawn.character = Utf8Char::from_byte(acs);
            drawn
                .attributes
                .insert(CellAttributes::CHARSET);
            return drawn;
        }
        let underscores = usize::from(
            cell.character
                .width(),
        )
        .min(Utf8Char::CAPACITY);
        drawn
            .character
            .set_bytes(&[b'_'; Utf8Char::CAPACITY][..underscores]);
        drawn
    }

    /// Resolves default colours before dimming: terminal reports precede theme-derived black/white.
    /// Port of `tty_dim_default_colour()`; explicit colours and defaults with unknown reports/theme are unchanged.
    pub(in crate::tty) fn dim_default_colour_for(
        &self,
        colour: Colour,
        foreground: bool,
        theme: ClientTheme,
    ) -> Colour {
        if !colour.is_default_or_terminal() {
            return colour;
        }
        if let Some(reported) = if foreground { self.fg } else { self.bg } {
            return reported;
        }
        let (light, dark) = (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black));
        if theme == ClientTheme::THEME_DARK {
            return if foreground { light } else { dark };
        }
        if theme == ClientTheme::THEME_LIGHT {
            return if foreground { dark } else { light };
        }
        colour
    }

    /// Copies the current viewport without exposing the terminal's cached fields.
    pub fn window_view(&self) -> (bool, Rect) {
        let viewport = self.viewport();
        (viewport.window_bigger, viewport.area)
    }

    /// Copies cached window visibility and offset geometry without consulting live window/client state.
    /// Carries the stored fields returned by `tty_window_offset()`; status-line adjustment is already resolved.
    pub fn viewport(&self) -> TtyViewport {
        TtyViewport {
            window_bigger: self.window_bigger,
            area: Rect {
                origin: Point {
                    x: self.offset_x,
                    y: self.offset_y,
                },
                size: Size {
                    width: self.offset_width,
                    height: self.offset_height,
                },
            },
        }
    }

    /// Whether the terminal will wrap to the requested pane position without an explicit cursor move.
    /// Ports the wrap predicate of `tty_cursor_pane_unless_wrap()`; requires a full-width wrapped target,
    /// automatic margins and a cached cursor past the right edge but not at the scroll-region bottom.
    pub(in crate::tty) fn will_wrap(&self, context: &DrawingFacts, position: Point) -> bool {
        let term = self.term();
        let offset = context.terminal_offset();
        context.flags().contains(DrawingFlags::WRAPPED)
            && self.full_width(context)
            && !term.flags().contains(TermFlags::NO_AM)
            && offset.x + position.x as i32 == 0
            && i64::from(offset.y + position.y as i32) == i64::from(self.cursor.row().map_or(0, |row| row + 1))
            // C also treats its unknown-column sentinel as past the right edge.
            && self.cursor_x.is_none_or(|x| x >= self.width)
            && self.cursor.row() != Some(self.cursor.region().lower)
    }

    /// Advances the cached cursor by display columns, preserving the automatic-margin position.
    /// Ports cursor accounting from `tty_putn()`; a single wrap advances the row, a larger overrun
    /// forgets both coordinates, and terminal-reported dimensions retain C's wrapping arithmetic.
    pub(in crate::tty) fn advance_cursor(&mut self, width: u32) {
        let end = match self.cursor_x {
            // Terminal-reported dimensions can wrap independently of bounded pane sizes.
            Some(x) => x.wrapping_add(width),
            None => {
                let Some(end) = width.checked_sub(1) else { return };
                end
            }
        };
        if end > self.width {
            let next_x = end - self.width;
            if next_x > self.width {
                self.cursor_x = None;
                self.cursor
                    .set_row(None);
            } else {
                self.cursor_x = Some(next_x);
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
        } else {
            self.cursor_x = Some(end);
        }
    }
}

/// Bytes collected for one run before it is written out.
const LINE_BUFFER_SIZE: usize = 1000;

/// How many cells can be cleared instead of written, bounded by the remaining span.
/// Port of `tty_draw_line_get_empty()`; selected/styled/linked cells cannot join a blank run,
/// while padding, cleared cells and tabs preserve the upstream width and background rules.
fn clearable_cells(cell: &Cell, last: &Cell, available: u32) -> u32 {
    let width = u32::from(
        cell.character
            .width(),
    );
    if width > available {
        return available;
    }
    if cell
        .flags
        .contains(CellFlags::PADDING)
        || width == 0
    {
        return 1;
    }
    if cell
        .flags
        .contains(CellFlags::SELECTED)
    {
        return 0;
    }
    if cell.background != last.background
        || cell.underline_colour != last.underline_colour
        || !cell
            .attributes
            .is_empty()
        || cell
            .link
            .is_some()
    {
        return 0;
    }
    if cell
        .flags
        .contains(CellFlags::CLEARED)
    {
        1
    } else if cell
        .flags
        .contains(CellFlags::TAB)
    {
        width
    } else if cell
        .character
        .as_bytes()
        == b" "
    {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    mod tty_cursor {
        use crate::server::client_terminal::create_term;
        use crate::tty::TtyOutputCommand;
        use crate::tty::test_support::{Fixture, tty_bytes};

        #[test]
        fn unknown_cursor_uses_absolute_position_and_zero_width_has_no_last_column() {
            use crate::app::role::server::tests::message::global_options_guard;
            use crate::config::options::OptionDef;

            let _guard = global_options_guard();
            let fixture = Fixture::new();
            let clients = fixture
                .core()
                .client_borrow();
            {
                let globals = fixture
                    .core()
                    .mux_borrow()
                    .globals();
                let mut global_options = globals
                    .global_options()
                    .borrow_mut();
                for name in [c"terminal-overrides", c"terminal-features"] {
                    let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                    global_options.set_default(definition, None);
                }
            }
            let caps =
                [bstr::BString::from(b"clear=\x1B[H\x1B[2J"), bstr::BString::from(b"cup=\x1B[%i%p1%d;%p2%dH")];
            let core = &**fixture.core();
            let term = create_term(core.server_borrow(), fixture.client_key(), b"test", &caps)
                .expect("test terminal has clear and cup");
            fixture.with_registered_tty(|terminal| {
                terminal.install_term(term);
                terminal.set_cursor_x(None);
                terminal
                    .cursor_mut()
                    .set_row(None);
            });
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Cursor(3, 4));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\x1B[5;4H");
            fixture.with_registered_tty(|terminal| {
                assert_eq!(
                    (
                        terminal.cursor_column(),
                        terminal
                            .cursor()
                            .row()
                    ),
                    (Some(3), Some(4))
                );

                terminal
                    .output
                    .clear();
                terminal.set_cursor_x(Some(3));
                terminal
                    .cursor_mut()
                    .set_row(None);
                let cursor = terminal.cursor_mut();
                cursor.set_region(
                    cursor
                        .region()
                        .upper,
                    23,
                );
            });
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Cursor(0, 0));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\r\n");
            fixture.with_registered_tty(|terminal| {
                assert_eq!(
                    (
                        terminal.cursor_column(),
                        terminal
                            .cursor()
                            .row()
                    ),
                    (Some(0), Some(0))
                );

                terminal.width = 0;
                assert_eq!(terminal.last_column(), None);
                assert_eq!(terminal.last_row(), Some(23));
                terminal
                    .output
                    .clear();
            });
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Cursor(0, 0));
            assert!(tty_bytes(fixture.core(), fixture.client_key()).is_empty());
            let term = fixture.with_registered_tty(|terminal| terminal.take_term());
            drop(term);
        }

        mod motion_choices {
            use super::super::super::{TtyCursor, TtyRegion};

            /// Given cached margins, when the cursor cache is invalidated, then no stale bound remains usable.
            #[test]
            fn invalidation_forgets_every_region_bound() {
                // Given
                let mut cursor = TtyCursor::new();
                cursor.set_region(2, 18);
                cursor.set_margins(3, 70);
                // When
                cursor.invalidate_region();
                // Then
                assert_eq!(
                    cursor.region(),
                    TtyRegion {
                        upper: u32::MAX,
                        lower: u32::MAX,
                        left: u32::MAX,
                        right: u32::MAX,
                    },
                    "invalidated region {:?}",
                    cursor.region()
                );
            }
        }
    }

    mod raw_output {
        use super::super::{GRID_DEFAULT_CELL, TermCaps, TtyFlags};
        use crate::emulator::drawing_context::DrawingContext;
        use crate::emulator::screen_output::ScreenOutputCommand;
        use crate::tty::TtyOutputCommand;
        use crate::tty::test_support::{Fixture, tty_bytes};

        /// A live, unopened terminal with a registered client, without terminal capabilities.
        fn execute_raw(fixture: &Fixture, bytes: &[u8]) {
            fixture
                .core()
                .client_borrow()
                .output()
                .send(
                    fixture.client_key(),
                    TtyOutputCommand::Command(ScreenOutputCommand::RawString(bytes), &DrawingContext::default()),
                );
        }

        /// Given raw non-UTF-8 bytes, when sent, then output preserves every byte and invalidates drawing state.
        #[test]
        fn raw_bytes_keep_order_and_invalidate_the_terminal() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| {
                tty.install_term(Box::new(TermCaps::new(b"test", None)));
                tty.set_cursor_x(Some(3));
            });
            // When
            execute_raw(&fixture, b"first\0\xff");
            execute_raw(&fixture, b"second");
            // Then
            let output = tty_bytes(fixture.core(), fixture.client_key());
            assert_eq!(output, b"first\0\xffsecond", "raw output {output:?}");
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.cursor_column(), None, "raw output must forget the cursor");
                assert_eq!(
                    *tty.attributes
                        .current(),
                    GRID_DEFAULT_CELL,
                    "raw output must forget attributes"
                );
                assert!(
                    tty.flags()
                        .contains(TtyFlags::NO_BLOCK),
                    "raw output must not be discarded later"
                );
            });
        }
    }

    mod tty_output {
        use super::super::{Tty, TtyFlags};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::colour::{Colour, ThemeColour};
        use crate::kernel::theme::ClientTheme;
        use crate::tty::{TtyOutputContext, TtyOutputOptions};

        /// Given blocked safe output and an already borrowed log, when bytes arrive, then the log is untouched.
        #[test]
        fn blocked_safe_output_does_not_borrow_the_log() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tty = Tty::new();
            tty.insert_flags(TtyFlags::BLOCK);
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            let tty_state = core
                .client_borrow()
                .tty();
            let _held_log = tty_state
                .tty_log()
                .borrow_mut();
            let mut out = TtyOutputContext::new(
                tty_state,
                b"blocked",
                ClientFlags::empty(),
                ClientTheme::THEME_UNKNOWN,
                &colours,
                (&mut written, &mut discarded),
                TtyOutputOptions::resolve(false),
            );
            // When
            tty.add(&mut out, b"\0\xff");
            // Then
            assert_eq!(
                tty.output
                    .discarded(),
                2,
                "safe output lost discarded bytes"
            );
            assert_eq!(tty.output_len(), 0, "blocked bytes were queued");
            assert_eq!((written, discarded), (0, 0), "blocked output reached client counters");
        }
    }

    mod tty_native {
        use super::super::{
            DeadlineOwner, QuiesceIntent, Rc, ResourceEpoch, ResourceId, TransportProgress, Tty, TtyNative,
            TtyNativeLifecycle,
        };
        use crate::kernel::client_flags::ClientFlags;

        mod registration {
            use super::*;
            use crate::kernel::identity::IoEpoch;

            /// Given an unopened transport, when registered, then its resource and deadline share one epoch.
            #[test]
            fn registration_sets_the_resource_and_deadline_owner() {
                // Given
                let resource = ResourceId::new(1, 1).unwrap();
                let source = ResourceEpoch::new(resource, IoEpoch::INITIAL);
                let mut native = TtyNative::default();
                assert_eq!(
                    native.lifecycle,
                    TtyNativeLifecycle::Unregistered,
                    "unopened transport is registered"
                );
                assert_eq!(native.source(), None, "unopened transport has a source");
                assert_eq!(native.resource(), None, "unopened transport has a resource");
                assert_eq!(native.deadline_owner(), None, "unopened transport has a deadline owner");

                // When
                native.register(source, Rc::new(TransportProgress::default()));

                // Then
                assert_eq!(native.source(), Some(source), "registration changed the source");
                assert_eq!(native.resource(), Some(resource), "registration changed the resource");
                assert_eq!(native.lifecycle, TtyNativeLifecycle::Idle, "registration did not become idle");
                assert_eq!(
                    native.deadline_owner(),
                    Some(DeadlineOwner::Tty {
                        resource,
                        epoch: IoEpoch::INITIAL,
                    }),
                    "deadline owner differs from transport"
                );
            }
        }

        mod close_request {
            use super::*;

            /// C tty.c:453-519,523-546 stops without freeing capabilities; only final close releases terminal storage.
            #[test]
            fn stop_and_close_request_keep_term_and_buffers_until_final_cleanup() {
                use crate::platform::pty::open_pty;
                use crate::server::client_terminal::create_term;
                use crate::tty::TtyFlags;
                use crate::tty::test_support::Fixture;
                use bstr::BString;
                use std::os::fd::AsFd;

                let mut fixture = Fixture::new();
                let (_master, slave) = open_pty(None, None)
                    .unwrap()
                    .into_parts();
                let client = fixture.client_key();
                let id = fixture.with_tty(|core, tty| {
                    tty.initialize_from_fd(slave.as_fd())
                        .unwrap();
                    let term = create_term(
                        core.server_borrow(),
                        client,
                        b"stop-close",
                        &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
                    )
                    .unwrap();
                    let id = term
                        .term_id()
                        .unwrap();
                    tty.install_term(term);
                    tty.flags = TtyFlags::OPENED | TtyFlags::STARTED;
                    tty.feed_input(b"pending-input");
                    assert!(
                        tty.output
                            .queue(b"pending-output", false)
                    );
                    tty.flags
                        .insert(TtyFlags::BLOCK);

                    tty.stop(
                        core.mux_borrow()
                            .deadlines(),
                        core.client_borrow()
                            .tty()
                            .tparm_variables(),
                        false,
                        ClientFlags::empty(),
                    );
                    assert_eq!(
                        tty.native
                            .stop_intent(),
                        Some(QuiesceIntent::Suspend)
                    );
                    assert!(
                        tty.native
                            .has_restore_plan()
                    );
                    assert!(
                        !tty.flags
                            .intersects(TtyFlags::STARTED | TtyFlags::BLOCK)
                    );
                    assert!(
                        tty.flags
                            .contains(TtyFlags::OPENED)
                    );
                    assert_eq!(
                        tty.term()
                            .term_id(),
                        Some(id)
                    );
                    assert_eq!(tty.input(), b"pending-input");
                    assert_eq!(tty.output_len(), b"pending-output".len());

                    tty.request_close(
                        core.mux_borrow()
                            .deadlines(),
                        core.client_borrow()
                            .tty()
                            .tparm_variables(),
                        false,
                        ClientFlags::empty(),
                        true,
                    );
                    assert_eq!(
                        tty.native
                            .stop_intent(),
                        Some(QuiesceIntent::Close)
                    );
                    assert!(
                        tty.native
                            .notify_closed
                    );
                    assert!(
                        tty.native
                            .has_restore_plan()
                    );
                    assert_eq!(
                        tty.term()
                            .term_id(),
                        Some(id)
                    );
                    assert!(
                        tty.flags
                            .contains(TtyFlags::OPENED)
                    );
                    assert_eq!(tty.input(), b"pending-input");
                    assert_eq!(tty.output_len(), b"pending-output".len());
                    id
                });
                let tty_state = fixture
                    .core()
                    .client_borrow()
                    .tty();
                assert_eq!(tty_state.terms_newest_first(), [id]);

                let term = fixture.with_tty(|core, tty| {
                    tty.take_close_term(
                        core.mux_borrow()
                            .deadlines(),
                    )
                });
                term.unwrap()
                    .release(
                        fixture
                            .core()
                            .client_borrow()
                            .tty(),
                    );
                fixture
                    .tty_mut()
                    .finish_close();
                let tty_state = fixture
                    .core()
                    .client_borrow()
                    .tty();
                assert!(
                    tty_state
                        .terms_newest_first()
                        .is_empty()
                );
                assert!(
                    !fixture
                        .tty()
                        .has_term()
                );
                assert!(
                    !fixture
                        .tty()
                        .flags
                        .contains(TtyFlags::OPENED)
                );
                assert!(
                    fixture
                        .tty()
                        .input()
                        .is_empty()
                );
                assert_eq!(
                    fixture
                        .tty()
                        .output_len(),
                    0
                );
            }

            /// Given a terminal already closed, when close is repeated, then no new stop is submitted.
            #[test]
            fn repeated_close_of_a_closed_terminal_is_idle() {
                // Given
                let mut terminal = Tty::new();
                terminal
                    .native_mut()
                    .lifecycle = TtyNativeLifecycle::Closed;
                // When
                let core = crate::app::core::test_support::test_core();
                terminal.request_close(
                    core.mux_borrow()
                        .deadlines(),
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    false,
                    ClientFlags::empty(),
                    true,
                );
                // Then
                assert_eq!(
                    terminal
                        .native()
                        .stop_intent(),
                    None,
                    "closed terminal restarted teardown"
                );
            }

            /// Given a requested peer notification, when close is requested again, then notification is not lost.
            #[test]
            fn repeated_close_keeps_the_peer_notification() {
                // Given
                let mut native = TtyNative::default();
                native.request_close(true);
                // When
                native.request_close(false);
                // Then
                assert_eq!(native.requested_stop, Some(QuiesceIntent::Close), "close intent changed");
                assert!(native.notify_closed, "repeated close lost notification");
                assert_eq!(native.lifecycle, TtyNativeLifecycle::Unregistered, "request advanced lifecycle");
            }
        }

        mod native_storage {
            use super::*;

            /// Given pending input and transport state, when the tty moves, then its owner retains both.
            #[test]
            fn moving_a_tty_preserves_input_and_transport_state() {
                // Given
                let mut tty = Tty::new();
                tty.feed_input(b"\xff\0\x1b[");
                tty.native_mut()
                    .lifecycle = TtyNativeLifecycle::Suspended;
                tty.native_mut()
                    .pending_lock = Some(b"lock\xff".to_vec());
                // When
                let mut moved = tty;
                moved.feed_input(b"A");
                // Then
                assert_eq!(moved.input(), b"\xff\0\x1b[A", "moving lost pending input");
                assert_eq!(
                    moved
                        .native()
                        .lifecycle,
                    TtyNativeLifecycle::Suspended,
                    "transport lifecycle changed"
                );
                assert_eq!(
                    moved
                        .native()
                        .pending_lock
                        .as_deref(),
                    Some(b"lock\xff".as_slice()),
                    "pending lock changed"
                );
                assert!(
                    moved
                        .saved_termios()
                        .is_none(),
                    "moving changed unopened termios state"
                );
            }
        }
    }

    mod tty_deadlines {
        use super::super::{DeadlineDispatchOrder, DeadlineKind, TtyDeadlines};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::identity::IoEpoch;
        use crate::runtime::DueDeadline;
        use crate::runtime::flow::{ResourceEpoch, TransportProgress};
        use crate::server::client_terminal;
        use crate::tty::test_support::Fixture;
        use crate::tty::{Tty, TtyFlags};
        use std::rc::Rc;
        use std::time::Duration;
        use tokio::time::Instant;

        mod dispatch_orders {
            use super::*;
            use crate::runtime::deadline_state::DeadlineState;

            /// Given two TTYs, when requesting each deadline rank repeatedly, then ranks stay distinct and stable.
            #[test]
            fn ranks_are_unique_and_retained() {
                // Given
                let deadlines = DeadlineState::new();
                let mut first = TtyDeadlines::default();
                let mut second = TtyDeadlines::default();
                let kinds = [
                    DeadlineKind::TtyKey,
                    DeadlineKind::TtyStart,
                    DeadlineKind::TtyClipboard,
                    DeadlineKind::TtyBlock,
                ];

                // When
                assert!(
                    first
                        .orders
                        .is_none(),
                    "unarmed TTY has no dispatch ranks"
                );
                let first_orders = kinds.map(|kind| first.order(&deadlines, kind));
                let second_orders = kinds.map(|kind| second.order(&deadlines, kind));

                // Then
                for (index, kind) in kinds
                    .into_iter()
                    .enumerate()
                {
                    assert_eq!(first.order(&deadlines, kind), first_orders[index], "first TTY {kind:?}");
                    assert_eq!(second.order(&deadlines, kind), second_orders[index], "second TTY {kind:?}");
                    assert!(!second_orders.contains(&first_orders[index]), "rank shared by both TTYs");
                    assert!(
                        !first_orders[..index].contains(&first_orders[index]),
                        "rank shared by deadline kinds"
                    );
                }
                assert_eq!(deadlines.new_deadline_order(), DeadlineDispatchOrder::new(9).unwrap());
            }
        }

        mod clipboard_timeout {
            use super::*;

            /// Given an outstanding clipboard and size query, when the clipboard deadline expires, then only it ends.
            #[test]
            fn expiration_keeps_other_queries_pending() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = Fixture::new();
                fixture.with_registered_tty(|tty| {
                    tty.flags
                        .insert(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
                });
                let owner = fixture.owner();
                let mux = fixture
                    .core()
                    .mux_borrow();
                let revision = mux
                    .deadlines()
                    .arm(
                        owner,
                        DeadlineKind::TtyClipboard,
                        DeadlineDispatchOrder::new(99).unwrap(),
                        Instant::now(),
                    );
                let due = DueDeadline {
                    owner,
                    kind: DeadlineKind::TtyClipboard,
                    revision,
                };
                // When
                client_terminal::handle_deadline(
                    fixture
                        .core()
                        .server_borrow(),
                    fixture.client_key(),
                    due,
                );
                // Then
                let flags = fixture.with_registered_tty(|tty| tty.flags);
                assert!(!flags.contains(TtyFlags::OSC52_QUERY), "clipboard wait ended");
                assert!(flags.contains(TtyFlags::WINSIZE_QUERY), "size wait remains");
            }
        }

        #[test]
        fn callback_rearm_and_cancel_are_immediate() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = Fixture::new();
            let owner = fixture.owner();
            fixture.with_tty(|core, tty| {
                tty.arm_deadline(
                    core.mux_borrow()
                        .deadlines(),
                    DeadlineKind::TtyBlock,
                    Duration::from_secs(1),
                )
            });
            let orders = fixture
                .tty()
                .deadlines
                .orders;
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                mux.deadlines()
                    .is_armed(owner, DeadlineKind::TtyBlock),
                "initial block deadline"
            );
            assert!(
                mux.deadlines()
                    .disarm(owner, DeadlineKind::TtyBlock),
                "initial disarm"
            );
            let revision = mux
                .deadlines()
                .arm(owner, DeadlineKind::TtyBlock, DeadlineDispatchOrder::new(99).unwrap(), Instant::now());
            assert!(
                mux.deadlines()
                    .disarm(owner, DeadlineKind::TtyBlock),
                "due block deadline disarm"
            );
            fixture.with_registered_tty(|tty| {
                tty.output
                    .queue(&[0; 300], true);
            });
            client_terminal::handle_deadline(
                fixture
                    .core()
                    .server_borrow(),
                fixture.client_key(),
                DueDeadline {
                    owner,
                    kind: DeadlineKind::TtyBlock,
                    revision,
                },
            );
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                mux.deadlines()
                    .is_armed(owner, DeadlineKind::TtyBlock),
                "callback rearm"
            );
            fixture.with_tty(|core, tty| {
                tty.cancel_deadline(
                    core.mux_borrow()
                        .deadlines(),
                    DeadlineKind::TtyBlock,
                )
            });
            assert_eq!(
                fixture
                    .tty()
                    .deadlines
                    .orders,
                orders,
                "disarm retains dispatch ranks"
            );
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                !mux.deadlines()
                    .is_armed(owner, DeadlineKind::TtyBlock),
                "callback cancel"
            );
        }

        #[test]
        fn stop_resume_and_free_retire_each_epoch_owner() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = Fixture::new();
            let first_owner = fixture.owner();
            let orders = fixture.with_tty(|core, tty| {
                let mux = core.mux_borrow();
                tty.flags
                    .insert(TtyFlags::STARTED);
                tty.arm_deadline(mux.deadlines(), DeadlineKind::TtyKey, Duration::from_secs(1));
                tty.arm_deadline(mux.deadlines(), DeadlineKind::TtyStart, Duration::from_secs(1));
                tty.arm_deadline(mux.deadlines(), DeadlineKind::TtyClipboard, Duration::from_secs(1));
                tty.arm_deadline(mux.deadlines(), DeadlineKind::TtyBlock, Duration::from_secs(1));
                let orders = tty
                    .deadlines
                    .orders;
                tty.stop(
                    mux.deadlines(),
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    false,
                    ClientFlags::empty(),
                );
                assert_eq!(
                    tty.deadlines
                        .orders,
                    orders,
                    "stop retains dispatch ranks"
                );
                orders
            });
            let mux = fixture
                .core()
                .mux_borrow();
            // C `tty_stop_tty` deletes the start, clipboard and block timers but leaves the key timer: a buffered
            // partial key still expires (and is dropped by the suspended client) instead of joining the next key.
            assert!(
                mux.deadlines()
                    .is_armed(first_owner, DeadlineKind::TtyKey),
                "stop keeps the key deadline"
            );
            for kind in [DeadlineKind::TtyStart, DeadlineKind::TtyClipboard, DeadlineKind::TtyBlock] {
                assert!(
                    !mux.deadlines()
                        .is_armed(first_owner, kind),
                    "stopped {kind:?} deadline"
                );
            }
            let resource = fixture
                .tty()
                .native
                .resource()
                .unwrap();
            fixture
                .tty_mut()
                .native
                .register(
                    ResourceEpoch::new(
                        resource,
                        IoEpoch::INITIAL
                            .checked_next()
                            .unwrap(),
                    ),
                    Rc::new(TransportProgress::default()),
                );
            let resumed_owner = fixture.owner();
            // Resuming changes the epoch; the escape timer keeps running, as the C timer does across stop/start.
            fixture.with_tty(|core, tty| {
                tty.carry_deadlines(
                    core.mux_borrow()
                        .deadlines(),
                    Some(first_owner),
                )
            });
            assert_eq!(
                fixture
                    .tty()
                    .deadlines
                    .orders,
                orders,
                "new epoch retains dispatch ranks"
            );
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                mux.deadlines()
                    .is_armed(resumed_owner, DeadlineKind::TtyKey),
                "resumed key deadline"
            );
            assert!(
                !mux.deadlines()
                    .is_armed(first_owner, DeadlineKind::TtyKey),
                "carried away from the old epoch"
            );
            // C `tty_close` deletes the key timer after stopping.
            fixture.with_tty(|core, tty| {
                tty.request_close(
                    core.mux_borrow()
                        .deadlines(),
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    false,
                    ClientFlags::empty(),
                    false,
                );
            });
            let mux = fixture
                .core()
                .mux_borrow();
            assert!(
                !mux.deadlines()
                    .is_armed(resumed_owner, DeadlineKind::TtyKey),
                "freed epoch deadline"
            );
        }

        #[test]
        fn stop_of_an_unstarted_terminal_changes_nothing() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = Fixture::new();
            let owner = fixture.owner();
            fixture.with_tty(|core, tty| {
                let mux = core.mux_borrow();
                tty.arm_deadline(mux.deadlines(), DeadlineKind::TtyKey, Duration::from_secs(1));
                tty.stop(
                    mux.deadlines(),
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    false,
                    ClientFlags::empty(),
                );
            });
            let mux = fixture
                .core()
                .mux_borrow();
            // C `tty_stop_tty` returns before touching any timer when the terminal never started.
            assert!(
                mux.deadlines()
                    .is_armed(owner, DeadlineKind::TtyKey)
            );
            assert_eq!(
                fixture
                    .tty()
                    .native()
                    .stop_intent(),
                None
            );
            assert!(
                !fixture
                    .tty()
                    .native()
                    .has_restore_plan()
            );
        }

        #[test]
        #[should_panic(expected = "TTY deadline operation before resource registration")]
        fn arm_before_resource_registration_is_not_silently_discarded() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let mut tty = Tty::new();
            tty.arm_deadline(
                core.mux_borrow()
                    .deadlines(),
                DeadlineKind::TtyKey,
                Duration::from_secs(1),
            );
        }
    }

    use super::*;

    mod drawing_output {
        use super::*;
        use crate::emulator::screen::Screen;
        use crate::tty::test_support::{Fixture, tty_bytes};

        fn underline_fixture() -> Fixture {
            let fixture = Fixture::new();
            let core = fixture.core();
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(extended_keys, None);
            fixture.with_registered_tty(|tty| {
                let mut term = Box::new(TermCaps::new(b"underline", None));
                for capability in [
                    b"colors=256".as_slice(),
                    b"AX",
                    b"setaf=\\E[3%p1%dm",
                    b"setab=\\E[4%p1%dm",
                    b"Setulc1=\\E[58::5::%p1%dm",
                    b"Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
                    b"ol=\\E[59m",
                    b"bold=\\E[1m",
                    b"sgr0=\\E[m\\017",
                    b"cup=\\E[%i%p1%d;%p2%dH",
                    b"ech=\\E[%p1%dX",
                ] {
                    term.apply(capability, true);
                }
                tty.install_term(term);
                tty.set_size(
                    Size {
                        width: 24,
                        height: 5,
                    },
                    Size::default(),
                );
                tty.attributes
                    .invalidate();
                tty.cursor_x = Some(0);
                tty.cursor
                    .set_row(Some(0));
            });
            fixture
        }

        fn underline_cell(byte: u8, colour: Colour) -> Cell {
            Cell {
                character: Utf8Char::from_byte(byte),
                underline_colour: colour,
                ..GRID_DEFAULT_CELL
            }
        }

        fn emit_cell(fixture: &Fixture, cell: &Cell) {
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Cell(cell, CellStyle::default()));
        }

        fn emit_line(fixture: &Fixture, cells: &[Cell]) {
            let core = fixture.core();
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                24,
                1,
                0,
            );
            for (x, cell) in cells
                .iter()
                .enumerate()
            {
                screen
                    .grid_mut()
                    .view_set_cell(x as u32, 0, cell);
            }
            core.client_borrow()
                .output()
                .send(
                    fixture.client_key(),
                    TtyOutputCommand::DrawLine {
                        screen: &screen,
                        source: Point {
                            x: 0,
                            y: 0,
                        },
                        count: cells.len() as u32,
                        destination: Point {
                            x: 0,
                            y: 0,
                        },
                        style: None,
                    },
                );
        }

        #[test]
        fn palette_underline_is_reset_between_output_batches() {
            let fixture = underline_fixture();
            emit_cell(&fixture, &underline_cell(b'A', Colour::Palette(9)));
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Reset);
            emit_cell(&fixture, &underline_cell(b'B', Colour::Default));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\x1b[58:5:9mA\x1b[m\x0fB");
        }

        #[test]
        fn palette_underline_is_cleared_within_one_output_batch() {
            let fixture = underline_fixture();
            emit_cell(&fixture, &underline_cell(b'A', Colour::Palette(9)));
            emit_cell(&fixture, &underline_cell(b'B', Colour::Default));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\x1b[58:5:9mA\x1b[59mB");
        }

        #[test]
        fn rgb_underline_is_reset_between_output_batches() {
            let fixture = underline_fixture();
            emit_cell(&fixture, &underline_cell(b'A', Colour::Rgb(255, 0, 0)));
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Reset);
            emit_cell(&fixture, &underline_cell(b'B', Colour::Default));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\x1b[58:2:255:0:0mA\x1b[m\x0fB");
        }

        #[test]
        fn foreground_changes_do_not_repeat_palette_underline() {
            let fixture = underline_fixture();
            let mut cell = underline_cell(b'A', Colour::Palette(9));
            cell.foreground = Colour::Basic(AnsiColour::Black);
            emit_cell(&fixture, &cell);
            cell.character = Utf8Char::from_byte(b'B');
            cell.foreground = Colour::Basic(AnsiColour::Red);
            emit_cell(&fixture, &cell);
            let clients = fixture
                .core()
                .client_borrow();
            clients
                .output()
                .send(fixture.client_key(), TtyOutputCommand::Reset);
            assert_eq!(
                tty_bytes(fixture.core(), fixture.client_key()),
                b"\x1b[30m\x1b[58:5:9mA\x1b[31mB\x1b[m\x0f"
            );
        }

        #[test]
        fn removing_bold_still_resets_underline_colour() {
            let fixture = underline_fixture();
            let mut cell = underline_cell(b'A', Colour::Palette(9));
            cell.attributes = CellAttributes::BRIGHT;
            emit_cell(&fixture, &cell);
            emit_cell(&fixture, &underline_cell(b'B', Colour::Default));
            assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), b"\x1b[58:5:9m\x1b[1mA\x1b[m\x0fB");
        }

        #[test]
        fn full_line_runs_preserve_changes_only_in_underline_colour() {
            for (colour, prefix) in [
                (Colour::Palette(9), b"\x1b[58:5:9m".as_slice()),
                (Colour::Rgb(255, 0, 0), b"\x1b[58:2:255:0:0m".as_slice()),
            ] {
                let fixture = underline_fixture();
                emit_line(&fixture, &[underline_cell(b'A', colour), underline_cell(b'B', Colour::Default)]);
                let expected = [prefix, b"A\x1b[59mB"].concat();
                assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), expected, "{colour:?}");
            }
        }

        #[test]
        fn blank_erase_runs_stop_at_underline_colour_changes() {
            for (colour, prefix) in [
                (Colour::Palette(9), b"\x1b[58:5:9m".as_slice()),
                (Colour::Rgb(255, 0, 0), b"\x1b[58:2:255:0:0m".as_slice()),
            ] {
                let fixture = underline_fixture();
                let mut cells = [GRID_DEFAULT_CELL; 24];
                cells[..12].fill(underline_cell(b' ', colour));
                emit_line(&fixture, &cells);
                let expected = [prefix, b" \x1b[11X\x1b[59m\x1b[1;13H \x1b[11X"].concat();
                assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), expected, "{colour:?}");
            }
        }

        #[test]
        fn black_underline_reset_sentinel_keeps_the_requested_colour() {
            let fixture = underline_fixture();
            emit_cell(&fixture, &underline_cell(b'A', Colour::Rgb(255, 0, 0)));
            emit_cell(&fixture, &underline_cell(b'B', Colour::Basic(AnsiColour::Black)));
            emit_cell(&fixture, &underline_cell(b'C', Colour::Default));
            assert_eq!(
                tty_bytes(fixture.core(), fixture.client_key()),
                b"\x1b[58:2:255:0:0mA\x1b[m\x0f\x1b[58:5:0mB\x1b[59mC",
            );
        }

        #[test]
        fn wrapped_line_requires_the_cursor_on_the_preceding_terminal_row() {
            for row in [None, Some(UNKNOWN_ROW), Some(0), Some(3), Some(4), Some(5)] {
                let fixture = Fixture::new();
                let core = fixture.core();
                let definition =
                    crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys option");
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(definition, None);
                let mut screen = Screen::default();
                screen.init(
                    core.ui_borrow()
                        .screen_resources(),
                    20,
                    2,
                    0,
                );
                screen
                    .grid_mut()
                    .view_set_cells(0, 1, &GRID_DEFAULT_CELL, b"AAAAAAAAAAAAAAAAAAAA");
                screen
                    .grid_mut()
                    .line_mut(0)
                    .insert_flags(LineFlags::WRAPPED);
                fixture.with_registered_tty(|tty| {
                    let mut term = Box::new(TermCaps::new(b"wrap", None));
                    term.apply(b"cup=\\E[%i%p1%d;%p2%dH", true);
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 10,
                        },
                        Size::default(),
                    );
                    tty.attributes
                        .invalidate();
                    tty.cursor_x = Some(20);
                    tty.cursor
                        .set_row(row);
                });
                core.client_borrow()
                    .output()
                    .send(
                        fixture.client_key(),
                        TtyOutputCommand::DrawLine {
                            screen: &screen,
                            source: Point {
                                x: 0,
                                y: 1,
                            },
                            count: 20,
                            destination: Point {
                                x: 0,
                                y: 5,
                            },
                            style: None,
                        },
                    );
                let bytes = tty_bytes(core, fixture.client_key());
                let expected = if row == Some(4) {
                    b"AAAAAAAAAAAAAAAAAAAA".as_slice()
                } else {
                    b"\x1b[6;1HAAAAAAAAAAAAAAAAAAAA".as_slice()
                };
                assert_eq!(bytes, expected, "cursor row {row:?}");
            }
        }

        #[test]
        fn application_escape_output_uses_only_the_terminal_capability() {
            for capability in [b"".as_slice(), b"Enesc=\\E[?7727h"] {
                let fixture = Fixture::new();
                fixture.with_registered_tty(|tty| {
                    let mut term = Box::new(TermCaps::new(b"appesc", None));
                    term.apply(capability, true);
                    tty.install_term(term);
                });
                let clients = fixture
                    .core()
                    .client_borrow();
                clients
                    .output()
                    .send(
                        fixture.client_key(),
                        TtyOutputCommand::Features {
                            extended_keys: false,
                            focus_events: false,
                        },
                    );
                let expected = if capability.is_empty() {
                    b"".as_slice()
                } else {
                    b"\x1b[?7727h"
                };
                assert_eq!(tty_bytes(fixture.core(), fixture.client_key()), expected);
            }
        }
    }

    mod background_erase {
        use super::*;
        use crate::tty::term::TermCaps;

        /// Given a terminal without BCE, when erasing, then only explicit backgrounds need drawn spaces.
        #[test]
        fn explicit_backgrounds_need_spaces_without_bce() {
            // Given
            let mut tty = Tty::new();
            tty.term = Some(Box::new(TermCaps::new(b"test", None)));
            let explicit_cell = Cell {
                background: Colour::Palette(42),
                ..GRID_DEFAULT_CELL
            };
            // When / Then
            assert!(!tty.fake_bce(&GRID_DEFAULT_CELL, Colour::Default), "default backgrounds may be erased");
            assert!(
                tty.fake_bce(&explicit_cell, Colour::Default),
                "the cell's explicit background needs spaces"
            );
            assert!(
                tty.fake_bce(&GRID_DEFAULT_CELL, Colour::Palette(42)),
                "the requested explicit background needs spaces"
            );
        }
    }

    mod dimming {
        use super::*;

        /// Given reported terminal colours, when defaults are dimmed, then the report is the source colour.
        #[test]
        fn reported_colours_take_precedence_for_defaults() {
            // Given
            let mut tty = Tty::new();
            tty.fg = Some(Colour::Rgb(1, 2, 3));
            tty.bg = Some(Colour::Rgb(4, 5, 6));
            // When / Then
            assert_eq!(
                tty.dim_default_colour_for(Colour::Default, true, ClientTheme::THEME_UNKNOWN),
                Colour::Rgb(1, 2, 3),
                "foreground report"
            );
            assert_eq!(
                tty.dim_default_colour_for(Colour::Terminal, false, ClientTheme::THEME_UNKNOWN),
                Colour::Rgb(4, 5, 6),
                "background report"
            );
            assert_eq!(
                tty.dim_default_colour_for(Colour::Palette(42), true, ClientTheme::THEME_UNKNOWN),
                Colour::Palette(42),
                "explicit colours stay unchanged"
            );
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod resource_census {
        use crate::app::test_support::io_state;
        use crate::client::test_support::register_test_client;
        use crate::runtime::flow::TransportProgress;
        use crate::tty::driver::tty_output_channel;
        use std::mem;
        use std::rc::Rc;

        /// Given terminal-owned payload, when collected and released, then bytes and storage return to baseline.
        #[test]
        fn input_native_and_output_payload_are_counted_without_retaining_storage() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let state = io_state(owner);
            let clients = core.client_borrow();
            let key = register_test_client(&core, b"census");
            let progress = Rc::new(TransportProgress::default());
            let (sender, _receiver) = tty_output_channel();
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .native_mut()
                    .connect_output(sender, Rc::clone(&progress));
            });
            let baseline = state.resource_snapshot();
            // Without an installed process role, only the peer family is deliberately unreported.
            assert!(
                baseline
                    .fields()
                    .contains("coverage=peer faults=0"),
                "{}",
                baseline.fields()
            );

            // When
            let input = b"input-\xff";
            let output = b"output-\xfe";
            let mut lock = Vec::with_capacity(32);
            lock.extend_from_slice(b"lock-\xfd");
            let lock_bytes = lock.len();
            let lock_storage = lock.capacity();
            let input_storage = clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                tty.feed_input(input);
                tty.input
                    .reserve(32);
                tty.native_mut()
                    .defer_lock(lock);
                assert!(
                    tty.output
                        .queue(output, false)
                );
                tty.input
                    .capacity()
            });
            let sequence = progress
                .submit(13)
                .unwrap();
            let snapshot = state.resource_snapshot();

            // Then
            assert_eq!(
                snapshot.payload_bytes - baseline.payload_bytes,
                input.len() + lock_bytes + output.len() + 13
            );
            assert_eq!(
                snapshot.payload_storage - baseline.payload_storage,
                input_storage + lock_storage + output.len()
            );
            assert!(
                snapshot
                    .fields()
                    .contains("coverage=peer faults=0"),
                "{}",
                snapshot.fields()
            );
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                drop(mem::take(&mut tty.input));
                drop(
                    tty.native_mut()
                        .take_lock_command(),
                );
                assert_eq!(
                    tty.output
                        .clear(),
                    output.len()
                );
            });
            progress.retire(sequence);
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    mod theme_defaults {
        use super::*;

        /// Given no reported colours, when dimming defaults, then the theme selects opposite foreground and background.
        #[test]
        fn theme_reports_select_default_colours_without_changing_explicit_colours() {
            let tty = Tty::new();
            let light = Colour::Basic(AnsiColour::White);
            let dark = Colour::Basic(AnsiColour::Black);
            for (theme, foreground, background) in [
                (ClientTheme::THEME_UNKNOWN, Colour::Default, Colour::Default),
                (ClientTheme::THEME_DARK, light, dark),
                (ClientTheme::THEME_LIGHT, dark, light),
            ] {
                assert_eq!(tty.dim_default_colour_for(Colour::Default, true, theme), foreground);
                assert_eq!(tty.dim_default_colour_for(Colour::Default, false, theme), background);
                let explicit = Colour::Rgb(12, 34, 56);
                assert_eq!(tty.dim_default_colour_for(explicit, true, theme), explicit);
                assert_eq!(tty.dim_default_colour_for(explicit, false, theme), explicit);
            }
        }
    }

    mod interface_state {
        use super::*;

        /// Given empty input, when many binary fragments arrive, then growth preserves their order.
        #[test]
        fn feeding_fragments_grows_without_changing_bytes() {
            // Given
            let mut tty = Tty::new();
            let fragment = b"\x1b[\xff\0m";
            // When
            tty.feed_input(b"");
            for _ in 0..1024 {
                tty.feed_input(fragment);
            }
            // Then
            assert_eq!(tty.input(), fragment.repeat(1024), "fragment order changed during growth");
        }

        /// Given unrelated flags, when cursor hiding is saved and restored, then only NO_CURSOR is restored.
        #[test]
        fn cursor_restore_preserves_other_flag_changes() {
            // Given
            for hidden in [TtyFlags::empty(), TtyFlags::NO_CURSOR] {
                let mut tty = Tty::new();
                tty.insert_flags(hidden | TtyFlags::WINSIZE_QUERY);
                let saved = tty.flags() & TtyFlags::NO_CURSOR;
                // When
                tty.insert_flags(TtyFlags::NO_CURSOR | TtyFlags::KEY_TIMER);
                tty.remove_flags(TtyFlags::WINSIZE_QUERY | TtyFlags::NO_CURSOR);
                tty.insert_flags(saved);
                // Then
                assert_eq!(tty.flags(), hidden | TtyFlags::KEY_TIMER, "initial cursor flags {hidden:?}");
            }
        }

        /// Given fragmented non-UTF-8 terminal input, when fed, then bytes append without replacing the buffer.
        #[test]
        fn feeding_input_preserves_bytes_and_reuses_capacity() {
            // Given
            let mut tty = Tty::new();
            tty.feed_input(b"\x1b[\xff");
            tty.input
                .reserve(16);
            let allocation = tty
                .input
                .as_ptr();
            // When
            tty.feed_input(b"\0m");
            // Then
            assert_eq!(tty.input, b"\x1b[\xff\0m");
            assert_eq!(
                tty.input
                    .as_ptr(),
                allocation,
                "available capacity is reused"
            );
        }
    }

    mod mouse_drag {
        use super::*;

        #[test]
        fn status_origin_survives_motion_until_the_next_drag_classifies_it() {
            let mut tty = Tty::new();
            assert!(!tty.drag_started_on_status());
            let origin = Point {
                x: 10,
                y: 23,
            };
            tty.set_drag_started_on_status(true);
            tty.note_drag(0, origin);
            tty.note_drag(
                0,
                Point {
                    x: 15,
                    y: 10,
                },
            );
            assert!(tty.drag_started_on_status());
            assert_eq!(tty.drag_origin(), origin);
            tty.end_drag();
            assert!(tty.drag_started_on_status());
            tty.set_drag_started_on_status(false);
            tty.note_drag(
                0,
                Point {
                    x: 5,
                    y: 5,
                },
            );
            assert!(!tty.drag_started_on_status());
            assert_eq!(
                tty.drag_origin(),
                Point {
                    x: 5,
                    y: 5
                }
            );
        }

        /// Given a moving drag, when more motion arrives, then its first origin and slider grab stay fixed.
        #[test]
        fn motion_preserves_the_first_origin_and_slider_grab() {
            // Given
            let mut tty = Tty::new();
            let origin = Point {
                x: 3,
                y: 7,
            };
            tty.note_drag(0, origin);
            tty.grab_slider(4);
            // When
            tty.note_drag(
                2,
                Point {
                    x: 11,
                    y: 13,
                },
            );
            tty.grab_slider(9);
            // Then
            assert!(tty.is_dragging());
            assert_eq!(tty.drag_button(), 3);
            assert_eq!(tty.drag_origin(), origin);
            assert!(tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 4);
        }

        /// Given a drag with both handlers, when its pane vanishes, then only the pane's update and scroll end.
        #[test]
        fn forgetting_a_pane_preserves_release_and_origin_until_drag_ends() {
            // Given
            let mut tty = Tty::new();
            let origin = Point {
                x: 5,
                y: 8,
            };
            tty.note_drag(1, origin);
            tty.set_last_mouse_pane(42);
            tty.set_drag_update(Some(DragAction::CopyUpdate));
            tty.set_drag_release(Some(DragAction::CopyRelease));
            tty.grab_slider(6);
            // When / Then
            tty.forget_mouse_pane(41);
            assert_eq!(tty.last_mouse_pane(), Some(42));
            assert_eq!(tty.drag_update(), Some(DragAction::CopyUpdate));
            assert!(tty.is_slider_scrolling());
            tty.forget_mouse_pane(42);
            assert_eq!(tty.last_mouse_pane(), None);
            assert!(
                tty.drag_update()
                    .is_none()
            );
            assert_eq!(tty.drag_release(), Some(DragAction::CopyRelease));
            assert!(!tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 6);
            assert_eq!(tty.drag_origin(), origin);
            assert!(tty.is_dragging());
            // When / Then
            tty.end_drag();
            assert!(!tty.is_dragging());
            assert_eq!(tty.drag_button(), 0);
            assert!(
                tty.drag_release()
                    .is_none()
            );
            assert_eq!(tty.slider_grab(), -1);
            assert_eq!(tty.drag_origin(), origin);
        }
    }

    mod reported_size {
        use super::*;

        /// Given a terminal size reply, when recorded, then all dimensions stay unmodified, including zero.
        #[test]
        fn dimensions_are_not_clamped() {
            // Given
            let mut tty = Tty::new();
            let size = Size {
                width: 0,
                height: u32::MAX,
            };
            let cell_pixels = Size {
                width: 7,
                height: 13,
            };
            // When
            tty.set_size(size, cell_pixels);
            // Then
            assert_eq!((tty.width, tty.height), (size.width, size.height), "reported size {size:?}");
            assert_eq!((tty.xpixel, tty.ypixel), (7, 13), "reported cell pixels {cell_pixels:?}");
        }
    }

    #[test]
    fn new_tty_preserves_unopened_state() {
        let tty = Tty::new();
        assert_eq!((tty.width, tty.height, tty.xpixel, tty.ypixel), (80, 24, 0, 0));
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (None, None)
        );
        assert_eq!(
            tty.cursor
                .style(),
            CursorStyle::Default
        );
        assert_eq!(
            tty.cursor
                .colour(),
            Colour::Unset
        );
        assert_eq!((tty.fg, tty.bg), (None, None));
        assert!(
            tty.flags
                .is_empty()
        );
        assert!(
            tty.mode
                .is_empty()
        );
        assert_eq!(
            *tty.attributes
                .current(),
            Cell::ZEROED
        );
        assert_eq!(
            *tty.attributes
                .last(),
            Cell::ZEROED
        );
        assert_eq!(
            tty.attributes
                .current()
                .underline_colour,
            Cell::ZEROED.underline_colour
        );
        assert_ne!(
            *tty.attributes
                .current(),
            GRID_DEFAULT_CELL
        );
        assert!(
            tty.term
                .is_none()
        );
        assert!(
            tty.tio
                .is_none()
        );
        assert!(
            tty.input
                .is_empty()
        );
        assert_eq!(tty.last_mouse_pane(), None);
        assert_eq!(
            tty.native
                .resource(),
            None
        );
        assert_eq!(
            tty.native
                .source(),
            None
        );
        assert_eq!(
            tty.native
                .deadline_owner(),
            None
        );
        assert_eq!(tty.output_len(), 0);
    }
}
