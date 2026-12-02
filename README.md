# GitWave

> Local-first Git client with AI collaboration. Website: **[gitwave.work](https://gitwave.work)**

**Status:** v0.12.2 · [Release notes](https://github.com/Yangshifu1024/GitWave/releases) · [Product scope](./docs/pm/core/01-features.md) · [Engineering decisions](./docs/tech/README.md)

### What's new in v0.12.x

- **v0.12.2** — Choose an installed terminal or editor from a compact title bar menu. GitWave remembers each choice across restarts. Click the name to reopen the active repository or use the arrow to switch tools. [Supported tools](./docs/pm/features/F020-terminal-picker.md)
- **v0.12.1** — History and Changes now use Chinese labels in the Chinese interface. The title bar groups Fetch, Pull and Push beside Stash, and hovering over these buttons no longer interferes with clicks.
- **v0.12.0** — Stage or unstage individual hunks and lines, search and compare commits, browse a file's history, and create a GitHub pull request from a reviewed draft.

History groups changed files by directory and can locate a search result in the commit graph. Changes keeps the next file selected as you stage, lets you resize the commit editor, and offers a link to the resulting commit in History. Resolve conflicts in the workbench and reorder interactive rebase steps with the keyboard.

All seven AI actions offer a local preview of the system and user messages. The preview counts credential lines, email addresses and phone numbers masked across both messages. Choose **Send and generate** to use that text, including when a backup provider takes over, or generate directly with the same filters.

GitWave masks recognized credential lines, common email addresses including plus tags, international numbers with a leading `+`, mainland Chinese mobile numbers, and formatted North American phone numbers. Other personal details, such as names and postal addresses, can still appear in the text. [Examples and coverage](./docs/pm/features/F019-ai-redaction-preview.md)

The PR description window can also publish a same-repository pull request on github.com using your authenticated GitHub CLI (`gh`). Push the current branch to `origin` first. Choose **Review GitHub PR**, verify the repository, head commit and base branch, then choose **Create on GitHub**. The window displays a link to the new PR.

### What's new in v0.11.x

- **v0.11.0** — Tide Workbench phase 1: peer History / Changes workspaces, a resizable history pane above a wide file/diff inspector, repository-scoped selections and drafts, a full-size working-copy editor with a compact commit composer, virtualized diff content, reliable dialog dismissal, readable Blame columns at narrow widths, and working-copy writes pinned to their originating repository with errors retained across navigation; updated @tanstack/react-query, i18next, @tauri-apps/cli, serde_json and development dependencies

### What's new in v0.10.x

- **v0.10.4** — restored circular history nodes and merge geometry, aligned refs / SHA / author / time columns, and hidden the horizontal scrollbar while preserving graph panning; updated Tauri, React Aria, Shiki, Lucide and development dependencies
- **v0.10.3** — history-first interface with compact sidebar and health summary, a bounded graph preview and full topology view, quieter refs, compact changed-file rows, keyboard-resizable columns and a bottom operation-status bar
- **v0.10.2** — fixed macOS relaunch after installing updates, with visible restart failures and retry; updated Tauri, React libraries and development tooling
- **v0.10.1** — restored macOS native menu actions so Settings, Add Repository and other dialogs open reliably after startup and menu rebuilds

Older releases are in the [release notes](https://github.com/Yangshifu1024/GitWave/releases).

![GitWave v0.11.0 window: the History workspace shows a full branch graph with ref badges, aligned SHA / author / time columns and commit search on the left, the selected commit's details and changed files on the right, and its diff below. A sidebar switches between History and Changes, lists branches, tags, stashes, worktrees, submodules and remotes, while the self-drawn title bar carries the app menu, workspace selector and sync actions.](./assets/gitwave-screenshot.png)

The screenshot shows v0.11.0 with the Tide Workbench. Its design is documented in [Tide Workbench](./docs/design/09-workbench-redesign.md); the earlier history-first layout it replaces is documented in the [v0.10.3 specification](./docs/design/08-history-first.md).

## Download

Installers for macOS (Apple silicon, signed & notarized), Windows (NSIS) and Linux (deb / rpm / AppImage) are on <https://gitwave.work> and the [GitHub Releases](https://github.com/Yangshifu1024/GitWave/releases/latest) page.

## Features

- **Workspace management** — multiple workspaces, drag-reorderable repo tabs that scroll horizontally with the mouse wheel once they overflow the window (the active tab stays in view), adding several local repositories at once (already-added paths and repeats inside the batch are skipped, unusable paths are reported without failing the batch), per-workspace AI context; a workspace is an abstraction, not a directory
- **Tide Workbench** — the main area is split into peer History and Changes workspaces with a resizable history pane above a wide file/diff inspector; selections, drafts and the commit composer are scoped per repository, so switching repositories never mixes state. Diff content is virtualized to fill the pane, and working-copy writes stay pinned to the repository they started from even if you switch focus mid-operation
- **Working copy** — stage / unstage, discard, ignore, commit with an optional conventional-commit type selector (amend the last commit included), commit message AI assist
- **Session history** — Review up to 200 sync and working-copy actions from this session with their target repository and outcome. The toolbar, menus and command palette share fetch, pull and push actions.
- **Branches & sync** — create / switch / delete / rename / set upstream tracking (the picker lists every remote-tracking branch, `origin/main` included), double-click a remote branch to create its tracked local branch and switch to it (DWIM), push / pull with a target-remote picker, tag pushes that send only the tags on the pushed commit (conflicting tags are skipped and named instead of failing the batch), fetch across all remotes with stale tracking-ref pruning, time-boxed network syncs with an in-flight cancel button, an in-app auth prompt that collects a username / token and retries in place when a remote challenges for credentials (optionally saved to your system keychain), merge (ff & no-ff) with a conflict panel that also exposes unresolved index entries outside an active merge, and a collapsible sidebar that groups prefixed branches into folders and auto-expands to the branch you check out
- **History** — commit graph with fork-style edges, commit details, blame, reflog, tags, and right-click menus on commits / branch-tag badges (checkout, cherry-pick, revert, reset, copy info) that reveal the checked-out branch in the sidebar; a bounded preview preserves circular nodes and merge geometry with horizontal panning, aligned metadata columns and full topology access; subdued refs merge matching tracked remotes and expand to show all names
- **Diff viewer** — compact file rows with full-row expansion and lazy content loading, side-by-side and unified views, character-level highlighting inside changed lines, and side-by-side image diffs (old / new versions rendered for png / jpg / gif / webp / bmp / ico / svg — for unstaged changes the new side reflects the live worktree)
- **Advanced Git** — stash (scoped to the active repo; each entry opens a detail window with its file list and diff, its actions are labelled buttons with tooltips, apply pre-checks a working copy that has uncommitted changes and drop confirms before running, and files saved as untracked are listed), interactive rebase, worktrees, submodules, LFS, remotes, .gitignore editor, Git hooks panel, repo health checks
- **AI collaboration** — BYOK provider setup, commit explain, AI-drafted PR descriptions; diffs stay local unless you send them to your chosen provider. AI replies in Chinese / Japanese / Korean / English per your preference
- **Automatic updates** — in-app check for updates with signed downloads and one-click install (macOS / Windows / AppImage); Restart Now reopens the app after installing a macOS update, with visible restart request failures and retry; deb / rpm installs get update prompts pointing at the releases page
- **Background refresh** — auto refresh keeps every repository in the workspace current on a configurable interval (default 5 minutes), fetching each repo best-effort; ⌘R / Ctrl+R refreshes the active repo on demand
- **Proxy-aware networking** — AI requests, sync, LFS and update checks follow the OS system proxy (Windows / macOS) or a manual proxy URL you set in Settings → Network, effective immediately; loopback addresses (local Ollama etc.) always bypass it
- **SSH key management** — generate / import keys, per-repo SSH configuration
- **Platform UX** — a compact source-list sidebar with expandable health metrics, keyboard-resizable panes, a bottom operation-status bar, command palette, menu bar app mode, themes plus UI / monospace font family and size settings, one-click open of the active repo in the system file manager, a detected terminal, or a detected code editor (VS Code / Zed / VSCodium), Chinese / English interface with instant switching, and a self-drawn title bar that merges the app menu and the operation bar into a single row (traffic lights / window controls kept clear)

History can search the active repository locally by SHA, author name or email, and commit message. Continue scanning to reach older matches, then select a result to locate it in the graph. [History search](./docs/tasks/feat-history-search/plan.md)

History groups the selected commit’s changed files by directory. Select a file to read its diff. You can collapse its folder and keep reading the same diff. [Task plan](./docs/tasks/feat-history-file-tree/plan.md)

## Tech stack

- **Frontend:** React 19 + TypeScript 6 + Vite 8, Tailwind CSS 4 + HeroUI v3, zustand, TanStack Query
- **Backend:** Rust + [Tauri 2](https://tauri.app), clean-architecture layers (`domain` / `application` / `infrastructure`), `git2` (vendored libgit2 + libssh2 + OpenSSL) — no system Git dependency
- **Testing:** Vitest (unit and React Testing Library/jsdom component behavior); Playwright end-to-end tests have a script but no suite yet

## Quick start

The default development entry point is the GPUI workbench. Install Rust 1.100 or later and the platform dependencies in the [GPUI setup guide](src-gpui/README.md#运行), then run:

```bash
make dev
```

The development workbench opens an isolated GPUI profile. To run the Tauri baseline, use these prerequisites:

- Rust stable ([rustup](https://rustup.rs))
- Node.js 22 (the version CI uses)
- macOS: Xcode command line tools (`xcode-select --install`)
- Linux: `webkit2gtk-4.1-dev`, `build-essential`, `cmake`, `curl`, `wget`, `file`, `libssl-dev`, `libxdo-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`
- Windows: WebView2 runtime + MSVC build tools

```bash
pnpm install
pnpm tauri dev
```

## Scripts

| Command | What it does |
|---|---|
| `pnpm dev` | Vite dev server (frontend only, no IPC) |
| `pnpm build` | TypeScript check + Vite production build |
| `pnpm preview` | Serve the production build locally |
| `pnpm tauri dev` | Tauri app in dev mode (frontend + Rust core) |
| `pnpm tauri build` | Tauri production build (.dmg / .exe / .deb / .rpm / .AppImage) |
| `pnpm lint` | ESLint (`lint:fix` to auto-fix) |
| `pnpm format:check` | Prettier check (no write) |
| `pnpm format` | Prettier write |
| `pnpm typecheck` | TypeScript check |
| `pnpm check:tauri-versions` | Check resolved npm/Rust Tauri major/minor compatibility |
| `pnpm test` | Node Tauri compatibility regression tests + Vitest unit tests (`test:watch` for Vitest watch mode) |
| `pnpm test:e2e` | Playwright end-to-end tests (no suite yet) |
| `pnpm bump <x.y.z>` | Bump the version in the four version files |

Rust commands (run inside `src-tauri/`):

| Command | What it does |
|---|---|
| `cargo check --all-targets` | Type check |
| `cargo clippy --all-targets -- -D warnings` | Strict lint |
| `cargo test --all-targets` | Run all tests |
| `cargo fmt` | Format Rust sources |

## Quality gates

`make` wraps the same gates CI runs. The one to remember:

```bash
make check   # fmt-check + lint + test, writes nothing — the pre-delivery gate
```

| Target | What it does |
|---|---|
| `make check` | `fmt-check` + `lint` + `test` (the CI-equivalent gate) |
| `make fmt-check` | Prettier and formatting checks for Tauri and GPUI |
| `make lint` | Tauri version compatibility, ESLint, TypeScript checks, and Rust lint for both entry points |
| `make test` | Node compatibility tests, Vitest, Tauri Rust tests, and GPUI Rust tests |
| `make format` | Prettier write + `cargo fmt` (rewrites files) |
| `make build` | format + lint + test, then `pnpm tauri build` |
| `make dev` | Launch the GPUI workbench with the isolated development profile |

A `pre-commit` hook runs a subset of these on `git commit` — see [CONTRIBUTING.md](./CONTRIBUTING.md). Markdown is excluded from Prettier (`.prettierignore`), so documentation is reviewed by hand.

## CI

Workflows live in `.github/workflows/`:

- **lint / test** — on every push to `main` and every PR: `rust-lint` + `frontend-lint`, `rust-test` + `frontend-test`, each on a macOS / Ubuntu / Windows matrix. Pure-documentation changes (`site/**`, `docs/**`, `**.md`) are skipped
- **build** — on tag push: builds macOS (aarch64), Linux (deb / rpm / AppImage) and Windows (NSIS); when all three pass, a **draft GitHub release** is created with all artifacts and auto-generated release notes, and the updater manifest's download URLs are then rewritten to plain `releases/download` links (tauri-action writes asset-API URLs, which answer 403 without a User-Agent header and count against the unauthenticated API quota). macOS builds are signed and notarized via repository secrets (`APPLE_*`, `KEYCHAIN_PASSWORD`), and OpenSSL/libgit2 are statically linked so binaries are self-contained
- **pages** — deploys `site/` to GitHub Pages on push to `main`

### Cutting a release

1. Bump the version everywhere with `pnpm bump <x.y.z>` — it rewrites `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and refreshes the `gitwave` entry in `src-tauri/Cargo.lock`. Never edit versions by hand; `pnpm-lock.yaml` is untouched (it does not record the root package's own version)
2. Sync the user-facing surfaces: this README's **Status** line and its **What's new** list, and `site/index.html` (version badge, `Latest release`, feature cards)
3. Commit, then tag and push:
   ```bash
   git tag -a v0.x.0 -m "v0.x.0"
   git push origin main v0.x.0
   ```
4. When CI is green, find the draft under Releases, check that all three platforms' assets are present and that `latest.json` carries all three keys with non-empty signatures, then publish
   - Publishing the draft also publishes `latest.json` — the manifest the in-app updater polls; existing installs pick the new version up from there
   - Updater artifacts (`.app.tar.gz` / `.sig` / `-setup.exe.sig` / `latest.json`) are produced by CI; local `tauri build` now requires `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if the key is encrypted) exported in the shell: `export TAURI_SIGNING_PRIVATE_KEY=$(cat ~/.tauri/gitwave.key)`
   - The full checklist, including how to repair a bad `latest.json` before publishing, lives in [`.agents/skills/gitwave-release/SKILL.md`](./.agents/skills/gitwave-release/SKILL.md)

Per AGENTS.md, **AI agents must not commit / push / merge** — humans gate every change to `main`.

## Documentation

- Website — <https://gitwave.work> (landing page & downloads)
- [`docs/pm/core/`](./docs/pm/core/README.md) — product management (features, scope, roadmap)
- [`docs/tech/`](./docs/tech/README.md) — engineering decisions (architecture, selection, ADRs, conventions)
- [`docs/design/`](./docs/design/00-overview.md) — UI/UX overview (3-pane layout, tokens, components)
- [`docs/tasks/`](./docs/tasks/README.md) — per-task plans and reviews
- [`AGENTS.md`](./AGENTS.md) — workflow rules and agent boundaries
- [`CONTRIBUTING.md`](./CONTRIBUTING.md) — branch, commit and review conventions

## License

[MIT](./LICENSE) © Yangzhenbiao
