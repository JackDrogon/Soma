use crate::app::core::CoreState;
use crate::config::options::{OptionScope, OptionStore};
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{SessionKey, WindowKey};
use crate::mux::window::Window;

/// An empty registered window with a real owner, created without UI or layout callbacks.
pub(super) fn registered_window(core: &CoreState) -> WindowKey {
    let deadlines = core
        .mux_borrow()
        .deadlines();
    let orders = std::array::from_fn::<_, 3, _>(|_| deadlines.new_deadline_order());
    let window = Window::create(
        Size::default(),
        Size::default(),
        (orders[0], orders[1], orders[2]),
        Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
        Default::default(),
    );
    core.mux_borrow()
        .with_registry_mut(|registry| {
            registry
                .window_registry_mut()
                .create_window(Box::new(window))
        })
}

/// A named session using the real safe creation API, with status and locking disabled.
pub(super) fn registered_session(core: &crate::app::core::CoreState, name: &[u8]) -> SessionKey {
    let mut options =
        Box::new(crate::config::options::OptionStore::new(Some(crate::config::options::OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    crate::server::session_lifecycle::create_session(
        core.server_borrow(),
        crate::mux::session::SessionInit {
            prefix: None,
            name: Some(name),
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        },
    )
}
