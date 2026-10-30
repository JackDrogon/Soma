//! Config-layer fixtures for this crate's tests and, through the `test-support` feature, the layers above: schema
//! defaults installed into a role's global trees, fresh option entries and the startup wait, without a composition
//! root.

use crate::config::ConfigState;
use crate::config::config_globals::ConfigGlobals;
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionEntry, OptionScope, OptionStore};
use crate::kernel::queue_item::QueueItemId;

/// Snapshots the wait through its data API, restoring it before any effects can run.
pub fn wait_item(state: &ConfigState) -> Option<QueueItemId> {
    let item = state.take_wait_item();
    if let Some(item) = item {
        state.set_wait_item(item);
    }
    item
}

/// Installs schema defaults needed by real model construction, without parsing commands under an option borrow.
pub fn install_non_command_defaults(globals: &ConfigGlobals) {
    for definition in OPTIONS_TABLE {
        if definition
            .kind
            .is_command()
        {
            continue;
        }
        let options = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            globals.global_options()
        } else if definition
            .scope
            .contains(OptionScope::SESSION)
        {
            globals.global_session_options()
        } else {
            globals.global_window_options()
        };
        options
            .borrow_mut()
            .set_default(definition, None);
    }
}

/// Creates an entry through the default path, then clears array defaults before assigning fixture items.
pub fn empty_option<'a>(options: &'a mut OptionStore, definition: &'static OptionDef) -> &'a mut OptionEntry {
    let entry = options.set_default(definition, None);
    entry.array_clear();
    entry
}
