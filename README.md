# GitWave

> Local-first Git client with AI collaboration. Website: **[gitwave.work](https://gitwave.work)**

**Release version:** v1.0.1 · [Release notes](https://github.com/Yangshifu1024/GitWave/releases)

### What's new in v1.0.1

- In-app dialogs restore the GPUI layout with grouped fields, distinct confirm and cancel actions, and fade-in and fade-out transitions.
- Fetch keeps the choice of a single remote or all remotes. Cancelling a conflict draft keeps the editor available when you choose to continue editing.

### What's new in v1.0.0

- The Rust and NSH desktop app preserves the History and Changes workbench, custom title bar, sidebar navigation, and bilingual Settings.
- Install the new package to reuse your existing workspace database and import layout and preferences from GPUI. [Upgrade from GPUI](#upgrade-from-gpui)
- Configure the AI provider, models, fallback order, and keychain credentials in Settings. Each workspace keeps its own prompt templates and offline rules.

### GPUI development milestone v1.1.0

- Switch workspaces and repositories from the sidebar. The repository list supports vertical keyboard navigation, drag reordering, and a context menu.
- The top repository tab strip, toolbar workspace picker, and repository health summary are removed. The command palette remains available through its existing shortcut.

The NSH desktop migration removes arbitrary commit comparison and path history from the History inspector. Commit search, changed files, diffs and blame are available from the History view.

### What's new in v1.0.2

- Settings use horizontal segmented controls for the command palette shortcut, theme, and color palette. The settings navigation uses smaller, left-aligned labels. On Windows, the installed application executable shows the GitWave icon.

### GPUI development milestone v1.0.1

- Text diffs use dark-theme colors for hunk headers, changed lines, and inline highlights. Settings show interface and AI languages as horizontal switches, and selected proxy cards follow the theme. Title-bar menus keep a subtle keyboard focus cue.

### GPUI development milestone v1.0.0

- The native GPUI workbench became the default on macOS, Windows, and Linux. Its stable build opened the existing workspace database.

### What's new in v0.12.x

- **v0.12.2** — Choose an installed terminal or editor from a compact title bar menu. GitWave remembers each choice across restarts. Click the name to reopen the active repository or use the arrow to switch tools.
- **v0.12.1** — History and Changes now use Chinese labels in the Chinese interface. The title bar groups Fetch, Pull and Push beside Stash, and hovering over these buttons no longer interferes with clicks.
- **v0.12.0** — Stage or unstage individual hunks and lines, search and compare commits, browse a file's history, and create a GitHub pull request from a reviewed draft.

History groups changed files by directory and can locate a search result in the commit graph. Changes keeps the next file selected as you stage, lets you resize the commit editor, and offers a link to the resulting commit in History. Resolve conflicts in the workbench and reorder interactive rebase steps with the keyboard.

All seven AI actions offer a local preview of the system and user messages. The preview counts credential lines, email addresses and phone numbers masked across both messages. Choose **Send and generate** to use that text, including when a backup provider takes over, or generate directly with the same filters.

GitWave masks recognized credential lines, common email addresses including plus tags, international numbers with a leading `+`, mainland Chinese mobile numbers, and formatted North American phone numbers. Other personal details, such as names and postal addresses, can still appear in the text.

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

The screenshot shows v0.11.0 with the Tide Workbench.

## Download

GitHub Releases provides a signed and notarized macOS arm64 archive, a Windows x64 installer, and a Linux x64 application archive. [Downloads](https://github.com/Yangshifu1024/GitWave/releases/latest)

### Upgrade from GPUI

Install the NSH package for your platform manually the first time you move from GPUI. The installed app opens `GitWave/state.db` under your platform's user data directory (`%APPDATA%` on Windows). On first launch it can import the active workspace, layout and preferences from `GitWave/layout-gpui.db` under your user config directory. Existing NSH preferences take precedence.

To test the migration separately, use copies of both databases in an isolated data and config profile. After installing NSH, use the in-app update check to install signed updates.

## Features

- **Workspace management** — multiple workspaces, a sidebar workspace picker and a drag-reorderable repository list that scrolls to the active repository, adding several local repositories at once (already-added paths and repeats inside the batch are skipped, unusable paths are reported without failing the batch), per-workspace AI context; a workspace is an abstraction, not a directory
- **Tide Workbench** — the main area is split into peer History and Changes workspaces with a resizable history pane above a wide file/diff inspector; selections, drafts and the commit composer are scoped per repository, so switching repositories never mixes state. Diff content is virtualized to fill the pane, and working-copy writes stay pinned to the repository they started from even if you switch focus mid-operation
- **Working copy** — stage / unstage, discard, ignore, commit with an optional conventional-commit type selector (amend the last commit included), commit message AI assist
- **Session history** — Review up to 200 sync and working-copy actions from this session with their target repository and outcome. The toolbar, menus and command palette share fetch, pull and push actions.
- **Branches & sync** — create / switch / delete / rename / set upstream tracking (the picker lists every remote-tracking branch, `origin/main` included), double-click a remote branch to create its tracked local branch and switch to it (DWIM), push / pull with a target-remote picker, tag pushes that send only the tags on the pushed commit (conflicting tags are skipped and named instead of failing the batch), fetch across all remotes with stale tracking-ref pruning, time-boxed network syncs with an in-flight cancel button, an in-app auth prompt that collects a username / token and retries in place when a remote challenges for credentials (optionally saved to your system keychain), merge (ff & no-ff) with a conflict panel that also exposes unresolved index entries outside an active merge, and a collapsible sidebar that groups prefixed branches into folders and auto-expands to the branch you check out
- **History** — commit graph with fork-style edges, commit details, blame, reflog, tags, and right-click menus on commits / branch-tag badges (checkout, cherry-pick, revert, reset, copy info) that reveal the checked-out branch in the sidebar; a bounded preview preserves circular nodes and merge geometry with horizontal panning, aligned metadata columns and full topology access; subdued refs merge matching tracked remotes and expand to show all names
- **Diff viewer** — compact file rows with full-row expansion and lazy content loading, side-by-side and unified views, character-level highlighting inside changed lines, and side-by-side image diffs (old / new versions rendered for png / jpg / gif / webp / bmp / ico / svg — for unstaged changes the new side reflects the live worktree)
- **Advanced Git** — stash (scoped to the active repo; each entry opens a detail window with its file list and diff, its actions are labelled buttons with tooltips, apply pre-checks a working copy that has uncommitted changes and drop confirms before running, and files saved as untracked are listed), interactive rebase, worktrees, submodules, LFS, remotes, .gitignore editor, Git hooks panel, repo health checks
- **AI collaboration** — configure a shared provider, models, fallback order and BYOK credentials in Settings. Workspaces retain their prompt templates and offline rules. Diffs stay local until you send them for commit explanations, PR drafts or other AI actions. Choose Chinese, Japanese, Korean or English for replies.
- **Automatic updates** — the NSH updater verifies signed downloads on macOS, Windows, and Linux. Install the first NSH package to move from GPUI to this update feed. [Upgrade from GPUI](#upgrade-from-gpui)
- **Background refresh** — auto refresh keeps every repository in the workspace current on a configurable interval (default 5 minutes), fetching each repo best-effort; ⌘R / Ctrl+R refreshes the active repo on demand
- **Proxy-aware networking** — AI requests, sync, LFS and update checks follow the OS system proxy (Windows / macOS) or a manual proxy URL you set in Settings → Network, effective immediately; loopback addresses (local Ollama etc.) always bypass it
- **SSH key management** — generate / import keys, per-repo SSH configuration
- **Platform UX** — a compact source-list sidebar with expandable health metrics, keyboard-resizable panes, a bottom operation-status bar, command palette, menu bar app mode, themes plus UI / monospace font family and size settings, one-click open of the active repo in the system file manager, a detected terminal, or a detected code editor (VS Code / Zed / VSCodium), Chinese / English interface with instant switching, and a self-drawn title bar that merges the app menu and the operation bar into a single row (traffic lights / window controls kept clear)

History can search the active repository locally by SHA, author name or email, and commit message. Continue scanning to reach older matches, then select a result to locate it in the graph.

History groups the selected commit’s changed files by directory. Select a file to read its diff. You can collapse its folder and keep reading the same diff.

## Tech stack

- **Desktop:** Rust and NSH 0.8 with native packages for macOS arm64, Windows x64 and Linux x64.
- **Core:** Rust domain, application and infrastructure crates using vendored libgit2, SQLite and OS credential storage.
- **Release:** NSH packages the application. GitHub Actions verify packaged installs and signed whole-app updates on each platform.

## Development

Install Rust 1.100 or later, Python 3 for the translation checks and the [NSH 0.8.0 CLI](https://github.com/longbridge/nsh/releases/tag/v0.8.0).

| Platform | Native prerequisites |
|---|---|
| Linux x64 | GTK 4, WebKitGTK 6 and the [development packages used by CI](.github/workflows/nsh-package-check.yml) |
| Windows x64 | MSVC and Windows SDK. Install Inno Setup for packaging. |
| macOS arm64 | Xcode Command Line Tools |

| Command | What it does |
|---|---|
| `make dev` | Launch the NSH desktop app with an isolated development profile |
| `make check` | Check Rust formatting and lint, test the workspace, and check translation parity |
| `make build` | Package the NSH desktop app for the host platform after checks |

The development app uses `GitWave-NSH-Preview/state.db` under the local user data directory. To package on the target system without running checks again, run `nsh package --target linux --out package` and substitute `windows` or `macos` for the corresponding host.

## CI and releases

- Branch pushes run Clippy and tests on macOS, Windows and Linux. Pull requests from forks run the same checks.
- Version tags run the **build** workflow for installers, signatures and a GitHub release draft.
- Publishing a release deploys the static files from [`website/`](./website/). Older release tags deploy from their original `site/` directory.

Keep the versions in `release.json`, `nsh.json` and the Cargo workspace synchronized. See the [release skill](.agents/skills/gitwave-release/SKILL.md) for lockfile updates, verification, tagging and publication.

## Contributing

See [CONTRIBUTING.md](./CONTRIBUTING.md) for branch and review conventions and [AGENTS.md](./AGENTS.md) for agent workflow rules.

## License

[MIT](./LICENSE) © Yangzhenbiao
