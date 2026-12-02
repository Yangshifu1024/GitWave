# Sidebar workspace and repository navigation

The sidebar contains the workspace picker, repository list, History and Changes. The repository tab strip, toolbar workspace picker and repository health panel are removed. The Workspace menu and the configurable command palette shortcut continue to provide their existing commands.

The navigator splitter and the existing repository sessions remain in use. Changes to the repository list use the existing switch, relink, remove and reorder operations. Repository rows use vertical keyboard navigation and scroll the active repository into view. The workspace picker remains available before a repository is loaded. The History, Changes, Diff and settings layouts use their existing controls.

## Verification

- Run the workspace checks with `make check`.
- Exercise workspace switching, repository selection, reorder and the command palette on an isolated native profile.
- Check that the sidebar, empty state, compact navigation and resource controls remain reachable through their existing entry points.
