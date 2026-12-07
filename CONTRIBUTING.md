# Contributing to GitWave

> Workflow rules and conventions. See `AGENTS.md` for the authoritative source.

## Quick orientation

- **New feature / idea** → product-manager workflow (see `AGENTS.md` §Requirements flow)
- **Bug / regression** → tester workflow (see `AGENTS.md` §Defect flow)
- **PR ready for review** → code-reviewer workflow (see `AGENTS.md` §Code review flow)

## Branch + commit conventions

- Branch from `main` and choose a prefix that matches the work, such as `feature/`, `fix/` or `chore/`.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/).
- Choose **Squash and merge** when merging a PR into `main`. Use an English Conventional Commit message for the resulting commit.
- AI agents must not commit / push / merge without explicit user instruction

## Local quality gates

Install the Rust toolchain and [platform dependencies](README.md#development). Run the workspace checks from the repository root.

```sh
make check
```

This checks formatting with rustfmt, runs Clippy with warnings denied, tests the native Rust workspace, and verifies English and Chinese translation parity with Python 3. Install the optional local hooks with `pre-commit install`.

## Run the NSH preview

Install the CLI for your native desktop from the pinned [NSH v0.8.1 release](https://github.com/longbridge/nsh/releases/tag/v0.8.1). Confirm the release with `nsh --version`, then run this from the repository root.

```sh
make dev
```

`make dev` runs `nsh run` with `CARGO_TARGET_DIR` set to `target-nsh/` (overridable via `DEV_TARGET_DIR`) so `cargo gc` in `make check` does not evict NSH runner artifacts. Running raw `nsh run` shares the default `target/` directory.

On Linux, install the GTK 4 and WebKitGTK development packages. The preview stores its workspace catalog in a separate `GitWave-NSH-Preview` data directory. Add a repository there to try the migrated workflows.

## Keep Cargo build artifacts in check

Install [cargo-gc v0.2](https://github.com/leostera/cargo-gc/releases/tag/v0.2) and run local builds with it:

```sh
cargo install --git https://github.com/leostera/cargo-gc --tag v0.2 --locked
cargo gc check --workspace --locked
cargo gc test --workspace --locked
cargo gc clippy --workspace --locked --all-targets -- -D warnings
```

The repository's `.cargo/config.toml` keeps four generations and applies a 12 GiB cleanup target per build profile. The newest generation can exceed that target. Run `cargo gc --dry-run` to inspect stale artifacts or `cargo gc` to collect them without a build. Because `make dev` keeps its Cargo cache in `target-nsh/` outside `target/`, reclaim that cache separately when needed (for example with `cargo clean --target-dir target-nsh` or `rm -rf target-nsh`).

## PR checklist

- [ ] Work is on a branch based on `main`
- [ ] Commit messages follow Conventional Commits
- [ ] `make check` passes locally
- [ ] All CI jobs pass on the PR
- [ ] PR description links the issue or proposal, or records the task and its plan
- [ ] At least one code-reviewer has approved
- [ ] No force pushes; no merge commits in the PR

## Engineering conventions

- [`gitwave-domain`](crates/gitwave-domain) defines shared models and structured errors.
- [`gitwave-core`](crates/gitwave-core) coordinates application use cases and exposes them to the UI.
- [`gitwave-git`](crates/gitwave-git) implements Git operations, credentials and transport.
- [`gitwave-storage`](crates/gitwave-storage) owns the SQLite catalog, migrations and profile storage.
- [`gitwave-ui`](crates/gitwave-ui) renders the workbench and keeps view state.
- [`gitwave-desktop`](crates/gitwave-desktop) registers the NSH app, opens the selected profile and assembles its services.

Stable codes on structured errors let the UI look up localized messages in the [translation catalog](assets/locales).

## Questions?

Open an issue using the appropriate template (`.github/ISSUE_TEMPLATE/`).
