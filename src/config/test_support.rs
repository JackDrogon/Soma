use crate::app::core::CoreState;
use crate::command::configuration::start_cfg;
use crate::command::queue::cmdq_next;
use crate::config::ConfigState;
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionEntry, OptionScope, OptionStore};
use crate::server::ServerIo;

/// Snapshots the wait through its data API, restoring it before any effects can run.
pub(crate) fn wait_item(state: &ConfigState) -> Option<crate::kernel::queue_item::QueueItemId> {
    let item = state.take_wait_item();
    if let Some(item) = item {
        state.set_wait_item(item);
    }
    item
}

/// Finishes an empty startup through the same queued completion as the server.
pub(crate) fn finish_loading(core: &CoreState, io: &mut ServerIo<'_>) {
    let mux = core.mux_borrow();
    let globals = mux.globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"history-file").unwrap(), None);
    start_cfg(core.command_borrow());
    cmdq_next(core.command_borrow(), None, io);
    if let Some(client) = globals.cfg_client() {
        cmdq_next(core.command_borrow(), Some(client), io);
    }
    assert!(
        core.client_borrow()
            .config()
            .is_finished(),
        "config completion did not run"
    );
}

/// Installs schema defaults needed by real model construction, without parsing commands under an option borrow.
pub(crate) fn install_non_command_defaults(core: &CoreState) {
    let mux = core.mux_borrow();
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
            mux.globals()
                .global_options()
        } else if definition
            .scope
            .contains(OptionScope::SESSION)
        {
            mux.globals()
                .global_session_options()
        } else {
            mux.globals()
                .global_window_options()
        };
        options
            .borrow_mut()
            .set_default(definition, None);
    }
}

/// Creates an entry through the default path, then clears array defaults before assigning fixture items.
pub(crate) fn empty_option<'a>(
    options: &'a mut OptionStore,
    definition: &'static OptionDef,
) -> &'a mut OptionEntry {
    let entry = options.set_default(definition, None);
    entry.array_clear();
    entry
}
