use crate::client::Client;
use crate::emulator::screen::Screen;
use crate::kernel::cell::Cell;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::model_key::ClientKey;
use crate::platform::bytes::build_c_string;
use crate::platform::log::LogBytes;
use crate::runtime::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::tty::TtyFlags;
use crate::ui::UiBorrow;
use crate::ui::client_view::ClientViewState;
use crate::ui::status::view::StatusView;
use bstr::BString;
use std::time::Duration;

use crate::config::options::OptionOwner;
/// Client-owned status screen and shared message/prompt replacement screen.
/// Mirrors `struct status_line`: balanced pushes share one replacement until its last reference is popped.
#[derive(Default)]
pub struct StatusLine {
    screen: Screen,
    pushed: Option<Box<Screen>>,
    references: i32,
    prompt_cx: u32,
    style: Cell,
}

/// Dispatches a due status refresh or message expiry for its still-registered client owner.
/// Ports `status_timer_callback()` and `status_message_callback()`; unexpected owners or kinds panic.
pub fn status_handle_deadline(ui: UiBorrow<'_>, client: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(client), "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => StatusView::new(ui).timer_due(client),
        DeadlineKind::ClientMessage => StatusView::new(ui).clear_message(client),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}

/// Requests animation status redraw unless a message or prompt currently covers the status line.
/// The caller must supply a format-cycle deadline for this registered client; no new timer is armed here.
pub fn format_handle_cycle_due(ui: UiBorrow<'_>, key: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(key), "format cycle deadline owner changed");
    assert_eq!(due.kind, DeadlineKind::ClientFormatCycle, "format cycle deadline kind changed");
    ui.with_client_and_view_mut(key, |client, view| {
        if view
            .message_string()
            .is_none()
            && view
                .prompt()
                .is_none()
        {
            client.request_status_redraw();
        }
    })
    .expect("format cycle client is registered");
}

impl StatusLine {
    /// Initializes the client-owned base screen with its terminal width.
    /// Screen portion of `status_init()`; the caller resets cached line entries before this step.
    pub fn init(&mut self, ui: UiBorrow<'_>, width: u32) {
        self.screen
            .init(ui.screen_resources(), width, 1, 0);
    }

    /// The column committed by the last prompt drawing.
    pub(in crate::ui) fn prompt_column(&self) -> u32 {
        self.prompt_cx
    }

    /// Releases screen storage at client teardown, before the client itself is reclaimed.
    /// Screen portion of `status_free()`; the caller resets ranges first and tears down deadlines separately.
    pub fn clear(&mut self) {
        self.pushed = None;
        self.screen
            .free();
    }

    /// Borrows the normal status screen even while a message or prompt replaces its presentation.
    pub(crate) fn base_screen(&self) -> &Screen {
        &self.screen
    }

    /// Whether no shared message/prompt replacement screen is currently pushed.
    pub(crate) fn is_base_screen_active(&self) -> bool {
        self.pushed
            .is_none()
    }

    /// Prepares detached status storage without borrowing its screen during drawing.
    /// Returns `(force, resized)`: a style or size change forces redraw, while only size changes resize the grid.
    pub(crate) fn prepare_redraw(&mut self, width: u32, lines: u32, style: Cell) -> (bool, bool) {
        let grid = self
            .screen
            .grid();
        let resized = grid.width() != width || grid.height() != lines;
        let force = self.style != style || resized;
        self.style = style;
        if resized {
            self.screen
                .resize(width, lines, false);
        }
        (force, resized)
    }

    /// Lends the normal status screen even while an overlay replaces its presentation.
    pub(crate) fn base_screen_mut(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// Commits the drawn prompt's zero-based cursor column for later outer-terminal cursor placement.
    pub(crate) fn record_prompt_column(&mut self, column: u32) {
        self.prompt_cx = column;
    }

    /// Borrows the shared message/prompt screen when pushed, otherwise the normal status screen.
    pub fn active_screen(&self) -> &Screen {
        match &self.pushed {
            Some(screen) => screen,
            None => &self.screen,
        }
    }

    /// Gives drawing exclusive access to the replacement screen, or to the base screen when none is pushed.
    pub(crate) fn active_screen_mut(&mut self) -> &mut Screen {
        match &mut self.pushed {
            Some(screen) => screen,
            None => &mut self.screen,
        }
    }

    /// Acquires a replacement-screen reference, allocating only on the first push.
    /// Port of `status_push_screen()`; nested owners share the original dimensions and must each pop once.
    pub(super) fn push_screen(&mut self, ui: UiBorrow<'_>, width: u32, lines: u32) {
        if self
            .pushed
            .is_none()
        {
            let mut screen = Box::new(Screen::default());
            screen.init(ui.screen_resources(), width, lines, 0);
            self.pushed = Some(screen);
        }
        self.references += 1;
    }

    /// Releases one previously pushed reference, dropping the replacement at zero and revealing the base.
    /// Port of `status_pop_screen()`; requires a matching push, not an idle status line.
    pub(crate) fn pop_screen(&mut self) {
        self.references -= 1;
        if self.references == 0 {
            self.pushed = None;
        }
    }
}

/// Records the message in the role's retained log, prefixing a client name when available.
fn log_status_message(ui: UiBorrow<'_>, name: Option<&[u8]>, text: &[u8]) {
    ui.message_log()
        .add(
            ui.clients()
                .options(),
            |message| {
                if let Some(name) = name {
                    message.bytes(name);
                    message.bytes(b" ");
                }
                message.bytes(b"message: ");
                message.bytes(text);
            },
        );
}
/// Replaces a client's status-line message, or only records it in the server log when the client is absent.
///
/// `delay` is milliseconds, or `None` for the session's `display-time`.
/// Zero preserves the previous deadline and key policy; negative delays update the key policy without a timer.
/// Port of `status_message_set()`; clears the previous message before pushing its replacement screen.
/// A supplied client must be registered and needs a session for the default delay. Requests status redraw,
/// hides the cursor, and freezes TTY output unless `no_freeze` is set; builder text ends at the first NUL.
pub fn status_message_set(
    ui: UiBorrow<'_>,
    client_key: Option<ClientKey>,
    delay: Option<i32>,
    ignore_styles: bool,
    ignore_keys: bool,
    no_freeze: bool,
    build: impl FnOnce(&mut ByteWriter),
) {
    let text = BString::from(build_c_string(build).into_bytes());
    crate::log_debug!("status_message_set: {}", LogBytes::new(&text));
    let Some(client_key) = client_key else {
        log_status_message(ui, None, &text);
        return;
    };

    let lines = StatusView::new(ui).line_size(client_key);
    // Step 1: clear the previous message and acquire its replacement screen.
    let (name, session) = ui
        .with_client_and_view_mut(client_key, |client, view| {
            clear_message(client, view);
            let width = client
                .tty()
                .size()
                .width;
            view.status_line_mut()
                .push_screen(ui, width, lines);
            (BString::from(client.name()), client.session_key())
        })
        .expect("message client disappeared");
    // Step 2: log and arm before publishing the new message.
    log_status_message(ui, Some(&name), &text);
    let delay = delay.unwrap_or_else(|| {
        ui.formats()
            .options(OptionOwner::Session(session.expect("message client has no session")))
            .number(b"display-time") as i32
    });
    if delay > 0 {
        StatusView::new(ui).arm_deadline(
            client_key,
            DeadlineKind::ClientMessage,
            Duration::from_millis(delay as u64),
        );
    }
    // Step 3: publish the message and freeze/redraw policy together.
    ui.with_client_and_view_mut(client_key, |client, view| {
        view.show_message(text, (delay != 0).then_some(ignore_keys), ignore_styles);
        if !no_freeze {
            client
                .tty_mut()
                .insert_flags(TtyFlags::FREEZE);
        }
        client
            .tty_mut()
            .insert_flags(TtyFlags::NO_CURSOR);
        client.request_redraw_of(ClientFlags::REDRAW_STATUS);
    })
    .expect("message client disappeared");
}

/// Stops showing a message while preserving a prompt's ownership of the frozen terminal.
pub(super) fn clear_message(client: &mut Client, view: &mut ClientViewState) {
    if !view.clear_message() {
        return;
    }
    if view
        .prompt()
        .is_none()
    {
        client
            .tty_mut()
            .remove_flags(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
    }
    client.request_redraw_of(ClientFlags::ALL_REDRAW);
    view.status_line_mut()
        .pop_screen();
}

/// Shows a message for the session's `display-time`, drawn as literal text rather than parsed for styles: how
/// callbacks without a queue item report errors and alerts.
pub fn status_message_plain(
    ui: UiBorrow<'_>,
    client_key: Option<ClientKey>,
    build: impl FnOnce(&mut ByteWriter),
) {
    status_message_set(ui, client_key, None, true, false, false, build);
}

#[cfg(test)]
mod tests {
    use crate::app::core::test_support::test_core;
    use crate::kernel::cell::GRID_DEFAULT_CELL;
    use crate::ui::status::view::StatusView;

    mod timers {
        use super::super::*;
        use crate::client::test_support::register_test_client;

        #[test]
        fn format_cycle_requests_redraw_only_without_message_or_prompt_and_never_rearms() {
            use crate::ui::prompt::{Prompt, options::PromptOptions};
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            for (message, prompt) in [(false, false), (true, false), (false, true)] {
                let key = register_test_client(&core, b"cycle");
                let prepared = prompt.then(|| {
                    Prompt::new(
                        ui.prompt(),
                        PromptOptions {
                            continuation: Some(crate::app::test_support::inert_prompt_continuation()),
                            ..PromptOptions::default()
                        },
                    )
                });
                ui.with_client_view_mut(key, |view| {
                    if message {
                        view.show_message(BString::default(), None, false);
                    }
                    if let Some(prompt) = prepared {
                        view.install_prompt(prompt);
                    }
                })
                .unwrap();
                let owner = DeadlineOwner::Client(key);
                let kind = DeadlineKind::ClientFormatCycle;
                let now = tokio::time::Instant::now();
                mux.deadlines()
                    .arm(
                        owner,
                        kind,
                        mux.deadlines()
                            .new_deadline_order(),
                        now,
                    );
                let due = core
                    .pop_due(now, core.deadline_revision_cutoff())
                    .unwrap();

                format_handle_cycle_due(ui, key, due);

                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients
                            .client(key)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::REDRAW_STATUS)),
                    !message && !prompt
                );
                assert!(
                    !mux.deadlines()
                        .is_armed(owner, kind)
                );
            }
        }

        /// Given a client without a session, when status timing restarts, then its previous deadline is disarmed.
        #[test]
        fn clients_without_sessions_do_not_keep_status_deadlines() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"status-timer");
            let mux = core.mux_borrow();
            mux.deadlines()
                .arm(
                    DeadlineOwner::Client(client),
                    DeadlineKind::ClientStatus,
                    mux.deadlines()
                        .new_deadline_order(),
                    tokio::time::Instant::now() + Duration::from_secs(1),
                );
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus)
            );
            // When
            StatusView::new(core.ui_borrow()).start_timer(client);
            // Then
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus)
            );
        }
    }

    mod screen_stack {
        use super::super::StatusLine;
        use crate::emulator::test_support::screen_write::ScreenOptions;

        /// Given a status screen, when two overlays push and pop, then the first overlay lives until the last pop.
        #[test]
        fn nested_overlays_share_the_first_pushed_screen() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let mut status = StatusLine::default();
            status
                .screen
                .init(ui.screen_resources(), 80, 1, 0);

            // When
            status.push_screen(ui, 40, 2);
            status.push_screen(ui, 20, 3);
            status.pop_screen();

            // Then
            assert_eq!(status.references, 1);
            assert_eq!(
                status
                    .active_screen()
                    .grid()
                    .width(),
                40
            );
            assert_eq!(
                status
                    .active_screen()
                    .grid()
                    .height(),
                2
            );
            status.pop_screen();
            assert_eq!(status.references, 0);
            assert_eq!(
                status
                    .active_screen()
                    .grid()
                    .width(),
                80
            );
            assert_eq!(
                status
                    .active_screen()
                    .grid()
                    .height(),
                1
            );
        }
    }

    mod prompt_cursor {
        use super::*;
        use crate::client::test_support;
        use crate::client::test_support::register_test_client_with_flags_and_session;
        use crate::config::options::OptionDef;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Point;

        /// Given a registered prompt client, when its row is resolved, then status placement and clamping agree.
        #[test]
        fn placement_preserves_the_prompt_column_and_terminal_row() {
            for (position, lines, line, height, flags, expected_y) in [
                (0, 3, 7, 24, ClientFlags::empty(), 2),
                (1, 3, 7, 24, ClientFlags::empty(), 23),
                (1, 0, 0, 24, ClientFlags::empty(), 24),
                (1, 5, 0, 1, ClientFlags::empty(), 0),
                (1, 5, 0, 0, ClientFlags::empty(), u32::MAX),
                (1, 3, 0, 24, ClientFlags::STATUS_OFF, 24),
                (1, 3, 0, 24, ClientFlags::CONTROL, 24),
            ] {
                // Given
                let core = test_core();
                let session = test_support::session(&core, b"prompt-cursor");
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(session)
                            .unwrap();
                        for name in [b"status-position".as_slice(), b"message-line"] {
                            session
                                .options_mut()
                                .set_default(OptionDef::find(name).unwrap(), None);
                        }
                        session
                            .options_mut()
                            .set_number(b"status-position", position);
                        session
                            .options_mut()
                            .set_number(b"message-line", line);
                        session.set_status_geometry(lines, session.status_at());
                    });
                let key =
                    register_test_client_with_flags_and_session(&core, b"prompt-cursor", flags, Some(session));
                core.ui_borrow()
                    .with_client_and_view_mut(key, |client, view| {
                        let tty = client.tty_mut();
                        let mut size = tty.size();
                        size.height = height;
                        tty.set_size(size, tty.cell_pixels());
                        view.status_line_mut()
                            .prompt_cx = 7;
                    })
                    .unwrap();

                // When
                let cursor = StatusView::new(core.ui_borrow()).prompt_cursor(key);

                // Then
                assert_eq!(
                    cursor,
                    Point {
                        x: 7,
                        y: expected_y
                    },
                    "position {position}, lines {lines}, height {height}"
                );
            }
        }
    }

    mod session_cache {
        use super::*;
        use crate::config::options::{OptionDef, OptionScope, OptionStore};
        use crate::mux::session::SessionInit;
        use crate::server::option_changes::OptionChanges;

        /// Given status options, when creating and refreshing a session, then disabled, top and bottom caches agree.
        #[test]
        fn creation_and_option_changes_preserve_lines_and_position() {
            for (lines, position, expected) in [(0, 0, -1), (0, 1, -1), (1, 0, 0), (5, 1, 1)] {
                // Given
                let core = test_core();
                let mux = core.mux_borrow();
                let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
                for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                    options.set_default(OptionDef::find(name).unwrap(), None);
                }
                options.set_number(b"status", lines);
                options.set_number(b"status-position", position);
                options.set_number(b"lock-after-time", 0);

                // When
                let key = crate::server::session_lifecycle::create_session(
                    core.server_borrow(),
                    SessionInit {
                        prefix: None,
                        name: Some(b"cache"),
                        cwd: None,
                        environment: Box::default(),
                        options,
                        termios: None,
                    },
                );

                // Then
                mux.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.status_lines(), session.status_at()), (lines as u32, expected));
                    assert_eq!(session.creation_time(), session.activity_time(), "creation sample is shared");
                    assert_eq!(registry.session_key_by_name(b"cache"), Some(key), "session is indexed");
                });

                // When
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status", 2);
                    session
                        .options_mut()
                        .set_number(b"status-position", 1 - position);
                    for _ in 0..7 {
                        session.note_attached_client();
                    }
                });
                OptionChanges::new(core.server_borrow()).push(b"status-position");

                // Then
                mux.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.status_lines(), session.status_at()), (2, (1 - position) as i32));
                    assert_eq!(session.attached(), 0, "resize pass resets attachment count");
                });
            }
        }
    }

    mod mouse_ranges {
        use super::*;
        use crate::client::Client;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_write::ScreenWriter;
        use crate::emulator::test_support::screen_write::ScreenOptions;
        use crate::format::{FormatDrawInputs, format_draw};
        use crate::kernel::style::RangeType;
        use crate::ui::client_view::ClientViewState;

        /// Given a styled status span, when hit-tested, then its end is excluded and a copied range survives redraw.
        #[test]
        fn hit_testing_copies_half_open_ranges() {
            // Given
            let mut client = Client::empty();
            let mut view = ClientViewState::default();
            let options = ScreenOptions::install();
            let ui = options
                .core()
                .ui_borrow();
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 8, 1, 0);
            let status = view.take_status();
            let mut entries = client.take_status_entries();
            ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                format_draw(
                    &FormatDrawInputs {
                        style_links: options
                            .core()
                            .format_borrow()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    &mut writer,
                    &GRID_DEFAULT_CELL,
                    8,
                    b"#[range=window|3]AB#[norange]C",
                    Some(entries[0].ranges_mut()),
                    false,
                );
                writer.finish();
            });
            view.restore_status(status);
            client.restore_status_entries(entries);
            // When
            let selected = client
                .status_range(1, 0)
                .expect("column inside status range");
            // Then
            assert_eq!(
                (selected.range_type, selected.range_argument, selected.start, selected.end),
                (RangeType::Window, 3, 0, 2),
                "selected {selected:?}"
            );
            assert_eq!(client.status_range(2, 0), None, "range end is excluded");
            assert_eq!(client.status_range(0, 5), None, "unknown row has no range");
            client.reset_status_entries();
            assert_eq!((selected.start, selected.end), (0, 2), "copied range outlives its cache");
        }

        /// Given a cached status range and overlay screen, when released twice, then both owners are empty.
        #[test]
        fn releasing_status_is_repeatable_and_clears_ranges_and_overlays() {
            // Given
            let options = ScreenOptions::install();
            let ui = options
                .core()
                .ui_borrow();
            let mut client = Client::empty();
            let mut view = ClientViewState::default();
            let mut status = view.take_status();
            let mut entries = client.take_status_entries();
            let screen = status.base_screen_mut();
            screen.init(ui.screen_resources(), 8, 1, 0);
            {
                ui.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, screen);
                    format_draw(
                        &FormatDrawInputs {
                            style_links: options
                                .core()
                                .format_borrow()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        &mut writer,
                        &GRID_DEFAULT_CELL,
                        8,
                        b"#[range=window|3]AB#[norange]C",
                        Some(entries[0].ranges_mut()),
                        false,
                    );
                    writer.finish();
                });
            }
            view.restore_status(status);
            client.restore_status_entries(entries);
            view.status_line_mut()
                .push_screen(ui, 8, 1);
            assert!(
                client
                    .status_range(1, 0)
                    .is_some()
            );
            // When
            client.reset_status_entries();
            view.status_line_mut()
                .clear();
            client.reset_status_entries();
            view.status_line_mut()
                .clear();
            // Then
            assert!(
                view.status_line()
                    .is_base_screen_active(),
                "overlay storage is released"
            );
            assert_eq!(client.status_range(1, 0), None, "cached ranges are released");
        }
    }

    mod status_message {
        //! Who owns a status-line message, and what "no message" means.
        //!
        //! The message used to be a `char *` the client both pointed at and freed, so
        //! NULL meant no message and a non-NULL empty string meant an empty message.
        //! The native owner preserves that distinction for exactly as long as the client
        //! shows the message. These cases pin that
        //! distinction, the raw bytes a message may carry, and the release points.
        //!
        //! The client here is allocated the way the server allocates one, minus
        //! everything showing a message does not read. `delay` is `0` throughout: a
        //! message that never expires is the only case that needs neither a session to
        //! read `display-time` from nor a running event loop to arm a deadline. The
        //! expiry path is not directly asserted by these tests or the existing PTY evidence.

        use std::ffi::CStr;

        use crate::app::core::CoreState;
        use crate::app::role::server::tests::message::MessageFixture;
        use crate::app::test_support::connect_client;
        use crate::client::test_support;
        use crate::client::test_support::register_test_client_with_flags_and_session;
        use crate::config::options::{OptionDef, OptionStore};
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::SessionKey;
        use crate::server::set_client_session;

        use super::super::*;

        /// Gives one option its table default in an already-created set.
        fn default_option(set: &mut OptionStore, name: &CStr) {
            let definition = OptionDef::find(name.to_bytes()).unwrap_or_else(|| panic!("{name:?} is not known"));
            set.set_default(definition, None);
        }

        /// The options the status line reads beyond the message log's own.
        ///
        /// `status` decides how tall the pushed message screen is, and it is read from
        /// the session options because this client has no session; `extended-keys` is
        /// read by every screen this creates.
        struct StatusOptions;

        impl StatusOptions {
            fn install(state: &CoreState) -> Self {
                let globals = state
                    .mux_borrow()
                    .globals();
                {
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    default_option(&mut options, c"status");
                }
                {
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    default_option(&mut options, c"extended-keys");
                }
                Self
            }
        }

        /// A client that can show a message, and the process-wide state showing one
        /// reads. Dropping it tears the client down the way the server does, which is
        /// also where a message the test left behind has to be released.
        struct MessageClient {
            key: ClientKey,
            _status_options: StatusOptions,
            log: MessageFixture,
        }

        impl MessageClient {
            fn new(name: &str) -> Self {
                Self::configured(name, |_| None)
            }

            /// Configures a registered client without keeping a registry borrow across setup.
            fn configured(name: &str, configure: impl FnOnce(&CoreState) -> Option<SessionKey>) -> Self {
                let log = MessageFixture::new(1000);
                let status_options = StatusOptions::install(log.core());
                let core = log.core();
                let session = configure(core);
                let key = register_test_client_with_flags_and_session(
                    core,
                    name.as_bytes(),
                    ClientFlags::empty(),
                    session,
                );
                core.ui_borrow()
                    .with_client_and_view_mut(key, |client, view| {
                        client.forget_fd();
                        let width = client
                            .tty()
                            .size()
                            .width;
                        client.reset_status_entries();
                        view.status_line_mut()
                            .init(core.ui_borrow(), width);
                    })
                    .unwrap();

                Self {
                    key,
                    _status_options: status_options,
                    log,
                }
            }

            fn clear(&self) {
                StatusView::new(
                    self.state()
                        .ui_borrow(),
                )
                .clear_message(self.key);
            }

            fn state(&self) -> &CoreState {
                self.log
                    .core()
            }

            /// The message this client is showing, as the bytes a reader sees, or
            /// `None` when it is showing none.
            fn shown(&self) -> Option<Vec<u8>> {
                let ui = self
                    .state()
                    .ui_borrow();
                ui.with_client_view(self.key, |view| {
                    view.message_string()
                        .map(|message| message.to_vec())
                })
                .unwrap()
            }

            fn tty_flags(&self) -> TtyFlags {
                self.state()
                    .client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(self.key)
                            .unwrap()
                            .tty()
                            .flags()
                    })
            }

            /// How many owners the status line has: the message pushes one screen and
            /// has to pop exactly that one back.
            fn screen_references(&self) -> i32 {
                let ui = self
                    .state()
                    .ui_borrow();
                ui.with_client_view(self.key, |view| {
                    view.status_line()
                        .references
                })
                .unwrap()
            }

            /// What the server log recorded, oldest first.
            fn logged(&self) -> Vec<Vec<u8>> {
                self.log
                    .stored()
                    .into_iter()
                    .map(|(text, _number)| text)
                    .collect()
            }

            fn show(&mut self, build: impl FnOnce(&mut ByteWriter)) {
                status_message_set(
                    self.state()
                        .ui_borrow(),
                    Some(self.key),
                    Some(0),
                    false,
                    false,
                    false,
                    build,
                );
            }
        }

        impl Drop for MessageClient {
            fn drop(&mut self) {
                // The registry frees only clients taken out of the attached order and no longer pinned.
                self.clear();
                self.state()
                    .client_borrow()
                    .with_clients_mut(|clients| {
                        assert!(clients.detach_client(self.key));
                        assert_eq!(clients.unpin_client(self.key), Ok(0));
                    });
                crate::server::client_lifecycle::free_deferred(
                    self.state()
                        .server_borrow(),
                    self.key,
                );
            }
        }

        /// Given a read-only client, when showing and clearing a message, then redraw does not change its policy.
        #[test]
        fn message_redraw_requests_preserve_read_only_state() {
            // Given
            let mut client = MessageClient::new("redraw-flags");
            client
                .state()
                .client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client.key)
                        .unwrap()
                        .set_read_only(true);
                });
            // When
            client.show(|message| message.bytes(b"shown"));
            // Then
            let flags = client
                .state()
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(client.key)
                        .unwrap()
                        .flags()
                });
            assert!(
                flags.contains(ClientFlags::READ_ONLY | ClientFlags::REDRAW_STATUS),
                "message flags {flags:?}"
            );
            // When
            client.clear();
            // Then
            let flags = client
                .state()
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(client.key)
                        .unwrap()
                        .flags()
                });
            assert!(flags.contains(ClientFlags::READ_ONLY | ClientFlags::ALL_REDRAW), "clear flags {flags:?}");
        }

        /// Given a zero-height tty, when redraw is requested, then status forces a redraw but a message does not.
        #[test]
        fn zero_height_keeps_status_and_message_redraw_results_distinct() {
            // Given
            let client = MessageClient::new("zero-height-redraw");
            client
                .state()
                .client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client.key)
                        .unwrap()
                        .tty_mut();
                    let mut size = tty.size();
                    size.height = 0;
                    tty.set_size(size, tty.cell_pixels());
                });
            // When
            let view = StatusView::new(
                client
                    .state()
                    .ui_borrow(),
            );
            let (status, message) = (view.redraw(client.key), view.redraw_message(client.key));
            // Then
            assert_eq!((status, message), (1, 0));
        }

        /// Given cached status ranges, when a message is redrawn twice and cleared, then normal status remains intact.
        #[test]
        fn cached_status_and_message_screens_keep_their_changed_results() {
            // Given
            let mut client = MessageClient::configured("cached-status-redraw", |core| {
                let mut options = Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION)));
                for name in [
                    b"status".as_slice(),
                    b"lock-after-time",
                    b"status-style",
                    b"status-fg",
                    b"status-bg",
                    b"status-position",
                    b"message-style",
                    b"message-format",
                    b"message-line",
                ] {
                    options.set_default(OptionDef::find(name).unwrap(), None);
                }
                let formats = options.set_default(OptionDef::find(b"status-format").unwrap(), None);
                formats.array_clear();
                formats
                    .array_set(b"0", b"#[range=window|3]AB#[norange]C", false)
                    .unwrap();
                let session = crate::server::session_lifecycle::create_session(
                    core.server_borrow(),
                    crate::mux::session::SessionInit {
                        prefix: None,
                        name: Some(b"redraw"),
                        cwd: None,
                        environment: Box::default(),
                        options,
                        termios: None,
                    },
                );
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(session)
                            .unwrap();
                        session.set_status_geometry(1, 0);
                    });
                Some(session)
            });
            let core = client.state();
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let owner = clients
                        .client_mut(client.key)
                        .unwrap();
                    let tty = owner.tty_mut();
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 5,
                        },
                        tty.cell_pixels(),
                    );
                });
            // When / Then
            let view = StatusView::new(core.ui_borrow());
            assert_eq!(view.redraw(client.key), 1, "first status draw changes the screen");
            assert_eq!(view.redraw(client.key), 0, "cached status does not change");
            core.ui_borrow()
                .with_client_and_view_mut(client.key, |owner, view| {
                    assert_eq!(
                        view.status_line()
                            .screen
                            .grid()
                            .cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                    assert!(
                        owner
                            .status_range(1, 0)
                            .is_some(),
                        "cached status range is present"
                    );
                })
                .unwrap();
            client.show(|message| message.bytes(b"M"));
            let view = StatusView::new(
                client
                    .state()
                    .ui_borrow(),
            );
            assert_eq!(view.redraw_message(client.key), 1, "message replaces the active screen");
            assert_eq!(view.redraw_message(client.key), 0, "identical message does not change");
            client.clear();
            let ui = client
                .state()
                .ui_borrow();
            ui.with_client_view(client.key, |view| {
                let status = view.status_line();
                assert_eq!(
                    status
                        .active_screen()
                        .grid()
                        .cell(0, 0)
                        .character
                        .as_bytes(),
                    b"A"
                );
            })
            .unwrap();
        }

        /// The message is an arbitrary byte string: it reached the status line through
        /// `%s`, which never required UTF-8.
        #[test]
        fn a_message_keeps_its_raw_bytes() {
            let mut client = MessageClient::new("raw-bytes");

            client.show(|message| message.bytes(b"broken \xff\xfe utf-8"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"broken \xff\xfe utf-8"[..]),
            );
        }

        /// Given a message larger than the initial buffer, when shown, then it keeps its bytes up to NUL.
        #[test]
        fn a_large_message_keeps_its_bytes_and_first_nul_boundary() {
            // Given
            let mut client = MessageClient::new("large-message");
            let text = vec![0xff; 8192];
            // When
            client.show(|message| {
                message.bytes(&text);
                message.bytes(b"\0hidden");
            });
            // Then
            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(text.as_slice())
            );
        }

        /// `xvasprintf` produced a C string and the status line still draws it with
        /// `%s`, so a message ends at its first NUL rather than carrying bytes no
        /// reader could reach.
        #[test]
        fn a_message_ends_at_its_first_nul() {
            let mut client = MessageClient::new("first-nul");

            client.show(|message| message.bytes(b"visible\0hidden"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"visible"[..])
            );
        }

        /// Preserve the old non-NULL empty string: a client showing an empty message
        /// is still showing a message rather than the normal status.
        #[test]
        fn an_empty_message_is_still_a_message() {
            let mut client = MessageClient::new("empty");
            assert_eq!(client.shown(), None, "a new client is showing a message");

            client.show(|_message| {});

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b""[..])
            );
        }

        /// Showing a message freezes the terminal under it, and clearing it hands the
        /// terminal back and releases the message.
        #[test]
        fn clearing_a_message_releases_it_and_the_terminal() {
            let mut client = MessageClient::new("clear");
            client.show(|message| message.bytes(b"shown"));
            assert!(
                client
                    .tty_flags()
                    .contains(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
            );
            assert_eq!(client.screen_references(), 1);

            client.clear();

            assert_eq!(client.shown(), None);
            assert!(
                !client
                    .tty_flags()
                    .intersects(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
            );
            assert_eq!(client.screen_references(), 0);
        }

        /// Every key press clears the message first, so clearing one that is not there
        /// has to stay free -- in particular it must not pop a screen nobody pushed.
        #[test]
        fn clearing_without_a_message_changes_nothing() {
            let client = MessageClient::new("clear-idle");
            let references = client.screen_references();

            client.clear();

            assert_eq!(client.shown(), None);
            assert_eq!(client.screen_references(), references);
            assert_eq!(client.tty_flags(), TtyFlags::empty());
        }

        /// A new message replaces the one before it, which is released rather than
        /// leaked, and the screen it pushed is popped before the new one pushes again.
        #[test]
        fn a_message_replaces_the_one_before_it() {
            let mut client = MessageClient::new("replace");

            client.show(|message| message.bytes(b"first"));
            client.show(|message| message.bytes(b"second"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"second"[..])
            );
            assert_eq!(client.screen_references(), 1);
        }

        /// A zero delay leaves the existing key policy unchanged, ignoring the newly
        /// supplied `ignore_keys` value. This fresh client starts with keys enabled.
        #[test]
        fn a_message_that_never_expires_still_accepts_keys() {
            let client = MessageClient::new("ignore-keys");

            status_message_set(
                client
                    .state()
                    .ui_borrow(),
                Some(client.key),
                Some(0),
                false,
                true,
                false,
                |message| message.bytes(b"stays"),
            );

            let ui = client
                .state()
                .ui_borrow();
            assert!(
                !ui.with_client_view(client.key, |view| view.message_ignore_keys())
                    .unwrap()
            );
        }

        /// Given a message that ignores keys, when replaced with zero delay, then its key policy stays unchanged.
        #[test]
        fn zero_delay_preserves_an_existing_ignore_keys_policy() {
            // Given
            let client = MessageClient::new("sticky-keys");
            let ui = client
                .state()
                .ui_borrow();
            status_message_set(ui, Some(client.key), Some(-2), true, true, false, |message| {
                message.bytes(b"first")
            });

            // When
            status_message_set(ui, Some(client.key), Some(0), false, false, false, |message| {
                message.bytes(b"\xff")
            });

            // Then
            ui.with_client_view(client.key, |owner| {
                assert!(owner.message_ignore_keys(), "zero delay must preserve the previous key policy");
                assert!(!owner.message_ignore_styles(), "style policy is replaced on every message");
            })
            .unwrap();
            assert_eq!(client.shown(), Some(b"\xff".to_vec()), "replacement keeps raw bytes");
            assert_eq!(client.screen_references(), 1, "replacement keeps one pushed screen");
        }

        /// Given a session display-time, when a plain message is shown, then it ignores styles and arms that delay.
        #[test]
        fn plain_messages_use_the_session_display_time() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mux = core.mux_borrow();
                for definition in crate::config::options::OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(crate::config::options::OptionScope::SERVER)
                    {
                        mux.globals()
                            .global_options()
                    } else if definition
                        .scope
                        .contains(crate::config::options::OptionScope::SESSION)
                    {
                        mux.globals()
                            .global_session_options()
                    } else {
                        mux.globals()
                            .global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(definition, None);
                }
                let session = test_support::session(core, b"plain");
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                crate::server::layout_fix::init(core.server_borrow(), window, pane);
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session
                        .options_mut()
                        .set_number(b"display-time", 91);
                });
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let key = connect_client(core, &mut driver, socket.into());
                set_client_session(core.server_borrow(), key, Some(session));
                let before = tokio::time::Instant::now();

                // When
                status_message_plain(core.ui_borrow(), Some(key), |message| {
                    message.bytes(b"#[fg=red]literal\xff")
                });
                let after = tokio::time::Instant::now();

                // Then
                core.ui_borrow()
                    .with_client_view(key, |client| {
                        assert_eq!(client.message_string(), Some(bstr::BStr::new(b"#[fg=red]literal\xff")));
                        assert!(client.message_ignore_styles(), "plain messages ignore style markup");
                        assert!(!client.message_ignore_keys(), "plain messages accept keys");
                    })
                    .unwrap();
                let cutoff = core.deadline_revision_cutoff();
                assert_eq!(core.pop_due(before + Duration::from_millis(90), cutoff), None);
                let due = core
                    .pop_due(after + Duration::from_millis(91), cutoff)
                    .unwrap();
                assert_eq!(due.owner, DeadlineOwner::Client(key));
                assert_eq!(due.kind, DeadlineKind::ClientMessage);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// `no_freeze` is the one caller-selected part of the terminal state: the
        /// cursor is hidden either way, but the pane under the message keeps running
        /// visibly.
        #[test]
        fn a_message_can_leave_the_terminal_unfrozen() {
            let client = MessageClient::new("no-freeze");

            status_message_set(
                client
                    .state()
                    .ui_borrow(),
                Some(client.key),
                Some(0),
                false,
                false,
                true,
                |message| message.bytes(b"live"),
            );

            assert!(
                !client
                    .tty_flags()
                    .contains(TtyFlags::FREEZE)
            );
            assert!(
                client
                    .tty_flags()
                    .contains(TtyFlags::NO_CURSOR)
            );
        }

        /// The server log names the client the message was shown to.
        #[test]
        fn a_shown_message_is_recorded_against_its_client() {
            let mut client = MessageClient::new("named");

            client.show(|message| message.bytes(b"hello"));

            assert_eq!(client.logged(), vec![b"named message: hello".to_vec()]);
        }

        /// A message with no client to show it to is only recorded, under the prefix
        /// the fixed C path used.
        #[test]
        fn a_message_without_a_client_is_only_recorded() {
            let log = MessageFixture::new(1000);

            status_message_set(
                log.core()
                    .ui_borrow(),
                None,
                Some(0),
                false,
                false,
                false,
                |message| message.bytes(b"no client"),
            );

            assert_eq!(log.stored(), vec![(b"message: no client".to_vec(), 0)],);
        }
    }
}
