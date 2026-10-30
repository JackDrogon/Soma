//! Separate crate root: an ordinary dependent of the context crates. Paths keep the single-crate form
//! `crate::<context>::…`, as in the context crates' roots; the parser adapters come from `command::test_support`.

use soma_command::command;
use soma_format::format;
use soma_kernel::kernel;
use soma_language::language;
use soma_platform::platform;
use soma_platform::{fatalx, log_debug};
use soma_queue::queue;
use soma_text as text;

// The frozen OLD parser keeps its uncalled build functions and their imports unchanged (benches/README.md).
#[allow(dead_code, unused_imports)]
#[path = "parser/fixtures/cmd_parse_table.rs"]
mod cmd_parse_table;
#[path = "parser/support.rs"]
mod support;

fn main() {
    let worker = std::thread::Builder::new()
        .name("parser-criterion".into())
        .stack_size(32 << 20)
        .spawn(support::bench_all)
        .expect("benchmark thread starts");
    if let Err(panic) = worker.join() {
        std::panic::resume_unwind(panic);
    }
}
