# Runtime Domain

## Overview

`runtime/` is the sole Tokio-backed event and resource runtime. It provides the current-thread runtime builder and the primitives used by application roles; it is not a selectable backend layer.

## Where to Look

| Concern | Location |
| --- | --- |
| Runtime construction and public-in-crate module map | `mod.rs` |
| FD ownership, registration, and readiness I/O | `fd.rs`, `io.rs` |
| Bounded queues and flow control | `channel.rs`, `flow.rs`, `slots.rs` |
| Deadlines and signal wakeups | `deadline.rs`, `signal.rs` |
| Resource lifetime census and probe | `witness.rs`, `census.rs`, `probe.rs` |
| Native contract and owner tests | `tests/README.md` |

## Local Constraints

- Tokio is the only product event backend. Do not add backend selection, a legacy implementation, or a runtime fallback.
- Preserve the distinction between descriptor ownership, readiness registration, leases, queued work, and task join debt; a table entry disappearing does not prove the underlying resource has been released.
- Keep resource accounting diagnostic-only as currently gated by `cfg(test)` or the internal probe configuration. Verify any lifecycle change using the named tests and isolated runtime procedures documented in `tests/README.md`.
- `runtime/` is an OS/resource boundary, not a place to move command or session policy. Keep caller-visible behavior aligned with the root compatibility contract.
