use soma_kernel::key_event::KeyEvent;
use soma_tty::terminal_key_input::TerminalKeyInput;

/// Consumes decoded terminal input, retaining its original byte owner for queued routing.
pub fn from_terminal(input: TerminalKeyInput) -> KeyEvent {
    let (key, m, bytes) = input.into_parts();
    KeyEvent {
        client: None,
        key,
        m,
        bytes,
    }
}

/// Maximum interval in milliseconds for consecutive mouse clicks, matching tmux's `KEYC_CLICK_TIMEOUT`.
pub const KEYC_CLICK_TIMEOUT: u64 = 300;
/// Bit offset of the mouse hit location in tmux's packed mouse key.
pub const KEYC_MOUSE_LOCATION_SHIFT: i32 = 0;
/// Bit offset of the button number in tmux's packed mouse key.
pub const KEYC_MOUSE_BUTTON_SHIFT: i32 = 8;

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_kernel::key::key::Key;
    use soma_kernel::mouse::MouseEvent;
    use soma_test_harness::allocator;
    use soma_tty::keys::key_trie::KeyTrie;
    use soma_tty::keys::tty_keys::TtyKeys;
    use soma_tty::terminal_key_input::TerminalKeyInput;

    use super::from_terminal;
    use crate::test_fixtures::{ClientFixture, empty_term};

    /// Decodes owned bytes through the real TTY table, then overwrites its input buffer before returning.
    fn decode(bytes: &[u8]) -> TerminalKeyInput {
        let fixture = ClientFixture::new();
        let key = fixture.terminal_client(b"input");
        let resources = fixture.screen_resources();
        let clients = fixture.borrow();
        let term = empty_term(clients.tty(), b"keys");
        let trie = KeyTrie::for_terminal(&resources.characters, Vec::new(), &term);
        let decoder = TtyKeys::new(
            fixture
                .mux()
                .deadlines(),
            &resources.widths,
            &resources.characters,
        );
        fixture.with_tty(key, |tty| {
            tty.replace_key_trie(trie);
            tty.feed_input(bytes);
            let prepared = decoder
                .prepare_key(tty, b"input", true)
                .unwrap();
            assert!(!prepared.is_partial());
            let decoded = decoder.take_key(tty, prepared, b"input");
            assert_eq!(decoded.size, bytes.len());
            tty.key_decoder_parts()
                .3
                .fill(0);
            decoded
                .event
                .unwrap()
        })
    }

    #[test]
    fn key_event_keeps_its_own_terminal_bytes() {
        let mut terminal_input = vec![0x1b, b'[', b'A'];
        let event = from_terminal(decode(&terminal_input));

        terminal_input.fill(0);

        assert_eq!(
            event
                .bytes
                .as_ref(),
            b"\x1b[A"
        );
    }

    #[test]
    fn terminal_conversion_retains_the_original_byte_owner_without_a_client() {
        let bytes = b"\x1b[<0;14;6M";
        let key = Key::MOUSE;
        let mouse = MouseEvent {
            x: 13,
            y: 5,
            sgr_type: Some(b'M'),
            ..MouseEvent::default()
        };
        let input = decode(bytes);
        // The decoder's owner is opaque; a zero-allocation move rules out copying its byte storage.
        let before = allocator::allocation_count();
        let event = from_terminal(input);
        assert_eq!(allocator::allocation_count(), before);

        assert_eq!(event.client, None);
        assert_eq!(event.key, key);
        assert_eq!(event.m, mouse);
        assert_eq!(Rc::strong_count(&event.bytes), 1);
        let owner = Rc::clone(&event.bytes);
        let copied = event.clone();
        drop(event);
        assert!(Rc::ptr_eq(&copied.bytes, &owner));
        assert_eq!(Rc::strong_count(&owner), 2);
        assert_eq!(
            copied
                .bytes
                .as_ref(),
            bytes
        );
    }
}
