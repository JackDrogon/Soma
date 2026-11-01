use std::rc::Rc;

use crate::key::key::Key;
use crate::model_key::ClientKey;
use crate::mouse::MouseEvent;

/// One decoded client key with an owned copy of its terminal input bytes.
/// Mirrors `struct key_event`; queued events keep their bytes alive across
/// callbacks, and an explicit client key preserves identity for insert-after routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// Originating client for queued routing; absent until associated with a client.
    pub client: Option<ClientKey>,
    /// Decoded key identity with modifiers and input flags.
    pub key: Key,
    /// Mouse report and resolved target; its `valid` flag is false for ordinary key events.
    pub m: MouseEvent,
    /// Original terminal bytes, shared so cloned queue events retain the same input storage.
    pub bytes: Rc<[u8]>,
}

impl Default for KeyEvent {
    /// Starts an unassociated event with no key, mouse target or input bytes;
    /// decoders and synthetic click events fill only the fields they provide.
    fn default() -> Self {
        Self {
            client: None,
            key: Key::NONE,
            m: MouseEvent::default(),
            bytes: Rc::from([]),
        }
    }
}
