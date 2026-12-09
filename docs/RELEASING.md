---
created_on: 2026-10-30 20:37
last_modified: 2026-12-09 16:30
status: current
---

# Releases

This fork distributes the SysWatch desktop app and `syswatch` command for macOS
and Linux through `alexgorbatchev/syswatch` GitHub Releases. Releases are built,
tested, signed and uploaded from an Apple Silicon Mac; GitHub only stores them.
crates.io and upstream's Homebrew tap are not publication destinations.

## What a release holds

- Seven command archives, each with `syswatch` and `LICENSE`: Linux x86_64 and
  aarch64 for glibc, static Linux x86_64, aarch64 and armv5te, and macOS x86_64
  and aarch64.
- Four desktop archives: Linux x86_64 and aarch64, macOS x86_64 and aarch64.
  Each carries the static Linux and macOS commands it installs on hosts.
- The Apple Silicon app in a disk image, signed with Developer ID, notarized and
  stapled, with an Applications shortcut beside it.
- `SHA256SUMS` for all of them.

## What it needs

- An Apple Silicon Mac with Xcode's command line tools, Rust, Go, `just`, `jq`,
  `gh` signed in to GitHub, and `agent-snip` for the launch screenshot.
- Docker with Buildx, able to run linux/arm64 containers natively and
  linux/amd64 ones, emulated or elsewhere. Set `RELEASE_AMD64_CONTEXT` to a
  Docker context on an x86_64 machine to build there instead of emulating.
- A Developer ID Application identity in the keychain and a `notarytool`
  keychain profile; see the `apple-notarize-app` skill.

## Release

1. Set the version in the workspace section of `Cargo.toml` and regenerate
   `Cargo.lock`. The Nix package reads the same version. Run `just snaps` to
   refresh the README screenshots. Commit and push.
2. Tag the commit with the version exactly, `git tag -a v0.16.0 -m 'SysWatch
   0.16.0'`, and push the tag. Never replace an existing tag.
3. `just release-build` checks formatting, Clippy and tests on macOS and in a
   linux/arm64 container, builds every archive into `dist/release/<version>/`,
   runs each command it can, and launches the Apple Silicon app here, early,
   and each Linux app on a virtual display. Keep the screen unlocked until the
   macOS launch is done; emulated x86_64 Linux builds take about an hour.
   Launch screenshots go to `launch/` there; look at them. The x86_64 macOS
   app is built but not launched.
4. `SIGNING_IDENTITY=<Developer ID Application> just release-sign` signs the
   Apple Silicon app inside out with the hardened runtime, notarizes and
   staples it, then does the same for its disk image, and checks both with
   Gatekeeper. `NOTARY_PROFILE` and `NOTARY_KEYCHAIN` choose the credentials.
5. Write release notes describing the user-visible changes, then
   `just release-upload <notes.md>`. It refuses unless the checked out commit
   is clean and is what origin's tag points at, creates a draft release with
   every asset and `SHA256SUMS`, downloads it again and checks the sums. A
   version containing `-` is marked as a prerelease.
6. Publish the draft: `gh release edit v<version> --draft=false`, and check the
   release page.

A failed step publishes nothing; fix it and run that step again. Each
`just release-build` starts from an empty `dist/release/<version>/`. Docker
keeps Cargo's caches between builds.
