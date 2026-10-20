use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use crate::emulator::screen_write::drawing_screen::DrawingScreen;
use crate::emulator::screen_write::{InitDrawingContext, WriterScreen, WriterTarget};
use crate::kernel::geometry::Point;
use crate::kernel::model_key::PaneKey;
use std::fmt;

/// Target identity, writer-local synchronization/obscuration cache and reusable captured-row storage.
#[derive(Default)]
pub struct WriterDispatchState {
    pane: Option<PaneKey>,
    target: WriterTarget,
    flags: WriterFlags,
    initialize: Option<InitDrawingContext>,
    drawing: DrawingScreen,
}

bitflags::bitflags! {
    /// Writer-local state, mirroring `SCREEN_WRITE_*` without tracking later layout changes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct WriterFlags: u8 {
        const SYNC = 0x1;
        const OBSCURED = 0x2;
        const CHECKED_IF_OBSCURED = 0x4;
    }
}

impl fmt::Debug for WriterDispatchState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WriterDispatchState")
            .field("pane", &self.pane)
            .field("target", &self.target)
            .field("flags", &self.flags)
            .field("initialize", &self.initialize)
            .field("drawing", &self.drawing)
            .finish()
    }
}

impl WriterDispatchState {
    /// Starts pane-base dispatch with fresh synchronization and obscuration caches.
    pub(crate) fn for_pane(pane: PaneKey) -> Self {
        Self {
            pane: Some(pane),
            target: WriterTarget::PaneBase,
            ..Self::default()
        }
    }

    /// Starts a non-pane target whose existing initializer supplies style and output routes.
    pub(crate) fn for_callback(initialize: Option<InitDrawingContext>, target: WriterTarget) -> Self {
        Self {
            initialize,
            target,
            ..Self::default()
        }
    }

    /// Registered base-pane identity, absent for callback/detached writer targets.
    pub fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    /// Retained drawing target used to resolve output routes after source-screen release.
    pub fn target(&self) -> &WriterTarget {
        &self.target
    }

    /// Callback-target initializer, absent when standard pane initialization applies.
    pub fn initializer(&self) -> Option<InitDrawingContext> {
        self.initialize
    }

    /// Whether this writer has already started a terminal synchronized-output block.
    pub fn sync_started(&self) -> bool {
        self.flags
            .contains(WriterFlags::SYNC)
    }

    /// Records sync start so subsequent commands from this writer do not start it again.
    pub fn mark_sync_started(&mut self) {
        self.flags
            .insert(WriterFlags::SYNC);
    }

    /// Writer-local overlap answer, or `None` until a check has begun; not a live layout query.
    pub fn cached_obscuration(&self) -> Option<bool> {
        self.flags
            .contains(WriterFlags::CHECKED_IF_OBSCURED)
            .then_some(
                self.flags
                    .contains(WriterFlags::OBSCURED),
            )
    }

    /// Marks the overlap cache initialized before the output service inspects other panes.
    pub fn begin_obscuration_check(&mut self) {
        self.flags
            .insert(WriterFlags::CHECKED_IF_OBSCURED);
    }

    /// Stores the overlap result after `begin_obscuration_check()`, preserving other writer flags.
    pub fn cache_obscuration(&mut self, obscured: bool) {
        self.flags
            .set(WriterFlags::OBSCURED, obscured);
    }

    /// Exchanges captured-row storage with a previous writer state without copying rows or style.
    pub(crate) fn reuse_drawing_buffer(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.drawing, &mut previous.drawing);
    }

    /// Lends reusable captured-row storage to a command context, then takes it back on the next swap.
    pub fn swap_drawing_buffer(&mut self, context: &mut DrawingContext) {
        context.swap_drawing_screen(&mut self.drawing);
    }

    /// Emits through the selected output service, preserving each release boundary.
    pub(crate) fn send(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        command: ScreenOutputCommand<'_>,
        context: &mut DrawingContext,
    ) {
        host.send(self, screen, command, context);
    }

    /// Prepares one command's placement/style and optional sync/overlap checks via the output service.
    /// The service preserves source-screen release around any model reads or callbacks.
    pub(crate) fn initialize(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        host.initialize(self, screen, context, is_sync, check_obscured);
    }

    /// Sets requested emission cursor axes; an absent axis leaves that screen coordinate unchanged.
    pub(crate) fn set_cursor(
        &self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        x: Option<u32>,
        y: Option<u32>,
    ) {
        host.set_cursor(self, screen, x, y);
    }

    /// Resolves this target's signed origin in window cells without retaining a model borrow.
    pub(crate) fn pane_offset(&self, host: &dyn ScreenOutput) -> Point<i32> {
        host.pane_offset(self)
    }

    /// Resolves uncovered half-open window columns for a signed window row, releasing the screen for queries.
    pub(crate) fn uncovered_ranges(
        &self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> DrawingRanges {
        host.uncovered_ranges(self, screen, x, y, width)
    }

    /// Resolves pane overlap once per writer, retaining the result in this state's cache.
    pub(crate) fn pane_is_obscured(&mut self, host: &dyn ScreenOutput) -> bool {
        host.pane_is_obscured(self)
    }

    /// Tests an in-bounds visible-row span for immediate output, tracking dirty rows while sync holds it.
    pub(crate) fn should_draw_lines(
        &self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        y: u32,
        count: u32,
    ) -> bool {
        host.should_draw_lines(self, screen, y, count)
    }

    /// Routes a visible-row redraw through the output service with the source screen released as needed.
    pub(crate) fn redraw_line(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        y: u32,
    ) {
        host.redraw_line(self, screen, context, y);
    }

    /// Routes a whole-pane fallback rather than emitting a potentially obscured incremental command.
    pub(crate) fn redraw_pane(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
    ) {
        host.redraw_pane(self, screen, context);
    }

    /// Selects incremental emission or the supplied obscuration fallback without retaining payload borrows.
    pub(crate) fn dispatch_or_redraw(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        command: ScreenOutputCommand<'_>,
        redraw: Redraw,
    ) {
        host.dispatch_or_redraw(self, screen, context, command, redraw);
    }

    /// Keeps scroll fallbacks in the shared dirty tracker while the original route is temporarily replaced.
    pub(crate) fn send_sync_scroll(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        count: u32,
    ) {
        host.send_sync_scroll(self, screen, context, count);
    }
}
