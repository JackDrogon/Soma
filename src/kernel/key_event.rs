use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::MouseEvent;
use std::rc::Rc;

/// One decoded client key with an owned copy of its terminal input bytes.
/// Mirrors `struct key_event`; queued events keep their bytes alive across
/// callbacks, and an explicit client key preserves identity for insert-after routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub client: Option<ClientKey>,
    pub key: Key,
    pub m: MouseEvent,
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
