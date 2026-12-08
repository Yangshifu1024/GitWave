package exttools

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
)

type winPathSpec struct {
	envKey        string
	underPrograms bool
	relPath       string
}

type toolCandidate struct {
	id        string
	name      string
	platforms []string
	bins      []string
	macApps   []string
	macAppBin string
	winPaths  []winPathSpec
	flatpakID string
}

type toolEnv struct {
	goos        string
	lookPath    func(string) (string, error)
	stat        func(string) (os.FileInfo, error)
	getenv      func(string) string
	userHomeDir func() (string, error)
}

func defaultToolEnv() toolEnv {
	return toolEnv{
		goos:        runtime.GOOS,
		lookPath:    exec.LookPath,
		stat:        os.Stat,
		getenv:      os.Getenv,
		userHomeDir: os.UserHomeDir,
	}
}

var editorCandidates = []toolCandidate{
	{
		id:        "vscode",
		name:      "Visual Studio Code",
		bins:      []string{"code"},
		macApps:   []string{"Visual Studio Code.app"},
		flatpakID: "com.visualstudio.code",
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "Microsoft VS Code/Code.exe"},
			{envKey: "ProgramFiles", relPath: "Microsoft VS Code/Code.exe"},
			{envKey: "ProgramFiles(x86)", relPath: "Microsoft VS Code/Code.exe"},
		},
	},
	{
		id:        "zed",
		name:      "Zed",
		bins:      []string{"zed"},
		macApps:   []string{"Zed.app"},
		flatpakID: "dev.zed.Zed",
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "Zed/Zed.exe"},
		},
	},
	{
		id:        "vscodium",
		name:      "VSCodium",
		bins:      []string{"codium"},
		macApps:   []string{"VSCodium.app"},
		flatpakID: "com.vscodium.codium",
		winPaths: []winPathSpec{
			{envKey: "LOCALAPPDATA", underPrograms: true, relPath: "VSCodium/VSCodium.exe"},
			{envKey: "ProgramFiles", relPath: "VSCodium/VSCodium.exe"},
		},
	},
	{
		id:      "sublime",
		name:    "Sublime Text",
		bins:    []string{"subl"},
		macApps: []string{"Sublime Text.app"},
		winPaths: []winPathSpec{
			{envKey: "ProgramFiles", relPath: "Sublime Text/sublime_text.exe"},
			{envKey: "ProgramFiles", relPath: "Sublime Text 3/sublime_text.exe"},
		},
	},
	{
		id:      "goland",
		name:    "GoLand",
		bins:    []string{"goland"},
		macApps: []string{"GoLand.app"},
	},
	{
		id:      "idea",
		name:    "IntelliJ IDEA",
		bins:    []string{"idea"},
		macApps: []string{"IntelliJ IDEA.app", "IntelliJ IDEA CE.app", "IntelliJ IDEA Ultimate.app"},
	},
	{
		id:      "rustrover",
		name:    "RustRover",
		bins:    []string{"rustrover"},
		macApps: []string{"RustRover.app"},
	},
	{
		id:      "neovide",
		name:    "Neovide",
		bins:    []string{"neovide"},
		macApps: []string{"Neovide.app"},
	},
}

// DetectEditors discovers supported code editors installed on the system.
func (r *Registry) DetectEditors() []ToolInfo {
	return detectCandidatesWithEnv(defaultToolEnv(), editorCandidates, false)
}

// OpenInEditor opens repoOrFilePath in toolID (or custom executable path).
func (r *Registry) OpenInEditor(toolID, targetPath string) error {
	for _, c := range editorCandidates {
		if c.id == toolID {
			p, ok := resolveCandidateWithEnv(defaultToolEnv(), c, false)
			if !ok {
				return fmt.Errorf("editor not installed: %s", toolID)
			}
			if runtime.GOOS == "darwin" && strings.HasSuffix(p, ".app") {
				return exec.Command("open", "-a", p, targetPath).Start()
			}
			return exec.Command(p, targetPath).Start()
		}
	}
	if runtime.GOOS == "darwin" && strings.HasSuffix(toolID, ".app") {
		return exec.Command("open", "-a", toolID, targetPath).Start()
	}
	return exec.Command(toolID, targetPath).Start()
}

func detectCandidatesWithEnv(env toolEnv, list []toolCandidate, requireMacApp bool) []ToolInfo {
	out := make([]ToolInfo, 0, len(list))
	for _, c := range list {
		p, ok := resolveCandidateWithEnv(env, c, requireMacApp)
		if !ok {
			continue
		}
		out = append(out, ToolInfo{
			ID:        c.id,
			Name:      c.name,
			Path:      p,
			Available: true,
		})
	}
	return out
}

func resolveCandidateWithEnv(env toolEnv, c toolCandidate, requireMacApp bool) (string, bool) {
	if len(c.platforms) > 0 && !slices.Contains(c.platforms, env.goos) {
		return "", false
	}

	switch env.goos {
	case "darwin":
		var roots []string
		if env.userHomeDir != nil {
			if home, err := env.userHomeDir(); err == nil && home != "" {
				roots = append(roots,
					filepath.Join(home, "Applications"),
					filepath.Join(home, "Applications", "JetBrains Toolbox"),
				)
			}
		}
		roots = append(roots,
			"/Applications",
			"/System/Applications",
			"/System/Applications/Utilities",
			"/Applications/Utilities",
		)
		for _, app := range c.macApps {
			for _, root := range roots {
				candidate := filepath.Join(root, app)
				info, err := env.stat(candidate)
				if err != nil || !info.IsDir() {
					continue
				}
				if c.macAppBin != "" {
					binPath := filepath.Join(candidate, "Contents", "MacOS", c.macAppBin)
					if isExecutableFile(env, binPath) {
						return binPath, true
					}
					continue
				}
				return candidate, true
			}
		}
		if requireMacApp {
			return "", false
		}
		return lookupBins(env, c.bins)

	case "windows":
		for _, spec := range c.winPaths {
			root := ""
			if env.getenv != nil {
				root = env.getenv(spec.envKey)
			}
			if root == "" {
				continue
			}
			base := root
			if spec.underPrograms {
				base = filepath.Join(root, "Programs")
			}
			candidate := filepath.Join(base, filepath.FromSlash(spec.relPath))
			if info, err := env.stat(candidate); err == nil && !info.IsDir() {
				return candidate, true
			}
		}
		return lookupBins(env, c.bins)

	default:
		if p, ok := lookupBins(env, c.bins); ok {
			return p, true
		}
		for _, bin := range c.bins {
			snapPath := filepath.Join("/snap/bin", bin)
			if isExecutableFile(env, snapPath) {
				return snapPath, true
			}
		}
		if c.flatpakID != "" {
			var exportDirs []string
			if env.getenv != nil {
				if xdgData := env.getenv("XDG_DATA_HOME"); xdgData != "" {
					exportDirs = append(exportDirs, filepath.Join(xdgData, "flatpak", "exports", "bin"))
				}
			}
			if env.userHomeDir != nil {
				if home, err := env.userHomeDir(); err == nil && home != "" {
					exportDirs = append(exportDirs, filepath.Join(home, ".local", "share", "flatpak", "exports", "bin"))
				}
			}
			exportDirs = append(exportDirs, "/var/lib/flatpak/exports/bin")
			for _, dir := range exportDirs {
				flatpakBin := filepath.Join(dir, c.flatpakID)
				if isExecutableFile(env, flatpakBin) {
					return flatpakBin, true
				}
			}
		}
		return "", false
	}
}

func lookupBins(env toolEnv, bins []string) (string, bool) {
	if env.lookPath == nil {
		return "", false
	}
	for _, bin := range bins {
		if p, err := env.lookPath(bin); err == nil && p != "" {
			return p, true
		}
	}
	return "", false
}

func isExecutableFile(env toolEnv, path string) bool {
	if env.stat == nil {
		return false
	}
	info, err := env.stat(path)
	if err != nil || info.IsDir() {
		return false
	}
	if env.goos == "windows" {
		return true
	}
	return info.Mode().Perm()&0o111 != 0
}
