package exttools

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

type toolCandidate struct {
	id      string
	name    string
	bins    []string
	macApps []string
}

var editorCandidates = []toolCandidate{
	{id: "vscode", name: "Visual Studio Code", bins: []string{"code"}, macApps: []string{"Visual Studio Code.app"}},
	{id: "cursor", name: "Cursor", bins: []string{"cursor"}, macApps: []string{"Cursor.app"}},
	{id: "zed", name: "Zed", bins: []string{"zed"}, macApps: []string{"Zed.app"}},
	{id: "windsurf", name: "Windsurf", bins: []string{"windsurf"}, macApps: []string{"Windsurf.app"}},
	{id: "sublime", name: "Sublime Text", bins: []string{"subl"}, macApps: []string{"Sublime Text.app"}},
	{id: "goland", name: "GoLand", bins: []string{"goland"}, macApps: []string{"GoLand.app"}},
	{id: "idea", name: "IntelliJ IDEA", bins: []string{"idea"}, macApps: []string{"IntelliJ IDEA.app"}},
	{id: "rustrover", name: "RustRover", bins: []string{"rustrover"}, macApps: []string{"RustRover.app"}},
	{id: "neovide", name: "Neovide", bins: []string{"neovide"}, macApps: []string{"Neovide.app"}},
}

// DetectEditors discovers supported code editors installed on the system.
func (r *Registry) DetectEditors() []ToolInfo {
	return detectCandidates(editorCandidates)
}

// OpenInEditor opens repoOrFilePath in toolID (or custom executable path).
func (r *Registry) OpenInEditor(toolID, targetPath string) error {
	for _, c := range editorCandidates {
		if c.id == toolID {
			if p, ok := resolveCandidate(c); ok {
				if runtime.GOOS == "darwin" && strings.HasSuffix(p, ".app") {
					return exec.Command("open", "-a", p, targetPath).Start()
				}
				return exec.Command(p, targetPath).Start()
			}
		}
	}
	if runtime.GOOS == "darwin" && strings.HasSuffix(toolID, ".app") {
		return exec.Command("open", "-a", toolID, targetPath).Start()
	}
	return exec.Command(toolID, targetPath).Start()
}

func detectCandidates(list []toolCandidate) []ToolInfo {
	out := make([]ToolInfo, 0, len(list))
	for _, c := range list {
		p, ok := resolveCandidate(c)
		out = append(out, ToolInfo{
			ID:        c.id,
			Name:      c.name,
			Path:      p,
			Available: ok,
		})
	}
	return out
}

func resolveCandidate(c toolCandidate) (string, bool) {
	for _, bin := range c.bins {
		if p, err := exec.LookPath(bin); err == nil {
			return p, true
		}
	}
	if runtime.GOOS == "darwin" {
		home, _ := os.UserHomeDir()
		roots := []string{"/Applications", "/System/Applications", "/System/Applications/Utilities"}
		if home != "" {
			roots = append(roots, filepath.Join(home, "Applications"))
		}
		for _, app := range c.macApps {
			for _, root := range roots {
				candidate := filepath.Join(root, app)
				if info, err := os.Stat(candidate); err == nil && info.IsDir() {
					return candidate, true
				}
			}
		}
	}
	return "", false
}
