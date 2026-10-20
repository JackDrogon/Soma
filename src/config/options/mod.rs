//! Option storage, values, names, ownership, and errors.

mod option_array_item;
mod option_def;
mod option_effects;
mod option_entry;
mod option_name;
mod option_owner;
mod option_ref;
mod option_store;
mod schema;
mod table;
mod value;

pub use option_array_item::OptionArrayItem;
pub use option_def::OptionDef;
pub use option_effects::OptionEffects;
pub use option_entry::OptionEntry;
pub use option_name::OptionName;
pub use option_owner::OptionOwner;
pub use option_ref::OptionRef;
pub use option_store::OptionStore;
pub use option_store::OptionTextUpdate;
pub use option_store::command_alias;
pub use schema::{OptionFlags, OptionKind, OptionScope};
pub use table::OPTIONS_TABLE;
pub use value::{ArrayKey, OptionValue};
