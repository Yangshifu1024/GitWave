---
name: gitwave-release
description: Prepare a GitWave desktop version upgrade, verify native release assets, and guide tagging and publishing when requested.
---

# GitWave release

## Upgrade the application version

1. Check the checkout and recent releases with `git status --short` and `git tag --sort=-version:refname`. Confirm the target version `X.Y.Z` (without leading `v`) before editing.
2. Update the version single source of truth in both [`mygo.json`](../../../mygo.json) (`"version": "X.Y.Z"`) and [`internal/version/version.go`](../../../internal/version/version.go) (`var Version = "X.Y.Z"`).
3. Synchronize the download/version badge in [`website/index.html`](../../../website/index.html) and update [`README.md`](../../../README.md) / [`README.zh-CN.md`](../../../README.zh-CN.md) if user-visible features changed.
4. Run `make check` and confirm `CGO_ENABLED=0` cross-platform builds succeed. Confirm the working diff contains only the intended release changes and commit with `chore: bump version to vX.Y.Z`.

## Verify a release

- Branch/PR CI (`.github/workflows/ci.yml`) runs formatting, version consistency, `go vet`, `golangci-lint` (`depguard`), full Go + MyGo headless UI tests, `assets/locales/check.py`, race detection, and cross-platform binary builds.
- Tagging `vX.Y.Z` triggers `.github/workflows/build.yml`, which validates the tag against `mygo.json` and `internal/version/version.go`, runs `go tool mygo build` for `darwin/arm64`, `windows/amd64`, and `linux/amd64`, signs update archives using `MYGO_UPDATER_PRIVATE_KEY` (matching `updates.publicKey` in `mygo.json`), and uploads artifacts to a draft GitHub Release.

## Tag and publish

1. Tagging and publishing are separate steps. Never push tags or publish releases unless explicitly authorized by the user.
2. Once the version commit is on `main`, create and push tag `vX.Y.Z` when authorized.
3. Inspect the generated draft release for:
   - macOS arm64 signed/notarized `.dmg` / archive + `update-darwin-arm64.json`
   - Windows x64 NSIS installer + `update-windows-amd64.json`
   - Linux x64 `.tar.gz` / packages + `update-linux-amd64.json`
4. Complete acceptance verification before publishing the draft (publishing makes the `update-*.json` feeds live for `mygo/plugins/updater`).
