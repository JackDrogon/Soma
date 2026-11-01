use std::cell::RefCell;
use std::rc::Rc;

use bstr::BStr;
use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_name::OptionName;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::{OptionKind, OptionScope};
use soma_config::options::value::array_key::ArrayKey;
use soma_config::options::value::option_value::OptionValue;
use soma_kernel::error::{
    CommandError, ConfigError, Error, OptionName as ErrorOptionName, Result, TargetObject,
};
use soma_language::args::Args;
use soma_language::cmd_list::CmdList;
use soma_mux::mux_state::MuxState;
use soma_text::c_string;

use crate::target::find_state::FindState;

/// A command-selected option tree, borrowed only for one local store operation.
pub enum SelectedOptionStore<'a> {
    /// A role-global tree borrowed directly from configuration storage.
    Global(&'a RefCell<Box<OptionStore>>),
    /// A model-owned tree resolved through the registry for each operation.
    Local {
        /// Registry access used to borrow the live owner's option tree.
        mux: &'a MuxState,
        /// Session, window or pane identity selected by the command.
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
                mux,
                owner,
            } => {
                let registry = mux.borrow_registry();
                let options = match owner {
                    OptionOwner::Session(key) => registry
                        .session(*key)
                        .expect("selected session is live")
                        .options(),
                    OptionOwner::Window(key) => registry
                        .window_storage(*key)
                        .expect("selected window is live")
                        .options(),
                    OptionOwner::Pane(key) => registry
                        .pane(*key)
                        .expect("selected pane is live")
                        .options(),
                    _ => unreachable!("local options have a model owner"),
                };
                operation(options)
            }
        }
    }

    /// Runs one mutation while holding the selected store's exclusive borrow.
    pub fn with_mut<R>(&mut self, operation: impl FnOnce(&mut OptionStore) -> R) -> R {
        match self {
            Self::Global(options) => operation(&mut options.borrow_mut()),
            Self::Local {
                mux,
                owner,
            } => {
                let mut registry = mux
                    .registry()
                    .borrow_mut();
                let options = match owner {
                    OptionOwner::Session(key) => registry
                        .session_mut(*key)
                        .expect("selected session is live")
                        .options_mut(),
                    OptionOwner::Window(key) => registry
                        .window_mut(*key)
                        .expect("selected window is live")
                        .options_mut(),
                    OptionOwner::Pane(key) => registry
                        .pane_mut(*key)
                        .expect("selected pane is live")
                        .options_mut(),
                    _ => unreachable!("local options have a model owner"),
                };
                operation(options)
            }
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
    /// Port of `cmd_set_option_exec()`'s array path, separating command parsing from the store borrow.
    /// The entry (and requested clear) precedes parsing, even when parsing later fails.
    /// # Errors
    /// Propagates array-key/value or command-parse errors without undoing earlier entry/clear effects.
    pub fn set_array(
        &mut self,
        parse: impl FnOnce(&[u8]) -> Result<Rc<CmdList>>,
        definition: &'static OptionDef,
        key: Option<&[u8]>,
        value: &[u8],
        append: bool,
    ) -> Result<()> {
        // Step 1: non-command arrays can validate and store entirely under their original mutation borrow.
        if definition.kind != OptionKind::Command {
            return self.with_mut(|options| {
                let option = options.entry_or_insert(definition);
                if let Some(key) = key {
                    return option.array_set(key, value, append);
                }
                if !append {
                    option.array_clear();
                }
                option.array_assign(value)
            });
        }
        // Step 2: create/clear first, then parse outside storage because parsing may reenter option reads.
        self.with_mut(|options| {
            let option = options.entry_or_insert(definition);
            if key.is_none() && !append {
                option.array_clear();
            }
        });
        let command = parse(value)?;
        // Step 3: resolve the destination key only after successful parsing, retaining original error order.
        self.with_mut(|options| {
            let option = options.entry_or_insert(definition);
            if let Some(key) = key {
                return option.array_set_command(key, command);
            }
            let key = ArrayKey::Index(option.free_index());
            option.store_item(key, OptionValue::Command(Some(command)));
            Ok(())
        })
    }
}

/// `no such <kind>: <target>` for a named target, `no current <kind>` otherwise.
fn missing_target(object: TargetObject, target: Option<&BStr>) -> Error {
    match target {
        Some(target) => CommandError::TargetUnknown {
            object,
            name: target.into(),
        }
        .into(),
        None => CommandError::TargetCurrentMissing {
            object,
        }
        .into(),
    }
}

/// The session tree: the global one with `-g`, else the target session's.
fn session_tree<'a>(
    globals: &'a ConfigGlobals,
    mux: &'a MuxState,
    arguments: &Args,
    state: &FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>)> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::SESSION, SelectedOptionStore::Global(globals.global_session_options())));
    }
    let session = state
        .session_key()
        .filter(|&key| {
            mux.borrow_registry()
                .session(key)
                .is_some()
        });
    let Some(session) = session else {
        return Err(missing_target(TargetObject::Session, target));
    };
    Ok((
        OptionScope::SESSION,
        SelectedOptionStore::Local {
            mux,
            owner: OptionOwner::Session(session),
        },
    ))
}

/// The window tree: the global one with `-g`, else the target window's.
fn window_tree<'a>(
    globals: &'a ConfigGlobals,
    mux: &'a MuxState,
    arguments: &Args,
    state: &FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>)> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::WINDOW, SelectedOptionStore::Global(globals.global_window_options())));
    }
    let window = {
        let registry = mux.borrow_registry();
        state
            .winlink_key()
            .and_then(|key| {
                registry
                    .winlink(key)?
                    .window_key()
            })
    };
    let Some(window) = window else {
        return Err(missing_target(TargetObject::Window, target));
    };
    Ok((
        OptionScope::WINDOW,
        SelectedOptionStore::Local {
            mux,
            owner: OptionOwner::Window(window),
        },
    ))
}

/// The target pane's tree; panes have no global tree of their own.
fn pane_tree<'a>(
    mux: &'a MuxState,
    state: &FindState,
    target: Option<&BStr>,
) -> Result<(OptionScope, SelectedOptionStore<'a>)> {
    let pane = state
        .pane_key()
        .filter(|&key| {
            mux.borrow_registry()
                .pane(key)
                .is_some()
        });
    let Some(pane) = pane else {
        return Err(missing_target(TargetObject::Pane, target));
    };
    Ok((
        OptionScope::PANE,
        SelectedOptionStore::Local {
            mux,
            owner: OptionOwner::Pane(pane),
        },
    ))
}

/// The option tree a command acts on for `name`, and which scope it is: the
/// schema scope decides for a known option (`-p` picks the pane tree of a
/// window option that allows one), the flags decide for a user option.
pub fn scope_from_name<'a>(
    globals: &'a ConfigGlobals,
    mux: &'a MuxState,
    arguments: &Args,
    window: bool,
    name: &[u8],
    state: &FindState,
) -> Result<(OptionScope, SelectedOptionStore<'a>)> {
    let name = c_string::c_string_bytes(name);
    if OptionName::is_user(name) {
        return scope_from_flags(globals, mux, arguments, window, state);
    }
    let Some(definition) = OptionDef::find(name) else {
        return Err(ConfigError::OptionUnknown {
            name: ErrorOptionName::Supplied(name.into()),
        }
        .into());
    };
    let target = arguments.get(b't');
    let window_or_pane = OptionScope::WINDOW.union(OptionScope::PANE);
    if definition.scope == OptionScope::SERVER {
        Ok((OptionScope::SERVER, SelectedOptionStore::Global(globals.global_options())))
    } else if definition.scope == OptionScope::SESSION {
        session_tree(globals, mux, arguments, state, target)
    } else if definition.scope == window_or_pane && arguments.flag_count(b'p') != 0 {
        pane_tree(mux, state, target)
    } else if definition.scope == window_or_pane || definition.scope == OptionScope::WINDOW {
        window_tree(globals, mux, arguments, state, target)
    } else {
        unreachable!("the schema gives {name:?} a scope no option tree has")
    }
}

/// The option tree `-s`, `-p`, `-w` (or a window command) or else the session
/// flags select, with `-g` for the global tree, and which scope it is.
pub fn scope_from_flags<'a>(
    globals: &'a ConfigGlobals,
    mux: &'a MuxState,
    arguments: &Args,
    window: bool,
    state: &FindState,
) -> Result<(OptionScope, SelectedOptionStore<'a>)> {
    let target = arguments.get(b't');
    if arguments.flag_count(b's') != 0 {
        return Ok((OptionScope::SERVER, SelectedOptionStore::Global(globals.global_options())));
    }
    if arguments.flag_count(b'p') != 0 {
        return pane_tree(mux, state, target);
    }
    if window || arguments.flag_count(b'w') != 0 {
        return window_tree(globals, mux, arguments, state, target);
    }
    session_tree(globals, mux, arguments, state, target)
}

#[cfg(test)]
mod tests {
    use soma_kernel::error::Message;

    use super::*;

    /// C cmd-set-option.c:367 and options.c:638 preserve array clears and successfully converted prefixes on failure.
    #[test]
    fn colour_array_failures_keep_the_clear_and_successful_prefix() {
        use crate::test_fixtures;
        for append in [false, true] {
            for (value, prefix) in [(b"nope blue".as_slice(), false), (b"red nope blue".as_slice(), true)] {
                let core = test_fixtures::test_core();
                let definition = OptionDef::find(b"pane-colours").unwrap();
                let store = core
                    .mux_borrow()
                    .globals()
                    .global_window_options();
                store
                    .borrow_mut()
                    .entry_or_insert(definition)
                    .array_set(b"3", b"green", false)
                    .unwrap();
                let mut selected = SelectedOptionStore::Global(store);
                let error = selected
                    .set_array(
                        |_| panic!("colour arrays do not compile commands"),
                        definition,
                        None,
                        value,
                        append,
                    )
                    .unwrap_err();
                assert_eq!(error.message(), b"bad colour: nope");
                selected.with(|options| {
                    let option = options
                        .get_only(b"pane-colours")
                        .unwrap();
                    assert_eq!(
                        option
                            .array_items()
                            .count(),
                        usize::from(prefix) + usize::from(append)
                    );
                    assert_eq!(
                        option
                            .array_item_at(0)
                            .map(|item| item.number()),
                        prefix.then_some(1)
                    );
                    assert_eq!(
                        option
                            .array_item_at(3)
                            .map(|item| item.number()),
                        append.then_some(2)
                    );
                    assert!(
                        option
                            .array_item_at(1)
                            .is_none(),
                        "no items after the refused colour may commit"
                    );
                });
            }
        }
    }

    /// C options.c:561,615 validates a non-command array key before its colour and preserves refused items.
    #[test]
    fn colour_array_key_errors_precede_value_errors_without_replacing_items() {
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let definition = OptionDef::find(b"pane-colours").unwrap();
        let mut selected = SelectedOptionStore::Global(
            core.mux_borrow()
                .globals()
                .global_window_options(),
        );
        selected.with_mut(|options| {
            options
                .entry_or_insert(definition)
                .array_set(b"0", b"green", false)
                .unwrap();
        });
        for (key, expected) in
            [(b"4294967296".as_slice(), b"bad array key: 4294967296".as_slice()), (b"0", b"bad colour: nope")]
        {
            let error = selected
                .set_array(
                    |_| panic!("colour arrays do not compile commands"),
                    definition,
                    Some(key),
                    b"nope",
                    false,
                )
                .unwrap_err();
            assert_eq!(error.message(), expected);
            selected.with(|options| {
                let option = options
                    .get_only(b"pane-colours")
                    .unwrap();
                assert_eq!(
                    option
                        .array_items()
                        .count(),
                    1
                );
                assert_eq!(
                    option
                        .array_item_at(0)
                        .unwrap()
                        .number(),
                    2
                );
            });
        }
    }

    /// C cmd-set-option.c:369 and options.c:659 clear an empty replacement but leave an empty append unchanged.
    #[test]
    fn empty_array_assignment_clears_only_without_append() {
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let definition = OptionDef::find(b"pane-colours").unwrap();
        let mut selected = SelectedOptionStore::Global(
            core.mux_borrow()
                .globals()
                .global_window_options(),
        );
        selected.with_mut(|options| {
            options
                .entry_or_insert(definition)
                .array_set(b"4", b"red", false)
                .unwrap();
        });
        for append in [true, false] {
            selected
                .set_array(|_| panic!("colour arrays do not compile commands"), definition, None, b"", append)
                .unwrap();
            selected.with(|options| {
                let option = options
                    .get_only(b"pane-colours")
                    .unwrap();
                assert_eq!(
                    option
                        .array_items()
                        .count(),
                    usize::from(append)
                );
                assert_eq!(
                    option
                        .array_item_at(4)
                        .map(|item| item.number()),
                    append.then_some(1)
                );
            });
        }
    }

    mod option_store_snapshot {
        //! One pass over real option trees built from the whole schema, pinned by a hash
        //! of its rendered text.

        use std::io::Write as _;

        use bstr::BString;
        use soma_config::options::option_def::OptionDef;
        use soma_config::options::option_entry::OptionEntry;
        use soma_config::options::option_name::OptionName;
        use soma_config::options::option_owner::OptionOwner;
        use soma_config::options::option_store::{OptionStore, OptionTextUpdate};
        use soma_config::options::schema::{OptionFlags, OptionKind, OptionScope};
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_config::options::value::array_key::ArrayKey;
        use soma_config::options::value::option_value::OptionValue;
        use soma_kernel::cell::GRID_DEFAULT_CELL;
        use soma_kernel::error::{Code, ConfigError, Message, Result};
        use soma_kernel::geometry::Size;
        use soma_kernel::style::Style;
        use soma_server::pane_create;
        use soma_text::c_string::c_string_bytes;

        use crate::parser;
        use crate::test_fixtures::CommandFixture;

        const LABELS: [&str; 6] = ["server", "global-session", "global-window", "session", "window", "pane"];
        const SESSION: usize = 3;
        const WINDOW: usize = 4;
        const PANE: usize = 5;

        /// FNV-1a over the transcript; stable across toolchains, unlike `DefaultHasher`.
        /// Includes the current status formats, window command, copy match count, popup removal and help alias.
        const TRANSCRIPT_HASH: u64 = 14_684_862_241_789_755_305;

        fn fnv1a(bytes: &[u8]) -> u64 {
            // Wraps like C: FNV-1a multiplies modulo 2^64.
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        /// The trees a server builds from the schema, installed as the process globals
        /// so unset-to-default behaves as it does for real global options.
        fn build_trees(core: &CommandFixture) -> [OptionOwner; 6] {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            // Installed first, as tmux does: parsing command defaults reads
            // `command-alias` from the server options.
            for oe in OPTIONS_TABLE {
                if oe
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    let prepared = oe
                        .default_command()
                        .and_then(|bytes| parser::entry::parse(core.command_borrow(), bytes, None).ok());
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    options.set_default(oe, prepared);
                }
                if oe
                    .scope
                    .contains(OptionScope::SESSION)
                {
                    let prepared = oe
                        .default_command()
                        .and_then(|bytes| parser::entry::parse(core.command_borrow(), bytes, None).ok());
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    options.set_default(oe, prepared);
                }
                if oe
                    .scope
                    .contains(OptionScope::WINDOW)
                {
                    let prepared = oe
                        .default_command()
                        .and_then(|bytes| parser::entry::parse(core.command_borrow(), bytes, None).ok());
                    let mut options = globals
                        .global_window_options()
                        .borrow_mut();
                    options.set_default(oe, prepared);
                }
            }

            use crate::test_fixtures;
            let session = test_fixtures::indexed_session(mux, b"options", 0, 0);
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .unset(b"lock-after-time", None, None)
                    .unwrap();
            });
            let window = test_fixtures::window(
                core.server_borrow(),
                Size {
                    width: 80,
                    height: 24,
                },
            );
            mux.with_registry_mut(|registry| {
                let options = registry
                    .window_mut(window)
                    .unwrap()
                    .options_mut();
                options
                    .unset(b"automatic-rename", None, None)
                    .unwrap();
            });
            let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            [
                OptionOwner::Global,
                OptionOwner::GlobalSession,
                OptionOwner::GlobalWindow,
                OptionOwner::Session(session),
                OptionOwner::Window(window),
                OptionOwner::Pane(pane),
            ]
        }

        /// Given a session without a local value, when read and then overridden/unset, then inheritance stays live.
        #[test]
        fn session_lookups_fall_back_to_global_and_local_values_take_precedence() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let trees = build_trees(&core);
            let session = core.options(trees[SESSION]);
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(b"status-left", b"global\xff", false);

            // When / Then
            assert_eq!(session.string(b"status-left"), b"global\xff", "global fallback");
            session.find_text(b"status-left", true, |found| {
                assert!(found.is_none(), "local-only lookup inherited")
            });
            session.find_text(b"status-left", false, |found| {
                assert_eq!(
                    found
                        .unwrap()
                        .0
                        .to_bytes(
                            core.format_borrow()
                                .characters(),
                            None,
                            false
                        ),
                    b"global\xff",
                    "resolved fallback"
                );
            });
            with_store_mut(&core, trees[SESSION], |options| {
                options.set_string(b"status-left", b"local", false);
            });
            assert_eq!(session.string(b"status-left"), b"local", "local precedence");
            with_store_mut(&core, trees[SESSION], |options| {
                options
                    .unset(b"status-left", None, None)
                    .unwrap()
            });
            assert_eq!(session.string(b"status-left"), b"global\xff", "fallback after unset");
        }

        /// Given an inherited style, when parsed twice, then the cached style is unchanged and a setter invalidates it.
        #[test]
        fn inherited_style_cache_is_invalidated_by_a_new_value() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let trees = build_trees(&core);
            let window = core.options(trees[WINDOW]);
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"fg=red", false);

            // When
            let style_links = core
                .format_borrow()
                .style_links();
            let first = window
                .style(b"window-status-style", style_links, |text| text)
                .expect("valid red style");
            let cached = window
                .style(b"window-status-style", style_links, |text| text)
                .expect("cached red style");
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"fg=blue", false);
            let changed = window
                .style(b"window-status-style", style_links, |text| text)
                .expect("valid blue style");

            // Then
            assert_eq!(first.to_bytes(style_links), cached.to_bytes(style_links), "cached style changed");
            assert_ne!(
                first.to_bytes(style_links),
                changed.to_bytes(style_links),
                "style setter retained the old cache"
            );
        }

        fn with_store<R>(core: &CommandFixture, owner: OptionOwner, read: impl FnOnce(&OptionStore) -> R) -> R {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            match owner {
                OptionOwner::Global => read(
                    &globals
                        .global_options()
                        .borrow(),
                ),
                OptionOwner::GlobalSession => read(
                    &globals
                        .global_session_options()
                        .borrow(),
                ),
                OptionOwner::GlobalWindow => read(
                    &globals
                        .global_window_options()
                        .borrow(),
                ),
                OptionOwner::Session(key) => mux.with_registry(|registry| {
                    read(
                        registry
                            .session(key)
                            .expect("registered session exists")
                            .options(),
                    )
                }),
                OptionOwner::Window(key) => mux.with_registry(|registry| {
                    read(
                        registry
                            .window_storage(key)
                            .expect("registered window exists")
                            .options(),
                    )
                }),
                OptionOwner::Pane(key) => mux.with_registry(|registry| {
                    read(
                        registry
                            .pane(key)
                            .expect("registered pane exists")
                            .options(),
                    )
                }),
            }
        }

        fn with_store_mut<R>(
            core: &CommandFixture,
            owner: OptionOwner,
            update: impl FnOnce(&mut OptionStore) -> R,
        ) -> R {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            match owner {
                OptionOwner::Global => update(
                    &mut globals
                        .global_options()
                        .borrow_mut(),
                ),
                OptionOwner::GlobalSession => update(
                    &mut globals
                        .global_session_options()
                        .borrow_mut(),
                ),
                OptionOwner::GlobalWindow => update(
                    &mut globals
                        .global_window_options()
                        .borrow_mut(),
                ),
                OptionOwner::Session(key) => mux.with_registry_mut(|registry| {
                    update(
                        registry
                            .session_mut(key)
                            .expect("registered session exists")
                            .options_mut(),
                    )
                }),
                OptionOwner::Window(key) => mux.with_registry_mut(|registry| {
                    update(
                        registry
                            .window_mut(key)
                            .expect("registered window exists")
                            .options_mut(),
                    )
                }),
                OptionOwner::Pane(key) => mux.with_registry_mut(|registry| {
                    update(
                        registry
                            .pane_mut(key)
                            .expect("registered pane exists")
                            .options_mut(),
                    )
                }),
            }
        }

        fn label(trees: &[OptionOwner; 6], owner: OptionOwner) -> &'static str {
            trees
                .iter()
                .position(|tree| *tree == owner)
                .map_or("unknown", |index| LABELS[index])
        }

        fn owner_chain(trees: &[OptionOwner; 6], from: usize) -> [Option<OptionOwner>; 3] {
            match from {
                SESSION => [Some(trees[SESSION]), Some(trees[1]), None],
                WINDOW => [Some(trees[WINDOW]), Some(trees[2]), None],
                PANE => [Some(trees[PANE]), Some(trees[WINDOW]), Some(trees[2])],
                _ => [Some(trees[from]), None, None],
            }
        }

        fn entry_owner(
            core: &CommandFixture,
            trees: &[OptionOwner; 6],
            from: usize,
            name: &[u8],
        ) -> Option<OptionOwner> {
            owner_chain(trees, from)
                .into_iter()
                .flatten()
                .find(|owner| {
                    with_store(core, *owner, |store| {
                        store
                            .get_only(name)
                            .is_some()
                    })
                })
        }

        /// A `Result` recorded in the same shape as a C return code and cause.
        fn record_result(out: &mut Vec<u8>, operation: &str, subject: &str, result: Result<()>) {
            match result {
                Ok(()) => writeln!(out, "{operation} {subject:?} -> 0").unwrap(),
                Err(error) => {
                    let message = BString::from(error.message());
                    writeln!(out, "{operation} {subject:?} -> -1 cause={message:?}").unwrap()
                }
            }
        }

        fn set(
            out: &mut Vec<u8>,
            core: &CommandFixture,
            owner: OptionOwner,
            name: &str,
            value: Option<&str>,
            append: bool,
        ) {
            let definition = OptionDef::find(name.as_bytes());
            let style_links = core
                .format_borrow()
                .style_links();
            let result = with_store_mut(core, owner, |options| {
                options.set_from_text(
                    style_links,
                    (
                        core.mux_borrow()
                            .widths(),
                        core.format_borrow()
                            .characters(),
                    ),
                    definition,
                    name.as_bytes(),
                    OptionTextUpdate {
                        value: value.map(str::as_bytes),
                        append,
                        inherited_number: None,
                    },
                )
            });
            record_result(out, "set", name, result);
        }

        /// The entry `set-option` writes an array item into: this tree's own, created
        /// empty when only a parent holds the option.
        fn own_array<'a>(options: &'a mut OptionStore, name: &str) -> &'a mut OptionEntry {
            if options
                .get_only(name.as_bytes())
                .is_none()
            {
                let definition = OptionDef::find(name.as_bytes()).expect("array option is in the schema");
                options
                    .set_default(definition, None)
                    .array_clear();
            }
            options
                .get_only_mut(name.as_bytes())
                .expect("the array entry exists")
        }

        fn array_set(
            out: &mut Vec<u8>,
            core: &CommandFixture,
            owner: OptionOwner,
            name: &str,
            key: &str,
            value: Option<&str>,
            append: bool,
        ) {
            if let Some(value) = value
                && OptionDef::find(name.as_bytes())
                    .is_some_and(|definition| definition.kind == OptionKind::Command && definition.is_array())
            {
                let result = (|| {
                    // The legacy store-level fixture validates keys before compiling an individual item.
                    with_store_mut(core, owner, |options| own_array(options, name).array_key(key.as_bytes()))?;
                    let command = parser::entry::parse(core.command_borrow(), value.as_bytes(), None)?;
                    with_store_mut(core, owner, |options| {
                        own_array(options, name).array_set_command(key.as_bytes(), command)
                    })
                })();
                record_result(out, "array-set", key, result);
                return;
            }
            let result = with_store_mut(core, owner, |options| {
                let option = own_array(options, name);
                match value {
                    Some(value) => option.array_set(key.as_bytes(), value.as_bytes(), append),
                    None => option.array_unset(key.as_bytes()),
                }
            });
            record_result(out, "array-set", key, result);
        }

        fn array_assign(out: &mut Vec<u8>, core: &CommandFixture, owner: OptionOwner, name: &str, value: &str) {
            if OptionDef::find(name.as_bytes())
                .is_some_and(|definition| definition.kind == OptionKind::Command && definition.is_array())
            {
                let index = with_store_mut(core, owner, |options| own_array(options, name).free_index());
                let result = if value.is_empty() {
                    Ok(())
                } else {
                    parser::entry::parse(core.command_borrow(), value.as_bytes(), None).map(|command| {
                        with_store_mut(core, owner, |options| {
                            own_array(options, name)
                                .store_item(ArrayKey::Index(index), OptionValue::Command(Some(command)));
                        });
                    })
                };
                record_result(out, "array-assign", value, result);
                return;
            }
            let result =
                with_store_mut(core, owner, |options| own_array(options, name).array_assign(value.as_bytes()));
            record_result(out, "array-assign", value, result);
        }

        fn unset(out: &mut Vec<u8>, core: &CommandFixture, owner: OptionOwner, name: &str, key: Option<&str>) {
            let is_set = with_store(core, owner, |options| {
                options
                    .get_only(name.as_bytes())
                    .is_some()
            });
            if !is_set {
                writeln!(out, "unset {name:?} -> not set here").unwrap();
                return;
            }
            let result = with_store_mut(core, owner, |options| {
                options
                    .unset(name.as_bytes(), key.map(str::as_bytes), None)
                    .map(|monitor| {
                        assert!(monitor.is_none(), "scalar/array fixture has no hook registration");
                    })
            });
            record_result(out, "unset", name, result);
        }

        fn style(out: &mut Vec<u8>, core: &CommandFixture, trees: &[OptionOwner; 6], from: usize, name: &str) {
            let style = core
                .options(trees[from])
                .with_entry(name.as_bytes(), |entry| {
                    entry.and_then(|entry| {
                        if !entry.is_string() {
                            return None;
                        }
                        let colour_only = entry
                            .definition()
                            .is_some_and(|definition| {
                                definition
                                    .flags
                                    .contains(OptionFlags::COLOUR)
                            });
                        let mut style = Style::from(GRID_DEFAULT_CELL);
                        let style_links = core
                            .format_borrow()
                            .style_links();
                        style
                            .parse_option(style_links, entry.required_string(name.as_bytes()), colour_only)
                            .ok()
                            .map(|()| style)
                    })
                });
            if let Some(style) = style {
                let style_links = core
                    .format_borrow()
                    .style_links();
                let text = style.to_bytes(style_links);
                writeln!(out, "style {name:?} -> {:?}", String::from_utf8_lossy(&text)).unwrap();
            } else {
                writeln!(out, "style {name:?} -> invalid").unwrap();
            }
        }

        /// Every entry in name order; arrays item by item in key order, then joined.
        fn dump_tree(out: &mut Vec<u8>, core: &CommandFixture, name: &str, owner: OptionOwner) {
            let formats = core.format_borrow();
            writeln!(out, "[{name}]").unwrap();
            with_store(core, owner, |options| {
                for entry in options.entries() {
                    let option = entry.name();
                    if entry.is_array() {
                        for item in entry.array_items() {
                            let key = item.key();
                            let value = entry.to_bytes(formats.characters(), Some(c_string_bytes(&key)), false);
                            writeln!(out, "{option:?}[{key:?}] = {value:?}").unwrap();
                        }
                        let joined = entry.to_bytes(formats.characters(), None, false);
                        writeln!(out, "{option:?} = {joined:?}").unwrap();
                    } else {
                        let plain = entry.to_bytes(formats.characters(), None, false);
                        let numeric = entry.to_bytes(formats.characters(), None, true);
                        writeln!(out, "{option:?} = {plain:?} / {numeric:?}").unwrap();
                    }
                }
            });
        }

        fn lookups(out: &mut Vec<u8>, core: &CommandFixture, trees: &[OptionOwner; 6], from: usize) {
            for name in [
                "base-index",
                "status-left",
                "@user",
                "automatic-rename",
                "pane-colours",
                "update-environment",
                "history-limit",
                "window-status-style",
                "no-such-option",
            ] {
                let value = core
                    .options(trees[from])
                    .with_entry(name.as_bytes(), |option| {
                        option.map(|option| {
                            option.to_bytes(
                                core.format_borrow()
                                    .characters(),
                                None,
                                false,
                            )
                        })
                    });
                let Some(value) = value else {
                    writeln!(out, "get {} {name:?} -> missing", LABELS[from]).unwrap();
                    continue;
                };
                let owner =
                    entry_owner(core, trees, from, name.as_bytes()).expect("resolved entry has an owner");
                writeln!(out, "get {} {name:?} -> {} {value:?}", LABELS[from], label(trees, owner)).unwrap();
            }
        }

        fn matches(out: &mut Vec<u8>, core: &CommandFixture, trees: &[OptionOwner; 6], from: usize) {
            for text in [
                "automatic-ren",
                "status-l",
                "pane-colours[3]",
                "pane-colours[003]",
                "update-environment[name]",
                "pane-colours[]",
                "@user",
                "nope",
            ] {
                let found = OptionName::resolve(text.as_bytes()).map(|name| {
                    let (name, key) = name.into_parts();
                    let option_name = core
                        .options(trees[from])
                        .with_entry(&name, |option| option.map(|option| BString::from(option.name())));
                    option_name.map(|option_name| (option_name, name, key))
                });
                let ambiguous = found
                    .as_ref()
                    .is_err_and(|error| {
                        matches!(error.code(), Code::Config(ConfigError::OptionAmbiguous { .. }))
                    });
                write!(out, "match {} {text:?} -> ambiguous={}", LABELS[from], u8::from(ambiguous)).unwrap();
                if let Ok(Some((option_name, resolved_name, key))) = found {
                    let owner =
                        entry_owner(core, trees, from, &resolved_name).expect("resolved entry has an owner");
                    write!(out, " {option_name:?} in {}", label(trees, owner)).unwrap();
                    if let Some(key) = key {
                        write!(out, " key={key:?}").unwrap();
                    }
                }
                out.push(b'\n');
            }
        }

        fn run_corpus(out: &mut Vec<u8>, core: &CommandFixture, trees: &[OptionOwner; 6]) {
            let [server, global_session, global_window, session, window, pane] = *trees;

            // Scalars of every kind, their appends, toggles and rejected values.
            set(out, core, global_session, "status-left", Some("[#S] x"), false);
            set(out, core, global_session, "status-left", Some(" more"), true);
            set(out, core, session, "status-left", Some("mine"), false);
            set(out, core, session, "base-index", Some("3"), false);
            set(out, core, session, "base-index", Some("-5"), false);
            set(out, core, session, "base-index", Some("x"), false);
            set(out, core, session, "status", Some("2"), false);
            set(out, core, session, "status", Some("sometimes"), false);
            set(out, core, window, "mode-keys", None, false);
            set(out, core, global_session, "prefix", Some("C-a"), false);
            set(out, core, global_session, "prefix", Some("Nope-Nope"), false);
            set(out, core, global_session, "status-bg", Some("colour123"), false);
            set(out, core, global_session, "status-bg", Some("mauve"), false);
            set(out, core, global_window, "display-panes-colour", Some("red"), false);
            set(out, core, global_window, "display-panes-colour", Some("mauve"), false);
            set(out, core, window, "automatic-rename", None, false);
            set(out, core, pane, "automatic-rename", Some("yes"), false);
            set(out, core, pane, "automatic-rename", Some("maybe"), false);
            set(out, core, server, "buffer-limit", Some("1"), false);
            set(out, core, server, "buffer-limit", Some("0"), false);
            set(out, core, global_window, "window-status-style", Some("fg=red,bold"), false);
            set(out, core, window, "window-status-style", Some("bg=blue"), false);
            set(out, core, window, "window-status-style", Some("fg=nope"), false);
            set(out, core, global_session, "status-left", None, false);
            set(out, core, pane, "not-an-option", Some("x"), false);

            // User options are strings that append without a separator.
            with_store_mut(core, pane, |options| {
                options.set_string(b"@user", b"v1", false);
                options.set_string(b"@user", b"v2", true);
            });
            with_store_mut(core, session, |options| {
                options.set_string(b"@user", b"s", false);
            });

            // Styles, including the cached second read and a format that cannot be
            // expanded without a tree.
            style(out, core, trees, WINDOW, "window-status-style");
            style(out, core, trees, WINDOW, "window-status-style");
            style(out, core, trees, PANE, "window-status-style");
            with_store_mut(core, window, |options| {
                options.set_string(b"window-status-style", b"#{?pane_active,fg=red,}", false);
            });
            style(out, core, trees, WINDOW, "window-status-style");
            style(out, core, trees, WINDOW, "status-left");
            style(out, core, trees, WINDOW, "no-such-option");

            // A string array: assignment splits on the separator into the first free
            // indexes, and named keys sort after every number.
            with_store_mut(core, session, |options| {
                own_array(options, "update-environment").array_clear();
            });
            array_assign(out, core, session, "update-environment", "FOO BAR,,BAZ");
            array_set(out, core, session, "update-environment", "7", Some("seven"), false);
            array_set(out, core, session, "update-environment", "7", Some("+"), true);
            array_set(out, core, session, "update-environment", "8", Some("eight"), true);
            array_set(out, core, session, "update-environment", "name", Some("named"), false);
            array_set(out, core, session, "update-environment", "Name", Some("Named"), false);
            array_set(out, core, session, "update-environment", "010", Some("ten"), false);
            array_set(out, core, session, "update-environment", "", Some("empty-key"), false);
            array_set(out, core, session, "update-environment", "99999999999", Some("too-big"), false);
            array_set(out, core, session, "update-environment", "4294967295", Some("max"), false);
            array_set(out, core, session, "update-environment", "1", None, false);
            array_assign(out, core, session, "update-environment", "FILL");
            array_assign(out, core, session, "update-environment", "");
            unset(out, core, session, "update-environment", Some("8"));
            unset(out, core, session, "update-environment", Some("x!"));
            unset(out, core, session, "update-environment", Some(""));

            // A colour array and its rejected values.
            array_set(out, core, window, "pane-colours", "3", Some("red"), false);
            array_set(out, core, window, "pane-colours", "0", Some("colour7"), false);
            array_set(out, core, window, "pane-colours", "1", Some("mauve"), false);
            array_set(out, core, window, "pane-colours", "1", Some("blue"), true);
            array_assign(out, core, window, "pane-colours", "green,yellow");

            // A hook: an array of commands whose separator is empty, so assignment
            // takes the whole text as one command.
            array_assign(
                out,
                core,
                global_session,
                "after-bind-key",
                "display-message hi; display-message there",
            );
            array_set(out, core, global_session, "after-bind-key", "4", Some("list-keys"), false);
            array_set(
                out,
                core,
                global_session,
                "after-bind-key",
                "5",
                Some("display-message \"unterminated"),
                false,
            );
            array_set(out, core, global_session, "after-bind-key", "4", Some("list-keys"), true);

            // A scalar option is not an array.
            array_set(out, core, session, "base-index", "0", Some("x"), false);

            // Unsetting removes a local value and resets a global one to its default.
            unset(out, core, session, "base-index", None);
            unset(out, core, session, "base-index", None);
            unset(out, core, global_session, "status-left", None);
            unset(out, core, window, "window-status-style", None);
            unset(out, core, pane, "@user", None);
            unset(out, core, global_window, "pane-colours", None);
        }

        #[test]
        fn listings_lookups_and_errors_are_unchanged() {
            use crate::test_fixtures;
            let mut out = Vec::new();
            let core = test_fixtures::test_core();
            let trees = build_trees(&core);
            run_corpus(&mut out, &core, &trees);
            for (index, name) in LABELS
                .iter()
                .enumerate()
            {
                dump_tree(&mut out, &core, name, trees[index]);
            }
            for from in [SESSION, WINDOW, PANE] {
                lookups(&mut out, &core, &trees, from);
                matches(&mut out, &core, &trees, from);
            }
            let hash = fnv1a(&out);
            assert_eq!(hash, TRANSCRIPT_HASH, "option transcript changed:\n{}", String::from_utf8_lossy(&out));
        }
    }
}
