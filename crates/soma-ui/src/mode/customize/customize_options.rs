use std::ptr;
use std::rc::Rc;

use bstr::{BStr, BString};
use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_array_item::OptionArrayItem;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionFlags;
use soma_config::options::table::OPTIONS_TABLE;
use soma_events::hooks::hook_monitor::HookMonitor;
use soma_events::monitor::monitor_ref::MonitorRef;
use soma_format::format_tree::FormatTree;
use soma_format::syntax::format_true;
use soma_id::resolved_target::ResolvedTarget;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::mux_state::MuxState;

use super::customize_item::{CustomizeItemKind, CustomizeOptionKind, CustomizeScope};
use super::customize_mode_state::CustomizeModeState;
use super::customize_owner::{CustomizeOwner, window_customize_scope_text};
use super::option_snapshot::{CustomizeOptionAnnotations, CustomizeOptionSnapshot};
use super::scope_owner::CustomizeScopeOwner;
use crate::mode::list::nodes::{ObjectTag, TreeNodeId};
use crate::mode::list::tree_item::TreeItem;
use crate::ui_borrow::UiBorrow;

/// Option rows are assembled from owned snapshots, with no store borrow across expansion.
/// Borrows UI inputs and a mode snapshot; edits require current target-owner validation before changes.
pub(super) struct CustomizeOptions<'a> {
    ui: UiBorrow<'a>,
    mode: &'a CustomizeModeState,
}

/// Borrowed group heading with the tree tag used to preserve group identity across rebuilds.
pub(super) struct CustomizeGroup<'a> {
    pub title: &'a [u8],
    pub tag: u64,
}

/// Port of `window_customize_get_tag()`: selects an array-item address, user-option address or schema tag.
/// A supplied definition must belong to `OPTIONS_TABLE`; address-derived tags identify rows, not owned objects.
pub(super) fn window_customize_get_tag(
    option: &OptionEntry,
    item: Option<&OptionArrayItem>,
    definition: Option<&OptionDef>,
) -> u64 {
    if let Some(item) = item {
        return ptr::from_ref(item).addr() as u64;
    }
    let Some(definition) = definition else {
        return ptr::from_ref(option).addr() as u64;
    };
    let Some(index) = OPTIONS_TABLE
        .iter()
        .position(|candidate| ptr::eq(candidate, definition))
    else {
        unreachable!("option definition is in the schema table");
    };
    (2u64 << 62) | ((index as u64) << 32) | 1
}
/// Port of `window_customize_option_is_changed()`: compares serialized values with schema defaults.
/// User options, monitors and registered user hooks are always changed; array comparison also checks key presence.
pub(super) fn window_customize_option_is_changed(
    ui: UiBorrow<'_>,
    option: &OptionEntry,
    array_key: Option<&[u8]>,
) -> bool {
    let Some(definition) = option.definition() else {
        return true;
    };
    if option
        .monitor()
        .is_some()
    {
        return true;
    }
    let name = option.name();
    if name.first() == Some(&b'@')
        && soma_events::events::Events::new(
            ui.events()
                .dispatch(),
        )
        .is_hook_event(name)
    {
        return true;
    }
    if definition
        .flags
        .contains(OptionFlags::ARRAY)
    {
        let mut default_options = Box::new(OptionStore::new(None));
        let defaults = default_options.set_default(definition, None);
        if let Some(array_key) = array_key {
            let item = option.array_item(array_key);
            let default_item = defaults.array_item(array_key);
            if item.is_none() || default_item.is_none() {
                return item.is_some() != default_item.is_some();
            }
        }
        return option.to_bytes(
            ui.formats()
                .characters(),
            array_key,
            false,
        ) != defaults.to_bytes(
            ui.formats()
                .characters(),
            array_key,
            false,
        );
    }
    option.to_bytes(
        ui.formats()
            .characters(),
        None,
        false,
    ) != definition.default_to_string(
        ui.formats()
            .characters(),
    )
}

/// Captures a locally present option and its array elements before releasing the owner-store borrow.
/// Requires a valid owner; returns `None` if its local store lacks the name. Disabling
/// default comparison marks every captured value changed; whole arrays have empty scalar value text.
pub(super) fn window_customize_snapshot_option(
    ui: UiBorrow<'_>,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
    compare_defaults: bool,
) -> Option<CustomizeOptionSnapshot> {
    owner.with_options(
        ui.mux()
            .globals(),
        ui.mux()
            .mux(),
        |options| {
            let entry = options.get_only(name)?;
            let definition = entry.definition();
            let (fire_count, fire_time) = if let Some(monitor) = entry.monitor() {
                let subscription = HookMonitor::new(ui.hook_monitors(), monitor)
                    .and_then(|monitor| monitor.key())
                    .map(|key| MonitorRef::new(ui.monitors(), key));
                (
                    subscription.map_or(0, |monitor| monitor.fire_count(entry.name())),
                    subscription.map_or(0, |monitor| monitor.fire_time(entry.name())),
                )
            } else {
                (entry.fire_count(), entry.fire_time())
            };
            let monitor = entry
                .monitor()
                .and_then(|monitor| HookMonitor::new(ui.hook_monitors(), monitor)?.to_bytes(entry.name()));
            let array_keys: Vec<_> = entry
                .array_items()
                .map(OptionArrayItem::key)
                .collect();
            let mut array = Vec::with_capacity(array_keys.len());
            for key in array_keys {
                let item = entry.array_item(&key);
                let changed = !compare_defaults || window_customize_option_is_changed(ui, entry, Some(&key));
                array.push((key, window_customize_get_tag(entry, item, definition), changed));
            }
            let annotations = CustomizeOptionAnnotations {
                row_identity: window_customize_get_tag(entry, None, definition),
                changed: !compare_defaults || window_customize_option_is_changed(ui, entry, array_key),
                monitor,
                fire_count,
                fire_time,
                array,
            };
            Some(CustomizeOptionSnapshot::from_entry(
                entry,
                ui.formats()
                    .characters(),
                owner,
                array_key,
                annotations,
            ))
        },
    )
}

/// Searches a valid option owner and its parents for the first local snapshot of `name`.
/// Returns `None` after exhausting inheritance; snapshots omit default comparisons for value/edit lookups.
pub fn window_customize_resolve_owner_option(
    ui: UiBorrow<'_>,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
) -> Option<CustomizeOptionSnapshot> {
    resolve_owner_option(
        ui.mux()
            .mux(),
        owner,
        |owner| window_customize_snapshot_option(ui, owner, name, array_key, false),
    )
}

/// Keeps inheritance traversal shared between display snapshots and the command's mutation schema lookup.
pub fn resolve_owner_option<T>(
    mux: &MuxState,
    mut owner: CustomizeOwner,
    mut read: impl FnMut(CustomizeOwner) -> Option<T>,
) -> Option<T> {
    loop {
        if let Some(option) = read(owner) {
            return Some(option);
        }
        owner = owner.parent(mux)?;
    }
}

/// Appends distinct locally stored names in iteration order, selecting user or schema options with `user_options`.
/// Corresponds to the name collection in `window_customize_find_user_options()` and `window_customize_build_options()`.
/// The owner must be valid; existing names retain their original order.
pub(super) fn window_customize_collect_option_names(
    globals: &ConfigGlobals,
    mux: &MuxState,
    owner: CustomizeOwner,
    user_options: bool,
    names: &mut Vec<BString>,
) {
    owner.with_options_mut(globals, mux, |options| {
        for entry in options.entries() {
            let name = entry.name();
            if (name.first() == Some(&b'@')) == user_options
                && !names
                    .iter()
                    .any(|candidate| candidate == name)
            {
                names.push(BString::from(name));
            }
        }
    });
}

/// Resolves a name from most-local to most-global in an owner list ordered global first.
/// Returns `None` if no valid owner's local store contains it, otherwise pairs its scope with an owned snapshot.
pub(super) fn window_customize_resolve_option(
    ui: UiBorrow<'_>,
    owners: &[CustomizeScopeOwner],
    name: &[u8],
    compare_defaults: bool,
) -> Option<(CustomizeScope, CustomizeOptionSnapshot)> {
    owners
        .iter()
        .rev()
        .find_map(|&(scope, owner)| {
            window_customize_snapshot_option(ui, owner, name, None, compare_defaults)
                .map(|option| (scope, option))
        })
}

impl<'a> CustomizeOptions<'a> {
    /// Binds option operations to a callback snapshot without borrowing an option store.
    pub(super) fn new(ui: UiBorrow<'a>, mode: &'a CustomizeModeState) -> Self {
        Self {
            ui,
            mode,
        }
    }

    /// Port of `window_customize_build_array()`: appends visible element rows beneath an existing array node.
    /// Expands the mode format from owned values, skips unchanged elements when requested, and returns added rows.
    pub(super) fn build_array(
        &self,
        top: TreeNodeId,
        scope: CustomizeScope,
        option: &CustomizeOptionSnapshot,
        tree: &mut FormatTree<'_>,
    ) -> u32 {
        let definition = option.definition;
        let mut count = 0;
        for array_item in &option.array {
            if self
                .mode
                .presentation()
                .hides_defaults()
                && !array_item.changed
            {
                continue;
            }
            let mut display_name = Vec::with_capacity(
                option
                    .name
                    .len()
                    + array_item
                        .key
                        .len()
                    + 2,
            );
            display_name.extend_from_slice(&option.name);
            display_name.push(b'[');
            display_name.extend_from_slice(&array_item.key);
            display_name.push(b']');
            tree.add(b"option_name", |message| message.bytes(&display_name));
            tree.add(b"option_value", |message| message.bytes(&array_item.value));

            let mut item = self
                .mode
                .new_item();
            item.set_type(CustomizeItemKind::Option);
            if definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::HOOK)
            }) {
                item.set_option_type(CustomizeOptionKind::Hooks);
            }
            item.set_scope(scope);
            item.set_owner(option.owner);
            item.set_name(
                option
                    .name
                    .clone(),
            );
            item.set_array_key(Some(
                array_item
                    .key
                    .clone(),
            ));
            let text = tree.expand(
                self.mode
                    .presentation()
                    .format(),
            );
            self.mode
                .tree()
                .add(
                    Some(top),
                    TreeItem::Customize(Rc::from(item)),
                    ObjectTag::Value(array_item.tag),
                    &display_name,
                    Some(&text),
                    true,
                );
            count += 1;
        }
        count
    }

    /// Port of `window_customize_build_option()`: classifies and filters one snapshot before adding its rows.
    /// Adds scalar value text or an array parent and children; returns zero for excluded scope/kind/default/filter,
    /// otherwise the number of rows added. Format expansion uses snapshots without holding option-store borrows.
    pub(super) fn build_option(
        &self,
        top: TreeNodeId,
        (scope, option): (CustomizeScope, CustomizeOptionSnapshot),
        tree: &mut FormatTree<'_>,
        filter: Option<&BStr>,
        target: &ResolvedTarget,
        option_type: CustomizeOptionKind,
    ) -> u32 {
        // Step 1: classify hook/array/global policy and reject hidden rows before format expansion.
        let definition = option.definition;
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let is_user_hook = if option
            .name
            .first()
            == Some(&b'@')
        {
            soma_events::events::Events::new(
                self.ui
                    .events()
                    .dispatch(),
            )
            .is_hook_event(&option.name)
        } else {
            false
        };
        let is_any_hook = is_hook || option.is_monitor || is_user_hook;
        if option_type == CustomizeOptionKind::Options && is_any_hook
            || option_type == CustomizeOptionKind::Hooks && !is_any_hook
        {
            return 0;
        }
        let is_array = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        });
        let is_global = scope == CustomizeScope::Server
            || scope == CustomizeScope::GlobalSession
            || scope == CustomizeScope::GlobalWindow;
        if self
            .mode
            .presentation()
            .hides_global()
            && is_global
            || self
                .mode
                .presentation()
                .hides_defaults()
                && !option.changed
        {
            return 0;
        }

        // Step 2: expose the snapshot's format values before evaluating its filter.
        self.add_option_formats(scope, &option, tree, target, (is_global, is_array, is_hook));
        if filter.is_some_and(|filter| !format_true(&tree.expand(filter))) {
            return 0;
        }
        // Step 3: add the scalar row or array parent before appending any visible children.
        self.add_option_row(top, scope, &option, tree, option_type, is_array)
    }

    /// Supplies `window_customize_build_option()` format defaults from the accepted owned snapshot.
    ///
    /// # Panics
    /// Panics if pane scope lacks its revalidated pane/window target.
    fn add_option_formats(
        &self,
        scope: CustomizeScope,
        option: &CustomizeOptionSnapshot,
        tree: &mut FormatTree<'_>,
        target: &ResolvedTarget,
        (is_global, is_array, is_hook): (bool, bool, bool),
    ) {
        let definition = option.definition;
        tree.add(b"option_name", |message| message.bytes(&option.name));
        tree.add(b"option_is_global", |message| write!(message, "{}", is_global as i32));
        tree.add(b"option_is_array", |message| write!(message, "{}", is_array as i32));
        tree.add(b"option_is_hook", |message| write!(message, "{}", is_hook as i32));
        tree.add(b"option_is_monitor", |message| write!(message, "{}", option.is_monitor as i32));
        let pane_base_index = if scope == CustomizeScope::Pane {
            let window = target
                .window
                .expect("customize pane window");
            target
                .pane
                .expect("customize pane");
            Some(
                self.ui
                    .formats()
                    .options(OptionOwner::Window(window))
                    .number(b"pane-base-index") as u32,
            )
        } else {
            None
        };
        let scope_text = window_customize_scope_text(
            self.ui
                .mux()
                .mux(),
            scope,
            target,
            pane_base_index,
        );
        tree.add(b"option_scope", |message| message.bytes(&scope_text));
        let unit = definition
            .and_then(|definition| definition.unit)
            .map_or(b"".as_slice(), str::as_bytes);
        tree.add(b"option_unit", |message| message.bytes(unit));
        let monitor: &[u8] = match option
            .monitor
            .as_ref()
        {
            Some(value) => value.as_ref(),
            None => b"",
        };
        tree.add(b"option_monitor", |message| message.bytes(monitor));
        if !is_array {
            tree.add(b"option_value", |message| message.bytes(&option.value));
        }
    }

    /// Adds `window_customize_build_option()`'s accepted row, preserving parent-before-child insertion.
    /// Format expansion occurs before owning the new row, without any option-store borrow.
    fn add_option_row(
        &self,
        mut top: TreeNodeId,
        scope: CustomizeScope,
        option: &CustomizeOptionSnapshot,
        tree: &mut FormatTree<'_>,
        option_type: CustomizeOptionKind,
        is_array: bool,
    ) -> u32 {
        let expanded_text = if is_array {
            None
        } else {
            Some(
                tree.expand(
                    self.mode
                        .presentation()
                        .format(),
                ),
            )
        };
        let mut item = self
            .mode
            .new_item();
        item.set_type(CustomizeItemKind::Option);
        item.set_option_type(option_type);
        item.set_owner(option.owner);
        item.set_scope(scope);
        item.set_name(
            option
                .name
                .clone(),
        );
        top = self
            .mode
            .tree()
            .add(
                Some(top),
                TreeItem::Customize(Rc::from(item)),
                ObjectTag::Value(option.tag),
                &option.name,
                expanded_text
                    .as_ref()
                    .map(|value| value.as_ref() as &[u8]),
                false,
            );
        if !is_array {
            return 1;
        }
        1 + self.build_array(top, scope, option, tree)
    }

    /// Port of `window_customize_build_options()`: adds a group and resolves each collected name by precedence.
    /// Requires a nonempty global-first list of valid owners. User names are collected across owners,
    /// schema names from the first store only; an empty group is removed only under changed-only presentation.
    pub(super) fn build_options(
        &self,
        CustomizeGroup {
            title,
            tag,
        }: CustomizeGroup<'_>,
        owners: &[CustomizeScopeOwner],
        tree: &mut FormatTree<'_>,
        filter: Option<&BStr>,
        target: &ResolvedTarget,
        option_type: CustomizeOptionKind,
    ) {
        let top = self
            .mode
            .tree()
            .add(None, TreeItem::None, ObjectTag::Value(tag), title, None, false);
        self.mode
            .tree()
            .disable_tag(top);
        let mut names = Vec::new();
        for &(_, owner) in owners {
            window_customize_collect_option_names(
                self.ui
                    .mux()
                    .globals(),
                self.ui
                    .mux()
                    .mux(),
                owner,
                true,
                &mut names,
            );
        }
        window_customize_collect_option_names(
            self.ui
                .mux()
                .globals(),
            self.ui
                .mux()
                .mux(),
            owners[0].1,
            false,
            &mut names,
        );
        let mut count = 0;
        for name in names {
            let (scope, option) = window_customize_resolve_option(
                self.ui,
                owners,
                &name,
                self.mode
                    .presentation()
                    .hides_defaults(),
            )
            .expect("customize option name has no owner");
            count += self.build_option(top, (scope, option), tree, filter, target, option_type);
        }
        if self
            .mode
            .presentation()
            .hides_defaults()
            && count == 0
        {
            self.mode
                .tree()
                .remove(top);
        }
    }
}
/// Serializes a locally present option or array element under a valid owner's shared store borrow.
/// Returns `None` if the local option is absent; it does not search parent stores.
pub fn window_customize_option_value(
    globals: &ConfigGlobals,
    mux: &MuxState,
    characters: &LoggedCharacterTable,
    owner: CustomizeOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
) -> Option<BString> {
    owner.with_options(globals, mux, |options| {
        options
            .get_only(name)
            .map(|option| option.to_bytes(characters, array_key, false))
    })
}

/// Reads a distinct parent's local scalar value for inheritance preview.
/// Returns `None` for no parent, the same owner, or an option absent from the parent's local store.
pub(super) fn window_customize_parent_value(
    globals: &ConfigGlobals,
    mux: &MuxState,
    characters: &LoggedCharacterTable,
    owner: CustomizeOwner,
    parent: Option<CustomizeOwner>,
    name: &[u8],
) -> Option<BString> {
    let parent = parent?;
    if parent == owner {
        return None;
    }
    window_customize_option_value(globals, mux, characters, parent, name, None)
}

/// Test access to option snapshots captured before store borrows are released.
#[cfg(test)]
pub mod test_hooks {
    use super::{CustomizeOptionSnapshot, CustomizeOwner, UiBorrow};

    /// `window_customize_snapshot_option()`, for tests outside the customize mode.
    pub fn snapshot_option(
        ui: UiBorrow<'_>,
        owner: CustomizeOwner,
        name: &[u8],
        array_key: Option<&[u8]>,
        compare_defaults: bool,
    ) -> Option<CustomizeOptionSnapshot> {
        super::window_customize_snapshot_option(ui, owner, name, array_key, compare_defaults)
    }
}

#[cfg(test)]
mod tests {
    use super::super::customize_owner::CustomizeOwnerName;
    use super::*;
    use crate::test_fixtures::{PaneFixture, UiFixture};

    #[test]
    fn monitored_hook_snapshot_preserves_subscription_and_fire_counts() {
        use soma_config::options;
        use soma_events::monitor;
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = UiFixture::new();
        soma_events::hooks::hooks::Hooks::new(
            fixture
                .borrow()
                .events(),
        )
        .add_monitor(
            soma_events::hooks::hooks::HookMonitorSpec {
                name: b"@snapshot",
                kind: monitor::subscription::MonitorTargetKind::MONITOR_ALL_PANES,
                id: -1,
                format: b"#{pane_title}",
                flags: monitor::subscription::MonitorNotifyFlags::empty(),
            },
            ResolvedTarget::EMPTY,
            None,
            options::schema::OptionScope::SERVER,
            true,
        );
        let snapshot = window_customize_snapshot_option(
            fixture.borrow(),
            CustomizeOwner::new(CustomizeOwnerName::Server),
            b"@snapshot",
            None,
            true,
        )
        .unwrap();
        assert!(snapshot.is_monitor);
        assert_eq!(snapshot.monitor, Some(BString::from(b"@snapshot:%*:#{pane_title}")));
        assert_eq!((snapshot.fire_count, snapshot.fire_time), (0, 0));
    }

    #[test]
    fn global_option_reads_preserve_bytes_and_name_order_without_borrowing_models() {
        let globals = ConfigGlobals::new();
        let mux = MuxState::new();
        let characters = LoggedCharacterTable::default();
        let owner = CustomizeOwner::new(CustomizeOwnerName::Server);
        owner.with_options_mut(&globals, &mux, |options| {
            options.set_string(b"@b", b"value-\xff\0ignored", false);
            options.set_string(b"@a", b"first", false);
            options.set_string(b"@\xff", b"last", false);
        });
        let models = mux
            .registry()
            .borrow_mut();
        let mut names = vec![BString::from(b"@b".as_slice())];
        window_customize_collect_option_names(&globals, &mux, owner, true, &mut names);
        assert_eq!(
            names,
            vec![
                BString::from(b"@b".as_slice()),
                BString::from(b"@a".as_slice()),
                BString::from(b"@\xff".as_slice())
            ]
        );
        window_customize_collect_option_names(&globals, &mux, owner, false, &mut names);
        assert_eq!(names.len(), 3);
        assert_eq!(
            window_customize_option_value(&globals, &mux, &characters, owner, b"@b", None),
            Some(BString::from(b"value-\xff".as_slice()))
        );
        assert_eq!(window_customize_option_value(&globals, &mux, &characters, owner, b"@missing", None), None);

        let options = globals
            .global_options()
            .borrow_mut();
        assert_eq!(window_customize_parent_value(&globals, &mux, &characters, owner, None, b"@b"), None);
        assert_eq!(window_customize_parent_value(&globals, &mux, &characters, owner, Some(owner), b"@b"), None);
        drop(options);
        drop(models);
    }

    #[test]
    fn local_option_values_do_not_inherit_and_parent_values_are_read_live() {
        let fixture = PaneFixture::new(0);
        let ui = fixture
            .ui()
            .borrow();
        let mux_borrow = ui.mux();
        let pane = fixture.pane();
        let window = mux_borrow.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .unwrap();
            pane.window_key()
                .unwrap()
        });
        let globals = mux_borrow.globals();
        let mux = mux_borrow.mux();
        let characters = ui
            .formats()
            .characters();
        let owner = CustomizeOwner::new(CustomizeOwnerName::Pane(pane));
        let parent = owner
            .parent(mux)
            .unwrap();
        assert!(parent == CustomizeOwner::new(CustomizeOwnerName::Window(window)));
        parent.with_options_mut(globals, mux, |options| {
            options.set_string(b"@preview", b"window-\xfe", false);
        });
        let global_parent = parent
            .parent(mux)
            .unwrap();
        global_parent.with_options_mut(globals, mux, |options| {
            options.set_string(b"@preview", b"global-\xff", false);
        });

        assert_eq!(window_customize_option_value(globals, mux, characters, owner, b"@preview", None), None);
        assert_eq!(
            window_customize_parent_value(globals, mux, characters, owner, Some(parent), b"@preview"),
            Some(BString::from(b"window-\xfe".as_slice()))
        );
        let before =
            window_customize_parent_value(globals, mux, characters, owner, Some(global_parent), b"@preview");
        assert_eq!(before, Some(BString::from(b"global-\xff".as_slice())));
        global_parent.with_options_mut(globals, mux, |options| {
            options.set_string(b"@preview", b"changed", false);
        });
        assert_eq!(
            window_customize_parent_value(globals, mux, characters, owner, Some(global_parent), b"@preview"),
            Some(BString::from(b"changed".as_slice()))
        );
        assert_eq!(before, Some(BString::from(b"global-\xff".as_slice())));
    }
}
