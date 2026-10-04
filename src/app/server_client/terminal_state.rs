use super::*;
use crate::geometry::{Point, Rect};
use crate::mux::model::PaneKey;
use crate::mux::window::ScrollbarPosition;
use crate::terminal::tty::TtyScreenMode;
use crate::ui::status_view::StatusView;

#[derive(Clone, Copy)]
struct ResetScreen {
    mode: ScreenMode,
    cursor_x: u32,
    cursor_y: u32,
    tty: TtyScreenMode,
}

impl From<&Screen> for ResetScreen {
    fn from(screen: &Screen) -> Self {
        let cursor = screen.cursor();
        Self {
            mode: screen.mode(),
            cursor_x: cursor.x,
            cursor_y: cursor.y,
            tty: TtyScreenMode::from(screen),
        }
    }
}

struct ResetPane {
    key: PaneKey,
    area: Rect<i32>,
    mode: ScreenMode,
    has_prompt: bool,
    prompt_column: u32,
    scrollbar_width: u32,
}

/// Values copied before cursor rules and terminal output can re-enter the registry.
pub(super) struct ResetState {
    window: WindowKey,
    session: SessionKey,
    pane: Option<ResetPane>,
    screen: ResetScreen,
    cursor: Point,
    viewport: Rect,
    saved_block: TtyFlags,
    tty_mode: ScreenMode,
    has_overlay: bool,
    has_prompt: bool,
    has_menu: bool,
    scrollbar_left: bool,
    scrollbars_auto_hide: bool,
    name: Option<BString>,
}

impl ResetState {
    /// Commits BLOCK and captures the state needed after the registry borrow ends.
    pub(super) fn capture(core: &CoreState, key: ClientKey) -> Option<Self> {
        core.with_registry_mut(|registry| {
            let client = registry
                .client(key)
                .expect("reset client is registered");
            let flags = client.flags();
            if flags.intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED) {
                return None;
            }
            let window = registry
                .client_current_window(key)
                .expect("reset client has a current window");
            let window_key = window
                .key()
                .expect("reset window has a key");
            let active = window.active_key();
            let has_menu = window
                .menu()
                .is_some();
            let scrollbar_left = window
                .scrollbar()
                .1
                == ScrollbarPosition::Left;
            let scrollbars_auto_hide = window.scrollbar_auto_hides();
            let client = registry
                .client_mut(key)
                .expect("reset client is registered");
            let tty = client.tty_mut();
            let saved_block = tty.flags() & TtyFlags::BLOCK;
            tty.remove_flags(TtyFlags::BLOCK);
            let viewport = tty
                .viewport()
                .area;
            let tty_mode = tty.mode();
            let has_overlay = client.has_overlay();
            let has_prompt = client
                .prompt()
                .is_some();
            let (screen, cursor) = if let Some(snapshot) =
                client.overlay_screen(|screen, cursor| (ResetScreen::from(screen), cursor))
            {
                snapshot
            } else {
                let status = client.status_line();
                (ResetScreen::from(status.active_screen()), Point::default())
            };
            let mut state = Self {
                window: window_key,
                session: client
                    .session_key()
                    .expect("reset client has a session"),
                pane: None,
                screen,
                cursor,
                viewport,
                saved_block,
                tty_mode,
                has_overlay,
                has_prompt,
                has_menu,
                scrollbar_left,
                scrollbars_auto_hide,
                name: (log_get_level() != 0).then(|| BString::from(client.name())),
            };
            if !has_overlay && has_menu {
                let window = registry
                    .window_mut(window_key)
                    .expect("reset window is registered");
                let menu = window
                    .menu_mut()
                    .as_deref_mut()
                    .expect("reset menu is present");
                state.cursor = menu.cursor();
                state.screen = ResetScreen::from(&*menu.screen());
            }
            if let Some(key) = active {
                let pane = registry
                    .pane(key)
                    .expect("active reset pane is registered");
                let window = registry
                    .window(window_key)
                    .expect("reset window is registered");
                if !has_overlay && !has_menu && !has_prompt {
                    state.screen = pane.with_screen(|screen| ResetScreen::from(screen));
                }
                state.pane = Some(ResetPane {
                    key,
                    area: Rect {
                        origin: pane.position(),
                        size: pane.size(),
                    },
                    mode: pane
                        .base()
                        .mode(),
                    has_prompt: pane.has_prompt(),
                    prompt_column: pane.prompt_column(),
                    scrollbar_width: if pane.scrollbar_overlay(window, registry)
                        && pane.scrollbar_visible(window, registry)
                    {
                        (pane
                            .scrollbar_style()
                            .scrollbar_width() as u32)
                            .min(
                                pane.size()
                                    .width,
                            )
                    } else {
                        0
                    },
                });
            }
            Some(state)
        })
    }
}

impl ResetPane {
    // Both pane and prompt cursors share clipping; prompts ignore the screen cursor and scrollbar.
    fn cursor(
        &self,
        core: &CoreState,
        reset: &ResetState,
        status_at_top: bool,
        status_lines: u32,
        mode: &mut ScreenMode,
    ) -> Point {
        let viewport = reset.viewport;
        let origin = viewport.origin;
        let size = viewport.size;
        let area = self.area;
        let pane_origin = area.origin;
        let pane_size = area.size;
        let screen = &reset.screen;
        let column = if self.has_prompt {
            self.prompt_column
        } else {
            screen.cursor_x
        };
        let px = pane_origin.x + column as i32;
        let py = match (self.has_prompt, status_at_top) {
            (true, true) => pane_origin.y,
            (true, false) => pane_origin.y + pane_size.height as i32 - 1,
            (false, _) => pane_origin.y + screen.cursor_y as i32,
        };
        let show_cursor = self.has_prompt || mode.contains(ScreenMode::CURSOR);
        mode.remove(ScreenMode::CURSOR);
        if px < origin.x as i32
            || px > origin.x as i32 + size.width as i32
            || py < origin.y as i32
            || py > origin.y as i32 + size.height as i32
        {
            return Point::default();
        }
        let mut cursor = Point {
            x: (px - origin.x as i32) as u32,
            y: (py - origin.y as i32) as u32,
        };
        let ranges = window_visible_ranges(Some((core, self.key)), cursor.x as i32, cursor.y as i32, 1);
        let mut visible = window_position_is_visible(&ranges, cursor.x);
        if !self.has_prompt && self.scrollbar_width != 0 {
            let under_scrollbar = if reset.scrollbar_left {
                column < self.scrollbar_width
            } else {
                column >= pane_size.width - self.scrollbar_width
            };
            visible &= !under_scrollbar;
        }
        if visible && show_cursor {
            mode.insert(ScreenMode::CURSOR);
        }
        if visible || !self.has_prompt {
            cursor.y += status_lines;
        }
        cursor
    }
}

impl ResetState {
    /// Applies cursor rules and ordered terminal output from an owned snapshot.
    pub(super) fn apply(self, core: &CoreState, client_key: ClientKey) {
        let reset = self;
        let screen = reset.screen;
        let mut cursor = reset.cursor;
        let mut mode = screen.mode;
        if let Some(name) = reset
            .name
            .as_ref()
        {
            crate::log_debug!("server_client_reset_state: client {} mode {mode}", LogBytes(name));
        }

        // Status and visibility rules borrow the registry themselves, so run them after capture.
        let mut pane_mode = ScreenMode::empty();
        let mut prompt_active = false;
        if reset.has_prompt {
            prompt_active = true;
            cursor = core
                .status_line()
                .prompt_cursor(client_key);
        } else if let Some(pane) = reset
            .pane
            .as_ref()
            .filter(|_| !reset.has_overlay)
        {
            let status = StatusView::new(core);
            let status_at_top = status.at_line(client_key) == Some(0);
            let status_lines = if status_at_top { status.line_size(client_key) } else { 0 };
            let viewport = reset.viewport;
            let origin = viewport.origin;
            let size = viewport.size;
            if reset.has_menu {
                if cursor.x < origin.x
                    || cursor.x >= origin.x + size.width
                    || cursor.y < origin.y
                    || cursor.y >= origin.y + size.height
                {
                    mode.remove(ScreenMode::CURSOR);
                } else {
                    cursor.x -= origin.x;
                    cursor.y = cursor.y - origin.y + status_lines;
                }
                prompt_active = true;
            } else {
                cursor = pane.cursor(core, &reset, status_at_top, status_lines, &mut mode);
                prompt_active = pane.has_prompt;
                if !prompt_active {
                    pane_mode = pane.mode;
                }
            }
        }
        let mut tty_screen = Some(screen.tty);
        if pane_mode.contains(ScreenMode::SYNC) {
            mode.remove(ScreenMode::CURSOR_MODES);
            mode |= reset.tty_mode & ScreenMode::CURSOR_MODES;
            tty_screen = None;
        }
        let owner = OptionOwner::Session(reset.session);
        if option_number(core, owner, b"mouse") != 0 {
            if !reset.has_overlay && !reset.has_menu {
                mode.remove(ScreenMode::ALL_MOUSE_MODES);
                let mouse_all = core.with_registry(|registry| {
                    let window = registry
                        .window(reset.window)
                        .expect("mouse reset window is registered");
                    window
                        .pane_keys()
                        .any(|key| {
                            let pane = registry
                                .pane(key)
                                .expect("mouse reset pane is registered");
                            pane.with_screen(|screen| {
                                screen
                                    .mode()
                                    .contains(ScreenMode::MOUSE_ALL)
                            })
                        })
                });
                if mouse_all {
                    mode.insert(ScreenMode::MOUSE_ALL);
                }
            }
            if option_number(core, owner, b"focus-follows-mouse") != 0 || reset.scrollbars_auto_hide {
                mode.insert(ScreenMode::MOUSE_ALL);
            } else if !mode.contains(ScreenMode::MOUSE_ALL) {
                mode.insert(ScreenMode::MOUSE_BUTTON);
            }
        }
        if !reset.has_overlay && prompt_active {
            mode.remove(ScreenMode::BRACKET_PASTE);
        }

        // Preserve C's output order; BLOCK is restored only after the final sync end.
        dispatch_client_tty_output(core, client_key, TtyOutputCommand::RegionOff);
        dispatch_client_tty_output(core, client_key, TtyOutputCommand::MarginOff);
        if !pane_mode.contains(ScreenMode::SYNC) {
            let x = cursor.x;
            let y = cursor.y;
            crate::log_debug!("server_client_reset_state: cursor to {x},{y}");
            dispatch_client_tty_output(core, client_key, TtyOutputCommand::Cursor(x, y));
        }
        dispatch_client_tty_output(core, client_key, TtyOutputCommand::Mode(mode, tty_screen));
        dispatch_client_tty_output(core, client_key, TtyOutputCommand::Reset);
        dispatch_client_tty_output(core, client_key, TtyOutputCommand::SyncEnd);
        ClientView::new(core, client_key).update(|client| {
            client
                .tty_mut()
                .insert_flags(reset.saved_block)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::tty::tests::Fixture;

    mod screen_snapshot {
        use super::*;

        /// Given screen cursor and mode state, when reset captures it, then later screen changes cannot alter the snapshot.
        #[test]
        fn cursor_and_modes_are_copied_before_terminal_dispatch() {
            // Given
            let mut screen = Screen::default();
            screen.set_cursor(Point {
                x: 7,
                y: 3,
            });
            screen.set_mode(ScreenMode::CURSOR | ScreenMode::MOUSE_ALL);

            // When
            let snapshot = ResetScreen::from(&screen);
            screen.set_cursor(Point::default());
            screen.remove_mode(ScreenMode::CURSOR);

            // Then
            assert_eq!((snapshot.cursor_x, snapshot.cursor_y), (7, 3));
            assert_eq!(snapshot.mode, ScreenMode::CURSOR | ScreenMode::MOUSE_ALL);
        }
    }

    /// Given a suspended registered client, when reset is requested, then BLOCK and terminal state stay intact.
    #[test]
    fn suspended_client_keeps_its_terminal() {
        // Given
        let fixture = Fixture::new();
        let core = fixture.core();
        let key = fixture.client_key();
        fixture.with_registered_tty(|tty| {
            tty.install_term(Box::new(crate::terminal::tty_term::TermCaps::new(None, b"test", None)))
        });
        dispatch_client_tty_output(
            core,
            key,
            TtyOutputCommand::Mode(ScreenMode::CURSOR | ScreenMode::MOUSE_ALL, None),
        );
        ClientView::new(core, key).update(|client| {
            client.suspend();
            client
                .tty_mut()
                .insert_flags(TtyFlags::BLOCK);
        });
        let before = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));

        // When
        ClientView::new(core, key).reset_state();

        // Then
        let after = fixture.with_registered_tty(|tty| (tty.flags(), tty.mode(), tty.output_len()));
        assert_eq!(after, before, "suspended terminal was changed");
        assert_eq!(after.2, before.2, "suspended client received terminal output");
    }
}
