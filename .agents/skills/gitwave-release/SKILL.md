---
name: gitwave-release
description: Prepare a GitWave NSGo version upgrade and verify desktop release artifacts.
---

# GitWave release

1. Check `git status --short` and recent version tags. Use the agreed release version.
2. Run `make bump VERSION=X.Y.Z`. Confirm `make version` and `cmd/gitwave/nsgo.yaml` agree. The Go module provides the desktop application and uses this single app version.
3. Sync the README, site version and links, and product release notes.
4. Run `make check`. Verify the change scope before committing.
5. When authorized, push the version tag. The build workflow invokes the NSGo CLI for Linux x64, Windows x64 and macOS arm64 and uploads the matching installers.
6. Verify the NSGo output, including Windows setup, macOS DMG, Linux DEB and AppImage. Confirm platform signatures and the NSGo appcast for direct-channel builds before publishing.
