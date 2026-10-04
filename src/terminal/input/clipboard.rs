use super::*;

/// Clipboard operations, borrowing the parser's pane or popup client and reply queue.
pub(in crate::terminal::input) struct ClipboardRequests<'a> {
    core: &'a CoreState,
    parser: &'a mut InputParser,
}

impl<'a> ClipboardRequests<'a> {
    pub(in crate::terminal::input) fn new(core: &'a CoreState, parser: &'a mut InputParser) -> Self {
        Self {
            core,
            parser,
        }
    }

    /// OSC 52 with `?`: answers with the top paste buffer, or asks the outer
    /// terminal, as `get-clipboard` says. `selection` is the first one named.
    pub(in crate::terminal::input) fn osc_52_reply(&mut self, selection: u8) {
        let core = self.core;
        let state = core
            .options(OptionOwner::Global)
            .number(b"get-clipboard");
        match state {
            0 => {}
            1 => {
                let Some(buffer) = paste_get_top(core) else {
                    return;
                };
                let end = self
                    .parser
                    .input_end;
                self.reply_clipboard(buffer.data(), end, selection);
            }
            _ => {
                let end = self
                    .parser
                    .input_end;
                ReplyDispatch::new(core, self.parser)
                    .add_request(InputRequestKind::INPUT_REQUEST_CLIPBOARD, end.0 as i32);
            }
        }
    }

    /// OSC 52: sets the clipboard, when `set-clipboard` is `on`, or queries it.
    pub(in crate::terminal::input) fn osc_52(&mut self, payload: &[u8]) {
        let core = self.core;
        if core
            .options(OptionOwner::Global)
            .number(b"set-clipboard")
            != 2
        {
            return;
        }
        let Some(request) = parse_osc_52(payload) else {
            return;
        };
        if request.data == b"?" {
            self.osc_52_reply(request.selections[0]);
            return;
        }

        let capacity = request
            .data
            .len()
            .div_ceil(4)
            * 3;
        // The decoder needs initialized storage, as did the previous malloc adapter.
        let mut decoded = vec![0; capacity];
        let Some(length) = b64_pton(request.data, &mut decoded) else {
            return;
        };
        decoded.truncate(length);

        if let Some(pane) = self
            .parser
            .pane_key()
        {
            let mut writer = ScreenWriter::start_visible(core, pane);
            // C narrows the clipboard length to u32 before writing to pane terminals.
            let clipboard_length = length as u32 as usize;
            let selections = c_string_bytes(&request.selections);
            writer.set_selection(&request.selections[..=selections.len()], &decoded[..clipboard_length]);
            writer.finish();
            drop(writer);
            Events::new(core).fire(Notification::PaneSetClipboard(NotificationData::for_pane_key(core, pane)));
        } else {
            let InputOwner::Screen {
                client: Some(client),
                ..
            } = self
                .parser
                .owner
            else {
                return;
            };
            dispatch_client_tty_output(
                core,
                client,
                TtyOutputCommand::Selection(c_string_bytes(&request.selections), &decoded),
            );
        }
        crate::app::paste::paste_add_bytes(core, None, decoded);
    }

    /// Answers an OSC 52 query with `data` in base64, naming `selection` unless
    /// it is 0.
    pub(in crate::terminal::input) fn reply_clipboard(
        &mut self,
        data: &[u8],
        end: InputTerminator,
        selection: u8,
    ) {
        let mut encoded = Vec::new();
        if !data.is_empty() {
            // tmux refuses data whose encoding would not fit an int.
            if data.len() >= i32::MAX as usize * 3 / 4 - 1 {
                return;
            }
            let size = 4 * data
                .len()
                .div_ceil(3)
                + 1;
            encoded.reserve_exact(size);
            encoded.resize(size, 0);
            let Some(length) = b64_ntop(data, &mut encoded) else {
                return;
            };
            encoded.truncate(length);
        }
        ReplyDispatch::new(self.core, self.parser).write_reply(b"\x1B]52;");
        if selection != 0 {
            ReplyDispatch::new(self.core, self.parser).write_reply(&[selection]);
        }
        ReplyDispatch::new(self.core, self.parser).write_reply(b";");
        if !encoded.is_empty() {
            ReplyDispatch::new(self.core, self.parser).write_reply(&encoded);
        }
        ReplyDispatch::new(self.core, self.parser).write_reply(end.terminator());
    }

    /// The outer terminal answered a clipboard request: passes the data on, and
    /// with `get-clipboard` at `both` also keeps it as a paste buffer.
    pub(in crate::terminal::input) fn request_clipboard_reply(
        &mut self,
        request: &InputRequest,
        data: &[u8],
        selection: u8,
    ) {
        let core = self.core;
        let state = core
            .options(OptionOwner::Global)
            .number(b"get-clipboard");
        if state == 0 || state == 1 {
            return;
        }
        if state == 3 {
            if data.is_empty() {
                crate::fatalx!("xmalloc: zero size");
            }
            crate::app::paste::paste_add_bytes(core, None, data.to_vec());
        }
        // A clipboard request keeps the terminator of the query in its index.
        let end = if request.index == InputTerminator::INPUT_END_BEL.0 as i32 {
            InputTerminator::INPUT_END_BEL
        } else {
            InputTerminator::INPUT_END_ST
        };
        self.reply_clipboard(data, end, selection);
    }
}

/// The selections an OSC 52 may name: clipboard, primary, secondary, select
/// and the cut buffers.
pub(in crate::terminal::input) const CLIPBOARD_SELECTIONS: &[u8] = b"cpqs01234567";

/// An OSC 52 payload (`selections;data`).
#[derive(Debug, PartialEq, Eq)]
pub(in crate::terminal::input) struct ClipboardRequest<'a> {
    /// Each valid selection named, once, in order, NUL-terminated like
    /// tmux's `clip`.
    pub(in crate::terminal::input) selections: [u8; CLIPBOARD_SELECTIONS.len() + 1],
    /// Base64 text, or `?` for a query.
    pub(in crate::terminal::input) data: &'a [u8],
}

/// Reads an OSC 52 payload; none without the `;` or with no data after it.
pub(in crate::terminal::input) fn parse_osc_52(payload: &[u8]) -> Option<ClipboardRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (names, data) = (&payload[..separator], &payload[separator + 1..]);
    if data.is_empty() {
        return None;
    }
    crate::log_debug!("input_osc_52_parse: {}", LogBytes(data));
    let mut selections = [0; CLIPBOARD_SELECTIONS.len() + 1];
    let mut count = 0;
    for &name in names {
        if CLIPBOARD_SELECTIONS.contains(&name) && !selections[..count].contains(&name) {
            selections[count] = name;
            count += 1;
        }
    }
    crate::log_debug!("input_osc_52_parse: {} {}", LogBytes(names), LogBytes(&selections[..count]));
    Some(ClipboardRequest {
        selections,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::input::test_support::PaneFixture;
    use crate::terminal::screen::Screen;
    use crate::terminal::tty::TtyFlags;

    mod osc52 {
        use super::*;

        /// Given binary clipboard data, when a later base64 payload is malformed, then the saved bytes stay.
        #[test]
        fn malformed_base64_preserves_the_previous_binary_clipboard() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            clipboard_terminal(&fixture);
            fixture.parse(b"\x1b]52;c;AP8=\x1b\\");
            let output = fixture.tty_bytes(0);
            // When
            fixture.parse(b"\x1b]52;c;!!!!\x1b\\");
            // Then
            assert_eq!(
                paste_get_top(fixture.core())
                    .unwrap()
                    .data(),
                b"\0\xff"
            );
            assert_eq!(fixture.tty_bytes(0), output, "invalid base64 produced clipboard output");
        }

        const GOLDEN_OSC52: &[u8] = b"S1;Mc;eA==;";
        const GOLDEN_OSC52_MODE: &[u8] = b"S1;Mc;eA==;";

        /// An attached terminal accepting clipboard writes from its pane.
        fn clipboard_terminal(fixture: &PaneFixture) {
            let core = fixture.core();
            core.global_options()
                .borrow_mut()
                .set_number(b"set-clipboard", 2);
            core.with_registry_mut(|registry| {
                for key in registry.client_keys() {
                    let tty = registry
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    tty.term_mut()
                        .apply(b"Ms=M%p1%s;%p2%s;", false);
                    tty.insert_flags(TtyFlags::STARTED);
                }
            });
        }

        /// Given an attached client, when OSC 52 sets the clipboard, then its TTY and paste buffer receive it.
        #[test]
        fn reaches_attached_clients() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            clipboard_terminal(&fixture);

            // When
            fixture.parse(b"\x1b]52;c;eA==\x1b\\");

            // Then
            assert_eq!(fixture.tty_bytes(0), GOLDEN_OSC52, "OSC 52 TTY changed");
            assert_eq!(
                paste_get_top(fixture.core())
                    .unwrap()
                    .data(),
                b"x"
            );
        }

        /// Given a visible mode, when OSC 52 sets the clipboard, then selection output uses that screen.
        #[test]
        fn mode_screen_takes_the_selection() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            clipboard_terminal(&fixture);
            let mut screen = Screen::default();
            screen.init(fixture.core(), 20, 5, 0);
            crate::mux::window::test_support::install_mode_screen(fixture.core(), fixture.pane(), screen);

            // When
            fixture.parse(b"\x1b]52;c;eA==\x1b\\");

            // Then
            assert_eq!(fixture.tty_bytes(0), GOLDEN_OSC52_MODE, "mode OSC 52 TTY changed");
            assert_eq!(
                paste_get_top(fixture.core())
                    .unwrap()
                    .data(),
                b"x"
            );
        }
    }
}
