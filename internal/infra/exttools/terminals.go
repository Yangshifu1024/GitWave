package exttools

import (
	"os/exec"
	"runtime"
	"strings"
)

var terminalCandidates = []toolCandidate{
	{id: "terminal", name: "Terminal", bins: nil, macApps: []string{"Terminal.app"}},
	{id: "iterm2", name: "iTerm2", bins: nil, macApps: []string{"iTerm.app"}},
	{id: "ghostty", name: "Ghostty", bins: []string{"ghostty"}, macApps: []string{"Ghostty.app"}},
	{id: "warp", name: "Warp", bins: []string{"warp-terminal"}, macApps: []string{"Warp.app"}},
	{id: "kitty", name: "Kitty", bins: []string{"kitty"}, macApps: []string{"kitty.app"}},
	{id: "alacritty", name: "Alacritty", bins: []string{"alacritty"}, macApps: []string{"Alacritty.app"}},
	{id: "wezterm", name: "WezTerm", bins: []string{"wezterm"}, macApps: []string{"WezTerm.app"}},
	{id: "wt", name: "Windows Terminal", bins: []string{"wt.exe"}},
	{id: "pwsh", name: "PowerShell", bins: []string{"pwsh", "powershell"}},
	{id: "git-bash", name: "Git Bash", bins: []string{"git-bash.exe"}},
	{id: "cmd", name: "Command Prompt", bins: []string{"cmd.exe"}},
	{id: "gnome-terminal", name: "GNOME Terminal", bins: []string{"gnome-terminal"}},
	{id: "konsole", name: "Konsole", bins: []string{"konsole"}},
}

// DetectTerminals discovers supported terminal emulators installed on the system.
func (r *Registry) DetectTerminals() []ToolInfo {
	return detectCandidates(terminalCandidates)
}

// OpenInTerminal opens dir in the selected terminal emulator.
func (r *Registry) OpenInTerminal(toolID, dir string) error {
	for _, c := range terminalCandidates {
		if c.id == toolID {
			if p, ok := resolveCandidate(c); ok {
				if runtime.GOOS == "darwin" && strings.HasSuffix(p, ".app") {
					return exec.Command("open", "-a", p, dir).Start()
				}
				switch c.id {
				case "wt":
					return exec.Command(p, "-d", dir).Start()
				case "git-bash":
					return exec.Command(p, "--cd="+dir).Start()
				case "cmd":
					return exec.Command(p, "/K", "cd", "/d", dir).Start()
				case "gnome-terminal":
					return exec.Command(p, "--working-directory="+dir).Start()
				case "konsole":
					return exec.Command(p, "--workdir", dir).Start()
				default:
					cmd := exec.Command(p)
					cmd.Dir = dir
					return cmd.Start()
				}
			}
		}
	}
	if runtime.GOOS == "darwin" {
		return exec.Command("open", "-a", "Terminal", dir).Start()
	}
	cmd := exec.Command(toolID)
	cmd.Dir = dir
	return cmd.Start()
}
