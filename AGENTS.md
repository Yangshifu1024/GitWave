# GitWave · AGENTS.md

> Project entry guide.

## Required reading

Read [README.md](./README.md) for product behavior and native setup. Read [CONTRIBUTING.md](./CONTRIBUTING.md) for workflow and local checks. Consult the relevant source, tests and workflows before changing them.

## Core constraints (from product principles)

- **AI is a collaborator, not a replacement**: no automatic commit / push / merge
- **Local-first + privacy under control**: diffs never leave the machine by default; HTTPS credentials go through the `git credential helper`; SSH uses the configured key
- **Workspace is the primary entry** — multiple workspaces can be open, each with an active repository, AI prompt templates and offline rules. AI provider settings are app-wide.
- **Workspace is an abstraction**: it has no filesystem entity and depends on no root directory

## PM / engineering boundary

Product managers define user-visible constraints such as performance, platform support and privacy. Engineering chooses the implementation within those constraints.

## Engineering decisions and task records

Keep implementation constraints next to the code and tests that enforce them. Record proposals, plans, review findings and verification in the task or its pull request. Link the source and tests when they help explain a decision.

## Git workflow

### Branch strategy (GitHub Flow)

- `main` is the only long-lived branch
- New features / fixes branch off `main`: `feature/<name>` or `fix/<name>`
- Choose a branch name that describes the task. Use `chore/<name>` for maintenance work.

### Commit convention (Conventional Commits)

`<type>(<scope>): <subject>`, type ∈ `feat` · `fix` · `docs` · `refactor` · `test` · `chore`

**Commit messages must be written in English.**

Example: `feat(workspace): add lastActiveRepo persistence on workspace switch`

### PR merging (squash)

Use **Squash and merge** for every PR into `main`. Write the squash commit message in English using Conventional Commits. **PR titles and descriptions (summary, change list, test plan) must be written in English.**

### Key constraints

- **AI agents must not commit / push / merge automatically** (per P1) — exception: the user explicitly asks the agent to commit
- **main branch protection**: no force push; PRs must pass code-reviewer review
- **Every PR records its task**. Link the issue or proposal when available. Otherwise include the task and its plan in the PR description.
- **Confirm the branch before new work / new issues**: before handling, ask whether to use a new branch
  - No: continue on the current branch
  - Yes: suggest a name that describes the task, accept custom names and create the branch after confirmation

## Task wrap-up checklist

Before delivering a task (commit / push / PR), run the CI-equivalent checks and make them pass:

```bash
make check   # Rust formatting, Clippy, tests, and translation checks
```

Use `make fmt-check`, `make lint`, and `make test` for the individual native gates. CI checks the Rust workspace and translation catalog.

### Build cache and artifact hygiene (`sccache` & `cargo-gc`)

- **`cargo-gc`**: `Makefile` automatically wraps `make lint`, `make test`, and `make check` with `cargo gc` when `cargo-gc` is installed, using `.cargo/config.toml` (`keep = 4`, `max-size = "12G"`). Prefer `make` targets (or `cargo gc <cmd>` when running targeted Cargo commands) and use `make gc` / `cargo gc --dry-run` to reclaim or inspect stale artifacts. `make dev` isolates its build directory in `target-nsh/` so `cargo gc` does not evict NSH runner artifacts.
- **`sccache`**: When `sccache` is configured on the host (via `RUSTC_WRAPPER=sccache` or `~/.cargo/config.toml`), keep `RUSTC_WRAPPER` intact so cross-branch and worktree builds reuse the compiler cache. Check cache health with `sccache --show-stats` if rebuilds are unexpectedly slow.

## Release and website information

When a feature ships, update the affected release notes, usage instructions and website information.

- Check the release version and notes in [`README.md`](./README.md).
- Check the version badge and feature descriptions in [`website/index.html`](./website/index.html).
- Follow the [release skill](./.agents/skills/gitwave-release/SKILL.md) for version and publishing steps.

Verify affected links and descriptions by hand.

## Specialized agents

| Agent | When to use |
|---|---|
| **product-manager** | Requirements analysis, PRD, user stories, competitive analysis, prioritization |
| **code-reviewer** | Code review (correctness / security / performance / maintainability / readability / test coverage / best practices) |
| **tester** | Test case design, test strategy, defect analysis, automation advice |

Detailed agent behavior conventions live in `.agents/agents/<name>.md`.

Invoke the matching specialized agent per scenario.

### 1. Requirements flow (user files a new requirement)

Trigger: the user raises a new requirement / feature idea

1. Invoke `@.agents/agents/product-manager.md`
2. PM analyzes the requirement, asking clarifying questions when needed
3. PM records a structured proposal in the task
4. Engineering records the technical plan in the task or PR description
5. Status flow: proposal → accepted / rejected → merged

### 2. Defect flow (user reports an issue)

Trigger: the user reports a problem, bug, or unexpected behavior

1. Invoke `@.agents/agents/tester.md`
2. Tester reproduces the issue and analyzes the root cause
3. Tester proposes the best fix (change suggestions + regression test points)
4. Record the fix plan in the task or PR description
5. Apply and verify the fix

### 3. Code review flow (after development)

Trigger: development done, new code awaiting merge

1. Automatically invoke `@.agents/agents/code-reviewer.md`
2. Reviewer audits across 7 dimensions: correctness / security / performance / maintainability / readability / test coverage / best practices
3. Critical issues (🔴) must be fixed before merging
4. Record review findings in the task or PR review

## Specialized skills

- **gitwave-release** (`/gitwave-release`): follow this skill when bumping a version, cutting a release or synchronizing release information in the README and website.

## Terminology

- Technical terms like commit / rebase / merge / conflict / provider / prompt / BYOK / worktree stay in English
- Citations of external material must include a URL

## Documentation languages

Docs may be written in Chinese or English; agent-facing guides (like this file) are kept in English. Historical Chinese docs are not batch-translated. The app UI itself remains bilingual (Chinese / English).

**Reply in the user's language.** Answer in whichever language the user writes in — Chinese in, Chinese out; English in, English out — and switch when they switch. Code, commit messages, and PR titles / descriptions stay English regardless of the conversation language.
