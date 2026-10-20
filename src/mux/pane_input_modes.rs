use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::MouseEvent;

/// Pane key input borrowed for one synchronous application or mode dispatch.
/// Object keys do not pin their owners; mouse mutations remain visible to the caller.
pub struct PaneKeyInput<'a> {
    pub client: Option<ClientKey>,
    pub key: Key,
    pub mouse: Option<&'a mut MouseEvent>,
}
