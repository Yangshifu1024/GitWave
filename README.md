# GitWave

English · [简体中文](README.zh-CN.md)

GitWave is a desktop Git client built with Rust and NSH, with optional AI assistance. [Website](https://gitwave.work)

## Download

[Download GitWave](https://github.com/Yangshifu1024/GitWave/releases/latest) for macOS arm64, Windows x64, or Linux x64. GitHub Releases provides a signed and notarized macOS archive, a Windows installer, and a Linux application archive. [Release history](https://github.com/Yangshifu1024/GitWave/releases)

## Features

- **Workspaces** — organize repositories, switch between them from the sidebar, and keep selections and drafts scoped to each repository.
- **History and changes** — search commits, read diffs and blame, stage individual hunks or lines, and resolve merge conflicts.
- **Git operations** — manage branches, tags, stashes, worktrees, and submodules. Fetch, pull, push, and rebase from the workbench.
- **AI assistance** — draft commit messages and PR descriptions, explain changes, and preview the text before sending it to your configured provider.
- **Appearance** — NSH Neutral, Radix, and frosted glass, plus Liquid Glass: clear chrome over a still field of color. On macOS the window blurs the desktop behind it; on Windows and Linux the same material is painted on an opaque canvas.

## Development

On all platforms, install Rust 1.100 or later, GNU Make, Python 3, and the [NSH 0.8.1 CLI](https://github.com/longbridge/nsh/releases/tag/v0.8.1).

| Platform | Requirements |
| --- | --- |
| Linux x64 | GTK 4, WebKitGTK 6, and the [native build packages used in CI](.github/workflows/nsh-package-check.yml) |
| Windows x64 | MSVC and Windows SDK. Packaging also requires Inno Setup. |
| macOS arm64 | Xcode Command Line Tools |

| Command | Purpose |
| --- | --- |
| `make dev` | Run the desktop app with an isolated development profile |
| `make check` | Check formatting, lint, tests, and translations |
| `make build` | Run the checks and package for the host platform |
| `make gc` | Collect stale Cargo build artifacts with `cargo-gc` |

### Optional build tools (`sccache` & `cargo-gc`)

- **[`sccache`](https://github.com/mozilla/sccache)** caches compiled Rust crates across branches and worktrees:
  - Install with `brew install sccache` (macOS) or `cargo install sccache --locked`.
  - Enable via `export RUSTC_WRAPPER=sccache` or by adding `rustc-wrapper = "sccache"` under `[build]` in `~/.cargo/config.toml`.
  - Inspect cache hit rates with `sccache --show-stats`.
- **[`cargo-gc`](https://github.com/leostera/cargo-gc/releases/tag/v0.2)** keeps `target/` disk usage bounded (`.cargo/config.toml` keeps 4 generations with a `12G` cleanup target per profile):
  - Install with `cargo install --git https://github.com/leostera/cargo-gc --tag v0.2 --locked`.
  - When installed, `make lint`, `make test`, and `make check` automatically wrap Cargo with `cargo gc`; run `make gc` or `cargo gc --dry-run` to reclaim or inspect stale artifacts manually.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the contribution workflow.

## License

[MIT](LICENSE) © Yangzhenbiao
