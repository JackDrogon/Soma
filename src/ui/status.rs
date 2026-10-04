use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_actions::ServerActions;
pub use crate::app::server_client::Client;
use crate::mux::model::ClientKey;
use crate::platform::bytes::{ByteWriter, build_bytes, build_c_string};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::grid::Cell;
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::style::Align;
pub use crate::terminal::style::{StyleLine, StyleRange};
use crate::terminal::tty::TtyFlags;
pub use crate::ui::prompt::{PromptDrawContext, PromptKeyResult, PromptResult};
use crate::ui::status_view::StatusView;
use bstr::BString;
use std::time::Duration;

pub use crate::config::key_string::Key;
use crate::config::options::{OptionOwner, number as option_number};
#[derive(Default)]
pub struct StatusLine {
    screen: Screen,
    pushed: Option<Box<Screen>>,
    references: i32,
    prompt_cx: u32,
    style: Cell,
    entries: [StyleLine; 5],
}

pub(crate) fn status_handle_deadline(core: &CoreState, client: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(client), "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => StatusView::new(core).timer_due(client),
        DeadlineKind::ClientMessage => core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("message client disappeared")
                .clear_status_message();
        }),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}

pub(super) fn status_bottom_line(height: u32, lines: u32) -> u32 {
    // A terminal size reply may report fewer rows than the configured status lines.
    height.wrapping_sub(lines)
}

impl StatusLine {
    /// Initializes the client-owned base screen with its terminal width.
    pub(crate) fn init(&mut self, core: &CoreState, width: u32) {
        self.entries = std::array::from_fn(|_| StyleLine::default());
        self.screen
            .init(core, width, 1, 0);
    }

    /// The column committed by the last prompt drawing.
    pub(super) fn prompt_column(&self) -> u32 {
        self.prompt_cx
    }

    /// Copies the matching range so a later status redraw cannot invalidate it.
    pub(crate) fn range(&self, column: u32, row: u32) -> Option<StyleRange> {
        let entry = self
            .entries
            .get(row as usize)?;
        entry
            .ranges()
            .get_range(column)
            .copied()
    }

    /// Releases screen storage at client teardown, before the client itself is reclaimed.
    pub(crate) fn clear(&mut self) {
        for entry in &mut self.entries {
            *entry = StyleLine::default();
        }
        self.pushed = None;
        self.screen
            .free();
    }

    pub(crate) fn entries(&self) -> &[StyleLine; 5] {
        &self.entries
    }

    pub(crate) fn base_screen(&self) -> &Screen {
        &self.screen
    }

    pub(crate) fn is_base_screen_active(&self) -> bool {
        self.pushed
            .is_none()
    }

    /// Prepares detached status storage without borrowing its screen during drawing.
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

    pub(crate) fn drawing(&mut self) -> (&mut Screen, &mut [StyleLine; 5]) {
        (&mut self.screen, &mut self.entries)
    }

    pub(crate) fn record_prompt_column(&mut self, column: u32) {
        self.prompt_cx = column;
    }

    pub(crate) fn active_screen(&self) -> &Screen {
        match &self.pushed {
            Some(screen) => screen,
            None => &self.screen,
        }
    }

    pub(crate) fn active_screen_mut(&mut self) -> &mut Screen {
        match &mut self.pushed {
            Some(screen) => screen,
            None => &mut self.screen,
        }
    }

    pub(super) fn push_screen(&mut self, core: &CoreState, width: u32, lines: u32) {
        if self
            .pushed
            .is_none()
        {
            let mut screen = Box::new(Screen::default());
            screen.init(core, width, lines, 0);
            self.pushed = Some(screen);
        }
        self.references += 1;
    }

    pub(crate) fn pop_screen(&mut self) {
        self.references -= 1;
        if self.references == 0 {
            self.pushed = None;
        }
    }
}

pub(super) fn status_message_escape(message: &[u8]) -> bstr::BString {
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

fn log_status_message(core: &CoreState, name: Option<&[u8]>, text: &[u8]) {
    ServerActions::new(core).add_message(|message| {
        if let Some(name) = name {
            message.bytes(name);
            message.bytes(b" ");
        }
        message.bytes(b"message: ");
        message.bytes(text);
    });
}
/// Replaces a client's status-line message, or only records it in the server log when the client is absent.
///
/// `delay` is milliseconds, or `None` for the session's `display-time`.
/// Zero preserves the previous deadline and key policy; negative delays update the key policy without a timer.
pub(crate) fn status_message_set(
    core: &CoreState,
    client_key: Option<ClientKey>,
    delay: Option<i32>,
    ignore_styles: bool,
    ignore_keys: bool,
    no_freeze: bool,
    build: impl FnOnce(&mut ByteWriter),
) {
    let text = BString::from(build_c_string(build).into_bytes());
    crate::log_debug!("status_message_set: {}", LogBytes(&text));
    let Some(client_key) = client_key else {
        log_status_message(core, None, &text);
        return;
    };

    let lines = StatusView::new(core).line_size(client_key);
    let (name, session) = core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("message client disappeared");
        client.clear_status_message();
        let width = client
            .tty()
            .size()
            .width;
        client
            .status_line_mut()
            .push_screen(core, width, lines);
        (BString::from(client.name()), client.session_key())
    });
    log_status_message(core, Some(&name), &text);
    let delay = delay.unwrap_or_else(|| {
        option_number(
            core,
            OptionOwner::Session(session.expect("message client has no session")),
            b"display-time",
        ) as i32
    });
    if delay > 0 {
        StatusView::new(core).arm_deadline(
            client_key,
            DeadlineKind::ClientMessage,
            Duration::from_millis(delay as u64),
        );
    }
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("message client disappeared");
        client.show_message(text, (delay != 0).then_some(ignore_keys), ignore_styles);
        if !no_freeze {
            client
                .tty_mut()
                .insert_flags(TtyFlags::FREEZE);
        }
        client
            .tty_mut()
            .insert_flags(TtyFlags::NO_CURSOR);
        client.request_redraw_of(crate::app::server_client::ClientFlags::REDRAW_STATUS);
    });
}

/// Shows a message for the session's `display-time`, drawn as literal text rather than parsed for styles: how
/// callbacks without a queue item report errors and alerts.
pub(crate) fn status_message_plain(
    core: &CoreState,
    client_key: Option<ClientKey>,
    build: impl FnOnce(&mut ByteWriter),
) {
    status_message_set(core, client_key, None, true, false, false, build);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MessageArea {
    pub(super) x: u32,
    pub(super) width: u32,
}

impl MessageArea {
    pub(super) fn new(tty_width: u32, style: Option<&crate::terminal::style::Style>) -> Self {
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

#[cfg(test)]
mod tests {
    use super::{Align, MessageArea};
    use crate::app::core::test_support::test_core;
    use crate::terminal::grid::GRID_DEFAULT_CELL;
    use crate::terminal::style::Style;

    mod timers {
        use super::super::*;

        /// Given a client without a session, when status timing restarts, then its previous deadline is disarmed.
        #[test]
        fn clients_without_sessions_do_not_keep_status_deadlines() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"status-timer");
            core.arm(
                DeadlineOwner::Client(client),
                DeadlineKind::ClientStatus,
                core.new_deadline_order(),
                tokio::time::Instant::now() + Duration::from_secs(1),
            );
            assert!(core.is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus));
            // When
            core.status_line()
                .start_timer(client);
            // Then
            assert!(!core.is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus));
        }
    }

    mod screen_stack {
        use super::super::StatusLine;

        /// Given a status screen, when two overlays push and pop, then the first overlay lives until the last pop.
        #[test]
        fn nested_overlays_share_the_first_pushed_screen() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let mut status = StatusLine::default();
            status
                .screen
                .init(core, 80, 1, 0);

            // When
            status.push_screen(core, 40, 2);
            status.push_screen(core, 20, 3);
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
        use crate::app::server_client::ClientFlags;
        use crate::config::options::OptionDef;
        use crate::geometry::Point;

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
                let session = crate::app::server_client::test_support::session(&core, b"prompt-cursor");
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    for name in [b"status-position".as_slice(), b"message-line"] {
                        session
                            .options_mut()
                            .set_default(&core, OptionDef::find(name).unwrap());
                    }
                    session
                        .options_mut()
                        .set_number(b"status-position", position);
                    session
                        .options_mut()
                        .set_number(b"message-line", line);
                    session.set_status_geometry(lines, session.status_at());
                });
                let key = crate::app::server_client::test_support::register_test_client_with_flags_and_session(
                    &core,
                    b"prompt-cursor",
                    flags,
                    Some(session),
                );
                core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    let tty = client.tty_mut();
                    let mut size = tty.size();
                    size.height = height;
                    tty.set_size(size, tty.cell_pixels());
                    client
                        .status_line_mut()
                        .prompt_cx = 7;
                });

                // When
                let cursor = core
                    .status_line()
                    .prompt_cursor(key);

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
        use crate::app::option_changes::OptionChanges;
        use crate::config::options::{OptionDef, OptionScope, OptionStore};
        use crate::mux::session::SessionInit;

        /// Given status options, when creating and refreshing a session, then disabled, top and bottom caches agree.
        #[test]
        fn creation_and_option_changes_preserve_lines_and_position() {
            for (lines, position, expected) in [(0, 0, -1), (0, 1, -1), (1, 0, 0), (5, 1, 1)] {
                // Given
                let core = test_core();
                let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
                for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                    options.set_default(&core, OptionDef::find(name).unwrap());
                }
                options.set_number(b"status", lines);
                options.set_number(b"status-position", position);
                options.set_number(b"lock-after-time", 0);

                // When
                let key = core
                    .sessions()
                    .create(SessionInit {
                        prefix: None,
                        name: Some(b"cache"),
                        cwd: None,
                        environment: Box::default(),
                        options,
                        termios: None,
                    });

                // Then
                core.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.status_lines(), session.status_at()), (lines as u32, expected));
                    assert_eq!(session.creation_time(), session.activity_time(), "creation sample is shared");
                    assert_eq!(registry.session_key_by_name(b"cache"), Some(key), "session is indexed");
                });

                // When
                core.with_registry_mut(|registry| {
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
                OptionChanges::new(&core).push(b"status-position");

                // Then
                core.with_registry(|registry| {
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
        use super::super::Client;
        use super::*;
        use crate::format::draw::format_draw;
        use crate::terminal::screen::Screen;
        use crate::terminal::screen_write::ScreenWriter;
        use crate::terminal::screen_write::test_support::ScreenOptions;
        use crate::terminal::style::RangeType;

        /// Given a styled status span, when hit-tested, then its end is excluded and a copied range survives redraw.
        #[test]
        fn hit_testing_copies_half_open_ranges() {
            // Given
            let mut client = Client::empty();
            let options = ScreenOptions::install();
            let mut screen = Screen::default();
            screen.init(options.core(), 8, 1, 0);
            let mut writer = ScreenWriter::start(options.core(), &mut screen);
            format_draw(
                &mut writer,
                &GRID_DEFAULT_CELL,
                8,
                b"#[range=window|3]AB#[norange]C",
                Some(
                    client
                        .status_line_mut()
                        .entries[0]
                        .ranges_mut(),
                ),
                false,
            );
            writer.finish();
            // When
            let selected = client
                .status_line()
                .range(1, 0)
                .expect("column inside status range");
            // Then
            assert_eq!(
                (selected.range_type, selected.range_argument, selected.start, selected.end),
                (RangeType::Window, 3, 0, 2),
                "selected {selected:?}"
            );
            assert_eq!(
                client
                    .status_line()
                    .range(2, 0),
                None,
                "range end is excluded"
            );
            assert_eq!(
                client
                    .status_line()
                    .range(0, 5),
                None,
                "unknown row has no range"
            );
            client
                .status_line_mut()
                .entries[0]
                .ranges_mut()
                .clear();
            assert_eq!((selected.start, selected.end), (0, 2), "copied range outlives its cache");
        }

        /// Given a cached status range and overlay screen, when released twice, then both owners are empty.
        #[test]
        fn releasing_status_is_repeatable_and_clears_ranges_and_overlays() {
            // Given
            let options = ScreenOptions::install();
            let mut client = Client::empty();
            let status = client.status_line_mut();
            status
                .screen
                .init(options.core(), 8, 1, 0);
            {
                let mut writer = ScreenWriter::start(options.core(), &mut status.screen);
                format_draw(
                    &mut writer,
                    &GRID_DEFAULT_CELL,
                    8,
                    b"#[range=window|3]AB#[norange]C",
                    Some(status.entries[0].ranges_mut()),
                    false,
                );
                writer.finish();
            }
            status.push_screen(options.core(), 8, 1);
            assert!(
                client
                    .status_line()
                    .range(1, 0)
                    .is_some()
            );
            // When
            client
                .status_line_mut()
                .clear();
            client
                .status_line_mut()
                .clear();
            // Then
            assert!(
                client
                    .status_line()
                    .is_base_screen_active(),
                "overlay storage is released"
            );
            assert_eq!(
                client
                    .status_line()
                    .range(1, 0),
                None,
                "cached ranges are released"
            );
        }
    }

    mod message_alignment {
        use super::*;

        /// Given a large byte message, when escaped, then growth doubles only its literal hashes.
        #[test]
        fn escaping_a_large_message_keeps_nuls_and_binary_bytes() {
            // Given
            let message = b"\xff#\0".repeat(4096);
            // When
            let escaped = super::super::status_message_escape(&message);
            // Then
            assert_eq!(escaped, b"\xff##\0".repeat(4096), "escape growth changed bytes");
        }

        /// Given a byte message containing format markers, when escaped, then only hashes are doubled.
        #[test]
        fn escaping_preserves_non_utf8_and_literal_format_markers() {
            // Given
            let message = b"\xff#{pane_id}##";
            // When
            let escaped = super::super::status_message_escape(message);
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

    #[test]
    fn bottom_status_position_is_signed_when_lines_exceed_client_height() {
        assert_eq!(super::status_bottom_line(2, 5), u32::MAX - 2);
        assert_eq!(super::status_bottom_line(0, 0), 0);
        assert_eq!(super::status_bottom_line(10, 2), 8);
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

        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::{OptionDef, OptionStore};
        use crate::mux::model::SessionKey;

        use super::super::*;

        /// Gives one option its table default in an already-created set.
        fn default_option(core: &CoreState, set: &mut OptionStore, name: &CStr) {
            let definition = OptionDef::find(name.to_bytes()).unwrap_or_else(|| panic!("{name:?} is not known"));
            set.set_default(core, definition);
        }

        /// The options the status line reads beyond the message log's own.
        ///
        /// `status` decides how tall the pushed message screen is, and it is read from
        /// the session options because this client has no session; `extended-keys` is
        /// read by every screen this creates.
        struct StatusOptions;

        impl StatusOptions {
            fn install(state: &CoreState) -> Self {
                {
                    let mut options = state
                        .global_session_options()
                        .borrow_mut();
                    default_option(state, &mut options, c"status");
                }
                {
                    let mut options = state
                        .global_options()
                        .borrow_mut();
                    default_option(state, &mut options, c"extended-keys");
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
            log: MessageLog,
        }

        impl MessageClient {
            fn new(name: &str) -> Self {
                Self::configured(name, |_| None)
            }

            /// Configures a registered client without keeping a registry borrow across setup.
            fn configured(name: &str, configure: impl FnOnce(&CoreState) -> Option<SessionKey>) -> Self {
                let log = MessageLog::new(1000);
                let status_options = StatusOptions::install(log.core());
                let core = log.core();
                let session = configure(core);
                let key = crate::app::server_client::test_support::register_test_client_with_flags_and_session(
                    core,
                    name.as_bytes(),
                    crate::app::server_client::ClientFlags::empty(),
                    session,
                );
                core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("test client");
                    client.forget_fd();
                    let width = client
                        .tty()
                        .size()
                        .width;
                    client
                        .status_line_mut()
                        .init(core, width);
                });

                Self {
                    key,
                    _status_options: status_options,
                    log,
                }
            }

            fn clear(&self) {
                self.state()
                    .with_registry_mut(|registry| {
                        registry
                            .client_mut(self.key)
                            .unwrap()
                            .clear_status_message();
                    });
            }

            fn state(&self) -> &CoreState {
                self.log
                    .core()
            }

            /// The message this client is showing, as the bytes a reader sees, or
            /// `None` when it is showing none.
            fn shown(&self) -> Option<Vec<u8>> {
                self.state()
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .unwrap()
                            .message_string()
                            .map(|message| message.to_vec())
                    })
            }

            fn tty_flags(&self) -> TtyFlags {
                self.state()
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .unwrap()
                            .tty()
                            .flags()
                    })
            }

            /// How many owners the status line has: the message pushes one screen and
            /// has to pop exactly that one back.
            fn screen_references(&self) -> i32 {
                self.state()
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .unwrap()
                            .status_line()
                            .references
                    })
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
                status_message_set(self.state(), Some(self.key), Some(0), false, false, false, build);
            }
        }

        impl Drop for MessageClient {
            fn drop(&mut self) {
                // The registry frees only clients taken out of the attached order and no longer pinned.
                let mut client = self
                    .state()
                    .with_registry_mut(|registry| {
                        assert!(registry.detach_client(self.key));
                        assert_eq!(registry.unpin_client(self.key), Ok(0));
                        registry.remove_client(self.key)
                    })
                    .unwrap();
                client.clear_status_message();
                client
                    .status_line_mut()
                    .clear();
            }
        }

        /// Given a read-only client, when showing and clearing a message, then redraw does not change its policy.
        #[test]
        fn message_redraw_requests_preserve_read_only_state() {
            // Given
            let mut client = MessageClient::new("redraw-flags");
            client
                .state()
                .with_registry_mut(|registry| {
                    registry
                        .client_mut(client.key)
                        .unwrap()
                        .set_read_only(true);
                });
            // When
            client.show(|message| message.bytes(b"shown"));
            // Then
            let flags = client
                .state()
                .with_registry(|registry| {
                    registry
                        .client(client.key)
                        .unwrap()
                        .flags()
                });
            assert!(
                flags.contains(
                    crate::app::server_client::ClientFlags::READ_ONLY
                        | crate::app::server_client::ClientFlags::REDRAW_STATUS
                ),
                "message flags {flags:?}"
            );
            // When
            client.clear();
            // Then
            let flags = client
                .state()
                .with_registry(|registry| {
                    registry
                        .client(client.key)
                        .unwrap()
                        .flags()
                });
            assert!(
                flags.contains(
                    crate::app::server_client::ClientFlags::READ_ONLY
                        | crate::app::server_client::ClientFlags::ALL_REDRAW
                ),
                "clear flags {flags:?}"
            );
        }

        /// Given a zero-height tty, when redraw is requested, then status forces a redraw but a message does not.
        #[test]
        fn zero_height_keeps_status_and_message_redraw_results_distinct() {
            // Given
            let client = MessageClient::new("zero-height-redraw");
            client
                .state()
                .with_registry_mut(|registry| {
                    let tty = registry
                        .client_mut(client.key)
                        .unwrap()
                        .tty_mut();
                    let mut size = tty.size();
                    size.height = 0;
                    tty.set_size(size, tty.cell_pixels());
                });
            // When
            let view = StatusView::new(client.state());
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
                    options.set_default(core, OptionDef::find(name).unwrap());
                }
                let formats = options.set_default(core, OptionDef::find(b"status-format").unwrap());
                formats.array_clear();
                formats
                    .array_set(core, b"0", b"#[range=window|3]AB#[norange]C", false)
                    .unwrap();
                let session = core
                    .sessions()
                    .create(crate::mux::session::SessionInit {
                        prefix: None,
                        name: Some(b"redraw"),
                        cwd: None,
                        environment: Box::default(),
                        options,
                        termios: None,
                    });
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_status_geometry(1, 0);
                });
                Some(session)
            });
            let core = client.state();
            core.with_registry_mut(|registry| {
                let owner = registry
                    .client_mut(client.key)
                    .unwrap();
                let tty = owner.tty_mut();
                tty.set_size(
                    crate::geometry::Size {
                        width: 20,
                        height: 5,
                    },
                    tty.cell_pixels(),
                );
            });
            // When / Then
            let view = StatusView::new(core);
            assert_eq!(view.redraw(client.key), 1, "first status draw changes the screen");
            assert_eq!(view.redraw(client.key), 0, "cached status does not change");
            core.with_registry(|registry| {
                let owner = registry
                    .client(client.key)
                    .unwrap();
                assert_eq!(
                    owner
                        .status_line()
                        .screen
                        .grid()
                        .cell(0, 0)
                        .character
                        .as_bytes(),
                    b"A"
                );
                assert!(
                    owner
                        .status_line()
                        .range(1, 0)
                        .is_some(),
                    "cached status range is present"
                );
            });
            client.show(|message| message.bytes(b"M"));
            let view = StatusView::new(client.state());
            assert_eq!(view.redraw_message(client.key), 1, "message replaces the active screen");
            assert_eq!(view.redraw_message(client.key), 0, "identical message does not change");
            client.clear();
            client
                .state()
                .with_registry(|registry| {
                    let status = registry
                        .client(client.key)
                        .unwrap()
                        .status_line();
                    assert_eq!(
                        status
                            .active_screen()
                            .grid()
                            .cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                });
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

            status_message_set(client.state(), Some(client.key), Some(0), false, true, false, |message| {
                message.bytes(b"stays")
            });

            assert!(
                !client
                    .state()
                    .with_registry(|registry| registry
                        .client(client.key)
                        .unwrap()
                        .message_ignore_keys())
            );
        }

        /// Given a message that ignores keys, when replaced with zero delay, then its key policy stays unchanged.
        #[test]
        fn zero_delay_preserves_an_existing_ignore_keys_policy() {
            // Given
            let client = MessageClient::new("sticky-keys");
            status_message_set(client.state(), Some(client.key), Some(-2), true, true, false, |message| {
                message.bytes(b"first")
            });

            // When
            status_message_set(client.state(), Some(client.key), Some(0), false, false, false, |message| {
                message.bytes(b"\xff")
            });

            // Then
            client
                .state()
                .with_registry(|registry| {
                    let owner = registry
                        .client(client.key)
                        .unwrap();
                    assert!(owner.message_ignore_keys(), "zero delay must preserve the previous key policy");
                    assert!(!owner.message_ignore_styles(), "style policy is replaced on every message");
                });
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
                        core.global_options()
                    } else if definition
                        .scope
                        .contains(crate::config::options::OptionScope::SESSION)
                    {
                        core.global_session_options()
                    } else {
                        core.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(core, definition);
                }
                let session = crate::app::server_client::test_support::session(core, b"plain");
                let window = core
                    .windows()
                    .create_window(80, 24, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, Default::default());
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                crate::mux::layout::layout_init(core, window, pane);
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session
                        .options_mut()
                        .set_number(b"display-time", 91);
                });
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let key = crate::app::server_client::create_client_from_fd(core, socket.into(), &mut driver);
                crate::app::server_client::ClientView::new(core, key).set_session(Some(session));
                let before = tokio::time::Instant::now();

                // When
                status_message_plain(core, Some(key), |message| message.bytes(b"#[fg=red]literal\xff"));
                let after = tokio::time::Instant::now();

                // Then
                core.with_registry(|registry| {
                    let client = registry
                        .client(key)
                        .unwrap();
                    assert_eq!(client.message_string(), Some(bstr::BStr::new(b"#[fg=red]literal\xff")));
                    assert!(client.message_ignore_styles(), "plain messages ignore style markup");
                    assert!(!client.message_ignore_keys(), "plain messages accept keys");
                });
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

            status_message_set(client.state(), Some(client.key), Some(0), false, false, true, |message| {
                message.bytes(b"live")
            });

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
            let log = MessageLog::new(1000);

            status_message_set(log.core(), None, Some(0), false, false, false, |message| {
                message.bytes(b"no client")
            });

            assert_eq!(log.stored(), vec![(b"message: no client".to_vec(), 0)],);
        }
    }
}
