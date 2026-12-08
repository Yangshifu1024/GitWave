package domain

// HookInfo describes one known Git hook in the effective Git hooks directory.
type HookInfo struct {
	Name       string `json:"name"`
	ActualPath string `json:"actual_path"`
	Exists     bool   `json:"exists"`
	Executable bool   `json:"executable"`
}
