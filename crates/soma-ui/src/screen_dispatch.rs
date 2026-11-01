use std::ops::Range;
use std::time::Duration;

use smallvec::SmallVec;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_emulator::drawing_context::{ClientRoute, DrawingContext, DrawingTarget, RedrawRoute};
use soma_emulator::pane_screens::ScreenFlags;
use soma_emulator::screen_output::{
    ClientSelection, DrawingFlags, DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand,
};
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_format::pane_styles::PaneStyles;
use soma_kernel::cell::{Cell, CellFlags};
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::model_key::{ClientKey, PaneKey, WindowKey};
use soma_kernel::pane_id::PaneId;
use soma_mux::window::panes::Panes;
use soma_mux::window::visible::{VisibleRange, window_visible_ranges};
use soma_tty::client_tty::tty_command_context::{PreparedTtyDispatch, client_ready};
use tokio::time::Instant;

use crate::pane::pane_ui::PaneUi;
use crate::status::view::StatusView;
use crate::ui_borrow::UiBorrow;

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
    /// Installs pane style and output routes with the source screen already released.
    /// Style expansion may re-enter the pane; no palette borrow survives that expansion.
    fn install_pane_target(&self, context: &mut DrawingContext, pane: PaneKey) {
        let (defaults, dim) = PaneStyles::new(
            self.ui
                .formats(),
            pane,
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
            .with_pane(pane, |pane| {
                context.set_palette(pane.colour_palette());
            })
            .expect("writer pane screens are registered");
        context.set_client_route(Some(ClientRoute::PaneClients));
        context.set_target(DrawingTarget::Pane {
            pane,
        });
    }

    /// Queries UI synchronization policy with the pane writer's screen already released.
    fn pane_needs_sync(&self, pane: PaneKey) -> bool {
        pane_needs_sync(self.ui, pane)
    }

    /// Arms one coalesced 10 ms window-offset deadline after a pane writer moves its cursor.
    fn cursor_moved(&self, pane: PaneKey) {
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
            deadlines.arm(owner, DeadlineKind::WindowOffset, order, Instant::now() + Duration::from_millis(10));
        }
    }

    /// Copies the registered pane's signed window origin.
    fn pane_offset(&self, pane: PaneKey) -> Point<i32> {
        self.ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .expect("writer pane is not registered");
                pane.position()
            })
    }

    /// Computes window-coordinate spans not covered by higher panes, releasing the writer screen first.
    fn uncovered_ranges(
        &self,
        pane: PaneKey,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> DrawingRanges {
        screen.released(|| {
            let target = Some((
                self.ui
                    .mux(),
                pane,
            ));
            let window = self
                .ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .expect("writer pane is registered")
                        .window_key()
                        .expect("writer pane has a window")
                });
            let menu_area = self
                .ui
                .with_window_ui(window, |ui| ui.menu_area())
                .flatten();
            project_ranges(window_visible_ranges(target, menu_area, x, y, width))
        })
    }

    /// Queries whether a menu, window edge or higher floating pane obscures this pane.
    /// Port of `screen_write_pane_is_obscured()`; caching belongs to the writer.
    fn pane_is_obscured(&self, key: PaneKey) -> bool {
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
            return true;
        }
        // Signed edges preserve the obscuration of negative floating-pane origins.
        if position.x < 0
            || position.y < 0
            || position.x + pane_size.width as i32 > size.width as i32
            || position.y + pane_size.height as i32 > size.height as i32
        {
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
        above
            .into_iter()
            .rev()
            .any(|above_key| self.higher_pane_overlaps(key, above_key, window_key, active_hides))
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
        let ranges = self.uncovered_ranges(key, screen, pane_x, pane_y + y as i32, columns);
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
        let key = state
            .pane_key()
            .expect("dispatch has no pane key");
        if !context
            .flags()
            .contains(DrawingFlags::PANE_OBSCURED)
            || !screen.released(|| {
                self.ui
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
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

    /// Resolves the client policy without duplicating pane selection or placement rules.
    pub(crate) fn select_client(&self, context: &mut DrawingContext, client: ClientKey) -> ClientSelection {
        match context
            .client_route()
            .expect("dispatch without client route")
        {
            ClientRoute::PaneClients => self.set_client(context, client),
        }
    }

    /// Damages the given rows of a live pane target; removed targets are ignored.
    /// Port of `screen_write_redraw_cb()`; invoked outside the output projection's registry borrow.
    fn redraw_callback(&self, context: &DrawingContext, row: u32, count: u32) {
        // Step 1: only a live pane target can contribute window damage.
        let DrawingTarget::Pane {
            pane,
        } = context.target()
        else {
            unreachable!("detached writers never reach the output port")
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
            unreachable!("detached writers never reach the output port")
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
            soma_platform::log_debug!(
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

/// Projects mux spans while keeping inline rows inline and reusing spilled storage in place.
fn project_ranges(ranges: SmallVec<[VisibleRange; 2]>) -> DrawingRanges {
    if !ranges.spilled() {
        return ranges
            .into_iter()
            .map(|range| range.px..range.px + range.nx)
            .collect();
    }
    // Both elements have the same size/alignment; Vec's in-place collect retains the original allocation.
    let projected: Vec<Range<u32>> = ranges
        .into_vec()
        .into_iter()
        .map(|range| range.px..range.px + range.nx)
        .collect();
    SmallVec::from_vec(projected)
}

/// Test hooks for other crates' tests: the dispatcher type is private to ui.
#[cfg(test)]
pub mod test_hooks {
    use super::{ScreenDispatch, ScreenOutput, UiBorrow};

    /// The output dispatcher a pane writer gets over `ui`, as `UiBorrow::with_writer` builds it.
    pub fn screen_dispatch(ui: UiBorrow<'_>) -> impl ScreenOutput + '_ {
        ScreenDispatch::new(ui)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::rc::Rc;

    use soma_kernel::cell::GRID_DEFAULT_CELL;
    use soma_mux::layout;
    use soma_runtime::flow::transport_progress::TransportProgress;
    use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    use soma_tty::client_tty::tty::Tty;

    use super::*;
    use crate::test_fixtures::{PaneFixture, UiFixture, empty_term, install_non_command_defaults};

    /// Local terminal access keeps setup on the same client and transport paths as the shared fixture.
    trait TerminalFixture {
        fn clients(&self) -> TerminalClients<'_>;
        fn terminal_client(&self, name: &[u8]) -> ClientKey;
    }

    impl TerminalFixture for UiFixture {
        fn clients(&self) -> TerminalClients<'_> {
            TerminalClients(self)
        }

        fn terminal_client(&self, name: &[u8]) -> ClientKey {
            install_non_command_defaults(
                self.borrow()
                    .mux()
                    .globals(),
            );
            let key = self.client_with(name, ClientFlags::TERMINAL, None);
            let mut resources = IoResources::default();
            let descriptor = File::open("/dev/null").unwrap();
            let resource = resources
                .try_register(UnregisteredResource::fd(descriptor.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            self.clients()
                .with_tty(key, |tty| {
                    tty.native_mut()
                        .register(source, Rc::new(TransportProgress::default()));
                    tty.set_size(
                        Size {
                            width: 80,
                            height: 24,
                        },
                        Size::default(),
                    );
                    tty.install_term(empty_term(
                        self.borrow()
                            .clients()
                            .tty(),
                        name,
                    ));
                });
            key
        }
    }

    /// Only the production transport drains queued terminal bytes.
    struct TerminalClients<'a>(&'a UiFixture);

    impl TerminalClients<'_> {
        fn with_tty<R>(&self, key: ClientKey, update: impl FnOnce(&mut Tty) -> R) -> R {
            self.0
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    update(
                        clients
                            .client_mut(key)
                            .unwrap()
                            .tty_mut(),
                    )
                })
        }

        fn bytes(&self, key: ClientKey) -> Vec<u8> {
            self.0
                .terminal_bytes(key)
        }
    }

    mod tty_output_effects {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_emulator::drawing_context::{DrawingContext, DrawingTarget, RedrawRoute};
        use soma_emulator::screen_output::{DrawingFlags, ScreenOutput, ScreenOutputCommand};
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::{Point, Rect, Size};
        use soma_runtime::runtime_startup;
        use soma_tty::client_tty::tty::TtyFlags;
        use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

        use super::{TerminalFixture, empty_term};
        use crate::screen_dispatch::ScreenDispatch;
        use crate::test_fixtures::{PaneFixture, UiFixture};

        fn redraw_precedes_block_deadline() {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = UiFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture
                .borrow()
                .clients();
            let owner = fixture
                .clients()
                .with_tty(key, |tty| {
                    tty.set_size(
                        Size {
                            width: 1,
                            height: 1,
                        },
                        Size::default(),
                    );
                    tty.insert_flags(TtyFlags::BLOCK);
                    tty.native()
                        .deadline_owner()
                        .unwrap()
                });
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"discarded"));

            // Step 1: stop at the real deadline commit, after the client redraw has been committed.
            let mux = fixture
                .borrow()
                .mux();
            let deadlines = mux
                .deadlines()
                .records()
                .borrow();
            let result = catch_unwind(AssertUnwindSafe(|| {
                clients
                    .output()
                    .send(key, TtyOutputCommand::BlockExpired)
            }));
            assert!(result.is_err(), "the held deadline borrow must stop the commit");
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::ALL_REDRAW)
                );
                assert_eq!(client.discarded(), 9);
            });
            assert!(!deadlines.is_armed(owner, DeadlineKind::TtyBlock));
            drop(deadlines);

            // Step 2: without the borrow conflict, the deadline is armed before the call returns.
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"x"));
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::BlockExpired),
                0
            );
            let deadlines = mux
                .deadlines()
                .records()
                .borrow();
            assert!(deadlines.is_armed(owner, DeadlineKind::TtyBlock));
        }

        fn pane_damage_precedes_return() {
            let fixture = PaneFixture::new(1);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let client = ui
                .clients()
                .with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            mux.screens()
                .with_pane(fixture.pane(), |screens| {
                    context.capture_drawing_state(screens.base());
                });
            context
                .flags_mut()
                .insert(DrawingFlags::WINDOW_BIGGER);
            context.set_redraw_route(Some(RedrawRoute::Pane));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            mux.with_registry(|registry| {
                assert!(
                    registry
                        .window(window)
                        .unwrap()
                        .damage()
                        .is_empty()
                )
            });

            // Drawing commands request target damage, not the block-timer effects tested above.
            let (result, target_redraw) = ui
                .clients()
                .output()
                .send_drawing(client, ScreenOutputCommand::AlignmentTest, &context);
            if let Some((row, count)) = target_redraw {
                ScreenDispatch::new(ui).redraw(&context, row, count);
            }
            assert_eq!(result, 0);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .damage(),
                    &[Rect {
                        origin: Point::default(),
                        size: Size {
                            width: 20,
                            height: 5
                        }
                    }]
                );
            });
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty()
            );
        }

        fn request_and_block_results() {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = UiFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture
                .borrow()
                .clients();
            let mut term = empty_term(clients.tty(), b"results");
            term.apply(b"Ms=M%p1%s;%p2%s;", false);
            fixture
                .clients()
                .with_tty(key, |tty| {
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 1,
                            height: 1,
                        },
                        Size::default(),
                    );
                });
            for command in [TtyOutputCommand::RepeatRequests(31, true), TtyOutputCommand::ClipboardQuery] {
                assert_eq!(
                    clients
                        .output()
                        .send(key, command),
                    0
                );
            }
            fixture
                .clients()
                .with_tty(key, |tty| tty.insert_flags(TtyFlags::STARTED));
            for (command, expected) in [
                (TtyOutputCommand::RepeatRequests(31, false), 1),
                (TtyOutputCommand::RepeatRequests(61, false), 0),
                (TtyOutputCommand::RepeatRequests(61, true), 1),
                (TtyOutputCommand::ClipboardQuery, 1),
                (TtyOutputCommand::ClipboardQuery, 0),
            ] {
                assert_eq!(
                    clients
                        .output()
                        .send(key, command),
                    expected
                );
            }
            assert_eq!(
                fixture
                    .clients()
                    .bytes(key),
                b"M;?;"
            );
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"123456789"));
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                1
            );
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            fixture
                .clients()
                .with_tty(key, |tty| {
                    assert!(
                        tty.flags()
                            .contains(TtyFlags::BLOCK)
                    )
                });
        }

        #[test]
        fn client_output_commits_effects_in_order_and_preserves_results() {
            redraw_precedes_block_deadline();
            pane_damage_precedes_return();
            request_and_block_results();
        }
    }

    fn send_drawing(
        ui: UiBorrow<'_>,
        client: ClientKey,
        command: ScreenOutputCommand<'_>,
        context: &DrawingContext,
    ) {
        let (_, target_redraw) = ui
            .clients()
            .output()
            .send_drawing(client, command, context);
        if let Some((row, count)) = target_redraw {
            ScreenDispatch::new(ui).redraw(context, row, count);
        }
    }

    mod command_output {
        use soma_config::options;
        use soma_emulator::screen::screen::Screen;
        use soma_tty::client_tty::tty::TtyFlags;
        use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

        use super::*;

        /// A live terminal with deterministic capability strings and a three-row drawing target.
        fn fixture() -> (UiFixture, ClientKey, DrawingContext) {
            let fixture = UiFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let extended_keys = options::option_def::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(extended_keys, None);
            let mut term = empty_term(
                fixture
                    .borrow()
                    .clients()
                    .tty(),
                b"test",
            );
            for capability in [b"el=end".as_slice(), b"el1=start", b"Sync=S%p1%d;", b"Ms=%p1%s::%p2%s;"] {
                term.apply(capability, false);
            }
            fixture
                .clients()
                .with_tty(key, |tty| {
                    tty.install_term(term);
                });
            fixture
                .borrow()
                .clients()
                .output()
                .send(key, TtyOutputCommand::Cursor(0, 0));
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .borrow()
                    .screen_resources(),
                80,
                3,
                0,
            );
            let mut context = DrawingContext::default();
            context.capture_drawing_state(&screen);
            *context.defaults_mut() = GRID_DEFAULT_CELL;
            context
                .visible_rect_mut()
                .size = Size {
                width: 80,
                height: 3,
            };
            (fixture, key, context)
        }

        fn execute(
            fixture: &UiFixture,
            key: ClientKey,
            context: &DrawingContext,
            command: ScreenOutputCommand<'_>,
        ) {
            send_drawing(fixture.borrow(), key, command, context);
        }

        fn bytes(fixture: &UiFixture, key: ClientKey) -> Vec<u8> {
            fixture
                .clients()
                .bytes(key)
        }

        /// Given synchronized output, when start and end repeat, then only one pair reaches the terminal.
        #[test]
        fn synchronized_updates_emit_one_start_and_end() {
            // Given
            let (fixture, key, _) = fixture();
            let clients = fixture
                .borrow()
                .clients();
            // When
            for command in [
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncStart,
                TtyOutputCommand::SyncEnd,
                TtyOutputCommand::SyncEnd,
            ] {
                clients
                    .output()
                    .send(key, command);
            }
            // Then
            assert_eq!(bytes(&fixture, key), b"S1;S2;", "repeated synchronized updates changed output");
            fixture
                .clients()
                .with_tty(key, |tty| {
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::SYNCING)
                    )
                });
        }

        /// Given a clipboard capability, when unopened and started terminals receive data, then only started output is encoded.
        #[test]
        fn selection_requires_start_and_preserves_base64_bytes() {
            // Given
            let (fixture, key, context) = fixture();
            let command = ScreenOutputCommand::SetSelection {
                clip: b"c\0",
                data: b"x\xff",
            };
            // When
            execute(&fixture, key, &context, command);
            assert!(bytes(&fixture, key).is_empty(), "unstarted terminal sent selection");
            fixture
                .clients()
                .with_tty(key, |tty| tty.insert_flags(TtyFlags::STARTED));
            execute(&fixture, key, &context, command);
            // Then
            assert_eq!(bytes(&fixture, key), b"c:eP8=;", "clipboard encoding changed");
            assert!(
                fixture
                    .clients()
                    .with_tty(key, |tty| tty
                        .flags()
                        .contains(TtyFlags::NO_BLOCK)),
                "selection lost no-block flag"
            );
        }

        /// Given synchronized output, when starts repeat or output is blocked, then each transition is emitted once.
        #[test]
        fn sync_transitions_ignore_duplicates_and_blocked_output() {
            // Given
            let (fixture, key, _) = fixture();
            let clients = fixture
                .borrow()
                .clients();
            // When
            clients
                .output()
                .send(key, TtyOutputCommand::SyncStart);
            clients
                .output()
                .send(key, TtyOutputCommand::SyncStart);
            fixture
                .clients()
                .with_tty(key, |tty| tty.insert_flags(TtyFlags::BLOCK));
            clients
                .output()
                .send(key, TtyOutputCommand::SyncEnd);
            assert!(
                fixture
                    .clients()
                    .with_tty(key, |tty| tty
                        .flags()
                        .contains(TtyFlags::SYNCING)),
                "blocked end closed sync"
            );
            fixture
                .clients()
                .with_tty(key, |tty| tty.remove_flags(TtyFlags::BLOCK));
            clients
                .output()
                .send(key, TtyOutputCommand::SyncEnd);
            clients
                .output()
                .send(key, TtyOutputCommand::SyncEnd);
            // Then
            assert_eq!(bytes(&fixture, key), b"S1;S2;", "sync sequence changed");
            assert!(
                fixture
                    .clients()
                    .with_tty(key, |tty| !tty
                        .flags()
                        .contains(TtyFlags::SYNCING)),
                "sync stayed open"
            );
        }

        /// Given a target requiring full redraw, alignment produces one full-range fallback and no bytes.
        #[test]
        fn full_redraw_is_requested_once_without_terminal_output() {
            // Given
            use soma_emulator::drawing_context::{DrawingTarget, RedrawRoute};
            use soma_kernel::colour::colour::{Colour, ThemeColour};
            use soma_kernel::theme::ClientTheme;
            use soma_tty::client_tty::tty_output_context::TtyOutputContext;
            use soma_tty::client_tty::tty_output_options::TtyOutputOptions;
            let fixture = PaneFixture::new(1);
            let ui = fixture
                .ui()
                .borrow();
            prepare_sync_rows(ui, fixture.pane());
            let clients = ui.clients();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            ui.mux()
                .with_registry_and_screens(|_, screens| {
                    context.capture_drawing_state(
                        screens
                            .get(fixture.pane())
                            .unwrap()
                            .base(),
                    )
                });
            context
                .flags_mut()
                .insert(DrawingFlags::WINDOW_BIGGER);
            context.set_redraw_route(Some(RedrawRoute::SyncPane));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let effects = clients.with_clients_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                let mut written = 0;
                let mut discarded = 0;
                let colours = [Colour::Default; ThemeColour::COUNT];
                let mut output = TtyOutputContext::new(
                    clients.tty(),
                    b"redraw",
                    ClientFlags::empty(),
                    ClientTheme::THEME_UNKNOWN,
                    &colours,
                    (&mut written, &mut discarded),
                    TtyOutputOptions::resolve(false),
                );
                client
                    .tty_mut()
                    .execute_output(
                        &mut output,
                        TtyOutputCommand::Command(ScreenOutputCommand::AlignmentTest, &context),
                    );
                output.effects()
            });
            assert_eq!(effects.target_redraw, Some((0, 5)), "redraw request count or range changed");
            // When
            send_drawing(ui, client, ScreenOutputCommand::AlignmentTest, &context);
            // Then
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty(),
                "redraw fallback sent bytes"
            );
            use soma_emulator::screen_write::synchronized_output;
            ui.with_pane_writer(fixture.pane(), |writer| {
                synchronized_output::screen_write_stop_sync(writer, fixture.pane());
            });
            let bytes = fixture.tty_bytes(0);
            for row in 0..5 {
                let text = format!("row{row}");
                assert!(
                    bytes
                        .windows(text.len())
                        .any(|bytes| bytes == text.as_bytes()),
                    "redraw fallback lost row {row}: {bytes:?}"
                );
            }
        }

        /// Given a blank full-width line, when drawn, then erase bytes are used and cursor suppression is restored.
        #[test]
        fn blank_line_uses_erase_and_restores_cursor_flag() {
            // Given
            let (fixture, key, _) = fixture();
            let clients = fixture
                .borrow()
                .clients();
            fixture
                .clients()
                .with_tty(key, |tty| {
                    let mut size = tty.size();
                    size.width = 12;
                    tty.set_size(size, tty.cell_pixels());
                });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .borrow()
                    .screen_resources(),
                12,
                1,
                0,
            );
            // When
            clients
                .output()
                .send(
                    key,
                    TtyOutputCommand::DrawLine {
                        screen: &screen,
                        source: Point::default(),
                        count: 12,
                        destination: Point::default(),
                        style: None,
                    },
                );
            // Then
            assert_eq!(bytes(&fixture, key), b"end", "blank line output changed");
            assert!(
                fixture
                    .clients()
                    .with_tty(key, |tty| !tty
                        .flags()
                        .contains(TtyFlags::NO_CURSOR)),
                "drawing leaked cursor suppression"
            );
        }
    }

    fn display_menu(fixture: &PaneFixture) {
        use soma_kernel::border::BoxLines;
        use soma_kernel::geometry::Point;

        use crate::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, install_menu, prepare_window_menu};

        let ui = fixture
            .ui()
            .borrow();
        let client = ui
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        let window = ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client)
                    .and_then(|window| window.key())
            })
            .unwrap();
        let menu = prepare_window_menu(
            ui,
            Menu::new(
                ui.mux()
                    .widths(),
                b"menu",
            ),
            window,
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
        );
        install_menu(ui, window, menu).unwrap();
        layout::layout_tree::layout_invalidate_scene(ui.mux(), window);
    }

    #[test]
    fn visible_ranges_exclude_menu_columns_only_on_covered_rows() {
        let fixture = PaneFixture::new(1);
        let ui = fixture
            .ui()
            .borrow();
        display_menu(&fixture);
        let input = ui.mux();
        let window = input.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let menu_area = ui
            .with_window_ui(window, |ui| ui.menu_area())
            .flatten();

        for row in 0..5 {
            let ranges = window_visible_ranges(Some((input, fixture.pane())), menu_area, 0, row, 20);
            let spans: Vec<_> = ranges
                .iter()
                .map(|range| (range.px, range.nx))
                .collect();
            if (1..3).contains(&row) {
                assert_eq!(spans, [(0, 6), (14, 6)]);
            } else {
                assert_eq!(spans, [(0, 20)]);
            }
        }
    }

    mod screen_writer {
        mod collect_buffer {
            //! Collected commands are pinned through their written terminal bytes and final grid.

            use std::cell;

            use soma_emulator::drawing_context::DrawingContext;
            use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
            use soma_emulator::screen_write::writer_screen::WriterScreen;
            use soma_emulator::writer_dispatch_state::WriterDispatchState;
            use soma_kernel::geometry::Point;
            use soma_kernel::model_key::PaneKey;

            use crate::screen_dispatch;
            use crate::screen_dispatch::tests::TerminalFixture;

            /// Observes reply ordering at the actual flush initializer, forwarding all emission unchanged.
            pub(super) struct ObservedOutput<'a> {
                pub(super) dispatch: screen_dispatch::ScreenDispatch<'a>,
                pub(super) initializations: cell::Cell<usize>,
                pub(super) before_install: &'a dyn Fn(),
            }

            impl ScreenOutput for ObservedOutput<'_> {
                fn install_pane_target(&self, context: &mut DrawingContext, pane: PaneKey) {
                    (self.before_install)();
                    self.initializations
                        .set(
                            self.initializations
                                .get()
                                + 1,
                        );
                    ScreenOutput::install_pane_target(&self.dispatch, context, pane);
                }
                fn pane_needs_sync(&self, pane: PaneKey) -> bool {
                    ScreenOutput::pane_needs_sync(&self.dispatch, pane)
                }
                fn send(
                    &self,
                    state: &mut WriterDispatchState,
                    screen: &mut WriterScreen<'_>,
                    command: ScreenOutputCommand<'_>,
                    context: &mut DrawingContext,
                ) {
                    ScreenOutput::send(&self.dispatch, state, screen, command, context);
                }
                fn redraw_line(
                    &self,
                    state: &mut WriterDispatchState,
                    screen: &mut WriterScreen<'_>,
                    context: &mut DrawingContext,
                    y: u32,
                ) {
                    ScreenOutput::redraw_line(&self.dispatch, state, screen, context, y);
                }
                fn redraw_pane(
                    &self,
                    state: &mut WriterDispatchState,
                    screen: &mut WriterScreen<'_>,
                    context: &mut DrawingContext,
                ) {
                    ScreenOutput::redraw_pane(&self.dispatch, state, screen, context);
                }
                fn dispatch_or_redraw(
                    &self,
                    state: &mut WriterDispatchState,
                    screen: &mut WriterScreen<'_>,
                    context: &mut DrawingContext,
                    command: ScreenOutputCommand<'_>,
                    redraw: Redraw,
                ) {
                    ScreenOutput::dispatch_or_redraw(&self.dispatch, state, screen, context, command, redraw);
                }
                fn redraw(&self, context: &DrawingContext, row: u32, count: u32) {
                    ScreenOutput::redraw(&self.dispatch, context, row, count);
                }
                fn pane_is_obscured(&self, pane: PaneKey) -> bool {
                    ScreenOutput::pane_is_obscured(&self.dispatch, pane)
                }
                fn uncovered_ranges(
                    &self,
                    pane: PaneKey,
                    screen: &mut WriterScreen<'_>,
                    x: i32,
                    y: i32,
                    width: u32,
                ) -> DrawingRanges {
                    ScreenOutput::uncovered_ranges(&self.dispatch, pane, screen, x, y, width)
                }
                fn pane_offset(&self, pane: PaneKey) -> Point<i32> {
                    ScreenOutput::pane_offset(&self.dispatch, pane)
                }
                fn cursor_moved(&self, pane: PaneKey) {
                    ScreenOutput::cursor_moved(&self.dispatch, pane);
                }
                fn send_sync_scroll(
                    &self,
                    state: &mut WriterDispatchState,
                    screen: &mut WriterScreen<'_>,
                    context: &mut DrawingContext,
                    count: u32,
                ) {
                    ScreenOutput::send_sync_scroll(&self.dispatch, state, screen, context, count);
                }
            }

            /// Given collected edits, wraps and scrolls, when dispatched, then the terminal and final grid stay pinned.
            #[test]
            fn collected_bytes_and_grid_keep_order_and_clipping() {
                use std::io::{self, Write};

                use soma_emulator::input::parser::pane::input_parse_buffer;
                use soma_emulator::input_borrow::InputBorrow;
                use soma_emulator::input_effects::InputEffects;
                use soma_emulator::screen_write::screen_writer::ScreenWriter;
                use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};

                use crate::test_fixtures::PaneFixture;

                fn record_cell(out: &mut Vec<u8>, cell: &Cell) -> io::Result<()> {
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

                // The parser owns collection boundaries; SGR selects the same styles as the writer scenario.
                let input = concat!(
                    "hello world\x1b[1;3H\x1b[31mXY\x1b[0m\x1b[1;1Hab",
                    "\x1b[1;10H\x1b[31mZ\x1b[0m\x1b[1;8H\x1b[44m\x1b[K",
                    "\x1b[0m\x1b[1;2H\x1b[1K\x1b[2;7Hwrapping-run\x1b[3;10H",
                    "\x1b[4;1Hline3\x1b[L\x1b[4;5H\x1b[31mmid",
                    "\x1b[0;44m\x1b[2@\x1b[0m\x1b[P\x1b[44m\x1b[2X\x1b[0m\x1b[M",
                    "\x1b[2;5r\x1b[5;1Hone\r\ntwo\r\nthree\r\n",
                    "\x1b[44m\x1b[2S\x1b[0;31mafter\x1b[0;44m\n\x1b[0m\x1b[9Skept",
                    "\x1b[1;6r\x1b[6;4H\x1b[31mtail\x1b[0;44m\x1b[2K\x1b[0m\x1b[3;3Hpending"
                )
                .as_bytes();

                fn fnv1a(bytes: &[u8]) -> u64 {
                    bytes
                        .iter()
                        .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
                            // Wraps like C: FNV-1a multiplies modulo 2^64.
                            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
                        })
                }

                use soma_emulator::pane_screens;
                use soma_kernel::geometry::Size;
                use soma_mux::window::windows::Windows;
                use soma_runtime::runtime_startup;

                use crate::test_fixtures;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let ui = fixture
                    .ui()
                    .borrow();
                let mux = ui.mux();
                let client = ui
                    .clients()
                    .with_clients(|clients| clients.client_keys()[0]);
                let window = mux.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    pane.window_key()
                        .unwrap()
                });
                Windows::new(mux).commit_size(
                    window,
                    Size {
                        width: 12,
                        height: 6,
                    },
                    None,
                    None,
                );
                fixture
                    .ui()
                    .resize_pane(
                        fixture.pane(),
                        Size {
                            width: 12,
                            height: 6,
                        },
                    );
                mux.with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .id();
                    mux.screens()
                        .remove_flags(fixture.pane(), pane_screens::ScreenFlags::REDRAW);
                });
                let mut term = test_fixtures::empty_term(
                    ui.clients()
                        .tty(),
                    b"test",
                );
                for capability in [
                    b"cup=C%i%p1%d;%p2%d;".as_slice(),
                    b"sgr0=Z",
                    b"setaf=F%p1%d;",
                    b"setab=B%p1%d;",
                    b"colors=8",
                    b"bce=1",
                    b"el=E",
                    b"el1=L",
                    b"ech=X%p1%d;",
                    b"ich=I%p1%d;",
                    b"dch=D%p1%d;",
                    b"il=A%p1%d;",
                    b"il1=A",
                    b"dl=Q%p1%d;",
                    b"dl1=Q",
                    b"csr=R%p1%d;%p2%d;",
                    b"indn=N%p1%d;",
                    b"ri=U",
                    b"clear=K",
                ] {
                    term.apply(capability, false);
                }
                term.apply_overrides(
                    ui.clients()
                        .tty()
                        .tparm_variables(),
                    &[b"am".to_vec()],
                );
                ui.clients()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client.mark_utf8();
                        let tty = client.tty_mut();
                        tty.install_term(term);
                        tty.set_size(
                            Size {
                                width: 12,
                                height: 6,
                            },
                            Size::default(),
                        );
                    });
                // When
                // Direct wide-cell output precedes the parser's deferred row batch, as in the original oracle.
                ui.with_pane_writer(fixture.pane(), |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, fixture.pane());
                    writer.cursor_move(Some(6), Some(2), false);
                    writer.nputs(-1, &GRID_DEFAULT_CELL, |out| out.bytes("世a".as_bytes()));
                    writer.cursor_move(Some(0), Some(0), false);
                    writer.finish();
                });
                ui.with_pane_writer(fixture.pane(), |borrow| {
                    let facts = borrow
                        .pane()
                        .unwrap();
                    let emulator = fixture
                        .ui()
                        .emulator();
                    let input_borrow =
                        InputBorrow::paneless(ui.emulator(), borrow, emulator.process(), emulator.buffers());
                    input_parse_buffer(
                        input_borrow,
                        fixture.pane(),
                        facts.id,
                        input,
                        facts,
                        &mut InputEffects::new(),
                    );
                });

                // Then
                let output = fixture
                    .ui()
                    .clients()
                    .bytes(client);
                let mut grid = Vec::new();
                mux.screens()
                    .with_pane(fixture.pane(), |screens| {
                        let screen = screens.base();
                        let cursor = screen.cursor();
                        let (upper, lower) = screen.scroll_region();
                        writeln!(grid, "cursor {},{} region {}-{}", cursor.x, cursor.y, upper, lower).unwrap();
                        for y in 0..6 {
                            for x in 0..12 {
                                let cell = screen
                                    .grid()
                                    .view_cell(x, y);
                                record_cell(&mut grid, &cell).unwrap();
                                grid.push(b' ');
                            }
                            grid.push(b'\n');
                        }
                    })
                    .unwrap();
                assert_eq!(
                    output,
                    b"C3;7;Z\xe4\xb8\x96aC1;2;LC1;3;F1;XYZo wB4;EC2;7;Zwrapping-run\r\nline3R0;5;C4;6;A1;C4;5;F1;midZB4;I2;ZD1;B4;X2;ZQ1;C1;1;R1;4;C1;1;N3;B4;N3;ZN4;\r\nE\r\nE\r\nEC5;5;LC5;6;keptEC3;3;pendingB4;C6;1;E",
                    "collected output order or clipping changed",
                );
                assert_eq!(fnv1a(&grid), 14_634_537_783_506_196_108, "grid: {}", String::from_utf8_lossy(&grid));
            }

            /// Given collected text around a query, when parsed, then the reply precedes all TTY commands.
            #[test]
            fn reply_precedes_collected_output() {
                use std::cell;
                use std::future::poll_fn;
                use std::io::Read;
                use std::os::unix::net;
                use std::sync::Arc;
                use std::time::Duration;

                use soma_emulator::input::parser::pane::input_parse_buffer;
                use soma_emulator::input_borrow::InputBorrow;
                use soma_emulator::input_effects::InputEffects;
                use soma_emulator::writer_borrow::WriterBorrow;
                use soma_runtime::io_resources::io_resources::IoResources;
                use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
                use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
                use soma_runtime::runtime_startup;
                use tokio::time;

                use crate::test_fixtures;
                use crate::test_fixtures::PaneFixture;

                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let ui = fixture
                    .ui()
                    .borrow();
                let (stream, mut peer) = net::UnixStream::pair().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut resources = IoResources::default();
                // The endpoint and this test share the readiness queue while writes are drained.
                let ready = Arc::new(EndpointReadyQueue::default());
                let mut endpoint = NativeEndpoint::create(stream.into(), true, true);
                endpoint.open(&mut resources, &ready);
                ui.mux()
                    .with_pane_process_mut(fixture.pane(), |record| {
                        record
                            .io_mut()
                            .install_endpoint(endpoint)
                    })
                    .unwrap();
                let client = ui
                    .clients()
                    .with_clients(|clients| clients.client_keys()[0]);
                ui.clients()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        let tty = client.tty_mut();
                        let mut term = test_fixtures::empty_term(
                            ui.clients()
                                .tty(),
                            b"test",
                        );
                        term.apply(b"cup=C%i%p1%d;%p2%d;", false);
                        term.apply(b"sgr0=Z", false);
                        tty.install_term(term);
                    });
                // When
                let first_flush = cell::Cell::new(true);
                let on_flush = || {
                    if first_flush.replace(false) {
                        assert!(
                            fixture
                                .ui()
                                .clients()
                                .bytes(client)
                                .is_empty(),
                            "text escaped before the observed flush"
                        );
                    }
                    ui.mux()
                        .with_pane_process(fixture.pane(), |record| {
                            assert_eq!(
                                record
                                    .io()
                                    .endpoint()
                                    .unwrap()
                                    .pending_write_bytes(),
                                6,
                                "the reply must be queued before terminal output"
                            );
                        })
                        .unwrap();
                };
                let output = ObservedOutput {
                    dispatch: screen_dispatch::ScreenDispatch::new(ui),
                    initializations: cell::Cell::new(0),
                    before_install: &on_flush,
                };
                ui.with_pane_writer(fixture.pane(), |borrow| {
                    let facts = borrow
                        .pane()
                        .unwrap();
                    let writer = WriterBorrow::new(
                        borrow.screens(),
                        borrow.emulator(),
                        borrow.deadlines(),
                        &output,
                        borrow.history(),
                        Some(facts),
                    );
                    let emulator = fixture
                        .ui()
                        .emulator();
                    let input =
                        InputBorrow::paneless(ui.emulator(), writer, emulator.process(), emulator.buffers());
                    input_parse_buffer(
                        input,
                        fixture.pane(),
                        facts.id,
                        b"A\x1b[6nB",
                        facts,
                        &mut InputEffects::new(),
                    );
                });
                assert!(
                    output
                        .initializations
                        .get()
                        > 0,
                    "initialization boundary was not exercised"
                );
                // Then
                let output = fixture
                    .ui()
                    .clients()
                    .bytes(client);
                assert_eq!(output, b"C1;1;ZAB", "collected bytes changed");
                let mut endpoint = ui
                    .mux()
                    .with_pane_process_mut(fixture.pane(), |record| {
                        record
                            .io_mut()
                            .take_endpoint()
                            .unwrap()
                    })
                    .unwrap();
                runtime.block_on(async {
                    time::timeout(Duration::from_secs(1), async {
                        while endpoint.pending_write_bytes() != 0 {
                            poll_fn(|context| ready.poll_ready(context)).await;
                            while ready
                                .pop()
                                .is_some()
                            {
                                endpoint.service();
                            }
                        }
                    })
                    .await
                    .unwrap();
                });
                let mut reply = [0; 6];
                peer.read_exact(&mut reply)
                    .unwrap();
                assert_eq!(&reply, b"\x1b[1;2R", "reply bytes changed");
                NativeEndpoint::begin_close_set(&mut resources, &mut [&mut endpoint]).unwrap();
            }
        }

        mod screen_access {
            use soma_emulator::screen_write::screen_writer::ScreenWriter;
            use soma_kernel::cell::GRID_DEFAULT_CELL;

            use crate::test_fixtures::PaneFixture;

            /// Given a moved pane screen, when changed through the writer, then finish restores those changes.
            #[test]
            fn moved_screen_changes_return_to_the_pane() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let ui = fixture
                    .ui()
                    .borrow();
                ui.with_pane_writer(fixture.pane(), |borrow| {
                    let mut writer = ScreenWriter::start_moved(borrow, fixture.pane());

                    // When
                    writer
                        .screen_mut()
                        .set_cursor_x(2);
                    writer.put_char(&GRID_DEFAULT_CELL, b'M');
                    assert_eq!(
                        writer
                            .screen()
                            .cursor_x(),
                        3,
                        "moved writer did not use the changed cursor"
                    );
                    writer.finish();
                });

                // Then
                ui.mux()
                    .with_registry_and_screens(|_, screens| {
                        let pane = screens
                            .get(fixture.pane())
                            .unwrap();
                        let screen = pane.base();
                        assert_eq!(screen.cursor_x(), 3, "restored screen lost the cursor change");
                        let cell = screen
                            .grid()
                            .view_cell(2, 0);
                        assert_eq!(
                            cell.character
                                .as_bytes(),
                            b"M",
                            "pane lost the write"
                        );
                    });
            }
        }

        mod pane_boundaries {
            use std::cell;

            use soma_emulator::input::parser::pane::input_parse_buffer;
            use soma_emulator::input_borrow::InputBorrow;
            use soma_emulator::input_effects::InputEffects;
            use soma_emulator::writer_borrow::WriterBorrow;

            use super::collect_buffer::ObservedOutput;
            use crate::screen_dispatch::ScreenDispatch;
            use crate::test_fixtures::PaneFixture;

            /// A redraw raised during writing must suppress that batch's later collected output.
            #[test]
            fn redraw_is_visible_before_the_same_writer_finishes() {
                use soma_runtime::runtime_startup;
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let ui = fixture
                    .ui()
                    .borrow();
                let mux = ui.mux();
                let key = fixture.pane();
                let on_flush = || {
                    assert!(
                        !mux.screens()
                            .drawing_suppressed(key)
                    );
                    mux.screens()
                        .mark_redraw(key);
                    assert!(
                        mux.screens()
                            .drawing_suppressed(key)
                    );
                    assert!(
                        mux.screens()
                            .pane_redraw_pending(key)
                    );
                };
                let output = ObservedOutput {
                    dispatch: ScreenDispatch::new(ui),
                    initializations: cell::Cell::new(0),
                    before_install: &on_flush,
                };
                ui.with_pane_writer(key, |borrow| {
                    let facts = borrow
                        .pane()
                        .unwrap();
                    let writer = WriterBorrow::new(
                        borrow.screens(),
                        borrow.emulator(),
                        borrow.deadlines(),
                        &output,
                        borrow.history(),
                        Some(facts),
                    );
                    let emulator = fixture
                        .ui()
                        .emulator();
                    let input =
                        InputBorrow::paneless(ui.emulator(), writer, emulator.process(), emulator.buffers());
                    input_parse_buffer(input, key, facts.id, b"A", facts, &mut InputEffects::new());
                });
                assert!(
                    fixture
                        .tty_bytes(0)
                        .is_empty()
                );
                mux.screens()
                    .with_pane(key, |screens| {
                        assert_eq!(
                            screens
                                .base()
                                .grid()
                                .view_cell(0, 0)
                                .character
                                .as_bytes(),
                            b"A"
                        );
                    })
                    .unwrap();
            }
        }
    }

    mod prepared_tty_dispatch {
        use std::ptr;

        use soma_config::options::option_def::OptionDef;
        use soma_emulator::screen::screen::Screen;
        use soma_kernel::model_key::SessionKey;

        use super::*;

        /// Readiness precedes selection, and Stop prevents selecting the next client.
        #[test]
        fn callback_outcomes_control_dispatch_without_reordering_clients() {
            use soma_config::options;
            let outcomes: [(&str, [&[u8]; 2]); 4] = [
                ("stop", [b"", b""]),
                ("skip", [b"", b"selected"]),
                ("send", [b"selected", b"selected"]),
                ("unready", [b"", b"selected"]),
            ];
            for (outcome, expected) in outcomes {
                let fixture = PaneFixture::new(2);
                let ui = fixture
                    .ui()
                    .borrow();
                let mux = ui.mux();
                let client_input = ui.clients();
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
                    let other = fixture
                        .ui()
                        .create_session(soma_mux::session::sessions::SessionInit {
                            prefix: None,
                            name: Some(b"other"),
                            cwd: None,
                            environment: Box::default(),
                            options: Box::new(options::option_store::OptionStore::new(Some(
                                options::schema::OptionScope::SESSION,
                            ))),
                            termios: None,
                        });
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
                let output = ScreenDispatch::new(ui);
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

        fn ready_client(fixture: &UiFixture, session: SessionKey, name: &[u8]) -> ClientKey {
            let key = fixture.client_with(name, ClientFlags::TERMINAL, Some(session));
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .install_term(empty_term(
                            fixture
                                .borrow()
                                .clients()
                                .tty(),
                            b"snapshot",
                        ));
                });
            key
        }

        #[test]
        fn each_send_snapshots_accept_order_and_rechecks_retained_storage() {
            use soma_client::client_view::ClientView;
            let fixture = PaneFixture::new(1);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let client_input = ui.clients();
            let first = client_input.with_clients(|clients| clients.active_client_keys()[0]);
            let session = client_input.with_clients(|clients| {
                let client = clients
                    .client(first)
                    .unwrap();
                client
                    .session_key()
                    .unwrap()
            });
            let retained = ready_client(fixture.ui(), session, b"retained");
            let removed = ready_client(fixture.ui(), session, b"removed");
            let mut context = DrawingContext::default();
            context.set_client_route(Some(ClientRoute::PaneClients));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let mut added = None;
            let mut removed_owner = None;
            let mut selected = Vec::new();
            let output = ScreenDispatch::new(ui);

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
                    added = Some(ready_client(fixture.ui(), session, b"added"));
                    client_input.with_clients_mut(|clients| {
                        assert!(clients.detach_client(retained));
                        assert!(clients.detach_client(removed));
                    });
                    ClientView::new(client_input, removed).release();
                    removed_owner = client_input.with_clients_mut(|clients| {
                        assert_eq!(clients.client_pins(removed), Some(0));
                        clients.remove_client(removed)
                    });
                }
                output.select_client(context, client)
            });
            let added = added.unwrap();
            // Readiness deliberately resolves client(), not active_client(): retained storage still receives output.
            assert_eq!(selected, [first, retained]);
            assert_eq!(fixture.tty_bytes(0), b"first");
            assert_eq!(
                fixture
                    .ui()
                    .clients()
                    .bytes(retained),
                b"first"
            );
            assert_eq!(
                fixture
                    .ui()
                    .clients()
                    .bytes(added),
                b""
            );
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
            assert_eq!(
                fixture
                    .ui()
                    .clients()
                    .bytes(added),
                b"second"
            );
            assert_eq!(
                fixture
                    .ui()
                    .clients()
                    .bytes(retained),
                b""
            );
        }

        #[test]
        fn prepared_dispatch_borrows_payloads_but_not_the_screen() {
            let fixture = UiFixture::new();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").expect("extended-keys is a known option"), None);
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .borrow()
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
            let output = ScreenDispatch::new(fixture.borrow());
            output.send_prepared(prepared, |context, client| output.select_client(context, client));
            assert_eq!(screen.cursor_x(), 7);
        }
    }

    #[test]
    fn range_projection_preserves_inline_spans_and_reuses_spilled_storage() {
        use std::slice;

        use soma_emulator::screen_output::position_is_visible;

        fn visible_width(ranges: &[Range<u32>]) -> u32 {
            let end = ranges
                .iter()
                .map(|range| range.end)
                .max()
                .unwrap_or(0);
            (0..end)
                .filter(|&x| position_is_visible(ranges, x))
                .count() as u32
        }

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
        assert_eq!(projected.as_slice(), slice::from_ref(&(7..7)));
    }

    /// Gives each row a distinct terminal-visible value before synchronized redraw is requested.
    fn prepare_sync_rows(ui: UiBorrow<'_>, pane: PaneKey) {
        use soma_emulator::screen::screen::{Screen, ScreenMode};
        use soma_emulator::screen_write::screen_writer::ScreenWriter;
        use soma_kernel::cell::GRID_DEFAULT_CELL;

        let mut screen = Screen::default();
        screen.init(ui.screen_resources(), 20, 5, 0);
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            for row in 0..5 {
                writer.cursor_move(Some(0), Some(row), false);
                writer.puts(&GRID_DEFAULT_CELL, |out| write!(out, "row{row}"));
            }
            writer.finish();
        });
        screen.insert_mode(ScreenMode::SYNC);
        ui.mux()
            .screens()
            .with_pane_mut(pane, |screens| *screens.base_mut() = screen)
            .unwrap();
    }

    #[test]
    fn sync_redraw_callback_marks_only_the_given_rows() {
        use soma_emulator::screen_write::synchronized_output;

        let fixture = PaneFixture::new(1);
        let ui = fixture
            .ui()
            .borrow();
        let mux = ui.mux();
        prepare_sync_rows(ui, fixture.pane());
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
        ScreenDispatch::new(ui).redraw(&context, 2, 1);
        assert!(
            fixture
                .tty_bytes(0)
                .is_empty()
        );
        ui.with_pane_writer(fixture.pane(), |writer| {
            synchronized_output::screen_write_stop_sync(writer, fixture.pane());
        });
        let bytes = fixture.tty_bytes(0);
        for row in 0..5 {
            let text = format!("row{row}");
            assert_eq!(
                bytes
                    .windows(text.len())
                    .any(|bytes| bytes == text.as_bytes()),
                row == 2,
                "synchronized redraw selected the wrong rows: {bytes:?}"
            );
        }
    }

    #[test]
    fn redraw_callback_damages_only_requested_rows_without_pane_redraw() {
        let fixture = PaneFixture::new(0);
        let ui = fixture
            .ui()
            .borrow();
        let mut context = DrawingContext::default();
        context.set_target(DrawingTarget::Pane {
            pane: fixture.pane(),
        });
        context.set_redraw_route(Some(RedrawRoute::Pane));
        ScreenDispatch::new(ui).redraw(&context, 2, 1);
        ui.mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert!(
                    !ui.mux()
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
        use soma_kernel::geometry::Size;
        use soma_mux::layout::layout_tree;
        use soma_mux::spawn::flags::SpawnFlags;
        use soma_mux::window::layout_types::LayoutGeometry;
        use soma_runtime::runtime_startup;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let ui = fixture
            .ui()
            .borrow();
        let window = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(fixture.pane())
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
        let floating = fixture
            .ui()
            .add_pane(window, None, SpawnFlags::FLOATING);
        ui.mux()
            .with_registry_mut(|registry| {
                let cell = layout_tree::layout_floating_pane(
                    registry
                        .window_mut(window)
                        .unwrap(),
                    None,
                    LayoutGeometry {
                        xoff: 1,
                        yoff: 0,
                        sx: 18,
                        sy: 5,
                    },
                );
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
        fixture
            .ui()
            .resize_pane(
                floating,
                Size {
                    width: 18,
                    height: 5,
                },
            );
        fixture
            .ui()
            .resize_pane(
                fixture.pane(),
                Size {
                    width: 8,
                    height: 3,
                },
            );

        let output = ScreenDispatch::new(ui);
        assert!(output.pane_is_obscured(fixture.pane()));
        assert!(!output.pane_is_obscured(floating));
    }

    #[test]
    fn sync_scroll_restores_each_previous_redraw_route_after_fanout() {
        use soma_emulator::screen::screen::Screen;

        let fixture = PaneFixture::new(1);
        let ui = fixture
            .ui()
            .borrow();
        let mut screen = Screen::default();
        screen.init(ui.screen_resources(), 20, 5, 0);
        let mut screen = WriterScreen::from(&mut screen);
        let mut state = WriterDispatchState::default();
        let mut context = DrawingContext::default();
        let output = ScreenDispatch::new(ui);
        context.capture_drawing_state(&screen);
        output.install_pane_target(&mut context, fixture.pane());
        for previous in [None, Some(RedrawRoute::Pane), Some(RedrawRoute::SyncPane)] {
            context.set_redraw_route(previous);
            output.send_sync_scroll(&mut state, &mut screen, &mut context, 1);
            assert_eq!(context.redraw_route(), previous);
        }
    }

    mod client_selection {
        use super::*;

        /// C screen-write.c:159–175: Skip/Stop leave placement untouched; client redraw also defers pane redraw.
        #[test]
        fn rejected_clients_do_not_publish_viewport_or_status_placement() {
            for reason in ["other-window", "no-layout", "pane-redraw", "pane-drop", "client-redraw"] {
                let fixture = PaneFixture::new(1);
                let ui = fixture
                    .ui()
                    .borrow();
                let mux = ui.mux();
                let client = ui
                    .clients()
                    .with_clients(|clients| clients.client_keys()[0]);
                ui.clients()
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
                                .insert_flags(fixture.pane(), ScreenFlags::DROP),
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

                let selected = ScreenDispatch::new(ui).set_client(&mut context, client);

                let expected = if matches!(reason, "other-window" | "no-layout") {
                    ClientSelection::Skip
                } else {
                    ClientSelection::Stop
                };
                assert_eq!(selected, expected, "{reason}");
                assert_eq!(context.visible_rect(), visible, "{reason}");
                assert_eq!(
                    *context.window_offset_mut(),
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
            use soma_tty::client_tty::tty;
            let fixture = PaneFixture::new(2);
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let client_input = ui.clients();
            let clients = client_input.with_clients(|clients| clients.client_keys());
            let linked_session = client_input.with_clients(|registry| {
                registry
                    .client(clients[0])
                    .unwrap()
                    .session_key()
                    .unwrap()
            });
            let other_session = fixture
                .ui()
                .session(b"unlinked");
            let other_window = fixture
                .ui()
                .window(Size {
                    width: 20,
                    height: 5,
                });
            let other_link = soma_mux::session::sessions::Sessions::new(mux)
                .link_window(linked_session, other_window, 1)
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
                    .insert_flags(pane.model_key(), ScreenFlags::REDRAW | ScreenFlags::DROP);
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
                        .insert_flags(tty::TtyFlags::FREEZE);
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
            let output = ScreenDispatch::new(ui);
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
            let ui = fixture
                .ui()
                .borrow();
            let mux = ui.mux();
            let clients = ui
                .clients()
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
            let output = ScreenDispatch::new(ui);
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
            let ui = fixture
                .ui()
                .borrow();
            let client = ui
                .clients()
                .with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            // When / Then
            let output = ScreenDispatch::new(ui);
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
            ui.mux()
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
