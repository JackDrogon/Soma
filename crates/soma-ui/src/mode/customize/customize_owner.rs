use std::cell::RefCell;

use bstr::BString;
use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_store::OptionStore;
use soma_kernel::environment::environment::Environment;
use soma_kernel::model_key::{PaneKey, SessionKey, WindowKey};
use soma_kernel::target::ResolvedTarget;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_state::MuxState;

use super::customize_item::CustomizeScope;

/// Non-owning option/environment store identity used to revalidate a row before editing it.
/// Local owners carry registry keys; the default owner represents groups or key rows with no store.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub struct CustomizeOwner {
    name: CustomizeOwnerName,
}

/// Store location replacing the raw option/environment pointers in `window_customize_itemdata`.
/// Global stores belong to the root; session, window and pane keys do not extend model lifetimes.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CustomizeOwnerName {
    /// No backing store, as used by group headings and key-binding rows.
    #[default]
    None,
    /// The root-owned server option store.
    Server,
    /// The root-owned defaults inherited by session option stores.
    GlobalSession,
    /// The root-owned defaults inherited by window option stores.
    GlobalWindow,
    /// The root-owned global environment, separate from option stores.
    GlobalEnvironment,
    /// A session's local option or environment store, resolved by registry key.
    Session(SessionKey),
    /// A window's local option store, resolved by registry key.
    Window(WindowKey),
    /// A pane's local option store, resolved by registry key.
    Pane(PaneKey),
}

/// Requires an owner already validated by the caller, panicking if its registry lookup is absent.
pub(super) fn customize_owner<T>(owner: Option<T>) -> T {
    match owner {
        Some(owner) => owner,
        None => panic!("customize owner is gone"),
    }
}

/// Selects a root-owned option store; local, environment and empty owners violate this helper's contract.
pub(super) fn customize_global_options(
    globals: &ConfigGlobals,
    owner: CustomizeOwnerName,
) -> &RefCell<Box<OptionStore>> {
    match owner {
        CustomizeOwnerName::Server => globals.global_options(),
        CustomizeOwnerName::GlobalSession => globals.global_session_options(),
        CustomizeOwnerName::GlobalWindow => globals.global_window_options(),
        _ => unreachable!("local owner used as a global option owner"),
    }
}

/// Borrows a validated session/window/pane's option store from an exclusively borrowed registry.
/// Global or environment owners are invalid, and a missing local owner panics.
pub(super) fn customize_local_options_mut(
    registry: &mut ModelRegistry,
    owner: CustomizeOwnerName,
) -> &mut OptionStore {
    match owner {
        CustomizeOwnerName::Session(key) => customize_owner(registry.session_mut(key)).options_mut(),
        CustomizeOwnerName::Window(key) => customize_owner(registry.window_mut(key)).options_mut(),
        CustomizeOwnerName::Pane(key) => customize_owner(registry.pane_mut(key)).options_mut(),
        _ => unreachable!("global owner used as a local option owner"),
    }
}

impl CustomizeOwner {
    /// Wraps a non-owning store location without resolving or pinning its model object.
    pub fn new(name: CustomizeOwnerName) -> Self {
        Self {
            name,
        }
    }

    /// Reads a validated option owner under its store or registry borrow.
    /// The closure must not reenter mutations of that borrowed owner; environment/empty owners are invalid.
    pub fn with_options<R>(
        self,
        globals: &ConfigGlobals,
        mux: &MuxState,
        use_options: impl FnOnce(&OptionStore) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let options = customize_global_options(globals, self.name).borrow();
                use_options(&options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                let options = match self.name {
                    CustomizeOwnerName::Session(key) => customize_owner(registry.session(key)).options(),
                    CustomizeOwnerName::Window(key) => customize_owner(registry.window_storage(key)).options(),
                    CustomizeOwnerName::Pane(key) => customize_owner(registry.pane(key)).options(),
                    _ => unreachable!("global owner used as a local option owner"),
                };
                use_options(options)
            }
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        }
    }

    /// Mutates a validated option owner under an exclusive store or registry borrow.
    /// End this closure before format expansion, notifications or other work that can reenter the owner.
    pub fn with_options_mut<R>(
        self,
        globals: &ConfigGlobals,
        mux: &MuxState,
        use_options: impl FnOnce(&mut OptionStore) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let mut options = customize_global_options(globals, self.name).borrow_mut();
                use_options(&mut options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => {
                let mut registry = mux
                    .registry()
                    .borrow_mut();
                use_options(customize_local_options_mut(&mut registry, self.name))
            }
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        }
    }

    /// Reads the global or a validated session environment under its owning borrow.
    /// Other owner kinds are invalid; the closure must not mutate the borrowed store or registry.
    pub fn with_environment<R>(
        self,
        globals: &ConfigGlobals,
        mux: &MuxState,
        use_environment: impl FnOnce(&Environment) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let environment = globals
                    .global_environment()
                    .borrow();
                use_environment(&environment)
            }
            CustomizeOwnerName::Session(key) => {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                let session = customize_owner(registry.session(key));
                use_environment(session.environ())
            }
            _ => unreachable!("option owner used as an environment owner"),
        }
    }

    /// Mutates the global or a validated session environment without allowing reentrant owner access.
    /// Option-store and empty owners violate this helper's contract.
    pub fn with_environment_mut<R>(
        self,
        globals: &ConfigGlobals,
        mux: &MuxState,
        use_environment: impl FnOnce(&mut Environment) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let mut environment = globals
                    .global_environment()
                    .borrow_mut();
                use_environment(&mut environment)
            }
            CustomizeOwnerName::Session(key) => {
                let mut registry = mux
                    .registry()
                    .borrow_mut();
                let session = customize_owner(registry.session_mut(key));
                use_environment(session.environ_mut())
            }
            _ => unreachable!("option owner used as an environment owner"),
        }
    }

    /// Identifies stores whose schema defaults are restored rather than inherited after unsetting.
    pub fn is_global_options(self) -> bool {
        matches!(
            self.name,
            CustomizeOwnerName::Server | CustomizeOwnerName::GlobalSession | CustomizeOwnerName::GlobalWindow
        )
    }

    /// Walks option inheritance: pane to its registered window, then window/session to global defaults.
    /// Returns `None` for root stores and non-option owners; pane lookup requires a live window association.
    pub fn parent(self, mux: &MuxState) -> Option<Self> {
        match self.name {
            CustomizeOwnerName::Session(_) => Some(Self::new(CustomizeOwnerName::GlobalSession)),
            CustomizeOwnerName::Window(_) => Some(Self::new(CustomizeOwnerName::GlobalWindow)),
            CustomizeOwnerName::Pane(key) => {
                let window = {
                    mux.assert_registry_unborrowed();
                    let registry = mux
                        .registry()
                        .borrow();
                    customize_owner(registry.pane(key))
                        .window_key()
                        .expect("customize pane has no window")
                };
                Some(Self::new(CustomizeOwnerName::Window(window)))
            }
            _ => None,
        }
    }
}
/// Resolves the store identity selected by a scope and complete command target.
/// Corresponds to `window_customize_get_tree()` and `window_customize_get_environment()`;
/// local scopes require their target keys, while group/key scopes have no store owner.
pub fn window_customize_owner(scope: CustomizeScope, target: &ResolvedTarget) -> CustomizeOwner {
    let name = match scope {
        CustomizeScope::None | CustomizeScope::Key => CustomizeOwnerName::None,
        CustomizeScope::Server => CustomizeOwnerName::Server,
        CustomizeScope::GlobalSession => CustomizeOwnerName::GlobalSession,
        CustomizeScope::Session => CustomizeOwnerName::Session(
            target
                .session
                .expect("customize session"),
        ),
        CustomizeScope::GlobalWindow => CustomizeOwnerName::GlobalWindow,
        CustomizeScope::Window => CustomizeOwnerName::Window(
            target
                .window
                .expect("customize window"),
        ),
        CustomizeScope::Pane => CustomizeOwnerName::Pane(
            target
                .pane
                .expect("customize pane"),
        ),
        CustomizeScope::GlobalEnvironment => CustomizeOwnerName::GlobalEnvironment,
        CustomizeScope::SessionEnvironment => CustomizeOwnerName::Session(
            target
                .session
                .expect("customize session"),
        ),
    };
    if name == CustomizeOwnerName::None {
        CustomizeOwner::default()
    } else {
        CustomizeOwner::new(name)
    }
}
/// Port of `window_customize_scope_text()`: formats local pane, session or window identity for display.
/// Requires the corresponding target keys and live objects; global and key scopes produce empty text.
/// The caller samples `pane_base_index` only for pane scope, before borrowing the registry.
pub fn window_customize_scope_text(
    mux: &MuxState,
    scope: CustomizeScope,
    target: &ResolvedTarget,
    pane_base_index: Option<u32>,
) -> BString {
    match scope {
        CustomizeScope::Pane => {
            let window = target
                .window
                .expect("customize pane window");
            let pane = target
                .pane
                .expect("customize pane");
            let base = pane_base_index.expect("customize pane base index");
            let index = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .window(window)
                    .and_then(|window| window.pane_index(pane, base))
            };
            format!("pane {}", index.unwrap_or(0)).into()
        }
        CustomizeScope::Session | CustomizeScope::SessionEnvironment => {
            mux.assert_registry_unborrowed();
            let registry = mux
                .registry()
                .borrow();
            let session = registry
                .session(
                    target
                        .session
                        .expect("customize session"),
                )
                .expect("customize session");
            let mut text = BString::from("session ");
            text.extend_from_slice(session.name());
            text
        }
        CustomizeScope::Window => {
            let index = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .winlink(
                        target
                            .winlink
                            .expect("customize winlink"),
                    )
                    .expect("customize winlink")
                    .index()
            };
            format!("window {index}").into()
        }
        _ => BString::default(),
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::test_fixtures::{PaneFixture, UiFixture};

    #[test]
    fn global_stores_do_not_borrow_models_or_each_other() {
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux_borrow = ui.mux();
        let globals = mux_borrow.globals();
        let mux = mux_borrow.mux();
        let _models = mux
            .registry()
            .borrow_mut();
        for (name, value) in [
            (CustomizeOwnerName::Server, b"server".as_slice()),
            (CustomizeOwnerName::GlobalSession, b"session".as_slice()),
            (CustomizeOwnerName::GlobalWindow, b"window".as_slice()),
        ] {
            let owner = CustomizeOwner::new(name);
            owner.with_options_mut(globals, mux, |options| {
                options.set_string(b"@value", value, false);
            });
            let stored = owner.with_options(globals, mux, |options| {
                options
                    .get_only(b"@value")
                    .unwrap()
                    .to_bytes(
                        ui.formats()
                            .characters(),
                        None,
                        false,
                    )
            });
            assert_eq!(stored.as_slice(), value);
        }
        let _server = globals
            .global_options()
            .borrow_mut();
        let _sessions = globals
            .global_session_options()
            .borrow_mut();
        let _windows = globals
            .global_window_options()
            .borrow_mut();
        let owner = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
        owner.with_environment_mut(globals, mux, |environment| environment.set(b"NAME", b"value", true));
        let value = owner.with_environment(globals, mux, |environment| {
            environment
                .find(b"NAME")
                .unwrap()
                .value()
        });
        assert_eq!(value, Some(BString::from("value")));
    }

    #[test]
    fn local_stores_and_inheritance_follow_the_current_pane_parent() {
        let fixture = PaneFixture::new(0);
        let ui = fixture
            .ui()
            .borrow();
        let mux_borrow = ui.mux();
        let globals = mux_borrow.globals();
        let mux = mux_borrow.mux();
        let pane = fixture.pane();
        let other_window = fixture
            .ui()
            .window(Default::default());
        let (session, window) = {
            let registry = mux
                .registry()
                .borrow_mut();
            let session = registry
                .first_session_key()
                .unwrap();
            let pane_state = registry
                .pane(pane)
                .unwrap();
            let window = pane_state
                .window_key()
                .unwrap();
            (session, window)
        };
        for (name, value) in [
            (CustomizeOwnerName::Session(session), b"session".as_slice()),
            (CustomizeOwnerName::Window(window), b"window".as_slice()),
            (CustomizeOwnerName::Pane(pane), b"pane".as_slice()),
        ] {
            let owner = CustomizeOwner::new(name);
            owner.with_options_mut(globals, mux, |options| {
                options.set_string(b"@value", value, false);
            });
            let stored = owner.with_options(globals, mux, |options| {
                options
                    .get_only(b"@value")
                    .unwrap()
                    .to_bytes(
                        ui.formats()
                            .characters(),
                        None,
                        false,
                    )
            });
            assert_eq!(stored.as_slice(), value);
        }
        let session_owner = CustomizeOwner::new(CustomizeOwnerName::Session(session));
        session_owner
            .with_environment_mut(globals, mux, |environment| environment.set(b"NAME", b"local", false));
        let value = session_owner.with_environment(globals, mux, |environment| {
            environment
                .find(b"NAME")
                .unwrap()
                .value()
        });
        assert_eq!(value, Some(BString::from("local")));
        let pane_owner = CustomizeOwner::new(CustomizeOwnerName::Pane(pane));
        let window_owner = CustomizeOwner::new(CustomizeOwnerName::Window(window));
        assert!(pane_owner.parent(mux) == Some(window_owner));
        let global_window = window_owner
            .parent(mux)
            .unwrap();
        assert!(global_window == CustomizeOwner::new(CustomizeOwnerName::GlobalWindow));
        assert!(
            global_window
                .parent(mux)
                .is_none()
        );
        let global_session = session_owner
            .parent(mux)
            .unwrap();
        assert!(global_session == CustomizeOwner::new(CustomizeOwnerName::GlobalSession));
        assert!(
            global_session
                .parent(mux)
                .is_none()
        );

        {
            let mut registry = mux
                .registry()
                .borrow_mut();
            registry
                .pane_mut(pane)
                .unwrap()
                .move_to_window(other_window);
        }
        assert!(pane_owner.parent(mux) == Some(CustomizeOwner::new(CustomizeOwnerName::Window(other_window))));
        {
            let mut registry = mux
                .registry()
                .borrow_mut();
            registry
                .pane_mut(pane)
                .unwrap()
                .move_to_window(window);
        }
    }

    #[test]
    fn scope_text_uses_the_supplied_pane_base_and_preserves_other_scopes() {
        let fixture = PaneFixture::new(0);
        let mux_borrow = fixture
            .ui()
            .borrow()
            .mux();
        let mux = mux_borrow.mux();
        mux_borrow.with_registry_mut(|registry| {
            let pane = registry
                .pane(fixture.pane())
                .unwrap();
            let window = pane
                .window_key()
                .unwrap();
            registry
                .window_mut(window)
                .unwrap()
                .set_active(Some(fixture.pane()));
        });
        let session = mux_borrow.with_registry(|registry| {
            registry
                .first_session_key()
                .unwrap()
        });
        let target = mux_borrow.with_registry(|registry| {
            registry
                .targets()
                .session_target(session)
        });
        assert_eq!(
            window_customize_scope_text(mux, CustomizeScope::Pane, &target, Some(7)),
            BString::from("pane 7")
        );
        assert_eq!(
            window_customize_scope_text(mux, CustomizeScope::Window, &target, None),
            BString::from("window 0")
        );
        for scope in [CustomizeScope::Session, CustomizeScope::SessionEnvironment] {
            assert_eq!(
                window_customize_scope_text(mux, scope, &target, None),
                BString::from("session input-fixture")
            );
        }
        let _models = mux
            .registry()
            .borrow_mut();
        for scope in [
            CustomizeScope::None,
            CustomizeScope::Key,
            CustomizeScope::Server,
            CustomizeScope::GlobalSession,
            CustomizeScope::GlobalWindow,
            CustomizeScope::GlobalEnvironment,
        ] {
            assert_eq!(
                window_customize_scope_text(mux, scope, &ResolvedTarget::ZEROED, None),
                BString::default()
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn nested_shared_model_lookups_are_rejected() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let fixture = PaneFixture::new(0);
        let mux_borrow = fixture
            .ui()
            .borrow()
            .mux();
        let globals = mux_borrow.globals();
        let mux = mux_borrow.mux();
        let registry = mux
            .registry()
            .borrow();
        let pane_owner = CustomizeOwner::new(CustomizeOwnerName::Pane(fixture.pane()));
        let session_owner = CustomizeOwner::new(CustomizeOwnerName::Session(
            registry
                .first_session_key()
                .unwrap(),
        ));
        assert!(catch_unwind(AssertUnwindSafe(|| pane_owner.with_options(globals, mux, |_| ()))).is_err());
        assert!(
            catch_unwind(AssertUnwindSafe(|| session_owner.with_environment(globals, mux, |_| ()))).is_err()
        );
        assert!(catch_unwind(AssertUnwindSafe(|| pane_owner.parent(mux))).is_err());
    }
}
