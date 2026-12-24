---
created_on: 2026-10-30 20:37
last_modified: 2026-12-24 10:52
status: current
---

# Releases

This fork distributes the SysWatch desktop app and `syswatch` command for macOS
and Linux, and the phone app for Android, through `alexgorbatchev/syswatch`
GitHub Releases. Releases are built, tested, signed and uploaded from an Apple
Silicon Mac; GitHub only stores them.
crates.io and upstream's Homebrew tap are not publication destinations.

## What a release holds

- Seven command archives, each with `syswatch` and `LICENSE`: Linux x86_64 and
  aarch64 for glibc, static Linux x86_64, aarch64 and armv5te, and macOS x86_64
  and aarch64.
- Four desktop archives: Linux x86_64 and aarch64, macOS x86_64 and aarch64.
  Each carries the static Linux and macOS commands it installs on hosts.
- The Apple Silicon app in a disk image, signed with Developer ID, notarized and
  stapled, with an Applications shortcut beside it.
- The phone app, `syswatch-android-<version>.apk`, for arm64 phones, and
  `update.json`, which tells installed phone apps of it.
- `SHA256SUMS` for all of them.

Installed phone apps read `update.json` from whichever release GitHub calls the
latest. Every release that is not a prerelease has to hold both files, also one that
changes only the desktop app, or phones cannot find updates until the next release.
Never replace the package of a published release: `update.json` holds its checksum.

## What it needs

- An Apple Silicon Mac with Xcode's command line tools, Rust, Go, `just`, `jq`,
  `gh` signed in to GitHub, and `agent-snip` for the launch screenshot.
- Docker with Buildx, able to run linux/arm64 containers natively and
  linux/amd64 ones, emulated or elsewhere. Set `RELEASE_AMD64_CONTEXT` to a
  Docker context on an x86_64 machine to build there instead of emulating.
- The Android SDK with its build tools, a platform and an NDK, and JDK 21.
- The key installed phone apps are signed with, in a file `ANDROID_KEYSTORE` names
  (`ANDROID_KEYSTORE_PASS` where its password is not `android`). Android refuses an
  update of another signer, and removing the app to get past that deletes its hosts
  and its key. `scripts/release/check-apk.sh` holds the certificate's fingerprint.
  Keep the key out of this repository, and keep a copy of it.
- A Developer ID Application identity in the keychain and a `notarytool`
  keychain profile; see the `apple-notarize-app` skill.

Over SSH the login keychain is locked and macOS allows 256 open files. Docker then
cannot fetch even public images, because it asks the keychain for a login. Point
`DOCKER_CONFIG` at a directory whose `config.json` has an entry in `auths`, such as
`{"auths": {"registry.invalid": {}}}`, with links to `contexts` and `cli-plugins` of
`~/.docker`. Run `ulimit -n 8192` before `just mobile test`, which opens more files than
that.

## Release

1. Set the version in the workspace section of `Cargo.toml` and regenerate
   `Cargo.lock`. The Nix package reads the same version. Run `just snaps` to
   refresh the README screenshots. Commit and push.
2. Tag the commit with the version exactly, `git tag -a v0.16.0 -m 'SysWatch
   0.16.0'`, and push the tag. Never replace an existing tag.
3. `ANDROID_KEYSTORE=<key> just release-build` checks formatting, Clippy and
   tests on macOS and in a linux/arm64 container, builds every archive into `dist/release/<version>/`,
   runs each command it can, and launches the Apple Silicon app here, early,
   and each Linux app on a virtual display. Keep the screen unlocked until the
   macOS launch is done; emulated x86_64 Linux builds take about an hour.
   Launch screenshots go to `launch/` there; look at them. Over SSH macOS allows
   none of its own app, whose window has to be on the screen instead. The x86_64 macOS
   app is built but not launched. The phone app is built and its signer checked;
   install it on a phone or emulator to launch it.
4. `SIGNING_IDENTITY=<Developer ID Application> just release-sign` signs the
   Apple Silicon app inside out with the hardened runtime, notarizes and
   staples it, then does the same for its disk image, and checks both with
   Gatekeeper. `NOTARY_PROFILE` and `NOTARY_KEYCHAIN` choose the credentials.
5. Write release notes describing the user-visible changes, then
   `just release-upload <notes.md>`. It writes `update.json` from the notes,
   which the phone app shows as plain text, and refuses a phone app whose version
   code is not above the published one. It also refuses unless the checked out commit
   is clean and is what origin's tag points at, creates a draft release with
   every asset and `SHA256SUMS`, downloads it again and checks the sums. A
   version containing `-` is marked as a prerelease.
6. Publish the draft: `gh release edit v<version> --draft=false`, and check the
   release page. Press **Check for Updates** in a phone app of an earlier version.

A failed step publishes nothing; fix it and run that step again. Each
`just release-build` starts from an empty `dist/release/<version>/`. Docker
keeps Cargo's caches between builds.
