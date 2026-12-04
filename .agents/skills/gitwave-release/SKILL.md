---
name: gitwave-release
description: Prepare a GitWave desktop version upgrade, verify native release assets, and guide tagging and publishing when requested.
---

# GitWave release

## Upgrade the application version

1. Check the checkout and recent releases with `git status --short` and `git tag --sort=-version:refname`. Use the requested version. If the version is unspecified, suggest a new patch for fixes or a new minor for user-visible changes, and confirm the version before editing it.
2. Set the top-level `version` in `release.json` and `nsh.json` and `[workspace.package].version` in `Cargo.toml` to the selected `X.Y.Z`, without the `v` prefix. The `gitwave-core` and `gitwave-ui` crates inherit the Cargo version.
3. Run `cargo update --workspace` to refresh `Cargo.lock`. Check `cargo metadata --locked --no-deps --format-version 1` and confirm that every workspace crate version matches `release.json`.
4. Synchronize the README status and release notes, the website's version and download references, and the product scope and roadmap. Preserve older release entries.
5. Run `make check`. Confirm the working diff contains only the intended release changes and commit with `chore: bump version to vX.Y.Z`.

## Verify a release

Use branch CI for Clippy, Rust tests and translation checks. The NSH package check installs each desktop package and exercises a whole-app update using a temporary key. A version tag starts the `build` workflow. Review the `gitwave-nsh-release-assets` artifact for the notarized macOS arm64 app archive, Windows x64 Inno Setup installer and update archive, Linux x64 app archive, and signed `nsh-latest.json`. The workflow uses the `NSH_UPDATE_SIGNING_KEY` repository secret and `NSH_UPDATE_PUBLIC_KEY` repository variable.

## Tag and publish

Tagging and publishing are separate steps. Once the version commit is on `main`, run the `build` workflow manually and confirm the release credential check passes. When the user authorizes the tag, create and push `vX.Y.Z` on that commit. The tag-triggered workflow checks that the tag matches `release.json`, builds the same candidate set and uploads it to a GitHub release draft.

Wait for the build and inspect the draft. Check for signed entries in `nsh-latest.json` for `macos-aarch64`, `linux-x86_64` and `windows-x86_64`, using public `releases/download` URLs. Check that the draft includes `latest.json.sig`, which the NSH updater reads next to the manifest. Complete the platform acceptance checks before publishing the draft. A published draft makes its update manifest available to installed apps.
