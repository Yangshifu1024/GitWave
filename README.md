# GitWave

English · [简体中文](README.zh-CN.md)

GitWave is a native desktop Git client built with Go (`CGO_ENABLED=0`) and [MyGo](https://github.com/egoist/mygo), with optional AI assistance. [Website](https://gitwave.work)

## Download

[Download GitWave](https://github.com/Yangshifu1024/GitWave/releases/latest) for macOS arm64, Windows x64, or Linux x64. GitHub Releases provides signed macOS disk images, Windows NSIS installers, and Linux archives/packages with signed auto-update manifests. [Release history](https://github.com/Yangshifu1024/GitWave/releases)

## Features

- **Workspaces** — organize repositories, resize and filter the sidebar repository list, switch repositories from the sidebar or Command Palette, and keep selections and drafts scoped to each repository.
- **Compare and trace** — Ctrl-click (Cmd-click on macOS) a second commit to compare trees. In History, use Compare to enter two refs and select merge-base comparison. Choose File history on a working-copy or committed file to browse its changes from HEAD.
- **History and changes** — search commits, inspect diffs and blame, stage or discard individual hunks and lines, and resolve merge conflicts.
- **Git operations** — manage branches, tags, stashes, worktrees, and submodules; fetch, pull, push, and interactively rebase from the workbench.
- **Undo and redo** — use Edit → Undo last Git operation to review and restore a local branch after a commit, reset, rewrite or branch deletion. The last 50 operations are saved locally.
- **AI assistance** — draft commit messages and PR descriptions, explain diffs/commits/conflicts, and preview scrubbed prompts before sending them to your configured provider.
- **Appearance** — Default, Glass, and Liquid Glass materials with native vibrancy on macOS and Windows.

## Commit signing

GitWave uses the active repository’s Git configuration. Set `commit.gpgsign=true` and `user.signingkey` to your OpenPGP signing key. For SSH signing, use Git 2.34 or later, set `gpg.format=ssh`, and point `user.signingkey` at your signing key or an agent-backed public key. Set `gpg.ssh.allowedSignersFile` to verify trusted SSH signers. Unlock the key through your local agent or graphical pinentry. General settings show the effective configuration, and opening a signed commit in History shows its verification result.

## Development

Install Go 1.27 or later, Git >= 2.32.0, GNU Make, and Python 3. Builds use pure Go (`CGO_ENABLED=0`) with SQLite (`modernc.org/sqlite`) and Git CLI, requiring no C compiler or `libgit2` system headers.

| Command | Purpose |
| --- | --- |
| `make dev` | Run the desktop app with an isolated `GITWAVE_PROFILE=dev` profile |
| `make check` | Run formatting, `go vet`, all unit/UI tests, race detector, translation checks, and build |
| `make build` | Build the `CGO_ENABLED=0` desktop binary at `build/gitwave` |
| `make package` | Package native bundles/installers and update manifests via `go tool mygo build` |

See [CONTRIBUTING.md](CONTRIBUTING.md) for the contribution workflow.

## License

[MIT](LICENSE) © Yangzhenbiao
