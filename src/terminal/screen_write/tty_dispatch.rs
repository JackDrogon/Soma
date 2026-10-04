use super::*;
use crate::terminal::tty::TtyClientSelection;

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct WriterFlags: u8 {
        const SYNC = 0x1;
        const OBSCURED = 0x2;
        const CHECKED_IF_OBSCURED = 0x4;
    }
}

/// Target identity, obscuration cache and synchronization state for writer output.
#[derive(Debug, Default)]
pub(super) struct TtyDispatch {
    pane: Option<PaneKey>,
    target: WriterTarget,
    flags: WriterFlags,
    initialize: Option<InitTtyContext>,
}

impl TtyDispatch {
    pub(super) fn set_cursor(
        &self,
        core: &CoreState,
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
        screen.released(|| {
            let (key, order) = core.with_registry(|registry| {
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
            if !core.is_armed(owner, DeadlineKind::WindowOffset) {
                let order = order.expect("registered window has no offset deadline order");
                core.arm(owner, DeadlineKind::WindowOffset, order, Instant::now() + Duration::from_millis(10));
            }
        });
    }
    pub(super) fn for_pane(pane: PaneKey) -> Self {
        Self {
            pane: Some(pane),
            target: WriterTarget::PaneBase,
            ..Self::default()
        }
    }

    pub(super) fn for_callback(initialize: Option<InitTtyContext>, target: WriterTarget) -> Self {
        Self {
            initialize,
            target,
            ..Self::default()
        }
    }

    pub(super) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    pub(super) fn pane_offset(&self, core: &CoreState) -> Point<i32> {
        let Some(key) = self.pane else { return Point::default() };
        core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is not registered");
            pane.position()
        })
    }

    pub(super) fn uncovered_ranges(
        &self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> Vec<VisibleRange> {
        let target = self
            .pane
            .map(|key| (core, key));
        screen.released(|| window_visible_ranges(target, x, y, width))
    }

    fn pane_is_obscured(&mut self, core: &CoreState) -> bool {
        let Some(key) = self.pane else { return false };
        if self
            .flags
            .contains(WriterFlags::CHECKED_IF_OBSCURED)
        {
            return self
                .flags
                .contains(WriterFlags::OBSCURED);
        }
        self.flags
            .insert(WriterFlags::CHECKED_IF_OBSCURED);
        let obscured = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is not registered");
            let window = registry
                .window_storage(
                    pane.window_key()
                        .expect("pane has no window key"),
                )
                .expect("writer window is not registered");
            let size = window.size();
            let position = pane.position();
            let pane_size = pane.size();
            // Signed edges preserve the obscuration of negative floating-pane origins.
            if position.x < 0
                || position.y < 0
                || position.x + pane_size.width as i32 > size.width as i32
                || position.y + pane_size.height as i32 > size.height as i32
            {
                return true;
            }
            let z_order = window.z_order();
            let index = z_order
                .iter()
                .position(|&candidate| candidate == key)
                .expect("writer pane is not in z order");
            for &above in z_order[..index]
                .iter()
                .rev()
            {
                let above = registry
                    .pane(above)
                    .expect("z-order pane is not registered");
                let above_position = above.position();
                let above_size = above.size();
                let pane_bottom = position.y + pane_size.height as i32;
                let above_bottom = above_position.y + above_size.height as i32;
                let rows_overlap = (above_position.y >= position.y && above_position.y <= pane_bottom)
                    || (above_bottom >= position.y && above_bottom <= pane_bottom);
                let pane_right = position.x + pane_size.width as i32;
                let above_right = above_position.x + above_size.width as i32;
                let columns_overlap = (above_position.x >= position.x && above_position.x <= pane_right)
                    || (above_right >= position.x && above_right <= pane_right);
                let floating = above
                    .layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout()
                            .is_floating(cell)
                    });
                if floating && rows_overlap && columns_overlap {
                    return true;
                }
            }
            false
        });
        self.flags
            .set(WriterFlags::OBSCURED, obscured);
        obscured
    }

    pub(super) fn should_draw_lines(
        &self,
        core: &CoreState,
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
                let redrawn = core.with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_some_and(|pane| {
                            pane.flags()
                                .intersects(PaneFlags::REDRAW | PaneFlags::DROP)
                        })
                });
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
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("writer pane is not registered");
                DirtyRows::new(pane.sync_dirty_rows_mut()).mark(rows, y, count.min(rows - y));
            });
            false
        })
    }

    pub(super) fn initialize(
        &mut self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        context: &mut TtyCommandContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        *context = empty_tty_context();
        context.capture_drawing_state(screen);
        let start_sync = screen.released(|| self.initialize_target(core, context, is_sync, check_obscured));
        if !start_sync {
            return;
        }
        Self::send(core, screen, TtyCommand::SyncStart, context);
        self.flags
            .insert(WriterFlags::SYNC);
    }

    // Target initialization may expand styles or call back into the pane; it never borrows the writer screen.
    fn initialize_target(
        &mut self,
        core: &CoreState,
        context: &mut TtyCommandContext,
        is_sync: bool,
        check_obscured: bool,
    ) -> bool {
        let pane = self.pane;
        if check_obscured && self.pane_is_obscured(core) {
            context
                .flags
                .insert(TtyContextFlags::PANE_OBSCURED);
        }
        context.defaults = GRID_DEFAULT_CELL;
        if let Some(initialize) = self.initialize {
            initialize(
                core,
                self.target
                    .clone(),
                context,
            );
            if let Some(palette) = context
                .style
                .palette()
            {
                if context
                    .defaults
                    .foreground
                    == Colour::Default
                {
                    context
                        .defaults
                        .foreground = palette.foreground();
                }
                if context
                    .defaults
                    .background
                    == Colour::Default
                {
                    context
                        .defaults
                        .background = palette.background();
                }
            }
        } else {
            context.redraw = Some(Self::redraw_callback);
            if let Some(key) = pane {
                let (defaults, dim) = TtyPaneStyle::new(core, key).colours();
                context.defaults = defaults;
                *context
                    .style
                    .dim_mut() = dim;
                // Style formats may re-enter the pane; read its palette only after expansion has ended.
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("writer pane is not registered");
                    context
                        .style
                        .set_palette(pane.colour_palette());
                });
                context.set_client = Some(Self::set_client);
                context.target = TtyCommandTarget::Pane {
                    pane: key,
                };
            }
        }
        if self
            .flags
            .contains(WriterFlags::SYNC)
        {
            return false;
        }
        if let Some(key) = pane {
            let needs_sync = core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is not registered");
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .expect("pane has no window key"),
                    )
                    .expect("writer window is not registered");
                window.active_key() != Some(key) || pane.has_mode_screen() || is_sync
            });
            if needs_sync {
                context
                    .flags
                    .insert(TtyContextFlags::SYNC);
            }
        } else {
            context
                .flags
                .insert(TtyContextFlags::OVERLAY_SYNC);
            if is_sync {
                context
                    .flags
                    .insert(TtyContextFlags::SYNC);
            }
        }
        true
    }

    pub(super) fn send(
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        command: TtyCommand<'_>,
        context: &mut TtyCommandContext,
    ) {
        if context
            .set_client
            .is_none()
        {
            return;
        }
        let prepared = context.prepare_dispatch(command, screen);
        screen.released(|| prepared.send(core));
    }

    pub(super) fn redraw_line(
        &self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        context: &mut TtyCommandContext,
        y: u32,
    ) {
        let columns = screen
            .grid()
            .width();
        let key = self
            .pane
            .expect("redraw has no pane key");
        let (pane_x, pane_y) = screen.released(|| {
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("writer pane is not registered");
                let position = pane.position();
                (position.x, position.y)
            })
        });
        let ranges = self.uncovered_ranges(core, screen, pane_x, pane_y + y as i32, columns);
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            let relative_x = range.px as i32 - pane_x;
            if !(0..columns as i32).contains(&relative_x) {
                continue;
            }
            let x = relative_x as u32;
            let count = range
                .nx
                .min(columns - x);
            if count == 0 {
                continue;
            }
            context.move_cursor(Point {
                x,
                y,
            });
            if count != 1 {
                Self::send(core, screen, TtyCommand::RedrawLine(count), context);
                continue;
            }
            let cell = screen
                .grid()
                .view_cell(x, y);
            if !cell.is_single_width_printable() {
                Self::send(core, screen, TtyCommand::RedrawLine(count), context);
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
            Self::send(core, screen, TtyCommand::Cell(&drawn), context);
        }
    }

    pub(super) fn redraw_pane(
        &self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        context: &mut TtyCommandContext,
    ) {
        for y in 0..screen
            .grid()
            .height()
        {
            self.redraw_line(core, screen, context, y);
        }
    }

    pub(super) fn dispatch_or_redraw(
        &self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        context: &mut TtyCommandContext,
        command: TtyCommand<'_>,
        redraw: Redraw,
    ) {
        if !context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
            || !self
                .pane
                .is_some_and(|key| {
                    screen.released(|| {
                        core.with_registry(|registry| {
                            registry
                                .pane(key)
                                .is_some()
                        })
                    })
                })
        {
            Self::send(core, screen, command, context);
            return;
        }
        match redraw {
            Redraw::Line(y) => self.redraw_line(core, screen, context, y),
            Redraw::Pane => self.redraw_pane(core, screen, context),
        }
    }

    fn redraw_callback(core: &CoreState, context: &TtyCommandContext) {
        let TtyCommandTarget::Pane {
            pane,
        } = context.target
        else {
            return;
        };
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(pane) {
                pane.insert_flags(PaneFlags::REDRAW);
            }
        });
    }

    fn set_client(
        core: &CoreState,
        context: &mut TtyCommandContext,
        client_key: ClientKey,
    ) -> TtyClientSelection {
        let TtyCommandTarget::Pane {
            pane: pane_key,
            ..
        } = context.target
        else {
            return TtyClientSelection::Skip;
        };
        let pane = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let pane = registry.pane(pane_key)?;
            let window = pane.window_key()?;
            registry.window_storage(window)?;
            Some((
                window,
                pane.layout_cell()
                    .is_some(),
                pane.flags(),
                pane.id(),
                pane.position(),
                client.flags(),
                client
                    .tty()
                    .window_view(),
                registry
                    .client_current_window(client_key)
                    .and_then(|window| window.key()),
            ))
        });
        let Some((
            pane_window,
            has_layout,
            pane_flags,
            pane_id,
            Point {
                x: pane_x,
                y: pane_y,
            },
            client_flags,
            (bigger, visible),
            current_window,
        )) = pane
        else {
            return TtyClientSelection::Skip;
        };
        if context
            .flags
            .contains(TtyContextFlags::INVISIBLE_PANES)
        {
            let linked = core.with_registry(|registry| {
                let session = registry
                    .client_session(client_key)
                    .expect("attached client session is not registered");
                session
                    .windows()
                    .values()
                    .any(|&key| {
                        registry
                            .winlink(key)
                            .is_some_and(|link| link.window_key() == Some(pane_window))
                    })
            });
            return if linked {
                TtyClientSelection::Send
            } else {
                TtyClientSelection::Skip
            };
        }
        if current_window != Some(pane_window) || !has_layout {
            return TtyClientSelection::Skip;
        }
        if pane_flags.intersects(PaneFlags::REDRAW | PaneFlags::DROP) {
            return TtyClientSelection::Stop;
        }
        if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW) {
            crate::log_debug!("screen_write_set_client_cb: adding %{} to deferred redraw", pane_id.get());
            core.with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(pane_key) {
                    pane.insert_flags(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR);
                }
            });
            return TtyClientSelection::Stop;
        }
        context.visible_x = visible
            .origin
            .x;
        context.visible_y = visible
            .origin
            .y;
        context.visible_width = visible
            .size
            .width;
        context.visible_height = visible
            .size
            .height;
        context
            .flags
            .set(TtyContextFlags::WINDOW_BIGGER, bigger);
        context.window_offset_x = pane_x;
        context.offset_x = pane_x;
        context.window_offset_y = pane_y;
        context.offset_y = pane_y;
        if core
            .status_line()
            .at_line(client_key)
            == Some(0)
        {
            context.offset_y += core
                .status_line()
                .line_size(client_key) as i32;
        }
        TtyClientSelection::Send
    }
}

pub(super) enum Redraw {
    Line(u32),
    Pane,
}

pub(super) fn visible_width(ranges: &[VisibleRange]) -> u32 {
    ranges
        .iter()
        .map(|range| range.nx)
        .sum()
}

pub(crate) fn screen_write_handle_offset_due(
    core: &crate::app::core::CoreState,
    key: crate::mux::model::WindowKey,
    due: DueDeadline,
) {
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowOffset {
        return;
    }
    TtyViewport::update_window(core, key);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod client_selection {
        use super::*;

        /// Given a visible pane, when it is deferred for redraw, then dispatch stops except for invisible-pane output.
        #[test]
        fn redraw_stops_pane_output_but_invisible_output_still_selects_linked_clients() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(1);
            let core = fixture.core();
            let client = core.with_registry(|registry| registry.client_keys()[0]);
            let mut context = TtyCommandContext::default();
            // When / Then
            assert_eq!(TtyDispatch::set_client(core, &mut context, client), TtyClientSelection::Skip);
            context.target = TtyCommandTarget::Pane {
                pane: fixture.pane(),
            };
            assert_eq!(TtyDispatch::set_client(core, &mut context, client), TtyClientSelection::Send);
            assert_eq!((context.visible_width, context.visible_height), (20, 5));
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(fixture.pane())
                    .unwrap()
                    .insert_flags(PaneFlags::REDRAW);
            });
            assert_eq!(TtyDispatch::set_client(core, &mut context, client), TtyClientSelection::Stop);
            context
                .flags
                .insert(TtyContextFlags::INVISIBLE_PANES);
            assert_eq!(TtyDispatch::set_client(core, &mut context, client), TtyClientSelection::Send);
        }
    }
}
