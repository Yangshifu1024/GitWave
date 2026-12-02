package gitcli

import "testing"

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
