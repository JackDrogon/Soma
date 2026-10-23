use smallvec::SmallVec;
use std::ops::Range;
use std::time::Duration;

use tokio::time::Instant;

use crate::deadline::{DeadlineKind, DeadlineOwner};
use crate::emulator::drawing_context::{ClientRoute, DrawingContext, DrawingTarget, RedrawRoute};
use crate::emulator::pane_screens::ScreenFlags;
use crate::emulator::screen::ScreenMode;
use crate::emulator::screen_output::{
    ClientSelection, DrawingFlags, DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand,
};
use crate::emulator::screen_write::WriterScreen;
use crate::emulator::writer_dispatch_state::WriterDispatchState;
use crate::format::pane_styles::PaneStyles;
use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::mux::window::Panes;
use crate::mux::window::visible::window_visible_ranges;
use crate::tty::dispatch::{position_is_visible, project_ranges};
use crate::tty::{PreparedTtyDispatch, client_ready};
use crate::ui::UiBorrow;
use crate::ui::pane::PaneUi;
use crate::ui::status::view::StatusView;

/// Stack-local output orchestration for emulator-owned writer state and prepared drawing contexts.
pub(crate) struct ScreenDispatch<'a> {
    ui: UiBorrow<'a>,
}

/// Live pane/client facts copied under one joint borrow before synchronous output eligibility is decided.
/// Contains no model/client owners; viewport/status placement is committed only after redraw-policy checks.
struct PaneClientPlacement {
    window: WindowKey,
    has_layout: bool,
    pane_id: PaneId,
    position: Point<i32>,
    client_flags: ClientFlags,
    viewport: (bool, Rect),
    current_window: Option<WindowKey>,
}

impl ScreenOutput for ScreenDispatch<'_> {
    /// Moves specified screen axes, preserving the pending-wrap column at exactly the screen width.
    /// Port of `screen_write_set_cursor()`; pane writers release the screen before arming a single
    /// coalesced 10 ms window-offset deadline. Unspecified axes and an already matching cursor stay unchanged.
    fn set_cursor(
        &self,
        state: &WriterDispatchState,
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
        let Some(pane) = state.pane_key() else { return };
        screen.released(|| {
            let (key, order) = self
                .ui
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .expect("writer pane is not registered");
                    let key = pane
                        .window_key()
                        .expect("registered pane has no window key");
                    let window = registry
                        .window_storage(key)
                        .expect("writer window is not registered");
                    (key, window.offset_deadline_order())
                });
            let owner = DeadlineOwner::Window(key);
            let deadlines = self
                .ui
                .mux()
                .deadlines();
            if !deadlines.is_armed(owner, DeadlineKind::WindowOffset) {
                let order = order.expect("registered window has no offset deadline order");
                deadlines.arm(
                    owner,
                    DeadlineKind::WindowOffset,
                    order,
                    Instant::now() + Duration::from_millis(10),
                );
            }
        });
    }
    /// Copies the registered pane's signed window origin, or zero for a non-pane writer.
    fn pane_offset(&self, state: &WriterDispatchState) -> Point<i32> {
        let Some(key) = state.pane_key() else {
            return Point::default();
        };
        self.ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is not registered");
                pane.position()
            })
    }

    /// Computes window-coordinate spans not covered by higher panes, releasing the writer screen first.
    /// Non-pane targets use the visibility helper's untargeted span policy.
    fn uncovered_ranges(
        &self,
        state: &WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> DrawingRanges {
        screen.released(|| {
            let target = state
                .pane_key()
                .map(|key| {
                    (
                        self.ui
                            .mux(),
                        key,
                    )
                });
            let menu_area = state
                .pane_key()
                .and_then(|key| {
                    let window = self
                        .ui
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .pane(key)
                                .expect("writer pane is registered")
                                .window_key()
                                .expect("writer pane has a window")
                        });
                    self.ui
                        .with_window_ui(window, |ui| ui.menu_area())
                        .flatten()
                });
            project_ranges(window_visible_ranges(target, menu_area, x, y, width))
        })
    }

    /// Delegates membership to the mux visibility rule using non-owning, stack-local spans.
    fn position_is_visible(&self, ranges: &[Range<u32>], x: u32) -> bool {
        position_is_visible(ranges, x)
    }

    /// Lazily caches whether a menu, window edge or higher floating pane obscures this pane.
    /// Port of `screen_write_pane_is_obscured()`; non-pane writers are not obscured. The cache
    /// belongs to this dispatch instance rather than tracking later layout changes.
    fn pane_is_obscured(&self, state: &mut WriterDispatchState) -> bool {
        // Step 1: dispatch-local cache fixes this decision for the lifetime of the prepared write.
        let Some(key) = state.pane_key() else { return false };
        if let Some(obscured) = state.cached_obscuration() {
            return obscured;
        }
        state.begin_obscuration_check();
        let (window_key, position, pane_size, size, above, active) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is not registered");
                let window_key = pane
                    .window_key()
                    .expect("pane has no window key");
                let window = registry
                    .window_storage(window_key)
                    .expect("writer window is not registered");
                let z_order = window.z_order();
                let index = z_order
                    .iter()
                    .position(|&candidate| candidate == key)
                    .expect("writer pane is not in z order");
                (
                    window_key,
                    pane.position(),
                    pane.size(),
                    window.size(),
                    z_order[..index].to_vec(),
                    window.active_key(),
                )
            });
        // Step 2: menu overlap and crossed window edges obscure the pane before higher-pane checks.
        if self
            .ui
            .with_window_ui(window_key, |ui| ui.menu_area())
            .flatten()
            .is_some_and(|area| {
                let origin = area.origin;
                let size = area.size;
                (origin.x as i32) < position.x + pane_size.width as i32
                    && (origin.x + size.width) as i32 > position.x
                    && (origin.y as i32) < position.y + pane_size.height as i32
                    && (origin.y + size.height) as i32 > position.y
            })
        {
            state.cache_obscuration(true);
            return true;
        }
        // Signed edges preserve the obscuration of negative floating-pane origins.
        if position.x < 0
            || position.y < 0
            || position.x + pane_size.width as i32 > size.width as i32
            || position.y + pane_size.height as i32 > size.height as i32
        {
            state.cache_obscuration(true);
            return true;
        }
        // Step 3: visit higher panes in stacking order, reading inherited border options outside model borrows.
        let active_hides = self
            .ui
            .mux()
            .with_registry(|registry| {
                active
                    .and_then(|key| registry.pane(key))
                    .is_some_and(|pane| {
                        pane.scrollbar_mode()
                            .hides
                    })
            });
        let obscured = above
            .into_iter()
            .rev()
            .any(|above_key| self.higher_pane_overlaps(key, above_key, window_key, active_hides));
        state.cache_obscuration(obscured);
        obscured
    }

    /// Decides whether incremental rows can be emitted now, without retaining the screen borrow.
    /// Port of `screen_write_should_draw_lines()`; redraw/drop suppress output, while synchronized
    /// panes record the clamped dirty rows and return false. Detached synchronized screens emit nothing.
    fn should_draw_lines(
        &self,
        state: &WriterDispatchState,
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
            if let Some(key) = state.pane_key() {
                let redrawn = self
                    .ui
                    .mux()
                    .screens()
                    .drawing_suppressed(key);
                if redrawn {
                    return false;
                }
            }
            if !syncing {
                return true;
            }
            let Some(key) = state.pane_key() else { return false };
            if y >= rows || count == 0 {
                return false;
            }
            let screens = self
                .ui
                .mux()
                .screens();
            screens
                .with_pane_mut(key, |pane| {
                    pane.sync_output_mut()
                        .mark(rows, y, count.min(rows - y));
                })
                .expect("writer pane screens are registered");
            false
        })
    }

    /// Resets and captures pre-update drawing facts, then initializes style/target outside the screen borrow.
    /// Port of `screen_write_initctx()`; sends at most one synchronization-start command per dispatch
    /// instance before recording that synchronization setup has been attempted.
    fn initialize(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        *context = DrawingContext::default();
        context.capture_drawing_state(screen);
        let start_sync = screen.released(|| self.initialize_target(state, context, is_sync, check_obscured));
        if !start_sync {
            return;
        }
        self.send(state, screen, ScreenOutputCommand::SyncStart, context);
        state.mark_sync_started();
    }

    /// Captures required post-update rows, releases the source screen, then fans out synchronous output.
    /// Without a client selector nothing is sent; command payloads must not borrow the released screen.
    fn send(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        command: ScreenOutputCommand<'_>,
        context: &mut DrawingContext,
    ) {
        if context
            .client_route()
            .is_none()
        {
            return;
        }
        state.swap_drawing_buffer(context);
        let prepared = PreparedTtyDispatch::prepare(command, context, screen);
        screen.released(|| self.send_prepared(prepared, |context, client| self.select_client(context, client)));
        state.swap_drawing_buffer(context);
    }

    /// Installs the existing dirty-row fallback only for this synchronous scroll fan-out.
    fn send_sync_scroll(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        count: u32,
    ) {
        let redraw = context.redraw_route();
        context.set_redraw_route(Some(RedrawRoute::SyncPane));
        self.send(state, screen, ScreenOutputCommand::ScrollUp(count), context);
        context.set_redraw_route(redraw);
    }

    /// Redraws a pane row only through uncovered window spans after visibility queries release the screen.
    /// Port of `screen_write_redraw_line()`; a single printable cell takes the cell-output path,
    /// including selection styling, while other spans use a captured-row redraw command.
    fn redraw_line(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        y: u32,
    ) {
        let columns = screen
            .grid()
            .width();
        let key = state
            .pane_key()
            .expect("redraw has no pane key");
        let (pane_x, pane_y) = screen.released(|| {
            self.ui
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("writer pane is not registered");
                    let position = pane.position();
                    (position.x, position.y)
                })
        });
        let ranges = self.uncovered_ranges(state, screen, pane_x, pane_y + y as i32, columns);
        for range in ranges
            .iter()
            .filter(|range| !range.is_empty())
        {
            let relative_x = range.start as i32 - pane_x;
            if !(0..columns as i32).contains(&relative_x) {
                continue;
            }
            let x = relative_x as u32;
            let count = (range.end - range.start).min(columns - x);
            if count == 0 {
                continue;
            }
            context.move_cursor(Point {
                x,
                y,
            });
            if count != 1 {
                self.send(state, screen, ScreenOutputCommand::RedrawLine(count), context);
                continue;
            }
            let cell = screen
                .grid()
                .view_cell(x, y);
            if !cell.is_single_width_printable() {
                self.send(state, screen, ScreenOutputCommand::RedrawLine(count), context);
                continue;
            }
            let drawn = if cell
                .flags
                .contains(CellFlags::SELECTED)
            {
                let mut selected = Cell::default();
                screen.select_cell(&mut selected, &cell);
                selected
            } else {
                cell
            };
            self.send(state, screen, ScreenOutputCommand::Cell(&drawn), context);
        }
    }

    /// Redraws every visible screen row in order using uncovered-span dispatch; requires a pane target.
    /// Port of `screen_write_redraw_pane()`; each row preserves its own release and callback boundaries.
    fn redraw_pane(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
    ) {
        for y in 0..screen
            .grid()
            .height()
        {
            self.redraw_line(state, screen, context, y);
        }
    }

    /// Emits the command directly unless a still-registered pane is marked obscured in this context.
    /// Obscured panes use the supplied row/whole-pane redraw scope to avoid overwriting higher panes.
    fn dispatch_or_redraw(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        command: ScreenOutputCommand<'_>,
        redraw: Redraw,
    ) {
        if !context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
            || !state
                .pane_key()
                .is_some_and(|key| {
                    screen.released(|| {
                        self.ui
                            .mux()
                            .with_registry(|registry| {
                                registry
                                    .pane(key)
                                    .is_some()
                            })
                    })
                })
        {
            self.send(state, screen, command, context);
            return;
        }
        match redraw {
            Redraw::Line(y) => self.redraw_line(state, screen, context, y),
            Redraw::Pane => self.redraw_pane(state, screen, context),
        }
    }

    /// Resolves route data only at the released-screen/output boundary, using the existing fallbacks.
    fn redraw(&self, context: &DrawingContext, row: u32, count: u32) {
        match context
            .redraw_route()
            .expect("tty command without redraw route")
        {
            RedrawRoute::Pane => self.redraw_callback(context, row, count),
            RedrawRoute::SyncPane => self.sync_redraw_callback(context, row, count),
        }
    }
}

impl<'a> ScreenDispatch<'a> {
    /// Borrows live presentation inputs only for the current writer scope, without sampling stores.
    pub(crate) fn new(ui: UiBorrow<'a>) -> Self {
        Self {
            ui,
        }
    }

    /// Port of `tty_write()`: snapshot accept order once, then recheck each client before selection.
    /// The selection step runs without store borrows; target damage precedes the next client.
    fn send_prepared(
        &self,
        prepared: PreparedTtyDispatch<'_, '_>,
        mut select: impl FnMut(&mut DrawingContext, ClientKey) -> ClientSelection,
    ) {
        let PreparedTtyDispatch {
            command,
            context,
        } = prepared;
        if context
            .client_route()
            .is_none()
        {
            return;
        }
        // Step 1: a send owns one accept-order snapshot, but never a live client-store borrow.
        let clients: SmallVec<[ClientKey; 4]> = self
            .ui
            .clients()
            .with_clients(|clients| SmallVec::from_slice(clients.active_client_keys()));
        for client in clients {
            // Step 2: retained client storage remains eligible; do not strengthen this to active_client().
            let ready = self
                .ui
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client(client)?;
                    Some(client_ready(context, client.flags(), client.session_key(), client.tty(), models))
                })
                .unwrap_or(false);
            if !ready {
                continue;
            }
            match select(context, client) {
                ClientSelection::Stop => break,
                ClientSelection::Skip => {}
                ClientSelection::Send => {
                    // Step 3: ClientOutput commits redraw and deadlines before returning target damage.
                    let (_, target_redraw) = self
                        .ui
                        .clients()
                        .output()
                        .send_drawing(client, command, context);
                    if let Some((row, count)) = target_redraw {
                        self.redraw(context, row, count);
                    }
                }
            }
        }
    }

    /// Resolves one higher pane's border before borrowing model and screen geometry for overlap.
    /// No inherited option lookup or output callback runs under the joint data reads.
    ///
    /// # Panics
    /// Both panes and their retained parent window must remain registered.
    fn higher_pane_overlaps(
        &self,
        key: PaneKey,
        above_key: PaneKey,
        window_key: WindowKey,
        active_hides: bool,
    ) -> bool {
        let lines = Panes::new(
            self.ui
                .mux(),
        )
        .pane_border_lines(above_key);
        self.ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is not registered");
                let above = registry
                    .pane(above_key)
                    .expect("z-order pane is not registered");
                let window = registry
                    .window_storage(window_key)
                    .expect("writer window is not registered");
                let screens = self
                    .ui
                    .mux()
                    .screens();
                let alternate = (screens.is_alternate(above_key), screens.is_alternate(key));
                above.floating_overlaps(pane, window, active_hides, lines, alternate)
            })
    }

    /// Installs target style and output routes, then determines initial synchronization flags.
    /// The screen must already be released: style expansion and custom initialization may re-enter
    /// the pane. Returns false only when this dispatch has already sent synchronization setup.
    fn initialize_target(
        &self,
        state: &mut WriterDispatchState,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) -> bool {
        let pane = state.pane_key();
        if check_obscured && self.pane_is_obscured(state) {
            context
                .flags_mut()
                .insert(DrawingFlags::PANE_OBSCURED);
        }
        *context.defaults_mut() = GRID_DEFAULT_CELL;
        if let Some(initialize) = state.initializer() {
            initialize(
                state
                    .target()
                    .clone(),
                context,
            );
            context.apply_palette_defaults();
        } else {
            context.set_redraw_route(Some(RedrawRoute::Pane));
            if let Some(key) = pane {
                let (defaults, dim) = PaneStyles::new(
                    self.ui
                        .formats(),
                    key,
                )
                .colours();
                *context.defaults_mut() = defaults;
                context.set_dim(dim);
                // Style formats may re-enter the pane; read its palette only after expansion has ended.
                let screens = self
                    .ui
                    .mux()
                    .screens();
                screens
                    .with_pane(key, |pane| {
                        context.set_palette(pane.colour_palette());
                    })
                    .expect("writer pane screens are registered");
                context.set_client_route(Some(ClientRoute::PaneClients));
                context.set_target(DrawingTarget::Pane {
                    pane: key,
                });
            }
        }
        if state.sync_started() {
            return false;
        }
        if let Some(key) = pane {
            let needs_sync = pane_needs_sync(self.ui, key) || is_sync;
            if needs_sync {
                context
                    .flags_mut()
                    .insert(DrawingFlags::SYNC);
            }
        } else if is_sync {
            context
                .flags_mut()
                .insert(DrawingFlags::SYNC);
        }
        true
    }

    /// Resolves the client policy without duplicating pane selection or placement rules.
    pub(crate) fn select_client(&self, context: &mut DrawingContext, client: ClientKey) -> ClientSelection {
        match context
            .client_route()
            .expect("dispatch without client route")
        {
            ClientRoute::PaneClients => self.set_client(context, client),
        }
    }

    /// Damages the given rows of a live pane target; non-pane or removed targets are ignored.
    /// Port of `screen_write_redraw_cb()`; invoked outside the output projection's registry borrow.
    fn redraw_callback(&self, context: &DrawingContext, row: u32, count: u32) {
        // Step 1: only a live pane target can contribute window damage.
        let DrawingTarget::Pane {
            pane,
        } = context.target()
        else {
            return;
        };
        self.ui
            .mux()
            .with_registry_mut(|registry| {
                let Some(pane) = registry.pane(pane) else { return };
                let position = pane.position();
                let size = pane.size();
                let window = pane
                    .window_key()
                    .expect("writer pane has a window");
                let x0 = position
                    .x
                    .max(0);
                let y0 = (position.y + row as i32).max(0);
                let x1 = position.x + size.width as i32;
                let y1 = position.y + row as i32 + count as i32;
                // Step 2: clip signed floating-pane origins before recording a nonempty damage rectangle.
                if x1 <= x0 || y1 <= y0 {
                    return;
                }
                registry
                    .window_mut(window)
                    .expect("writer window is registered")
                    .damage_area(Rect {
                        origin: Point {
                            x: x0 as u32,
                            y: y0 as u32,
                        },
                        size: Size {
                            width: (x1 - x0) as u32,
                            height: (y1 - y0) as u32,
                        },
                    });
            });
    }

    /// A client unable to scroll contributes its actual fallback rows to the shared sync tracker.
    fn sync_redraw_callback(&self, context: &DrawingContext, row: u32, count: u32) {
        let DrawingTarget::Pane {
            pane,
        } = context.target()
        else {
            return;
        };
        let screens = self
            .ui
            .mux()
            .screens();
        screens
            .with_pane_mut(pane, |screens| {
                screens
                    .sync_output_mut()
                    .mark(
                        context
                            .size()
                            .height,
                        row,
                        count,
                    );
            })
            .expect("sync pane screens are registered");
    }

    /// Selects a client for pane output and installs its viewport/status-adjusted target placement.
    /// Port of `screen_write_set_client_cb()`; missing or unshown targets are skipped. A pending
    /// pane/client redraw stops fan-out and may mark deferred redraw flags, while `INVISIBLE_PANES`
    /// selects any session linked to the pane's window without normal placement updates.
    fn set_client(&self, context: &mut DrawingContext, client_key: ClientKey) -> ClientSelection {
        // Step 1: capture live pane/client facts before checking fan-out eligibility.
        let DrawingTarget::Pane {
            pane: pane_key,
            ..
        } = context.target()
        else {
            return ClientSelection::Skip;
        };
        let Some(placement) = self.client_placement(client_key, pane_key) else {
            return ClientSelection::Skip;
        };
        if context
            .flags()
            .contains(DrawingFlags::INVISIBLE_PANES)
        {
            let linked = self.session_links_window(client_key, placement.window);
            return if linked {
                ClientSelection::Send
            } else {
                ClientSelection::Skip
            };
        }
        // Step 2: normal output requires current-window membership and no already-deferred redraw.
        if placement.current_window != Some(placement.window) || !placement.has_layout {
            return ClientSelection::Skip;
        }
        if self
            .ui
            .mux()
            .screens()
            .drawing_suppressed(pane_key)
        {
            return ClientSelection::Stop;
        }
        if placement
            .client_flags
            .intersects(ClientFlags::REDRAW_WINDOW)
        {
            crate::log_debug!(
                "screen_write_set_client_cb: adding %{} to deferred redraw",
                placement
                    .pane_id
                    .get()
            );
            self.ui
                .mux()
                .screens()
                .insert_flags(pane_key, ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
            return ClientSelection::Stop;
        }
        // Step 3: commit viewport and pane placement only after eligibility, then account for top status.
        let (bigger, visible) = placement.viewport;
        *context.visible_rect_mut() = visible;
        context
            .flags_mut()
            .set(DrawingFlags::WINDOW_BIGGER, bigger);
        *context.window_offset_mut() = placement.position;
        *context.terminal_offset_mut() = placement.position;
        if StatusView::new(self.ui).at_line(client_key) == Some(0) {
            context
                .terminal_offset_mut()
                .y += StatusView::new(self.ui).line_size(client_key) as i32;
        }
        ClientSelection::Send
    }

    /// Snapshot phase of `screen_write_set_client_cb()`, retaining the original joint-borrow boundary.
    /// Missing pane/client/window state returns `None` without mutating output context or allocating storage.
    fn client_placement(&self, client_key: ClientKey, pane_key: PaneKey) -> Option<PaneClientPlacement> {
        self.ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(client_key)?;
                let current_window = clients
                    .client_current_window(models, client_key)
                    .and_then(|window| window.key());
                let pane = models.pane(pane_key)?;
                let window = pane.window_key()?;
                models.window_storage(window)?;
                Some(PaneClientPlacement {
                    window,
                    has_layout: pane
                        .layout_cell()
                        .is_some(),
                    pane_id: pane.id(),
                    position: pane.position(),
                    client_flags: client.flags(),
                    viewport: client
                        .tty()
                        .window_view(),
                    current_window,
                })
            })
    }

    /// Invisible-pane membership phase of `screen_write_set_client_cb()`, without placement mutation.
    /// Tests links in the client's live session rather than only its current window.
    ///
    /// # Panics
    /// Requires a registered client attached to a registered session.
    fn session_links_window(&self, client_key: ClientKey, window: WindowKey) -> bool {
        self.ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client(client_key)?;
                let _current_window = clients
                    .client_current_window(models, client_key)
                    .and_then(|window| window.key());
                let session = client
                    .session_key()
                    .and_then(|session| models.session(session))
                    .expect("attached client session is not registered");
                Some(
                    session
                        .windows()
                        .values()
                        .any(|&key| {
                            models
                                .winlink(key)
                                .is_some_and(|link| link.window_key() == Some(window))
                        }),
                )
            })
            .expect("attached client session is not registered")
    }
}

/// Inactive panes and panes with a mode screen require synchronized output.
fn pane_needs_sync(ui: UiBorrow<'_>, key: PaneKey) -> bool {
    ui.mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is not registered");
            let window = registry
                .window_storage(
                    pane.window_key()
                        .expect("pane has no window key"),
                )
                .expect("writer window is not registered");
            window.active_key() != Some(key)
                || ui
                    .with_pane_ui(key, PaneUi::has_mode_screen)
                    .unwrap_or(false)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::kernel::colour::Colour;
    use crate::mux::window::VisibleRange;

    mod prepared_tty_dispatch {
        use super::*;
        use crate::emulator::screen::Screen;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::model_key::SessionKey;
        use crate::tty::test_support;
        use std::ptr;

        /// Readiness precedes selection, and Stop prevents selecting the next client.
        #[test]
        fn callback_outcomes_control_dispatch_without_reordering_clients() {
            let outcomes: [(&str, [&[u8]; 2]); 4] = [
                ("stop", [b"", b""]),
                ("skip", [b"", b"selected"]),
                ("send", [b"selected", b"selected"]),
                ("unready", [b"", b"selected"]),
            ];
            for (outcome, expected) in outcomes {
                let fixture = PaneFixture::new(2);
                let core = fixture.core();
                let mux = core.mux_borrow();
                let client_input = core.client_borrow();
                let clients = client_input.with_clients(|clients| {
                    clients
                        .active_client_keys()
                        .to_vec()
                });
                if outcome == "stop" {
                    mux.screens()
                        .mark_redraw(fixture.pane());
                } else if outcome == "skip" {
                    // Keep the first client ready, but attach it to a session not showing the pane.
                    let other = crate::server::session_lifecycle::create_session(
                        core.server_borrow(),
                        crate::mux::session::SessionInit {
                            prefix: None,
                            name: Some(b"other"),
                            cwd: None,
                            environment: Box::default(),
                            options: Box::new(crate::config::options::OptionStore::new(Some(
                                crate::config::options::OptionScope::SESSION,
                            ))),
                            termios: None,
                        },
                    );
                    client_input.with_registry_and_clients_mut(|registry, clients| {
                        let first = clients.client_keys()[0];
                        clients
                            .client_mut(first)
                            .unwrap()
                            .set_session(registry.session(other));
                    });
                } else if outcome == "unready" {
                    client_input.with_clients_mut(|registry| {
                        registry
                            .client_mut(clients[0])
                            .unwrap()
                            .apply_flags(ClientFlags::SUSPENDED, ClientFlags::empty());
                    });
                }
                let mut context = DrawingContext::default();
                context.set_client_route(Some(ClientRoute::PaneClients));
                context.set_target(DrawingTarget::Pane {
                    pane: fixture.pane(),
                });
                let prepared = mux
                    .screens()
                    .with_pane(fixture.pane(), |screens| {
                        PreparedTtyDispatch::prepare(
                            ScreenOutputCommand::RawString(b"selected"),
                            &mut context,
                            screens.base(),
                        )
                    })
                    .unwrap();
                let output = ScreenDispatch::new(core.ui_borrow());
                let mut selected = Vec::new();
                output.send_prepared(prepared, |context, client| {
                    selected.push(client);
                    output.select_client(context, client)
                });
                let expected_selected = match outcome {
                    "stop" => &clients[..1],
                    "unready" => &clients[1..],
                    _ => &clients[..],
                };
                assert_eq!(selected, expected_selected);
                assert_eq!(fixture.tty_bytes(0), expected[0]);
                assert_eq!(fixture.tty_bytes(1), expected[1]);
            }
        }

        fn ready_client(core: &CoreState, session: SessionKey, name: &[u8]) -> ClientKey {
            let key = crate::client::test_support::register_test_client_with_flags_and_session(
                core,
                name,
                ClientFlags::TERMINAL,
                Some(session),
            );
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .install_term(Box::new(crate::tty::term::TermCaps::new(b"snapshot", None)));
                });
            key
        }

        #[test]
        fn each_send_snapshots_accept_order_and_rechecks_retained_storage() {
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let client_input = core.client_borrow();
            let first = client_input.with_clients(|clients| clients.active_client_keys()[0]);
            let session = client_input.with_clients(|clients| {
                let client = clients
                    .client(first)
                    .unwrap();
                client
                    .session_key()
                    .unwrap()
            });
            let retained = ready_client(core, session, b"retained");
            let removed = ready_client(core, session, b"removed");
            let mut context = DrawingContext::default();
            context.set_client_route(Some(ClientRoute::PaneClients));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let mut added = None;
            let mut removed_owner = None;
            let mut selected = Vec::new();
            let output = ScreenDispatch::new(core.ui_borrow());

            // Step 1: mutate membership after the snapshot, before the next readiness check.
            let prepared = mux
                .screens()
                .with_pane(fixture.pane(), |screens| {
                    PreparedTtyDispatch::prepare(
                        ScreenOutputCommand::RawString(b"first"),
                        &mut context,
                        screens.base(),
                    )
                })
                .unwrap();
            output.send_prepared(prepared, |context, client| {
                selected.push(client);
                if client == first {
                    added = Some(ready_client(core, session, b"added"));
                    removed_owner = client_input.with_clients_mut(|clients| {
                        assert!(clients.detach_client(retained));
                        assert!(clients.detach_client(removed));
                        assert_eq!(clients.unpin_client(removed), Ok(0));
                        clients.remove_client(removed)
                    });
                }
                output.select_client(context, client)
            });
            let added = added.unwrap();
            // Readiness deliberately resolves client(), not active_client(): retained storage still receives output.
            assert_eq!(selected, [first, retained]);
            assert_eq!(fixture.tty_bytes(0), b"first");
            assert_eq!(test_support::tty_bytes(core, retained), b"first");
            assert_eq!(test_support::tty_bytes(core, added), b"");
            let removed_tty = removed_owner
                .as_ref()
                .unwrap()
                .tty();
            assert_eq!(removed_tty.output_len(), 0);

            // Step 2: the next send takes a fresh snapshot, including only the new active membership.
            selected.clear();
            let prepared = mux
                .screens()
                .with_pane(fixture.pane(), |screens| {
                    PreparedTtyDispatch::prepare(
                        ScreenOutputCommand::RawString(b"second"),
                        &mut context,
                        screens.base(),
                    )
                })
                .unwrap();
            output.send_prepared(prepared, |context, client| {
                selected.push(client);
                output.select_client(context, client)
            });
            assert_eq!(selected, [first, added]);
            assert_eq!(fixture.tty_bytes(0), b"firstsecond");
            assert_eq!(test_support::tty_bytes(core, added), b"second");
            assert_eq!(test_support::tty_bytes(core, retained), b"");
        }

        #[test]
        fn prepared_dispatch_borrows_payloads_but_not_the_screen() {
            let core = test_support::drawing_core();
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                12,
                6,
                0,
            );
            let mut context = DrawingContext::default();
            context.capture_drawing_state(&screen);
            let cell = GRID_DEFAULT_CELL;
            let bytes = *b"abc";
            let prepared = PreparedTtyDispatch::prepare(
                ScreenOutputCommand::Cells {
                    cell: &cell,
                    bytes: &bytes,
                },
                &mut context,
                &screen,
            );
            screen.set_cursor_x(7);
            let ScreenOutputCommand::Cells {
                cell: borrowed_cell,
                bytes: borrowed_bytes,
            } = prepared.command
            else {
                unreachable!("prepared command keeps its variant");
            };
            assert!(ptr::eq(borrowed_cell, &cell));
            assert!(ptr::eq(borrowed_bytes.as_ptr(), bytes.as_ptr()));
            let output = ScreenDispatch::new(core.ui_borrow());
            output.send_prepared(prepared, |context, client| output.select_client(context, client));
            assert_eq!(screen.cursor_x(), 7);
        }
    }

    #[test]
    fn range_projection_preserves_inline_spans_and_reuses_spilled_storage() {
        use crate::emulator::screen_output::visible_width;

        for count in [0, 1, 2, 3, 8] {
            let ranges: SmallVec<[VisibleRange; 2]> = (0..count)
                .map(|index| VisibleRange {
                    px: index * 5,
                    nx: index % 3,
                })
                .collect();
            let spilled = ranges.spilled();
            let capacity = ranges.capacity();
            let address = ranges
                .as_ptr()
                .cast::<u8>();
            let projected = project_ranges(ranges);
            assert_eq!(projected.spilled(), spilled);
            assert_eq!(projected.capacity(), capacity);
            if spilled {
                assert_eq!(
                    projected
                        .as_ptr()
                        .cast::<u8>(),
                    address
                );
            }
            let expected: Vec<_> = (0..count)
                .map(|index| index * 5..index * 5 + index % 3)
                .collect();
            assert_eq!(projected.as_slice(), expected);
            assert_eq!(
                visible_width(&projected),
                (0..count)
                    .map(|index| index % 3)
                    .sum::<u32>()
            );
            for x in 0..count * 5 {
                assert_eq!(
                    position_is_visible(&projected, x),
                    expected
                        .iter()
                        .any(|range| range.contains(&x))
                );
            }
        }
        // A previously spilled row can shrink below the inline limit without losing its reusable allocation.
        let mut ranges: SmallVec<[VisibleRange; 2]> = SmallVec::with_capacity(8);
        ranges.push(VisibleRange {
            px: 7,
            nx: 0,
        });
        let address = ranges
            .as_ptr()
            .cast::<u8>();
        let capacity = ranges.capacity();
        let projected = project_ranges(ranges);
        assert!(projected.spilled());
        assert_eq!(projected.capacity(), capacity);
        assert_eq!(
            projected
                .as_ptr()
                .cast::<u8>(),
            address
        );
        assert_eq!(projected.as_slice(), std::slice::from_ref(&(7..7)));
    }

    #[test]
    fn sync_redraw_callback_marks_only_the_given_rows() {
        let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        mux.with_registry_and_screens_mut(|_, screens| {
            let pane = screens
                .get_mut(fixture.pane())
                .unwrap();
            pane.sync_output_mut()
                .scroll(5, 1, 4, 1, Colour::Default);
            pane.sync_dirty_rows_mut()
                .fill(false);
        });
        let mut context = DrawingContext::default();
        context.set_target(DrawingTarget::Pane {
            pane: fixture.pane(),
        });
        mux.with_registry_and_screens(|_, screens| {
            context.capture_drawing_state(
                screens
                    .get(fixture.pane())
                    .unwrap()
                    .base(),
            )
        });
        context.set_redraw_route(Some(RedrawRoute::SyncPane));
        ScreenDispatch::new(core.ui_borrow()).redraw(&context, 2, 1);
        mux.with_registry_and_screens_mut(|_, screens| {
            assert_eq!(
                screens
                    .get_mut(fixture.pane())
                    .unwrap()
                    .sync_dirty_rows_mut(),
                &[false, false, true, false, false]
            );
        });
    }

    #[test]
    fn redraw_callback_damages_only_requested_rows_without_pane_redraw() {
        let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
        let core = fixture.core();
        let mut context = DrawingContext::default();
        context.set_target(DrawingTarget::Pane {
            pane: fixture.pane(),
        });
        context.set_redraw_route(Some(RedrawRoute::Pane));
        ScreenDispatch::new(core.ui_borrow()).redraw(&context, 2, 1);
        core.mux_borrow()
            .with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert!(
                    !core
                        .mux_borrow()
                        .screens()
                        .pane_redraw_pending(pane.model_key())
                );
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .unwrap(),
                    )
                    .unwrap();
                assert_eq!(
                    window.damage(),
                    &[Rect {
                        origin: Point {
                            x: 0,
                            y: 2
                        },
                        size: Size {
                            width: 20,
                            height: 1
                        }
                    }]
                );
            });
    }

    #[test]
    fn enclosing_floating_pane_obscures_the_tiled_pane() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::geometry::Size;
        use crate::mux::spawn::SpawnFlags;
        use crate::server::layout_fix::resize_pane;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let window = core
            .mux_borrow()
            .with_registry(|registry| {
                registry
                    .pane(fixture.pane())
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
        let floating =
            crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, SpawnFlags::FLOATING);
        core.mux_borrow()
            .with_registry_mut(|registry| {
                let cell = registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut()
                    .create(None);
                registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut()
                    .set_floating(cell, true);
                let pane = registry
                    .pane_mut(floating)
                    .unwrap();
                pane.set_layout_cell(Some(cell));
                pane.set_position(Point {
                    x: 1,
                    y: 0,
                });
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                pane.set_position(Point {
                    x: 5,
                    y: 1,
                });
            });
        resize_pane(
            core.server_borrow(),
            floating,
            Size {
                width: 18,
                height: 5,
            },
        );
        resize_pane(
            core.server_borrow(),
            fixture.pane(),
            Size {
                width: 8,
                height: 3,
            },
        );

        let output = ScreenDispatch::new(core.ui_borrow());
        assert!(WriterDispatchState::for_pane(fixture.pane()).pane_is_obscured(&output));
        assert!(!WriterDispatchState::for_pane(floating).pane_is_obscured(&output));
    }

    #[test]
    fn menu_overlap_obscures_but_touching_edges_do_not() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::border::BoxLines;
        use crate::kernel::geometry::Size;
        use crate::server::layout_fix::resize_pane;
        use crate::server::window_menu::display_menu as menu_display;
        use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys()[0]);
        menu_display(
            core.server_borrow(),
            Menu::new(mux.widths(), b"menu"),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point {
                    x: 6,
                    y: 1,
                },
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: None,
            },
        )
        .unwrap();

        let output = ScreenDispatch::new(core.ui_borrow());
        assert!(WriterDispatchState::for_pane(fixture.pane()).pane_is_obscured(&output));
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(fixture.pane())
                .unwrap()
                .set_position(Point {
                    x: 14,
                    y: 1,
                })
        });
        // Keep the pane inside the window so only menu intersection is tested.
        resize_pane(
            core.server_borrow(),
            fixture.pane(),
            Size {
                width: 6,
                height: 3,
            },
        );
        assert!(!WriterDispatchState::for_pane(fixture.pane()).pane_is_obscured(&output));
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(fixture.pane())
                .unwrap()
                .set_position(Point {
                    x: 0,
                    y: 3,
                })
        });
        resize_pane(
            core.server_borrow(),
            fixture.pane(),
            Size {
                width: 20,
                height: 2,
            },
        );
        assert!(!WriterDispatchState::for_pane(fixture.pane()).pane_is_obscured(&output));
    }

    #[test]
    fn initializer_palette_defaults_follow_the_pure_initializer() {
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_write::WriterTarget;
        use crate::kernel::colour::{AnsiColour, ColourPalette};

        fn initialize(target: WriterTarget, context: &mut DrawingContext) {
            assert!(matches!(target, WriterTarget::Detached));
            assert_eq!(*context.defaults(), GRID_DEFAULT_CELL);
            let mut palette = ColourPalette::default();
            palette.set_foreground(Colour::Basic(AnsiColour::Green));
            palette.set_background(Colour::Basic(AnsiColour::Blue));
            context.set_palette(&palette);
            context
                .defaults_mut()
                .foreground = Colour::Basic(AnsiColour::Red);
        }

        let core = crate::tty::test_support::drawing_core();
        let mut screen = Screen::default();
        screen.init(
            core.ui_borrow()
                .screen_resources(),
            12,
            6,
            0,
        );
        let mut screen = WriterScreen::from(&mut screen);
        let mut state = WriterDispatchState::for_callback(Some(initialize), WriterTarget::Detached);
        let mut context = DrawingContext::default();
        state.initialize(&ScreenDispatch::new(core.ui_borrow()), &mut screen, &mut context, false, false);
        assert_eq!(
            context
                .defaults()
                .foreground,
            Colour::Basic(AnsiColour::Red)
        );
        assert_eq!(
            context
                .defaults()
                .background,
            Colour::Basic(AnsiColour::Blue)
        );
        assert_eq!(context.client_route(), None);
        assert_eq!(context.redraw_route(), None);
    }

    #[test]
    fn sync_scroll_restores_each_previous_redraw_route_after_fanout() {
        use crate::emulator::screen::Screen;
        use crate::emulator::test_support::input::PaneFixture;

        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let mut screen = Screen::default();
        screen.init(
            core.ui_borrow()
                .screen_resources(),
            20,
            5,
            0,
        );
        let mut screen = WriterScreen::from(&mut screen);
        let mut state = WriterDispatchState::for_pane(fixture.pane());
        let mut context = DrawingContext::default();
        let output = ScreenDispatch::new(core.ui_borrow());
        state.initialize(&output, &mut screen, &mut context, false, false);
        for previous in [None, Some(RedrawRoute::Pane), Some(RedrawRoute::SyncPane)] {
            context.set_redraw_route(previous);
            state.send_sync_scroll(&output, &mut screen, &mut context, 1);
            assert_eq!(context.redraw_route(), previous);
        }
    }

    mod client_selection {
        use super::*;
        use crate::emulator::test_support::input::PaneFixture;

        /// C screen-write.c:159–175: Skip/Stop leave placement untouched; client redraw also defers pane redraw.
        #[test]
        fn rejected_clients_do_not_publish_viewport_or_status_placement() {
            for reason in ["other-window", "no-layout", "pane-redraw", "pane-drop", "client-redraw"] {
                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                let mux = core.mux_borrow();
                let client = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_keys()[0]);
                core.client_borrow()
                    .with_registry_and_clients_mut(|models, clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        match reason {
                            "other-window" => models
                                .session_mut(
                                    client
                                        .session_key()
                                        .unwrap(),
                                )
                                .unwrap()
                                .set_current_key(None),
                            "no-layout" => models
                                .pane_mut(fixture.pane())
                                .unwrap()
                                .set_layout_cell(None),
                            "pane-redraw" => mux
                                .screens()
                                .mark_redraw(fixture.pane()),
                            "pane-drop" => mux
                                .screens()
                                .insert_flags(fixture.pane(), crate::emulator::pane_screens::ScreenFlags::DROP),
                            "client-redraw" => {
                                client.apply_flags(ClientFlags::REDRAW_WINDOW, ClientFlags::empty())
                            }
                            _ => unreachable!(),
                        }
                    });
                let mut context = DrawingContext::default();
                context.set_target(DrawingTarget::Pane {
                    pane: fixture.pane(),
                });
                let visible = Rect {
                    origin: Point {
                        x: 7,
                        y: 8,
                    },
                    size: Size {
                        width: 9,
                        height: 10,
                    },
                };
                *context.visible_rect_mut() = visible;
                *context.window_offset_mut() = Point {
                    x: 11,
                    y: 12,
                };
                *context.terminal_offset_mut() = Point {
                    x: 13,
                    y: 14,
                };
                context
                    .flags_mut()
                    .insert(DrawingFlags::WINDOW_BIGGER);

                let selected = ScreenDispatch::new(core.ui_borrow()).set_client(&mut context, client);

                let expected = if matches!(reason, "other-window" | "no-layout") {
                    ClientSelection::Skip
                } else {
                    ClientSelection::Stop
                };
                assert_eq!(selected, expected, "{reason}");
                assert_eq!(context.visible_rect(), visible, "{reason}");
                assert_eq!(
                    context.window_offset(),
                    Point {
                        x: 11,
                        y: 12
                    },
                    "{reason}"
                );
                assert_eq!(
                    context.terminal_offset(),
                    Point {
                        x: 13,
                        y: 14
                    },
                    "{reason}"
                );
                assert!(
                    context
                        .flags()
                        .contains(DrawingFlags::WINDOW_BIGGER),
                    "{reason}"
                );
                if reason == "client-redraw" {
                    assert!(
                        mux.screens()
                            .flags(fixture.pane())
                            .contains(ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR)
                    );
                }
            }
        }

        /// C screen-write.c:153–157, tty.c:1128–1162: invisible output follows session links, not the current window.
        #[test]
        fn invisible_fanout_uses_live_links_and_bypasses_normal_placement() {
            let fixture = PaneFixture::new(2);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let client_input = core.client_borrow();
            let clients = client_input.with_clients(|clients| clients.client_keys());
            let linked_session = client_input.with_clients(|registry| {
                registry
                    .client(clients[0])
                    .unwrap()
                    .session_key()
                    .unwrap()
            });
            let other_session = crate::client::test_support::session(core, b"unlinked");
            let other_window = crate::server::window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
            let other_link =
                crate::server::session_links::attach(core.server_borrow(), linked_session, other_window, 1)
                    .unwrap();
            client_input.with_registry_and_clients_mut(|models, registry| {
                models
                    .session_mut(linked_session)
                    .unwrap()
                    .set_current_key(Some(other_link));
                let pane = models
                    .pane_mut(fixture.pane())
                    .unwrap();
                mux.screens()
                    .insert_flags(
                        pane.model_key(),
                        crate::emulator::pane_screens::ScreenFlags::REDRAW
                            | crate::emulator::pane_screens::ScreenFlags::DROP,
                    );
                pane.set_layout_cell(None);
                registry
                    .client_mut(clients[1])
                    .unwrap()
                    .set_session(models.session(other_session));
                for key in &clients {
                    let client = registry
                        .client_mut(*key)
                        .unwrap();
                    client.apply_flags(ClientFlags::REDRAW_WINDOW, ClientFlags::empty());
                    client
                        .tty_mut()
                        .insert_flags(crate::tty::TtyFlags::FREEZE);
                }
            });
            let mut context = DrawingContext::default();
            context.set_client_route(Some(ClientRoute::PaneClients));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            context
                .flags_mut()
                .insert(DrawingFlags::INVISIBLE_PANES);
            *context.terminal_offset_mut() = Point {
                x: 13,
                y: 14,
            };
            let mut selected = Vec::new();

            let prepared = mux
                .screens()
                .with_pane(fixture.pane(), |screens| {
                    PreparedTtyDispatch::prepare(
                        ScreenOutputCommand::RawString(b"linked"),
                        &mut context,
                        screens.base(),
                    )
                })
                .unwrap();
            let output = ScreenDispatch::new(core.ui_borrow());
            output.send_prepared(prepared, |context, client| {
                let result = output.select_client(context, client);
                assert_eq!(
                    result,
                    if client == clients[0] {
                        ClientSelection::Send
                    } else {
                        ClientSelection::Skip
                    }
                );
                selected.push(client);
                result
            });

            assert_eq!(selected, clients);
            assert_eq!(
                context.terminal_offset(),
                Point {
                    x: 13,
                    y: 14
                }
            );
            assert_eq!(fixture.tty_bytes(0), b"linked");
            assert_eq!(fixture.tty_bytes(1), b"");
        }

        /// C screen-write.c:127–144, tty.c:1105–1126: target damage commits before fanout selects the next client.
        #[test]
        fn scroll_fallback_damages_the_target_before_the_next_client_is_selected() {
            let fixture = PaneFixture::new(2);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let clients = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys());
            let window = mux.with_registry(|models| {
                models
                    .pane(fixture.pane())
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            mux.with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .clear_damage()
            });
            let mut context = DrawingContext::default();
            mux.screens()
                .with_pane(fixture.pane(), |screens| context.capture_drawing_state(screens.base()))
                .unwrap();
            context.set_client_route(Some(ClientRoute::PaneClients));
            context.set_redraw_route(Some(RedrawRoute::Pane));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let damage = Rect {
                origin: Point {
                    x: 0,
                    y: 0,
                },
                size: Size {
                    width: 20,
                    height: 5,
                },
            };
            let mut selected = Vec::new();

            let prepared = mux
                .screens()
                .with_pane(fixture.pane(), |screens| {
                    PreparedTtyDispatch::prepare(ScreenOutputCommand::ScrollUp(1), &mut context, screens.base())
                })
                .unwrap();
            let output = ScreenDispatch::new(core.ui_borrow());
            output.send_prepared(prepared, |context, client| {
                let before = mux.with_registry(|models| {
                    models
                        .window_storage(window)
                        .unwrap()
                        .damage()
                        .to_vec()
                });
                assert_eq!(before, if selected.is_empty() { vec![] } else { vec![damage] });
                selected.push(client);
                output.select_client(context, client)
            });

            assert_eq!(selected, clients);
            mux.with_registry(|models| {
                assert_eq!(
                    models
                        .window_storage(window)
                        .unwrap()
                        .damage(),
                    &[damage]
                );
                assert!(
                    !mux.screens()
                        .pane_redraw_pending(fixture.pane())
                );
            });
            assert_eq!(fixture.tty_bytes(0), b"");
            assert_eq!(fixture.tty_bytes(1), b"");
        }

        /// Given a visible pane, when it is deferred for redraw, then dispatch stops except for invisible-pane output.
        #[test]
        fn redraw_stops_pane_output_but_invisible_output_still_selects_linked_clients() {
            // Given
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            // When / Then
            let output = ScreenDispatch::new(core.ui_borrow());
            assert_eq!(output.set_client(&mut context, client), ClientSelection::Skip);
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            assert_eq!(output.set_client(&mut context, client), ClientSelection::Send);
            assert_eq!(
                (
                    context
                        .visible_rect()
                        .size
                        .width,
                    context
                        .visible_rect()
                        .size
                        .height
                ),
                (20, 5)
            );
            core.mux_borrow()
                .screens()
                .mark_redraw(fixture.pane());
            assert_eq!(output.set_client(&mut context, client), ClientSelection::Stop);
            context
                .flags_mut()
                .insert(DrawingFlags::INVISIBLE_PANES);
            assert_eq!(output.set_client(&mut context, client), ClientSelection::Send);
        }
    }
}
