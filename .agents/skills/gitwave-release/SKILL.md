---
name: gitwave-release
description: Prepare a GitWave GPUI version upgrade, verify native release assets, and guide tagging and publishing when requested.
---

# GitWave release

## Upgrade the application version

1. Check the checkout and recent releases with `git status --short` and `git tag --sort=-version:refname`. Use the requested version. If the version is unspecified, suggest a new patch for fixes or a new minor for user-visible changes, and confirm the version before editing it.
2. Set the top-level `version` in `release.json` and `[workspace.package].version` in the root `Cargo.toml` to the selected `X.Y.Z`, without the `v` prefix. The app and packagers read `release.json`. `gitwave-ui`, `gitwave-core`, and `gitwave-release-signer` inherit the Cargo workspace version through `version.workspace = true`.
3. Run `cargo update --workspace` to refresh `Cargo.lock`. Check `cargo metadata --locked --no-deps --format-version 1` and confirm that every workspace crate version matches `release.json`.
4. Synchronize the README status and release notes, the website's version and download references, and the product scope and roadmap. Preserve older release entries.
5. Run `make check`. Confirm the working diff contains only the intended release changes and commit with `chore: bump version to vX.Y.Z`.

## Verify a release

Use the branch CI results to verify Clippy and tests. A version tag starts the `build` workflow. Review the `gitwave-gpui-release-assets` artifact for the macOS arm64 DMG and update archive, Windows x64 NSIS installer, Linux x64 DEB, RPM and AppImage, their update signatures and `latest.json`. The workflow signs through the Rust crate `gitwave-release-signer` using the existing release signing key. The app verifies signatures with the public key in `release.json`.

## Tag and publish

Tagging and publishing are separate steps. Once the version commit is on `main` and the user authorizes the tag, create and push `vX.Y.Z` on that commit. The `build` workflow checks that the tag matches `release.json`, builds the same candidate set and uploads it to a GitHub release draft.

Wait for the build and inspect the draft. Check for signed entries in `latest.json` for `darwin-aarch64`, `linux-x86_64` and `windows-x86_64`, using public `releases/download` URLs. Complete the platform acceptance checks before publishing the draft. A published draft makes its update manifest available to installed apps.
