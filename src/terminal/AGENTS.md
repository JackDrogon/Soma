# Terminal Domain

## Overview

`terminal/` contains terminal input decoding, screen/grid state, terminal output and capability handling. These modules are grouped by responsibility but remain part of the same crate and exchange domain types directly.

## Where to Look

| Concern | Location |
| --- | --- |
| Pane input facade and integrated sequence-parser differential tests | `input/{mod,parser_tests}.rs` |
| `InputParser` (private state, complete inherent impl), transition tables, deadlines, and state tests | `input/parser.rs` |
| Parser-owned collectors: parameters, bounded sequence bytes, string payload | `input/{params,sequence_bytes,string_buffer}.rs` |
| `TextAssembler`: byte printing and chunked UTF-8 assembly | `input/text.rs` |
| C0, ESC, CSI, DCS, APC, and OSC dispatchers (borrowed views over the parser) | `input/{c0,esc,csi,dcs,apc,osc}.rs` |
| Input SGR attributes and terminal modes | `input/{sgr,modes}.rs` |
| OSC palette/default colours and clipboard | `input/{colours,clipboard}.rs` |
| Pane input entry points and parser binding | `input/pane.rs` |
| `ReplyQueue` ordered request storage; reply effects and their tests | `input/reply_queue.rs`; `input/reply.rs` |
| `InputContexts` driver registry | `input/contexts.rs` |
| Shared input test fixture | `input/test_support.rs` |
| Key input and UTF-8 values/width | `input_keys.rs`, `utf8.rs`, `utf8_combined.rs` |
| Grid storage and access | `grid.rs`, `grid_reader.rs`, `grid_view.rs` |
| Screen state | `screen.rs`, `attributes.rs`, `colour.rs`, `style.rs` |
| Screen writer facade and exports | `screen_write/mod.rs` |
| Screen writer shared test fixtures | `screen_write/test_support.rs` |
| `ScreenWriter` and `WriterState` with the complete writer implementation | `screen_write/writer.rs` |
| Writer target types and callback contract | `screen_write/target.rs` |
| `CollectBuffer`/`WriteLine` collection; `FlushState` emission; collected scroll state | `screen_write/{collect,flush,scroll_state}.rs` |
| `TtyDispatch`: context construction, client dispatch and redraw | `screen_write/tty_dispatch.rs` |
| Synchronized output and pane dirty rows | `screen_write/synchronized_output.rs` |
| Screen writer message decoding | `screen_write/message.rs` |
| Screen writer box and border primitives | `screen_write/border.rs` |
| Menu and titled-box drawing (temporary; later `ui/menu.rs`) | `screen_write/menu.rs` |
| TTY facade and shared test fixtures | `tty/mod.rs` |
| TTY owner, composition, and complete inherent implementation | `tty/tty.rs` |
| TTY command context, command enum and execution | `tty/{context,commands}.rs` |
| TTY output queue/accounting, cursor/region cache, and attribute cache | `tty/{output,cursor,attributes}.rs` |
| TTY colour selection/output and clipping | `tty/{colours,clip}.rs` |
| TTY deadline ranks, terminal requests and lifecycle output | `tty/{deadlines,requests,lifecycle}.rs` |
| TTY capability codes, pane styles, viewport snapshots and native transport state | `tty/{code,defaults,viewport,native}.rs` |
| TTY capabilities, drawing, transport driver, features, and keys | `tty_term.rs`, `tty_draw.rs`, `tty_driver.rs`, `tty_features.rs`, `tty_keys.rs` |
| Client-side terminfo lookup and parameter expansion | `terminfo/mod.rs`, `terminfo/tparm.rs` |

## Local Constraints

- Treat terminal and capability data as bytes. Preserve chunked UTF-8 and escape-sequence behavior; do not make lossy text conversion part of terminal output.
- Keep parsing/input, screen state, and TTY rendering responsibilities distinct; follow existing module ownership rather than adding a parallel terminal framework.
- Screen writer tests live beside the implementation in each file's `#[cfg(test)] mod tests`; shared screen/options fixtures live only in `screen_write/test_support.rs`. The collect transcript test remains in `screen_write/collect.rs`.
- TTY commands use `TtyCommand<'_>` with borrowed cell/byte payloads and synchronous prepared dispatch. Collected bytes must leave their screen borrow before client callbacks; the `FlushState` composed into `WriterState` retains the reusable emission buffer. Output handlers keep short terminal borrows until the client-output context is split.
- TTY implementation modules are children of `tty/tty.rs`, so owned state stays private to the terminal owner and its implementation. `TtyOutput`, `TtyCursor`, `TtyAttributes` and `TtyDeadlines` keep their own private state and whole implementations beside their definitions; do not add inherent `impl Tty` fragments to those files. Legacy fields still directly accessed outside this directory remain until their callers migrate together.
- Input parser lifecycle, deadline, and reply tests live beside their implementations; the cross-family sequence-parser differential corpus remains under `input::tests::sequence_parsers`. Shared reply capture lives only in `input/test_support.rs`.
- Input dispatch borrows `InputParser` directly. The remaining pane, palette, client, and writer-target pointer boundaries must not retain a pane borrow across events, registry re-entry, commands, or TTY writes.
- `terminfo/` is client-side data lookup and capability expansion, not a native ncurses dependency or a server-side database lookup. Its contract and fixtures are documented in `tests/README.md`.
- For terminal behavior changes, use the root guide's fixed-baseline and real-PTY verification requirements; unit tests alone do not establish interactive compatibility.
