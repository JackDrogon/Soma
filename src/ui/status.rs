use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server::server_add_message;
pub use crate::app::server_client::Client;
use crate::mux::model::{ClientKey, SessionKey};
use crate::platform::bytes::{ByteWriter, try_build_bytes, try_build_c_string};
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
pub struct StatusLine {
    pub screen: Screen,
    pushed: Option<Box<Screen>>,
    pub references: i32,
    pub prompt_cx: u32,
    pub style: Cell,
    pub entries: [StyleLine; 5],
}

impl Default for StatusLine {
    fn default() -> Self {
        Self {
            screen: Screen::default(),
            pushed: None,
            references: 0,
            prompt_cx: 0,
            style: Cell::default(),
            entries: std::array::from_fn(|_| StyleLine::default()),
        }
    }
}

pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const PROMPT_SINGLE: i32 = 1;
pub const PROMPT_INCREMENTAL: i32 = 4;
pub const PROMPT_ACCEPT: i32 = 0x20;
pub const PROMPT_NOFREEZE: i32 = 0x100;

pub const FORMAT_STATUS: i32 = 1;
pub const FORMAT_FORCE: i32 = 2;
pub const FORMAT_NONE: i32 = 0;
pub fn status_timer_start(core: &CoreState, client: ClientKey) {
    let session = core.with_registry(|registry| {
        registry
            .client(client)
            .expect("status client disappeared")
            .session_key()
    });
    core.disarm(DeadlineOwner::Client(client), DeadlineKind::ClientStatus);
    if let Some(session) = session
        && option_number(core, OptionOwner::Session(session), b"status") != 0
    {
        StatusView::new(core).timer_due(client);
    }
}

pub(crate) fn status_handle_deadline(core: &CoreState, client: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(client), "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => StatusView::new(core).timer_due(client),
        DeadlineKind::ClientMessage => core.with_registry_mut(|registry| {
            status_message_clear(
                registry
                    .client_mut(client)
                    .expect("message client disappeared"),
            );
        }),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}

pub fn status_timer_start_all(core: &CoreState) {
    let clients = core.with_registry(|registry| registry.client_keys());
    for client in clients {
        status_timer_start(core, client);
    }
}
pub(crate) fn status_update_cache(core: &CoreState, key: SessionKey) {
    let owner = core.with_registry(|registry| {
        registry
            .session(key)
            .expect("status session disappeared")
            .option_owner()
    });
    let options = core.options(owner);
    let lines = options.number(b"status") as u32;
    let position = if lines == 0 {
        -1
    } else if options.number(b"status-position") == 0 {
        0
    } else {
        1
    };
    core.with_registry_mut(|registry| {
        let session = registry
            .session_mut(key)
            .expect("status session disappeared");
        session.statuslines = lines;
        session.statusat = position;
    });
}
pub(super) fn status_bottom_line(height: u32, lines: u32) -> i32 {
    // A terminal size reply may report fewer rows than the configured status lines.
    height.wrapping_sub(lines) as i32
}

pub fn status_at_line(core: &CoreState, client: &Client) -> i32 {
    if client
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::STATUS_OFF | crate::app::server_client::ClientFlags::CONTROL,
        )
    {
        return -1;
    }
    let (position, lines) = core.with_registry(|registry| {
        let session = registry
            .session(
                client
                    .session_key()
                    .expect("status client has no session"),
            )
            .expect("status session disappeared");
        (session.statusat, session.statuslines)
    });
    if position != 1 {
        return position;
    }
    status_bottom_line(
        client
            .tty
            .height,
        lines,
    )
}
pub fn status_line_size(core: &CoreState, client: &Client) -> u32 {
    if client
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::STATUS_OFF | crate::app::server_client::ClientFlags::CONTROL,
        )
    {
        return 0;
    }
    let Some(session) = client.session_key() else {
        return option_number(core, OptionOwner::GlobalSession, b"status") as u32;
    };
    core.with_registry(|registry| {
        registry
            .session(session)
            .expect("status session disappeared")
            .statuslines
    })
}
/// Copies the matching range so a later status redraw cannot invalidate it.
pub fn status_get_range(client: &Client, column: u32, row: u32) -> Option<StyleRange> {
    let status_line = &client.status;
    let entry = status_line
        .entries
        .get(row as usize)?;
    entry
        .ranges
        .get_range(column)
        .copied()
}
impl StatusLine {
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

    pub(super) fn pop_screen(&mut self) {
        self.references -= 1;
        if self.references == 0 {
            self.pushed = None;
        }
    }
}

pub fn status_init(core: &CoreState, client: &mut Client) {
    let status = &mut client.status;
    status.entries = std::array::from_fn(|_| StyleLine::default());
    status
        .screen
        .init(
            core,
            client
                .tty
                .width,
            1,
            0,
        );
}
pub fn status_free(client: &mut Client) {
    let status = &mut client.status;
    // Reset rather than drop in place: the client's owner drops these fields
    // again when it frees the client.
    for entry in &mut status.entries {
        *entry = StyleLine::default();
    }
    status.pushed = None;
    status
        .screen
        .free();
}
#[cfg(test)]
mod tests {
    use super::{Align, MessageArea};
    use crate::app::core::test_core;
    use crate::terminal::grid::grid_default_cell;
    use crate::terminal::style::Style;

    mod prompt_cursor {
        use super::super::{Client, status_prompt_cursor};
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
                            .options
                            .set_default(&core, OptionDef::find(name).unwrap());
                    }
                    session
                        .options
                        .set_number(b"status-position", position);
                    session
                        .options
                        .set_number(b"message-line", line);
                    session.statuslines = lines;
                });
                let mut client = Box::new(Client::empty());
                client.flags = flags;
                client
                    .tty
                    .height = height;
                client
                    .status
                    .prompt_cx = 7;
                core.with_registry(|registry| client.set_session(registry.session(session)));
                let key = core.with_registry_mut(|registry| {
                    let key = registry
                        .try_insert_client(client)
                        .unwrap_or_else(|_| panic!("client registry full"));
                    registry
                        .client_mut(key)
                        .unwrap()
                        .model_key = Some(key);
                    key
                });

                // When
                let cursor = status_prompt_cursor(&core, key);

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
                    assert_eq!((session.statuslines, session.statusat), (lines as u32, expected));
                    assert_eq!(session.creation_time, session.activity_time, "creation sample is shared");
                    assert_eq!(registry.session_key_by_name(b"cache"), Some(key), "session is indexed");
                });

                // When
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session
                        .options
                        .set_number(b"status", 2);
                    session
                        .options
                        .set_number(b"status-position", 1 - position);
                    session.attached = 7;
                });
                OptionChanges::new(&core).push(b"status-position");

                // Then
                core.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.statuslines, session.statusat), (2, (1 - position) as i32));
                    assert_eq!(session.attached, 0, "resize pass resets attachment count");
                });
            }
        }
    }

    mod mouse_ranges {
        use super::super::{Client, status_get_range};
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
                &grid_default_cell,
                8,
                b"#[range=window|3]AB#[norange]C",
                Some(
                    &mut client
                        .status
                        .entries[0]
                        .ranges,
                ),
                false,
            );
            writer.finish();
            // When
            let selected = status_get_range(&client, 1, 0).expect("column inside status range");
            // Then
            assert_eq!(
                (selected.range_type, selected.range_argument, selected.start, selected.end),
                (RangeType::Window, 3, 0, 2),
                "selected {selected:?}"
            );
            assert_eq!(status_get_range(&client, 2, 0), None, "range end is excluded");
            assert_eq!(status_get_range(&client, 0, 5), None, "unknown row has no range");
            client
                .status
                .entries[0]
                .ranges
                .clear();
            assert_eq!((selected.start, selected.end), (0, 2), "copied range outlives its cache");
        }
    }

    mod message_alignment {
        use super::*;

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
            let mut style = Style::from(grid_default_cell);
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
            let mut style = Style::from(grid_default_cell);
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
        let mut style = Style::from(grid_default_cell);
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
        assert_eq!(super::status_bottom_line(2, 5), -3);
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
        //!
        //! Allocation failure ends the process, so those cases go through the shared
        //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

        use std::ffi::CStr;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::{OptionDef, OptionStore};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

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
                Self::configured(name, |_, _| {})
            }

            /// Configures an owned client before transferring it to the registry.
            fn configured(name: &str, configure: impl FnOnce(&CoreState, &mut Client)) -> Self {
                let log = MessageLog::new(1000, 0);
                let status_options = StatusOptions::install(log.core());
                let core = log.core();
                let mut owner = Box::new(Client::empty());
                owner.name = Some(BString::from(name));
                owner.fd = -1;
                configure(core, &mut owner);
                let key = core.with_registry_mut(|registry| {
                    let key = registry
                        .try_insert_client(owner)
                        .ok()
                        .expect("test client registry");
                    let client = registry
                        .client_mut(key)
                        .expect("test client");
                    client.core_handle = Some(core.handle());
                    client.model_key = Some(key);
                    status_init(core, client);
                    key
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
                        status_message_clear(
                            registry
                                .client_mut(self.key)
                                .unwrap(),
                        );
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
                            .message_string
                            .as_ref()
                            .map(|message| message.to_vec())
                    })
            }

            fn tty_flags(&self) -> TtyFlags {
                self.state()
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .unwrap()
                            .tty
                            .flags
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
                            .status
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
                status_message_set(self.state(), Some(self.key), 0, 0, 0, 0, build);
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
                status_message_clear(&mut client);
                status_free(&mut client);
            }
        }

        /// Given a zero-height tty, when redraw is requested, then status forces a redraw but a message does not.
        #[test]
        fn zero_height_keeps_status_and_message_redraw_results_distinct() {
            // Given
            let client = MessageClient::new("zero-height-redraw");
            client
                .state()
                .with_registry_mut(|registry| {
                    registry
                        .client_mut(client.key)
                        .unwrap()
                        .tty
                        .height = 0;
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
            let mut client = MessageClient::configured("cached-status-redraw", |core, owner| {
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
                    session.statuslines = 1;
                    session.statusat = 0;
                    owner.set_session(Some(session));
                });
            });
            let core = client.state();
            core.with_registry_mut(|registry| {
                let owner = registry
                    .client_mut(client.key)
                    .unwrap();
                owner
                    .tty
                    .width = 20;
                owner
                    .tty
                    .height = 5;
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
                        .status
                        .screen
                        .grid()
                        .cell(0, 0)
                        .character
                        .as_bytes(),
                    b"A"
                );
                assert!(status_get_range(owner, 1, 0).is_some(), "cached status range is present");
            });
            client.show(|message| message.bytes(b"M"));
            let view = StatusView::new(client.state());
            assert_eq!(view.redraw_message(client.key), 1, "message replaces the active screen");
            assert_eq!(view.redraw_message(client.key), 0, "identical message does not change");
            client.clear();
            client
                .state()
                .with_registry(|registry| {
                    let status = &registry
                        .client(client.key)
                        .unwrap()
                        .status;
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

            status_message_set(client.state(), Some(client.key), 0, 0, 1, 0, |message| message.bytes(b"stays"));

            assert!(
                !client
                    .state()
                    .with_registry(|registry| registry
                        .client(client.key)
                        .unwrap()
                        .message_ignore_keys)
            );
        }

        /// `no_freeze` is the one caller-selected part of the terminal state: the
        /// cursor is hidden either way, but the pane under the message keeps running
        /// visibly.
        #[test]
        fn a_message_can_leave_the_terminal_unfrozen() {
            let client = MessageClient::new("no-freeze");

            status_message_set(client.state(), Some(client.key), 0, 0, 0, 1, |message| message.bytes(b"live"));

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
            let log = MessageLog::new(1000, 0);

            status_message_set(log.core(), None, 0, 0, 0, 0, |message| message.bytes(b"no client"));

            assert_eq!(log.stored(), vec![(b"message: no client".to_vec(), 0)],);
        }

        /// Bytes the child's message carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6143;

        const CHILD_ENV: &str = "SOMA_STATUS_MESSAGE_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "ui::status::tests::status_message::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-status-message-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Building the message is the first of the two allocations that replaced
        /// `xvasprintf`, and it reports what `xvasprintf` reported.
        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            prove_fatal("status-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// The second: the assembled bytes are copied into the independent
        /// buffer the client goes on to own.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("status-message-nul", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the payload or the harness.
        #[test]
        fn showing_a_message_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("status-message-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never recorded its message",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} recorded a message after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        /// The child shows one large message to no client, which is the shortest path
        /// through both message allocations.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            log_add_level();
            log_open(b"status-message-allocation");

            let log = MessageLog::new(1000, 0);

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            arm_interposer();
            status_message_set(log.core(), None, 0, 0, 0, 0, |message| message.bytes(&text));

            let mut expected = b"message: ".to_vec();
            expected.extend_from_slice(&text);
            assert_eq!(log.stored(), vec![(expected, 0)], "the message did not reach the server log",);
            std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
        }
    }
}

pub(super) fn status_message_escape(message: &[u8]) -> bstr::BString {
    let escaped = try_build_bytes(|escaped| {
        for &byte in message {
            if byte == b'#' {
                escaped.bytes(b"#");
            }
            escaped.bytes(&[byte]);
        }
    })
    .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    bstr::BString::new(escaped)
}

fn log_status_message(core: &CoreState, name: Option<&[u8]>, text: &[u8]) {
    server_add_message(core, |message| {
        if let Some(name) = name {
            message.bytes(name);
            message.bytes(b" ");
        }
        message.bytes(b"message: ");
        message.bytes(text);
    });
}
/// Shows one message on a client's status line, replacing whatever it was
/// showing.
///
/// An absent client records the message only in
/// the server log, which is what a command run without a client produces.
///
/// `delay` is how long the message stays, in milliseconds. `-1` asks the
/// session's `display-time`. A zero delay does not arm a new deadline or update
/// `message_ignore_keys`; any earlier deadline and key policy remain in effect.
pub(crate) fn status_message_set(
    core: &CoreState,
    client_key: Option<ClientKey>,
    mut delay: i32,
    ignore_styles: i32,
    ignore_keys: i32,
    no_freeze: i32,
    build: impl FnOnce(&mut ByteWriter),
) {
    let mut text =
        try_build_c_string(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    text.pop();
    let text = BString::from(text);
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
        status_message_clear(client);
        client
            .status
            .push_screen(
                core,
                client
                    .tty
                    .width,
                lines,
            );
        (BString::from(client.name()), client.session_key())
    });
    log_status_message(core, Some(&name), &text);
    if delay == -1 {
        delay = option_number(
            core,
            OptionOwner::Session(session.expect("message client has no session")),
            b"display-time",
        ) as i32;
    }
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
        client.message_string = Some(text);
        if delay != 0 {
            client.message_ignore_keys = ignore_keys != 0;
        }
        client.message_ignore_styles = ignore_styles != 0;
        if no_freeze == 0 {
            client
                .tty
                .flags |= TtyFlags::FREEZE;
        }
        client
            .tty
            .flags |= TtyFlags::NO_CURSOR;
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
    });
}

/// Stops showing a message and releases it. Doing this to a client that has no
/// message must stay free, because every key press reaches it.
pub(crate) fn status_message_clear(client: &mut Client) {
    if client
        .message_string
        .take()
        .is_none()
    {
        return;
    }
    // A prompt is still using the frozen terminal it shares with the message.
    if client
        .prompt
        .is_none()
    {
        client
            .tty
            .flags
            .remove(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
    }
    client
        .flags
        .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
    client
        .status
        .pop_screen();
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

pub(crate) fn status_prompt_cursor(core: &CoreState, key: ClientKey) -> crate::geometry::Point {
    let x = core.with_registry(|registry| {
        registry
            .client(key)
            .expect("prompt cursor client disappeared")
            .status
            .prompt_cx
    });
    crate::geometry::Point {
        x,
        y: StatusView::new(core).prompt_screen_line(key),
    }
}
