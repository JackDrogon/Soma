use super::*;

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
    pub(super) fn set_cursor(&self, core: &CoreState, screen: &mut Screen, x: Option<u32>, y: Option<u32>) {
        if x == Some(screen.cursor_x) && y == Some(screen.cursor_y) {
            return;
        }
        if let Some(x) = x {
            let width = screen
                .grid()
                .width;
            screen.cursor_x = if x > width {
                width
                    .checked_sub(1)
                    .unwrap_or(u32::MAX)
            } else {
                x
            };
        }
        if let Some(y) = y {
            let height = screen
                .grid()
                .height;
            screen.cursor_y = if height != 0 && y >= height { height - 1 } else { y };
        }
        let Some(pane) = self.pane else { return };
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
            (key, window.offset_deadline_order)
        });
        let owner = DeadlineOwner::Window(key);
        if !core.is_armed(owner, DeadlineKind::WindowOffset) {
            let order = order.expect("registered window has no offset deadline order");
            core.try_arm(owner, DeadlineKind::WindowOffset, order, Instant::now() + Duration::from_millis(10))
                .unwrap_or_else(|_| crate::fatalx!("out of memory"));
        }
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
            Point {
                x: pane.xoff,
                y: pane.yoff,
            }
        })
    }

    pub(super) fn uncovered_ranges(&self, core: &CoreState, x: i32, y: i32, width: u32) -> Vec<VisibleRange> {
        let target = self
            .pane
            .map(|key| (core, key));
        window_visible_ranges(target, x, y, width)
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
            // Signed edges preserve the obscuration of negative floating-pane origins.
            if pane.xoff < 0
                || pane.yoff < 0
                || pane.xoff + pane.sx as i32 > window.sx as i32
                || pane.yoff + pane.sy as i32 > window.sy as i32
            {
                return true;
            }
            let index = window
                .z_order
                .iter()
                .position(|&candidate| candidate == key)
                .expect("writer pane is not in z order");
            for &above in window.z_order[..index]
                .iter()
                .rev()
            {
                let above = registry
                    .pane(above)
                    .expect("z-order pane is not registered");
                let pane_bottom = pane.yoff + pane.sy as i32;
                let above_bottom = above.yoff + above.sy as i32;
                let rows_overlap = (above.yoff >= pane.yoff && above.yoff <= pane_bottom)
                    || (above_bottom >= pane.yoff && above_bottom <= pane_bottom);
                let pane_right = pane.xoff + pane.sx as i32;
                let above_right = above.xoff + above.sx as i32;
                let columns_overlap = (above.xoff >= pane.xoff && above.xoff <= pane_right)
                    || (above_right >= pane.xoff && above_right <= pane_right);
                let floating = above
                    .layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout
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

    pub(super) fn should_draw_lines(&self, core: &CoreState, screen: &Screen, y: u32, count: u32) -> bool {
        if let Some(key) = self.pane {
            let redrawn = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .is_some_and(|pane| {
                        pane.flags
                            .intersects(PaneFlags::REDRAW | PaneFlags::DROP)
                    })
            });
            if redrawn {
                return false;
            }
        }
        if !screen
            .mode
            .contains(ScreenMode::SYNC)
        {
            return true;
        }
        let Some(key) = self.pane else { return false };
        let rows = screen
            .grid()
            .height;
        if y >= rows || count == 0 {
            return false;
        }
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("writer pane is not registered");
            DirtyRows::new(&mut pane.sync_dirty).mark(rows, y, count.min(rows - y));
        });
        false
    }

    pub(super) fn initialize(
        &mut self,
        core: &CoreState,
        screen: &Screen,
        context: &mut TtyCommandContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        let pane = self.pane;
        *context = empty_tty_context();
        context.capture_drawing_state(screen);
        if check_obscured && self.pane_is_obscured(core) {
            context
                .flags
                .insert(TtyContextFlags::PANE_OBSCURED);
        }
        context.defaults = grid_default_cell;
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
                        .foreground = palette.foreground;
                }
                if context
                    .defaults
                    .background
                    == Colour::Default
                {
                    context
                        .defaults
                        .background = palette.background;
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
                        .set_palette(&pane.palette);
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
            return;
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
        Self::send(core, screen, TtyCommand::SyncStart, context);
        self.flags
            .insert(WriterFlags::SYNC);
    }

    pub(super) fn send(
        core: &CoreState,
        screen: &Screen,
        command: TtyCommand<'_>,
        context: &mut TtyCommandContext,
    ) {
        if context
            .set_client
            .is_none()
        {
            return;
        }
        context
            .prepare_dispatch(command, screen)
            .send(core);
    }

    pub(super) fn redraw_line(
        &self,
        core: &CoreState,
        screen: &Screen,
        context: &mut TtyCommandContext,
        y: u32,
    ) {
        let columns = screen
            .grid()
            .width;
        let key = self
            .pane
            .expect("redraw has no pane key");
        let (pane_x, pane_y) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is not registered");
            (pane.xoff, pane.yoff)
        });
        let ranges = self.uncovered_ranges(core, pane_x, pane_y + y as i32, columns);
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

    pub(super) fn redraw_pane(&self, core: &CoreState, screen: &Screen, context: &mut TtyCommandContext) {
        for y in 0..screen
            .grid()
            .height
        {
            self.redraw_line(core, screen, context, y);
        }
    }

    pub(super) fn dispatch_or_redraw(
        &self,
        core: &CoreState,
        screen: &Screen,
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
                    core.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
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
                pane.flags
                    .insert(PaneFlags::REDRAW);
            }
        });
    }

    fn set_client(
        core: &CoreState,
        context: &mut TtyCommandContext,
        client_key: crate::mux::model::ClientKey,
    ) -> i32 {
        let TtyCommandTarget::Pane {
            pane: pane_key,
            ..
        } = context.target
        else {
            return 0;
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
                pane.flags,
                pane.id,
                pane.xoff,
                pane.yoff,
                client.flags,
                client
                    .tty
                    .window_view(),
                registry
                    .client_current_window(client_key)
                    .and_then(|window| window.key),
            ))
        });
        let Some((
            pane_window,
            has_layout,
            pane_flags,
            pane_id,
            pane_x,
            pane_y,
            client_flags,
            (bigger, visible),
            current_window,
        )) = pane
        else {
            return 0;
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
                    .windows
                    .values()
                    .any(|&key| {
                        registry
                            .winlink(key)
                            .is_some_and(|link| link.window_key() == Some(pane_window))
                    })
            });
            return i32::from(linked);
        }
        if current_window != Some(pane_window) || !has_layout {
            return 0;
        }
        if pane_flags.intersects(PaneFlags::REDRAW | PaneFlags::DROP) {
            return -1;
        }
        if client_flags.intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW) {
            crate::log_debug!("screen_write_set_client_cb: adding %{} to deferred redraw", pane_id.get());
            core.with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(pane_key) {
                    pane.flags
                        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR);
                }
            });
            return -1;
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
            == 0
        {
            context.offset_y += core
                .status_line()
                .line_size(client_key) as i32;
        }
        1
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
