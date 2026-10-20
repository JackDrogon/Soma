use crate::config::options::OptionOwner;
use crate::emulator::screen::Screen;
use crate::emulator::screen_write::ScreenWriter;
use crate::format::format_draw;
use crate::format::style_options::apply_style;
use crate::format::{FormatDrawInputs, FormatTree};
use crate::format::{FormatFlags, FormatTag};
use crate::kernel::cell::Cell;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::colour::Colour;
use crate::kernel::error::bytes::build_bytes;
use crate::kernel::geometry::{Point, Size};
use crate::kernel::key::Key;
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::kernel::mouse::{MouseEvent, mouse_button};
use crate::kernel::style::{Align, Style};
use crate::kernel::style_line::StyleLine;
use crate::runtime::{DeadlineKind, DeadlineOwner};
use crate::tty::TtyFlags;
use crate::ui::UiBorrow;
use crate::ui::prompt::{
    Prompt, PromptContinuation, PromptDrawContext, PromptFire, PromptFlags, PromptIdentity, PromptInput,
    PromptKeyAction, PromptKeyResult, options::PromptOptions, prompt_update_input,
};
use crate::ui::status::prompt_spec::StatusPromptSpec;
use std::ffi::CStr;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

/// Status deadlines, message geometry and prompt orchestration over live presentation inputs.
/// Clients own the screens and prompts; this view keeps only identities across format and input callbacks.
#[derive(Clone, Copy)]
pub struct StatusView<'a> {
    ui: UiBorrow<'a>,
}

/// Whether `StatusView::set_prompt` requires the caller to queue automatic acceptance.
/// C queues it last in `status_prompt_set()`; ui leaves that queue append to its command caller.
#[must_use = "a SINGLE|ACCEPT prompt needs its automatic acceptance queued by the caller"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptAutoAccept {
    /// Queue synthetic acceptance now, after the owner is installed and incremental input has run.
    Queue,
    /// No automatic acceptance, including when the client disappeared before installation.
    Skip,
}

/// Horizontal message/prompt area in terminal columns, bounded by the terminal width.
/// Geometry extracted from `status_message_area()`; the half-open area starts at `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MessageArea {
    x: u32,
    width: u32,
}

impl MessageArea {
    /// Applies absolute or percentage style width, then alignment within the terminal.
    /// Port of `status_message_area()`'s geometry; zero or oversized widths fall back to full width.
    /// Percentage arithmetic retains unsigned wrapping and rounds down before alignment.
    fn new(tty_width: u32, style: Option<&Style>) -> Self {
        let mut width = match style {
            Some(style) => match style.width {
                // Both tty width and a percentage are external u32 values, as in C.
                Some(width) if style.width_percentage => tty_width.wrapping_mul(width) / 100,
                Some(width) => width,
                None => tty_width,
            },
            None => tty_width,
        };
        if width == 0 || width > tty_width {
            width = tty_width;
        }
        let x = match style.map(|style| style.align) {
            Some(Align::Centre | Align::AbsoluteCentre) => (tty_width - width) / 2,
            Some(Align::Right) => tty_width - width,
            _ => 0,
        };
        Self {
            x,
            width,
        }
    }
}

/// Computes the bottom status area's first terminal row with tmux's unsigned subtraction.
/// An undersized terminal may wrap the result; callers interpret the all-ones row as absent where needed.
fn status_bottom_line(height: u32, lines: u32) -> u32 {
    // A terminal size reply may report fewer rows than the configured status lines.
    height.wrapping_sub(lines)
}

/// Doubles literal hashes so format drawing cannot interpret style markers in message content.
/// Port of `status_message_escape()` over a byte slice; all other bytes, including NUL, are preserved.
fn status_message_escape(message: &[u8]) -> bstr::BString {
    let escaped = build_bytes(|escaped| {
        for &byte in message {
            if byte == b'#' {
                escaped.bytes(b"#");
            }
            escaped.bytes(&[byte]);
        }
    });
    bstr::BString::new(escaped)
}

impl<'a> StatusView<'a> {
    /// Borrows presentation inputs without extending any client or registry borrow.
    pub fn new(ui: UiBorrow<'a>) -> Self {
        Self {
            ui,
        }
    }

    /// Clears a displayed message and restores terminal/status state in one joint borrow.
    pub fn clear_message(&self, key: ClientKey) {
        self.ui
            .with_client_and_view_mut(key, super::status_line::clear_message);
    }

    /// Detaches the status screen and its client-owned ranges together for callback-free drawing.
    pub(super) fn take_status(&self, key: ClientKey) -> (super::StatusLine, [StyleLine; 5]) {
        self.ui
            .with_client_and_view_mut(key, |client, view| {
                let entries = client.take_status_entries();
                (view.take_status(), entries)
            })
            .expect("status client")
    }

    /// Restores the detached status screen and ranges together after the writer has finished.
    pub(super) fn restore_status(&self, key: ClientKey, status: super::StatusLine, entries: [StyleLine; 5]) {
        self.ui
            .with_client_and_view_mut(key, |client, view| {
                view.restore_status(status);
                client.restore_status_entries(entries);
            })
            .expect("status client");
    }

    /// Restarts the status interval, leaving unattached or disabled clients disarmed.
    /// Port of `status_timer_start()`; requires a registered client and immediately refreshes enabled status.
    pub fn start_timer(&self, client: ClientKey) {
        let session = self
            .ui
            .clients()
            .with_clients(|clients| {
                clients
                    .client(client)
                    .expect("status client disappeared")
                    .session_key()
            });
        self.ui
            .mux()
            .deadlines()
            .disarm(DeadlineOwner::Client(client), DeadlineKind::ClientStatus);
        if let Some(session) = session
            && self
                .ui
                .formats()
                .options(OptionOwner::Session(session))
                .number(b"status")
                != 0
        {
            self.timer_due(client);
        }
    }

    /// Restarts every client's timer after a status option change.
    /// Port of `status_timer_start_all()`; snapshots client keys before restarting them individually.
    pub fn start_all_timers(&self) {
        let clients = self
            .ui
            .clients()
            .with_clients(|clients| clients.client_keys());
        for client in clients {
            self.start_timer(client);
        }
    }

    /// Commits the session's configured status size and placement before resizing clients.
    /// Port of `status_update_cache()`; the session must exist, with zero lines represented by placement `-1`.
    pub fn update_cache(&self, key: SessionKey) {
        let owner = self
            .ui
            .mux()
            .with_registry(|registry| {
                registry
                    .session(key)
                    .expect("status session disappeared")
                    .option_owner()
            });
        let options = self
            .ui
            .formats()
            .options(owner);
        let lines = options.number(b"status") as u32;
        let position = if lines == 0 {
            -1
        } else if options.number(b"status-position") == 0 {
            0
        } else {
            1
        };
        self.ui
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .expect("status session disappeared")
                    .set_status_geometry(lines, position);
            });
    }

    /// Resolves the cached prompt column and configured terminal row without retaining a client borrow.
    /// Port of `status_prompt_cursor()`; requires a registered client with a session.
    pub fn prompt_cursor(&self, key: ClientKey) -> Point {
        let x = self
            .ui
            .with_client_view(key, |view| {
                view.status_line()
                    .prompt_column()
            })
            .expect("prompt cursor client disappeared");
        Point {
            x,
            y: self.prompt_screen_line(key),
        }
    }

    /// Expands status formats while the live status remains available, then commits the detached drawing.
    /// Port of `status_redraw()`; requires the base screen to be active and a session for visible status.
    /// Returns `1` for forced/changed drawing or zero-height/disabled status, otherwise `0`.
    /// Rebuilds changed rows' range caches; no format callback runs with status storage detached.
    pub(crate) fn redraw(&self, key: ClientKey) -> i32 {
        // Step 1: validate the active screen and sample geometry before expanding client formats.
        let ui = self.ui;
        crate::log_debug!("status_redraw enter");
        let (width, height, session, force_format) = ui
            .with_client_and_view_mut(key, |client, view| {
                if !view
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
                        .contains(ClientFlags::STATUS_FORCE),
                )
            })
            .expect("status client");
        let lines = self.line_size(key);
        if height == 0 || lines == 0 {
            return 1;
        }
        let owner = OptionOwner::Session(session.expect("status client session"));
        // Step 2: finish all expansions while callbacks can still see the live status screen.
        let (cell, formats) = self.expand_status_rows(key, owner, lines, force_format);
        // Step 3: detach only for drawing, then restore storage before publishing the changed result.
        let (mut status, mut entries) = self.take_status(key);
        let (force, changed) = self.draw_status_rows(
            (&mut status, &mut entries),
            Size {
                width,
                height: lines,
            },
            cell,
            formats,
        );
        self.restore_status(key, status, entries);
        crate::log_debug!("status_redraw exit: force={}, changed={}", i32::from(force), i32::from(changed));
        i32::from(force || changed)
    }

    /// Expansion phase of `status_redraw()`, retaining the live client screen throughout callbacks.
    /// Missing format rows remain absent; the outer `None` means the entire format option is absent.
    ///
    /// # Panics
    /// Panics if a configured colour is not a valid encoded colour.
    fn expand_status_rows(
        &self,
        key: ClientKey,
        owner: OptionOwner,
        lines: u32,
        force_format: bool,
    ) -> (Cell, Option<Vec<Option<bstr::BString>>>) {
        let ui = self.ui;
        let mut flags = FormatFlags::STATUS;
        flags.set(FormatFlags::FORCE, force_format);
        let mut tree = FormatTree::new(ui.formats(), Some(key), None, FormatTag::None, flags);
        tree.defaults(Some(key), None, None, None);
        let mut cell = Cell::default();
        apply_style(
            &mut cell,
            ui.formats()
                .options(owner),
            b"status-style",
            Some(&mut tree),
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        for (name, colour) in
            [(b"status-fg".as_slice(), &mut cell.foreground), (b"status-bg", &mut cell.background)]
        {
            let configured = Colour::try_from(
                ui.formats()
                    .options(owner)
                    .number(name) as i32,
            )
            .expect("colour options hold encoded colours");
            if !configured.is_default_or_terminal() {
                *colour = configured;
            }
        }
        let mut formats = ui
            .formats()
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
        (cell, formats)
    }

    /// Drawing phase of `status_redraw()` over detached status storage, without format callbacks.
    /// Returns `(force, changed)` separately for the existing diagnostic and preserves row/range order.
    ///
    /// # Panics
    /// The expanded rows must fit the status line's five-entry cache.
    fn draw_status_rows(
        &self,
        storage: (&mut super::StatusLine, &mut [StyleLine; 5]),
        size: Size,
        cell: Cell,
        formats: Option<Vec<Option<bstr::BString>>>,
    ) -> (bool, bool) {
        let ui = self.ui;
        let (status, entries) = storage;
        let Size {
            width,
            height: lines,
        } = size;
        // Step 1: update the detached status geometry and style before borrowing its screen.
        let (force, resized) = status.prepare_redraw(width, lines, cell);
        let mut changed = resized;
        let screen = status.base_screen_mut();
        // Step 2: draw changed rows and their ranges into the same detached storage.
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, screen);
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
                            &FormatDrawInputs {
                                style_links: ui
                                    .formats()
                                    .style_links(),
                                screen_resources: ui.screen_resources(),
                            },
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
        });
        (force, changed)
    }

    /// Expands a message before drawing it over the normal status screen.
    /// Port of `status_message_redraw()`; requires a registered session client with a current message.
    /// Returns `1` when the replacement's visible cells differ, or `0` for identical cells or a zero-size TTY.
    pub(crate) fn redraw_message(&self, key: ClientKey) -> i32 {
        // Step 1: reject empty terminals before resolving status geometry or starting format jobs.
        let ui = self.ui;
        let (width, height, session) = ui
            .clients()
            .with_clients(|clients| {
                let client = clients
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
        // Step 2: expand message content with the original literal/style policy before drawing.
        let (cell, expanded) = self.expand_message(key, owner);
        // Step 3: overlay the expanded message on base status, then compare and replace active cells.
        let mut screen = Screen::default();
        screen.init(ui.screen_resources(), width, lines, 0);
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            self.copy_base_status(key, &mut writer, width, lines, "message client");
            writer.cursor_move(Some(area.x), Some(row), false);
            format_draw(
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &mut writer,
                &cell,
                area.width,
                &expanded,
                None,
                false,
            );
            writer.finish();
        });
        let changed = ui
            .with_client_view_mut(key, |view| {
                let status = view.status_line_mut();
                let changed = !screen
                    .grid()
                    .has_same_cells(
                        status
                            .active_screen()
                            .grid(),
                    );
                *status.active_screen_mut() = screen;
                changed
            })
            .expect("message client");
        i32::from(changed)
    }

    /// Expansion phase of `status_message_redraw()`; the live message remains visible to format callbacks.
    ///
    /// # Panics
    /// Requires a registered client with a current message and valid session option owner.
    fn expand_message(&self, key: ClientKey, owner: OptionOwner) -> (Cell, bstr::BString) {
        let ui = self.ui;
        let mut tree = FormatTree::new_with_defaults(ui.formats(), None, Some(key), None, None, None);
        let mut cell = Cell::default();
        apply_style(
            &mut cell,
            ui.formats()
                .options(owner),
            b"message-style",
            Some(&mut tree),
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        ui.with_client_view(key, |view| {
            let message = view
                .message_string()
                .expect("status message redraw without a message");
            if view.message_ignore_styles() {
                let escaped = status_message_escape(message);
                tree.add(b"message", |formatted| formatted.bytes(&escaped));
            } else {
                tree.add(b"message", |formatted| formatted.bytes(message));
            }
        })
        .expect("message client");
        tree.add(b"command_prompt", |formatted| formatted.bytes(b"0"));
        let message_format = ui
            .formats()
            .options(owner)
            .string(b"message-format");
        let expanded = tree.expand_time(&message_format);
        drop(tree);
        (cell, expanded)
    }

    /// Shared base-copy phase of message/prompt redraw, under a short read-only client borrow.
    ///
    /// # Panics
    /// Panics if the drawing client has disappeared.
    fn copy_base_status(
        &self,
        key: ClientKey,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        lines: u32,
        missing_client: &str,
    ) {
        self.ui
            .with_client_view(key, |view| {
                writer.fast_copy(
                    view.status_line()
                        .base_screen(),
                    0,
                    0,
                    width,
                    lines,
                );
            })
            .expect(missing_client);
    }

    /// Identifies the client-owned status and message deadlines.
    pub(super) fn deadline_owner(&self, client: ClientKey) -> DeadlineOwner {
        DeadlineOwner::Client(client)
    }

    /// Arms the existing deadline rank after releasing the client borrow.
    /// Requires a registered client with an initialized status/message rank; other deadline kinds panic.
    pub(super) fn arm_deadline(&self, client_key: ClientKey, kind: DeadlineKind, after: Duration) {
        let order = self
            .ui
            .with_client_view(client_key, |view| {
                match kind {
                    DeadlineKind::ClientStatus => view.status_deadline_order(),
                    DeadlineKind::ClientMessage => view.message_deadline_order(),
                    _ => panic!("unexpected status deadline kind: {kind:?}"),
                }
                .expect("client missing status deadline order")
            })
            .expect("status deadline client disappeared");
        self.ui
            .mux()
            .deadlines()
            .arm(self.deadline_owner(client_key), kind, order, Instant::now() + after);
    }

    /// Marks status dirty and schedules the next interval in the original order.
    /// Port of `status_timer_callback()`; requires a registered client, but does nothing without a session.
    /// Message/prompt owners suppress the redraw request; a nonzero interval still rearms the timer.
    pub(super) fn timer_due(&self, client_key: ClientKey) {
        let state = self
            .ui
            .with_client_and_view_mut(client_key, |client, view| {
                let session = client.session_key()?;
                if view
                    .message_string()
                    .is_none()
                    && view
                        .prompt()
                        .is_none()
                {
                    client.request_redraw_of(ClientFlags::REDRAW_STATUS);
                }
                Some((session, view.status_deadline_order(), ptr::from_ref(client) as usize))
            })
            .expect("status timer client disappeared");
        let Some((session, order, address)) = state else { return };
        let interval = self
            .ui
            .formats()
            .options(OptionOwner::Session(session))
            .number(b"status-interval");
        if interval != 0 {
            self.ui
                .mux()
                .deadlines()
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
    /// Port of `status_message_area()`; requires a registered client with a session and reads its message style.
    pub(super) fn message_area(&self, key: ClientKey) -> MessageArea {
        let (width, session) = self
            .ui
            .clients()
            .with_clients(|clients| {
                let client = clients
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
            .ui
            .formats()
            .options(OptionOwner::Session(session))
            .style(
                b"message-style",
                self.ui
                    .formats()
                    .style_links(),
                |text| text,
            );
        MessageArea::new(width, style.as_ref())
    }

    /// Snapshots session identity, terminal height and effective status height for a registered client.
    /// Status-off/control clients use zero lines; clients without sessions inherit the global status option.
    fn prompt_dimensions(&self, key: ClientKey) -> (Option<SessionKey>, u32, u32) {
        let (session, height, lines) = self
            .ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(key)
                    .expect("prompt client disappeared");
                let session = client.session_key();
                let lines = if client
                    .flags()
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    Some(0)
                } else {
                    session.map(|session| {
                        models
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
            None => self
                .ui
                .formats()
                .options(OptionOwner::GlobalSession)
                .number(b"status") as u32,
        };
        (session, height, lines)
    }

    /// Resolves `status_line_size()`: zero for hidden/control status, otherwise cached or global status height.
    pub fn line_size(&self, key: ClientKey) -> u32 {
        self.prompt_dimensions(key)
            .2
    }

    /// Resolves the first terminal status row for a registered client and session.
    /// Port of `status_at_line()`; returns `None` for status-off/control clients or the all-ones absent row.
    /// Other wrapped bottom rows from an undersized terminal remain valid values.
    pub fn at_line(&self, key: ClientKey) -> Option<u32> {
        self.ui
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = clients
                    .client(key)
                    .expect("status client");
                if client
                    .flags()
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    return None;
                }
                let session = clients
                    .client_session(models, key)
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

    /// Clamps `message-line` to the status area; zero lines use row zero without needing a session.
    /// Visible status requires a session. Geometry portion of `status_prompt_line_at()`.
    fn configured_prompt_line(&self, session: Option<SessionKey>, lines: u32) -> u32 {
        if lines == 0 {
            return 0;
        }
        let session = session.expect("visible prompt client has a session");
        let line = self
            .ui
            .formats()
            .options(OptionOwner::Session(session))
            .number(b"message-line") as u32;
        line.min(lines - 1)
    }

    /// Returns the configured prompt row, clamped to this client's status area.
    /// Port of `status_prompt_line_at()`; a visible status area requires a session.
    pub(super) fn prompt_line_at(&self, key: ClientKey) -> u32 {
        let (session, _, lines) = self.prompt_dimensions(key);
        self.configured_prompt_line(session, lines)
    }

    /// Converts the prompt's status-area row into a terminal row.
    /// Port of `status_prompt_screen_line()`; requires a session and uses the last row when status is too tall.
    /// A zero-height terminal retains the upstream off-screen `u32::MAX` result.
    pub(super) fn prompt_screen_line(&self, key: ClientKey) -> u32 {
        let (session, height, lines) = self.prompt_dimensions(key);
        let line = self.configured_prompt_line(session, lines);
        let session = session.expect("prompt cursor client has a session");
        if self
            .ui
            .formats()
            .options(OptionOwner::Session(session))
            .number(b"status-position")
            == 0
        {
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
    /// Port of `status_prompt_set()`: clears message and old prompt before pushing the new screen.
    /// Transfers callbacks to the prompt, initializes incremental input, and reports whether immediate
    /// single acceptance must be queued by the caller.
    /// If cleanup removes the client, runs `on_free` without installing; callbacks may reenter or replace owners.
    pub fn set_prompt(
        &self,
        client_key: ClientKey,
        spec: StatusPromptSpec<'_>,
        continuation: PromptContinuation,
        waiting_item: Option<crate::kernel::queue_item::QueueItemId>,
    ) -> (PromptAutoAccept, Option<PromptFire>) {
        let ui = self.ui;
        let clients = ui.clients();
        // Step 1: clear old owners outside client borrows and recheck survival after their callbacks.
        let flags = spec.flags;
        if !clients.with_clients(|clients| {
            clients
                .client(client_key)
                .is_some()
        }) {
            if let Some(item) = waiting_item {
                clients
                    .queue()
                    .continue_item(item);
            }
            continuation.release(clients.pins());
            return (PromptAutoAccept::Skip, None);
        }
        self.clear_message(client_key);
        self.clear_prompt(client_key);
        if !clients.with_clients(|clients| {
            clients
                .client(client_key)
                .is_some()
        }) {
            if let Some(item) = waiting_item {
                clients
                    .queue()
                    .continue_item(item);
            }
            continuation.release(clients.pins());
            return (PromptAutoAccept::Skip, None);
        }
        // Step 2: acquire the replacement screen before constructing the new prompt and callbacks.
        let lines = self.line_size(client_key);
        let session = ui
            .with_client_and_view_mut(client_key, |client, view| {
                let width = client
                    .tty()
                    .size()
                    .width;
                view.status_line_mut()
                    .push_screen(ui, width, lines);
                client.session_key()
            })
            .expect("prompt client disappeared");
        let prompt = self.create_prompt(client_key, spec, session, continuation, waiting_item);
        // Step 3: publish the owner before incremental input or deferred automatic acceptance can run.
        ui.with_client_and_view_mut(client_key, |client, view| {
            view.install_prompt(prompt);
            if !flags.intersects(PromptFlags::INCREMENTAL | PromptFlags::NO_FREEZE) {
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::FREEZE);
            }
            client.request_redraw_of(ClientFlags::REDRAW_STATUS);
        })
        .expect("client disappeared while installing its prompt");
        let fire = self
            .prompt_input(client_key)
            .incremental_start();
        if flags.contains(PromptFlags::SINGLE | PromptFlags::ACCEPT) {
            (PromptAutoAccept::Queue, fire)
        } else {
            (PromptAutoAccept::Skip, fire)
        }
    }

    /// Owner-construction phase of `status_prompt_set()`, after the replacement screen is pushed.
    /// Takes callback ownership and captures only client identity; input rechecks registration before routing.
    fn create_prompt(
        &self,
        client_key: ClientKey,
        spec: StatusPromptSpec<'_>,
        session: Option<SessionKey>,
        continuation: PromptContinuation,
        waiting_item: Option<crate::kernel::queue_item::QueueItemId>,
    ) -> Box<Prompt> {
        let ui = self.ui;
        let StatusPromptSpec {
            target,
            message,
            input,
            flags,
            kind: prompt_kind,
        } = spec;
        let owner = match session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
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
            continuation: Some(continuation),
            waiting_item,
            client: crate::ui::prompt::continuation::PromptClient::Status(client_key),
            ..PromptOptions::from_options(ui.formats(), owner)
        };
        Prompt::new(ui.prompt(), options)
    }

    /// Runs prompt teardown before reacquiring the client to release its screen reference.
    /// Port of `status_prompt_clear()`; missing clients/prompts do nothing. Teardown may reenter or remove the client.
    /// Surviving clients unfreeze TTY output, restore cursor policy, and request a full redraw before popping.
    pub fn clear_prompt(&self, client_key: ClientKey) {
        // Step 1: detach the prompt and end the client borrow before its free callback can re-enter.
        let prompt = self
            .ui
            .with_client_view_mut(client_key, |view| view.take_prompt())
            .flatten();
        let Some(prompt) = prompt else { return };
        // Step 2: teardown may remove the client; surviving clients restore terminal and status state.
        prompt
            .free()
            .release(
                self.ui
                    .clients()
                    .queue(),
                self.ui
                    .clients()
                    .pins(),
                self.ui
                    .panes(),
            );
        self.ui
            .with_client_and_view_mut(client_key, |client, view| {
                client
                    .tty_mut()
                    .remove_flags(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
                client.request_redraw_of(ClientFlags::ALL_REDRAW);
                view.status_line_mut()
                    .pop_screen();
            });
    }

    /// Expands input without a client borrow, then updates the current prompt.
    /// Port of `status_prompt_update()`; absent clients/prompts do nothing and absent text means empty bytes.
    /// Format callbacks may replace the prompt; commits to the then-current prompt and requests status redraw.
    pub fn update_prompt(&self, client_key: ClientKey, message: Option<&CStr>, input: Option<&CStr>) {
        let target = self
            .ui
            .with_client_view_mut(client_key, |view| {
                let prompt = view.prompt_mut()?;
                let target = prompt.update_target();
                prompt.set_message(message.map_or(b"".as_slice(), CStr::to_bytes));
                Some(target)
            })
            .flatten();
        let Some((target, no_format)) = target else { return };
        let input = prompt_update_input(
            self.ui
                .formats(),
            &target,
            no_format,
            input.map_or(b"".as_slice(), CStr::to_bytes),
        );
        self.ui
            .with_client_and_view_mut(client_key, |client, view| {
                let Some(prompt) = view.prompt_mut() else { return };
                prompt.update_input(
                    self.ui
                        .formats()
                        .widths(),
                    &input,
                );
                client.request_redraw_of(ClientFlags::REDRAW_STATUS);
            });
    }

    /// Draws an immutable projection without hiding the live prompt from format callbacks.
    /// Port of `status_prompt_redraw()`; copies base status before drawing and records the resulting cursor column.
    /// Returns `1` for changed visible cells, or `0` for absent prompt/client, zero-size TTY, or unchanged cells.
    pub(crate) fn redraw_prompt(&self, client_key: ClientKey) -> i32 {
        // Step 1: capture an immutable prompt projection while leaving the live owner available to formats.
        let ui = self.ui;
        let state = ui
            .with_client_and_view_mut(client_key, |client, view| {
                let Size {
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
                    view.prompt()?
                        .drawing(
                            ui.formats()
                                .widths(),
                        ),
                ))
            })
            .flatten();
        let Some((width, prompt)) = state else { return 0 };
        let lines = self
            .line_size(client_key)
            .max(1);
        let mut screen = Screen::default();
        screen.init(ui.screen_resources(), width, lines, 0);
        let prompt_line = self
            .prompt_line_at(client_key)
            .min(lines - 1);
        let area = self.message_area(client_key);
        // Step 2: copy base status before preparing and drawing the prompt in its bounded message area.
        let cursor_x = ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            self.copy_base_status(client_key, &mut writer, width, lines, "prompt redraw client disappeared");
            let mut drawing = PromptDrawContext {
                cursor_x: 0,
                area_x: area.x,
                area_width: area.width,
                prompt_line,
            };
            let prepared = prompt.prepare(
                ui.formats(),
                ui.formats()
                    .widths(),
                &drawing,
            );
            prompt.draw(
                &FormatDrawInputs {
                    style_links: ui
                        .formats()
                        .style_links(),
                    screen_resources: ui.screen_resources(),
                },
                &mut writer,
                &mut drawing,
                prepared,
            );
            writer.finish();
            drawing.cursor_x
        });
        // Step 3: commit cells and cursor column only after all drawing callbacks and writer effects end.
        let changed = ui
            .with_client_view_mut(client_key, |view| {
                let status = view.status_line_mut();
                let changed = !screen
                    .grid()
                    .has_same_cells(
                        status
                            .active_screen()
                            .grid(),
                    );
                *status.active_screen_mut() = screen;
                status.record_prompt_column(cursor_x);
                changed
            })
            .unwrap_or(false);
        i32::from(changed)
    }

    /// Handles one key without retaining client references across prompt callbacks.
    /// Port of `status_prompt_key()`; missing prompts and ineligible mouse events return not-handled.
    /// Requests redraw after edits and clears only the same prompt identity if callbacks have closed it.
    pub fn handle_prompt_key(
        &self,
        client_key: ClientKey,
        key: Key,
        mouse: Option<&MouseEvent>,
    ) -> (Option<std::rc::Rc<PromptIdentity>>, PromptKeyAction, i32) {
        let ui = self.ui;
        let identity = ui
            .with_client_view(client_key, |view| {
                Some(
                    view.prompt()?
                        .identity(),
                )
            })
            .flatten();
        let Some(identity) = identity else {
            return (None, PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED), 0);
        };
        let mut redraw = 0;
        let result = if key.is_mouse() {
            let Some(mouse) = mouse else {
                return (None, PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED), 0);
            };
            if mouse.button & mouse_button::BUTTON_MASK != mouse_button::LEFT
                || mouse.button & mouse_button::DRAG != 0
                || mouse.y != self.prompt_screen_line(client_key)
            {
                return (None, PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED), 0);
            }
            let area = self.message_area(client_key);
            PromptKeyAction::Finished(
                self.prompt_input(client_key)
                    .mouse(mouse.x, area.x, area.width, &mut redraw),
            )
        } else {
            self.prompt_input(client_key)
                .handle_key(key, &mut redraw)
        };
        (Some(identity), result, redraw)
    }

    /// Completes owner redraw and closure only after command delivery has finished.
    pub fn finish_prompt_key(
        &self,
        client_key: ClientKey,
        identity: Option<std::rc::Rc<PromptIdentity>>,
        result: PromptKeyResult,
        redraw: i32,
    ) -> PromptKeyResult {
        let Some(identity) = identity else { return result };
        let ui = self.ui;
        let current_prompt = ui.with_client_and_view_mut(client_key, |client, view| {
            if redraw != 0
                && view
                    .prompt()
                    .is_some()
            {
                client.request_redraw_of(ClientFlags::REDRAW_STATUS);
            }
            view.prompt()
                .is_some_and(|prompt| prompt.has_identity(&identity) && prompt.is_closed())
        });
        if current_prompt == Some(true) {
            self.clear_prompt(client_key);
        }
        result
    }

    /// Creates an input adapter that reacquires the current prompt for each short edit.
    /// Missing clients/prompts skip the edit; no registry borrow survives into an input callback.
    pub fn prompt_input(&self, client_key: ClientKey) -> PromptInput<'_, impl PromptEditor + '_> {
        PromptInput::new(
            self.ui
                .prompt(),
            move |edit: &mut dyn FnMut(&mut Prompt)| {
                self.ui
                    .with_client_view_mut(client_key, |view| {
                        if let Some(prompt) = view.prompt_mut() {
                            edit(prompt);
                        }
                    });
            },
        )
    }
}

/// Owner-access closure for at most one synchronous edit of the current client prompt.
/// The closure must finish the prompt borrow before returning so input callbacks can reenter safely.
pub trait PromptEditor: FnMut(&mut dyn FnMut(&mut Prompt)) {}
impl<F: FnMut(&mut dyn FnMut(&mut Prompt))> PromptEditor for F {}

#[cfg(test)]
mod tests {
    mod status_storage {
        use super::super::StatusView;
        use crate::client::test_support::register_test_client;
        use crate::emulator::test_support::screen_write::ScreenOptions;
        use crate::kernel::style::{RangeType, StyleRange};
        use bstr::BString;

        #[test]
        fn status_drawing_detaches_ranges_with_the_screen_and_restores_the_same_cache() {
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let clients = core.client_borrow();
            let key = register_test_client(core, b"status-storage");
            let view = StatusView::new(ui);
            let text = BString::from(b"status\xff");
            let address = text.as_ptr();
            ui.with_client_view_mut(key, |view| {
                view.status_line_mut()
                    .base_screen_mut()
                    .init(ui.screen_resources(), 8, 1, 0);
            })
            .unwrap();
            let (status, mut entries) = view.take_status(key);
            entries[0].cache_expanded(Some(text));
            entries[0]
                .ranges_mut()
                .push(StyleRange {
                    range_type: RangeType::Window,
                    range_argument: 3,
                    start: 1,
                    end: 4,
                    ..StyleRange::default()
                });
            view.restore_status(key, status, entries);
            let selected = clients.with_clients(|clients| {
                clients
                    .client(key)
                    .unwrap()
                    .status_range(1, 0)
                    .unwrap()
            });
            let (status, mut entries) = view.take_status(key);
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert_eq!(client.status_range(1, 0), None);
                assert!(
                    client
                        .status_entries()
                        .iter()
                        .all(|entry| entry
                            .expanded()
                            .is_none())
                );
            });
            assert_eq!(
                ui.with_client_view(key, |view| view
                    .status_line()
                    .is_base_screen_active()),
                Some(true)
            );
            assert_eq!(
                status
                    .base_screen()
                    .grid()
                    .width(),
                8
            );
            assert_eq!(
                entries[0]
                    .expanded()
                    .unwrap()
                    .as_ptr(),
                address
            );
            entries[0]
                .ranges_mut()
                .push(StyleRange {
                    range_type: RangeType::User,
                    start: 4,
                    end: 6,
                    ..StyleRange::default()
                });
            view.restore_status(key, status, entries);
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                let text = client.status_entries()[0]
                    .expanded()
                    .unwrap();
                assert_eq!(text.as_ptr(), address);
                assert_eq!(client.status_range(1, 0), Some(selected));
                assert_eq!(
                    client
                        .status_range(4, 0)
                        .unwrap()
                        .range_type,
                    RangeType::User
                );
                assert_eq!(client.status_range(6, 0), None);
                assert_eq!(client.status_range(1, 5), None);
            });
            assert_eq!(
                ui.with_client_view(key, |view| view
                    .status_line()
                    .base_screen()
                    .grid()
                    .width()),
                Some(8)
            );
        }
    }

    mod message_area {
        use super::super::{Align, MessageArea, Style};
        use crate::kernel::cell::GRID_DEFAULT_CELL;

        mod message_alignment {
            use super::*;

            /// Given a large byte message, when escaped, then growth doubles only its literal hashes.
            #[test]
            fn escaping_a_large_message_keeps_nuls_and_binary_bytes() {
                // Given
                let message = b"\xff#\0".repeat(4096);
                // When
                let escaped = super::super::super::status_message_escape(&message);
                // Then
                assert_eq!(escaped, b"\xff##\0".repeat(4096), "escape growth changed bytes");
            }

            /// Given a byte message containing format markers, when escaped, then only hashes are doubled.
            #[test]
            fn escaping_preserves_non_utf8_and_literal_format_markers() {
                // Given
                let message = b"\xff#{pane_id}##";
                // When
                let escaped = super::super::super::status_message_escape(message);
                // Then
                assert_eq!(escaped, b"\xff##{pane_id}####", "escaped {escaped:?}");
            }

            /// Given a bounded message width, when aligned, then odd remaining columns stay on the right.
            #[test]
            fn alignment_keeps_the_half_open_message_area() {
                // Given
                let mut style = Style::from(GRID_DEFAULT_CELL);
                style.width = Some(20);
                for (alignment, expected_x) in
                    [(Align::Left, 0), (Align::Centre, 30), (Align::AbsoluteCentre, 30), (Align::Right, 61)]
                {
                    style.align = alignment;
                    // When
                    let area = MessageArea::new(81, Some(&style));
                    // Then
                    assert_eq!(
                        area,
                        MessageArea {
                            x: expected_x,
                            width: 20
                        },
                        "alignment {alignment:?}"
                    );
                }
            }

            /// Given a percentage width, when rounded or outside the terminal, then the existing bounds apply.
            #[test]
            fn percentages_round_down_and_invalid_widths_fill_the_terminal() {
                // Given
                let mut style = Style::from(GRID_DEFAULT_CELL);
                style.width_percentage = true;
                style.align = Align::Right;
                for (percentage, expected) in [
                    (
                        25,
                        MessageArea {
                            x: 61,
                            width: 20,
                        },
                    ),
                    (
                        0,
                        MessageArea {
                            x: 0,
                            width: 81,
                        },
                    ),
                    (
                        101,
                        MessageArea {
                            x: 0,
                            width: 81,
                        },
                    ),
                ] {
                    style.width = Some(percentage);
                    // When / Then
                    assert_eq!(MessageArea::new(81, Some(&style)), expected, "percentage {percentage}");
                }
            }
        }

        #[test]
        fn message_area_preserves_width_alignment_and_percentage() {
            let mut style = Style::from(GRID_DEFAULT_CELL);
            style.width = Some(20);
            style.align = Align::Centre;
            assert_eq!(
                MessageArea::new(80, Some(&style)),
                MessageArea {
                    x: 30,
                    width: 20
                }
            );
            style.align = Align::Right;
            assert_eq!(
                MessageArea::new(80, Some(&style)),
                MessageArea {
                    x: 60,
                    width: 20
                }
            );
            style.width_percentage = true;
            style.width = Some(25);
            assert_eq!(
                MessageArea::new(80, Some(&style)),
                MessageArea {
                    x: 60,
                    width: 20
                }
            );
            style.width = Some(0);
            assert_eq!(
                MessageArea::new(80, Some(&style)),
                MessageArea {
                    x: 0,
                    width: 80
                }
            );
            style.width_percentage = false;
            style.width = Some(100);
            assert_eq!(
                MessageArea::new(80, Some(&style)),
                MessageArea {
                    x: 0,
                    width: 80
                }
            );
            assert_eq!(
                MessageArea::new(80, None),
                MessageArea {
                    x: 0,
                    width: 80
                }
            );
        }
    }

    #[test]
    fn bottom_status_position_is_signed_when_lines_exceed_client_height() {
        assert_eq!(super::status_bottom_line(2, 5), u32::MAX - 2);
        assert_eq!(super::status_bottom_line(0, 0), 0);
        assert_eq!(super::status_bottom_line(10, 2), 8);
    }

    use super::*;

    mod mouse_geometry {
        use super::*;
        use crate::client::test_support;
        use crate::kernel::client_flags::ClientFlags;

        /// Given a client and session, when status geometry changes, then hidden, top and wrapped bottom differ.
        #[test]
        fn status_rows_preserve_hidden_top_and_undersized_terminal_geometry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"mouse-status");
            let client = test_support::register_test_client_with_session(&core, b"mouse-status", session);
            let status = StatusView::new(core.ui_borrow());
            for (lines, at, expected) in
                [(1, -1, None), (2, 0, Some(0)), (2, 1, Some(22)), (25, 1, None), (27, 1, Some(u32::MAX - 2))]
            {
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_status_geometry(lines, at)
                    });
                // When / Then
                assert_eq!(status.at_line(client), expected, "lines={lines}, at={at}");
            }
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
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
        use crate::app::core::CoreState;
        use crate::app::test_support::inert_prompt_continuation;
        use crate::client::test_support::register_test_client;
        use crate::command::prompt::dispatch;
        use crate::command::queue::queues::CommandQueues;
        use crate::config::options::OptionDef;
        use crate::ui::prompt::PromptResult;
        use crate::ui::prompt::continuation::probe::{self, PromptProbe};
        use std::cell::Cell;
        use std::rc::Rc;

        /// A registered client whose prompt uses the inherited global options.
        fn prompt_client(core: &CoreState) -> ClientKey {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let mut options = globals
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
                options.set_default(OptionDef::find(name).unwrap(), None);
            }
            drop(options);
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"prompt-history-limit").unwrap(), None);
            let key = register_test_client(core, b"prompt-test");
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .forget_fd();
                });
            key
        }

        /// C status.c:600–606 publishes the owner before synchronously starting incremental input.
        #[test]
        fn incremental_input_runs_before_set_returns_with_its_owner_published() {
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let calls = Rc::new(Cell::new(0));
            let observed = Rc::clone(&calls);
            let (accept, initial) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(c"Search: "),
                    input: Some(c"initial"),
                    flags: PromptFlags::INCREMENTAL,
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_SEARCH,
                },
                probe::input(move |command, owner, input, key| {
                    assert_eq!(owner, Some(client));
                    assert_eq!(input, Some(b"=".as_slice()));
                    assert!(key == PromptKeyResult::PROMPT_KEY_HANDLED);
                    command
                        .ui()
                        .with_client_and_view_mut(client, |owner, view| {
                            assert!(
                                view.prompt()
                                    .is_some()
                            );
                            assert!(
                                !view
                                    .status_line()
                                    .is_base_screen_active()
                            );
                            assert!(
                                !owner
                                    .tty()
                                    .flags()
                                    .contains(TtyFlags::FREEZE)
                            );
                        })
                        .unwrap();
                    observed.set(observed.get() + 1);
                    PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            dispatch::fire(
                core.command_borrow(),
                Some(client),
                &mut StatusView::new(ui).prompt_input(client),
                initial.unwrap(),
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            assert_eq!(calls.get(), 1, "initial input must not wait for a queue turn");
            StatusView::new(ui).clear_prompt(client);
            assert_eq!(calls.get(), 1, "teardown must not deliver another input");
        }

        /// C status.c:600–612 queues automatic acceptance only after the owner is published and incremental
        /// input has run; `set_prompt` reports it and its caller queues it on return.
        #[test]
        fn automatic_acceptance_is_queued_by_the_caller_after_owner_and_incremental_input() {
            use crate::app::driver::{RoleDriver, run_role};
            use crate::command::queue::cmdq_next;

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = prompt_client(&core);
                let trace = Rc::new(std::cell::RefCell::new(Vec::new()));
                let observed = Rc::clone(&trace);
                let (accept, initial) = StatusView::new(core.ui_borrow()).set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Accept: "),
                        input: None,
                        flags: PromptFlags::SINGLE | PromptFlags::ACCEPT | PromptFlags::INCREMENTAL,
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    probe::input(move |command, _, _, _| {
                        let installed = command
                            .ui()
                            .with_client_view(client, |view| {
                                view.prompt()
                                    .is_some()
                            })
                            .unwrap();
                        assert!(installed, "prompt input ran before its owner was published");
                        let mut trace = observed.borrow_mut();
                        let step = if trace.is_empty() { "incremental" } else { "accepted" };
                        trace.push(step);
                        if trace.len() == 1 {
                            PromptResult::PROMPT_CONTINUE
                        } else {
                            PromptResult::PROMPT_CLOSE
                        }
                    }),
                    None,
                );
                dispatch::fire(
                    core.command_borrow(),
                    Some(client),
                    &mut StatusView::new(core.ui_borrow()).prompt_input(client),
                    initial.unwrap(),
                );
                trace
                    .borrow_mut()
                    .push("returned");
                assert_eq!(accept, PromptAutoAccept::Queue);
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    0,
                    "ui must not queue acceptance"
                );

                CommandQueues::new(core.command_borrow()).queue_prompt_accept(client);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // An incremental prompt also reports the accepted edit, so only the order prefix is fixed.
                assert_eq!(trace.borrow()[..3], ["incremental", "returned", "accepted"]);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a prompt with teardown, when cleared, then teardown sees no prompt before its screen is popped.
        #[test]
        fn teardown_runs_without_a_registry_borrow_before_releasing_the_screen() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let called = Rc::new(Cell::new(false));
            let observed = Rc::clone(&called);
            let weak_core = std::sync::Arc::downgrade(&core.shared_state());
            let (accept, _) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(c"Input: "),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                },
                PromptContinuation::Probe(PromptProbe::new(
                    Box::new(|_, _, _, _| PromptResult::PROMPT_CLOSE),
                    Some(Box::new(move || {
                        let core = weak_core
                            .upgrade()
                            .unwrap();
                        core.ui_borrow()
                            .with_client_view_mut(client, |client| {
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
                            })
                            .unwrap();
                        observed.set(true);
                    })),
                )),
                None,
            );
            assert_eq!(accept, PromptAutoAccept::Skip);

            // When
            StatusView::new(ui).clear_prompt(client);
            StatusView::new(ui).clear_prompt(client);

            // Then
            assert!(called.get(), "prompt teardown was skipped");
            ui.with_client_and_view_mut(client, |client, view| {
                assert!(
                    view.prompt()
                        .is_none(),
                    "cleared prompt must stay absent"
                );
                assert!(
                    view.status_line()
                        .is_base_screen_active(),
                    "clearing twice must pop only once"
                );
                assert!(
                    !client
                        .tty()
                        .flags()
                        .intersects(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
                );
            })
            .unwrap();
        }

        /// Given a registered client, when its prompt calls back, then input bytes and cancellation stay distinct.
        #[test]
        fn callbacks_preserve_raw_empty_and_cancelled_input_without_a_registry_borrow() {
            for input in [Some(b"\xffx".as_slice()), Some(b""), None] {
                // Given
                let core = crate::app::core::test_support::test_core();
                let ui = core.ui_borrow();
                let client = prompt_client(&core);
                let expected = input.map(Vec::from);
                let called = Rc::new(Cell::new(false));
                let (accept, _) = StatusView::new(ui).set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(c"Input: "),
                        input: None,
                        flags: PromptFlags::empty(),
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    inert_prompt_continuation(),
                    None,
                );
                assert_eq!(accept, PromptAutoAccept::Skip);
                let initial = std::ffi::CString::new(input.unwrap_or_default()).unwrap();
                StatusView::new(ui).update_prompt(client, Some(c"Input: "), Some(&initial));

                // When
                let key = Key::from_char(if input.is_some() { '\r' } else { '\u{1b}' });
                let status = StatusView::new(ui);
                let (identity, action, mut redraw) = status.handle_prompt_key(client, key, None);
                let PromptKeyAction::Callback(call, after) = action else {
                    panic!("acceptance and cancellation deliver input");
                };
                let crate::ui::prompt::continuation::PromptClient::Status(owner) = call
                    .identity
                    .client()
                else {
                    panic!("status prompt has a client route");
                };
                assert_eq!(Some(*owner), Some(client), "prompt owner changed");
                assert!(
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            clients
                                .client_mut(client)
                                .is_some()
                        })
                );
                assert_eq!(
                    call.input
                        .as_deref(),
                    expected.as_deref(),
                    "prompt input changed"
                );
                assert!(call.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                called.set(true);
                let input_identity = Rc::clone(&call.identity);
                let mut adapter = status.prompt_input(client);
                let (close, released) = adapter.finish_input(call, PromptResult::PROMPT_CLOSE);
                assert!(released.is_none());
                let result = adapter.finish_callback(after, &input_identity, close, &mut redraw);
                let result = status.finish_prompt_key(client, identity, result, redraw);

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
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let (accept, _) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(c"Input: "),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                },
                inert_prompt_continuation(),
                None,
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            let mut prompt = ui
                .with_client_view_mut(client, |view| view.take_prompt())
                .unwrap()
                .unwrap();
            let removed = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(client));
                    assert_eq!(clients.unpin_client(client), Ok(0));
                    clients
                        .remove_client(client)
                        .expect("unpinned client")
                });
            drop(removed);
            drop(
                ui.views()
                    .take(client),
            );

            // When
            let mut input = PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt));
            let result = dispatch::key(core.command_borrow(), None, &mut input, Key::from_char('\r'), &mut 0);

            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
        }

        /// Given an oddly sized tty with unrelated flags, when a prompt opens and closes,
        /// then geometry and flags survive.
        #[test]
        fn prompt_screen_uses_tty_width_without_clearing_unrelated_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let owner = clients
                        .client_mut(client)
                        .unwrap();
                    let tty = owner.tty_mut();
                    tty.set_size(
                        Size {
                            width: 37,
                            height: 9,
                        },
                        tty.cell_pixels(),
                    );
                    tty.insert_flags(TtyFlags::BLOCK);
                });

            // When
            let (accept, _) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(c"Input: "),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                },
                inert_prompt_continuation(),
                None,
            );

            // Then
            assert_eq!(accept, PromptAutoAccept::Skip);
            ui.with_client_and_view_mut(client, |client, view| {
                let screen = view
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
            })
            .unwrap();
            StatusView::new(ui).clear_prompt(client);
            core.client_borrow()
                .with_clients(|clients| {
                    let client = clients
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
