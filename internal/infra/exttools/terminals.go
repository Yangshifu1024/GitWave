package exttools

import (
	"fmt"
	"net/url"
	"os/exec"
	"runtime"
	"strings"
)

var terminalCandidates = []toolCandidate{
	{id: "terminal", name: "Terminal", platforms: []string{"darwin"}, macApps: []string{"Terminal.app"}},
	{id: "iterm2", name: "iTerm2", platforms: []string{"darwin"}, macApps: []string{"iTerm.app"}},
	{id: "ghostty", name: "Ghostty", platforms: []string{"darwin", "linux"}, bins: []string{"ghostty"}, macApps: []string{"Ghostty.app"}, flatpakID: "com.mitchellh.ghostty"},
	{id: "warp", name: "Warp", platforms: []string{"darwin", "linux"}, bins: []string{"warp-terminal"}, macApps: []string{"Warp.app"}},
	{id: "kitty", name: "Kitty", platforms: []string{"darwin", "linux"}, bins: []string{"kitty"}, macApps: []string{"kitty.app"}, macAppBin: "kitty", flatpakID: "net.kovidgoyal.kitty"},
	{
		id:        "alacritty",
		name:      "Alacritty",
		platforms: []string{"darwin", "linux", "windows"},
		bins:      []string{"alacritty"},
		macApps:   []string{"Alacritty.app"},
		macAppBin: "alacritty",
		flatpakID: "org.alacritty.Alacritty",
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "Alacritty/alacritty.exe"},
			{envKey: "ProgramFiles", relPath: "Alacritty/alacritty.exe"},
		},
	},
	{
		id:        "wezterm",
		name:      "WezTerm",
		platforms: []string{"darwin", "linux", "windows"},
		bins:      []string{"wezterm", "wezterm-gui"},
		macApps:   []string{"WezTerm.app"},
		macAppBin: "wezterm",
		flatpakID: "org.wezfurlong.wezterm",
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "WezTerm/wezterm-gui.exe"},
			{envKey: "ProgramFiles", relPath: "WezTerm/wezterm-gui.exe"},
		},
	},
	{
		id:        "wt",
		name:      "Windows Terminal",
		platforms: []string{"windows"},
		bins:      []string{"wt.exe"},
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", relPath: "Microsoft/WindowsApps/wt.exe"},
		},
	},
	{
		id:        "pwsh",
		name:      "PowerShell",
		platforms: []string{"windows"},
		bins:      []string{"pwsh.exe", "powershell.exe"},
		winPaths: []winPathSpec{
			{envKey: "ProgramFiles", relPath: "PowerShell/7/pwsh.exe"},
			{envKey: "SystemRoot", relPath: "System32/WindowsPowerShell/v1.0/powershell.exe"},
		},
	},
	{
		id:        "git-bash",
		name:      "Git Bash",
		platforms: []string{"windows"},
		bins:      []string{"git-bash.exe"},
		winPaths: []winPathSpec{
			{envKey: "ProgramFiles", relPath: "Git/git-bash.exe"},
			{envKey: "ProgramFiles(x86)", relPath: "Git/git-bash.exe"},
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "Git/git-bash.exe"},
		},
	},
	{
		id:        "cmd",
		name:      "Command Prompt",
		platforms: []string{"windows"},
		bins:      []string{"cmd.exe"},
		winPaths: []winPathSpec{
			{envKey: "SystemRoot", relPath: "System32/cmd.exe"},
		},
	},
	{id: "gnome-terminal", name: "GNOME Terminal", platforms: []string{"linux"}, bins: []string{"gnome-terminal"}, flatpakID: "org.gnome.Terminal"},
	{id: "konsole", name: "Konsole", platforms: []string{"linux"}, bins: []string{"konsole"}, flatpakID: "org.kde.konsole"},
}

// DetectTerminals discovers supported terminal emulators installed on the system.
func (r *Registry) DetectTerminals() []ToolInfo {
	return detectCandidatesWithEnv(defaultToolEnv(), terminalCandidates, true)
}

// OpenInTerminal opens dir in the selected terminal emulator.
func (r *Registry) OpenInTerminal(toolID, dir string) error {
	for _, c := range terminalCandidates {
		if c.id == toolID {
			p, ok := resolveCandidateWithEnv(defaultToolEnv(), c, true)
			if !ok {
				return fmt.Errorf("terminal not installed: %s", toolID)
			}
			return buildTerminalCommand(runtime.GOOS, c.id, p, dir).Start()
		}
	}
	if runtime.GOOS == "darwin" && strings.HasSuffix(toolID, ".app") {
		return exec.Command("open", "-a", toolID, dir).Start()
	}
	cmd := exec.Command(toolID)
	cmd.Dir = dir
	return cmd.Start()
}

func buildTerminalCommand(goos, toolID, resolvedPath, dir string) *exec.Cmd {
	if goos == "darwin" && strings.HasSuffix(resolvedPath, ".app") {
		if toolID == "warp" {
			u := url.URL{
				Scheme:   "warp",
				Host:     "action",
				Path:     "/new_window",
				RawQuery: url.Values{"path": {dir}}.Encode(),
			}
			return exec.Command("open", "-a", resolvedPath, u.String())
		}
		return exec.Command("open", "-a", resolvedPath, dir)
	}
	switch toolID {
	case "wezterm":
		return exec.Command(resolvedPath, "start", "--cwd", dir)
	case "kitty":
		return exec.Command(resolvedPath, "--directory", dir)
	case "alacritty":
		return exec.Command(resolvedPath, "--working-directory", dir)
	case "ghostty":
		return exec.Command(resolvedPath, "--working-directory="+dir)
	case "wt":
		return exec.Command(resolvedPath, "-d", dir)
	case "git-bash":
		return exec.Command(resolvedPath, "--cd="+dir)
	case "cmd":
		return exec.Command(resolvedPath, "/K", "cd", "/d", dir)
	case "gnome-terminal":
		return exec.Command(resolvedPath, "--working-directory="+dir)
	case "konsole":
		return exec.Command(resolvedPath, "--workdir", dir)
	default:
		cmd := exec.Command(resolvedPath)
		cmd.Dir = dir
		return cmd
	}
}
