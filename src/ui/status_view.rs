use super::status::*;
use crate::app::core::CoreState;
use crate::app::server_client::server_client_clear_overlay;
use crate::command::cmd::CmdFlow;
use crate::command::cmd_queue::QueueItemBatch;
use crate::config::options::{OptionOwner, number as option_number};
use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::mux::model::ClientKey;
use crate::mux::model::SessionKey;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
use crate::terminal::style::style_apply;
use crate::terminal::tty::TtyFlags;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::prompt::{
    Prompt, PromptCallbacks, PromptInput, PromptInputCallback, PromptOptions, prompt_closed, prompt_create,
    prompt_update_input,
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

    /// Expands status formats while the live status remains available, then commits the detached drawing.
    pub(crate) fn redraw(&self, key: ClientKey) -> i32 {
        let core = self.core;
        crate::log_debug!("status_redraw enter");
        let (width, height, session, force_format) = core.with_registry(|registry| {
            let client = registry
                .client(key)
                .expect("status client");
            if !ptr::eq(
                client
                    .status
                    .active_screen(),
                &client
                    .status
                    .screen,
            ) {
                crate::fatalx!("not the active screen");
            }
            (
                client
                    .tty
                    .width,
                client
                    .tty
                    .height,
                client.session_key(),
                client
                    .flags
                    .contains(crate::app::server_client::ClientFlags::STATUS_FORCE),
            )
        });
        let lines = self.line_size(key);
        if height == 0 || lines == 0 {
            return 1;
        }
        let owner = OptionOwner::Session(session.expect("status client session"));
        let flags = FORMAT_STATUS | if force_format { FORMAT_FORCE } else { 0 };
        let mut tree = FormatTree::new(core, Some(key), None, FORMAT_NONE, flags);
        tree.defaults(Some(key), None, None, None);
        let mut cell = Cell::default();
        style_apply(&mut cell, core.options(owner), b"status-style", Some(&mut tree));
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
                &mut registry
                    .client_mut(key)
                    .expect("status client")
                    .status,
            )
        });
        let grid = status
            .screen
            .grid();
        let resized = grid.width != width || grid.height != lines;
        let force = cell != status.style || resized;
        status.style = cell;
        if resized {
            status
                .screen
                .resize(width, lines, false);
        }
        let mut changed = resized;
        let mut writer = ScreenWriter::start(core, &mut status.screen);
        if let Some(formats) = formats {
            for (row, expanded) in formats
                .into_iter()
                .enumerate()
            {
                writer.cursor_move(Some(0), Some(row as u32), false);
                let entry = &mut status.entries[row];
                let redraw = expanded
                    .as_ref()
                    .is_some_and(|expanded| {
                        force
                            || entry
                                .expanded
                                .as_ref()
                                != Some(expanded)
                    });
                if expanded.is_none() || redraw {
                    for _ in 0..width {
                        writer.put_char(&cell, b' ');
                    }
                }
                if redraw {
                    changed = true;
                    writer.cursor_move(Some(0), Some(row as u32), false);
                    entry
                        .ranges
                        .clear();
                    format_draw(
                        &mut writer,
                        &cell,
                        width,
                        expanded
                            .as_ref()
                            .expect("status format"),
                        Some(&mut entry.ranges),
                        false,
                    );
                    entry.expanded = expanded;
                }
            }
        } else {
            for _ in 0..width as usize * lines as usize {
                writer.put_char(&cell, b' ');
            }
        }
        writer.finish();
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .expect("status client")
                .status = status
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
            (
                client
                    .tty
                    .width,
                client
                    .tty
                    .height,
                client.session_key(),
            )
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
        style_apply(&mut cell, core.options(owner), b"message-style", Some(&mut tree));
        core.with_registry(|registry| {
            let client = registry
                .client(key)
                .expect("message client");
            let message = client
                .message_string
                .as_ref()
                .expect("status message redraw without a message");
            if client.message_ignore_styles {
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
                &registry
                    .client(key)
                    .expect("message client")
                    .status
                    .screen,
                0,
                0,
                width,
                lines,
            )
        });
        writer.cursor_move(Some(area.x), Some(row), false);
        format_draw(&mut writer, &cell, area.width, &expanded, None, false);
        writer.finish();
        let changed = core.with_registry_mut(|registry| {
            let status = &mut registry
                .client_mut(key)
                .expect("message client")
                .status;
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
                    DeadlineKind::ClientStatus => client.status_deadline_order,
                    DeadlineKind::ClientMessage => client.message_deadline_order,
                    _ => panic!("unexpected status deadline kind: {kind:?}"),
                }
                .expect("client missing status deadline order")
            });
        self.core
            .try_arm(self.deadline_owner(client_key), kind, order, Instant::now() + after)
            .unwrap_or_else(|_| crate::fatalx!("status deadline registration failed"));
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
                    .message_string
                    .is_none()
                    && client
                        .prompt
                        .is_none()
                {
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
                }
                Some((session, client.status_deadline_order, ptr::from_ref(client) as usize))
            });
        let Some((session, order, address)) = state else { return };
        let interval = option_number(self.core, OptionOwner::Session(session), b"status-interval");
        if interval != 0 {
            self.core
                .try_arm(
                    self.deadline_owner(client_key),
                    DeadlineKind::ClientStatus,
                    order.expect("client missing status deadline order"),
                    Instant::now() + Duration::from_secs(interval as u64),
                )
                .unwrap_or_else(|_| crate::fatalx!("status deadline registration failed"));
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
                        .tty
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
                    .flags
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
                            .statuslines
                    })
                };
                (
                    session,
                    client
                        .tty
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

    pub(crate) fn at_line(&self, key: ClientKey) -> i32 {
        self.core
            .with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("status client");
                if client
                    .flags
                    .intersects(
                        crate::app::server_client::ClientFlags::STATUS_OFF
                            | crate::app::server_client::ClientFlags::CONTROL,
                    )
                {
                    return -1;
                }
                let session = registry
                    .client_session(key)
                    .expect("status session");
                if session.statusat == 1 {
                    status_bottom_line(
                        client
                            .tty
                            .height,
                        session.statuslines,
                    )
                } else {
                    session.statusat
                }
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
        server_client_clear_overlay(core, client_key);
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(client_key) {
                status_message_clear(client);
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
            client
                .status
                .push_screen(
                    core,
                    client
                        .tty
                        .width,
                    lines,
                );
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
        let prompt = prompt_create(core, options);
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("client disappeared while installing its prompt");
            client.prompt = Some(prompt);
            if !flags & PROMPT_INCREMENTAL != 0 && !flags & PROMPT_NOFREEZE != 0 {
                client
                    .tty
                    .flags |= TtyFlags::FREEZE;
            }
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
        });
        self.prompt_input(client_key)
            .incremental_start();
        if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 {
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
                    .and_then(|client| {
                        client
                            .prompt
                            .take()
                    })
            });
        let Some(prompt) = prompt else { return };
        drop(prompt);
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(client_key) else {
                    return;
                };
                client
                    .tty
                    .flags
                    .remove(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
                client
                    .status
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
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
                }
            });
    }

    /// Draws an immutable projection without hiding the live prompt from format callbacks.
    pub(crate) fn redraw_prompt(&self, client_key: ClientKey) -> i32 {
        let core = self.core;
        let state = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let (width, height) = (
                client
                    .tty
                    .width,
                client
                    .tty
                    .height,
            );
            if width == 0 || height == 0 {
                return None;
            }
            Some((
                width,
                client
                    .prompt
                    .as_deref()?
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
                &client
                    .status
                    .screen,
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
        let changed = core.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(client_key) else {
                return false;
            };
            let status = &mut client.status;
            let changed = !screen
                .grid()
                .has_same_cells(
                    status
                        .active_screen()
                        .grid(),
                );
            *status.active_screen_mut() = screen;
            status.prompt_cx = drawing.cursor_x;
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
            if mouse.button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
                || mouse.button & MOUSE_MASK_DRAG as u32 != 0
                || mouse.button & MOUSE_MASK_BUTTONS as u32 == 3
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
                    .prompt
                    .is_some()
            {
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
            }
            Some(
                client
                    .prompt()
                    .is_some_and(|prompt| prompt.has_identity(&identity) && prompt_closed(prompt)),
            )
        });
        if current_prompt == Some(true) {
            self.clear_prompt(client_key);
        }
        result
    }

    fn prompt_input(
        &self,
        client_key: ClientKey,
    ) -> PromptInput<'_, impl FnMut(&mut dyn FnMut(&mut Prompt)) + '_> {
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

#[cfg(test)]
mod tests {
    use super::*;

    mod prompt_callbacks {
        use super::*;
        use crate::app::server_client::Client;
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
            let mut client = Box::new(Client::empty());
            client.fd = -1;
            core.with_registry_mut(|registry| {
                let key = registry
                    .try_insert_client(client)
                    .ok()
                    .expect("test client registry");
                registry
                    .client_mut(key)
                    .unwrap()
                    .model_key = Some(key);
                key
            })
        }

        /// Given a registered client, when its prompt calls back, then input bytes and cancellation stay distinct.
        #[test]
        fn callbacks_preserve_raw_empty_and_cancelled_input_without_a_registry_borrow() {
            for input in [Some(b"\xffx".as_slice()), Some(b""), None] {
                // Given
                let core = crate::app::core::test_core();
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
                            flags: 0,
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
                            assert_eq!(key.0, PromptKeyResult::PROMPT_KEY_CLOSE.0);
                            observed.set(true);
                            PromptResult::PROMPT_CLOSE
                        }),
                        None,
                    );
                let mut callback = core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(client)
                        .unwrap();
                    let prompt = client
                        .prompt_mut()
                        .unwrap();
                    prompt
                        .callbacks
                        .input
                        .take()
                        .unwrap()
                });

                // When
                let result = callback(&core, input, PromptKeyResult::PROMPT_KEY_CLOSE);

                // Then
                assert_eq!(result.0, PromptResult::PROMPT_CLOSE.0);
                assert!(called.get(), "registered client callback was skipped");
            }
        }

        /// Given a retained prompt callback, when its client is removed, then it closes without calling user code.
        #[test]
        fn a_removed_client_closes_without_calling_the_input_callback() {
            // Given
            let core = crate::app::core::test_core();
            let client = prompt_client(&core);
            core.status_line()
                .set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Input: "),
                        input: None,
                        flags: 0,
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    Box::new(|_, _, _, _| panic!("removed client reached user callback")),
                    None,
                );
            let (mut callback, removed) = core.with_registry_mut(|registry| {
                let owner = registry
                    .client_mut(client)
                    .unwrap();
                let prompt = owner
                    .prompt_mut()
                    .unwrap();
                let callback = prompt
                    .callbacks
                    .input
                    .take()
                    .unwrap();
                assert!(registry.detach_client(client));
                assert_eq!(registry.unpin_client(client), Ok(0));
                (
                    callback,
                    registry
                        .remove_client(client)
                        .expect("unpinned client"),
                )
            });
            drop(removed);

            // When
            let result = callback(&core, Some(b"ignored"), PromptKeyResult::PROMPT_KEY_CLOSE);

            // Then
            assert_eq!(result.0, PromptResult::PROMPT_CLOSE.0);
        }
    }
}
