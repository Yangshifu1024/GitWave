# GitWave

> Local-first Git client with AI collaboration. Website: **[gitwave.work](https://gitwave.work)**

**Status:** v1.1.3 · [Release notes](https://github.com/Yangshifu1024/GitWave/releases)

## Download

Get GitWave from [GitHub Releases](https://github.com/Yangshifu1024/GitWave/releases/latest). Choose the signed and notarized DMG for macOS arm64, the EXE installer for Windows x64, or the DEB, AppImage, or Arch package for Linux x64. GitWave uses the Git installed on your machine.

## Features

- **Workspaces** — switch workspaces and repositories in the sidebar, add several local repositories at once, and drag to reorder them. History selections and commit drafts are kept per repository.
- **History and diffs** — search by SHA, author or message, compare commits, follow a file's history, and inspect blame. View unified or side-by-side diffs with syntax highlighting and image previews.
- **Working copy** — stage or unstage files, hunks and individual lines. Edit ignore rules, commit or amend, and resolve conflicts in the workbench.
- **Repository management** — manage branches, tags, stashes, remotes, worktrees and submodules. Fetch, pull and push, set upstream tracking, and use interactive rebase, cherry-pick, revert or reflog recovery. Git LFS works through the system Git LFS installation.
- **AI assistance** — use your own provider for commit messages, commit explanations and pull request drafts. Preview prompts with sensitive values masked before sending. Publish a reviewed GitHub pull request through an authenticated GitHub CLI.
- **Desktop tools** — open repositories in your file manager, terminal or editor. Customize the theme, fonts, language and network proxy. Use the command palette, background refresh and SSH key management.
- **Updates** — signed NSGo releases verify updates from GitHub Releases. Open **Check for Updates** from the application menu.

## Tech stack

- **Desktop:** Go and NSGo on Linux x64, Windows x64 and macOS arm64.
- **Git:** the Git executable installed on the host. Git LFS is needed for LFS features and GitHub CLI for publishing pull requests.
- **Local state:** SQLite and platform credential storage.

## Development

Install Go 1.27.3 or newer, Git 2.46 or newer, and Git LFS for the test suite. On Linux, install GTK 4.14 or newer, Pango and Cairo.

| Command | What it does |
|---|---|
| `make dev` | Launch the NSGo workbench with development data |
| `make check` | Check Go formatting, run NSGo static checks and run tests |
| `make build` | Build an installer for the current desktop platform |

Run `go tool nsgo dev` from the repository root. Local installers are written to `dist/releases/`. NSGo builds the Windows installer with Go and macOS packaging uses Apple's signing and disk image tools.

For a native UI test, run NSGo from the workbench package, for example `go -C internal/workbench tool nsgo test -target linux -run '^TestNativeHistoryOpensCommitAndSwitchesFiles$'` in a Linux graphical session.

## CI and releases

Branch pushes run Go checks and tests. Version tags build the three desktop targets, verify signed appcasts and their installers, and upload them to a GitHub draft. Package versions come from `nsgo.yaml`. See the [release skill](.agents/skills/gitwave-release/SKILL.md) for release verification.
