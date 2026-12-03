---
name: gitwave-release
description: Prepare a GitWave NSGo version upgrade and verify desktop release artifacts.
---

# GitWave release

1. Check `git status --short` and recent version tags. Use the agreed release version.
2. Set the top-level `version` in the root `nsgo.yaml` to the agreed X.Y.Z. Verify that the tag is exactly vX.Y.Z. The Go module provides the desktop application and uses this single app version.
3. Sync the README, site version and links, and product release notes.
4. Run `make check`. Verify the change scope before committing.
5. Check the GitHub Actions signing configuration in [the release workflow](../../../.github/workflows/build.yml). Set the repository variable `NSGO_UPDATES_PUBLIC_KEY` and secret `NSGO_UPDATES_KEY` from the public and secret values of `go tool nsgo keygen`. Reuse the existing NSGo update key pair for every release that serves installed builds.
6. When authorized, push the version tag. The workflow uses NSGo direct-channel builds for Linux x64, Windows x64 and macOS arm64. All targets require signed updates. macOS also requires Developer ID signing and notarization. On Windows, set WINDOWS_SIGNING_PFX and its password to enable verified, timestamped Authenticode signing when a certificate is available.
7. Verify the draft contains the installers, SHA-256 sidecars and all three appcasts. When authorized, publish the draft as the latest stable GitHub release. Verify update discovery and installation from the previous NSGo direct release when one exists.
