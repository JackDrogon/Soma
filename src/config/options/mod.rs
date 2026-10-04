//! Option storage, values, names, ownership, and errors.

mod entry;
mod error;
mod name;
mod owner;
mod schema;
mod store;
mod table;
mod value;

pub use entry::OptionEntry;
pub use error::{OptionError, OptionMatchError};
pub use name::OptionName;
pub use schema::{OptionDef, OptionFlags, OptionKind, OptionScope};
pub use store::OptionStore;
pub use table::OPTIONS_TABLE;
pub use value::OptionArrayItem;

pub(crate) use owner::{OptionOwner, OptionView, command, number, string};
pub(crate) use store::OptionTextUpdate;
pub(crate) use value::{ArrayKey, OptionValue};

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::app::core::CoreState;

    /// Installs schema defaults needed by real model construction, without parsing commands under an option borrow.
    pub(crate) fn install_non_command_defaults(core: &CoreState) {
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
                core.global_options()
            } else if definition
                .scope
                .contains(OptionScope::SESSION)
            {
                core.global_session_options()
            } else {
                core.global_window_options()
            };
            options
                .borrow_mut()
                .set_default(core, definition);
        }
    }
}
