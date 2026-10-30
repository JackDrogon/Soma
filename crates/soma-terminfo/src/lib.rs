//! Client-side terminfo snapshots and parameter expansion.

use soma_text as text;

mod database;
pub mod tparm;

pub use database::{Database, LoadError, load};
