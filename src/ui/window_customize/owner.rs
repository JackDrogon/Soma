use super::*;

pub(super) fn customize_owner<T>(owner: Option<T>) -> T {
    match owner {
        Some(owner) => owner,
        None => panic!("customize owner is gone"),
    }
}

pub(super) fn customize_global_options(
    core: &CoreState,
    owner: CustomizeOwnerName,
) -> &RefCell<Box<OptionStore>> {
    match owner {
        CustomizeOwnerName::Server => core.global_options(),
        CustomizeOwnerName::GlobalSession => core.global_session_options(),
        CustomizeOwnerName::GlobalWindow => core.global_window_options(),
        _ => unreachable!("local owner used as a global option owner"),
    }
}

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
    pub(super) fn new(name: CustomizeOwnerName) -> Self {
        Self {
            name,
        }
    }

    pub(super) fn with_options<R>(self, core: &CoreState, use_options: impl FnOnce(&OptionStore) -> R) -> R {
        match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let options = customize_global_options(core, self.name).borrow();
                use_options(&options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => core
                .with_registry(|registry| {
                    let options = match self.name {
                        CustomizeOwnerName::Session(key) => customize_owner(registry.session(key)).options(),
                        CustomizeOwnerName::Window(key) => {
                            customize_owner(registry.window_storage(key)).options()
                        }
                        CustomizeOwnerName::Pane(key) => customize_owner(registry.pane(key)).options(),
                        _ => unreachable!("global owner used as a local option owner"),
                    };
                    use_options(options)
                }),
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        }
    }

    pub(super) fn with_options_mut<R>(
        self,
        core: &CoreState,
        use_options: impl FnOnce(&mut OptionStore) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::Server
            | CustomizeOwnerName::GlobalSession
            | CustomizeOwnerName::GlobalWindow => {
                let mut options = customize_global_options(core, self.name).borrow_mut();
                use_options(&mut options)
            }
            CustomizeOwnerName::Session(_) | CustomizeOwnerName::Window(_) | CustomizeOwnerName::Pane(_) => {
                core.with_registry_mut(|registry| use_options(customize_local_options_mut(registry, self.name)))
            }
            CustomizeOwnerName::None | CustomizeOwnerName::GlobalEnvironment => {
                unreachable!("environment owner used as an option owner")
            }
        }
    }

    pub(super) fn with_environment<R>(
        self,
        core: &CoreState,
        use_environment: impl FnOnce(&Environment) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let environment = core
                    .global_environment()
                    .borrow();
                use_environment(&environment)
            }
            CustomizeOwnerName::Session(key) => core.with_registry(|registry| {
                let session = customize_owner(registry.session(key));
                use_environment(session.environ())
            }),
            _ => unreachable!("option owner used as an environment owner"),
        }
    }

    pub(super) fn with_environment_mut<R>(
        self,
        core: &CoreState,
        use_environment: impl FnOnce(&mut Environment) -> R,
    ) -> R {
        match self.name {
            CustomizeOwnerName::GlobalEnvironment => {
                let mut environment = core
                    .global_environment()
                    .borrow_mut();
                use_environment(&mut environment)
            }
            CustomizeOwnerName::Session(key) => core.with_registry_mut(|registry| {
                let session = customize_owner(registry.session_mut(key));
                use_environment(session.environ_mut())
            }),
            _ => unreachable!("option owner used as an environment owner"),
        }
    }

    pub(super) fn is_global_options(self) -> bool {
        matches!(
            self.name,
            CustomizeOwnerName::Server | CustomizeOwnerName::GlobalSession | CustomizeOwnerName::GlobalWindow
        )
    }

    pub(super) fn parent(self, core: &CoreState) -> Option<Self> {
        match self.name {
            CustomizeOwnerName::Session(_) => Some(Self::new(CustomizeOwnerName::GlobalSession)),
            CustomizeOwnerName::Window(_) => Some(Self::new(CustomizeOwnerName::GlobalWindow)),
            CustomizeOwnerName::Pane(key) => {
                let window = core.with_registry(|registry| {
                    customize_owner(registry.pane(key))
                        .window_key()
                        .expect("customize pane has no window")
                });
                Some(Self::new(CustomizeOwnerName::Window(window)))
            }
            _ => None,
        }
    }
}
pub(super) fn window_customize_owner(scope: CustomizeScope, target: &FindState) -> CustomizeOwner {
    let name = match scope {
        CustomizeScope::None | CustomizeScope::Key => CustomizeOwnerName::None,
        CustomizeScope::Server => CustomizeOwnerName::Server,
        CustomizeScope::GlobalSession => CustomizeOwnerName::GlobalSession,
        CustomizeScope::Session => CustomizeOwnerName::Session(
            target
                .session_key()
                .expect("customize session"),
        ),
        CustomizeScope::GlobalWindow => CustomizeOwnerName::GlobalWindow,
        CustomizeScope::Window => CustomizeOwnerName::Window(
            target
                .window_key()
                .expect("customize window"),
        ),
        CustomizeScope::Pane => CustomizeOwnerName::Pane(
            target
                .pane_key()
                .expect("customize pane"),
        ),
        CustomizeScope::GlobalEnvironment => CustomizeOwnerName::GlobalEnvironment,
        CustomizeScope::SessionEnvironment => CustomizeOwnerName::Session(
            target
                .session_key()
                .expect("customize session"),
        ),
    };
    if name == CustomizeOwnerName::None {
        CustomizeOwner::default()
    } else {
        CustomizeOwner::new(name)
    }
}
pub(super) fn window_customize_scope_text(
    core: &CoreState,
    scope: CustomizeScope,
    target: &FindState,
) -> BString {
    match scope {
        CustomizeScope::Pane => {
            let window = target
                .window_key()
                .expect("customize pane window");
            let pane = target
                .pane_key()
                .expect("customize pane");
            let base = core
                .options(crate::config::options::OptionOwner::Window(window))
                .number(b"pane-base-index") as u32;
            let index = core.with_registry(|registry| {
                registry
                    .window(window)
                    .and_then(|window| window.pane_index(pane, base))
            });
            format!("pane {}", index.unwrap_or(0)).into()
        }
        CustomizeScope::Session | CustomizeScope::SessionEnvironment => core.with_registry(|registry| {
            let session = registry
                .session(
                    target
                        .session_key()
                        .expect("customize session"),
                )
                .expect("customize session");
            let mut text = BString::from("session ");
            text.extend_from_slice(session.name());
            text
        }),
        CustomizeScope::Window => {
            let index = core.with_registry(|registry| {
                registry
                    .winlink(
                        target
                            .winlink_key()
                            .expect("customize winlink"),
                    )
                    .expect("customize winlink")
                    .index()
            });
            format!("window {index}").into()
        }
        _ => BString::default(),
    }
}
