package domain

// WorktreeInfo describes a Git worktree entry.
type WorktreeInfo struct {
	Name     string  `json:"name"`
	Path     string  `json:"path"`
	IsMain   bool    `json:"is_main"`
	IsLocked bool    `json:"is_locked"`
	Branch   *string `json:"branch"`
}
