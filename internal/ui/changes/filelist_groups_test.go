package changes

import (
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestUnstagePathsIncludeOnlyStagedRenameSource(t *testing.T) {
	old, source := "old.txt", "source.txt"
	files := []domain.FileChange{
		{Path: "new.txt", OldPath: &old, Kind: domain.FileStatusKindRenamed, Staged: true},
		{Path: "new.txt", Kind: domain.FileStatusKindModified},
		{Path: "copy.txt", OldPath: &source, Kind: domain.FileStatusKindCopied, Staged: true},
		{Path: "old.txt", Kind: domain.FileStatusKindAdded, Staged: true},
	}
	if got := stagedPaths(files[:1]); !slices.Equal(got, []string{"new.txt", "old.txt"}) {
		t.Fatalf("single rename = %q", got)
	}
	if got := stagedPaths(files); !slices.Equal(got, []string{"new.txt", "old.txt", "copy.txt"}) {
		t.Fatalf("bulk = %q", got)
	}
}

func TestLargeGroupsReferenceSnapshotInOrder(t *testing.T) {
	files := make([]domain.FileChange, 100_000)
	for i := range files {
		files[i].Staged = i%2 == 0
	}
	g := groupChanges(files)
	if len(g.staged) != 50000 || len(g.unstaged) != 50000 {
		t.Fatal("group size mismatch")
	}
	for i := range g.staged {
		if g.staged[i] != &files[2*i] || g.unstaged[i] != &files[2*i+1] {
			t.Fatalf("wrong snapshot index at %d", i)
		}
	}
}

func TestUnstageRenamePreservesUnrelatedIndexChanges(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %s: %v", args, out, err)
		}
		return strings.TrimSpace(string(out))
	}
	git("init", "-q")
	if err := os.WriteFile(filepath.Join(dir, "old.txt"), []byte("old"), 0600); err != nil {
		t.Fatal(err)
	}
	git("add", "old.txt")
	git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "base")
	git("mv", "old.txt", "new.txt")
	if err := os.WriteFile(filepath.Join(dir, "extra.txt"), []byte("extra"), 0600); err != nil {
		t.Fatal(err)
	}
	git("add", "extra.txt")
	c, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if err := c.Close(); err != nil {
			t.Errorf("close Git client: %v", err)
		}
	})
	wc, err := c.Status(t.Context(), dir, "repo")
	if err != nil {
		t.Fatal(err)
	}
	rename, ok := findFileChange(wc.Files, "new.txt", true)
	if !ok {
		t.Fatal("missing staged rename")
	}
	if err := c.UnstagePaths(t.Context(), dir, stagedPaths([]domain.FileChange{rename})); err != nil {
		t.Fatal(err)
	}
	if got := git("diff", "--cached", "--name-only"); got != "extra.txt" {
		t.Fatalf("staged after unstage: %q", got)
	}
	git("add", "-A")
	wc, err = c.Status(t.Context(), dir, "repo")
	if err != nil {
		t.Fatal(err)
	}
	if err := c.UnstagePaths(t.Context(), dir, stagedPaths(wc.Files)); err != nil {
		t.Fatal(err)
	}
	if got := git("diff", "--cached", "--name-only"); got != "" {
		t.Fatalf("staged after unstage all: %q", got)
	}
}
