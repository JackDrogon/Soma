use crate::kernel::key_event::KeyEvent;
use crate::tty::terminal_key_input::TerminalKeyInput;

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

pub const KEYC_CLICK_TIMEOUT: u64 = 300;
pub const KEYC_MOUSE_LOCATION_SHIFT: i32 = 0;
pub const KEYC_MOUSE_BUTTON_SHIFT: i32 = 8;

#[cfg(test)]
mod tests {
    use super::from_terminal;
    use crate::kernel::key::Key;
    use crate::kernel::mouse::MouseEvent;
    use crate::tty::test_support::terminal_key_input;
    use std::rc::Rc;

    #[test]
    fn key_event_keeps_its_own_terminal_bytes() {
        let mut terminal_input = vec![0x1b, b'[', b'A'];
        let event = crate::client::from_terminal(terminal_key_input::new(
            Key::NONE,
            MouseEvent::default(),
            terminal_input
                .as_slice()
                .into(),
        ));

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
        let bytes: Rc<[u8]> = Rc::from(b"raw-\xff\0bytes".as_slice());
        let key = Key::from_char('x');
        let mouse = MouseEvent {
            x: 13,
            y: 5,
            ..MouseEvent::default()
        };
        let event = from_terminal(terminal_key_input::new(key, mouse, Rc::clone(&bytes)));

        assert_eq!(event.client, None);
        assert_eq!(event.key, key);
        assert_eq!(event.m, mouse);
        assert!(Rc::ptr_eq(&event.bytes, &bytes));
        assert_eq!(Rc::strong_count(&bytes), 2);
        let copied = event.clone();
        drop(event);
        assert!(Rc::ptr_eq(&copied.bytes, &bytes));
        assert_eq!(
            copied
                .bytes
                .as_ref(),
            b"raw-\xff\0bytes"
        );
    }
}
