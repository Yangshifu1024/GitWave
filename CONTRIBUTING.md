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
- AI agents must not commit / push / merge without explicit user instruction.

## Local quality gates

Install Go 1.27+, Git >= 2.32.0, GNU Make, and Python 3. Run the full verification suite from the repository root:

```sh
make check
```

This checks formatting with `gofmt -s`, runs `CGO_ENABLED=0 go vet` (and `golangci-lint` when installed), executes the full Go test suite (including headless MyGo UI tests and `internal/arch_test.go` layer checks), verifies English/Chinese translation parity, runs the race detector on core packages, and builds `build/gitwave`. Install optional local hooks with `pre-commit install`.

## Run an isolated dev profile

```sh
make dev
```

`make dev` launches the app with `GITWAVE_PROFILE=dev`, keeping its `state.db` and logs isolated inside the `GitWave-Dev` local data directory so stable repositories are never affected.

## PR checklist

- [ ] Work is on a branch based on `main`
- [ ] Commit messages follow Conventional Commits
- [ ] `make check` passes locally
- [ ] All CI jobs pass on the PR
- [ ] PR description links the issue or proposal, or records the task and its plan
- [ ] At least one code-reviewer has approved
- [ ] No force pushes; no merge commits in the PR

## Engineering conventions

- [`internal/domain`](internal/domain) defines shared models, preferences, and 262 structured error codes (zero external dependencies).
- [`internal/oscommands`](internal/oscommands) provides shared subprocess execution and OS process-tree management.
- [`internal/storage`](internal/storage) owns the pure-Go SQLite catalog, migrations, and isolated profile storage.
- [`internal/gitcli`](internal/gitcli) implements Git CLI operations, persistent `cat-file` pools, partial staging/discard, interactive rebase, and askpass brokerage.
- [`internal/infra`](internal/infra) implements gitignore-aware filesystem watching, AI client/scrubbing, SSH agent keys, system proxy, keychain, external tools, and resource monitoring.
- [`internal/app`](internal/app) coordinates application use cases and exposes them to the UI.
- [`internal/ui`](internal/ui) renders the MyGo native workbench and manages reactive signal state.
- [`internal/version`](internal/version) defines the single build-time version string synchronized with [`mygo.json`](mygo.json).

Stable codes on structured errors let the UI look up localized messages in the [translation catalog](assets/locales).

## Questions?

Open an issue using the appropriate template (`.github/ISSUE_TEMPLATE/`).
