//! Option storage, values, names, ownership, and errors.

/// Individual array values stored under canonical option keys.
pub mod option_array_item;
pub mod option_def;
/// System effects associated with committed option changes.
pub mod option_effects;
/// Named option entries with scalar, array and hook-monitor state.
pub mod option_entry;
/// Option-name parsing, user-option recognition and schema matching.
pub mod option_name;
/// Identities used to resolve local option trees and their current parent chains.
pub mod option_owner;
/// Exact classification of committed names as schema, user or unknown options.
pub mod option_ref;
/// Owned option trees and validated value updates from `options.c`.
pub mod option_store;
pub mod schema;
pub mod table;
/// Typed option values and numeric or named array keys.
pub mod value;
