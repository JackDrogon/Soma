use super::*;

/// Pending region scrolls and reusable, screen-independent bytes for terminal emission.
#[derive(Debug, Default)]
pub(super) struct FlushState {
    scroll: CollectedScroll,
    emission: Vec<u8>,
}

impl FlushState {
    pub(super) fn scroll(&mut self) -> &mut CollectedScroll {
        &mut self.scroll
    }

    fn flush_scrolled(
        &mut self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut TtyDispatch,
    ) -> bool {
        let pane = dispatch.pane_key();
        let mut context = empty_tty_context();
        dispatch.initialize(core, screen, &mut context, true, true);
        if context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
            && pane.is_some()
        {
            dispatch.redraw_pane(core, screen, &mut context);
            return false;
        }
        let overlay_visible = screen.released(|| {
            pane.is_some_and(|key| {
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("writer pane is registered");
                    let window = registry
                        .window_storage(
                            pane.window_key()
                                .expect("writer pane has a window"),
                        )
                        .expect("writer window is registered");
                    pane.scrollbar_overlay(window, registry) && pane.scrollbar_visible(window, registry)
                })
            })
        });
        if overlay_visible {
            let key = dispatch
                .pane_key()
                .expect("pane writer has no pane key");
            screen.released(|| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("writer pane is not registered")
                        .insert_flags(PaneFlags::REDRAW);
                })
            });
            return false;
        }
        let (upper, lower) = screen.scroll_region();
        crate::log_debug!(
            "screen_write_collect_flush_scrolled: scrolled {} (region {}-{})",
            self.scroll
                .lines(),
            upper,
            lower
        );
        self.scroll
            .limit(screen);
        if let Some(key) = dispatch.pane_key() {
            let (pane_bottom, window_rows) = screen.released(|| {
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(key)
                        .expect("writer pane is not registered");
                    let window = registry
                        .window_storage(
                            pane.window_key()
                                .expect("pane has no window key"),
                        )
                        .expect("writer window is not registered");
                    (
                        i64::from(
                            pane.position()
                                .y,
                        ) + i64::from(
                            pane.size()
                                .height,
                        ),
                        window
                            .size()
                            .height,
                    )
                })
            });
            if pane_bottom > i64::from(window_rows) {
                let hidden_rows =
                    u32::try_from(pane_bottom - i64::from(window_rows)).expect("bounded pane height");
                context.scroll_lower = context
                    .scroll_lower
                    .saturating_sub(hidden_rows);
            }
        }
        context.clear_with(
            self.scroll
                .background(),
        );
        TtyDispatch::send(
            core,
            screen,
            TtyCommand::ScrollUp(
                self.scroll
                    .lines(),
            ),
            &mut context,
        );
        if pane.is_some() {
            screen.released(|| {
                core.panes()
                    .redraw_scrollbar(
                        dispatch
                            .pane_key()
                            .expect("pane writer has no pane key"),
                    )
            });
        }
        true
    }

    fn flush_line(
        &mut self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut TtyDispatch,
        y: u32,
    ) -> u32 {
        let (window_columns, window_rows, pane_x, pane_y) = match dispatch.pane_key() {
            None => {
                let grid = screen.grid();
                (grid.width(), grid.height(), 0, 0)
            }
            Some(key) => screen.released(|| {
                core.with_registry(|registry| {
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
                    (size.width, size.height, position.x, position.y)
                })
            }),
        };
        let window_y = pane_y + y as i32;
        if !(0..window_rows as i32).contains(&window_y) {
            return 0;
        }
        let ranges = dispatch.uncovered_ranges(core, screen, 0, window_y, window_columns);
        let mut context = empty_tty_context();
        // Client callbacks may re-enter the screen; payload bytes must have their own allocation.
        let mut bytes = mem::take(&mut self.emission);
        let mut sent = 0;
        let mut last = u32::MAX;
        let mut index = 0;
        while index
            < screen
                .write_line_mut(y)
                .items()
                .len()
        {
            let item = screen
                .write_line_mut(y)
                .items()[index];
            crate::log_debug!("collect list: x={} (last {}), y={}, used={}", item.x, last, y, item.used);
            if last != u32::MAX && item.x <= last {
                crate::fatalx!("collect list bad order: {} <= {}", item.x, last);
            }
            let mut written = false;
            let item_start = item.x as i32;
            let item_end = (item.x + item.used) as i32;
            for range in ranges
                .iter()
                .filter(|range| range.nx != 0)
            {
                let range_start = range.px as i32;
                let range_end = (range.px + range.nx) as i32;
                if item_start + pane_x >= range_end || item_end + pane_x <= range_start {
                    continue;
                }
                let write_start = if range_start > item_start + pane_x {
                    range_start - pane_x
                } else {
                    item_start
                };
                let write_end = if item_end + pane_x > range_end {
                    range_end - pane_x
                } else {
                    item_end
                };
                if write_end <= write_start {
                    continue;
                }
                // The intersection starts at or after item.x, so a collected column is always present.
                let write_start = write_start as u32;
                let write_end = write_end as u32;
                let width = write_end - write_start;
                dispatch.set_cursor(core, screen, Some(write_start), Some(y));
                match item.kind {
                    CollectKind::Clear {
                        background,
                    } => {
                        dispatch.initialize(core, screen, &mut context, true, false);
                        context.clear_with(background);
                        TtyDispatch::send(core, screen, TtyCommand::ClearCharacters(width), &mut context);
                    }
                    CollectKind::Text => {
                        bytes.clear();
                        {
                            let line = screen.write_line_mut(y);
                            bytes.extend_from_slice(line.text(write_start as usize..write_end as usize));
                        }
                        dispatch.initialize(core, screen, &mut context, false, false);
                        if item.wrapped {
                            context
                                .flags
                                .insert(TtyContextFlags::WRAPPED);
                        }
                        TtyDispatch::send(
                            core,
                            screen,
                            TtyCommand::Cells {
                                cell: &item.cell,
                                bytes: &bytes,
                            },
                            &mut context,
                        );
                    }
                }
                sent += 1;
                written = true;
            }
            if written {
                last = item.x;
                screen
                    .write_line_mut(y)
                    .remove(index);
            } else {
                index += 1;
            }
        }
        bytes.clear();
        self.emission = bytes;
        sent
    }

    pub(super) fn flush(
        &mut self,
        core: &CoreState,
        screen: &mut WriterScreen<'_>,
        dispatch: &mut TtyDispatch,
        scroll_only: bool,
        from: &str,
    ) {
        let rows = screen
            .grid()
            .height();
        let pane_redrawn = match dispatch.pane_key() {
            None => false,
            Some(key) => screen.released(|| {
                core.with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_some_and(|pane| {
                            pane.flags()
                                .intersects(PaneFlags::REDRAW | PaneFlags::DROP)
                        })
                })
            }),
        };
        if !pane_redrawn {
            if screen
                .mode()
                .contains(ScreenMode::SYNC)
            {
                if self
                    .scroll
                    .lines()
                    != 0
                {
                    let (upper, _) = screen.scroll_region();
                    let count = screen.scroll_region_rows();
                    dispatch.should_draw_lines(core, screen, upper, count);
                }
                for y in 0..rows {
                    if !screen
                        .write_line_mut(y)
                        .items()
                        .is_empty()
                    {
                        dispatch.should_draw_lines(core, screen, y, 1);
                    }
                }
            } else if self
                .scroll
                .lines()
                == 0
                || self.flush_scrolled(core, screen, dispatch)
            {
                self.scroll
                    .reset();
                if scroll_only {
                    return;
                }
                let cursor = screen.cursor();
                let mut sent = 0;
                for y in 0..rows {
                    sent += self.flush_line(core, screen, dispatch, y);
                }
                screen.set_cursor(cursor);
                crate::log_debug!("screen_write_collect_flush: flushed {} items ({})", sent, from);
                return;
            }
        }
        CollectBuffer::clear(screen, 0, rows);
        self.scroll
            .reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod collected_columns {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a collected run, when flushed at a pane offset, then clipping preserves its visible bytes.
        #[test]
        fn pane_offsets_clip_runs_without_a_missing_cursor_column() {
            // Given
            for (x, expected) in
                [(0, b"S1;C1;1;Z012345".as_slice()), (-2, b"S1;C1;1;Z2345"), (18, b"S1;C1;19;Z01")]
            {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                fixture
                    .core()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(fixture.pane())
                            .unwrap()
                            .set_position(Point {
                                x,
                                y: 0,
                            });
                    });

                // When
                fixture.parse(b"012345");

                // Then
                assert_eq!(fixture.tty_bytes(0), expected, "pane x={x}");
            }
        }

        /// Given a collected run outside the window rows, when flushed, then no terminal bytes are emitted.
        #[test]
        fn rows_outside_the_window_emit_nothing() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            fixture
                .core()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .set_position(Point {
                            x: 0,
                            y: 5,
                        });
                });

            // When
            fixture.parse(b"hidden");

            // Then
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty(),
                "hidden row emitted terminal bytes"
            );
        }
    }

    mod emission {
        use super::*;

        /// Given emitted bytes, when the next command is buffered, then its allocation is reused.
        #[test]
        fn emission_buffer_keeps_its_allocation_across_commands() {
            // Given
            let mut state = FlushState::default();
            let mut buffer = mem::take(&mut state.emission);
            buffer.extend_from_slice(b"first command");
            let pointer = buffer.as_ptr();
            let capacity = buffer.capacity();
            buffer.clear();
            state.emission = buffer;
            // When
            let mut buffer = mem::take(&mut state.emission);
            assert!(buffer.is_empty(), "reused emission contains bytes");
            buffer.extend_from_slice(b"next");
            // Then
            assert_eq!(buffer.as_ptr(), pointer, "emission allocation changed");
            assert_eq!(buffer.capacity(), capacity, "emission capacity changed");
        }
    }
}
