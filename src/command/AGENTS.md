# Command Domain

## Overview

`command/` contains command argument handling, command definitions and parsing, queue execution, and one module per command implementation. It collaborates directly with app, config, control, format, mux, process, and UI domains; this is a module boundary, not an isolated layer.

## Where to Look

| Concern | Location |
| --- | --- |
| Argument values and flags | `arguments.rs` |
| Command metadata and common result types | `cmd.rs` |
| Text/config command parsing | `cmd_parse.rs` |
| Target and find-state resolution | `cmd_find.rs` |
| Queue, callbacks, and deferred completion | `cmd_queue.rs` |
| Individual command behavior | `cmd_*.rs` |

## Local Constraints

- Keep parsing, target resolution, queue lifecycle, and command effects distinct; command handlers commonly cross into other domains and should use their existing APIs.
- `CMD_TABLE` in `cmd.rs` binds names, aliases, argument metadata, flags, handlers, and listing order. Preserve the whole registration contract when changing a command.
- Parsing and argument serialization preserve raw bytes, quoting, and grouping. Avoid UTF-8 round-trips; check parser/argument tests when changing those paths.
- Queue items may outlive the initial command call through callbacks or deferred completion. Trace queue ownership, cancellation, and deferred completion through `cmd_queue.rs` before changing lifecycle behavior.
- Command names, aliases, target selection, output, errors, and exit status are user-visible compatibility behavior. Use the fixed tmux baseline and repository validation rules in the root guide when changing them.
