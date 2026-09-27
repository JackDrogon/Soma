# Terminal Domain

## Overview

`terminal/` contains terminal input decoding, screen/grid state, terminal output and capability handling. These modules are grouped by responsibility but remain part of the same crate and exchange domain types directly.

## Where to Look

| Concern | Location |
| --- | --- |
| Byte input and escape-sequence dispatch | `input.rs`, `input_keys.rs`, `utf8.rs`, `utf8_combined.rs` |
| Grid storage and access | `grid.rs`, `grid_reader.rs`, `grid_view.rs` |
| Screen state and output operations | `screen.rs`, `screen_write.rs`, `attributes.rs`, `colour.rs`, `style.rs` |
| TTY capabilities, rendering, and keys | `tty*.rs` |
| Client-side terminfo lookup and parameter expansion | `terminfo/mod.rs`, `terminfo/tparm.rs` |

## Local Constraints

- Treat terminal and capability data as bytes. Preserve chunked UTF-8 and escape-sequence behavior; do not make lossy text conversion part of terminal output.
- Keep parsing/input, screen state, and TTY rendering responsibilities distinct; follow existing module ownership rather than adding a parallel terminal framework.
- `terminfo/` is client-side data lookup and capability expansion, not a native ncurses dependency or a server-side database lookup. Its contract and fixtures are documented in `tests/README.md`.
- For terminal behavior changes, use the root guide's fixed-baseline and real-PTY verification requirements; unit tests alone do not establish interactive compatibility.
