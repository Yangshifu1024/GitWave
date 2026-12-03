# Working on GitWave

GitWave is a local-first desktop Git client. The root NSGo entry starts the UI in `internal/workbench`. Repository operations live in `internal/gitcli`, workspace persistence in `internal/workspace` and AI provider calls in `internal/ai`.

- Keep user decisions explicit for commits, pushes, merges and sending AI prompts. Preserve repository-scoped drafts and operations when switching workspaces.
- Explain enduring constraints beside the code that enforces them. Cover core user workflows and distinct risks to repository data or credentials in tests.
- Use the product-manager, tester and code-reviewer roles in `.agents/agents/` for requirements, defect investigation and code review. Record findings in the issue or PR when appropriate.
- Follow [CONTRIBUTING.md](CONTRIBUTING.md) for branches, review and quality checks. Obtain user authorization before committing, pushing or merging.
- Use the [release skill](.agents/skills/gitwave-release/SKILL.md) when upgrading versions or cutting releases.
- Write PR descriptions and Conventional Commit subjects in English. Reply in the user's language.
