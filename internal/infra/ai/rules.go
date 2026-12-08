package ai

import (
	"os"
	"path/filepath"
	"strings"
)

const maxRepoRulesBytes = 16 * 1024

// LoadRepoRules reads repository-scoped AI instructions if present (bounded to 16 KiB).
func LoadRepoRules(repoPath string) string {
	if repoPath == "" {
		return ""
	}
	for _, rel := range []string{
		filepath.Join(".gitwave", "ai-rules.md"),
		".gitwave-rules.md",
	} {
		full := filepath.Join(repoPath, rel)
		data, err := os.ReadFile(full)
		if err != nil {
			continue
		}
		if len(data) > maxRepoRulesBytes {
			data = data[:maxRepoRulesBytes]
		}
		trimmed := strings.TrimSpace(string(data))
		if trimmed != "" {
			return trimmed
		}
	}
	return ""
}
