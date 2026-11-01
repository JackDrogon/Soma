use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_kernel::geometry::Size;
use soma_kernel::model_key::{SessionKey, WindowKey};

use crate::test_fixtures::UiFixture;

/// An empty registered window with a real owner, created without UI or layout callbacks.
pub(super) fn registered_window(fixture: &UiFixture) -> WindowKey {
    fixture.window(Size::default())
}

/// A named session using the real safe creation API, with status and locking disabled.
pub(super) fn registered_session(fixture: &UiFixture, name: &[u8]) -> SessionKey {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    fixture.create_session(soma_mux::session::sessions::SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options,
        termios: None,
    })
}
