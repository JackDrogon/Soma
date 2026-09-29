# Terminal Domain

## Overview

`terminal/` contains terminal input decoding, screen/grid state, terminal output and capability handling. These modules are grouped by responsibility but remain part of the same crate and exchange domain types directly.

## Where to Look

| Concern | Location |
| --- | --- |
| Byte input and escape-sequence dispatch | `input.rs`, `input_keys.rs`, `utf8.rs`, `utf8_combined.rs` |
| Grid storage and access | `grid.rs`, `grid_reader.rs`, `grid_view.rs` |
| Screen state | `screen.rs`, `attributes.rs`, `colour.rs`, `style.rs` |
| Screen writer facade; families not yet split stay here | `screen_write/mod.rs` |
| Screen writer messages and text | `screen_write/text.rs` |
| Screen writer copy and preview | `screen_write/copy.rs` |
| Screen writer box and border primitives | `screen_write/border.rs` |
| Screen writer cursor and mode | `screen_write/cursor.rs` |
| Screen writer character and line editing | `screen_write/edit.rs` |
| Screen writer scroll region and linefeed | `screen_write/scroll.rs` |
| Menu and titled-box drawing (temporary; later `ui/menu.rs`) | `screen_write/menu.rs` |
| TTY facade and shared test fixtures | `tty/mod.rs` |
| TTY state, context, output, cursor, attributes, colours, clipping, commands, and lifecycle | `tty/{state,context,output,cursor,attributes,colours,clip,commands,lifecycle}.rs` |
| TTY deadlines and requests | `tty/{deadlines,requests}.rs` |
| Temporary TTY capability, pane-style, viewport, and transport modules | `tty/{code,defaults,viewport,transport}.rs` |
| TTY capabilities, drawing, transport driver, features, and keys | `tty_term.rs`, `tty_draw.rs`, `tty_driver.rs`, `tty_features.rs`, `tty_keys.rs` |
| Client-side terminfo lookup and parameter expansion | `terminfo/mod.rs`, `terminfo/tparm.rs` |

## Local Constraints

- Treat terminal and capability data as bytes. Preserve chunked UTF-8 and escape-sequence behavior; do not make lossy text conversion part of terminal output.
- Keep parsing/input, screen state, and TTY rendering responsibilities distinct; follow existing module ownership rather than adding a parallel terminal framework.
- `terminfo/` is client-side data lookup and capability expansion, not a native ncurses dependency or a server-side database lookup. Its contract and fixtures are documented in `tests/README.md`.
- For terminal behavior changes, use the root guide's fixed-baseline and real-PTY verification requirements; unit tests alone do not establish interactive compatibility.
