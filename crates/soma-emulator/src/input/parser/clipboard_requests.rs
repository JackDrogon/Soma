use soma_buffer::paste_store::BufferNotice;
use soma_kernel::option_choices::{GetClipboard, SetClipboard};
use soma_platform::log::log_bytes::LogBytes;
use soma_text::base64::{b64_ntop, b64_pton};
use soma_text::c_string::c_string_bytes;

use super::input_parser::InputParser;
use super::input_request::{InputRequest, InputRequestKind};
use super::input_terminator::InputTerminator;
use super::reply_dispatch::ReplyDispatch;
use crate::input_borrow::InputBorrow;
use crate::input_effects::{InputEffect, InputEffects};
use crate::input_notifications::InputNotice;
use crate::screen_write::screen_writer::ScreenWriter;

/// Clipboard operations, borrowing the parser's pane and reply queue.
pub(crate) struct ClipboardRequests<'a> {
    input: InputBorrow<'a>,
    parser: &'a mut InputParser,
}

impl<'a> ClipboardRequests<'a> {
    /// Borrows the role and parser for synchronous clipboard effects without retaining either.
    pub(crate) fn new(input: InputBorrow<'a>, parser: &'a mut InputParser) -> Self {
        Self {
            input,
            parser,
        }
    }

    /// OSC 52 with `?`: answers with the top paste buffer, or asks the outer
    /// terminal, as `get-clipboard` says. `selection` is the first one named.
    pub(crate) fn osc_52_reply(&mut self, selection: u8) {
        let input = self.input;
        let state = input
            .emulator()
            .settings()
            .get_clipboard;
        match state {
            GetClipboard::Off => {}
            GetClipboard::Buffer => {
                let Some(buffer) = input
                    .buffers()
                    .get_top()
                else {
                    return;
                };
                let end = self
                    .parser
                    .input_end();
                self.reply_clipboard(buffer.data(), end, selection);
            }
            GetClipboard::Request | GetClipboard::Both => {
                let end = self
                    .parser
                    .input_end();
                ReplyDispatch::new(input, self.parser)
                    .add_request(InputRequestKind::INPUT_REQUEST_CLIPBOARD, end.into_inner() as i32);
            }
        }
    }

    /// OSC 52: sets the clipboard, when `set-clipboard` is `on`, or queries it.
    pub(crate) fn osc_52(&mut self, payload: &[u8], effects: &mut InputEffects) {
        let input = self.input;
        if input
            .emulator()
            .settings()
            .set_clipboard
            != SetClipboard::On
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
            // C narrows the clipboard length to u32 before writing to pane terminals.
            let clipboard_length = length as u32 as usize;
            let selections = c_string_bytes(&request.selections);
            let screen = input
                .presentation()
                .take_visible_screen(pane);
            let mut writer = ScreenWriter::start_pane(input.writer(), pane, screen);
            writer.set_selection(&request.selections[..=selections.len()], &decoded[..clipboard_length]);
            writer.finish();
            drop(writer);
            effects.push(InputEffect::Notice(InputNotice::SetClipboard(pane)));
        } else {
            return;
        }
        let limit = input
            .emulator()
            .settings()
            .buffer_limit;
        for notice in input
            .buffers()
            .add_deferred(limit, decoded)
        {
            let notice = match notice {
                BufferNotice::Changed(name) => InputNotice::PasteBufferChanged(name),
                BufferNotice::Deleted(name) => InputNotice::PasteBufferDeleted(name),
            };
            effects.push(InputEffect::Notice(notice));
        }
    }

    /// Answers an OSC 52 query with `data` in base64, naming `selection` unless
    /// it is 0.
    pub(crate) fn reply_clipboard(&mut self, data: &[u8], end: InputTerminator, selection: u8) {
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
        ReplyDispatch::new(self.input, self.parser).write_reply(b"\x1B]52;");
        if selection != 0 {
            ReplyDispatch::new(self.input, self.parser).write_reply(&[selection]);
        }
        ReplyDispatch::new(self.input, self.parser).write_reply(b";");
        if !encoded.is_empty() {
            ReplyDispatch::new(self.input, self.parser).write_reply(&encoded);
        }
        ReplyDispatch::new(self.input, self.parser).write_reply(end.terminator());
    }

    /// The outer terminal answered a clipboard request: passes the data on, and
    /// with `get-clipboard` at `both` returns owned bytes for the caller's synchronous buffer insertion.
    pub(crate) fn request_clipboard_reply(
        &mut self,
        request: &InputRequest,
        data: &[u8],
        selection: u8,
    ) -> Option<Vec<u8>> {
        let input = self.input;
        let state = input
            .emulator()
            .settings()
            .get_clipboard;
        if matches!(state, GetClipboard::Off | GetClipboard::Buffer) {
            return None;
        }
        let captured = if state == GetClipboard::Both {
            if data.is_empty() {
                soma_platform::fatalx!("xmalloc: zero size");
            }
            Some(data.to_vec())
        } else {
            None
        };
        // A clipboard request keeps the terminator of the query in its index.
        let end = if request.index() == InputTerminator::INPUT_END_BEL.into_inner() as i32 {
            InputTerminator::INPUT_END_BEL
        } else {
            InputTerminator::INPUT_END_ST
        };
        self.reply_clipboard(data, end, selection);
        captured
    }
}

/// The selections an OSC 52 may name: clipboard, primary, secondary, select
/// and the cut buffers.
pub(crate) const CLIPBOARD_SELECTIONS: &[u8] = b"cpqs01234567";

/// An OSC 52 payload (`selections;data`).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClipboardRequest<'a> {
    /// Each valid selection named, once, in order, NUL-terminated like
    /// tmux's `clip`.
    pub selections: [u8; CLIPBOARD_SELECTIONS.len() + 1],
    /// Base64 text, or `?` for a query.
    pub data: &'a [u8],
}

/// Reads an OSC 52 payload; none without the `;` or with no data after it.
pub(crate) fn parse_osc_52(payload: &[u8]) -> Option<ClipboardRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (names, data) = (&payload[..separator], &payload[separator + 1..]);
    if data.is_empty() {
        return None;
    }
    soma_platform::log_debug!("input_osc_52_parse: {}", LogBytes::new(data));
    let mut selections = [0; CLIPBOARD_SELECTIONS.len() + 1];
    let mut count = 0;
    for &name in names {
        if CLIPBOARD_SELECTIONS.contains(&name) && !selections[..count].contains(&name) {
            selections[count] = name;
            count += 1;
        }
    }
    soma_platform::log_debug!(
        "input_osc_52_parse: {} {}",
        LogBytes::new(names),
        LogBytes::new(&selections[..count])
    );
    Some(ClipboardRequest {
        selections,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    mod frozen_corpus {
        use super::*;
        use crate::test_fixtures::input::corpus::{CorpusDigest, each_string};

        /// Given clipboard selections, when parsed, then order, deduplication and NUL padding retain C results.
        #[test]
        fn osc_52_keeps_frozen_c_results() {
            type ClipboardCase = (&'static [u8], Option<(&'static [u8], &'static [u8])>);
            // Given: the expected selection bytes are followed by zero padding.
            let cases: &[ClipboardCase] = &[
                (b"", None),
                (b"c", None),
                (b"c;", None),
                (b";?", Some((b"", b"?"))),
                (b"c;?", Some((b"c", b"?"))),
                (b"cp;Q", Some((b"cp", b"Q"))),
                (b"ccpc;?", Some((b"cp", b"?"))),
                (b"8x;?", Some((b"", b"?"))),
                (b"xpc;?", Some((b"pc", b"?"))),
                (b"c;Q;?", Some((b"c", b"Q;?"))),
                (b"s70;Q", Some((b"s70", b"Q"))),
                (b"cpqs01234567cpqs01234567x;?", Some((b"cpqs01234567", b"?"))),
            ];
            for &(payload, expected) in cases {
                // When
                let actual = parse_osc_52(payload).map(|request| (request.selections, request.data));
                let expected = expected.map(|(names, data)| {
                    let mut selections = [0; 13];
                    selections[..names.len()].copy_from_slice(names);
                    (selections, data)
                });
                // Then
                assert_eq!(actual, expected, "{payload:?}");
            }

            let mut digest = CorpusDigest::new();
            each_string(b"cps078;?Q", 6, &mut |payload| {
                let output = parse_osc_52(payload).map(|request| (request.selections, request.data));
                digest.record(output);
            });
            let every = b"cpqs01234567cpqs01234567x;?";
            digest.record(parse_osc_52(every).map(|request| (request.selections, request.data)));
            digest.assert_frozen(597_872, 0xbd29_680d_a157_7b86);
        }
    }
}
