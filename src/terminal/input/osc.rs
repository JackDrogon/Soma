use super::*;
use crate::app::server_actions::ServerActions;
use std::time::{SystemTime, UNIX_EPOCH};

/// OSC command execution, including titles, hyperlinks and shell integration.
pub(in crate::terminal::input) struct OscDispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> OscDispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    /// The end of an OSC string: `Ps;Pt`, dispatched on the number.
    pub(in crate::terminal::input) fn exit_osc(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        // The handlers below reach back into the parser, so they work on a copy.
        let payload = self
            .parser
            .string_buffer
            .as_c_str()
            .to_owned();
        let bytes = payload.to_bytes();
        if !bytes
            .first()
            .is_some_and(u8::is_ascii_digit)
        {
            return;
        }
        let end = if self
            .parser
            .input_end
            == InputTerminator::INPUT_END_ST
        {
            "ST"
        } else {
            "BEL"
        };
        crate::log_debug!("input_exit_osc: \"{}\" (end {end})", LogBytes(bytes));

        let digits = bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        // Wraps like C: OSC numbers accumulate in a u32, so 4294967300 selects OSC 4.
        let option = bytes[..digits]
            .iter()
            .fold(0u32, |option, &digit| {
                option
                    .wrapping_mul(10)
                    .wrapping_add(u32::from(digit - b'0'))
            });
        let argument_start = match bytes.get(digits) {
            None => digits,
            Some(b';') => digits + 1,
            Some(_) => return,
        };
        let argument = &bytes[argument_start..];
        let pane = self
            .parser
            .pane_key();
        match option {
            0 | 2 => self.set_title(writer, argument),
            4 => ColourRequests::new(self.parser).osc_4(writer, argument),
            7 => {
                if pane.is_some()
                    && writer
                        .screen_mut()
                        .set_path(argument, true)
                {
                    let window = self
                        .parser
                        .window_key(writer.core())
                        .expect("OSC pane window key");
                    let core = writer.core();
                    writer.released(|| {
                        ServerActions::new(core).redraw_window_borders(window);
                        ServerActions::new(core).status_window(window);
                    });
                }
            }
            8 => self.osc_8(writer, argument),
            9 => self.osc_9(writer, argument),
            10 => ColourRequests::new(self.parser).osc_10(writer, argument),
            11 => ColourRequests::new(self.parser).osc_11(writer, argument),
            12 => ColourRequests::new(self.parser).osc_12(writer, argument),
            52 => {
                let core = writer.core();
                writer.released(|| ClipboardRequests::new(core, self.parser).osc_52(argument));
            }
            104 => ColourRequests::new(self.parser).osc_104(writer, argument),
            110 => ColourRequests::new(self.parser).osc_110(writer, argument),
            111 => ColourRequests::new(self.parser).osc_111(writer, argument),
            112 => reset_cursor_colour(writer, argument),
            133 => self.osc_133(writer, argument),
            _ => crate::log_debug!("input_exit_osc: unknown '{option}'"),
        }
    }

    /// OSC 0 or 2 and APC: sets the pane title if `allow-set-title` is on.
    pub(in crate::terminal::input) fn set_title(&mut self, writer: &mut ScreenWriter<'_>, title: &[u8]) {
        if let Some(pane) = self
            .parser
            .pane_key()
            && self
                .parser
                .option_number(writer.core(), b"allow-set-title")
                != 0
            && writer
                .screen_mut()
                .set_title(title, true)
        {
            let core = writer.core();
            writer.released(|| {
                input_fire_pane_title_changed(core, pane, title);
                let window = self
                    .parser
                    .window_key(core)
                    .expect("titled pane window key");
                ServerActions::new(core).redraw_window_borders(window);
                ServerActions::new(core).status_window(window);
            });
        }
    }

    /// OSC 8: starts or ends the hyperlink printed text carries.
    pub(in crate::terminal::input) fn osc_8(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let cell = &mut self
            .parser
            .cell
            .cell;
        let (id, uri) = match parse_osc_8(payload) {
            None => {
                crate::log_debug!("bad OSC 8 {}", LogBytes(payload));
                return;
            }
            Some(HyperlinkRequest::End) => {
                cell.link = None;
                return;
            }
            Some(HyperlinkRequest::Start {
                id,
                uri,
            }) => (id, uri),
        };
        let screen = writer.screen();
        let hyperlinks = screen
            .hyperlinks()
            .expect("a live screen has a hyperlink registry");
        cell.link = hyperlinks.put(uri, id);
        // tmux logs "no link" as 0.
        let logged_link = cell
            .link
            .map_or(0, u32::from);
        match id {
            None => crate::log_debug!("hyperlink (anonymous) {} = {logged_link}", LogBytes(uri)),
            Some(id) => crate::log_debug!("hyperlink (id={}) {} = {logged_link}", LogBytes(id), LogBytes(uri),),
        }
    }

    /// OSC 9;4: the progress bar.
    pub(in crate::terminal::input) fn osc_9(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let (state, progress) = match parse_osc_9(payload) {
            ProgressRequest::Set(state, progress) => (state, progress),
            ProgressRequest::Ignored => return,
            ProgressRequest::Malformed => {
                crate::log_debug!("bad OSC 9;4 {}", LogBytes(payload));
                return;
            }
        };
        writer
            .screen_mut()
            .set_progress_bar(state, progress);
        if let Some(window) = self
            .parser
            .window_key(writer.core())
        {
            let core = writer.core();
            writer.released(|| {
                ServerActions::new(core).redraw_window_borders(window);
                ServerActions::new(core).status_window(window);
            });
        }
    }

    /// OSC 133: shell integration marks on the cursor line (A prompt, B
    /// command, C output, D finished) and the events they fire.
    pub(in crate::terminal::input) fn osc_133(&mut self, writer: &mut ScreenWriter<'_>, payload: &[u8]) {
        let pane = self
            .parser
            .pane_key();
        let screen = writer.screen();
        let cursor = screen.cursor();
        let line_index = cursor.y
            + screen
                .grid()
                .history_size();
        let line_exists = {
            let grid = screen.grid();
            line_index < grid.history_size() + grid.height()
        };
        // Marks keep the column in 16 bits, as tmux does.
        let column = cursor.x as u16;
        match payload.first() {
            Some(b'A' | b'N') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_prompt(column);
                }
                if let Some(pane) = pane {
                    let now = wall_clock_seconds();
                    let core = writer.core();
                    core.with_registry_mut(|registry| {
                        registry
                            .pane_mut(pane)
                            .expect("prompt pane is registered")
                            .mark_prompt(now);
                    });
                    writer.released(|| {
                        core.events()
                            .fire(Notification::PaneShellPrompt(NotificationData::for_pane_key(core, pane)));
                    });
                }
            }
            Some(b'P') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.mark_prompt(column, osc_133_is_secondary_prompt(payload));
                }
            }
            Some(b'B' | b'I') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_command(column);
                }
            }
            Some(b'C') => {
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.start_output(column);
                }
                if let Some(pane) = pane {
                    let now = wall_clock_seconds();
                    let core = writer.core();
                    core.with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(pane)
                            .expect("command pane is registered");
                        pane.start_command(now);
                    });
                    writer.released(|| input_fire_command_event(core, pane, PaneCommandNotification::Started));
                }
            }
            Some(b'D') => {
                let status = osc_133_exit_status(payload);
                if let Some(pane) = pane {
                    let now = wall_clock_seconds();
                    let core = writer.core();
                    core.with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(pane)
                            .expect("command pane is registered");
                        pane.finish_command(now, status);
                    });
                    writer.released(|| input_fire_command_event(core, pane, PaneCommandNotification::Finished));
                }
                if line_exists {
                    let line = writer
                        .screen_mut()
                        .grid_mut()
                        .line_mut(line_index);
                    line.end_output(column, status);
                }
            }
            _ => {}
        }
    }
}

pub(in crate::terminal::input) fn input_fire_pane_title_changed(core: &CoreState, pane: PaneKey, title: &[u8]) {
    let mut target = FindState::default();
    let mut payload = NotificationData::new();
    target.fill_from_pane(core, pane, crate::command::cmd_find::FindFlags::empty());
    payload.set_target_keys(core, &target);
    payload.set_pane_key(core, b"pane", pane);
    let window = core.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("titled pane is registered");
        pane.window_key()
            .expect("titled pane has a window")
    });
    payload.set_window_key(core, b"window", window);
    payload.set(b"new_title", title);
    core.events()
        .fire(Notification::PaneTitleChanged(payload));
}

/// What an OSC 8 payload (`params;uri`) asks of the current hyperlink.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::terminal::input) enum HyperlinkRequest<'a> {
    /// An empty URI ends the link.
    End,
    /// Starts a link, named by the `id=` parameter if there is one.
    Start {
        id: Option<&'a [u8]>,
        uri: &'a [u8],
    },
}

/// Reads an OSC 8 payload; none without the `;` or with a second `id=`.
/// Parameters are `:`-separated, and an `id=` with nothing after it is
/// ignored.
pub(in crate::terminal::input) fn parse_osc_8(payload: &[u8]) -> Option<HyperlinkRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (parameters, uri) = (&payload[..separator], &payload[separator + 1..]);
    let mut id = None;
    for parameter in parameters.split(|&byte| byte == b':') {
        if parameter.len() > 3 && parameter.starts_with(b"id=") {
            if id.is_some() {
                return None;
            }
            id = Some(&parameter[3..]);
        }
    }
    Some(if uri.is_empty() {
        HyperlinkRequest::End
    } else {
        HyperlinkRequest::Start {
            id,
            uri,
        }
    })
}

/// What an OSC 9 payload asks of the progress bar.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::terminal::input) enum ProgressRequest {
    /// Not ConEmu's `9;4`, or nothing after it.
    Ignored,
    Malformed,
    /// A state with its percentage, -1 when it gave none.
    Set(ProgressBarState, i32),
}

/// Reads an OSC 9 payload: `4;state[;percentage]`, state 0 to 4 and the
/// percentage at most 100.
pub(in crate::terminal::input) fn parse_osc_9(payload: &[u8]) -> ProgressRequest {
    let Some(rest) = payload.strip_prefix(b"4") else {
        return ProgressRequest::Ignored;
    };
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Ignored;
    }
    let Some(rest) = rest.strip_prefix(b";") else {
        return ProgressRequest::Ignored;
    };
    let Some((&state, rest)) = rest
        .split_first()
        .filter(|(state, _)| state.is_ascii_digit())
    else {
        return ProgressRequest::Malformed;
    };
    let Ok(state) = ProgressBarState::try_from(u32::from(state - b'0')) else {
        return ProgressRequest::Malformed;
    };
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Set(state, -1);
    }
    let Some(percentage) = rest.strip_prefix(b";") else {
        return ProgressRequest::Malformed;
    };
    let digits = percentage
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let mut progress: i32 = 0;
    // tmux checks before each digit, so the value stays small.
    for &digit in &percentage[..digits] {
        if progress > 100 {
            return ProgressRequest::Malformed;
        }
        progress = progress * 10 + i32::from(digit - b'0');
    }
    if digits != percentage.len() || progress > 100 {
        return ProgressRequest::Malformed;
    }
    ProgressRequest::Set(state, progress)
}

/// The exit status an OSC 133;D mark (`D;status[;key=value...]`) carries: 0
/// when there is none or the first field is a `key=value`, 255 when it is
/// not a number up to 255.
pub(in crate::terminal::input) fn osc_133_exit_status(payload: &[u8]) -> u8 {
    let Some(rest) = payload
        .get(1..)
        .and_then(|rest| rest.strip_prefix(b";"))
    else {
        return 0;
    };
    let field = rest
        .split(|&byte| byte == b';')
        .next()
        .unwrap_or_default();
    if field.is_empty() || field.contains(&b'=') {
        return 0;
    }
    match strtonum(field, 0, 255) {
        Ok(status) => status as u8,
        Err(_) => 255,
    }
}

/// Whether an OSC 133;P mark has `k=s`, a secondary (continuation) prompt.
/// tmux only looks at the first `;k=s`.
pub(in crate::terminal::input) fn osc_133_is_secondary_prompt(payload: &[u8]) -> bool {
    const KIND: &[u8] = b";k=s";
    payload
        .windows(KIND.len())
        .position(|window| window == KIND)
        .is_some_and(|start| matches!(payload.get(start + KIND.len()), None | Some(b';')))
}

pub(in crate::terminal::input) enum PaneCommandNotification {
    Started,
    Finished,
}

pub(in crate::terminal::input) fn input_fire_command_event(
    core: &CoreState,
    pane: PaneKey,
    kind: PaneCommandNotification,
) {
    let (window, start_time, end_time, status, running) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("command pane is registered");
        (
            pane.window_key()
                .expect("command pane has a window"),
            pane.command_start_time(),
            pane.command_end_time(),
            pane.command_status(),
            pane.flags()
                .contains(PaneFlags::CMDRUNNING),
        )
    });
    let mut target = FindState::default();
    let mut payload = NotificationData::new();
    target.fill_from_pane(core, pane, crate::command::cmd_find::FindFlags::empty());
    payload.set_target_keys(core, &target);
    if let Some(session) = target.session_key() {
        payload.set_session_key(core, b"session", session);
    }
    let window_index = core.with_registry(|registry| {
        target
            .winlink_key()
            .and_then(|key| registry.winlink(key))
            .map(|winlink| winlink.index())
    });
    if let Some(index) = window_index {
        payload.set_int(b"window_index", index);
    }
    payload.set_window_key(core, b"window", window);
    payload.set_pane_key(core, b"pane", pane);
    if let Some(status) = status {
        payload.set_int(b"command_status", i32::from(status));
    }
    if start_time != 0 {
        payload.set_time(b"command_start_time", start_time);
    }
    if end_time != 0 {
        payload.set_time(b"command_end_time", end_time);
    }
    if start_time != 0 {
        // A running command lasts until now; a clock that went back counts as 0.
        let until = if running { wall_clock_seconds() } else { end_time };
        let duration = until.max(start_time) - start_time;
        // C reports the duration in a u_int: the low 32 bits.
        payload.set_uint(b"command_duration", duration as u32);
    }
    let notification = match kind {
        PaneCommandNotification::Started => Notification::PaneCommandStarted(payload),
        PaneCommandNotification::Finished => Notification::PaneCommandFinished(payload),
    };
    core.events()
        .fire(notification);
}

/// Whole Unix seconds, with pre-epoch samples rounded down like time(2).
fn wall_clock_seconds() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs() as i64,
        Err(before_epoch) => {
            let elapsed = before_epoch.duration();
            -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::input::test_support::PaneFixture;

    mod exit_status {
        use super::*;

        /// Given absent, keyed and numeric completion fields, when decoded, then missing means zero and invalid means 255.
        #[test]
        fn completion_fields_keep_default_and_byte_limits() {
            // Given
            for (payload, status) in [
                (b"D".as_slice(), 0),
                (b"D;", 0),
                (b"D;key=value", 0),
                (b"D;0", 0),
                (b"D;42;key=value", 42),
                (b"D;255", 255),
                (b"D;256", 255),
                (b"D;-1", 255),
                (b"D;no", 255),
            ] {
                // When / Then
                assert_eq!(osc_133_exit_status(payload), status, "{payload:?}");
            }
        }
    }

    mod shell_integration {
        use super::*;

        /// Given a finished command, when output starts again, then its end time and status are reset.
        #[test]
        fn starting_again_forgets_the_previous_result() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("test runtime");
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]133;C\x07\x1b]133;D;42\x07");
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(pane.command_status(), Some(42), "finished status");
                    assert!(pane.command_end_time() > 0, "finished timestamp");
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::CMDRUNNING),
                        "finished flag"
                    );
                });

            // When
            fixture.parse(b"\x1b]133;C\x07");

            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(pane.command_start_time() > 0, "started timestamp");
                    assert_eq!(pane.command_end_time(), 0, "previous end time");
                    assert_eq!(pane.command_status(), None, "previous status");
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::CMDRUNNING),
                        "running flag"
                    );
                });
        }

        /// Given a running command, when an invalid status arrives, then it finishes with status 255.
        #[test]
        fn malformed_exit_status_finishes_the_command() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("test runtime");
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]133;C\x07");

            // When
            fixture.parse(b"\x1b]133;D;256\x07");

            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(pane.command_status(), Some(255), "malformed status");
                    assert!(pane.command_end_time() > 0, "finished timestamp");
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::CMDRUNNING),
                        "finished flag"
                    );
                });
        }

        /// Given a new pane, when a prompt mark arrives, then only its prompt timestamp changes.
        #[test]
        fn prompt_mark_does_not_start_a_command() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("test runtime");
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);

            // When
            fixture.parse(b"\x1b]133;A\x07");

            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(pane.last_prompt_time() > 0, "prompt timestamp");
                    assert_eq!(pane.command_start_time(), 0, "command timestamp");
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::CMDRUNNING),
                        "command flag"
                    );
                });
        }
    }
}
