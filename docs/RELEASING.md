---
created_on: 2026-10-30 20:37
last_modified: 2026-12-08 11:41
status: current
---

# GitHub releases

This fork distributes the SysWatch desktop app and `syswatch` command for macOS and Linux through `alexgorbatchev/syswatch` GitHub Releases.
The workflow uses the repository's automatic `GITHUB_TOKEN`; crates.io and
upstream's Homebrew tap are not publication destinations.

## Validate without publishing

1. Push the release workflow and source changes to `main`.
2. In GitHub Actions, select **Release → Run workflow** on `main` (or run
   `gh workflow run release.yml --ref main`).
3. Require the Linux and macOS checks, all seven CLI builds, all four desktop
   packaging jobs, and all three desktop launch tests to pass. Download the
   workflow artifacts to inspect the versioned archives. Manual runs skip
   publication. The workflow smoke-tests the Linux x86_64 and macOS arm64 CLI
   archives. Desktop launch tests cover both Linux architectures and macOS arm64.

## Publish

1. Set the intended version in the workspace section of `Cargo.toml` and
   regenerate `Cargo.lock` if the version changes. The Nix package reads the
   same version. Run `just snaps` to refresh the README screenshots with the
   demo data. Commit and push the verified changes.
2. Create a new tag matching the package version exactly, for example
   `git tag -a v0.14.3 -m 'SysWatch 0.14.3'`, then `git push origin v0.14.3`.
   Never replace an existing tag. A tag/version mismatch fails the build.
3. Wait for the Release workflow to pass. It runs formatting, Clippy, and tests
   on Linux and macOS, builds all targets, and runs the package smoke tests before
   attaching the archives and `SHA256SUMS` to a draft release. Tags containing `-`
   are marked as prereleases.
4. Verify the seven CLI archives, four desktop archives, and their checksums.
   Each CLI archive contains `syswatch` and `LICENSE`.
5. On an Apple Silicon Mac, extract `SysWatch.app` from the matching
   `syswatch-app-macos-aarch64-*.tar.gz`. Follow the `apple-notarize-app` skill
   to sign the app and its executables inside out with a Developer ID Application
   certificate, notarize and staple the app, then create, sign, notarize and staple
   the disk image. Use the same basename as the archive with the `.dmg` extension.
   Put an Applications shortcut alongside the app in the image. Verify Gatekeeper
   accepts the disk image and the app inside it, and smoke-test the installed app.
6. Attach the Apple Silicon disk image to the draft and add its SHA-256 to
   `SHA256SUMS`. Verify both downloads from GitHub. Describe the user-visible
   changes in the release notes and publish the draft when the signed image is ready.

If a check or build fails, no release is published. Diagnose the failed job
before retrying. Workflow artifacts expire after seven days; release assets
remain attached to the release.
