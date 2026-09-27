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

# Build and run the application
[group('build')]
run:
    cargo run

# Remove Cargo build artifacts
[group('build')]
clean:
    cargo clean

# Update Cargo.lock to the newest versions compatible with Cargo.toml
[group('build')]
update *args:
    cargo update {{ args }}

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

# Type-check every target (lib, bin, tests) without producing binaries
[group('quality')]
typecheck:
    cargo check --workspace --locked --all-targets

# Apply the compiler's machine-applicable fixes (e.g. unused imports) to every target
[group('quality')]
fix:
    cargo fix --workspace --all-targets --allow-dirty --allow-staged

# Format repository-level TOML, JSON, Markdown, and YAML files
[group('quality')]
fmt-repo:
    dprint fmt

# Run Clippy lints
[group('quality')]
lint:
    cargo clippy --all-targets --all-features -- -D warnings

# Run spelling checks across the repository
[group('quality')]
spellcheck:
    typos .

# ═════════════════════════════════════════════════════════════════════
#  Test
# ═════════════════════════════════════════════════════════════════════

# Run unit and integration tests with cargo-nextest (doctests via cargo test)
[group('test')]
test *args:
    cargo nextest run --workspace --locked --all-targets --all-features {{ args }}
    cargo test --workspace --locked --doc --all-features

# Run the tests with the plain libtest harness (fallback when nextest is missing)
[group('test')]
test-cargo:
    cargo test --workspace --locked --all-targets --all-features

# Run fast verification (`just verify --full` runs all 151 upstream cases)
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

# Compare layout operations against the frozen pre-migration binary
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
