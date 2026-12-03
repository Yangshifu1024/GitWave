package workbench

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"

	"gitwave.work/internal/gittool"
	"gitwave.work/internal/workspace"

	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/nsgotest"
)

func TestWorkspaceGitSetupRecoversFromMissingExecutable(t *testing.T) {
	if os.Getenv("NSGO_TEST_TARGET") != "" {
		t.Skip("requires a scripted file picker")
	}
	gittool.SetPreferredGit("")
	t.Cleanup(func() { gittool.SetPreferredGit("") })
	git, err := gittool.Git()
	if err != nil {
		t.Fatal(err)
	}
	repo, runGit := historyRepository(t)
	runGit("", "commit", "--allow-empty", "-m", "Repository remains available")

	store, err := workspace.Open(t.Context(), filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { store.Close() })
	if _, err := store.CreateWithRepos(t.Context(), "Git setup", []string{repo}); err != nil {
		t.Fatal(err)
	}
	missing := filepath.Join(t.TempDir(), filepath.Base(git))
	if _, err := store.SaveDesktopPreference(t.Context(), workspace.GitPathPreference, missing); err != nil {
		t.Fatal(err)
	}
	chosen := git
	if runtime.GOOS == "linux" {
		directory := filepath.Join(t.TempDir(), "Git with spaces")
		if err := os.Mkdir(directory, 0o700); err != nil {
			t.Fatal(err)
		}
		chosen = filepath.Join(directory, "git")
		if err := os.Symlink(git, chosen); err != nil {
			t.Fatal(err)
		}
	}
	app := workspaceApp(t, store)
	const timeout = 10 * time.Second
	app.WaitFor("id:git-setup-banner", timeout)
	state, err := store.Load(t.Context())
	if err != nil || len(state.Repos) != 1 || state.Repos[0].Missing {
		t.Fatalf("missing Git changed repository presence: %+v, %v", state.Repos, err)
	}
	app.Press("id:git-setup-banner >> label:Set up Git")
	app.WaitFor("id:settings-git-install", timeout)
	app.PickFiles = func(nsgotest.FilePick) []core.File { return []core.File{{Path: chosen}} }
	app.Press("id:settings-git-choose")
	app.WaitUntil(timeout, func() bool { return strings.Contains(app.Find("id:settings-git-version").Text, "Manually selected") })
	app.WaitForGone("id:git-setup-banner", timeout)
	if prefs, err := store.DesktopPreferences(t.Context()); err != nil || prefs.GitPath != chosen {
		t.Fatalf("saved Git executable = %q, %v; want %q", prefs.GitPath, err, chosen)
	}
	app.WaitFor("label:/^Repository remains available,/", timeout)
	app.Press("id:settings-git-auto")
	app.WaitUntil(timeout, func() bool {
		return strings.Contains(app.Find("id:settings-git-version").Text, "Automatically detected")
	})
	if prefs, err := store.DesktopPreferences(t.Context()); err != nil || prefs.GitPath != "" {
		t.Fatalf("automatic Git executable = %q, %v", prefs.GitPath, err)
	}
}
