//! `control` context crate. Paths keep the single-crate form `crate::<context>::…`: this context's tree is the
//! `control` module below, and each context it depends on is imported at this root.

use soma_client::client;
use soma_events::events;
use soma_format::format;
use soma_kernel::kernel;
use soma_mux::mux;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_process::process;
use soma_resource_probe::resource_probe;
use soma_runtime as runtime;
use soma_text as text;

#[path = "mod.rs"]
pub mod control;
