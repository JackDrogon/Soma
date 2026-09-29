//! Option storage, values, names, ownership, and errors.
#![deny(unsafe_code)]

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
#[allow(unused_imports)]
pub use name::OptionName;
pub use schema::{OptionDef, OptionFlags, OptionKind, OptionScope};
pub use store::OptionStore;
pub use table::OPTIONS_TABLE;
pub use value::OptionArrayItem;

pub(crate) use owner::{OptionOwner, OptionView, command, number, string};
pub(crate) use value::{ArrayKey, OptionValue};
