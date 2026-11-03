#!/usr/bin/env -S just --justfile

# Justfile for Soma
# Run `just` or `just --list` to see available recipes

# ─────────────────────────────────────────────────────────────────────
# Aliases
# ─────────────────────────────────────────────────────────────────────

alias b := build
alias r := run
alias t := test
alias f := fmt
alias fr := fmt-repo
alias l := lint
alias c := check
alias d := docs
alias s := spellcheck
alias pc := pre-commit

# Context crates; each runs its own unit tests in its lib target (docs/test-placement-design.md §5)
context_unit_tests := "-p soma-error -p soma-log -p soma-json -p soma-id -p soma-char -p soma-colour -p soma-cell -p soma-key -p soma-environ -p soma-grid -p soma-sort -p soma-resource-probe -p soma-platform -p soma-child -p soma-proc -p soma-buffer -p soma-language -p soma-job -p soma-queue -p soma-parser -p soma-config -p soma-emulator -p soma-pane-process -p soma-pane-io -p soma-mux -p soma-tty -p soma-client -p soma-format -p soma-events -p soma-ui -p soma-control -p soma-server -p soma-command -p soma-interaction -p soma-handlers -p soma-app"
# Unit tests that also run under the resource-probe cfg (`resource-probe`, `test-list-probe`)
probe_unit_tests := context_unit_tests + " -p soma-runtime -p soma-tmux-transport -p soma-test-harness"

# Show all available recipes
[private]
default:
    @just --list --unsorted

# ═════════════════════════════════════════════════════════════════════
#  Build
# ═════════════════════════════════════════════════════════════════════

# Build the binary in debug mode
[group('build')]
build:
    cargo build

# Build the binary in release mode
[group('build')]
build-release:
    cargo build --release

# Build the optimized binary that keeps dev's checks (Cargo.toml `fastdebug`): target/fastdebug/tmux
[group('build')]
build-fastdebug:
    cargo build --locked --profile fastdebug --bin tmux

# Build and run the application
[group('build')]
run:
    cargo run

# Remove Cargo build artifacts. target/ may be a symlink into a separate build filesystem (a zram
# device on the reference host, created at boot); `cargo clean` deletes only such a link, leaving every
# artifact and the memory behind it in place, and refuses the directory itself without the
# CACHEDIR.TAG it never wrote there. So empty the directory the link resolves to and keep both.
[group('build')]
clean:
    #!/usr/bin/env bash
    set -euo pipefail
    dir=$(readlink -f "${CARGO_TARGET_DIR:-target}")
    [[ -d $dir && -n $(ls -A "$dir") ]] || exit 0
    # Cargo writes .rustc_info.json at the root of every target directory it uses; refuse anything else.
    if [[ ! -f $dir/.rustc_info.json ]]; then
        echo "refusing to clean $dir: no .rustc_info.json, so it is not a Cargo target directory" >&2
        exit 1
    fi
    find "$dir" -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +

# Keep the Cargo target directory under a size budget (default 40G): over it, remove the least
# recently built units of the profile directories no Cargo build holds; `--dry-run` lists them.
# verify runs it before its first stage (tests/lib/prune-target.py)
[group('build')]
prune-target *args:
    python3 -B tests/lib/prune-target.py {{ args }}

# Update Cargo.lock to the newest versions compatible with Cargo.toml
[group('build')]
update *args:
    cargo update {{ args }}

# Pure lexer + grammar + owned AST; Cargo and Criterion arguments pass through unchanged.
[group('perf')]
bench-parser *args:
    cargo bench --locked --bench parser {{ args }}

# Type-check the standalone benchmark without running measurements.
[group('perf')]
check-parser-bench *args:
    cargo check --locked --bench parser {{ args }}

# A full check takes several minutes; split regress-check.py run with --part ab-throughput etc., then report.
[group('perf')]
perf-regress a b out:
    python3 -B tests/perf/regress-check.py run --a "{{a}}" --b "{{b}}" --output "{{out}}"
    python3 -B tests/perf/regress-check.py report "{{out}}"

# ═════════════════════════════════════════════════════════════════════
#  Quality
# ═════════════════════════════════════════════════════════════════════

# Format Rust sources
[group('quality')]
fmt:
    cargo fmt --all

# Check Rust formatting without rewriting files
[group('quality')]
fmt-check:
    cargo fmt --all --check

# Lead batch gate: format, spelling, then every-target type check. Lint, test-quick and
# `verify` belong to later tiers (plan roadmap §1 "门禁分级"), not to every batch
[group('quality')]
gate:
    cargo fmt --all
    typos .
    cargo check --workspace --locked --all-targets

# Type-check every target (lib, bin, tests) without producing binaries
[group('quality')]
typecheck *args:
    cargo check --workspace --locked --all-targets --keep-going {{ args }}

# Rustdoc of the standalone crates with every feature, warnings denied (broken links, invalid code blocks, missing
# docs); their doctests run in `just test` (docs/slots-design.md §2.5)
[group('quality')]
doc-check:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps -p soma-slots -p soma-tmux-ipc -p soma-runtime -p soma-turn -p soma-resource -p soma-timer -p soma-tmux-transport -p soma-text -p soma-time -p soma-terminfo -p soma-test-harness -p soma-resource-probe -p soma-usdt --features soma-usdt/usdt-probes

# Type-check the libraries, without test code:
# the fast loop while editing, one line per diagnostic
[group('quality')]
check-lib *args:
    cargo check --workspace --locked --lib --keep-going --message-format short {{ args }}

# Type-check one context crate's unit tests (`cfg(test)`) on their own: every error is a test that reaches outside
# the crate (docs/test-placement-design.md)
[group('quality')]
check-crate-tests package *args:
    cargo check --locked -p {{ package }} --lib --profile test --keep-going --message-format short {{ args }}

# Type-check every target with the internal resource-probe cfg; target/probe keeps the changed
# RUSTFLAGS from invalidating target/debug
[group('quality')]
typecheck-probe:
    RUSTFLAGS="--cfg soma_internal_resource_probe" CARGO_TARGET_DIR=target/probe cargo check --workspace --locked --all-targets

# Build the internal resource-probe binary into target/probe (never over target/debug), run every
# unit test with the probe cfg (the ledger-counting tests only exist there), and run the standalone
# diagnostic end to end
[group('quality')]
resource-probe:
    RUSTFLAGS="--cfg soma_internal_resource_probe" CARGO_TARGET_DIR=target/probe cargo nextest run --locked {{ probe_unit_tests }} --lib
    # Doc examples of probe-only public items (the resource census and ledgers) compile only under the cfg;
    # all features, as in `just test`.
    RUSTFLAGS="--cfg soma_internal_resource_probe" RUSTDOCFLAGS="--cfg soma_internal_resource_probe" CARGO_TARGET_DIR=target/probe cargo test --locked -p soma-runtime -p soma-resource-probe -p soma-tmux-transport --doc --all-features
    RUSTFLAGS="--cfg soma_internal_resource_probe" CARGO_TARGET_DIR=target/probe cargo build --locked
    bash tests/e2e/resource-probe.sh --binary "{{ justfile_directory() }}/target/probe/debug/tmux"

# Create a concurrent sub-agent's private target directory, seeded from target/debug without its
# incremental caches, and print its path (use it as CARGO_TARGET_DIR; the main thread never does)
[group('agent')]
agent-target slice:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ slice }}" in ""|*/*|.*) echo "invalid slice name: {{ slice }}" >&2; exit 2;; esac
    root="{{ justfile_directory() }}"
    dir="$root/_ref/tmp/target/{{ slice }}"
    if [ ! -d "$dir/debug" ]; then
        mkdir -p "$dir/debug"
        # Incremental caches belong to the sessions that wrote them and only grow; the slice keeps its own.
        # target/ may be empty, e.g. when it lives in memory and the host restarted.
        if [ -d "$root/target/debug" ]; then
            find "$root/target/debug" -mindepth 1 -maxdepth 1 ! -name incremental \
                -exec cp -a --reflink=auto -t "$dir/debug" {} +
        fi
        if [ -f "$root/target/.rustc_info.json" ]; then cp -a "$root/target/.rustc_info.json" "$dir/"; fi
    fi
    echo "$dir"

# Census counts (unsafe, raw-pointer fields, C scalars, libc string calls, LOC …) for the given files or
# directories, from one fresh census, so every slice reports numbers measured the same way
[group('agent')]
slice-stats +paths:
    #!/usr/bin/env bash
    set -uo pipefail
    root="{{ justfile_directory() }}"
    out=$(mktemp "$root/_ref/tmp/slice-stats.XXXXXX")
    trap 'rm -f "$out"' EXIT
    if ! bash "$root/_ref/script/c-trace-census.sh" census --out "$out" >/dev/null 2>&1; then
        echo "slice-stats: census failed" >&2
        exit 1
    fi
    wanted=$(for path in {{ paths }}; do path=${path%/}; path=${path#src/}; if [ -d "$root/src/$path" ]; then echo "D $path/"; else echo "F $path"; fi; done)
    awk -F'\t' -v wanted="$wanted" '
        BEGIN { n = split(wanted, lines, "\n"); for (i = 1; i <= n; i++) { split(lines[i], part, " "); kind[i] = part[1]; path[i] = part[2] } }
        $1 == "file" { print; next }
        { for (i = 1; i <= n; i++) if ((kind[i] == "F" && $1 == path[i]) || (kind[i] == "D" && index($1, path[i]) == 1)) { print; break } }
    ' "$out"

# Private copy of a green snapshot for running pinning tests while other agents break the shared tree:
# `pin-tree <slice> <snapshot>` builds _ref/tmp/pin/<slice> from HEAD + snapshot patch + snapshot files (once),
# then copies the given owned paths (if any) from the shared tree over it and prints the copy's path
[group('agent')]
pin-tree slice snapshot *paths:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ slice }}" in ""|*/*|.*) echo "invalid slice name: {{ slice }}" >&2; exit 2;; esac
    root="{{ justfile_directory() }}"
    snap="$root/_ref/tmp/snapshots/{{ snapshot }}"
    tree="$root/_ref/tmp/pin/{{ slice }}"
    if [ ! -f "$tree/Cargo.toml" ]; then
        echo "TRACE pin-tree build tree=$tree snapshot=$snap" >&2
        mkdir -p "$tree"
        git -C "$root" archive HEAD | tar -x -C "$tree"
        (cd "$tree" && patch -p1 -s --no-backup-if-mismatch < "$snap.patch")
        cp -a "$snap-files/." "$tree/"
        cp -a "$root/.cargo" "$tree/" 2>/dev/null || true
    fi
    for path in {{ paths }}; do
        path=${path%/}
        if [ -d "$root/$path" ]; then mkdir -p "$tree/$path" && cp -a "$root/$path/." "$tree/$path/"; else cp -a "$root/$path" "$tree/$path"; fi
    done
    echo "$tree"

# Remove a sub-agent's pin tree; run once when its task ends
[group('agent')]
pin-tree-clean slice:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ slice }}" in ""|*/*|.*) echo "invalid slice name: {{ slice }}" >&2; exit 2;; esac
    tree="{{ justfile_directory() }}/_ref/tmp/pin/{{ slice }}"
    # e2e runs inside a pin tree leave read-only sandbox copies behind
    [ -d "$tree" ] && chmod -R u+w "$tree"
    rm -rf "$tree"

# Remove a sub-agent's private target directory; run once when its task ends
[group('agent')]
agent-target-clean slice:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ slice }}" in ""|*/*|.*) echo "invalid slice name: {{ slice }}" >&2; exit 2;; esac
    rm -rf "{{ justfile_directory() }}/_ref/tmp/target/{{ slice }}"

# Apply the compiler's machine-applicable fixes (e.g. unused imports) to every target
[group('quality')]
fix:
    cargo fix --workspace --all-targets --allow-dirty --allow-staged

# Format repository-level TOML, JSON, Markdown, and YAML files
[group('quality')]
fmt-repo:
    dprint fmt

# Run Clippy lints on every package: the per-context crates and their unit tests, and the binary; code behind a
# feature is checked only here, under `--all-features`
[group('quality')]
lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    @# Crate-internal visibility is private, pub(super) or pub(crate); never pub(in path) (crates/AGENTS.md).
    @! rg -n --glob '*.rs' 'pub\s*\(\s*in\b' src crates tests benches

# Clippy diagnostics for the given files or directory prefixes only (the rest of the crate is not
# clean yet); exits 1 while any remain there
[group('quality')]
lint-files +paths:
    #!/usr/bin/env bash
    set -uo pipefail
    log=$(mktemp "{{ justfile_directory() }}/_ref/tmp/lint-files.XXXXXX")
    trap 'rm -f "$log"' EXIT
    # deny-by-default lints elsewhere in the crate must not abort the run before the filter
    cargo clippy --workspace --locked --all-targets --message-format short -- --cap-lints warn >"$log" 2>&1
    status=$?
    if [ "$status" -ne 0 ]; then cat "$log"; exit "$status"; fi
    # A directory matches only files under it ("dir/"), a file only itself ("file:"), so
    # `src/terminal/tty` does not pick up `src/terminal/tty_draw.rs`.
    patterns=$(for path in {{ paths }}; do path=${path%/}; if [ -d "$path" ]; then echo "$path/"; else echo "$path:"; fi; done)
    hits=$(printf '%s\n' "$patterns" | grep -F -f - "$log" | sort -u)
    if [ -n "$hits" ]; then
        printf '%s\n' "$hits"
        echo "lint-files: $(printf '%s\n' "$hits" | wc -l) diagnostics in the given paths" >&2
        exit 1
    fi
    echo "lint-files: clean"

# Run spelling checks across the repository
[group('quality')]
spellcheck:
    typos .

# Dependency policy: no unused dependency in any manifest (cargo-shear), and cargo-deny's bans and sources (deny.toml)
[group('quality')]
deps-check:
    cargo shear
    cargo deny --offline check bans sources

# ═════════════════════════════════════════════════════════════════════
#  Test
# ═════════════════════════════════════════════════════════════════════

# Run unit and integration tests with cargo-nextest (doctests via cargo test).
[group('test')]
test *args:
    cargo nextest run --workspace --locked --tests --benches --all-features {{ args }}
    cargo test --workspace --locked --doc --all-features

# Run the nextest suite only, skipping the rustdoc pass over the crate (sub-agent targeted runs)
[group('test')]
test-quick *args:
    cargo nextest run --workspace --locked --tests --benches --all-features {{ args }}

# Unit tests only (every crate's lib target), in the default feature set (the sub-agent end gate)
[group('test')]
test-lib *args:
    cargo nextest run --locked {{ context_unit_tests }} -p soma-runtime -p soma-turn -p soma-resource -p soma-timer -p soma-tmux-ipc -p soma-slots -p soma-tmux-transport -p soma-text -p soma-time -p soma-terminfo -p soma-test-harness -p soma-usdt --lib {{ args }}

# Every test `just test` runs, one `binary-id name` line each (`--message-format json` and filters pass through);
# moving tests between crates changes the binary ids only, so a name diff before and after shows what moved
[group('test')]
test-list *args:
    cargo nextest list --workspace --locked --tests --benches --all-features --message-format oneline {{ args }}

# The unit tests `resource-probe` runs under the probe cfg, listed like `test-list`
[group('test')]
test-list-probe:
    RUSTFLAGS="--cfg soma_internal_resource_probe" CARGO_TARGET_DIR=target/probe cargo nextest list --locked {{ probe_unit_tests }} --lib --message-format oneline

# Doctests of one package, with the same features as `just test`; extra args filter the doctests (e.g. `-- MSG_`)
[group('test')]
test-doc package *args:
    cargo test --locked -p {{ package }} --doc --all-features {{ args }}

# Run the tests with the plain libtest harness (fallback when nextest is missing)
[group('test')]
test-cargo:
    cargo test --workspace --locked --tests --benches --all-features

# Acceptance: quick by default; `--full` adds the probe, all-features tests, tests/diff and all 216
# upstream cases; `--only`/`--run-root` split a run into bounded steps (see tests/README.md)
[group('test')]
verify *args:
    bash tests/verify.sh {{ args }}

# Run isolated CLI/server and real-PTY smoke checks
[group('test')]
runtime-smoke binary=(justfile_directory() / "target/debug/tmux"):
    bash tests/e2e/cli-smoke.sh --binary "{{binary}}"
    bash tests/e2e/run-pty.sh --binary "{{binary}}"

# Run selected frozen upstream regress cases (`--all` must be explicit)
[group('test')]
upstream-regress source *args:
    bash tests/upstream/run-regress.sh --source "{{source}}" {{args}}

# Compare layout operations against the frozen Soma baseline binary
[group('test')]
layout-contracts:
    bash tests/e2e/layout-contracts.sh

# Run the full local verification suite
[group('test')]
check:
    cargo fmt --all --check
    dprint check
    typos .
    cargo clippy --all-targets --all-features -- -D warnings
    just test

# Run the same checks before committing
[group('test')]
pre-commit: check

# Build local API documentation
[group('test')]
docs:
    cargo docs
