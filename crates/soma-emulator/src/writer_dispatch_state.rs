use std::{fmt, mem};

use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::PaneKey;

use crate::drawing_context::{DrawingContext, RedrawRoute};
use crate::pane_screen_store::PaneScreenStore;
use crate::screen::screen::ScreenMode;
use crate::screen_output::{
    DrawingFlags, DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand, clip_window_span,
};
use crate::screen_write::drawing_screen::DrawingScreen;
use crate::screen_write::target::{InitDrawingContext, WriterTarget};
use crate::screen_write::writer_screen::WriterScreen;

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
    fn cached_obscuration(&self) -> Option<bool> {
        self.flags
            .contains(WriterFlags::CHECKED_IF_OBSCURED)
            .then_some(
                self.flags
                    .contains(WriterFlags::OBSCURED),
            )
    }

    /// Marks the overlap cache initialized before the output service inspects other panes.
    fn begin_obscuration_check(&mut self) {
        self.flags
            .insert(WriterFlags::CHECKED_IF_OBSCURED);
    }

    /// Stores the overlap result after `begin_obscuration_check()`, preserving other writer flags.
    fn cache_obscuration(&mut self, obscured: bool) {
        self.flags
            .set(WriterFlags::OBSCURED, obscured);
    }

    /// Exchanges captured-row storage with a previous writer state without copying rows or style.
    pub(crate) fn reuse_drawing_buffer(&mut self, previous: &mut Self) {
        mem::swap(&mut self.drawing, &mut previous.drawing);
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
        if self
            .pane
            .is_none()
        {
            return;
        }
        host.send(self, screen, command, context);
    }

    /// Resets and captures pre-update drawing facts, then initializes target style and synchronization.
    /// Port of `screen_write_initctx()`; pane model reads and callbacks run with the source screen released.
    pub(crate) fn initialize(
        &mut self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        // Step 1: capture screen facts before target initialization may re-enter the pane.
        *context = DrawingContext::default();
        context.capture_drawing_state(screen);
        *context.defaults_mut() = GRID_DEFAULT_CELL;

        // Step 2: detached targets initialize locally; pane placement requires a released screen.
        let needs_sync = match self.pane {
            None => {
                if let Some(initialize) = self.initializer() {
                    initialize(
                        self.target()
                            .clone(),
                        context,
                    );
                    context.apply_palette_defaults();
                } else {
                    context.set_redraw_route(Some(RedrawRoute::Pane));
                }
                is_sync
            }
            Some(pane) => screen.released(|| {
                if check_obscured && self.pane_is_obscured(host) {
                    context
                        .flags_mut()
                        .insert(DrawingFlags::PANE_OBSCURED);
                }
                context.set_redraw_route(Some(RedrawRoute::Pane));
                host.install_pane_target(context, pane);
                !self.sync_started() && (host.pane_needs_sync(pane) || is_sync)
            }),
        };

        // Step 3: attempt synchronization setup at most once for this writer.
        if self.sync_started() {
            return;
        }
        if needs_sync {
            context
                .flags_mut()
                .insert(DrawingFlags::SYNC);
        }
        self.send(host, screen, ScreenOutputCommand::SyncStart, context);
        self.mark_sync_started();
    }

    /// Moves specified screen axes, preserving the pending-wrap column at exactly the screen width.
    /// Port of `screen_write_set_cursor()`; pane writers release the screen before arming a single
    /// coalesced 10 ms window-offset deadline. Unspecified axes and an already matching cursor stay unchanged.
    pub(crate) fn set_cursor(
        &self,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        x: Option<u32>,
        y: Option<u32>,
    ) {
        if x == Some(screen.cursor_x()) && y == Some(screen.cursor_y()) {
            return;
        }
        if let Some(x) = x {
            let width = screen
                .grid()
                .width();
            let x = if x > width {
                width
                    .checked_sub(1)
                    .unwrap_or(u32::MAX)
            } else {
                x
            };
            screen.set_cursor_x(x);
        }
        if let Some(y) = y {
            let height = screen
                .grid()
                .height();
            screen.set_cursor_y(if height != 0 && y >= height { height - 1 } else { y });
        }
        let Some(pane) = self.pane else { return };
        screen.released(|| host.cursor_moved(pane));
    }

    /// Resolves this target's signed origin in window cells without retaining a model borrow.
    pub(crate) fn pane_offset(&self, host: &dyn ScreenOutput) -> Point<i32> {
        let Some(pane) = self.pane else {
            return Point::default();
        };
        host.pane_offset(pane)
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
        let Some(pane) = self.pane else {
            return clip_window_span(x, y, width)
                .map(|(px, nx)| px..px + nx)
                .into_iter()
                .collect();
        };
        host.uncovered_ranges(pane, screen, x, y, width)
    }

    /// Resolves pane overlap once per writer, retaining the result in this state's cache.
    pub(crate) fn pane_is_obscured(&mut self, host: &dyn ScreenOutput) -> bool {
        let Some(pane) = self.pane else { return false };
        if let Some(obscured) = self.cached_obscuration() {
            return obscured;
        }
        self.begin_obscuration_check();
        let obscured = host.pane_is_obscured(pane);
        self.cache_obscuration(obscured);
        obscured
    }

    /// Decides whether incremental rows can be emitted now, without retaining the screen borrow.
    /// Port of `screen_write_should_draw_lines()`; redraw/drop suppress output, while synchronized
    /// panes record the clamped dirty rows and return false. Detached synchronized screens emit nothing.
    pub(crate) fn should_draw_lines(
        &self,
        screens: &PaneScreenStore,
        screen: &mut WriterScreen<'_>,
        y: u32,
        count: u32,
    ) -> bool {
        let syncing = screen
            .mode()
            .contains(ScreenMode::SYNC);
        let rows = screen
            .grid()
            .height();
        screen.released(|| {
            if let Some(key) = self.pane {
                let redrawn = screens.drawing_suppressed(key);
                if redrawn {
                    return false;
                }
            }
            if !syncing {
                return true;
            }
            let Some(key) = self.pane else { return false };
            if y >= rows || count == 0 {
                return false;
            }
            screens
                .with_pane_mut(key, |pane| {
                    pane.sync_output_mut()
                        .mark(rows, y, count.min(rows - y));
                })
                .expect("writer pane screens are registered");
            false
        })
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
        if self
            .pane
            .is_none()
        {
            return;
        }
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
