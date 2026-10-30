//! `config` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `config` module below, and each context it depends on is imported at this root.

use soma_kernel::kernel;
use soma_language::language;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_text as text;

#[path = "mod.rs"]
pub mod config;
