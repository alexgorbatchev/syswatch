set positional-arguments

mod core 'crates/core'
mod reader 'crates/reader'
mod terminal 'crates/cli'
mod gui 'crates/gui'
mod mobile 'crates/mobile'
mod profiling 'crates/profile'

default:
    @just --list

# Prepare development dependencies
setup:
    cargo fetch --locked
    just gui setup

# Launch the desktop app
run: (gui::run)

# Run the CLI in human-facing mode
cli *args:
    @just terminal run "$@"

# Run the CLI in agent-facing token-conservative mode
cli-ai *args:
    @just terminal run-ai "$@"

# Run every test
test: core::test reader::test terminal::test gui::test mobile::test profiling::test

# Run only the tests of crates that differ from a base revision
test-affected base="":
    bash scripts/test-affected.sh {{ base }}

# Apply formatting
fmt:
    cargo fmt --all

# Fail on unformatted files without rewriting them
fmt-check:
    cargo fmt --all -- --check

# Run Clippy with warnings as errors
lint: core::lint reader::lint terminal::lint gui::lint mobile::lint profiling::lint

# Require 90% line and function coverage in every crate
coverage: core::coverage reader::coverage terminal::coverage gui::coverage mobile::coverage profiling::coverage

# Measure what the app costs while idle, and fail over a budget
profile: profiling::run

# Measure idle CPU and RSS of the release app and fail above 100 MB
[linux]
idle-memory: gui::build
    python3 -I scripts/profile/measure.py --mode xvfb --screen 1600x1000x24 --isolate-env --ready-window '"SysWatch":' --warmup 60 --duration 40 --interval 1 --memmap --max-rss 100MB -- bin/syswatch-gui

# Measure idle CPU and RSS of the release app and fail above 100 MB
[macos]
idle-memory: gui::build
    python3 -I scripts/profile/measure.py --mode plain --isolate-env --warmup 60 --duration 40 --interval 1 --memmap --max-rss 100MB -- bin/syswatch-gui

# Renew the pictures of a made-up computer that the README shows, one per docs/images/<state>.png it names
snaps:
    scripts/snaps.sh

# Renew the pictures of the interface glossary, of all entries or of these codes
glossary *codes:
    node glossary/refresh.mjs "$@"

# Fail if the entries, captures and pictures of the glossary disagree
glossary-check:
    node glossary/refresh.mjs --offline

# Validate without modifying files
check: fmt-check glossary-check lint test profile

# Build release binaries into bin/
build: terminal::build gui::build

# Build and test every release asset into dist/release/<version>/, Linux ones through Docker
release-build:
    bash scripts/release/build.sh

# Sign and notarize the Apple Silicon app and its disk image
release-sign:
    bash scripts/release/sign-mac.sh

# Put the built release on GitHub as a draft with these notes, and verify what it serves
release-upload notes:
    bash scripts/release/upload.sh {{ notes }}
