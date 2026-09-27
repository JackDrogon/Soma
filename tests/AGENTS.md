# Test Suite

## Overview

`tests/` contains Cargo tests, isolated CLI/PTY drivers, fixed-upstream regression tooling, and reference-contract probes. The authoritative case inventory, prerequisites, isolation model, and commands are in [`README.md`](README.md).

## Where to Look

| Concern | Location |
| --- | --- |
| Unified quick/full verification | `verify.sh` |
| CLI and real-PTY checks | `e2e/` |
| Fixed tmux regression cases and adapters | `upstream/` |
| Native reference-contract probes | `runtime/`, `fixtures/` |
| Performance measurement tools | `perf/README.md` |
| Shared bwrap setup | `lib/sandbox.sh` |

## Local Constraints

- Use the documented bwrap-isolated entry points with a private socket and per-run output under `_ref/tmp`. A sandbox failure must not fall back to the host or a developer's default tmux server.
- Keep fixed-C reference probes distinct from Soma product tests. A native contract trace is evidence about the reference implementation, not by itself acceptance of the Rust implementation.
- Upstream adaptations operate only on disposable copies and are limited to the explicitly documented, authorized cases. Do not alter frozen source fixtures, silently broaden adaptations, retry-to-pass, or rewrite recorded failures.
- `tests/perf/README.md` owns performance-tool usage and measurement conditions; consult it before changing those tools or interpreting their output.
- Prefer targeted tests for the affected behavior, then the unified `just verify` entry point when its full prerequisites and runtime budget are available. Report exactly which checks ran.
