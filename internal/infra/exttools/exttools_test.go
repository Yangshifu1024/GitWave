package exttools

import (
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"
)

type fakeFileInfo struct {
	name string
	mode os.FileMode
}

func (f fakeFileInfo) Name() string       { return f.name }
func (f fakeFileInfo) Size() int64        { return 0 }
func (f fakeFileInfo) Mode() os.FileMode  { return f.mode }
func (f fakeFileInfo) ModTime() time.Time { return time.Time{} }
func (f fakeFileInfo) IsDir() bool        { return f.mode.IsDir() }
func (f fakeFileInfo) Sys() any           { return nil }

func mockStat(entries map[string]os.FileMode) func(string) (os.FileInfo, error) {
	normalized := make(map[string]os.FileMode, len(entries))
	for p, mode := range entries {
		normalized[filepath.Clean(p)] = mode
	}
	return func(path string) (os.FileInfo, error) {
		mode, ok := normalized[filepath.Clean(path)]
		if !ok {
			return nil, os.ErrNotExist
		}
		return fakeFileInfo{name: filepath.Base(path), mode: mode}, nil
	}
}

func TestCatalogMetadataComplete(t *testing.T) {
	if len(editorCandidates) != 8 {
		t.Fatalf("expected 8 editor candidates, got %d", len(editorCandidates))
	}
	if len(terminalCandidates) != 13 {
		t.Fatalf("expected 13 terminal candidates, got %d", len(terminalCandidates))
	}

	seenEd := make(map[string]bool, len(editorCandidates))
	for _, c := range editorCandidates {
		if c.id == "" || c.name == "" {
			t.Fatalf("editor candidate missing ID or Name: %+v", c)
		}
		if seenEd[c.id] {
			t.Fatalf("duplicate editor candidate ID %q", c.id)
		}
		seenEd[c.id] = true
	}
	for _, required := range []string{"vscode", "zed", "vscodium", "sublime", "goland", "idea", "rustrover", "neovide"} {
		if !seenEd[required] {
			t.Errorf("expected editor candidate %q", required)
		}
	}
	for _, removed := range []string{"cursor", "windsurf"} {
		if seenEd[removed] {
			t.Errorf("removed editor candidate %q should not be present", removed)
		}
	}

	seenTerm := make(map[string]bool, len(terminalCandidates))
	for _, c := range terminalCandidates {
		if c.id == "" || c.name == "" {
			t.Fatalf("terminal candidate missing ID or Name: %+v", c)
		}
		if seenTerm[c.id] {
			t.Fatalf("duplicate terminal candidate ID %q", c.id)
		}
		seenTerm[c.id] = true
	}
	for _, required := range []string{"terminal", "iterm2", "ghostty", "warp", "kitty", "alacritty", "wezterm", "wt", "pwsh", "git-bash", "cmd", "gnome-terminal", "konsole"} {
		if !seenTerm[required] {
			t.Errorf("expected terminal candidate %q", required)
		}
	}
}

func TestDetectEmptyEnvironmentReturnsNoTools(t *testing.T) {
	for _, goos := range []string{"darwin", "windows", "linux"} {
		env := toolEnv{
			goos:        goos,
			lookPath:    func(string) (string, error) { return "", errors.New("not found") },
			stat:        func(string) (os.FileInfo, error) { return nil, os.ErrNotExist },
			getenv:      func(string) string { return "" },
			userHomeDir: func() (string, error) { return "", errors.New("no home") },
		}
		if eds := detectCandidatesWithEnv(env, editorCandidates, false); len(eds) != 0 {
			t.Fatalf("%s: expected 0 editors in empty env, got %+v", goos, eds)
		}
		if terms := detectCandidatesWithEnv(env, terminalCandidates, true); len(terms) != 0 {
			t.Fatalf("%s: expected 0 terminals in empty env, got %+v", goos, terms)
		}
	}
}

func TestDetectMacOSFiltersUninstalledAndCrossPlatformTools(t *testing.T) {
	tmp := t.TempDir()
	homeApps := filepath.Join(tmp, "Applications")
	toolboxApps := filepath.Join(homeApps, "JetBrains Toolbox")
	kittyBin := filepath.Join(homeApps, "kitty.app", "Contents", "MacOS", "kitty")

	env := toolEnv{
		goos: "darwin",
		// Simulate pwsh and wt present in PATH — terminals must still NOT pick them up on macOS.
		lookPath: func(bin string) (string, error) {
			if bin == "pwsh" || bin == "wt.exe" {
				return "/usr/local/bin/" + bin, nil
			}
			return "", errors.New("not found")
		},
		stat: mockStat(map[string]os.FileMode{
			filepath.Join(homeApps, "Zed.app"):                          os.ModeDir | 0o755,
			filepath.Join(toolboxApps, "GoLand.app"):                    os.ModeDir | 0o755,
			filepath.Join(homeApps, "kitty.app"):                        os.ModeDir | 0o755,
			kittyBin:                                                    0o755,
			filepath.Join(homeApps, "WezTerm.app"):                      os.ModeDir | 0o755,
			filepath.Join(homeApps, "WezTerm.app", "Contents", "MacOS"): os.ModeDir | 0o755,
		}),
		getenv:      func(string) string { return "" },
		userHomeDir: func() (string, error) { return tmp, nil },
	}

	eds := detectCandidatesWithEnv(env, editorCandidates, false)
	var edIDs []string
	for _, e := range eds {
		if !e.Available || e.Path == "" {
			t.Fatalf("editor %+v should be available with non-empty path", e)
		}
		edIDs = append(edIDs, e.ID)
	}
	if !slices.Equal(edIDs, []string{"zed", "goland"}) {
		t.Fatalf("expected [zed goland], got %v", edIDs)
	}

	terms := detectCandidatesWithEnv(env, terminalCandidates, true)
	var termIDs []string
	for _, term := range terms {
		if !term.Available || term.Path == "" {
			t.Fatalf("terminal %+v should be available with non-empty path", term)
		}
		termIDs = append(termIDs, term.ID)
	}
	if !slices.Equal(termIDs, []string{"kitty"}) {
		t.Fatalf("expected [kitty] (not wezterm without binary, not pwsh/wt), got %v", termIDs)
	}
}

func TestDetectWindowsStandardPaths(t *testing.T) {
	tmp := t.TempDir()
	localAppData := filepath.Join(tmp, "LocalAppData")
	programFiles := filepath.Join(tmp, "ProgramFiles")
	sysRoot := filepath.Join(tmp, "Windows")

	filesToCreate := []string{
		filepath.Join(localAppData, "Programs", "Microsoft VS Code", "Code.exe"),
		filepath.Join(localAppData, "Microsoft", "WindowsApps", "wt.exe"),
		filepath.Join(programFiles, "Git", "git-bash.exe"),
		filepath.Join(sysRoot, "System32", "cmd.exe"),
	}
	for _, f := range filesToCreate {
		if err := os.MkdirAll(filepath.Dir(f), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(f, []byte("exe"), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	env := toolEnv{
		goos:     "windows",
		lookPath: func(string) (string, error) { return "", errors.New("not found") },
		stat:     os.Stat,
		getenv: func(k string) string {
			switch k {
			case "LOCALAPPDATA":
				return localAppData
			case "ProgramFiles":
				return programFiles
			case "SystemRoot":
				return sysRoot
			default:
				return ""
			}
		},
		userHomeDir: func() (string, error) { return tmp, nil },
	}

	eds := detectCandidatesWithEnv(env, editorCandidates, false)
	if len(eds) != 1 || eds[0].ID != "vscode" {
		t.Fatalf("expected [vscode] on Windows, got %+v", eds)
	}

	terms := detectCandidatesWithEnv(env, terminalCandidates, true)
	var termIDs []string
	for _, term := range terms {
		termIDs = append(termIDs, term.ID)
	}
	if !slices.Equal(termIDs, []string{"wt", "git-bash", "cmd"}) {
		t.Fatalf("expected [wt git-bash cmd], got %v", termIDs)
	}
}

func TestDetectLinuxFlatpakAndExecutablePermissions(t *testing.T) {
	tmp := t.TempDir()
	xdgData := filepath.Join(tmp, "xdg")
	flatpakBin := filepath.Join(xdgData, "flatpak", "exports", "bin", "org.kde.konsole")
	nonExecFlatpak := filepath.Join(xdgData, "flatpak", "exports", "bin", "org.gnome.Terminal")

	env := toolEnv{
		goos: "linux",
		lookPath: func(bin string) (string, error) {
			if bin == "zed" {
				return "/usr/bin/zed", nil
			}
			return "", errors.New("not found")
		},
		stat: mockStat(map[string]os.FileMode{
			flatpakBin:     0o755,
			nonExecFlatpak: 0o644,
		}),
		getenv: func(k string) string {
			if k == "XDG_DATA_HOME" {
				return xdgData
			}
			return ""
		},
		userHomeDir: func() (string, error) { return tmp, nil },
	}

	eds := detectCandidatesWithEnv(env, editorCandidates, false)
	if len(eds) != 1 || eds[0].ID != "zed" {
		t.Fatalf("expected [zed] on Linux, got %+v", eds)
	}

	terms := detectCandidatesWithEnv(env, terminalCandidates, true)
	if len(terms) != 1 || terms[0].ID != "konsole" || terms[0].Path != flatpakBin {
		t.Fatalf("expected [konsole] via Flatpak, got %+v", terms)
	}
}

func TestBuildTerminalCommandFlags(t *testing.T) {
	dir := "/tmp/repo with spaces & 中文"

	warpCmd := buildTerminalCommand("darwin", "warp", "/Applications/Warp.app", dir)
	if len(warpCmd.Args) != 4 || warpCmd.Args[1] != "-a" || warpCmd.Args[2] != "/Applications/Warp.app" {
		t.Fatalf("unexpected warp args: %v", warpCmd.Args)
	}
	parsed, err := url.Parse(warpCmd.Args[3])
	if err != nil {
		t.Fatalf("parse warp URL %q: %v", warpCmd.Args[3], err)
	}
	if parsed.Scheme != "warp" || parsed.Host != "action" || parsed.Path != "/new_window" || parsed.Query().Get("path") != dir {
		t.Fatalf("unexpected warp URL: %v", parsed)
	}

	wezCmd := buildTerminalCommand("darwin", "wezterm", "/Applications/WezTerm.app/Contents/MacOS/wezterm", dir)
	if !slices.Equal(wezCmd.Args[1:], []string{"start", "--cwd", dir}) {
		t.Fatalf("unexpected wezterm args: %v", wezCmd.Args)
	}

	kittyCmd := buildTerminalCommand("darwin", "kitty", "/Applications/kitty.app/Contents/MacOS/kitty", dir)
	if !slices.Equal(kittyCmd.Args[1:], []string{"--directory", dir}) {
		t.Fatalf("unexpected kitty args: %v", kittyCmd.Args)
	}

	wtCmd := buildTerminalCommand("windows", "wt", `C:\Users\u\AppData\Local\Microsoft\WindowsApps\wt.exe`, dir)
	if !slices.Equal(wtCmd.Args[1:], []string{"-d", dir}) {
		t.Fatalf("unexpected wt args: %v", wtCmd.Args)
	}
}
