# Command Domain

## Overview

`command/` contains command argument handling, command definitions and parsing, queue execution, and one module per command implementation. It collaborates directly with app, config, control, format, mux, process, and UI domains; this is a module boundary, not an isolated layer.

## Where to Look

| Concern | Location |
| --- | --- |
| Argument values and flags | `arguments.rs` |
| Command metadata and common result types | `cmd.rs` |
| Text/config command parsing | `cmd_parse.rs` |
| Target state and resolution; registry-borrowed target selection | `cmd_find.rs`; `target_finder.rs` (`TargetFinder`) |
| Queue storage, callbacks, and item handles; root-borrowed orchestration | `cmd_queue.rs`; `command_queues.rs` (`CommandQueues`) |
| Queue and prepared-command client pins; weak-root cleanup tokens | `cmd_queue.rs` (`RetainedClient`); `arguments.rs` (`PreparedCommandState`) |
| Wait-for commands and state; root-borrowed wait-channel orchestration | `cmd_wait_for.rs`; `wait_channels.rs` (`WaitChannels`) |
| Individual command behavior | `cmd_*.rs` |
| Menu and popup positioning inputs copied before format expansion | `cmd_display_menu.rs` (`DisplayPosition`) |
| Owned prompt command state and independent queue-release token | `cmd_command_prompt.rs` (`CommandPromptState`, `PromptRelease`) |

## Local Constraints

- Keep parsing, target resolution, queue lifecycle, and command effects distinct; command handlers commonly cross into other domains and should use their existing APIs.
- `CMD_TABLE` in `cmd.rs` binds names, aliases, argument metadata, flags, handlers, and listing order. Preserve the whole registration contract when changing a command.
- Parsing and argument serialization preserve raw bytes, quoting, and grouping. Avoid UTF-8 round-trips; check parser/argument tests when changing those paths.
- Queue items may outlive the initial command call through callbacks or deferred completion. Trace queue ownership, cancellation, and deferred completion through `cmd_queue.rs` before changing lifecycle behavior.
- Command names, aliases, target selection, output, errors, and exit status are user-visible compatibility behavior. Use the fixed tmux baseline and repository validation rules in the root guide when changing them.
