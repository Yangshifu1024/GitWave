# Sidebar navigation review

The review covered the sidebar and workspace popup, repository selection, reordering, conflict resolution, and the removal of the health panel. Two findings changed the implementation.

- Workspace and repository selection remain available while the conflict editor is open if the navigator is visible. History, Changes and resources stay out of the conflict editor.
- The reorder gesture uses a vertical threshold and crosses an adjacent row's midpoint before changing the order. A regression test covers staying in a row and moving upward or downward.

## Validation

- `make check` covers formatting, Clippy, workspace tests, locale parity and the desktop fixture contract.
- The isolated Linux native session exercises the empty-state workspace picker, workspace and repository switching, Up/Down and End, active-row scrolling, the reorder menu, drag reorder and Ctrl+K.
- The final Linux replay confirms that a horizontal drag preserves repository order and that moving across the next row persists the new order.
- The same replay opens a real merge conflict in an isolated repository, switches workspaces from the conflict editor and confirms that the unresolved file remains in the original repository.
