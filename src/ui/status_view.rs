use super::status::*;
use crate::app::core::CoreState;
use crate::app::server_client::{ClientFlags, ClientView};
use crate::command::cmd::CmdFlow;
use crate::command::cmd_queue::QueueItemBatch;
use crate::config::options::{OptionOwner, number as option_number};
use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{FormatFlags, FormatTag};
use crate::mux::model::ClientKey;
use crate::mux::model::SessionKey;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
use crate::terminal::tty::TtyFlags;
use crate::terminal::tty_keys::{MouseEvent, mouse_button};
use crate::ui::prompt::{
    Prompt, PromptCallbacks, PromptFlags, PromptInput, PromptInputCallback, PromptOptions, prompt_update_input,
};
use crate::ui::status_prompt_spec::StatusPromptSpec;
use std::ffi::CStr;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

/// Status deadlines, message geometry and prompt orchestration over a borrowed role root.
#[derive(Clone, Copy)]
pub(crate) struct StatusView<'a> {
    core: &'a CoreState,
}

impl<'a> StatusView<'a> {
    /// Borrows the role root without extending any client or registry borrow.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Restarts the status interval, leaving unattached or disabled clients disarmed.
    pub(crate) fn start_timer(&self, client: ClientKey) {
        let session = self
            .core
            .with_registry(|registry| {
                registry
                    .client(client)
                    .expect("status client disappeared")
                    .session_key()
            });
        self.core
            .disarm(DeadlineOwner::Client(client), DeadlineKind::ClientStatus);
        if let Some(session) = session
            && option_number(self.core, OptionOwner::Session(session), b"status") != 0
        {
            self.timer_due(client);
        }
    }

    /// Restarts every client's timer after a status option change.
    pub(crate) fn start_all_timers(&self) {
        let clients = self
            .core
            .with_registry(|registry| registry.client_keys());
        for client in clients {
            self.start_timer(client);
        }
    }

    /// Commits the session's configured status size and placement before resizing clients.
    pub(crate) fn update_cache(&self, key: SessionKey) {
        let owner = self
            .core
            .with_registry(|registry| {
                registry
                    .session(key)
                    .expect("status session disappeared")
                    .option_owner()
            });
        let options = self
            .core
            .options(owner);
        let lines = options.number(b"status") as u32;
        let position = if lines == 0 {
            -1
        } else if options.number(b"status-position") == 0 {
            0
        } else {
            1
        };
        self.core
            .with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .expect("status session disappeared")
                    .set_status_geometry(lines, position);
            });
    }

    /// Resolves the cached prompt column and configured terminal row without retaining a client borrow.
    pub(crate) fn prompt_cursor(&self, key: ClientKey) -> crate::geometry::Point {
        let x = self
            .core
            .with_registry(|registry| {
                registry
                    .client(key)
                    .expect("prompt cursor client disappeared")
                    .status_line()
                    .prompt_column()
            });
        crate::geometry::Point {
            x,
            y: self.prompt_screen_line(key),
        }
    }

    /// Expands status formats while the live status remains available, then commits the detached drawing.
    pub(crate) fn redraw(&self, key: ClientKey) -> i32 {
        let core = self.core;
        crate::log_debug!("status_redraw enter");
        let (width, height, session, force_format) = core.with_registry(|registry| {
            let client = registry
                .client(key)
                .expect("status client");
            if !client
                .status_line()
                .is_base_screen_active()
            {
                crate::fatalx!("not the active screen");
            }
            let size = client
                .tty()
                .size();
            (
                size.width,
                size.height,
                client.session_key(),
                client
                    .flags()
                    .contains(crate::app::server_client::ClientFlags::STATUS_FORCE),
            )
        });
        let lines = self.line_size(key);
        if height == 0 || lines == 0 {
            return 1;
        }
        let owner = OptionOwner::Session(session.expect("status client session"));
        let mut flags = FormatFlags::STATUS;
        flags.set(FormatFlags::FORCE, force_format);
        let mut tree = FormatTree::new(core, Some(key), None, FormatTag::None, flags);
        tree.defaults(Some(key), None, None, None);
        let mut cell = Cell::default();
        cell.apply_style(core.options(owner), b"status-style", Some(&mut tree));
        for (name, colour) in
            [(b"status-fg".as_slice(), &mut cell.foreground), (b"status-bg", &mut cell.background)]
        {
            let configured = crate::terminal::colour::Colour::try_from(option_number(core, owner, name) as i32)
                .expect("colour options hold encoded colours");
            if !configured.is_default_or_terminal() {
                *colour = configured;
            }
        }
        let mut formats = core
            .options(owner)
            .with_entry(b"status-format", |entry| {
                entry.map(|entry| {
                    (0..lines)
                        .map(|line| {
                            entry
                                .array_item_at(line)
                                .map(|item| item.string())
                        })
                        .collect::<Vec<_>>()
                })
            });
        if let Some(formats) = &mut formats {
            for value in formats
                .iter_mut()
                .flatten()
            {
                *value = tree.expand_time(value);
            }
        }
        drop(tree);
        // No format callback runs while the screen and its ranges are detached.
        let mut status = core.with_registry_mut(|registry| {
            std::mem::take(
                registry
                    .client_mut(key)
                    .expect("status client")
                    .status_line_mut(),
            )
        });
        let (force, resized) = status.prepare_redraw(width, lines, cell);
        let mut changed = resized;
        let (screen, entries) = status.drawing();
        let mut writer = ScreenWriter::start(core, screen);
        if let Some(formats) = formats {
            for (row, expanded) in formats
                .into_iter()
                .enumerate()
            {
                writer.cursor_move(Some(0), Some(row as u32), false);
                let entry = &mut entries[row];
                let redraw = expanded
                    .as_ref()
                    .is_some_and(|expanded| force || entry.expanded() != Some(expanded));
                if expanded.is_none() || redraw {
                    for _ in 0..width {
                        writer.put_char(&cell, b' ');
                    }
                }
                if redraw {
                    changed = true;
                    writer.cursor_move(Some(0), Some(row as u32), false);
                    entry
                        .ranges_mut()
                        .clear();
                    format_draw(
                        &mut writer,
                        &cell,
                        width,
                        expanded
                            .as_ref()
                            .expect("status format"),
                        Some(entry.ranges_mut()),
                        false,
                    );
                    entry.cache_expanded(expanded);
                }
            }
        } else {
            for _ in 0..width as usize * lines as usize {
                writer.put_char(&cell, b' ');
            }
        }
        writer.finish();
        drop(writer);
        core.with_registry_mut(|registry| {
            *registry
                .client_mut(key)
                .expect("status client")
                .status_line_mut() = status
        });
        crate::log_debug!("status_redraw exit: force={}, changed={}", i32::from(force), i32::from(changed));
        i32::from(force || changed)
    }

    /// Expands a message before drawing it over the normal status screen.
    pub(crate) fn redraw_message(&self, key: ClientKey) -> i32 {
        let core = self.core;
        let (width, height, session) = core.with_registry(|registry| {
            let client = registry
                .client(key)
                .expect("message client");
            let size = client
                .tty()
                .size();
            (size.width, size.height, client.session_key())
        });
        if width == 0 || height == 0 {
            return 0;
        }
        let owner = OptionOwner::Session(session.expect("message client session"));
        let lines = self
            .line_size(key)
            .max(1);
        let row = self
            .prompt_line_at(key)
            .min(lines - 1);
        let area = self.message_area(key);
        let mut tree = FormatTree::new_with_defaults(core, None, Some(key), None, None, None);
        let mut cell = Cell::default();
        cell.apply_style(core.options(owner), b"message-style", Some(&mut tree));
        core.with_registry(|registry| {
            let client = registry
                .client(key)
                .expect("message client");
            let message = client
                .message_string()
                .expect("status message redraw without a message");
            if client.message_ignore_styles() {
                let escaped = status_message_escape(message);
                tree.add(b"message", |formatted| formatted.bytes(&escaped));
            } else {
                tree.add(b"message", |formatted| formatted.bytes(message));
            }
        });
        tree.add(b"command_prompt", |formatted| formatted.bytes(b"0"));
        let message_format = crate::config::options::string(core, owner, b"message-format");
        let expanded = tree.expand_time(&message_format);
        drop(tree);
        let mut screen = Screen::default();
        screen.init(core, width, lines, 0);
        let mut writer = ScreenWriter::start(core, &mut screen);
        core.with_registry(|registry| {
            writer.fast_copy(
                registry
                    .client(key)
                    .expect("message client")
                    .status_line()
                    .base_screen(),
                0,
                0,
                width,
                lines,
            )
        });
        writer.cursor_move(Some(area.x), Some(row), false);
        format_draw(&mut writer, &cell, area.width, &expanded, None, false);
        writer.finish();
        drop(writer);
        let changed = core.with_registry_mut(|registry| {
            let status = registry
                .client_mut(key)
                .expect("message client")
                .status_line_mut();
            let changed = !screen
                .grid()
                .has_same_cells(
                    status
                        .active_screen()
                        .grid(),
                );
            *status.active_screen_mut() = screen;
            changed
        });
        i32::from(changed)
    }

    /// Identifies the client-owned status and message deadlines.
    pub(super) fn deadline_owner(&self, client: ClientKey) -> DeadlineOwner {
        DeadlineOwner::Client(client)
    }

    /// Arms the existing deadline rank after releasing the client borrow.
    pub(super) fn arm_deadline(&self, client_key: ClientKey, kind: DeadlineKind, after: Duration) {
        let order = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(client_key)
                    .expect("status deadline client disappeared");
                match kind {
                    DeadlineKind::ClientStatus => client.status_deadline_order(),
                    DeadlineKind::ClientMessage => client.message_deadline_order(),
                    _ => panic!("unexpected status deadline kind: {kind:?}"),
                }
                .expect("client missing status deadline order")
            });
        self.core
            .arm(self.deadline_owner(client_key), kind, order, Instant::now() + after);
    }

    /// Marks status dirty and schedules the next interval in the original order.
    pub(super) fn timer_due(&self, client_key: ClientKey) {
        let state = self
            .core
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client_key)
                    .expect("status timer client disappeared");
                let session = client.session_key()?;
                if client
                    .message_string()
                    .is_none()
                    && client
                        .prompt()
                        .is_none()
                {
                    client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_STATUS);
                }
                Some((session, client.status_deadline_order(), ptr::from_ref(client) as usize))
            });
        let Some((session, order, address)) = state else { return };
        let interval = option_number(self.core, OptionOwner::Session(session), b"status-interval");
        if interval != 0 {
            self.core
                .arm(
                    self.deadline_owner(client_key),
                    DeadlineKind::ClientStatus,
                    order.expect("client missing status deadline order"),
                    Instant::now() + Duration::from_secs(interval as u64),
                );
        }
        crate::log_debug!("client 0x{:x}, status interval {}", address, interval as i32);
    }

    /// Computes message geometry without holding a client borrow during style expansion.
    pub(super) fn message_area(&self, key: ClientKey) -> MessageArea {
        let (width, session) = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("message area client disappeared");
                (
                    client
                        .tty()
                        .size()
                        .width,
                    client
                        .session_key()
                        .expect("message area client has no session"),
                )
            });
        let style = self
            .core
            .options(OptionOwner::Session(session))
            .style(b"message-style", None);
        MessageArea::new(width, style.as_ref())
    }

    fn prompt_dimensions(&self, key: ClientKey) -> (Option<SessionKey>, u32, u32) {
        let (session, height, lines) = self
            .core
            .with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("prompt client disappeared");
                let session = client.session_key();
                let lines = if client
                    .flags()
                    .intersects(
                        crate::app::server_client::ClientFlags::STATUS_OFF
                            | crate::app::server_client::ClientFlags::CONTROL,
                    ) {
                    Some(0)
                } else {
                    session.map(|session| {
                        registry
                            .session(session)
                            .expect("prompt session disappeared")
                            .status_lines()
                    })
                };
                (
                    session,
                    client
                        .tty()
                        .size()
                        .height,
                    lines,
                )
            });
        let lines = match lines {
            Some(lines) => lines,
            None => option_number(self.core, OptionOwner::GlobalSession, b"status") as u32,
        };
        (session, height, lines)
    }

    pub(crate) fn line_size(&self, key: ClientKey) -> u32 {
        self.prompt_dimensions(key)
            .2
    }

    pub(crate) fn at_line(&self, key: ClientKey) -> Option<u32> {
        self.core
            .with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("status client");
                if client
                    .flags()
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    return None;
                }
                let session = registry
                    .client_session(key)
                    .expect("status session");
                let row = if session.status_at() == 1 {
                    status_bottom_line(
                        client
                            .tty()
                            .size()
                            .height,
                        session.status_lines(),
                    )
                } else {
                    session.status_at() as u32
                };
                // Small terminal replies can wrap the row; only the all-ones row means absent.
                (row != u32::MAX).then_some(row)
            })
    }

    fn configured_prompt_line(&self, session: Option<SessionKey>, lines: u32) -> u32 {
        if lines == 0 {
            return 0;
        }
        let session = session.expect("visible prompt client has a session");
        let line = option_number(self.core, OptionOwner::Session(session), b"message-line") as u32;
        line.min(lines - 1)
    }

    /// Returns the configured prompt row, clamped to this client's status area.
    pub(super) fn prompt_line_at(&self, key: ClientKey) -> u32 {
        let (session, _, lines) = self.prompt_dimensions(key);
        self.configured_prompt_line(session, lines)
    }

    /// Converts the prompt's status-area row into a terminal row.
    pub(super) fn prompt_screen_line(&self, key: ClientKey) -> u32 {
        let (session, height, lines) = self.prompt_dimensions(key);
        let line = self.configured_prompt_line(session, lines);
        let session = session.expect("prompt cursor client has a session");
        if option_number(self.core, OptionOwner::Session(session), b"status-position") == 0 {
            return line;
        }
        let remaining = lines - line;
        if remaining <= height {
            return height - remaining;
        }
        // C places the cursor off-screen at UINT_MAX when the tty has no last row.
        height.wrapping_sub(1)
    }

    /// Installs a prompt, retaining only client identity across cleanup and prompt callbacks.
    pub(crate) fn set_prompt(
        &self,
        client_key: ClientKey,
        spec: StatusPromptSpec<'_>,
        mut input_callback: PromptInputCallback,
        on_free: Option<Box<dyn FnOnce()>>,
    ) {
        let core = self.core;
        let StatusPromptSpec {
            target,
            message,
            input,
            flags,
            kind: prompt_kind,
        } = spec;
        if !core.with_registry(|registry| {
            registry
                .client(client_key)
                .is_some()
        }) {
            if let Some(on_free) = on_free {
                on_free();
            }
            return;
        }
        ClientView::new(core, client_key).clear_overlay();
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(client_key) {
                client.clear_status_message();
            }
        });
        self.clear_prompt(client_key);
        if !core.with_registry(|registry| {
            registry
                .client(client_key)
                .is_some()
        }) {
            if let Some(on_free) = on_free {
                on_free();
            }
            return;
        }
        let lines = self.line_size(client_key);
        let session = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("prompt client disappeared");
            let width = client
                .tty()
                .size()
                .width;
            client
                .status_line_mut()
                .push_screen(core, width, lines);
            client.session_key()
        });
        let owner = match session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        let callbacks = PromptCallbacks {
            input: Some(Box::new(move |core, text, key| {
                let registered = core.with_registry(|registry| {
                    registry
                        .client(client_key)
                        .is_some()
                });
                if !registered {
                    return PromptResult::PROMPT_CLOSE;
                }
                input_callback(core, Some(client_key), text, key)
            })),
            on_free,
        };
        let options = PromptOptions {
            target: target.copied(),
            prompt: message.map_or_else(Default::default, |message| {
                message
                    .to_bytes()
                    .into()
            }),
            input: input.map_or_else(Default::default, |input| {
                input
                    .to_bytes()
                    .into()
            }),
            kind: prompt_kind,
            flags,
            callbacks: Some(callbacks),
            ..PromptOptions::from_options(core, owner)
        };
        let prompt = Prompt::new(core, options);
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("client disappeared while installing its prompt");
            client.install_prompt(prompt);
            if !flags.intersects(PromptFlags::INCREMENTAL | PromptFlags::NO_FREEZE) {
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::FREEZE);
            }
            client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_STATUS);
        });
        self.prompt_input(client_key)
            .incremental_start();
        if flags.contains(PromptFlags::SINGLE | PromptFlags::ACCEPT) {
            let callback = QueueItemBatch::callback(b"status_prompt_accept", move |_, io| {
                StatusView::new(io.core()).handle_prompt_key(client_key, Key::from_char('y'), None);
                Ok(CmdFlow::Normal)
            });
            if core.with_registry(|registry| {
                registry
                    .client(client_key)
                    .is_some()
            }) {
                core.command_queues()
                    .append(Some(client_key), callback);
            }
        }
    }

    /// Runs prompt teardown before reacquiring the client to release its screen reference.
    pub(crate) fn clear_prompt(&self, client_key: ClientKey) {
        let prompt = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .and_then(Client::take_prompt)
            });
        let Some(prompt) = prompt else { return };
        drop(prompt);
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(client_key) else {
                    return;
                };
                client
                    .tty_mut()
                    .remove_flags(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
                client.request_redraw_of(crate::app::server_client::ClientFlags::ALL_REDRAW);
                client
                    .status_line_mut()
                    .pop_screen();
            });
    }

    /// Expands input without a client borrow, then updates the current prompt.
    pub(crate) fn update_prompt(&self, client_key: ClientKey, message: Option<&CStr>, input: Option<&CStr>) {
        let target = self
            .core
            .with_registry_mut(|registry| {
                let prompt = registry
                    .client_mut(client_key)?
                    .prompt_mut()?;
                let target = prompt.update_target();
                prompt.set_message(message.map_or(b"".as_slice(), CStr::to_bytes));
                Some(target)
            });
        let Some((target, no_format)) = target else { return };
        let input =
            prompt_update_input(self.core, &target, no_format, input.map_or(b"".as_slice(), CStr::to_bytes));
        self.core
            .with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(client_key) {
                    let Some(prompt) = client.prompt_mut() else { return };
                    prompt.update_input(
                        self.core
                            .utf8(),
                        &input,
                    );
                    client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_STATUS);
                }
            });
    }

    /// Draws an immutable projection without hiding the live prompt from format callbacks.
    pub(crate) fn redraw_prompt(&self, client_key: ClientKey) -> i32 {
        let core = self.core;
        let state = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let crate::geometry::Size {
                width,
                height,
            } = client
                .tty()
                .size();
            if width == 0 || height == 0 {
                return None;
            }
            Some((
                width,
                client
                    .prompt()?
                    .drawing(core.utf8()),
            ))
        });
        let Some((width, prompt)) = state else { return 0 };
        let lines = self
            .line_size(client_key)
            .max(1);
        let mut screen = Screen::default();
        screen.init(core, width, lines, 0);
        let prompt_line = self
            .prompt_line_at(client_key)
            .min(lines - 1);
        let area = self.message_area(client_key);
        let mut writer = ScreenWriter::start(core, &mut screen);
        core.with_registry(|registry| {
            let client = registry
                .client(client_key)
                .expect("prompt redraw client disappeared");
            writer.fast_copy(
                client
                    .status_line()
                    .base_screen(),
                0,
                0,
                width,
                lines,
            );
        });
        let mut drawing = PromptDrawContext {
            cursor_x: 0,
            area_x: area.x,
            area_width: area.width,
            prompt_line,
        };
        prompt.draw(core, &mut writer, &mut drawing);
        writer.finish();
        drop(writer);
        let changed = core.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(client_key) else {
                return false;
            };
            let status = client.status_line_mut();
            let changed = !screen
                .grid()
                .has_same_cells(
                    status
                        .active_screen()
                        .grid(),
                );
            *status.active_screen_mut() = screen;
            status.record_prompt_column(drawing.cursor_x);
            changed
        });
        i32::from(changed)
    }

    /// Handles one key without retaining client references across prompt callbacks.
    pub(crate) fn handle_prompt_key(
        &self,
        client_key: ClientKey,
        key: Key,
        mouse: Option<&MouseEvent>,
    ) -> PromptKeyResult {
        let core = self.core;
        let identity = core.with_registry(|registry| {
            Some(
                registry
                    .client(client_key)?
                    .prompt()?
                    .identity(),
            )
        });
        let Some(identity) = identity else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        let mut redraw = 0;
        let result = if key.is_mouse() {
            let Some(mouse) = mouse else {
                return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
            };
            if mouse.button & mouse_button::BUTTON_MASK != mouse_button::LEFT
                || mouse.button & mouse_button::DRAG != 0
                || mouse.y != self.prompt_screen_line(client_key)
            {
                return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
            }
            let area = self.message_area(client_key);
            self.prompt_input(client_key)
                .mouse(mouse.x, area.x, area.width, &mut redraw)
        } else {
            self.prompt_input(client_key)
                .handle_key(key, &mut redraw)
        };
        let current_prompt = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client_key)?;
            if redraw != 0
                && client
                    .prompt()
                    .is_some()
            {
                client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_STATUS);
            }
            Some(
                client
                    .prompt()
                    .is_some_and(|prompt| prompt.has_identity(&identity) && prompt.is_closed()),
            )
        });
        if current_prompt == Some(true) {
            self.clear_prompt(client_key);
        }
        result
    }

    fn prompt_input(&self, client_key: ClientKey) -> PromptInput<'_, impl PromptEditor + '_> {
        PromptInput::new(self.core, move |edit: &mut dyn FnMut(&mut Prompt)| {
            self.core
                .with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(client_key)
                        && let Some(prompt) = client.prompt_mut()
                    {
                        edit(prompt);
                    }
                });
        })
    }
}

trait PromptEditor: FnMut(&mut dyn FnMut(&mut Prompt)) {}
impl<F: FnMut(&mut dyn FnMut(&mut Prompt))> PromptEditor for F {}

#[cfg(test)]
mod tests {
    use super::*;

    mod mouse_geometry {
        use super::*;
        use crate::app::server_client::{ClientFlags, test_support};

        /// Given a client and session, when status geometry changes, then hidden, top and wrapped bottom differ.
        #[test]
        fn status_rows_preserve_hidden_top_and_undersized_terminal_geometry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"mouse-status");
            let client = test_support::register_test_client_with_session(&core, b"mouse-status", session);
            let status = StatusView::new(&core);
            for (lines, at, expected) in
                [(1, -1, None), (2, 0, Some(0)), (2, 1, Some(22)), (25, 1, None), (27, 1, Some(u32::MAX - 2))]
            {
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_status_geometry(lines, at)
                });
                // When / Then
                assert_eq!(status.at_line(client), expected, "lines={lines}, at={at}");
            }
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .set_status_off(true)
            });
            assert_eq!(status.at_line(client), None, "disabled status has no line");
            let control = test_support::register_test_client_with_flags(&core, b"control", ClientFlags::CONTROL);
            assert_eq!(status.at_line(control), None, "control clients have no status line");
        }
    }

    mod prompt_callbacks {
        use super::*;
        use crate::config::options::OptionDef;
        use std::cell::Cell;
        use std::rc::Rc;

        /// A registered client whose prompt uses the inherited global options.
        fn prompt_client(core: &CoreState) -> ClientKey {
            let mut options = core
                .global_session_options()
                .borrow_mut();
            for name in [
                b"status".as_slice(),
                b"message-style",
                b"message-command-style",
                b"prompt-cursor-style",
                b"prompt-command-cursor-style",
                b"prompt-cursor-colour",
                b"prompt-command-cursor-colour",
                b"message-format",
                b"status-keys",
                b"word-separators",
            ] {
                options.set_default(core, OptionDef::find(name).unwrap());
            }
            drop(options);
            core.global_options()
                .borrow_mut()
                .set_default(core, OptionDef::find(b"extended-keys").unwrap());
            core.global_options()
                .borrow_mut()
                .set_default(core, OptionDef::find(b"prompt-history-limit").unwrap());
            let key = crate::app::server_client::test_support::register_test_client(core, b"prompt-test");
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .unwrap()
                    .forget_fd();
            });
            key
        }

        /// Given a prompt with teardown, when cleared, then teardown sees no prompt before its screen is popped.
        #[test]
        fn teardown_runs_without_a_registry_borrow_before_releasing_the_screen() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = prompt_client(&core);
            let cleanup = core.cleanup_token();
            let called = Rc::new(Cell::new(false));
            let observed = Rc::clone(&called);
            core.status_line()
                .set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Input: "),
                        input: None,
                        flags: PromptFlags::empty(),
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CLOSE),
                    Some(Box::new(move || {
                        let core = cleanup
                            .upgrade()
                            .unwrap();
                        core.with_registry_mut(|registry| {
                            let client = registry
                                .client_mut(client)
                                .unwrap();
                            assert!(
                                client
                                    .prompt()
                                    .is_none(),
                                "prompt must be removed before teardown"
                            );
                            assert!(
                                !client
                                    .status_line()
                                    .is_base_screen_active(),
                                "screen remains pushed during teardown"
                            );
                        });
                        observed.set(true);
                    })),
                );

            // When
            core.status_line()
                .clear_prompt(client);
            core.status_line()
                .clear_prompt(client);

            // Then
            assert!(called.get(), "prompt teardown was skipped");
            core.with_registry(|registry| {
                let client = registry
                    .client(client)
                    .unwrap();
                assert!(
                    client
                        .prompt()
                        .is_none(),
                    "cleared prompt must stay absent"
                );
                assert!(
                    client
                        .status_line()
                        .is_base_screen_active(),
                    "clearing twice must pop only once"
                );
                assert!(
                    !client
                        .tty()
                        .flags()
                        .intersects(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
                );
            });
        }

        /// Given a registered client, when its prompt calls back, then input bytes and cancellation stay distinct.
        #[test]
        fn callbacks_preserve_raw_empty_and_cancelled_input_without_a_registry_borrow() {
            for input in [Some(b"\xffx".as_slice()), Some(b""), None] {
                // Given
                let core = crate::app::core::test_support::test_core();
                let client = prompt_client(&core);
                let expected = input.map(Vec::from);
                let called = Rc::new(Cell::new(false));
                let observed = Rc::clone(&called);
                core.status_line()
                    .set_prompt(
                        client,
                        StatusPromptSpec {
                            target: None,
                            message: Some(c"Input: "),
                            input: None,
                            flags: PromptFlags::empty(),
                            kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                        },
                        Box::new(move |core, owner, text, key| {
                            assert_eq!(owner, Some(client), "prompt owner changed");
                            assert!(core.with_registry_mut(|registry| {
                                registry
                                    .client_mut(client)
                                    .is_some()
                            }));
                            assert_eq!(text, expected.as_deref(), "prompt input changed");
                            assert!(key == PromptKeyResult::PROMPT_KEY_CLOSE);
                            observed.set(true);
                            PromptResult::PROMPT_CLOSE
                        }),
                        None,
                    );
                let initial = std::ffi::CString::new(input.unwrap_or_default()).unwrap();
                core.status_line()
                    .update_prompt(client, Some(c"Input: "), Some(&initial));

                // When
                let key = Key::from_char(if input.is_some() { '\r' } else { '\u{1b}' });
                let result = core
                    .status_line()
                    .handle_prompt_key(client, key, None);

                // Then
                assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                assert!(called.get(), "registered client callback was skipped");
            }
        }

        /// Given a retained prompt callback, when its client is removed, then it closes without calling user code.
        #[test]
        fn a_removed_client_closes_without_calling_the_input_callback() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = prompt_client(&core);
            core.status_line()
                .set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Input: "),
                        input: None,
                        flags: PromptFlags::empty(),
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    Box::new(|_, _, _, _| panic!("removed client reached user callback")),
                    None,
                );
            let (mut prompt, removed) = core.with_registry_mut(|registry| {
                let owner = registry
                    .client_mut(client)
                    .unwrap();
                let prompt = owner
                    .take_prompt()
                    .unwrap();
                assert!(registry.detach_client(client));
                assert_eq!(registry.unpin_client(client), Ok(0));
                (
                    prompt,
                    registry
                        .remove_client(client)
                        .expect("unpinned client"),
                )
            });
            drop(removed);

            // When
            let result = PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt))
                .handle_key(Key::from_char('\r'), &mut 0);

            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
        }

        /// Given an oddly sized tty with unrelated flags, when a prompt opens and closes,
        /// then geometry and flags survive.
        #[test]
        fn prompt_screen_uses_tty_width_without_clearing_unrelated_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = prompt_client(&core);
            core.with_registry_mut(|registry| {
                let owner = registry
                    .client_mut(client)
                    .unwrap();
                let tty = owner.tty_mut();
                tty.set_size(
                    crate::geometry::Size {
                        width: 37,
                        height: 9,
                    },
                    tty.cell_pixels(),
                );
                tty.insert_flags(TtyFlags::BLOCK);
            });

            // When
            core.status_line()
                .set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Input: "),
                        input: None,
                        flags: PromptFlags::empty(),
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CLOSE),
                    None,
                );

            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(client)
                    .unwrap();
                let screen = client
                    .status_line()
                    .active_screen();
                assert_eq!(
                    screen
                        .grid()
                        .width(),
                    37
                );
                assert!(
                    client
                        .tty()
                        .flags()
                        .contains(TtyFlags::BLOCK | TtyFlags::FREEZE)
                );
            });
            core.status_line()
                .clear_prompt(client);
            core.with_registry(|registry| {
                let client = registry
                    .client(client)
                    .unwrap();
                assert_eq!(
                    client
                        .tty()
                        .flags(),
                    TtyFlags::BLOCK
                );
            });
        }
    }
}
