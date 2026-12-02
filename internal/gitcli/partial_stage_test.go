package gitcli

import (
	"strings"
	"testing"
)

func TestPartialStageUsesGitAndPreservesWorkingFile(t *testing.T) {
	dir := newFixture(t)
	const path = "partial [literal].txt"
	writeFixture(t, dir, path, "first\nsecond\nthird\n")
	fixtureGit(t, dir, "add", "--", path)
	fixtureGit(t, dir, "commit", "-m", "Partial stage fixture")
	const changed = "first\nchanged\nthird\nextra\n"
	writeFixture(t, dir, path, changed)
	repo := openFixture(t, dir)
	update := func(staged bool, selectLine func(DiffHunk) int) {
		t.Helper()
		status := readFixtureStatus(t, repo)
		change := fixtureChanges(t, status, path)[0]
		diff, err := repo.WorkingDiff(t.Context(), change, staged, false)
		if err != nil || len(diff.Files) != 1 || len(diff.Files[0].Hunks) != 1 {
			t.Fatalf("preview: %+v, %v", diff, err)
		}
		if err := repo.SetPatchStaged(t.Context(), change, staged, diff.Files[0], 0, selectLine(diff.Files[0].Hunks[0])); err != nil {
			t.Fatal(err)
		}
	}
	lastAdded := func(hunk DiffHunk) int {
		for index, line := range hunk.Lines {
			if line.Content == "extra" {
				return index
			}
		}
		t.Fatal("line not found")
		return -1
	}
	update(false, lastAdded)
	if got := fixtureGit(t, dir, "show", ":"+path); got != "first\nsecond\nthird\nextra\n" {
		t.Fatalf("staged contents: %q", got)
	}
	update(true, lastAdded)
	if got := fixtureGit(t, dir, "show", ":"+path); got != "first\nsecond\nthird\n" {
		t.Fatalf("unstaged contents: %q", got)
	}
	update(false, func(DiffHunk) int { return -1 })
	if got := fixtureGit(t, dir, "show", ":"+path); got != changed {
		t.Fatalf("staged hunk: %q", got)
	}
}

func TestPartialStageRejectsStaleBytesAndAnchorsRepeatedHunks(t *testing.T) {
	dir := newFixture(t)
	const path = "repeated.txt"
	original := "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n" + strings.Repeat("A\nB\nC\nD\nE\nF\nG\n", 4)
	partial := strings.Replace(original, "C\nD", "C\nselected", 1)
	full := strings.Repeat("insert\n", 7) + partial
	fixtureGit(t, dir, "config", "core.autocrlf", "false")
	fixtureGit(t, dir, "config", "diff.interHunkContext", "20")
	writeFixture(t, dir, path, original)
	fixtureGit(t, dir, "add", "--", path)
	fixtureGit(t, dir, "commit", "-m", "Repeated context")
	writeFixture(t, dir, path, full)
	repo := openFixture(t, dir)
	change := fixtureChanges(t, readFixtureStatus(t, repo), path)[0]
	diff, err := repo.WorkingDiff(t.Context(), change, false, false)
	if err != nil || len(diff.Files) != 1 || len(diff.Files[0].Hunks) != 2 {
		t.Fatalf("preview: %+v, %v", diff, err)
	}
	writeFixture(t, dir, path, strings.Replace(full, "selected\n", "selected\r\n", 1))
	if err := repo.SetPatchStaged(t.Context(), change, false, diff.Files[0], 1, -1); err == nil {
		t.Fatal("accepted a patch with different bytes")
	}
	if got := fixtureGit(t, dir, "show", ":"+path); got != original {
		t.Fatalf("rejected patch changed the index: %q", got)
	}
	writeFixture(t, dir, path, full)
	if err := repo.SetPatchStaged(t.Context(), change, false, diff.Files[0], 1, -1); err != nil {
		t.Fatal(err)
	}
	if got := fixtureGit(t, dir, "show", ":"+path); got != partial {
		t.Fatalf("selected hunk changed the wrong repeated block: %q", got)
	}
}
