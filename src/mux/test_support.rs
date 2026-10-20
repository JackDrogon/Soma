use std::sync::Arc;

use bstr::BString;

use crate::app::core::CoreState;
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionScope, OptionStore};
use crate::emulator::screen::Screen;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{PaneKey, SessionKey, WindowKey};
use crate::mux::session::{Session, SessionInit, SessionTime};
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::{LayoutCellKind, Pane, PaneRecordsMut, Window, WindowRegistryMut};
use crate::runtime::{DeadlineKind, DeadlineOwner};
use crate::server::layout_fix::fix_panes;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::WindowModeEntry;
use crate::ui::mode::descriptor::probe::ModeFixture;
use crate::ui::mode::id::ModeId;
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::state::{ModeState, ModeStateScreen};

pub(crate) struct TestMode {
    screen: Option<Box<Screen>>,
}

impl TestMode {
    /// Creates a fixture with the supplied optional mode screen.
    pub fn new(screen: Option<Box<Screen>>) -> Self {
        Self {
            screen,
        }
    }

    /// Borrows the optional screen to inspect fixture state and identity.
    pub fn screen(&self) -> &Option<Box<Screen>> {
        &self.screen
    }

    /// Borrows the optional screen for fixture-driven screen updates.
    pub fn screen_mut(&mut self) -> &mut Option<Box<Screen>> {
        &mut self.screen
    }

    /// Takes the mode screen so teardown can verify it is released only once.
    pub fn take_screen(&mut self) -> Option<Box<Screen>> {
        self.screen
            .take()
    }

    /// Replaces the mode screen when a fixture simulates teardown.
    pub fn set_screen(&mut self, screen: Option<Box<Screen>>) {
        self.screen = screen;
    }
}

impl ModeStateScreen for TestMode {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(
            self.screen
                .as_deref()
                .expect("mode screen is with its writer"),
        )
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

pub(super) fn test_mode_free(_context: &mut ModeCtx<'_>, _args: ()) {}

pub(crate) static TEST_MODE_DESCRIPTOR: ModeFixture =
    ModeFixture::new(&TEST_MODE_DESCRIPTOR, c"test-mode", WindowPanesFlags::empty(), test_mode_free);

/// An unregistered zero-state window with its ordinary window option store.
pub(crate) fn window_empty() -> Window {
    Window::with_options(Box::new(OptionStore::new(Some(OptionScope::WINDOW))))
}

/// An unregistered window with production deadline orders and no inherited-option reads or callbacks.
pub(crate) fn window(core: &CoreState, size: Size) -> Window {
    let mux = core.mux_borrow();
    Window::create(
        size,
        Size::default(),
        (
            mux.deadlines()
                .new_deadline_order(),
            mux.deadlines()
                .new_deadline_order(),
            mux.deadlines()
                .new_deadline_order(),
        ),
        Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
        Default::default(),
    )
}

/// A registered, indexed empty window with alert monitoring disabled, so selection has no timer effects.
pub(crate) fn quiet_window(core: &CoreState) -> WindowKey {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::WINDOW)));
    for definition in OPTIONS_TABLE {
        if definition
            .scope
            .contains(OptionScope::WINDOW)
        {
            options.set_default(definition, None);
        }
    }
    options.set_number(b"monitor-bell", 0);
    options.set_number(b"monitor-silence", 0);
    options.set_number(b"monitor-activity", 0);
    let mux = core.mux_borrow();
    let orders = (
        mux.deadlines()
            .new_deadline_order(),
        mux.deadlines()
            .new_deadline_order(),
        mux.deadlines()
            .new_deadline_order(),
    );
    let window = Box::new(Window::create(Size::default(), Size::default(), orders, options, Default::default()));
    mux.with_registry_mut(|registry| {
        let id = registry.allocate_window_id();
        let key = registry.insert_window(window);
        registry
            .window_mut(key)
            .unwrap()
            .bind(id, key);
        registry.index_window(key);
        key
    })
}

/// Session creation inputs with two bottom status lines and the lock timer disabled.
pub(crate) fn session_init() -> SessionInit<'static> {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 2);
    options.set_number(b"status-position", 1);
    options.set_number(b"lock-after-time", 0);
    SessionInit {
        prefix: None,
        name: None,
        cwd: None,
        environment: Box::default(),
        options,
        termios: None,
    }
}

/// A pane with production identity, model and deadline ownership in a one-pane window.
pub(crate) fn pane(core: &CoreState, size: Size) -> PaneKey {
    let owner = Box::new(window(core, size));
    let key = core
        .mux_borrow()
        .with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
            let window = WindowRegistryMut::new(registry).create_window(owner);
            let settings = super::emulator_settings::default_emulator_settings().window_defaults;
            let (pane, screen, resize_order, _) =
                Pane::new(core.mux_borrow(), window, size.width, size.height, settings);
            let key = PaneRecordsMut::new(registry).create_pane(Box::new(pane));
            use crate::process::PaneProcessRecord;
            let mut record = PaneProcessRecord::default();
            record
                .io_mut()
                .set_resize_deadline_order(resize_order);
            record
                .process_mut()
                .set_command_status(None);
            processes
                .register(key, record)
                .unwrap();
            screens
                .register(key, screen)
                .unwrap();
            let window = registry
                .window_mut(window)
                .unwrap();
            window.insert_pane_at(0, 0, key);
            window.set_active_key(Some(key));
            key
        });
    core.ui_borrow()
        .panes()
        .register(key);
    key
}

/// Installs an initialized field-screen mode without running UI callbacks.
pub(crate) fn install_mode_screen(core: &CoreState, pane: PaneKey, screen: Screen) -> ModeId {
    let instance = core
        .ui_borrow()
        .new_mode_instance();
    let entry = core
        .mux_borrow()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("test pane disappeared");
            let mut entry = WindowModeEntry::new(pane, None, TEST_MODE_DESCRIPTOR.descriptor(), instance);
            let (state, _) = ModeState::new(
                TestMode {
                    screen: Some(Box::new(screen)),
                },
                false,
            );
            entry.install_state(state);
            entry.finish_initialization();
            entry
        });
    core.ui_borrow()
        .with_pane_ui_mut(pane, |ui| ui.insert_mode_entry(0, entry))
        .expect("test pane ui disappeared")
}

pub(crate) struct RegisteredSession {
    core: Arc<CoreState>,
    session_key: SessionKey,
}

impl RegisteredSession {
    pub(crate) fn new(attached: u32) -> Self {
        let core = crate::app::core::test_support::shared_core();
        let key = insert_session(&core, attached);
        Self {
            core,
            session_key: key,
        }
    }

    pub(crate) fn core(&self) -> &CoreState {
        &self.core
    }

    /// Shares the fixture's core ownership without extending a borrow of the fixture.
    pub fn shared_core(&self) -> Arc<CoreState> {
        Arc::clone(&self.core)
    }

    pub(crate) fn key(&self) -> SessionKey {
        self.session_key
    }

    pub(super) fn owner(&self) -> DeadlineOwner {
        DeadlineOwner::Session(self.session_key)
    }

    pub(super) fn is_armed(&self) -> bool {
        let mux = self
            .core
            .mux_borrow();
        mux.deadlines()
            .is_armed(self.owner(), DeadlineKind::SessionLock)
    }
}

impl Drop for RegisteredSession {
    fn drop(&mut self) {
        let mux = self
            .core
            .mux_borrow();
        mux.deadlines()
            .remove_owner(self.owner());
        let _ = mux.with_registry_mut(|registry| {
            while let Some(pins) = registry.session_pins(self.session_key) {
                if pins == 0 {
                    break;
                }
                registry
                    .unpin_session(self.session_key)
                    .expect("failed to release test session pin");
            }
            registry.remove_session(self.session_key)
        });
    }
}

/// Adds the attachment and lock-order state used by session lifecycle tests.
pub(crate) fn insert_session(core: &CoreState, attachment_count: u32) -> SessionKey {
    let order = core
        .mux_borrow()
        .deadlines()
        .new_deadline_order();
    let key = register_session(core, 0, b"", 0);
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let session = registry
                .session_mut(key)
                .unwrap();
            for _ in 0..attachment_count {
                session.note_attached_client();
            }
            session.initialize_lock(order);
        });
    key
}

/// Registers unindexed session storage with the requested keep-alive pins.
pub(crate) fn register_session(core: &CoreState, id: u32, name: &[u8], pins: usize) -> SessionKey {
    let owner = Box::new(Session::create(
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION))),
            termios: None,
        },
        crate::kernel::mux_id::SessionId::new(id),
        BString::from(name),
        SessionTime::default(),
    ));
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let key = registry.insert_session(owner);
            registry
                .session_mut(key)
                .expect("new test session disappeared")
                .bind_key(key);
            let mut current = registry
                .session_pins(key)
                .expect("new test session disappeared");
            while current < pins {
                current = registry
                    .pin_session(key)
                    .expect("failed to pin test session");
            }
            while current > pins {
                current = registry
                    .unpin_session(key)
                    .expect("failed to unpin test session");
            }
            key
        })
}

/// A registered window with the inherited defaults required by production pane creation.
pub(super) fn pane_window(core: &CoreState, size: Size) -> WindowKey {
    let mux = core.mux_borrow();
    let globals = mux.globals();
    for definition in OPTIONS_TABLE {
        if !definition
            .scope
            .contains(OptionScope::WINDOW)
            || definition
                .kind
                .is_command()
        {
            continue;
        }
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(definition, None);
    }
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
    mux.with_registry_mut(|registry| {
        let key = registry
            .window_registry_mut()
            .create_window(Box::new(window(core, size)));
        // The fixture has no session link; keep its window alive across resize notifications.
        registry
            .pin_window(key)
            .unwrap();
        key
    })
}

/// A registered horizontal split with sparse pane IDs 3/7 and the left pane active.
pub(crate) fn split_window(core: &CoreState, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
    let window_key = pane_window(
        core,
        Size {
            width: sx,
            height: sy,
        },
    );
    let [left, right] = [(); 2].map(|_| {
        // Consumed IDs model panes that have already gone away; IDs are not pane indices.
        core.mux_borrow()
            .with_registry_mut(|registry| {
                for _ in 0..3 {
                    registry.allocate_pane_id();
                }
            });
        crate::server::pane_create::add_pane(core.server_borrow(), window_key, None, 0, SpawnFlags::FULLSIZE)
    });
    let left_width = (sx - 1) / 2;
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            let root = window
                .layout_mut()
                .create(None);
            window
                .layout_mut()
                .make_node(root, LayoutCellKind::LAYOUT_LEFTRIGHT);
            window
                .layout_mut()
                .set_size(root, sx, sy, 0, 0);
            window.set_layout_root(Some(root));
            let cells = [(left, left_width, 0), (right, sx - left_width - 1, left_width + 1)].map(
                |(key, width, xoff)| {
                    let cell = window
                        .layout_mut()
                        .create(Some(root));
                    window
                        .layout_mut()
                        .set_size(cell, width, sy, xoff as i32, 0);
                    window
                        .layout_mut()
                        .append(root, cell);
                    window
                        .layout_mut()
                        .make_leaf(cell, key);
                    (key, cell)
                },
            );
            window.set_active(Some(left));
            for (key, cell) in cells {
                registry
                    .pane_mut(key)
                    .unwrap()
                    .set_layout_cell(Some(cell));
            }
        });
    fix_panes(core.server_borrow(), window_key, None);
    (window_key, left, right)
}
