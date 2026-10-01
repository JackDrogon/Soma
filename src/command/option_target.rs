use crate::app::core::CoreState;
use crate::command::arguments::Args;
use crate::command::cmd::CmdList;
use crate::command::cmd_find::FindState;
use crate::config::options::{
    ArrayKey, OptionDef, OptionError, OptionKind, OptionName, OptionOwner, OptionScope, OptionStore, OptionValue,
};
use bstr::BStr;
use std::cell::RefCell;
use std::ffi::CStr;

/// A command-selected option tree, borrowed only for one local store operation.
pub enum SelectedOptionStore<'a> {
    Global(&'a RefCell<Box<OptionStore>>),
    Local {
        core: &'a CoreState,
        owner: OptionOwner,
    },
}

impl SelectedOptionStore<'_> {
    /// Whether this selection borrows one of the root's global stores.
    pub fn is_global(&self) -> bool {
        matches!(self, Self::Global(_))
    }

    /// Runs one read while holding the selected store's shared borrow.
    pub fn with<R>(&self, operation: impl FnOnce(&OptionStore) -> R) -> R {
        match self {
            Self::Global(options) => operation(&options.borrow()),
            Self::Local {
                core,
                owner,
            } => core.with_registry(|registry| {
                let options = match owner {
                    OptionOwner::Session(key) => {
                        &registry
                            .session(*key)
                            .expect("selected session is live")
                            .options
                    }
                    OptionOwner::Window(key) => {
                        &registry
                            .window_storage(*key)
                            .expect("selected window is live")
                            .options
                    }
                    OptionOwner::Pane(key) => {
                        &registry
                            .pane(*key)
                            .expect("selected pane is live")
                            .options
                    }
                    _ => unreachable!("local options have a model owner"),
                };
                operation(options)
            }),
        }
    }

    /// Runs one mutation while holding the selected store's exclusive borrow.
    pub fn with_mut<R>(&mut self, operation: impl FnOnce(&mut OptionStore) -> R) -> R {
        match self {
            Self::Global(options) => operation(&mut options.borrow_mut()),
            Self::Local {
                core,
                owner,
            } => core.with_registry_mut(|registry| {
                let options = match owner {
                    OptionOwner::Session(key) => {
                        &mut registry
                            .session_mut(*key)
                            .expect("selected session is live")
                            .options
                    }
                    OptionOwner::Window(key) => {
                        &mut registry
                            .window_mut(*key)
                            .expect("selected window is live")
                            .options
                    }
                    OptionOwner::Pane(key) => {
                        &mut registry
                            .pane_mut(*key)
                            .expect("selected pane is live")
                            .options
                    }
                    _ => unreachable!("local options have a model owner"),
                };
                operation(options)
            }),
        }
    }

    /// Names this selected tree for inherited reads.
    pub fn owner(&self, scope: OptionScope, state: &FindState) -> OptionOwner {
        if self.is_global() {
            if scope == OptionScope::SERVER {
                return OptionOwner::Global;
            }
            if scope == OptionScope::SESSION {
                return OptionOwner::GlobalSession;
            }
            return OptionOwner::GlobalWindow;
        }
        if scope == OptionScope::SESSION {
            return OptionOwner::Session(
                state
                    .session_key()
                    .expect("selected session options have a session"),
            );
        }
        if scope == OptionScope::PANE {
            return OptionOwner::Pane(
                state
                    .pane_key()
                    .expect("selected pane options have a pane"),
            );
        }
        OptionOwner::Window(
            state
                .window_key()
                .expect("selected window options have a window"),
        )
    }

    /// Parses an array command between creating its entry and storing the value.
    pub fn set_array(
        &mut self,
        core: &CoreState,
        definition: &'static OptionDef,
        key: Option<&CStr>,
        value: &CStr,
        append: bool,
    ) -> Result<(), OptionError> {
        if definition.kind != OptionKind::Command {
            return self.with_mut(|options| {
                let option = options.entry_or_insert(definition);
                match key {
                    None => {
                        if !append {
                            option.array_clear();
                        }
                        option.array_assign(core, value.to_bytes())
                    }
                    Some(key) => option.array_set(core, key.to_bytes(), value.to_bytes(), append),
                }
            });
        }
        self.with_mut(|options| {
            let option = options.entry_or_insert(definition);
            if key.is_none() && !append {
                option.array_clear();
            }
        });
        let command = CmdList::parse(core, value.to_bytes(), None).map_err(OptionError::from)?;
        self.with_mut(|options| {
            let option = options.entry_or_insert(definition);
            let key = match key {
                Some(key) => option.array_key(key.to_bytes())?,
                None => ArrayKey::Index(option.free_index()),
            };
            option.store_item(key, OptionValue::Command(Some(command)));
            Ok(())
        })
    }
}

/// `no such <kind>: <target>` for a named target, `no current <kind>` otherwise.
fn missing_target(kind: &str, target: Option<&BStr>) -> OptionError {
    let Some(target) = target else {
        return OptionError::new(|message| {
            message.bytes(b"no current ");
            message.bytes(kind.as_bytes());
        });
    };
    OptionError::new(|message| {
        message.bytes(b"no such ");
        message.bytes(kind.as_bytes());
        message.bytes(b": ");
        message.bytes(target);
    })
}

/// The session tree: the global one with `-g`, else the target session's.
fn session_tree<'a>(
    core: &'a CoreState,
    arguments: &Args,
    state: &'a FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>), OptionError> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::SESSION, SelectedOptionStore::Global(core.global_session_options())));
    }
    let session = state
        .session_key()
        .filter(|&key| {
            core.with_registry(|registry| {
                registry
                    .session(key)
                    .is_some()
            })
        });
    let Some(session) = session else {
        return Err(missing_target("session", target));
    };
    Ok((
        OptionScope::SESSION,
        SelectedOptionStore::Local {
            core,
            owner: OptionOwner::Session(session),
        },
    ))
}

/// The window tree: the global one with `-g`, else the target window's.
fn window_tree<'a>(
    core: &'a CoreState,
    arguments: &Args,
    state: &'a FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>), OptionError> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::WINDOW, SelectedOptionStore::Global(core.global_window_options())));
    }
    let window = core.with_registry(|registry| {
        registry
            .winlink(state.winlink_key()?)?
            .window_key()
    });
    let Some(window) = window else {
        return Err(missing_target("window", target));
    };
    Ok((
        OptionScope::WINDOW,
        SelectedOptionStore::Local {
            core,
            owner: OptionOwner::Window(window),
        },
    ))
}

/// The target pane's tree; panes have no global tree of their own.
fn pane_tree<'a>(
    core: &'a CoreState,
    state: &'a FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>), OptionError> {
    let pane = state
        .pane_key()
        .filter(|&key| {
            core.with_registry(|registry| {
                registry
                    .pane(key)
                    .is_some()
            })
        });
    let Some(pane) = pane else {
        return Err(missing_target("pane", target));
    };
    Ok((
        OptionScope::PANE,
        SelectedOptionStore::Local {
            core,
            owner: OptionOwner::Pane(pane),
        },
    ))
}

/// The option tree a command acts on for `name`, and which scope it is: the
/// schema scope decides for a known option (`-p` picks the pane tree of a
/// window option that allows one), the flags decide for a user option.
pub fn scope_from_name<'a>(
    core: &'a CoreState,
    arguments: &Args,
    window: bool,
    name: &[u8],
    state: &'a FindState,
) -> Result<(OptionScope, SelectedOptionStore<'a>), OptionError> {
    let name = crate::platform::bytes::c_string_bytes(name);
    if OptionName::is_user(name) {
        return scope_from_flags(core, arguments, window, state);
    }
    let Some(definition) = OptionDef::find(name) else {
        return Err(OptionError::quoting("unknown option", name));
    };
    let target = arguments.get(b't');
    let window_or_pane = OptionScope::WINDOW.union(OptionScope::PANE);
    if definition.scope == OptionScope::SERVER {
        Ok((OptionScope::SERVER, SelectedOptionStore::Global(core.global_options())))
    } else if definition.scope == OptionScope::SESSION {
        session_tree(core, arguments, state, target)
    } else if definition.scope == window_or_pane && arguments.flag_count(b'p') != 0 {
        pane_tree(core, state, target)
    } else if definition.scope == window_or_pane || definition.scope == OptionScope::WINDOW {
        window_tree(core, arguments, state, target)
    } else {
        unreachable!("the schema gives {name:?} a scope no option tree has")
    }
}

/// The option tree `-s`, `-p`, `-w` (or a window command) or else the session
/// flags select, with `-g` for the global tree, and which scope it is.
pub fn scope_from_flags<'a>(
    core: &'a CoreState,
    arguments: &Args,
    window: bool,
    state: &'a FindState,
) -> Result<(OptionScope, SelectedOptionStore<'a>), OptionError> {
    let target = arguments.get(b't');
    if arguments.flag_count(b's') != 0 {
        return Ok((OptionScope::SERVER, SelectedOptionStore::Global(core.global_options())));
    }
    if arguments.flag_count(b'p') != 0 {
        return pane_tree(core, state, target);
    }
    if window || arguments.flag_count(b'w') != 0 {
        return window_tree(core, arguments, state, target);
    }
    session_tree(core, arguments, state, target)
}
