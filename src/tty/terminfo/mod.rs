//! Client-side terminfo snapshots and parameter expansion.

mod database;
pub(crate) mod tparm;

pub(crate) use database::load;
