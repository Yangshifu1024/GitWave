package gitcli

import (
	"os"
	"path/filepath"
	"slices"
	"testing"
)

func TestHealthReadsReftableOperationStateFromTheSelectedWorktree(t *testing.T) {
	main := newFixture(t, "--object-format=sha256", "--ref-format=reftable")
	linked := filepath.Join(t.TempDir(), "linked")
	fixtureGit(t, main, "worktree", "add", "--detach", "--", linked)
	fixtureGit(t, linked, "update-ref", "CHERRY_PICK_HEAD", "HEAD")
	fixtureGit(t, linked, "update-ref", "REBASE_HEAD", "HEAD")
	report, err := openFixture(t, linked).Health(t.Context())
	if err != nil || !slices.Equal(report.ConflictResidue, []string{"CHERRY_PICK_HEAD", "REBASE_HEAD"}) ||
		report.BranchCount != 1 || report.Unpushed != nil {
		t.Fatalf("linked checkout health: %+v, %v", report, err)
	}
	other, err := openFixture(t, main).Health(t.Context())
	if err != nil || len(other.ConflictResidue) != 0 {
		t.Fatalf("main checkout inherited another worktree's operation: %+v, %v", other, err)
	}
}

func TestHealthIncludesDirtySubmodulesWithoutUsingTheirFilters(t *testing.T) {
	parent, source := newFixture(t), newFixture(t)
	fixtureGit(t, parent, "-c", "protocol.file.allow=always", "submodule", "add", "--", source, "child")
	fixtureGit(t, parent, "commit", "-m", "Add submodule")
	child := filepath.Join(parent, "child")
	writeFixture(t, child, "mixed.txt", "modified content\n")
	repo := openFixture(t, parent)
	report, err := repo.Health(t.Context())
	if err != nil || report.DirtyFiles != 1 {
		t.Fatalf("health with a dirty submodule: %+v, %v", report, err)
	}
	fixtureGit(t, child, "config", "filter.outside.clean", "echo ! > filter-ran; cat")
	fixtureGit(t, child, "config", "filter.outside.required", "true")
	writeFixture(t, child, ".gitattributes", "mixed.txt filter=outside\n")
	report, err = repo.Health(t.Context())
	if err != nil || report.DirtyFiles != 1 {
		t.Fatalf("health with a custom submodule filter: %+v, %v", report, err)
	}
	if _, err := os.Stat(filepath.Join(child, "filter-ran")); !os.IsNotExist(err) {
		t.Fatalf("health executed a configured filter: %v", err)
	}
}

func TestHealthDoesNotScanLinkedDirectories(t *testing.T) {
	dir, outside := t.TempDir(), t.TempDir()
	writeFixture(t, outside, "external", "")
	if err := os.Truncate(filepath.Join(outside, "external"), healthLargeFileBytes+1); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(outside, filepath.Join(dir, "linked")); err != nil {
		t.Skipf("symbolic links are unavailable: %v", err)
	}
	files, limited, err := scanHealthFiles(t.Context(), dir, healthEntryLimit)
	if err != nil || limited || len(files) != 0 {
		t.Fatalf("a linked directory was scanned: %+v, %v", files, err)
	}
}
