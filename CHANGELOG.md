# Changelog

All notable changes to GitWave are documented in this file.

## 2.3.0 - 2027-01-01

### Features

- Made the sidebar Repositories list compact (`28px` rows), vertically resizable with persisted layout ratios and double-click reset, and automatically filterable (`>= 6` repositories) with a repository count badge (`N` / `M/N`), keyboard shortcuts (`Enter` to select, `Escape` to clear), and guarded reordering while filtering. [#434](https://github.com/Yangshifu1024/GitWave/pull/434)
- Added active-workspace repository switching to the Command Palette (`Cmd/Ctrl+K`) and moved the `Ask AI` fallback entry below local matches so commands, workspaces, repositories, and commits rank first. [#434](https://github.com/Yangshifu1024/GitWave/pull/434)

### Reliability & Maintenance

- Upgraded MyGo to `v1.0.0-beta.18` (virtual list and layout performance optimizations, editor find/patch fixes, and Linux/Windows windowing and accessibility improvements). [#433](https://github.com/Yangshifu1024/GitWave/pull/433)

## 2.2.3 - 2026-12-14

### Fixes

- Fixed large image diffs (such as `1920x1080` WebP/PNG assets) collapsing the Side-by-Side split layout, shifting/clipping rendered images, overflowing embedded History/Changes viewports, and bleeding checkerboard tiles over rounded corners. [#428](https://github.com/Yangshifu1024/GitWave/pull/428)
- Fixed Swipe compare orientation (Old on the left, New on the right) with a crisp vertical split divider and clean `0%`–`100%` scrubbing, and hid inapplicable text-diff controls (`Unified / Side by side`, `Blame`, `Explain`, and duplicate file path) in History and Changes toolbars when viewing images. [#428](https://github.com/Yangshifu1024/GitWave/pull/428)

## 2.2.2 - 2026-12-14

### Features

- Image diff now supports static WebP (lossy VP8, lossless VP8L, and alpha transparency) and first-frame previews for animated WebP in Changes and History, with live worktree refresh preserving compare mode and slider state, rename support, and explicit loading, too-large, and error states. [#425](https://github.com/Yangshifu1024/GitWave/pull/425)

### Reliability & Maintenance

- Fixed working-copy image diffs reading the staged index revision (`:0`) and hardened worktree image reads with root confinement, regular-file checks, and size/pixel limits. [#425](https://github.com/Yangshifu1024/GitWave/pull/425)
- Serialized repository write operations per repository (`RunMutation`) and isolated remote branch/tag deletions from sync preemption so concurrent Git actions queue cleanly without canceling in-flight Git processes or leaving stale `.git/*.lock` files.
- Upgraded MyGo to `v1.0.0-beta.13` (update file statement signing `signature2`, macOS display reconnect fixes, Windows D3D11/text rendering fixes, and GPU/layout performance improvements) and updated Go dependencies (`go-keyring` `v0.2.9` and indirect modules).

## 2.2.1 - 2026-12-12

### Features

- Local branch deletion now supports Force Delete (`-D`), optional deletion of the corresponding remote branch, and a secondary confirmation prompt when a branch is not fully merged. [#424](https://github.com/Yangshifu1024/GitWave/pull/424)
- Added Undo/Redo for Git reference mutations, commit and file history inspection/comparison, and grouped working copy actions.
- Built-in auto-updater now displays Markdown release notes, including cross-version history from `CHANGELOG.md`.

### Reliability & Maintenance

- Hardened commit locking (`CommitAt`), signing abort handling, and repository file watcher event budgets.
- Upgraded MyGo to `v1.0.0-beta.11` (Metal glass rendering optimizations, reduced memory usage without unnecessary WebKit loading, window lifecycle leak fixes, and cross-version updater changelog support) and updated Go dependencies.

## 2.2.0 - 2026-12-10

### Changes

- The Changes toolbar exposes common staging and discard actions, including Discard All. [#372](https://github.com/Yangshifu1024/GitWave/pull/372)
- History loads pages from one anchored Git walk to keep commit order consistent. Graphs with many lanes fit within the history pane. [#397](https://github.com/Yangshifu1024/GitWave/pull/397) · [#398](https://github.com/Yangshifu1024/GitWave/pull/398)

### Reliability

- Cancel stops repository lock waits and propagates to running Git commands and their child processes. [#390](https://github.com/Yangshifu1024/GitWave/pull/390) · [#393](https://github.com/Yangshifu1024/GitWave/pull/393)
- A manual fetch can take over from a background fetch, and Cancel targets the current fetch when requests overlap. [#391](https://github.com/Yangshifu1024/GitWave/pull/391)
- Repository health checks stream large object lists with bounded memory use. [#392](https://github.com/Yangshifu1024/GitWave/pull/392)
- SQLite WAL and migration waits honor cancellation from callers, and busy states are recognized by SQLite error code. [#394](https://github.com/Yangshifu1024/GitWave/pull/394)
- Git operations recognize credential errors through wrapped error chains. The branch deletion dialog names the exact remote branch it will delete. [#395](https://github.com/Yangshifu1024/GitWave/pull/395)
- Switching repositories closes the previous repository's file watcher and keeps change notifications focused on the active repository. [#396](https://github.com/Yangshifu1024/GitWave/pull/396)

## 2.1.0 - 2026-12-08

### Changes

- Redesigned the Settings window and polished workbench history and sidebar UX. [#368](https://github.com/Yangshifu1024/GitWave/pull/368)
- Relocated the refresh button, added sync loading states, and cleaned up header controls.
- Restored external tool icons, native About window, dark glass vibrancy, and dialog submit handling.
- Upgraded MyGo to `v1.0.0-beta.7` and unified the single `main.go` entry point at repository root.

## 2.0.0 - 2026-12-08

- GitWave v2.0.0 built with Go + MyGo.
