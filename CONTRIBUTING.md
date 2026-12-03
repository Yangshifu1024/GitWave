# Contributing to GitWave

> Workflow rules and conventions. See `AGENTS.md` for the authoritative source.

## Branch + commit conventions

- Branch from `main`: `feature/<name>` or `fix/<name>`
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/).
- Choose **Squash and merge** when merging a PR into `main`. Use an English Conventional Commit message for the resulting commit.
- AI agents must not commit / push / merge without explicit user instruction

## Local quality gates

Install Go, system Git and the [platform dependencies](README.md#development). Run:

```sh
make check
```

This checks gofmt, runs NSGo static analysis, and tests the desktop app and repository operations. Install the optional local hooks with `pre-commit install`.

## PR checklist

- [ ] Branch is `feature/<name>` or `fix/<name>` (not `main`)
- [ ] Commit messages follow Conventional Commits
- [ ] `make check` passes locally
- [ ] All CI jobs pass on the PR
- [ ] PR describes the change and how it was verified
- [ ] At least one code-reviewer has approved
- [ ] No force pushes; no merge commits in the PR

## Questions?

Open an issue using the appropriate template (`.github/ISSUE_TEMPLATE/`).
