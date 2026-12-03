# Contributing to GitWave

> Workflow rules and conventions. See `AGENTS.md` for the authoritative source.

## Quick orientation

- **New feature / idea** → product-manager workflow (see `AGENTS.md` §Requirements flow)
- **Bug / regression** → tester workflow (see `AGENTS.md` §Defect flow)
- **PR ready for review** → code-reviewer workflow (see `AGENTS.md` §Code review flow)

## Branch + commit conventions

- Branch from `main`: `feature/<name>` or `fix/<name>`
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/).
- Choose **Squash and merge** when merging a PR into `main`. Use an English Conventional Commit message for the resulting commit. See [ADR 0007](docs/tech/decisions/0007-squash-merge.md).
- AI agents must not commit / push / merge without explicit user instruction

## Local quality gates

Install the Rust toolchain and [platform dependencies](docs/native-build.md#运行). Run:

```sh
make check
```

This checks formatting with rustfmt, runs Clippy with warnings denied, tests the native Rust workspace, and verifies English and Chinese translation parity with Python 3. Install the optional local hooks with `pre-commit install`.

## Run the NSH preview

Install the CLI for your native desktop from the pinned [NSH v0.8.0 release](https://github.com/longbridge/nsh/releases/tag/v0.8.0). Confirm the release with `nsh --version`, then run this from the repository root.

```sh
nsh run
```

On Linux, install the GTK 4 and WebKitGTK development packages. The preview stores its workspace catalog in a separate `GitWave-NSH-Preview` data directory. Add a repository there to try the migrated workflows.

## Keep Cargo build artifacts in check

Install [cargo-gc v0.2](https://github.com/leostera/cargo-gc/releases/tag/v0.2) and run local builds with it:

```sh
cargo install --git https://github.com/leostera/cargo-gc --tag v0.2 --locked
cargo gc check --workspace --locked
cargo gc test --workspace --locked
cargo gc clippy --workspace --locked --all-targets -- -D warnings
```

The repository's `.cargo/config.toml` keeps four generations and applies a 12 GiB cleanup target per build profile. The newest generation can exceed that target. Run `cargo gc --dry-run` to inspect stale artifacts or `cargo gc` to collect them without a build.

## PR checklist

- [ ] Branch is `feature/<name>` or `fix/<name>` (not `main`)
- [ ] Commit messages follow Conventional Commits
- [ ] `make check` passes locally
- [ ] All CI jobs pass on the PR
- [ ] PR description references the proposal (`docs/pm/features/F<编号>.md`) or task (`docs/tasks/<任务名>/plan.md`)
- [ ] At least one code-reviewer has approved
- [ ] No force pushes; no merge commits in the PR

## Engineering conventions

See `docs/tech/engineering/00-overview.md` for code style, testing strategy, error handling, CI, security, and performance budgets.

## Questions?

Open an issue using the appropriate template (`.github/ISSUE_TEMPLATE/`).
