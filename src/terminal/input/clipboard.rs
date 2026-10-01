#![allow(unsafe_code)]

use super::*;

/// Clipboard operations, borrowing the parser's pane or popup client and reply queue.
pub(in crate::terminal::input) struct ClipboardRequests<'a> {
    parser: &'a mut InputParser,
}

impl<'a> ClipboardRequests<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    /// OSC 52 with `?`: answers with the top paste buffer, or asks the outer
    /// terminal, as `get-clipboard` says. `selection` is the first one named.
    pub(in crate::terminal::input) fn osc_52_reply(&mut self, selection: u8) {
        let core = self
            .parser
            .core();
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
                ReplyDispatch::new(self.parser)
                    .add_request(InputRequestKind::INPUT_REQUEST_CLIPBOARD, end.0 as i32);
            }
        }
    }

    /// OSC 52: sets the clipboard, when `set-clipboard` is `on`, or queries it.
    pub(in crate::terminal::input) fn osc_52(&mut self, payload: &[u8]) {
        let core = self
            .parser
            .core();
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
        let mut decoded = Vec::new();
        if decoded
            .try_reserve_exact(capacity)
            .is_err()
        {
            crate::fatal!(Errno::ENOMEM, "xmalloc: allocating {capacity} bytes");
        }
        // The decoder needs initialized storage, as did the previous malloc adapter.
        decoded.resize(capacity, 0);
        let Some(length) = b64_pton(request.data, &mut decoded) else {
            return;
        };
        decoded.truncate(length);

        // SAFETY: the remaining screen and TTY adapters use the live pane/popup owner
        // bound at parser creation; no registry guard spans their synchronous output.
        unsafe {
            let pane_pointer = self
                .parser
                .pane();
            if pane_pointer.is_null() {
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
            } else {
                let pane = &mut *pane_pointer;
                let mut writer = ScreenWriter::start_pane(core, pane.model_key(), &mut *pane.screen());
                // C narrows the clipboard length to u32 before writing to pane terminals.
                let clipboard_length = length as u32 as usize;
                let selections = c_string_bytes(&request.selections);
                writer.set_selection(&request.selections[..=selections.len()], &decoded[..clipboard_length]);
                writer.finish();
                Events::new(core).fire(Notification::PaneSetClipboard(NotificationData::for_pane_key(
                    core,
                    pane.model_key(),
                )));
            }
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
            if data.len() >= INT_MAX as usize * 3 / 4 - 1 {
                return;
            }
            let size = 4 * data
                .len()
                .div_ceil(3)
                + 1;
            if encoded
                .try_reserve_exact(size)
                .is_err()
            {
                crate::fatal!(Errno::ENOMEM, "xmalloc: allocating {size} bytes");
            }
            encoded.resize(size, 0);
            let Some(length) = b64_ntop(data, &mut encoded) else {
                return;
            };
            encoded.truncate(length);
        }
        ReplyDispatch::new(self.parser).write_reply(b"\x1B]52;");
        if selection != 0 {
            ReplyDispatch::new(self.parser).write_reply(&[selection]);
        }
        ReplyDispatch::new(self.parser).write_reply(b";");
        if !encoded.is_empty() {
            ReplyDispatch::new(self.parser).write_reply(&encoded);
        }
        ReplyDispatch::new(self.parser).write_reply(end.terminator());
    }

    /// The outer terminal answered a clipboard request: passes the data on, and
    /// with `get-clipboard` at `both` also keeps it as a paste buffer.
    pub(in crate::terminal::input) fn request_clipboard_reply(
        &mut self,
        request: &InputRequest,
        data: &[u8],
        selection: u8,
    ) {
        let core = self
            .parser
            .core();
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
            let mut copy = Vec::new();
            if copy
                .try_reserve_exact(data.len())
                .is_err()
            {
                crate::fatal!(Errno::ENOMEM, "xmalloc: allocating {} bytes", data.len());
            }
            copy.extend_from_slice(data);
            crate::app::paste::paste_add_bytes(core, None, copy);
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
