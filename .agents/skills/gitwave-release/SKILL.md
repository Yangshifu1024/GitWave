---
name: gitwave-release
description: 'Cut a GitWave release — verify the full gate, bump the version everywhere with the bump script, sync README and the site, commit, and after explicit confirmation push main and the v* tag that triggers the three-platform release CI (draft release + updater manifest). Use whenever the user wants to release, ship, publish, or tag a GitWave version, bump the version, or sync the version to README / site — including 发版/发布/出新版本/升个版本/打个 tag/更新 README 和 site — even a bare "release 0.7.15" or "发个版". Even when the user only mentions one piece (e.g. just bump the version), proactively check the other sync points: a half-synced version breaks the release chain.'
---

# GitWave release

The release workflow builds the GPUI Windows NSIS installer, macOS DMG and update archive, and Linux DEB, RPM and AppImage. A `v*` tag triggers `.github/workflows/build.yml`, which verifies the update signatures, generates `latest.json` and uploads the assets to a **draft** GitHub release. Publishing the draft is a separate, manual step gated by the user.

**This skill always stops before pushing.** The tag push triggers builds and produces artifacts users install and update from. Follow AGENTS.md: invoking this skill is the user's explicit request to bump / sync / commit, but never push `main` or a tag without the user's explicit yes — not even with every check green.

## 1. Determine the version

- An explicit version in the invocation wins (accept `0.7.15` or `v0.7.15`).
- Otherwise derive a suggestion:
  - Latest tag: `git fetch --tags && git describe --tags --abbrev=0`
  - What's shipping: `git log <latest-tag>..HEAD --oneline`
  - Suggest the next semver from those commits: `feat` → minor, `fix`/`chore`/`docs` → patch; bump the **minor** for anything user-visible while the project is 0.x.
- State the suggestion and the commits it's based on, then ask the user to confirm or override. Never bump an unconfirmed version.
- Use a new version for each release. The metadata job checks the tag against the release version in `src-tauri/tauri.conf.json`. Published releases and updater manifests are immutable.

## 2. Pre-flight — abort on any failure

Run these before touching any file; a red tree never gets bumped.

1. `git status --porcelain` — must be empty. The bump rewrites 4 files; committing on a dirty tree mixes unrelated changes into the release commit.
2. `git branch --show-current` must be `main`, then `git pull --ff-only` — releases are always cut from an up-to-date main (GitHub Flow).
3. Full gate, CI-equivalent: `make check` (prettier + `cargo fmt` format gates, eslint + clippy + typecheck, frontend and Rust test suites).

On failure: stop, show the failing output, and let the user decide what to fix. Do not bump.

## 3. Bump

```
pnpm bump <version>
```

The script (`scripts/bump-version.mjs`) strips a leading `v` itself. It rewrites `package.json`, `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml`, then refreshes the `gitwave` entry in `src-tauri/Cargo.lock` via `cargo update -p gitwave`. `pnpm-lock.yaml` is deliberately untouched — it does not record the root package's own version, and CI installs with `--frozen-lockfile`. Never edit versions by hand.

Verify with `git status --porcelain`: expect exactly those 4 files. Anything else in the diff — investigate before committing.

## 4. Sync user-facing surfaces

- **README.md** — the "Cutting a release" section there is the release checklist's source of truth:
  - Header **Status** line: `**Status:** vX.Y.Z · Release notes · Product scope · Engineering decisions` — update the version number in place; the three links stay as they are.
  - **What's new** list (`### What's new in vX.Y.x`, right below the Status line): add one bullet at the top for this version — `- **vX.Y.Z** — …`, a single line leading with its most user-visible capability — and keep the list to the current and the last few patch releases. Older releases live in the release notes, so trim the tail instead of letting the list grow.
  - **Features** list: add a bullet for new capabilities; don't re-list existing ones.
  - Download section: reconcile any version / platform mentions.
- **site/index.html** (official site — a single English page, auto-deploys to GitHub Pages on push to main):
  - Hero badge: `<div class="badge">vX.Y.Z · <today></div>` — current version + current date (`YYYY-MM-DD`).
  - Download area: `Latest release: vX.Y.Z`.
  - Feature cards: fold small features into an existing card (e.g. the "Diff viewer" or "Batteries included" cards) rather than adding a new one and breaking the grid rhythm.
- **PM docs** — sync the current-version references in `docs/pm/core/README.md`, `01-features.md`, `02-scope.md`, and `03-roadmap.md`; add the release's representative changes to the scope table. Preserve historical version rows and release notes.
- **Branding assets** — when application icons changed since the previous tag, copy `src-tauri/icons/icon.png` to `site/icon.png`, `32x32.png` to `site/favicon-32.png`, and `128x128.png` to `public/app-icon.png`. Keep the frontend favicon in `index.html` pointed at the app icon. Verify these are byte-identical copies; do not regenerate artwork during release sync.
- Residue check: `grep -rn "<old-version>" README.md site/ package.json src-tauri/tauri.conf.json src-tauri/Cargo.toml` — GitWave's own version should only appear at the new value (matches inside unrelated dependencies don't count).

## 5. Commit

```
git commit -m "chore: bump version to vX.Y.Z"
```

This matches existing release history; no body needed.

## 6. Summarize, then STOP

Show the user, concretely:

- The version and the commits going out since the previous tag
- What release CI will build once the tag lands: a **draft** release with three-platform installers plus `latest.json`
- That publishing the draft activates the updater — existing installs start receiving the new version from that moment

Then ask, and wait: "Push main + tag vX.Y.Z now?" A yes to the summary is consent to push; silence or anything ambiguous is not.

## 7. Push (only after the user's explicit yes)

```
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin main vX.Y.Z
```

Tag timing is a hard constraint: the tag snapshots HEAD at creation, so it must be created only after the bump commit is merged into `main` and is HEAD. Pushing newer commits never moves an existing tag; a mistagged release gets a new number.

Monitor the run with `gh run watch <run-id>`. After CI passes, check the draft assets for all three platforms and confirm that `latest.json` includes signatures for `darwin-aarch64`, `linux-x86_64` and `windows-x86_64`. The **Verify signed release assets** job builds every `platforms.*.url` as a public `https://github.com/<owner>/<repo>/releases/download/<tag>/<file>` link. The user publishes the draft to make the manifest available to installed apps.

Keep the release in draft until all package and manifest checks pass. If an asset or signature fails validation, read the failing job log and rerun the release workflow once the cause is resolved. Use `gh release download` to verify `latest.json` from a draft. The release-by-tag REST endpoint serves published releases, and draft asset URLs use an `untagged-<hash>` path.
